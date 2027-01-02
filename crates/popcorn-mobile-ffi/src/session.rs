use crate::{
    api::*,
    transport::{self, Grant, Link},
};
use anyhow::{Context, Result, bail, ensure};
use chrono::Utc;
use popcorn_core::{NodeId, QuietHoursSchedule, QuietWindow, RequestId, to_canonical_cbor};
use popcorn_net::{
    self as net, OfflineIntent, PeerAuthContext, RemoteAdminCommand as Remote, SignedOfflineIntent,
};
use popcorn_pqc::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
};

const BUDGET: usize = 16 * 1024 * 1024;
const TTL: i64 = 900;
const STORAGE_DOMAIN: &[u8] = b"popcorn/mobile/state/v1";
fn now() -> i64 {
    Utc::now().timestamp()
}

#[derive(Default)]
struct MobileThinCache {
    entries: VecDeque<(String, Vec<u8>)>,
    used: usize,
}
impl MobileThinCache {
    fn take(&mut self, k: &str) -> Option<Vec<u8>> {
        let i = self.entries.iter().position(|(key, _)| key == k)?;
        let (_, v) = self.entries.remove(i)?;
        self.used -= v.len();
        Some(v)
    }
    fn get(&mut self, k: &str) -> Option<&[u8]> {
        let v = self.take(k)?;
        self.used += v.len();
        self.entries.push_back((k.into(), v));
        Some(&self.entries.back()?.1)
    }
    fn put(&mut self, k: String, v: Vec<u8>) -> Result<()> {
        ensure!(v.len() <= BUDGET, "Entry exceeds 16 MiB");
        self.take(&k);
        while self.used + v.len() > BUDGET {
            self.used -= self.entries.pop_front().unwrap().1.len();
        }
        self.used += v.len();
        self.entries.push_back((k, v));
        Ok(())
    }
}

#[derive(Debug, PartialEq)]
enum MobileRole {
    AdminRemote {
        delegation_serial: u64,
        expires_at_unix: i64,
    },
    PromotedAdminDevice {
        biometric_verified: bool,
    },
}

#[derive(Serialize, Deserialize)]
struct Pending {
    id: NodeId,
    action: Action,
    value: String,
    issued: i64,
    intent: SignedOfflineIntent,
}
impl Pending {
    fn live(&self, time: i64) -> bool {
        (0..TTL).contains(&time.saturating_sub(self.issued))
    }
    fn sign(
        ctx: &PeerAuthContext,
        id: NodeId,
        cmd: &Command,
        remote: Remote,
        time: i64,
    ) -> Result<Self> {
        ensure!(
            matches!(
                remote,
                Remote::UpdateQuietHours(_) | Remote::AcceptModelRequest { .. }
            ),
            "Cannot queue command"
        );
        let intent = SignedOfflineIntent::sign(
            OfflineIntent {
                collective_id: ctx.collective_id,
                sender: ctx.node_id,
                target: id,
                nonce: generate_bootstrap_secret()?,
                issued_at_unix: time,
                ttl: TTL as u64,
                command: remote,
            },
            &ctx.key,
        )?;
        Ok(Self {
            id,
            action: cmd.action,
            value: cmd.value.clone(),
            issued: time,
            intent,
        })
    }
}
#[derive(Serialize, Deserialize)]
struct State {
    bootstrap: NodeDelegation,
    roster: Roster,
    grant: Grant,
    revocations: Vec<NodeDelegationRevocation>,
    genesis: [u8; 32],
    pending: Vec<Pending>,
    root: Option<EncryptedKeyfile>,
}
impl State {
    fn save(&self, path: &Path, key: &MlDsa65KeyPair) -> Result<()> {
        let bytes = to_canonical_cbor(self)?;
        let signature = key.sign(&bytes, STORAGE_DOMAIN)?;
        let tmp = path.with_extension("tmp");
        let sealed = to_canonical_cbor(&(self, signature))?;
        ensure!(sealed.len() <= BUDGET, "Session too large");
        fs::write(&tmp, sealed)?;
        fs::rename(tmp, path)?;
        Ok(())
    }
    fn role(&self, verified: bool) -> MobileRole {
        let d = &self.grant.admin.body;
        if self.root.is_some() {
            MobileRole::PromotedAdminDevice {
                biometric_verified: verified,
            }
        } else {
            MobileRole::AdminRemote {
                delegation_serial: d.serial,
                expires_at_unix: d.expires_at_unix,
            }
        }
    }
    fn member(&self) -> popcorn_core::MemberId {
        self.grant.admin.body.issuer.issuer_member_id
    }
    fn check(&self, pk: &MlDsa65PublicKey, endpoint: iroh::EndpointId, time: i64) -> Result<()> {
        let d = &self.grant.admin.body;
        self.grant
            .admin
            .verify(&self.roster, time, &self.revocations)?;
        ensure!(
            d.scope == DelegationScope::AdminRemote
                && d.node_ml_dsa_pk == *pk
                && (d.lan_endpoint_id == *endpoint.as_bytes()
                    || d.wan_endpoint_id == Some(*endpoint.as_bytes())),
            "Invalid admin delegation"
        );
        ensure!(!self.grant.home.is_empty(), "No home Nodes");
        for (worker, addr) in &self.grant.home {
            let b = &worker.body;
            ensure!(
                b.issuer.issuer_member_id == self.member()
                    && b.scope == DelegationScope::Worker
                    && (b.lan_endpoint_id == *addr.id.as_bytes()
                        || b.wan_endpoint_id == Some(*addr.id.as_bytes())),
                "Invalid home Node"
            );
        }
        Ok(())
    }
    fn root_key(&self, secret: &RecoverySecret) -> Result<MlDsa65KeyPair> {
        let issuer = self.roster.issuer(self.member())?;
        let key = secret.derive_collective_root(&issuer.collective_id, issuer.generation);
        ensure!(
            key.public == self.roster.members[&self.member()].public_key,
            "Recovery phrase does not match Member"
        );
        Ok(key)
    }
    fn authorize(&self, proof: &[u8]) -> Result<MlDsa65KeyPair> {
        ensure!(proof.len() == 32, "Biometric proof required");
        let file = self
            .root
            .as_ref()
            .context("Promote to Admin Device first")?;
        let (secret, _) = file.open(proof)?;
        ensure!(
            self.role(true)
                == MobileRole::PromotedAdminDevice {
                    biometric_verified: true
                },
            "Unauthorized"
        );
        self.root_key(&secret)
    }
}

