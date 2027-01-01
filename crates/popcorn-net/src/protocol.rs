use crate::{AuthenticatedSession, LanSession, NetError, NetResult, PeerAuthContext, now, require};
use iroh::endpoint::{RecvStream, SendStream};
use popcorn_core::*;
use popcorn_pqc::*;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const MAX_FRAME: usize = 4 * 1024 * 1024;
pub(crate) async fn write<T: Serialize>(
    tx: &mut SendStream,
    value: &T,
    max: usize,
) -> NetResult<usize> {
    let bytes = to_canonical_cbor(value)?;
    if bytes.len() > max {
        return Err(NetError::Frame);
    }
    let len = u32::try_from(bytes.len()).map_err(|_| NetError::Frame)?;
    tx.write_all(&len.to_be_bytes())
        .await
        .map_err(|_| NetError::Transport)?;
    tx.write_all(&bytes)
        .await
        .map_err(|_| NetError::Transport)?;
    Ok(bytes.len() + 4)
}
pub(crate) async fn read<T: DeserializeOwned + Serialize>(
    rx: &mut RecvStream,
    max: usize,
) -> NetResult<(T, usize)> {
    let mut prefix = [0; 4];
    rx.read_exact(&mut prefix)
        .await
        .map_err(|_| NetError::Transport)?;
    let len = u32::from_be_bytes(prefix) as usize;
    if len == 0 || len > max {
        return Err(NetError::Frame);
    }
    let mut bytes = vec![0; len];
    rx.read_exact(&mut bytes)
        .await
        .map_err(|_| NetError::Transport)?;
    Ok((decode_record(&bytes).map_err(|_| NetError::Frame)?, len + 4))
}

pub(crate) mod blob {
    use serde::{
        Deserializer, Serializer,
        de::{Error, Visitor},
    };
    pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(v)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        struct Bytes;
        impl<'de> Visitor<'de> for Bytes {
            type Value = Vec<u8>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("binary data")
            }
            fn visit_bytes<E: Error>(self, v: &[u8]) -> Result<Vec<u8>, E> {
                Ok(v.to_vec())
            }
        }
        d.deserialize_bytes(Bytes)
    }
}

fn digest48<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[u8; 48], D::Error> {
    blob::deserialize(d)?
        .try_into()
        .map_err(|_| serde::de::Error::custom("expected SHA-384 digest"))
}

#[derive(Serialize, Deserialize)]
pub struct WriterHead {
    pub writer: NodeId,
    pub epoch: u64,
    pub last_seq: u64,
    #[serde(serialize_with = "blob::serialize", deserialize_with = "digest48")]
    pub seal_digest: [u8; 48],
}

#[derive(Serialize, Deserialize)]
pub enum ControlMessage {
    PublishOffer(SignedAvailabilityOffer),
    SyncHeadVector(Vec<WriterHead>),
    FetchBatchRange {
        writer: NodeId,
        epoch: u64,
        from_seq: u64,
        to_seq: u64,
    },
    BatchResponse(Vec<SignedHistoryBatch>),
    PublishReceiptLeaf(UsageReceipt),
    PublishRevocation(NodeDelegationRevocation),
    PublishRosterLease(RosterLease),
    BroadcastModelRequest(SignedModelRequest),
    BroadcastFulfillmentClaim(SignedFulfillmentClaim),
}

