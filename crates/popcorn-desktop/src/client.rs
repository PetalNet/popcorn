use crate::services::{self, UpdateState};
use crate::state::*;
use anyhow::{Context, Result, ensure};
use reqwest::{Client, RequestBuilder};
use serde_json::{Value, json};
use std::{sync::mpsc, time::Duration};
use tokio::sync::mpsc as channel;

pub type Sender = channel::UnboundedSender<Command>;
pub enum Event {
    Live(Box<Snapshot>),
    Offline,
    Token(String),
    Tools(Vec<(String, bool)>),
    Finished((String, String), Result<(), String>),
    Failed(Command, String),
    Created(String),
    Joined,
    Completed { saved: bool, pair_phone: bool },
    UpdateState(UpdateState),
    TestResult(String, Result<String, String>),
    Catalog(usize, Vec<Model>),
    Message(String),
    Ticket(String, u64, String),
}
const API: &str = "http://127.0.0.1:7410/api/v1";

fn read_token(path: &std::path::Path) -> Result<String> {
    use std::{fs, io::Read};
    let before = fs::symlink_metadata(path)?;
    ensure!(
        before.is_file() && !services::is_link(&before),
        "Invalid token file"
    );
    let mut opts = fs::OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = opts.read(true).open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && !services::is_link(&meta),
        "Invalid token file"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            meta.nlink() == 1 && (before.dev(), before.ino()) == (meta.dev(), meta.ino()),
            "Invalid token file"
        );
    }
    let mut key = String::new();
    file.take(65).read_to_string(&mut key)?;
    ensure!(
        key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid token"
    );
    Ok(key)
}

fn token() -> Result<String> {
    let raw = std::env::var("POPCORN_LOCAL_TOKEN").or_else(|_| {
        let dir = services::data_dir().context("No data directory")?;
        read_token(&dir.join("local_token")).context("No token")
    })?;
    ensure!(!raw.trim().is_empty(), "Empty credential");
    Ok(raw.trim().into())
}
pub(crate) fn segment(id: &str) -> Result<&str> {
    ensure!(
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
        "Invalid identifier"
    );
    Ok(id)
}
fn rows<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.as_array()
        .or_else(|| v[key].as_array())
        .map_or(&[], Vec::as_slice)
}
fn field(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or("—").into()
}

fn bindings(endpoints: &Value, availability: &Value) -> Vec<Binding> {
    let columns = rows(availability, "cols");
    let col = |name: &str| columns.iter().position(|k| k == name);
    let mut metrics = std::collections::HashMap::new();
    if let Some(id) = col("binding_id").or_else(|| col("id")) {
        for r in rows(availability, "rows") {
            if let Some(id) = r[id].as_str() {
                metrics.insert(id, r);
            }
        }
    }
    let mut result = Vec::new();
    for row in rows(endpoints.get("bindings").unwrap_or(endpoints), "endpoints") {
        let b = row.get("binding").unwrap_or(row);
        if !b["superseded_at_unix"].is_null() {
            continue;
        }
        let Ok(mut binding) = serde_json::from_value::<Binding>(b.clone()) else {
            continue;
        };
        if popcorn_core::BindingId::try_new(&binding.binding_id).is_err() {
            continue;
        }
        let canary = &b["canaries"];
        if canary["verified_at_unix"].as_i64().is_some_and(|t| t > 0) {
            binding.verified = [
                "chat",
                "stream",
                "tools",
                "json_schema",
                "vision",
                "embeddings",
            ]
            .into_iter()
            .filter(|k| canary[*k] == true)
            .map(String::from)
            .collect();
        }
        binding.policy_filtered |= row["policy_filtered"] == true;
        binding.local = [row, b]
            .iter()
            .any(|r| r["local"] == true || r["is_local"] == true);
        if let Some(label) = row["target_label"].as_str() {
            binding.target_label = label.into();
        }
        if let Some(r) = metrics.get(binding.binding_id.as_str()) {
            let get = |key| col(key).and_then(|i| r.get(i));
            binding.policy_filtered |=
                get("policy_filtered").and_then(Value::as_bool) == Some(true);
            binding.state = match get("state")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "offered" | "ready" | "available" => "Ready",
                "busy" | "serving" => "Busy",
                "quiet" | "quiet_hours" => "Quiet",
                _ => "Unavailable",
            }
            .into();
            binding.tok_s = get("tok_s").and_then(Value::as_f64).filter(|n| *n > 0.);
        }
        result.push(binding);
    }
    result
}
fn quiet_schedule(status: &Value, c: &Command) -> Result<popcorn_core::QuietHoursSchedule> {
    let (start, end, days) = match c {
        Command::Quiet(start, end) => (*start, *end, 7),
        Command::Workdays => (540, 1020, 5),
        Command::ClearQuiet => (0, 0, 0),
        _ => anyhow::bail!("Expected a Quiet Hours change"),
    };

    let mut schedule = if let Some(q) = status.get("quiet_hours") {
        serde_json::from_value::<popcorn_core::QuietHoursSchedule>(q.clone())?
    } else {
        popcorn_core::QuietHoursSchedule {
            windows: vec![],
            manual_pause: (status["manual_paused"] == true).then(|| popcorn_core::ManualPause {
                until_unix: status["manual_pause_until_unix"].as_i64(),
                reason: status["manual_pause_reason"]
                    .as_str()
                    .unwrap_or("Manual pause")
                    .into(),
            }),
        }
    };
    schedule.windows = (0..days)
        .map(|day_of_week| popcorn_core::QuietWindow {
            day_of_week,
            start_minute: start,
            end_minute: end,
        })
        .collect();
    schedule.validate()?;
    Ok(schedule)
}

fn schedule_label(status: &Value) -> String {
    let Ok(schedule) =
        serde_json::from_value::<popcorn_core::QuietHoursSchedule>(status["quiet_hours"].clone())
    else {
        return status["quiet_schedule_label"]
            .as_str()
            .unwrap_or("Schedule unavailable")
            .into();
    };
    let Some(first) = schedule.windows.first() else {
        return "Off".into();
    };
    let (a, b) = (first.start_minute, first.end_minute);
    if schedule.windows.len() == 5
        && (0..5).all(|day| {
            schedule
                .windows
                .iter()
                .any(|w| w.day_of_week == day && w.start_minute == 540 && w.end_minute == 1020)
        })
    {
        return "Weekdays 9 AM – 5 PM".into();
    }
    if schedule.windows.len() != 7
        || schedule
            .windows
            .iter()
            .any(|w| (w.start_minute, w.end_minute) != (a, b))
    {
        return "Custom schedule".into();
    }
    format!("{:02}:{:02}–{:02}:{:02}", a / 60, a % 60, b / 60, b % 60)
}