pub struct MobileSessionManager {
    alias: String,
    path: PathBuf,
    pub endpoint: iroh::Endpoint,
    seed: [u8; 32],
    admission: Option<transport::Admission>,
    state: Option<State>,
    cache: MobileThinCache,
}
impl Drop for MobileSessionManager {
    fn drop(&mut self) {
        self.seed.fill(0)
    }
}

impl MobileSessionManager {
    pub async fn open(alias: String, dir: PathBuf, secret: Vec<u8>) -> Result<Self> {
        ensure!(
            matches!(
                alias.as_str(),
                "StrongBox/popcorn-v1" | "SecureEnclave/popcorn-v1"
            ) && dir.is_absolute(),
            "Invalid hardware handle"
        );
        let seed: [u8; 32] = secret
            .try_into()
            .map_err(|_| anyhow::anyhow!("Invalid hardware secret"))?;
        fs::create_dir_all(&dir).context("create session storage directory")?;
        let path = dir.join("session.cbor");
        let endpoint = net::bind_pqc_endpoint(net::PqcEndpointConfig {
            secret_key: iroh::SecretKey::from_bytes(&derive(&seed, b"endpoint")),
            relay_mode: iroh::RelayMode::Default,
            enable_mdns_lan: true,
            alpns: vec![],
        })
        .await
        .context("bind PQC network endpoint")?;
        let mut manager = Self {
            alias,
            path,
            endpoint,
            seed,
            admission: None,
            state: None,
            cache: Default::default(),
        };
        if manager.path.try_exists()? {
            let (state, sig): (State, MlDsa65Signature) = decode_record(&fs::read(&manager.path)?)?;
            manager
                .key()
                .public
                .verify(&to_canonical_cbor(&state)?, STORAGE_DOMAIN, &sig)?;
            manager.state = Some(state);
        }
        Ok(manager)
    }
    fn key(&self) -> MlDsa65KeyPair {
        MlDsa65KeyPair::from_seed(&derive(&self.seed, b"admin-remote"))
    }
    fn context(&self) -> Result<PeerAuthContext> {
        let s = self.state.as_ref().context("Pair this phone first")?;
        let key = self.key();
        s.check(&key.public, self.endpoint.id(), now())?;
        Ok(PeerAuthContext {
            key,
            endpoint_id: self.endpoint.id(),
            node_id: s.grant.admin.body.node_id,
            collective_id: s.roster.collective_id,
            delegation: s.grant.admin.clone(),
            lease: s.grant.lease.clone(),
            roster: s.roster.clone(),
            revocations: s.revocations.clone(),
            blocked_members: Default::default(),
            blocked_nodes: Default::default(),
            is_own_node_check: true,
        })
    }
    pub async fn pair(&mut self, qr: QrCommitment, alias: &str, peer: &str) -> Result<()> {
        ensure!(
            alias == self.alias && qr.purpose == QrPurpose::MobileAdminRemote,
            "Wrong hardware handle or QR"
        );
        let key = self.key();
        let (conn, e) = transport::bootstrap(&self.endpoint, &qr, peer, &key).await?;
        let grant = transport::grant(&conn).await?;
        let mut roster = e.genesis.initial_roster()?;
        for t in e.transitions {
            t.verify(&roster)?;
            roster = t.body.next;
        }
        let state = State {
            bootstrap: e.delegation.clone(),
            roster,
            grant,
            revocations: e.revocations,
            genesis: qr.genesis_commitment,
            root: None,
            pending: vec![],
        };
        ensure!(
            state.member() == e.delegation.body.issuer.issuer_member_id,
            "Wrong issuer"
        );
        state.check(&key.public, self.endpoint.id(), now())?;
        for (worker, _) in state.grant.home.iter().chain(&state.grant.read_only_peers) {
            worker.verify(&state.roster, now(), &state.revocations)?;
        }
        state.grant.lease.verify_lease(
            &mut LeaseState {
                roster: &state.roster,
                revocation_set_digest: net::revocation_set_digest(&state.revocations)?,
                highest: None,
            },
            now(),
        )?;
        state.save(&self.path, &key)?;
        self.state = Some(state);
        self.cache = Default::default();
        Ok(())
    }
    pub async fn redeem(&mut self, qr: QrCommitment, peer: &str) -> Result<()> {
        ensure!(
            qr.purpose == QrPurpose::InviteTicket,
            "Expected Invite Ticket"
        );
        let key = MlDsa65KeyPair::from_seed(&derive(&self.seed, &qr.genesis_commitment));
        self.admission = None;
        let (conn, evidence) = transport::bootstrap(&self.endpoint, &qr, peer, &key).await?;
        self.admission = Some(transport::Admission {
            conn,
            evidence,
            joining: key,
        });
        Ok(())
    }
    pub async fn complete_admission(&mut self, proof: &[u8]) -> Result<()> {
        ensure!(proof.len() == 32, "Biometric confirmation required");
        let admission = self
            .admission
            .take()
            .context("Scan an Invite Ticket first")?;
        let id = admission.evidence.genesis.body.collective_id;
        let root = if let Some(file) = self.state.as_ref().and_then(|s| s.root.as_ref()) {
            file.open(proof)?.0.derive_collective_root(&id, 1)
        } else {
            // The biometric key, separate from the delegated phone key, scopes
            // this new membership to the device. No recovery seed is imported.
            let mut h = Sha256::new();
            h.update(b"popcorn/mobile/member/v1");
            h.update(proof);
            h.update(id.as_bytes());
            MlDsa65KeyPair::from_seed(&h.finalize().into())
        };
        let accepted =
            tokio::time::timeout(std::time::Duration::from_secs(45), admission.finish(&root))
                .await??;
        fs::write(
            self.path.with_file_name(format!("admission-{id}")),
            to_canonical_cbor(&accepted)?,
        )?;
        Ok(())
    }
    pub fn promote(&mut self, proof: &[u8], phrase: &str) -> Result<()> {
        ensure!(proof.len() == 32, "Biometric proof required");
        let secret = RecoverySecret::from_mnemonic(phrase)?;
        let ctx = self.context()?;
        let s = self.state.as_mut().context("Pair first")?;
        s.root_key(&secret)?;
        let manifest = RecoveryManifest {
            collective_id: ctx.collective_id,
            generation: s.roster.issuer(s.member())?.generation,
            pinned_genesis_digest: s.roster.genesis_digest,
        };
        let old = s
            .root
            .replace(EncryptedKeyfile::seal(&secret, &[manifest], proof)?);
        if let Err(e) = s.save(&self.path, &ctx.key) {
            s.root = old;
            return Err(e);
        }
        Ok(())
    }
    async fn link(&self, ctx: &PeerAuthContext, id: NodeId) -> Result<Link> {
        let peer = self
            .state
            .as_ref()
            .context("Pair first")?
            .grant
            .home
            .iter()
            .find(|p| p.0.body.node_id == id)
            .context("Unknown Node")?;
        Link::connect(&self.endpoint, ctx, peer).await
    }
    pub async fn configure(&self, id: &str, url: &str) -> Result<()> {
        validate_webhook(url)?;
        self.link(&self.context()?, id.parse()?)
            .await?
            .apply(&("configureWebhook", url))
            .await
    }
    pub async fn execute(
        &mut self,
        id: &str,
        cmd: Command,
        online: bool,
        time: i64,
    ) -> Result<CommandReply> {
        let ctx = self.context()?;
        let id: NodeId = id.parse()?;
        let s = self.state.as_mut().context("Pair first")?;
        ensure!(
            s.grant.home.iter().any(|p| p.0.body.node_id == id),
            "Unknown Node"
        );
        let mut reply = CommandReply::default();
        if !online {
            ensure!(
                matches!(
                    cmd.action,
                    Action::UpdateQuietHours | Action::AcceptModelRequest
                ),
                "Cannot queue command"
            );
            let pending = Pending::sign(&ctx, id, &cmd, remote(&cmd)?, time)?;
            s.pending.retain(|p| p.live(time));
            ensure!(s.pending.len() < 256, "Too many pending intents");
            s.pending.push(pending);
            if let Err(e) = s.save(&self.path, &ctx.key) {
                s.pending.pop();
                return Err(e);
            }
            reply.pending = true;
            return Ok(reply);
        }
        let sensitive = matches!(
            cmd.action,
            Action::IssueInviteTicket | Action::VoteRosterRemoval | Action::RevokeNodeDelegation
        );
        let signed = if sensitive {
            Some(s.sign_admin(&cmd, time)?)
        } else {
            None
        };
        let link = self.link(&ctx, id).await?;
        if let Some((record, ticket)) = signed {
            link.apply(&(
                "adminRecord",
                cmd.action,
                &record,
                ticket.as_ref().map(|q| q.bootstrap_secret),
            ))
            .await?;
            reply.ticket = ticket.map(|q| q.encode().to_vec());
            reply.signed_record = Some(record);
            if cmd.action == Action::RevokeNodeDelegation {
                self.state = None;
                self.cache = Default::default();
                fs::remove_file(&self.path)?;
            }
        } else {
            match cmd.action {
                Action::ConfigureWebhook => {
                    validate_webhook(&cmd.value)?;
                    link.apply(&("configureWebhook", &cmd.value)).await?
                }
                Action::UpdateQuota | Action::UpdateProfile | Action::RequestModel => {
                    if cmd.action == Action::RequestModel {
                        ensure!(
                            cmd.collective == ctx.collective_id.to_string()
                                && (1..=5).contains(&cmd.count)
                                && !cmd.value.trim().is_empty(),
                            "Invalid request"
                        )
                    }
                    link.apply(&(cmd.action, cmd.value, cmd.collective, cmd.count))
                        .await?
                }
                _ => link.execute(&remote(&cmd)?).await?,
            }
        }
        Ok(reply)
    }
    pub async fn snapshot(&mut self, days: u32) -> Result<MobileSnapshot> {
        let mut out = MobileSnapshot {
            cache_used_bytes: self.cache.used as u32,
            cache_budget_bytes: BUDGET as u32,
            role: None,
            nodes_json: "[]".into(),
            pending_json: "[]".into(),
            collective: String::new(),
            members: vec![],
            direct_peer: false,
        };
        let Some(s) = self.state.as_mut() else {
            return Ok(out);
        };
        if now() >= s.grant.admin.body.expires_at_unix {
            return Ok(out);
        }
        let ctx = self.context()?;
        let s = self.state.as_mut().unwrap();
        out.role = Some(
            match s.role(false) {
                MobileRole::AdminRemote { .. } => "adminRemoteDelegation",
                MobileRole::PromotedAdminDevice { .. } => "promotedAdminDevice",
            }
            .into(),
        );
        out.collective = ctx.collective_id.to_string();
        out.members = s
            .roster
            .members
            .keys()
            .filter(|m| **m != s.member())
            .map(ToString::to_string)
            .collect();
        let mut nodes = vec![];
        let before = s.pending.len();
        s.pending.retain(|p| p.live(now()));
        for peer in &s.grant.home {
            let id = peer.0.body.node_id;
            let key = format!("{id}/{days}");
            let mut online = false;
            if let Ok(link) = Link::connect(&self.endpoint, &ctx, peer).await {
                let mut i = 0;
                while i < s.pending.len() {
                    let pending = &s.pending[i];
                    if pending.id == id
                        && pending.live(now())
                        && link
                            .deliver(&pending.intent, pending.issued + TTL)
                            .await
                            .unwrap_or(false)
                    {
                        s.pending.remove(i);
                    } else {
                        i += 1
                    }
                }
                if let Ok(mut status) = link.command(&Remote::QueryStatus).await
                    && status.is_object()
                {
                    if let Ok(usage) = link.command(&Remote::QueryUsageRollup).await {
                        status["usage"] = usage.get(format!("{days}d")).cloned().unwrap_or(usage);
                    }
                    self.cache.put(key.clone(), serde_json::to_vec(&status)?)?;
                    online = true;
                }
            }
            let data = self
                .cache
                .get(&key)
                .map(serde_json::from_slice::<Value>)
                .transpose()?
                .unwrap_or(json!({}));
            let forecast = availability(&data);
            nodes.push(json!({"id":id.to_string(),"name":peer.0.body.node_alias,"online":online,"data":data,"forecast":forecast}));
        }
        // Only request Collective visibility. Never send an admin command or
        // relay a pending intent to a fallback peer. The transport still
        // enforces its own same-Member restriction for AdminRemote.
        if nodes.iter().all(|n| n["online"] == false) {
            for peer in &s.grant.read_only_peers {
                if let Ok(link) = Link::connect(&self.endpoint, &ctx, peer).await
                    && let Ok(raw) = link
                        .request::<_, String>(&("collectiveVisibility", ctx.collective_id))
                        .await
                    && let Ok(view) = serde_json::from_str::<Value>(&raw)
                    && view["endpoints"].is_array()
                    && view["requests"].is_array()
                {
                    self.cache.put("collective".into(), raw.into_bytes())?;
                    for field in ["endpoints", "requests"] {
                        nodes[0]["data"][field] = view[field].clone();
                    }
                    out.direct_peer = true;
                    break;
                }
            }
        }
        s.pending.retain(|p| p.live(now()));
        if before != s.pending.len() {
            s.save(&self.path, &ctx.key)?
        }
        out.cache_used_bytes = self.cache.used as u32;
        out.nodes_json = serde_json::to_string(&nodes)?;
        out.pending_json = serde_json::to_string(
            &s.pending
                .iter()
                .map(|p| json!([p.id.to_string(), p.action, p.value, p.issued]))
                .collect::<Vec<_>>(),
        )?;
        Ok(out)
    }
}

