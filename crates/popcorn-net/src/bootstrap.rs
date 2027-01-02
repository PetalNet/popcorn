//! One capability per issuer, with a persistent first-claim and terminal decision.
//! Redemption proves possession. Admission and signing a new delegation remain
//! separate root-authorized operations.
use crate::{
    NetError, NetResult, POPCORN_BOOTSTRAP_ALPN,
    auth::{exporter, first_stream},
    now,
    protocol::{blob, read, write},
    require, verify_pqc_handshake,
};
use iroh::endpoint::{Connection, Side};
use popcorn_core::{sha256_bytes, to_canonical_cbor};
use popcorn_pqc::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha384};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};

const SMALL: usize = 16 * 1024;
const EVIDENCE_LIMIT: usize = 4 * 1024 * 1024;
const ISSUER: &[u8] = b"popcorn/v1/bootstrap-issuer";
const JOIN: &[u8] = b"popcorn/v1/bootstrap-join";
const RECEIPT: &[u8] = b"popcorn/v1/bootstrap-redeemed";

#[derive(Serialize, Deserialize)]
pub struct BootstrapEvidence {
    #[serde(with = "blob")]
    pub sealed: Vec<u8>,
    pub genesis: CollectiveGenesis,
    pub transitions: Vec<RosterTransition>,
    pub delegation: NodeDelegation,
    pub revocations: Vec<NodeDelegationRevocation>,
}

struct Policy {
    nonce: [u8; 32],
    confirm: bool,
    intended: Option<[u8; 32]>,
}
impl BootstrapEvidence {
    fn verify(&self, qr: &QrCommitment) -> NetResult<Policy> {
        let time = now();
        require(
            self.transitions.len() <= 128
                && qr.genesis_commitment == self.genesis.genesis_commitment_sha256()?
                && object_commitment(&self.sealed) == qr.object_commitment,
        )?;
        let mut roster = self.genesis.initial_roster()?;
        for t in &self.transitions {
            t.verify(&roster)?;
            require(t.body.effective_at_unix <= time)?;
            roster = t.body.next.clone();
        }
        qr.verify_object(&self.genesis, &roster, &self.sealed, time)?;
        self.delegation.verify(&roster, time, &self.revocations)?;
        let d = &self.delegation.body;
        require(
            d.scope == DelegationScope::BootstrapIssuer
                && (d.lan_endpoint_id == qr.bootstrap_endpoint_id
                    || d.wan_endpoint_id == Some(qr.bootstrap_endpoint_id)),
        )?;
        let (issuer, node, policy) = match qr.purpose {
            QrPurpose::InviteTicket => {
                let ticket: SignedInviteTicket = decode_record(&self.sealed)?;
                let b = ticket.body;
                (
                    b.issuer,
                    b.bootstrap_node_id,
                    Policy {
                        nonce: b.nonce,
                        confirm: b.confirm_on_redeem,
                        intended: b.intended_member_pk_hash,
                    },
                )
            }
            QrPurpose::WorkerPairing | QrPurpose::MobileAdminRemote => {
                let offer: SignedPairingOffer = decode_record(&self.sealed)?;
                let b = offer.body;
                (
                    b.issuer,
                    b.admin_device_id,
                    Policy {
                        nonce: b.nonce,
                        confirm: true,
                        intended: None,
                    },
                )
            }
        };
        require(node == d.node_id && issuer.issuer_member_id == d.issuer.issuer_member_id)?;
        Ok(policy)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RedemptionState {
    Issued,
    Pending,
    Redeemed,
    Cancelled,
}

pub struct BootstrapIssuer {
    dir: PathBuf,
    evidence: BootstrapEvidence,
    key: MlDsa65KeyPair,
    policy: Policy,
    lookup: [u8; 32],
    proof_key: [u8; 32],
    purpose: QrPurpose,
    endpoint: [u8; 32],
    commitment: [u8; 32],
    expires: u64,
}
impl BootstrapIssuer {
    /// Use the same private, durable directory for every issuance and restart.
    /// Atomic exclusive creation serializes claims even across issuer processes.
    pub fn new(
        qr: &QrCommitment,
        evidence: BootstrapEvidence,
        key: MlDsa65KeyPair,
        state_dir: &Path,
    ) -> NetResult<Self> {
        let policy = evidence.verify(qr)?;
        require(key.public == evidence.delegation.body.node_ml_dsa_pk)?;
        let dir = state_dir.join(hex::encode(policy.nonce));
        fs::create_dir_all(&dir)?;
        #[cfg(unix)]
        File::open(state_dir)?.sync_all()?;
        Ok(Self {
            dir,
            evidence,
            key,
            policy,
            lookup: derive_bootstrap_lookup_id(&qr.bootstrap_secret),
            proof_key: derive_bootstrap_proof_key(&qr.bootstrap_secret, &qr.object_commitment),
            purpose: qr.purpose,
            endpoint: qr.bootstrap_endpoint_id,
            commitment: qr.object_commitment,
            expires: qr.expires_at_unix,
        })
    }
    fn record(&self, name: &str, data: &[u8]) -> NetResult<()> {
        let mut file = File::create_new(self.dir.join(name)).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                NetError::Consumed
            } else {
                NetError::Io(e)
            }
        })?;
        file.write_all(data)?;
        file.sync_all()?;
        #[cfg(unix)]
        File::open(&self.dir)?.sync_all()?;
        Ok(())
    }
    pub fn state(&self) -> NetResult<RedemptionState> {
        let decision = self.dir.join("decision");
        if decision.try_exists()? {
            // A torn decision fails closed.
            return Ok(if fs::read(decision)? == b"redeemed" {
                RedemptionState::Redeemed
            } else {
                RedemptionState::Cancelled
            });
        }
        Ok(if self.dir.join("claim").try_exists()? {
            RedemptionState::Pending
        } else {
            RedemptionState::Issued
        })
    }
    pub fn cancel(&self) -> NetResult<()> {
        self.record("decision", b"cancelled")
    }
    fn check_time(&self) -> NetResult<()> {
        let time = now();
        require(
            time >= 0
                && (time as u64) < self.expires
                && time < self.evidence.delegation.body.expires_at_unix,
        )
    }
}