// Deliberately no Debug or logging for inference data.
#[derive(Serialize, Deserialize)]
pub struct InferenceRequest {
    pub request_id: RequestId,
    pub binding_id: BindingId,
    pub workload_kind: WorkloadKind,
    #[serde(with = "blob")]
    pub payload_json_bytes: Vec<u8>,
    pub stream: bool,
}
#[derive(Serialize, Deserialize)]
pub enum InferenceFrame {
    KeepAlive,
    Chunk(#[serde(with = "blob")] Vec<u8>),
    Completed {
        input_tokens: u64,
        output_tokens: u64,
        compute_seconds: f64,
    },
    Interrupted(InterruptionPayload),
    Error(WireError),
}

#[derive(Clone, Serialize, Deserialize)]
pub enum RemoteAdminCommand {
    StopNow,
    PauseFor {
        seconds: u64,
    },
    Resume,
    UpdateQuietHours(QuietHoursSchedule),
    AcceptModelRequest {
        request_id: RequestId,
        sha256: String,
    },
    QueryStatus,
    QueryUsageRollup,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct OfflineIntent {
    pub collective_id: CollectiveId,
    pub sender: NodeId,
    pub target: NodeId,
    pub nonce: [u8; 32],
    pub issued_at_unix: i64,
    pub ttl: u64,
    pub command: RemoteAdminCommand,
}
impl Record for OfflineIntent {
    const CONTEXT: &'static str = "popcorn/v1/offline-intent";
}
impl OfflineIntent {
    fn validate(&self) -> NetResult<i64> {
        if matches!(self.command, RemoteAdminCommand::StopNow)
            || !(1..=900).contains(&self.ttl)
            || self.issued_at_unix < 0
        {
            return Err(NetError::Intent);
        }
        self.issued_at_unix
            .checked_add(self.ttl as i64)
            .ok_or(NetError::Intent)
    }
}
#[derive(Serialize, Deserialize)]
#[serde(try_from = "Signed<OfflineIntent>")]
pub struct SignedOfflineIntent(Signed<OfflineIntent>);
impl TryFrom<Signed<OfflineIntent>> for SignedOfflineIntent {
    type Error = NetError;
    fn try_from(value: Signed<OfflineIntent>) -> NetResult<Self> {
        value.body.validate()?;
        Ok(Self(value))
    }
}
impl SignedOfflineIntent {
    pub fn sign(body: OfflineIntent, key: &MlDsa65KeyPair) -> NetResult<Self> {
        body.validate()?;
        require(body.sender == key.public.node_id(&body.collective_id))?;
        let signature = key.sign(&body.signing_bytes()?, OfflineIntent::CONTEXT.as_bytes())?;
        Ok(Self(Signed { body, signature }))
    }
    /// The mailbox must consume the verified nonce once before dispatch.
    pub fn verify<'a>(
        &'a self,
        ctx: &PeerAuthContext,
        admin: &NodeDelegation,
        time: i64,
    ) -> NetResult<&'a OfflineIntent> {
        let b = &self.0.body;
        let end = b.validate()?;
        if time < b.issued_at_unix || time >= end {
            return Err(NetError::Expired);
        }
        admin.verify(&ctx.roster, time, &ctx.revocations)?;
        ctx.delegation.verify(&ctx.roster, time, &ctx.revocations)?;
        let member = admin.body.issuer.issuer_member_id;
        require(
            ctx.delegation.body.scope == DelegationScope::Worker
                && admin.body.scope == DelegationScope::AdminRemote
                && member == ctx.delegation.body.issuer.issuer_member_id
                && b.collective_id == ctx.roster.collective_id
                && b.target == ctx.delegation.body.node_id
                && b.sender == admin.body.node_id
                && b.issued_at_unix >= admin.body.issued_at_unix
                && !ctx.blocked_members.contains(&member)
                && !ctx.blocked_nodes.contains(&b.sender),
        )?;
        admin.body.node_ml_dsa_pk.verify(
            &b.signing_bytes()?,
            OfflineIntent::CONTEXT.as_bytes(),
            &self.0.signature,
        )?;
        Ok(b)
    }
}

impl AuthenticatedSession {
    async fn live<T>(&self, operation: impl Future<Output = NetResult<T>>) -> NetResult<T> {
        let remaining = self
            .expires_at_unix
            .saturating_mul(1000)
            .saturating_sub(chrono::Utc::now().timestamp_millis());
        if remaining <= 0 {
            self.close();
            return Err(NetError::Expired);
        }
        let result = tokio::time::timeout(
            std::time::Duration::from_millis(remaining as u64),
            operation,
        )
        .await;
        if self.is_expired(now()) || result.is_err() {
            self.close();
            return Err(NetError::Expired);
        }
        result.map_err(|_| NetError::Expired)?
    }
    async fn stream(&self, open: bool) -> NetResult<RpcStream<'_>> {
        self.live(async {
            let (tx, rx) = if open {
                self.conn.open_bi().await
            } else {
                self.conn.accept_bi().await
            }
            .map_err(|_| NetError::Transport)?;
            require(!rx.is_0rtt())?;
            Ok(RpcStream {
                session: self,
                tx,
                rx,
            })
        })
        .await
    }
    pub async fn open_rpc(&self) -> NetResult<RpcStream<'_>> {
        self.stream(true).await
    }
    pub async fn accept_rpc(&self) -> NetResult<RpcStream<'_>> {
        self.stream(false).await
    }
}