fn gpu_targets(status: &Value) -> Vec<GpuTarget> {
    let mut targets: Vec<_> = rows(status, "targets")
        .iter()
        .filter(|t| t["enabled"] != false)
        .map(|t| GpuTarget {
            id: field(t, "id"),
            label: friendly(&field(t, "label"), "GPU"),
            backend: field(t, "backend"),
            vendor: field(t, "vendor"),
            vram_gb: t["vram_bytes"].as_u64().unwrap_or_default() as f32 / 1073741824.,
            reserve_gb: t["reserve_bytes"].as_u64().unwrap_or_default() as f32 / 1073741824.,
        })
        .collect();
    let mut counts = std::collections::HashMap::new();
    for target in &targets {
        *counts.entry(target.label.clone()).or_insert(0) += 1;
    }
    let mut seen = std::collections::HashMap::new();
    for target in &mut targets {
        if counts[&target.label] > 1 {
            let n = seen.entry(target.label.clone()).or_insert(0);
            *n += 1;
            target.label.push_str(&format!(" #{n}"));
        }
    }
    targets.sort_by_key(|t| !t.id.ends_with("-combined"));
    targets
}
fn snapshot(
    status: Value,
    availability: Value,
    endpoints: Value,
    usage: Value,
    models: Value,
    requests: Value,
) -> Result<Snapshot> {
    ensure!(status.is_object(), "Invalid status");
    let mut d: Device = serde_json::from_value(status.clone()).unwrap_or_default();
    d.node_version = status["version"].as_str().unwrap_or_default().into();
    if d.name.is_empty() {
        d.name = status["node_alias"].as_str().unwrap_or("Local Node").into();
    }
    if d.target.is_empty() {
        d.target = field(&status["targets"][0], "label");
    }
    d.name = friendly(&d.name, "This computer");
    d.quiet_schedule = schedule_label(&status);
    if status["manual_paused"].is_null() {
        d.manual_paused = status["quiet_hours"]["manual_pause"].is_object();
    }
    if status["eligible_any"].is_null() {
        d.eligible_any = status["paused"] == false;
        d.quiet_now = status["quiet"] == "Quiet Hours";
    }
    let mut labels = std::collections::BTreeMap::new();
    for t in rows(&status, "targets").iter().filter(|t| {
        t["enabled"] != false && !t["id"].as_str().unwrap_or_default().ends_with("-combined")
    }) {
        *labels
            .entry(friendly(&field(t, "label"), "GPU"))
            .or_insert(0) += 1;
        d.vram_gb += t["vram_bytes"].as_u64().unwrap_or_default() as f32 / 1073741824.;
        d.reserve_gb += t["reserve_bytes"].as_u64().unwrap_or_default() as f32 / 1073741824.;
    }
    let names = labels
        .into_iter()
        .map(|(name, n)| if n > 1 { format!("{n}× {name}") } else { name })
        .collect::<Vec<_>>()
        .join(", ");
    d.targets_summary = if names.is_empty() {
        "No enabled GPU".into()
    } else {
        format!("{names} · {:.0} GB", d.vram_gb)
    };
    if d.profile.is_empty() {
        let mut profiles = rows(&status, "targets")
            .iter()
            .filter(|t| t["enabled"] != false)
            .filter_map(|t| t["sharing_profile"].as_str());
        let first = profiles.next();
        d.profile = match first {
            Some(profile) if profiles.any(|other| other != profile) => "Mixed",
            Some("manual") => "Manual",
            Some("dedicated") => "Dedicated",
            Some("auto") => "Auto",
            _ => "Unknown",
        }
        .into();
    }
    if let Some(bytes) = models["quota_bytes"]
        .as_u64()
        .or_else(|| status["storage_quota_bytes"].as_u64())
    {
        d.quota_gb = (bytes / 1_000_000_000).min(u64::from(MAX_QUOTA_GB)) as u32;
    }
    d.running = crate::telemetry::run(&status["running"]);
    if let Some(bytes) = models["used_bytes"].as_u64() {
        d.pinned_gb = bytes.saturating_add(models["reserved_bytes"].as_u64().unwrap_or_default())
            as f32
            / 1e9;
    }
    let targets = gpu_targets(&status);
    let collectives: Vec<_> = rows(&status, "collectives")
        .iter()
        .map(|g| {
            let p2p: Vec<_> = rows(&status, "p2p")
                .iter()
                .filter(|peer| peer["collective_id"] == g["collective_id"])
                .collect();
            let pending_redemptions = p2p
                .iter()
                .flat_map(|peer| rows(peer, "pending_redemptions"))
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            let mut peers = Vec::new();
            for entry in &p2p {
                for peer in rows(entry, "connected_peers") {
                    let alias = friendly(peer["node_alias"].as_str().unwrap_or(""), "Computer");
                    let peer_targets = rows(peer, "targets");
                    if peer_targets.is_empty() {
                        peers.push(PeerInfo {
                            node_alias: alias,
                            target_label: "Connected".into(),
                            available_vram_gb: 0.,
                            state: "Ready".into(),
                            model_count: 0,
                        });
                    } else {
                        for t in peer_targets {
                            let state = match t["state"].as_str() {
                                Some("offered") => "Ready",
                                Some("busy") => "Busy",
                                Some("quiet") => "Quiet",
                                Some("paused") => "Standby",
                                _ => "Online",
                            };
                            peers.push(PeerInfo {
                                node_alias: alias.clone(),
                                target_label: friendly(
                                    t["target_label"].as_str().unwrap_or(""),
                                    "GPU",
                                ),
                                available_vram_gb: t["available_vram_bytes"]
                                    .as_u64()
                                    .unwrap_or_default()
                                    as f32
                                    / 1073741824.,
                                state: state.into(),
                                model_count: t["model_count"].as_u64().unwrap_or_default() as usize,
                            });
                        }
                    }
                }
            }
            Collective {
                id: field(g, "collective_id"),
                pending_redemptions,
                peers,
                name: friendly(&field(g, "name"), "Collective"),
                summary: {
                    let people = g["member_count"].as_u64().unwrap_or(1).max(1);
                    let computers = g["peer_count"]
                        .as_u64()
                        .unwrap_or_default()
                        .saturating_add(1);
                    format!(
                        "{people} {} · {computers} computer{}",
                        if people == 1 { "person" } else { "people" },
                        if computers == 1 { "" } else { "s" }
                    )
                },
            }
        })
        .collect();
    let mut endpoints = bindings(&endpoints, &availability);
    let names: std::collections::HashMap<_, _> =
        collectives.iter().map(|c| (&c.id, &c.name)).collect();
    for b in &mut endpoints {
        let local = targets.iter().find(|t| t.id == b.target_id);
        let node_id = rows(&status, "p2p")
            .iter()
            .find(|g| g["collective_id"] == b.collective_id)
            .and_then(|g| g["node_id"].as_str())
            .or_else(|| status["node_id"].as_str());
        b.local |= match node_id {
            Some(id) if !b.node_id.is_empty() => id == b.node_id,
            _ => {
                local.is_some()
                    && (b.node_alias == status["node_alias"]
                        || b.node_alias == d.name
                        || b.node_alias == "This computer")
            }
        };
        b.node_alias = if b.local {
            d.name.clone()
        } else {
            friendly(&b.node_alias, "Shared computer")
        };

        if b.target_label.is_empty() || (b.local && local.is_some()) {
            b.target_label = local
                .filter(|_| b.local)
                .map(|t| t.label.clone())
                .unwrap_or_else(|| friendly(&b.target_id, "Remote GPU"));
        }
        if let Some(name) = names.get(&b.collective_id) {
            b.collective_id = (*name).clone();
        } else {
            b.collective_id = "Shared Collective".into()
        }
    }
    let mut entries: Vec<Model> = rows(&models, "models")
        .iter()
        .map(|m| crate::catalog::model(m, &models["policies"], &targets))
        .collect();
    if entries.is_empty() {
        entries = crate::catalog::descriptors(&models)
            .into_iter()
            .map(|m| crate::catalog::model(&json!(m), &models["policies"], &targets))
            .collect();
    }
    let installed = rows(&models, "installed")
        .iter()
        .map(|row| {
            let target_id = field(row, "target");
            let target_label = targets
                .iter()
                .find(|t| t.id == target_id)
                .map(|t| t.label.clone())
                .unwrap_or_else(|| "Local GPU".into());
            let m = crate::catalog::model(&row["model"], &models["policies"], &targets);
            if m.descriptor.is_some()
                && !entries
                    .iter()
                    .any(|e| e.catalog == m.catalog && e.id == m.id)
            {
                entries.push(m.clone());
            }
            let policy: String = match m.per_target.get(&target_id).map(|t| t.1.as_str()) {
                Some("Blocked") => "Blocked",
                Some("Pinned") => "Pinned",
                _ if row["pin"] == true
                    && models["policies"][&target_id]["pinned_installed"].is_null() =>
                {
                    "Pinned"
                }
                _ => "Allowed",
            }
            .into();
            InstalledModel {
                sha256: m.sha256,
                model_id: m.id,
                name: m.name,
                target_id,
                target_label,
                size_gb: m.size_gb,
                quantization: m.quantization,
                context_length: m.context_length,
                is_chat: m.workload == "Chat",
                pinned: policy == "Pinned",
                policy,
            }
        })
        .collect::<Vec<_>>();
    for m in &mut entries {
        m.installed = installed.iter().any(|i| i.matches(m));
    }
    let requests = if !rows(&models, "requests").is_empty() || requests.is_null() {
        &models
    } else {
        &requests
    };
    let mut data = Snapshot {
        devices: vec![d],
        installed,
        has_local_token: true,
        onboarding_completed: status["onboarding_completed"] == true,
        collectives,
        bindings: endpoints,
        targets,
        usage: crate::telemetry::usage(usage, &status),
        models: entries,
        requests: rows(requests, "requests")
            .iter()
            .filter_map(|r| serde_json::from_value(r.clone()).ok())
            .collect(),
        autostart: status["autostart"]
            .as_bool()
            .or_else(crate::services::autostart),
    };
    let display: Vec<_> = data
        .bindings
        .iter()
        .map(|b| data.model_name(&b.model_id))
        .collect();
    for (b, name) in data.bindings.iter_mut().zip(display) {
        b.display = name;
    }
    Ok(data)
}

