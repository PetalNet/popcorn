use crate::{
    NetError, NetResult, POPCORN_LAN_WEIGHTS_ALPN, POPCORN_PQ_ALPN, now, protocol, require,
    verify_pqc_handshake,
};
use hmac::{Hmac, Mac};
use iroh::endpoint::{Connection, RecvStream, SendStream, Side};
use popcorn_core::{CollectiveId, MemberId, NodeId, to_canonical_cbor};
use popcorn_pqc::*;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256, Sha384};
use std::{collections::BTreeSet, time::Duration};

const AUTH_CONTEXT: &[u8] = b"popcorn/v1/session-auth";
const AUTH_FRAME: usize = 16 * 1024;
const AUTH_BUDGET: usize = 64 * 1024;

pub struct PeerAuthContext {
    pub collective_id: CollectiveId,
    pub node_id: NodeId,
    pub endpoint_id: iroh::EndpointId,
    pub key: MlDsa65KeyPair,
    pub delegation: NodeDelegation,
    pub roster: Roster,
    pub lease: RosterLease,
    pub revocations: Vec<NodeDelegationRevocation>,
    pub blocked_nodes: BTreeSet<NodeId>,
    pub blocked_members: BTreeSet<MemberId>,
    /// Permit an expired lease only after verifying common ownership.
    pub is_own_node_check: bool,
}

pub struct AuthenticatedSession {
    pub(crate) conn: Connection,
    pub peer_node_id: NodeId,
    pub peer_member_id: MemberId,
    pub collective_id: CollectiveId,
    pub delegation: NodeDelegation,
    pub expires_at_unix: i64,
    pub(crate) local_member_id: MemberId,
    pub(crate) local_scope: DelegationScope,
}
impl AuthenticatedSession {
    pub fn is_expired(&self, now_unix: i64) -> bool {
        now_unix >= self.expires_at_unix
    }
    pub fn close(&self) {
        self.conn.close(0u32.into(), b"closed")
    }
    pub fn is_own_node(&self) -> bool {
        self.local_member_id == self.peer_member_id
    }
    pub fn revalidate(&self, ctx: &PeerAuthContext) -> NetResult<()> {
        let result = ctx
            .authorize(&self.delegation, &self.conn, now())
            .and_then(|_| {
                if self.is_expired(now()) {
                    Err(NetError::Expired)
                } else {
                    Ok(())
                }
            });
        if result.is_err() {
            self.close()
        }
        result
    }
}

/// Digest a set independently of receipt order and randomized signatures.
pub fn revocation_set_digest(records: &[NodeDelegationRevocation]) -> NetResult<[u8; 48]> {
    let bodies = records
        .iter()
        .map(|r| r.body.signing_bytes())
        .collect::<PqcResult<BTreeSet<_>>>()?;
    Ok(Sha384::digest(to_canonical_cbor(&("popcorn/v1/revocation-set", bodies))?).into())
}