struct Binding {
    transcript: Vec<u8>,
    key: [u8; 32],
}
impl Binding {
    fn new(
        conn: &Connection,
        issuer: [u8; 32],
        joiner: [u8; 32],
        challenges: ([u8; 32], [u8; 32]),
        purpose: QrPurpose,
        commitment: [u8; 32],
        key: [u8; 32],
    ) -> NetResult<Self> {
        let t = to_canonical_cbor(&(
            POPCORN_BOOTSTRAP_ALPN,
            joiner,
            issuer,
            challenges,
            purpose as u8,
            commitment,
        ))?;
        let e = exporter(conn, b"EXPORTER-Popcorn-Bootstrap-v1", &t)?;
        Ok(Self {
            transcript: to_canonical_cbor(&(t, e))?,
            key,
        })
    }
    fn tag(&self, role: ProofRole) -> [u8; 32] {
        bootstrap_proof_tag(&self.key, role, &self.transcript)
    }
    fn check(&self, role: ProofRole, tag: [u8; 32]) -> NetResult<()> {
        require(verify_bootstrap_proof(
            &self.key,
            role,
            &self.transcript,
            &tag,
        ))
    }
    fn issuer_message(&self, evidence: &BootstrapEvidence) -> NetResult<Vec<u8>> {
        let digest = Sha384::digest(to_canonical_cbor(evidence)?);
        Ok(to_canonical_cbor(&(&self.transcript, digest.as_slice()))?)
    }
    fn claim(&self, policy: &Policy, pk: &MlDsa65PublicKey) -> NetResult<Vec<u8>> {
        require(
            policy
                .intended
                .is_none_or(|hash| hash == sha256_bytes(&pk.0)),
        )?;
        Ok(to_canonical_cbor(&(&self.transcript, policy.nonce, pk))?)
    }
}

async fn bounded<T>(conn: &Connection, f: impl Future<Output = NetResult<T>>) -> NetResult<T> {
    let result = tokio::time::timeout(Duration::from_secs(60), async {
        verify_pqc_handshake(conn, POPCORN_BOOTSTRAP_ALPN)?;
        f.await
    })
    .await
    .unwrap_or(Err(NetError::Timeout));
    if result.is_err() {
        conn.close(1u32.into(), b"bootstrap failed")
    }
    result
}