struct Node {
    #[cfg(test)]
    base: String,
    http: Client,
    token: String,
}
impl Node {
    fn request(&self, path: &str, body: Option<Value>) -> RequestBuilder {
        #[cfg(test)]
        let base = &self.base;
        #[cfg(not(test))]
        let base = API;
        let url = format!("{base}/{path}");
        match body {
            Some(b) => self.http.post(url).json(&b),
            None => self.http.get(url),
        }
        .bearer_auth(&self.token)
    }
    async fn get(&self, path: &str) -> Result<Value> {
        Ok(self
            .request(path, None)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }
    async fn poll(&self) -> Result<Snapshot> {
        let (status, a, e, u, m) = tokio::join!(
            self.get("status"),
            self.get("availability"),
            self.get("endpoints"),
            self.get("usage"),
            self.get("models")
        );
        let status = status?;
        let models = m.unwrap_or_default();
        let requests = if models["requests"].is_array() {
            Value::Null
        } else {
            self.get("requests").await.unwrap_or_default()
        };
        snapshot(
            status,
            a.unwrap_or_default(),
            e.unwrap_or_default(),
            u.unwrap_or_default(),
            models,
            requests,
        )
    }
    async fn test_endpoint(&self, id: &str) -> Result<String, &'static str> {
        #[cfg(test)]
        let base = &self.base;
        #[cfg(not(test))]
        let base = API;
        let origin = base.strip_suffix("/api/v1").ok_or("Invalid address")?;
        let id = segment(id).map_err(|_| "Invalid endpoint")?;
        let url = format!("{origin}/e/{id}/v1/chat/completions");
        let start = std::time::Instant::now();
        let mut body = json!({
            "model":"default",
            "messages":[{"role":"user","content":"Reply in 4 words or fewer: Ready!"}],
            "max_tokens":96,
            "stream":false
        });
        let reply = loop {
            let response = self
                .http
                .post(&url)
                .bearer_auth(&self.token)
                .timeout(Duration::from_secs(90))
                .json(&body)
                .send()
                .await
                .map_err(|_| "Couldn’t reach this computer")?;
            let status = response.status();
            let reply = response
                .json::<Value>()
                .await
                .map_err(|_| "No reply. Try again.")?;
            if status.is_success() {
                break reply;
            }
            let code = reply["error"]["code"].as_str().unwrap_or_default();
            // Strict bindings reject aliases. Let the same endpoint supply its own model.
            if status == reqwest::StatusCode::BAD_REQUEST
                && code == "unsupported_capability"
                && let Some(fields) = body.as_object_mut()
                && fields.remove("model").is_some()
            {
                continue;
            }
            return Err(match code {
                "node_preempted" => "Sharing unavailable. Check sharing mode.",
                "quiet_hours" => "Quiet Hours are active",
                "policy_rejected" => "Blocked by sharing rules",
                "peer_disconnected" => "Computer offline",
                "unsupported_capability" => "Chat unavailable for this model",
                "cold_start_timeout" => "Model took too long to start",
                _ => "No reply. Try again.",
            });
        };
        let msg = &reply["choices"][0]["message"];
        if !["content", "reasoning_content"]
            .iter()
            .any(|k| msg[*k].as_str().is_some_and(|s| !s.trim().is_empty()))
        {
            return Err("Empty reply. Try again.");
        }
        Ok(format!("Ready · {:.1}s", start.elapsed().as_secs_f32()))
    }
    async fn dispatch(&self, c: Command) -> Result<Event> {
        let generation =
            if let Command::Invite(_, _, generation) | Command::PairPhone(_, generation) = &c {
                *generation
            } else {
                0
            };
        let success = match &c {
            Command::Control(TrayCommand::Pause) => "Sharing paused",
            Command::Control(TrayCommand::Resume) => "Sharing resumed",
            Command::Control(TrayCommand::Stop) => "Sharing stopped",
            Command::Confirm(_, _, true) => "Request approved",
            Command::Confirm(_, _, false) => "Request denied",
            Command::Quota(_) => "Storage limit saved",
            Command::RenameNode(_) => "Name saved",
            Command::SetProfile(_) => "Sharing mode saved",
            Command::Quiet(..) | Command::Workdays | Command::ClearQuiet => "Quiet Hours saved",
            Command::CancelRequest(_) => "Request cancelled",
            Command::RemoveModel(..) => "Model removed",
            Command::ImportLocal(..) => "Model imported",
            Command::Policy(..) => "Model access saved",
            Command::SetModelContext(..) => "Context size saved",
            Command::Propose(..) | Command::Request(..) => "Request sent",
            _ => "Saved",
        };
        let pair_phone = matches!(&c, Command::CompleteOnboarding { pair_phone: true });
        let (path, body) = match c {
            Command::TestEndpoint(id) => {
                let result = self.test_endpoint(&id).await.map_err(String::from);
                return Ok(Event::TestResult(id, result));
            }
            Command::Confirm(id, fp, approve) => (
                format!("collectives/{}/confirm", segment(&id)?),
                json!({"fingerprint":fp,"approve":approve}),
            ),
            Command::CancelRequest(id) => (format!("requests/{}/cancel", segment(&id)?), json!({})),
            Command::ConnectTool(tool) => {
                return Ok(Event::Message(
                    tokio::task::spawn_blocking(move || services::connect_tool(&tool)).await??,
                ));
            }
            Command::CopyToken => return Ok(Event::Token(self.token.clone())),
            Command::SyncOpenCode => {
                let list = self.get("endpoints").await?;
                return Ok(Event::Message(
                    crate::services::sync_opencode(&list).unwrap_or_else(|_| {
                        "Sync stopped. Check the OpenCode file and provider names.".into()
                    }),
                ));
            }
            Command::RenameNode(name) => ("control/node-alias".into(), json!({"node_alias":name})),
            Command::CompleteOnboarding { .. } => {
                ("control/onboarding".into(), json!({ "completed":true }))
            }
            Command::SetProfile(profile) => (
                "control/profile".into(),
                json!({"target_id":"all","profile":profile.to_lowercase()}),
            ),
            Command::JoinCollective(token) => {
                ("collectives/join".into(), json!({"qr_base64url":token}))
            }
            Command::RemoveModel(target, id) => (
                "models/remove".into(),
                json!({"target_id":target,"model_id":id}),
            ),
            Command::ImportLocal(target, path) => (
                "models/import-local".into(),
                json!({"target_id":target,"path":path}),
            ),
            Command::Create(name) => ("collectives".into(), json!({"name":name})),
            Command::Control(TrayCommand::Stop) => ("control/stop-now".into(), json!({})),
            Command::Control(TrayCommand::Resume) => ("control/resume".into(), json!({})),
            Command::Control(TrayCommand::Pause) => {
                ("control/pause".into(), json!({"seconds":7200}))
            }
            Command::Quota(gb) => (
                "control/quota".into(),
                json!({"bytes":u64::from(gb.min(MAX_QUOTA_GB))*1_000_000_000}),
            ),
            Command::PairPhone(id, _) => (
                format!("collectives/{}/pair-phone", segment(&id)?),
                json!({}),
            ),
            Command::Invite(id, confirm, _) => (
                format!("collectives/{}/invite", segment(&id)?),
                json!({"confirm_on_redeem":confirm}),
            ),
            Command::Accept(id, _) => (format!("requests/{}/accept", segment(&id)?), json!({})),
            Command::AcceptTarget {
                id,
                anyway,
                target,
                sha256,
                ..
            } => (
                format!("requests/{}/accept", segment(&id)?),
                json!({"sha256":sha256,"target_id":target,"install_anyway":anyway}),
            ),
            Command::Install(target, m) => (
                "models/install".into(),
                json!({"target_id":target,"descriptor":m,"pin":true}),
            ),
            Command::Propose(id, m) => (
                "requests".into(),
                json!({"collective_id":id,"candidates":[m],"desired_node_count":1}),
            ),
            Command::Quiet(..) | Command::Workdays | Command::ClearQuiet => {
                let schedule = quiet_schedule(&self.get("status").await?, &c)?;
                ("control/quiet-hours".into(), json!(schedule))
            }
            Command::Policy(target, id, choice) => {
                let list = self.get("models").await?;
                let p = serde_json::from_value(list["policies"][&target].clone())?;
                let hash = rows(&list, "installed")
                    .iter()
                    .find(|r| r["target"] == target && r["model"]["id"] == id)
                    .and_then(|r| r["model"]["sha256"].as_str());
                let policy = crate::catalog::edit(p, id, hash, &choice);
                (
                    "control/policy".into(),
                    json!({"target_id":target,"policy":policy}),
                )
            }
            Command::SetModelContext(target, id, context_tokens) => (
                "models/context".into(),
                json!({"target_id":target,"model_id":id,"context_tokens":context_tokens}),
            ),
            Command::Catalog(index, query, sort) => {
                let list = self.get("models").await?;
                let status = self.get("status").await?;
                let targets = gpu_targets(&status);
                let entries = if index == 1 {
                    let page = self
                        .request("models", None)
                        .query(&[("query", query), ("sort", sort)])
                        .timeout(Duration::from_secs(60))
                        .send()
                        .await?
                        .error_for_status()?
                        .json::<Value>()
                        .await?;
                    rows(&page, "models").to_vec()
                } else {
                    let (bytes, origin) =
                        if query.starts_with("http://") || query.starts_with("https://") {
                            let mut response = self
                                .http
                                .get(&query)
                                .timeout(Duration::from_secs(30))
                                .send()
                                .await?
                                .error_for_status()?;
                            let mut bytes = Vec::new();
                            while let Some(chunk) = response.chunk().await? {
                                ensure!(
                                    bytes.len() + chunk.len() <= 8 * 1024 * 1024,
                                    "Manifest too large"
                                );
                                bytes.extend_from_slice(&chunk);
                            }
                            (bytes, popcorn_core::ModelCatalogOrigin::CustomUrl(query))
                        } else {
                            (
                                tokio::fs::read(&query).await?,
                                popcorn_core::ModelCatalogOrigin::LocalFile,
                            )
                        };
                    popcorn_runtime::ModelCatalogManager::load_json(&bytes, origin)?
                        .into_iter()
                        .map(|m| json!(m))
                        .collect()
                };
                let entries = entries
                    .iter()
                    .map(|m| {
                        let mut model = crate::catalog::model(m, &list["policies"], &targets);
                        if index == 1 && m["catalog_origin"].is_null() {
                            model.catalog = "Hugging Face".into();
                        }
                        model
                    })
                    .collect();
                return Ok(Event::Catalog(index, entries));
            }
            Command::Request(id, name) => {
                let list = self.get("models").await?;
                let Some(m) = rows(&list, "models")
                    .iter()
                    .find(|m| m["id"] == name || m["name"] == name)
                else {
                    return Ok(Event::Message("Choose a model from the catalog".into()));
                };
                (
                    "requests".into(),
                    json!({"collective_id":id,"candidates":[m],"desired_node_count":1,"ttl_s":1209600}),
                )
            }
            _ => anyhow::bail!("Not a Node command"),
        };
        let timeout = if path.ends_with("/accept")
            || matches!(path.as_str(), "models/install" | "models/import-local")
        {
            3600
        } else if matches!(path.as_str(), "collectives/join" | "collectives") {
            60
        } else if path == "requests" {
            30
        } else {
            15
        };
        let response = self
            .request(&path, Some(body))
            .timeout(Duration::from_secs(timeout))
            .send()
            .await?;
        if path == "control/onboarding" && response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(Event::Completed {
                saved: false,
                pair_phone,
            });
        }
        if !response.status().is_success() {
            let status = response.status();
            let doc = response.json::<Value>().await.unwrap_or_default();
            let error = &doc["error"];
            let message = error["message"]
                .as_str()
                .or_else(|| error.as_str())
                .or_else(|| doc["message"].as_str())
                .or_else(|| error["code"].as_str())
                .unwrap_or_default();
            let lower = format!(
                "{} {} {}",
                message,
                error["code"].as_str().unwrap_or_default(),
                doc["code"].as_str().unwrap_or_default()
            )
            .to_lowercase()
            .replace('_', " ");
            if status.as_u16() == 507 || lower.contains("quota") || lower.contains("storage limit")
            {
                anyhow::bail!("Storage limit reached")
            }
            if [
                "network",
                "dns",
                "connection failed",
                "offline",
                "no internet",
            ]
            .iter()
            .any(|s| lower.contains(s))
            {
                anyhow::bail!("No internet")
            }
            if message.is_empty() {
                anyhow::bail!("Request failed ({status})")
            }
            anyhow::bail!("{}", message.chars().take(150).collect::<String>())
        }
        match path.as_str() {
            "collectives" => {
                return Ok(Event::Created(field(
                    &response.json::<Value>().await?,
                    "collective_id",
                )));
            }
            "collectives/join" => return Ok(Event::Joined),
            "control/onboarding" => {
                return Ok(Event::Completed {
                    saved: true,
                    pair_phone,
                });
            }
            "requests" => {
                let doc = response.json::<Value>().await.unwrap_or_default();
                return Ok(Event::Message(
                    if doc["status"].as_str() == Some("fulfilled") {
                        "Already hosted in this Collective.".into()
                    } else {
                        success.into()
                    },
                ));
            }
            _ => {}
        }
        if path.ends_with("/invite") || path.ends_with("/pair-phone") {
            let reply = response.json::<Value>().await?;
            let token = reply["qr_base64url"].as_str().context("Missing QR code")?;
            popcorn_pqc::qr::QrCommitment::from_token(token)?;
            return Ok(Event::Ticket(
                path.split('/').nth(1).unwrap_or_default().into(),
                generation,
                token.into(),
            ));
        }
        Ok(Event::Message(success.into()))
    }
}
pub fn start() -> (Sender, mpsc::Receiver<Event>) {
    let (tx, commands) = channel::unbounded_channel();
    let (events, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("Tokio runtime");
        runtime.block_on(worker(commands, events))
    });
    (tx, rx)
}
fn update_error(e: anyhow::Error, fallback: &str) -> String {
    let msg = e.to_string();
    if msg.starts_with("Update ") || msg.starts_with("Run Popcorn") {
        msg
    } else {
        fallback.into()
    }
}
#[derive(Default)]
struct PollHealth {
    consecutive_poll_failures: u8,
    has_been_live: bool,
}