impl PeerAuthContext {
    fn authorize(&self, peer: &NodeDelegation, conn: &Connection, time: i64) -> NetResult<i64> {
        let local = &self.delegation.body;
        let remote = &peer.body;
        let member = remote.issuer.issuer_member_id;
        require(
            self.collective_id == self.roster.collective_id
                && local.node_id == self.node_id
                && local.node_ml_dsa_pk == self.key.public
                && remote.node_id != self.node_id
                && !self.blocked_members.contains(&member)
                && !self.blocked_nodes.contains(&remote.node_id),
        )?;
        for (delegation, endpoint) in [
            (&self.delegation, self.endpoint_id),
            (peer, conn.remote_id()),
        ] {
            let b = &delegation.body;
            require(
                b.scope != DelegationScope::BootstrapIssuer
                    && (b.lan_endpoint_id == *endpoint.as_bytes()
                        || (conn.alpn() != POPCORN_LAN_WEIGHTS_ALPN
                            && b.wan_endpoint_id == Some(*endpoint.as_bytes()))),
            )?;
            delegation.verify(&self.roster, time, &self.revocations)?;
        }
        let same = member == local.issuer.issuer_member_id;
        if conn.alpn() == POPCORN_LAN_WEIGHTS_ALPN {
            require(
                local.scope == DelegationScope::Worker && remote.scope == DelegationScope::Worker,
            )?;
        }
        if local.scope == DelegationScope::AdminRemote
            || remote.scope == DelegationScope::AdminRemote
        {
            require(same)?;
        }
        let exempt = same && self.is_own_node_check;
        let mut expiry = local.expires_at_unix.min(remote.expires_at_unix);
        let end = self.lease.body.expires_at_unix;
        let check_at = if exempt {
            time.min(end.saturating_sub(1))
        } else {
            expiry = expiry.min(end);
            time
        };
        self.lease.verify_lease(
            &mut LeaseState {
                roster: &self.roster,
                revocation_set_digest: revocation_set_digest(&self.revocations)?,
                highest: None,
            },
            check_at,
        )?;
        Ok(expiry)
    }
}

pub(crate) fn exporter(conn: &Connection, label: &[u8], transcript: &[u8]) -> NetResult<[u8; 32]> {
    let mut out = [0; 32];
    conn.export_keying_material(&mut out, label, &Sha384::digest(transcript))
        .map_err(|_| NetError::Handshake)?;
    Ok(out)
}

pub(crate) async fn first_stream(conn: &Connection) -> NetResult<(SendStream, RecvStream)> {
    let pair = match conn.side() {
        Side::Client => conn.open_bi().await,
        Side::Server => conn.accept_bi().await,
    }
    .map_err(|_| NetError::Transport)?;
    let id = pair.1.id();
    require(!pair.1.is_0rtt() && id.index() == 0 && id.initiator() == Side::Client)?;
    Ok(pair)
}

struct Quarantine {
    tx: SendStream,
    rx: RecvStream,
    remaining: usize,
}
impl Quarantine {
    async fn exchange<T: Serialize + DeserializeOwned>(&mut self, value: &T) -> NetResult<T> {
        let max = AUTH_FRAME.min(self.remaining.saturating_sub(4));
        self.remaining -= protocol::write(&mut self.tx, value, max).await?;
        let max = AUTH_FRAME.min(self.remaining.saturating_sub(4));
        let (v, n) = protocol::read(&mut self.rx, max).await?;
        self.remaining -= n;
        Ok(v)
    }
}

#[derive(Serialize, Deserialize)]
struct Hello {
    challenge: [u8; 32],
    collective_hint: [u8; 32],
    node: NodeId,
    #[serde(with = "protocol::blob")]
    delegation_digest: Vec<u8>,
}
fn ordered<T>(client: bool, local: T, remote: T) -> (T, T) {
    if client {
        (local, remote)
    } else {
        (remote, local)
    }
}

pub async fn authenticate_peer(
    conn: Connection,
    ctx: &PeerAuthContext,
) -> NetResult<AuthenticatedSession> {
    authenticate(conn, ctx, POPCORN_PQ_ALPN).await
}
pub(crate) async fn authenticate(
    conn: Connection,
    ctx: &PeerAuthContext,
    alpn: &[u8],
) -> NetResult<AuthenticatedSession> {
    let result = tokio::time::timeout(Duration::from_secs(5), async {
        verify_pqc_handshake(&conn, alpn)?;
        let (tx, rx) = first_stream(&conn).await?;
        let stream = Quarantine {
            tx,
            rx,
            remaining: AUTH_BUDGET,
        };
        // After mutual finish, a valid RPC can arrive with stream 0's FIN.
        // Stop watching for parallel streams before waiting for that FIN.
        let (session, mut rx) = tokio::select! {
            biased;
            _ = conn.accept_bi() => return Err(NetError::Unauthorized),
            result = prove(&conn, ctx, stream) => result?,
        };
        rx.read_to_end(0).await.map_err(|_| NetError::Frame)?;
        if session.is_expired(now()) {
            return Err(NetError::Expired);
        }
        conn.set_max_concurrent_bi_streams(32u32.into());
        Ok(session)
    })
    .await
    .unwrap_or(Err(NetError::Timeout));
    if result.is_err() {
        conn.close(1u32.into(), b"authentication failed")
    }
    result
}

