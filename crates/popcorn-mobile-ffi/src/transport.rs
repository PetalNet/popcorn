//! The bootstrap receipt proves possession only. A desktop must separately
//! return the root-signed grant before the phone can open an admin session.
use anyhow::{Result, ensure};
use iroh::{Endpoint, EndpointAddr, EndpointId, endpoint::Connection};
use popcorn_core::to_canonical_cbor;
use popcorn_net::*;
use popcorn_pqc::*;
use serde::{Serialize, de::DeserializeOwned};
use std::time::Duration;

pub type Peer = (NodeDelegation, EndpointAddr);

#[derive(Serialize, serde::Deserialize)]
pub struct Grant {
    pub admin: NodeDelegation,
    pub lease: RosterLease,
    pub home: Vec<Peer>,
    pub read_only_peers: Vec<Peer>,
}

pub async fn bootstrap(
    endpoint: &Endpoint,
    qr: &QrCommitment,
    peer: &str,
    key: &MlDsa65KeyPair,
) -> Result<(Connection, BootstrapEvidence)> {
    ensure!(
        qr.expires_at_unix > chrono::Utc::now().timestamp() as u64,
        "Expired QR"
    );
    let mut addr = EndpointAddr::new(EndpointId::from_bytes(&qr.bootstrap_endpoint_id)?);
    if !peer.is_empty() {
        addr = addr.with_ip_addr(peer.parse()?)
    } else if let ContactHint::IPv4Port(ip, port) = qr.contact_hint {
        addr = addr.with_ip_addr((ip, port).into())
    }
    let conn = tokio::time::timeout(
        Duration::from_secs(12),
        endpoint.connect(addr, POPCORN_BOOTSTRAP_ALPN),
    )
    .await??;
    let evidence = redeem_bootstrap_qr(&conn, endpoint.id(), &qr.encode(), key).await?;
    Ok((conn, evidence))
}

pub async fn grant(conn: &Connection) -> Result<Grant> {
    tokio::time::timeout(Duration::from_secs(30), async {
        let (_, mut rx) = conn.accept_bi().await?;
        Ok(decode_record(&rx.read_to_end(MAX_FRAME).await?)?)
    })
    .await?
}

pub struct Link {
    conn: Connection,
    auth: AuthenticatedSession,
}
impl Link {
    pub async fn connect(ep: &Endpoint, ctx: &PeerAuthContext, peer: &Peer) -> Result<Self> {
        tokio::time::timeout(Duration::from_secs(5), async {
            let conn = ep.connect(peer.1.clone(), POPCORN_PQ_ALPN).await?;
            let auth = authenticate_peer(conn.clone(), ctx).await?;
            ensure!(
                auth.is_own_node()
                    && auth.delegation == peer.0
                    && auth.delegation.body.scope == DelegationScope::Worker,
                "Wrong Node"
            );
            Ok(Self { conn, auth })
        })
        .await?
    }

    // Same length-prefixed canonical CBOR as popcorn-net. The mobile extension
    // requires a response on the same stream before reporting success.
    pub async fn request<T: Serialize, R: Serialize + DeserializeOwned>(
        &self,
        value: &T,
    ) -> Result<R> {
        self.request_until(value, i64::MAX).await
    }
    async fn request_until<T: Serialize, R: Serialize + DeserializeOwned>(
        &self,
        value: &T,
        expires: i64,
    ) -> Result<R> {
        tokio::time::timeout(Duration::from_secs(6), async {
            let bytes = to_canonical_cbor(value)?;
            ensure!(bytes.len() <= MAX_FRAME, "Frame too large");
            let (mut tx, mut rx) = self.conn.open_bi().await?;
            ensure!(
                !self.auth.is_expired(chrono::Utc::now().timestamp()),
                "Expired session"
            );
            tx.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
            ensure!(chrono::Utc::now().timestamp() < expires, "Expired intent");
            tx.write_all(&bytes).await?;
            tx.finish()?;
            let response = receive(&mut rx).await?;
            ensure!(
                !self.auth.is_expired(chrono::Utc::now().timestamp()),
                "Expired session"
            );
            Ok(response)
        })
        .await?
    }
    pub async fn deliver(&self, intent: &SignedOfflineIntent, expires: i64) -> Result<bool> {
        let raw: String = self.request_until(&Packet::Intent(intent), expires).await?;
        Ok(serde_json::from_str::<serde_json::Value>(&raw)?["ok"] == true)
    }
    pub async fn apply(&self, value: &impl Serialize) -> Result<()> {
        ensure!(
            self.request::<_, bool>(value).await?,
            "Node rejected operation"
        );
        Ok(())
    }
}

