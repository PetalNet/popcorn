use crate::session::MobileSessionManager;
use anyhow::{Result, ensure};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use flutter_rust_bridge::frb;
use popcorn_pqc::{QrCommitment, QrPurpose};
use tokio::sync::Mutex;

static SESSION: Mutex<Option<MobileSessionManager>> = Mutex::const_new(None);

#[frb]
#[derive(Debug, PartialEq, Eq)]
pub enum QrClassification {
    InviteTicket,
    WorkerPairing,
    MobileAdminRemote,
}

#[frb]
pub struct MobileSnapshot {
    pub cache_used_bytes: u32,
    pub cache_budget_bytes: u32,
    pub role: Option<String>,
    pub nodes_json: String,
    pub pending_json: String,
    pub collective: String,
    pub members: Vec<String>,
    pub direct_peer: bool,
}

#[frb]
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Action {
    StopNow,
    Pause2h,
    Resume,
    UpdateQuietHours,
    AcceptModelRequest,
    RevokeNodeDelegation,
    IssueInviteTicket,
    VoteRosterRemoval,
    ConfigureWebhook,
    UpdateQuota,
    UpdateProfile,
    RequestModel,
}

#[frb]
pub struct Command {
    pub action: Action,
    pub value: String,
    pub collective: String,
    pub sha256: String,
    pub count: u32,
    pub override_claim: bool,
    pub biometric_proof_token: Vec<u8>,
}
#[frb]
#[derive(Default)]
pub struct CommandReply {
    pub pending: bool,
    pub ticket: Option<Vec<u8>>,
    pub signed_record: Option<Vec<u8>>,
}

pub(crate) fn decode(payload: &str) -> Result<QrCommitment> {
    if payload.len() == 146 {
        return Ok(QrCommitment::decode(payload.as_bytes())?);
    }
    ensure!(payload.len() <= 292, "Invalid QR length");
    if let Ok(bytes) = URL_SAFE_NO_PAD
        .decode(payload)
        .or_else(|_| STANDARD.decode(payload))
    {
        return Ok(QrCommitment::decode(&bytes)?);
    }
    let bytes = payload
        .chars()
        .map(|c| u8::try_from(c as u32))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(QrCommitment::decode(&bytes)?)
}

#[frb]
pub fn decode_and_classify_qr(qr_bytes_or_b64: String) -> Result<QrClassification> {
    Ok(match decode(&qr_bytes_or_b64)?.purpose {
        QrPurpose::InviteTicket => QrClassification::InviteTicket,
        QrPurpose::WorkerPairing => QrClassification::WorkerPairing,
        QrPurpose::MobileAdminRemote => QrClassification::MobileAdminRemote,
    })
}

async fn manager() -> Result<tokio::sync::MappedMutexGuard<'static, MobileSessionManager>> {
    tokio::sync::MutexGuard::try_map(SESSION.lock().await, Option::as_mut)
        .map_err(|_| anyhow::anyhow!("Hardware keystore unavailable"))
}

#[frb]
pub async fn initialize_session(
    keystore_alias: String,
    storage_dir: String,
    hardware_secret: Vec<u8>,
) -> Result<()> {
    let mut lock = SESSION.lock().await;
    *lock = Some(
        MobileSessionManager::open(keystore_alias, storage_dir.into(), hardware_secret).await?,
    );
    Ok(())
}
#[frb]
pub async fn pair_mobile_admin_remote(
    qr_payload: String,
    keystore_alias: String,
    peer_addr: String,
) -> Result<()> {
    let qr = decode(&qr_payload)?;
    ensure!(
        qr.purpose == QrPurpose::MobileAdminRemote,
        "Expected Pair Phone QR"
    );
    manager().await?.pair(qr, &keystore_alias, &peer_addr).await
}
#[frb]
pub async fn redeem_invite_ticket(qr_payload: String, peer_addr: String) -> Result<()> {
    let qr = decode(&qr_payload)?;
    ensure!(
        qr.purpose == QrPurpose::InviteTicket,
        "Expected Invite Ticket"
    );
    manager().await?.redeem(qr, &peer_addr).await
}
#[frb]
pub async fn complete_invite_admission(biometric_proof_token: Vec<u8>) -> Result<()> {
    manager()
        .await?
        .complete_admission(&biometric_proof_token)
        .await
}
#[frb]
pub async fn promote_to_admin_device(
    biometric_proof_token: Vec<u8>,
    recovery_phrase_24_words: String,
) -> Result<()> {
    manager()
        .await?
        .promote(&biometric_proof_token, &recovery_phrase_24_words)
}
#[frb]
pub async fn execute_remote_command(
    node_id: String,
    command: Command,
    node_online: bool,
    now_unix: i64,
) -> Result<CommandReply> {
    if !node_online && command.action == Action::StopNow {
        anyhow::bail!("cannot queue Stop Now for offline Node")
    }
    let mut session = manager().await?;
    let now = chrono::Utc::now().timestamp();
    ensure!(now.abs_diff(now_unix) <= 60, "Stale command");
    session.execute(&node_id, command, node_online, now).await
}
#[frb]
pub async fn configure_webhook(node_id: String, webhook_url: String) -> Result<()> {
    crate::session::validate_webhook(&webhook_url)?;
    manager().await?.configure(&node_id, &webhook_url).await
}
#[frb]
pub async fn network_change() -> Result<()> {
    manager().await?.endpoint.network_change().await;
    Ok(())
}
#[frb]
pub async fn snapshot(days: u32) -> Result<MobileSnapshot> {
    ensure!(matches!(days, 7 | 30 | 90), "Invalid rollup");
    manager().await?.snapshot(days).await
}