async fn prove(
    conn: &Connection,
    ctx: &PeerAuthContext,
    mut stream: Quarantine,
) -> NetResult<(AuthenticatedSession, RecvStream)> {
    let client = conn.side() == Side::Client;
    let (role, other) = ordered(client, "dialer", "listener");
    let local = Hello {
        challenge: generate_bootstrap_secret()?,
        collective_hint: Sha256::digest(ctx.collective_id.0).into(),
        node: ctx.node_id,
        delegation_digest: Sha384::digest(ctx.delegation.sealed_bytes()?).to_vec(),
    };
    let peer = stream.exchange(&local).await?;
    require(
        peer.collective_hint == local.collective_hint
            && peer.challenge != local.challenge
            && peer.delegation_digest.len() == 48
            && !ctx.blocked_nodes.contains(&peer.node),
    )?;
    let (d, l) = ordered(client, &local, &peer);
    let roster = ctx.roster.digest()?;
    let t = to_canonical_cbor(&(
        SUITE,
        1u8,
        conn.alpn(),
        "X25519MLKEM768",
        ordered(
            client,
            *ctx.endpoint_id.as_bytes(),
            *conn.remote_id().as_bytes(),
        ),
        (d.challenge, l.challenge),
        ctx.collective_id,
        (d.node, l.node),
        (&d.delegation_digest, &l.delegation_digest),
        roster.as_slice(),
    ))?;
    let e = exporter(conn, b"EXPORTER-Popcorn-Auth-v1", &t)?;
    let message = |role: &str| to_canonical_cbor(&(role, &t, e));
    let signature = ctx.key.sign(&message(role)?, AUTH_CONTEXT)?;
    let proof = (ctx.delegation.clone(), signature);
    let remote = stream.exchange(&proof).await?;
    require(
        remote.0.body.node_id == peer.node
            && Sha384::digest(remote.0.sealed_bytes()?).as_slice() == peer.delegation_digest,
    )?;
    remote
        .0
        .body
        .node_ml_dsa_pk
        .verify(&message(other)?, AUTH_CONTEXT, &remote.1)?;
    let expires_at_unix = ctx.authorize(&remote.0, conn, now())?;
    let finish = exporter(conn, b"EXPORTER-Popcorn-Finish-v1", &t)?;
    let (a, b) = ordered(client, &proof, &remote);
    let mut mac = Hmac::<Sha256>::new_from_slice(&finish).map_err(|_| NetError::Handshake)?;
    mac.update(&Sha384::digest(&t));
    for p in [a, b] {
        mac.update(&Sha384::digest(to_canonical_cbor(p)?));
    }
    let mut ours = mac.clone();
    ours.update(role.as_bytes());
    mac.update(other.as_bytes());
    let tag: [u8; 32] = ours.finalize().into_bytes().into();
    let reply = stream.exchange(&tag).await?;
    mac.verify_slice(&reply)
        .map_err(|_| NetError::Unauthorized)?;
    stream.tx.finish().map_err(|_| NetError::Transport)?;
    Ok((
        AuthenticatedSession {
            conn: conn.clone(),
            peer_node_id: peer.node,
            peer_member_id: remote.0.body.issuer.issuer_member_id,
            collective_id: ctx.collective_id,
            delegation: remote.0,
            expires_at_unix,
            local_member_id: ctx.delegation.body.issuer.issuer_member_id,
            local_scope: ctx.delegation.body.scope,
        },
        stream.rx,
    ))
}