impl PollHealth {
    fn offline(&mut self) -> Event {
        *self = Self::default();
        Event::Offline
    }

    fn record(&mut self, result: Result<Snapshot>) -> Option<Event> {
        match result {
            Ok(data) => {
                self.consecutive_poll_failures = 0;
                self.has_been_live = true;
                Some(Event::Live(Box::new(data)))
            }
            Err(err) => {
                if matches!(
                    err.downcast_ref::<reqwest::Error>()
                        .and_then(reqwest::Error::status),
                    Some(reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN)
                ) {
                    return Some(self.offline());
                }
                self.consecutive_poll_failures = self.consecutive_poll_failures.saturating_add(1);
                (!self.has_been_live || self.consecutive_poll_failures >= 3)
                    .then_some(Event::Offline)
            }
        }
    }
}

async fn worker(mut commands: channel::UnboundedReceiver<Command>, events: mpsc::Sender<Event>) {
    let http = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8))
        .build()
        .expect("HTTP client");
    let mut timer = tokio::time::interval(Duration::from_secs(3));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut health = PollHealth::default();
    let mut polling = tokio::task::JoinSet::<(String, Result<Snapshot>)>::new();
    let mut tasks = tokio::task::JoinSet::new();
    loop {
        let cmd = tokio::select! {
            Some(result) = polling.join_next() => {
                let event = match result {
                    Ok((credential, result)) if token().is_ok_and(|current| current == credential) => health.record(result),
                    // A rotated or removed credential invalidates even a successful old snapshot.
                    Ok(_) => Some(health.offline()),
                    Err(err) => health.record(Err(err.into())),
                };
                if event.is_some_and(|event| events.send(event).is_err()) {
                    break;
                }
                continue;
            }
            _=timer.tick()=>Command::Refresh,
            c=commands.recv()=>match c{Some(c)=>c,None=>break},
            Some(result) = tasks.join_next() => {
                // A poll begun before a completed mutation may still carry the old state.
                polling.shutdown().await;
                if let Ok(event) = result { let _ = events.send(event); }
                timer.reset_immediately();
                continue;
            }
        };
        if matches!(cmd, Command::DetectTools) {
            let _ = events.send(Event::Tools(crate::services::tools()));
            continue;
        }
        if let Command::CheckUpdate { .. } = cmd {
            let _ = events.send(Event::UpdateState(UpdateState::Checking));
            tasks.spawn(async move {
                Event::UpdateState(match services::check_update().await {
                    Ok(info) if info.available => UpdateState::Available(info),
                    Ok(_) => UpdateState::UpToDate,
                    Err(e) => UpdateState::Error(update_error(e, "Couldn’t check for updates.")),
                })
            });
            continue;
        }
        if let Command::InstallUpdate(name, url) = cmd {
            let _ = events.send(Event::UpdateState(UpdateState::Downloading));
            let sender = events.clone();
            tasks.spawn(async move {
                Event::UpdateState(match services::install_update(&name, &url).await {
                    Ok(child) => {
                        let _ = sender.send(Event::UpdateState(UpdateState::Installing));
                        match tokio::time::timeout(
                            Duration::from_secs(300),
                            tokio::task::spawn_blocking(move || child.wait_with_output()),
                        )
                        .await
                        {
                            Err(_) => UpdateState::Error(
                                "Installer timed out. Check the installer before retrying.".into(),
                            ),
                            Ok(Ok(Ok(output))) if output.status.success() => {
                                UpdateState::RestartRequired
                            }
                            Ok(Ok(Ok(output))) => {
                                let stderr = String::from_utf8_lossy(&output.stderr);
                                let reason = stderr
                                    .lines()
                                    .rev()
                                    .find(|l| !l.trim().is_empty())
                                    .unwrap_or("Check permissions.");
                                UpdateState::Error(format!("Installer failed. {reason}"))
                            }
                            _ => UpdateState::Error("Installer failed. Try again.".into()),
                        }
                    }
                    Err(e) => UpdateState::Error(update_error(e, "Update failed. Try again.")),
                })
            });
            continue;
        }
        if matches!(cmd, Command::Refresh) && !polling.is_empty() {
            continue;
        }
        let node = token().map(|token| Node {
            #[cfg(test)]
            base: API.into(),
            http: http.clone(),
            token,
        });
        let Ok(node) = node else {
            polling.shutdown().await;
            if events.send(health.offline()).is_err() {
                break;
            }
            if matches!(cmd, Command::Refresh) {
                continue;
            }
            if let Command::TestEndpoint(id) = cmd {
                let _ = events.send(Event::TestResult(id, Err("Reconnect to test".into())));
            } else {
                let _ = events.send(Event::Failed(cmd, "Computer offline".into()));
            }
            continue;
        };
        if matches!(cmd, Command::Refresh) {
            polling.spawn(async move {
                let result = node.poll().await;
                (node.token, result)
            });
            continue;
        }
        if matches!(
            cmd,
            Command::Accept(..)
                | Command::AcceptTarget { .. }
                | Command::TestEndpoint(..)
                | Command::ImportLocal(..)
                | Command::JoinCollective(..)
                | Command::Install(..)
                | Command::Catalog(..)
                | Command::Create(..)
                | Command::Invite(..)
                | Command::PairPhone(..)
                | Command::Request(..)
                | Command::Propose(..)
                | Command::ConnectTool(_)
        ) {
            tasks.spawn(async move {
                let download = cmd.download_id();
                let result = node.dispatch(cmd.clone()).await.map_err(|e| e.to_string());
                if let Some(id) = download {
                    Event::Finished(id, result.map(|_| ()))
                } else {
                    result.unwrap_or_else(|e| Event::Failed(cmd, e))
                }
            });
        } else {
            polling.shutdown().await;
            let failure = match cmd {
                Command::Quota(_) => {
                    "Couldn’t change storage. Check available space and wait for downloads to finish."
                }
                Command::RenameNode(_) => {
                    "Couldn’t save the name. Check your Node version and try again."
                }
                _ => "Couldn’t save changes. Check your Node and try again.",
            };
            let result = node
                .dispatch(cmd)
                .await
                .unwrap_or_else(|_| Event::Message(failure.into()));
            let _ = events.send(result);
            timer.reset_immediately();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn authorization_failure_bypasses_transient_failure_threshold() -> Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let node = Node {
            base: format!("http://{}", listener.local_addr()?),
            http: Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(3))
                .build()?,
            token: "test".into(),
        };
        let server = tokio::spawn(async move {
            for status in [503, 401, 403] {
                let (mut socket, _) = listener.accept().await?;
                let mut request = [0; 1024];
                let _ = socket.read(&mut request).await?;
                socket.write_all(format!("HTTP/1.1 {status} Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await?;
            }
            Ok::<_, std::io::Error>(())
        });
        for immediate in [false, true, true] {
            let mut health = PollHealth::default();
            health.record(Ok(Snapshot::default()));
            let failure = node.get("status").await.unwrap_err();
            assert_eq!(
                matches!(health.record(Err(failure)), Some(Event::Offline)),
                immediate
            );
        }
        server.await??;
        Ok(())
    }

    #[test]
    fn credential_loss_resets_poll_health() {
        let mut health = PollHealth::default();
        health.record(Ok(Snapshot::default()));
        assert!(health.record(Err(anyhow::anyhow!("timeout"))).is_none());
        assert!(matches!(health.offline(), Event::Offline));
        assert!(matches!(
            health.record(Err(anyhow::anyhow!("timeout"))),
            Some(Event::Offline)
        ));
        assert!(matches!(
            health.record(Ok(Snapshot::default())),
            Some(Event::Live(_))
        ));
    }

    #[test]
    fn poll_failures_require_three_after_a_live_snapshot() {
        let mut health = PollHealth::default();
        let failure = || Err(anyhow::anyhow!("poll failed"));
        assert!(matches!(health.record(failure()), Some(Event::Offline)));
        for _ in 0..2 {
            assert!(matches!(
                health.record(Ok(Snapshot::default())),
                Some(Event::Live(_))
            ));
            assert!(health.record(failure()).is_none());
            assert!(health.record(failure()).is_none());
            assert!(matches!(health.record(failure()), Some(Event::Offline)));
        }
    }

    #[test]
    fn bearer_and_deserialization() {
        let node = Node {
            #[cfg(test)]
            base: API.into(),
            http: Client::new(),
            token: "test".into(),
        };
        let req = node.request("status", None).build().unwrap();
        assert_eq!(req.headers()["authorization"], "Bearer test");
        assert_eq!(req.url().as_str(), format!("{API}/status"));
        let data=snapshot(json!({"node_alias":"Studio","storage_quota_bytes":45000000000u64}),Value::Null,json!({"endpoints":[{"binding_id":"b_1","node_alias":"Mac","model_id":"Qwen","canaries":{"verified_at_unix":123,"chat":true}}]}),json!({"pending":2}),Value::Null,Value::Null).unwrap();
        assert_eq!(data.devices[0].quota_gb, 45);
        assert_eq!(data.usage.pending, Some(2));
        assert_eq!(data.bindings[0].verified, ["chat"]);
        assert!(segment("../stop").is_err());
    }
}

#[tokio::test]
async fn control_wire_protocol() -> Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let node = Node {
        base: format!("http://{}/api/v1", listener.local_addr()?),
        http: Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()?,
        token: "wire-test".into(),
    };
    let server = tokio::spawn(async move {
        for (route, payload) in [
            ("control/pause", json!({"seconds":7200})),
            ("control/resume", json!({})),
            ("control/stop-now", json!({})),
            ("control/quota", json!({"bytes":500000000000u64})),
            ("requests/r_1/accept", json!({})),
            ("requests/r_1/cancel", json!({})),
            (
                "requests/r_2/accept",
                json!({"target_id":"gpu","sha256":"hash","install_anyway":true}),
            ),
            ("control/node-alias", json!({"node_alias":"Studio"})),
            ("control/onboarding", json!({"completed":true})),
            ("control/onboarding", json!({"completed":true})),
            (
                "control/profile",
                json!({"target_id":"all","profile":"dedicated"}),
            ),
            (
                "collectives/group/confirm",
                json!({"fingerprint":"fp","approve":false}),
            ),
            ("collectives/join", json!({"qr_base64url":"test"})),
            ("models/remove", json!({"target_id":"gpu","model_id":"m"})),
            (
                "models/import-local",
                json!({"target_id":"gpu","path":"/models/a.gguf"}),
            ),
        ] {
            let (socket, _) = listener.accept().await?;
            let mut reader = BufReader::new(socket);
            let mut line = String::new();
            reader.read_line(&mut line).await?;
            assert_eq!(line, format!("POST /api/v1/{route} HTTP/1.1\r\n"));
            let mut authorized = false;
            let mut length = 0;
            loop {
                line.clear();
                ensure!(reader.read_line(&mut line).await? > 0, "Truncated request");
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    match name.to_ascii_lowercase().as_str() {
                        "authorization" => authorized = value.trim() == "Bearer wire-test",
                        "content-length" => length = value.trim().parse()?,
                        _ => {}
                    }
                }
            }
            assert!(authorized);
            let mut bytes = vec![0; length];
            reader.read_exact(&mut bytes).await?;
            assert_eq!(serde_json::from_slice::<Value>(&bytes)?, payload);
            reader
                .get_mut()
                .write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\n{}")
                .await?;
        }
        Ok::<(), anyhow::Error>(())
    });
    for cmd in [
        Command::Control(TrayCommand::Pause),
        Command::Control(TrayCommand::Resume),
        Command::Control(TrayCommand::Stop),
        Command::Quota(501),
        Command::Accept("r_1".into(), false),
        Command::CancelRequest("r_1".into()),
        Command::AcceptTarget {
            id: "r_2".into(),
            target: "gpu".into(),
            model: "m".into(),
            sha256: "hash".into(),
            anyway: true,
        },
        Command::RenameNode("Studio".into()),
        Command::CompleteOnboarding { pair_phone: false },
        Command::CompleteOnboarding { pair_phone: true },
        Command::SetProfile("Dedicated".into()),
        Command::Confirm("group".into(), "fp".into(), false),
        Command::JoinCollective("test".into()),
        Command::RemoveModel("gpu".into(), "m".into()),
        Command::ImportLocal("gpu".into(), "/models/a.gguf".into()),
    ] {
        let event = node.dispatch(cmd.clone()).await?;
        if let Command::CompleteOnboarding { pair_phone } = cmd {
            assert!(
                matches!(event, Event::Completed { saved: true, pair_phone: requested } if requested == pair_phone)
            );
        }
    }
    server.await?
}