// Compute the next-hour forecast locally from the Node's compact sample
// counts. Missing coverage stays unknown, including on a cold start.
fn availability(data: &Value) -> Option<f64> {
    use popcorn_store::{AvailabilityForecast, Observation};
    let samples = data.get("observations")?.as_array()?;
    let mut history = Vec::with_capacity(samples.len());
    for sample in samples {
        let (at_unix, state, samples) = serde_json::from_value(sample.clone()).ok()?;
        history.push(Observation {
            at_unix,
            state,
            samples,
        });
    }
    let schedule: QuietHoursSchedule =
        serde_json::from_value(data.get("schedule")?.clone()).ok()?;
    schedule.validate().ok()?;
    let zone =
        chrono::FixedOffset::east_opt(data.get("utcOffsetSeconds")?.as_i64()?.try_into().ok()?)?;
    AvailabilityForecast::new(Utc::now().with_timezone(&zone), schedule, &history)
        .forecast_for_horizon(3600)
        .probability
}

type AdminRecord = (Vec<u8>, Option<QrCommitment>);
impl State {
    fn sign_admin(&self, cmd: &Command, time: i64) -> Result<AdminRecord> {
        let root = self.authorize(&cmd.biometric_proof_token)?;
        let issuer = self.roster.issuer(self.member())?;
        if cmd.action != Action::RevokeNodeDelegation {
            ensure!(
                cmd.collective == self.roster.collective_id.to_string(),
                "Invalid Collective"
            );
        }
        Ok(match cmd.action {
            Action::VoteRosterRemoval => {
                let member = cmd.value.parse()?;
                let mut next = self.roster.clone();
                ensure!(
                    member != self.member() && next.members.remove(&member).is_some(),
                    "Invalid Member"
                );
                next.revision = next.revision.checked_add(1).context("Revision overflow")?;
                let mut vote = RosterTransition::new(TransitionBody {
                    previous_digest: self.roster.digest()?,
                    previous_revision: self.roster.revision,
                    next,
                    effective_at_unix: time,
                    admission_nonce: None,
                });
                vote.vote(&root)?;
                (vote.sealed_bytes()?, None)
            }
            Action::RevokeNodeDelegation => {
                let d = &self.grant.admin.body;
                let rev = NodeDelegationRevocation::sign(
                    RevocationBody {
                        issuer,
                        serial: d.serial,
                        node_id: d.node_id,
                        effective_revision: self.roster.revision,
                        accepted_through_seq: None,
                    },
                    &root,
                )?;
                (rev.sealed_bytes()?, None)
            }
            Action::IssueInviteTicket => {
                self.bootstrap
                    .verify(&self.roster, time, &self.revocations)?;
                let b = &self.bootstrap.body;
                let endpoint = b.wan_endpoint_id.unwrap_or(b.lan_endpoint_id);
                let secret = generate_bootstrap_secret()?;
                let ticket = SignedInviteTicket::sign(
                    InviteTicket::new(issuer, b.node_id, endpoint, &secret, time)?,
                    &root,
                )?;
                let record = ticket.sealed_bytes()?;
                let qr = QrCommitment {
                    purpose: QrPurpose::InviteTicket,
                    genesis_commitment: self.genesis,
                    bootstrap_endpoint_id: endpoint,
                    object_commitment: object_commitment(&record),
                    bootstrap_secret: secret,
                    expires_at_unix: ticket.body.expires_at_unix as u64,
                    contact_hint: ContactHint::None,
                };
                (record, Some(qr))
            }
            _ => bail!("Invalid admin command"),
        })
    }
}
fn derive(seed: &[u8; 32], domain: &[u8]) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"popcorn/mobile/v1")
        .chain_update(seed)
        .chain_update(domain)
        .finalize()
        .into()
}
pub fn validate_webhook(value: &str) -> Result<()> {
    if value.is_empty() {
        return Ok(());
    }
    ensure!(
        value.starts_with("https://")
            && !value.contains(['\\', '\r', '\n', '\t', ' '])
            && !value[8..].starts_with('/'),
        "Expected HTTPS"
    );
    // Parse only the authority so relay URL normalization cannot log a private topic.
    ensure!(!value.contains('#'), "Invalid webhook");
    let authority = value[8..]
        .split(['/', '?'])
        .next()
        .context("Invalid webhook")?;
    ensure!(!authority.contains('@'), "Unexpected credentials");
    let url = format!("https://{authority}/").parse::<iroh::RelayUrl>()?;
    ensure!(
        url.scheme() == "https"
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none(),
        "Invalid webhook"
    );
    Ok(())
}
fn minute(s: &str) -> Result<u16> {
    let (h, m) = s.split_once(':').context("Invalid time")?;
    let (h, m) = (h.parse::<u16>()?, m.parse::<u16>()?);
    ensure!(h < 24 && m < 60, "Invalid time");
    Ok(h * 60 + m)
}
fn remote(cmd: &Command) -> Result<Remote> {
    Ok(match cmd.action {
        Action::StopNow => Remote::StopNow,
        Action::Pause2h => Remote::PauseFor { seconds: 7200 },
        Action::Resume => Remote::Resume,
        Action::UpdateQuietHours => {
            let (a, b) = cmd.value.split_once(" – ").context("Invalid Quiet Hours")?;
            let (start_minute, end_minute) = (minute(a)?, minute(b)?);
            let schedule = QuietHoursSchedule {
                manual_pause: None,
                windows: (0..7)
                    .map(|day_of_week| QuietWindow {
                        day_of_week,
                        start_minute,
                        end_minute,
                    })
                    .collect(),
            };
            schedule.validate()?;
            Remote::UpdateQuietHours(schedule)
        }
        Action::AcceptModelRequest => {
            ensure!(
                !cmd.value.trim().is_empty()
                    && cmd.sha256.len() == 64
                    && hex::decode(&cmd.sha256).is_ok(),
                "Invalid Model Request"
            );
            Remote::AcceptModelRequest {
                request_id: RequestId::new(&cmd.value),
                sha256: cmd.sha256.clone(),
            }
        }
        _ => bail!("Invalid remote command"),
    })
}

#[cfg(test)]
mod tests;