/// The confirmation hook receives the verified joining key. It is mandatory
/// for pairing and for tickets with Confirm on Redeem.
pub async fn serve_bootstrap_stream(
    conn: &Connection,
    issuer: &BootstrapIssuer,
    confirm: impl FnOnce(&MlDsa65PublicKey) -> bool,
) -> NetResult<MlDsa65PublicKey> {
    bounded(conn, async {
        require(conn.side() == Side::Server)?;
        issuer.check_time()?;
        if issuer.state()? != RedemptionState::Issued {
            return Err(NetError::Consumed);
        }
        let (mut tx, mut rx) = first_stream(conn).await?;
        let ((lookup, client), _): (([u8; 32], [u8; 32]), _) = read(&mut rx, SMALL).await?;
        require(lookup == issuer.lookup)?;
        let server = generate_bootstrap_secret()?;
        require(client != server)?;
        let binding = Binding::new(
            conn,
            issuer.endpoint,
            *conn.remote_id().as_bytes(),
            (client, server),
            issuer.purpose,
            issuer.commitment,
            issuer.proof_key,
        )?;
        write(&mut tx, &server, SMALL).await?;
        binding.check(ProofRole::Dialer, read(&mut rx, SMALL).await?.0)?;
        write(&mut tx, &binding.tag(ProofRole::Listener), SMALL).await?;
        let proof = issuer
            .key
            .sign(&binding.issuer_message(&issuer.evidence)?, ISSUER)?;
        write(&mut tx, &(&issuer.evidence, proof), EVIDENCE_LIMIT).await?;
        let ((pk, sig), _): ((MlDsa65PublicKey, MlDsa65Signature), _) =
            read(&mut rx, SMALL).await?;
        rx.read_to_end(0).await.map_err(|_| NetError::Frame)?;
        let claim = binding.claim(&issuer.policy, &pk)?;
        pk.verify(&claim, JOIN, &sig)?;
        issuer.check_time()?;
        if issuer.state()? != RedemptionState::Issued {
            return Err(NetError::Consumed);
        }
        issuer.record(
            "claim",
            &to_canonical_cbor(&(conn.remote_id().as_bytes(), &pk))?,
        )?;
        if issuer.policy.confirm && !confirm(&pk) {
            issuer.cancel()?;
            return Err(NetError::Unauthorized);
        }
        issuer.check_time()?;
        let receipt = issuer.key.sign(&claim, RECEIPT)?;
        issuer.record("decision", b"redeemed")?;
        write(&mut tx, &receipt, SMALL).await?;
        tx.finish().map_err(|_| NetError::Transport)?;
        Ok(pk)
    })
    .await
}

/// Pass the exact binary QR and the joining endpoint's local ID.
pub async fn redeem_bootstrap_qr(
    conn: &Connection,
    local: iroh::EndpointId,
    bytes: &[u8],
    joining: &MlDsa65KeyPair,
) -> NetResult<BootstrapEvidence> {
    bounded(conn, async {
        let qr = QrCommitment::decode(bytes)?;
        require(
            conn.side() == Side::Client
                && qr.bootstrap_endpoint_id == *conn.remote_id().as_bytes()
                && qr.expires_at_unix > now() as u64,
        )?;
        let (mut tx, mut rx) = first_stream(conn).await?;
        let client = generate_bootstrap_secret()?;
        write(
            &mut tx,
            &(derive_bootstrap_lookup_id(&qr.bootstrap_secret), client),
            SMALL,
        )
        .await?;
        let (server, _) = read(&mut rx, SMALL).await?;
        require(client != server)?;
        let binding = Binding::new(
            conn,
            qr.bootstrap_endpoint_id,
            *local.as_bytes(),
            (client, server),
            qr.purpose,
            qr.object_commitment,
            derive_bootstrap_proof_key(&qr.bootstrap_secret, &qr.object_commitment),
        )?;
        write(&mut tx, &binding.tag(ProofRole::Dialer), SMALL).await?;
        binding.check(ProofRole::Listener, read(&mut rx, SMALL).await?.0)?;
        let ((evidence, proof), _): ((BootstrapEvidence, MlDsa65Signature), _) =
            read(&mut rx, EVIDENCE_LIMIT).await?;
        let policy = evidence.verify(&qr)?;
        let pk = &evidence.delegation.body.node_ml_dsa_pk;
        pk.verify(&binding.issuer_message(&evidence)?, ISSUER, &proof)?;
        let claim = binding.claim(&policy, &joining.public)?;
        write(
            &mut tx,
            &(&joining.public, joining.sign(&claim, JOIN)?),
            SMALL,
        )
        .await?;
        tx.finish().map_err(|_| NetError::Transport)?;
        let (receipt, _) = read(&mut rx, SMALL).await?;
        pk.verify(&claim, RECEIPT, &receipt)?;
        rx.read_to_end(0).await.map_err(|_| NetError::Frame)?;
        Ok(evidence)
    })
    .await
}

/// Sent on a fresh stream after the phone receives a verified redemption receipt.
#[derive(Serialize, Deserialize)]
pub struct PhoneGrant {
    pub admin: NodeDelegation,
    pub lease: RosterLease,
    pub home: Vec<(NodeDelegation, iroh::EndpointAddr)>,
    pub read_only_peers: Vec<(NodeDelegation, iroh::EndpointAddr)>,
}