#[test]
fn combined_target_is_first_but_only_physical_cards_count_toward_totals() {
    let gpu = json!({"id":"cuda-0","label":"NVIDIA GeForce RTX 3060",
        "vram_bytes":12_u64<<30,"reserve_bytes":1_u64<<30});
    let mut second = gpu.clone();
    second["id"] = json!("cuda-1");
    let combined = json!({"id":"cuda-combined","label":"Combined",
        "vram_bytes":24_u64<<30,"reserve_bytes":2_u64<<30});
    let status = json!({"targets":[gpu,second,combined]});
    let data = snapshot(
        status,
        Value::Null,
        Value::Null,
        Value::Null,
        Value::Null,
        Value::Null,
    )
    .unwrap();
    let d = &data.devices[0];
    assert_eq!(d.targets_summary, "2× NVIDIA GeForce RTX 3060 · 24 GB");
    assert_eq!((d.vram_gb, d.reserve_gb), (24., 2.));
    assert_eq!(
        data.targets
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        ["cuda-combined", "cuda-0", "cuda-1"]
    );
    assert_eq!(data.targets[0].vram_gb, 24.);
}

#[test]
fn live_hardware_and_installed_catalog() {
    let target = json!({"id":"gpu","label":"RTX 3060","vram_bytes":12_u64<<30,
        "reserve_bytes":1_u64<<30,"sharing_profile":"dedicated","enabled":true});
    let mut second = target.clone();
    second["id"] = json!("gpu2");
    let status = json!({"node_alias":"Desk","version":"1.2.3","quiet_schedule_label":"Off","quiet_now":false,
        "eligible_any":true,"onboarding_completed":true,"targets":[target,second],
        "p2p":[{"collective_id":"other","pending_redemptions":["wrong"]},{"collective_id":"abc","pending_redemptions":["fp"]}],
        "collectives":[{"name":"Home","collective_id":"abc","peer_count":2,"member_count":3}]});
    let descriptor = popcorn_runtime::ModelCatalogManager::bundled().remove(0);
    let models = json!({"quota_bytes":150_000_000_000u64,"used_bytes":3_000_000_000u64,
        "reserved_bytes":1_000_000_000u64,"models":[descriptor],
        "installed":[{"model":descriptor,"target":"gpu","pin":true}],
        "policies":{"gpu":{"pinned_installed":[descriptor.id]}},
        "requests":[{"id":"r","model":descriptor.name,"claims":0,"desired":1,"candidates":[descriptor]}]});
    let data = snapshot(
        status,
        Value::Null,
        Value::Null,
        Value::Null,
        models,
        Value::Null,
    )
    .unwrap();
    let d = &data.devices[0];
    assert_eq!(d.targets_summary, "2× RTX 3060 · 24 GB");
    assert_eq!(d.reserve_gb, 2.);
    assert_eq!(d.quiet_schedule, "Off");
    assert_eq!(d.profile, "Dedicated");
    assert_eq!(d.sharing(), Sharing::Ready);
    assert_eq!(d.node_version, "1.2.3");
    assert_eq!((d.quota_gb, d.pinned_gb), (150, 4.));
    assert_eq!(data.collectives[0].pending_redemptions, ["fp"]);
    assert_eq!(data.collectives[0].summary, "3 people · 3 computers");
    assert!(data.onboarding_completed && data.has_local_token);
    assert!(data.models[0].installed);
    assert_eq!(
        data.models[0].context_length,
        descriptor.recommended_context
    );
    assert_eq!(data.installed[0].target_label, "RTX 3060 #1");
    assert_eq!(data.installed[0].policy, "Pinned");
    assert_eq!(data.requests[0].candidates[0].sha256, descriptor.sha256);
}