// Mirror the externally tagged variants in popcorn-node's private peer::Packet.
// The wire representation uses variant names, not numeric discriminants.
#[derive(Serialize)]
enum Packet<'a> {
    Admin(&'a RemoteAdminCommand),
    Intent(&'a SignedOfflineIntent),
}
impl Link {
    pub async fn command(&self, cmd: &RemoteAdminCommand) -> Result<serde_json::Value> {
        let raw: String = self.request(&Packet::Admin(cmd)).await?;
        Ok(serde_json::from_str(&raw)?)
    }
    pub async fn execute(&self, cmd: &RemoteAdminCommand) -> Result<()> {
        ensure!(
            self.command(cmd).await?["ok"] == true,
            "Node rejected command"
        );
        Ok(())
    }
}

async fn send(tx: &mut iroh::endpoint::SendStream, v: &impl Serialize) -> Result<()> {
    let b = to_canonical_cbor(v)?;
    ensure!(b.len() <= MAX_FRAME, "Frame too large");
    tx.write_all(&(b.len() as u32).to_be_bytes()).await?;
    tx.write_all(&b).await?;
    Ok(())
}
async fn receive<T: Serialize + DeserializeOwned>(
    rx: &mut iroh::endpoint::RecvStream,
) -> Result<T> {
    let mut prefix = [0; 4];
    rx.read_exact(&mut prefix).await?;
    let n = u32::from_be_bytes(prefix) as usize;
    ensure!((1..=MAX_FRAME).contains(&n), "Invalid frame");
    let mut b = vec![0; n];
    rx.read_exact(&mut b).await?;
    Ok(decode_record(&b)?)
}

pub struct Admission {
    pub conn: Connection,
    pub evidence: BootstrapEvidence,
    pub joining: MlDsa65KeyPair,
}
impl Admission {
    pub async fn finish(
        self,
        root: &MlDsa65KeyPair,
    ) -> Result<(BootstrapEvidence, RosterTransition, RosterLease)> {
        let ticket: SignedInviteTicket = decode_record(&self.evidence.sealed)?;
        let previous = match self.evidence.transitions.last() {
            Some(t) => t.body.next.clone(),
            None => self.evidence.genesis.initial_roster()?,
        };
        let proof = self.joining.sign(
            &to_canonical_cbor(&(ticket.body.nonce, &root.public))?,
            b"popcorn/node/admit/v1",
        )?;
        let (mut tx, mut rx) = self.conn.open_bi().await?;
        send(&mut tx, &(&root.public, proof)).await?;
        let (transition, mut lease): (RosterTransition, RosterLease) = receive(&mut rx).await?;
        transition.verify(&previous)?;
        let mut expected = previous.clone();
        expected.revision = expected.revision.checked_add(1).ok_or(PqcError::Rollback)?;
        ensure!(
            expected
                .members
                .insert(
                    root.public.member_id(&previous.collective_id),
                    MemberRoot {
                        generation: 1,
                        public_key: root.public.clone()
                    }
                )
                .is_none(),
            "Already admitted"
        );
        ensure!(
            transition.body.next == expected
                && transition.body.admission_nonce == Some(ticket.body.nonce)
                && transition.body.effective_at_unix <= chrono::Utc::now().timestamp(),
            "Invalid admission"
        );
        lease.vote(root)?;
        lease.verify_lease(
            &mut LeaseState {
                roster: &expected,
                revocation_set_digest: revocation_set_digest(&self.evidence.revocations)?,
                highest: None,
            },
            chrono::Utc::now().timestamp(),
        )?;
        send(&mut tx, &lease).await?;
        tx.finish()?;
        ensure!(receive::<bool>(&mut rx).await?, "Admission refused");
        Ok((self.evidence, transition, lease))
    }
}