pub struct RpcStream<'a> {
    session: &'a AuthenticatedSession,
    tx: SendStream,
    rx: RecvStream,
}
mod sealed {
    pub trait Frame {}
}
pub trait RpcFrame: sealed::Frame + Serialize + DeserializeOwned {
    fn authorize(session: &AuthenticatedSession, _sending: bool) -> NetResult<()> {
        require(
            session.local_scope == DelegationScope::Worker
                && session.delegation.body.scope == DelegationScope::Worker,
        )
    }
}
impl sealed::Frame for InferenceRequest {}
impl RpcFrame for InferenceRequest {}
impl sealed::Frame for InferenceFrame {}
impl RpcFrame for InferenceFrame {}
impl sealed::Frame for ControlMessage {}
impl RpcFrame for ControlMessage {}
impl sealed::Frame for SignedOfflineIntent {}
impl RpcFrame for SignedOfflineIntent {
    fn authorize(s: &AuthenticatedSession, _sending: bool) -> NetResult<()> {
        require(s.is_own_node())
    }
}
impl sealed::Frame for RemoteAdminCommand {}
impl RpcFrame for RemoteAdminCommand {
    fn authorize(s: &AuthenticatedSession, sending: bool) -> NetResult<()> {
        let (sender, receiver) = if sending {
            (s.local_scope, s.delegation.body.scope)
        } else {
            (s.delegation.body.scope, s.local_scope)
        };
        require(
            s.is_own_node()
                && sender == DelegationScope::AdminRemote
                && receiver == DelegationScope::Worker,
        )
    }
}
impl RpcStream<'_> {
    pub async fn send<T: RpcFrame>(&mut self, value: &T) -> NetResult<()> {
        T::authorize(self.session, true)?;
        self.session
            .live(write(&mut self.tx, value, MAX_FRAME))
            .await?;
        Ok(())
    }
    pub async fn receive<T: RpcFrame>(&mut self) -> NetResult<T> {
        T::authorize(self.session, false)?;
        Ok(self.session.live(read(&mut self.rx, MAX_FRAME)).await?.0)
    }
    pub fn finish(&mut self) -> NetResult<()> {
        self.tx.finish().map_err(|_| NetError::Transport)
    }
}

pub const WEIGHT_CHUNK: usize = 64 * 1024;
fn check_hash(hash: Sha256, model: &ModelDescriptor) -> NetResult<()> {
    if hex::encode(hash.finalize()) != model.sha256 {
        return Err(NetError::Integrity);
    }
    Ok(())
}

pub async fn serve_lan_weight_transfer(
    session: &LanSession,
    model: &ModelDescriptor,
    mut input: impl AsyncRead + Unpin,
) -> NetResult<()> {
    model.validate()?;
    session.check_path()?;
    let s = &session.0;
    s.live(async {
        let mut rpc = s.accept_rpc().await?;
        let ((hash, size), _): ((String, u64), _) = read(&mut rpc.rx, 128).await?;
        require(hash == model.sha256 && size == model.size_bytes)?;
        let mut buf = vec![0; WEIGHT_CHUNK];
        let mut left = size;
        let mut digest = Sha256::new();
        while left > 0 {
            session.check_path()?;
            let n = left.min(WEIGHT_CHUNK as u64) as usize;
            input.read_exact(&mut buf[..n]).await?;
            digest.update(&buf[..n]);
            rpc.tx
                .write_all(&buf[..n])
                .await
                .map_err(|_| NetError::Transport)?;
            left -= n as u64;
        }
        if input.read(&mut buf[..1]).await? != 0 {
            rpc.tx.reset(1u32.into()).map_err(|_| NetError::Transport)?;
            return Err(NetError::Integrity);
        }
        rpc.finish()?;
        check_hash(digest, model)
    })
    .await
}

/// Write into a staging file. Publish it only after successful verification.
pub async fn fetch_lan_weight_transfer(
    session: &LanSession,
    model: &ModelDescriptor,
    mut output: impl AsyncWrite + Unpin,
) -> NetResult<()> {
    model.validate()?;
    session.check_path()?;
    let s = &session.0;
    s.live(async {
        let mut rpc = s.open_rpc().await?;
        write(&mut rpc.tx, &(&model.sha256, model.size_bytes), 128).await?;
        rpc.finish()?;
        let mut buf = vec![0; WEIGHT_CHUNK];
        let mut left = model.size_bytes;
        let mut digest = Sha256::new();
        while left > 0 {
            session.check_path()?;
            let n = left.min(WEIGHT_CHUNK as u64) as usize;
            rpc.rx
                .read_exact(&mut buf[..n])
                .await
                .map_err(|_| NetError::Integrity)?;
            digest.update(&buf[..n]);
            output.write_all(&buf[..n]).await?;
            left -= n as u64;
        }
        rpc.rx
            .read_to_end(0)
            .await
            .map_err(|_| NetError::Integrity)?;
        check_hash(digest, model)?;
        output.flush().await?;
        Ok(())
    })
    .await
}