#[test]
fn quiet_presets_keep_owner_pause_and_use_monday_first() {
    let status =
        json!({"quiet_hours":{"windows":[],"manual_pause":{"reason":"break","until_unix":null}}});
    let weekdays = quiet_schedule(&status, &Command::Workdays).unwrap();
    assert_eq!(weekdays.windows.len(), 5);
    assert_eq!(
        schedule_label(&json!({"quiet_hours":weekdays,"quiet_schedule_label":"Custom schedule"})),
        "Weekdays 9 AM – 5 PM"
    );
    assert!(
        weekdays
            .windows
            .iter()
            .all(|w| w.day_of_week < 5 && w.start_minute == 540 && w.end_minute == 1020)
    );
    let nights = quiet_schedule(&status, &Command::Quiet(1380, 420)).unwrap();
    assert_eq!(nights.windows.len(), 7);
    let off = quiet_schedule(&json!({"quiet_hours":nights}), &Command::ClearQuiet).unwrap();
    assert!(off.windows.is_empty());
    assert_eq!(off.manual_pause, nights.manual_pause);
    assert!(off.manual_pause.is_some());
}

#[tokio::test]
async fn chat_test_is_authenticated_and_returns_timed_reply() -> Result<()> {
    exercise_chat(false).await
}
#[tokio::test]
async fn chat_retries_when_default_alias_is_unsupported() -> Result<()> {
    exercise_chat(true).await
}
#[cfg(test)]
async fn exercise_chat(strict: bool) -> Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let node = Node {
        base: format!("http://{}/api/v1", listener.local_addr()?),
        http: Client::builder().no_proxy().build()?,
        token: "wire-test".into(),
    };
    let server = tokio::spawn(async move {
        for retry in 0..=u8::from(strict) {
            let (socket, _) =
                tokio::time::timeout(Duration::from_secs(2), listener.accept()).await??;
            let mut reader = BufReader::new(socket);
            let mut line = String::new();
            reader.read_line(&mut line).await?;
            assert_eq!(line, "POST /e/b_1/v1/chat/completions HTTP/1.1\r\n");
            let mut length = 0;
            let mut auth = false;
            loop {
                line.clear();
                ensure!(reader.read_line(&mut line).await? > 0, "Incomplete request");
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    if name.eq_ignore_ascii_case("content-length") {
                        length = value.trim().parse()?;
                    }
                    if name.eq_ignore_ascii_case("authorization") {
                        auth = value.trim() == "Bearer wire-test";
                    }
                }
            }
            assert!(auth);
            let mut bytes = vec![0; length];
            reader.read_exact(&mut bytes).await?;
            let mut expected = json!({"model":"default","messages":[{"role":"user","content":"Reply in 4 words or fewer: Ready!"}],"max_tokens":96,"stream":false});
            if retry > 0 {
                expected.as_object_mut().unwrap().remove("model");
            }
            assert_eq!(serde_json::from_slice::<Value>(&bytes)?, expected);
            let (status, reply) = if strict && retry == 0 {
                (
                    "400 Bad Request",
                    r#"{"error":{"code":"unsupported_capability"}}"#,
                )
            } else {
                (
                    "200 OK",
                    if strict {
                        r#"{"choices":[{"message":{"content":"","reasoning_content":"thinking"}}]}"#
                    } else {
                        r#"{"choices":[{"message":{"content":"Ready!"}}]}"#
                    },
                )
            };
            reader
            .get_mut()
            .write_all(
                format!(
                    "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{reply}",
                    reply.len()
                )
                .as_bytes(),
            )
            .await?;
        }
        Ok::<(), anyhow::Error>(())
    });
    let result = node.dispatch(Command::TestEndpoint("b_1".into())).await?;
    server.await??;
    let Event::TestResult(id, Ok(reply)) = result else {
        anyhow::bail!("Missing result")
    };
    assert_eq!(id, "b_1");
    assert!(reply.starts_with("Ready · ") && reply.ends_with("s"));
    Ok(())
}

#[test]
fn availability_and_target_labels_survive_grouping() {
    let mut list = bindings(
        &json!({"bindings":[{"binding":{"binding_id":"b_1","node_alias":"Desk","model_id":"abc"},"target_label":"RTX 3060"}]}),
        &json!({"cols":["state","binding_id","tok_s","policy_filtered"],"rows":[["busy","b_1",22.5,true]]}),
    );
    let b = &mut list[0];
    assert_eq!(b.state, "Busy");
    assert!(b.policy_filtered);
    assert_eq!(b.tok_s, Some(22.5));
    assert_eq!(b.target_label, "RTX 3060");
    b.display = "Bright Model".into();
    assert_eq!(groups(&list, "bright").len(), 1);
}
