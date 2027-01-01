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
    Update(String),
    Catalog(usize, Vec<Model>),
    Message(String),
    Ticket(String, String),
}
const API: &str = "http://127.0.0.1:7410/api/v1";

fn token() -> Result<String> {
    let raw = std::env::var("POPCORN_LOCAL_TOKEN").or_else(|_| {
        let dir = std::env::var_os("POPCORN_DATA_DIR")
            .map(std::path::PathBuf::from)
            .or_else(|| dirs::data_local_dir().map(|d| d.join("popcorn")))
            .context("No data directory")?;
        std::fs::read_to_string(dir.join("local_token")).context("No token")
    })?;
    ensure!(!raw.trim().is_empty(), "Empty credential");
    Ok(raw.trim().into())
}
fn segment(id: &str) -> Result<&str> {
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
    let mut filtered = std::collections::HashSet::new();
    if let (Some(id), Some(policy)) = (col("binding_id"), col("policy_filtered")) {
        for r in rows(availability, "rows") {
            if r[policy] == true
                && let Some(id) = r[id].as_str()
            {
                filtered.insert(id);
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
        binding.policy_filtered |=
            row["policy_filtered"] == true || filtered.contains(binding.binding_id.as_str());
        result.push(binding);
    }
    result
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
    if d.name.is_empty() {
        d.name = status["node_alias"].as_str().unwrap_or("Local Node").into();
    }
    if d.target.is_empty() {
        d.target = field(&status["targets"][0], "label");
    }
    if d.quiet.is_empty() {
        d.quiet = "Unknown".into();
    }
    if d.profile.is_empty() {
        d.profile = match status["targets"][0]["sharing_profile"].as_str() {
            Some("manual") => "Manual",
            Some("dedicated") => "Dedicated",
            Some("auto") => "Auto",
            _ => "Unknown",
        }
        .into();
    }
    if let Some(bytes) = status["storage_quota_bytes"].as_u64() {
        d.quota_gb = (bytes / 1_000_000_000).min(120) as u32;
    }
    d.running = crate::telemetry::run(&status["running"]);
    if let Some(bytes) = models["used_bytes"].as_u64() {
        d.pinned_gb = bytes.saturating_add(models["reserved_bytes"].as_u64().unwrap_or_default())
            as f32
            / 1e9;
    }
    let targets: Vec<_> = rows(&status, "targets")
        .iter()
        .filter(|t| t["enabled"] != false)
        .map(|t| (field(t, "id"), field(t, "label")))
        .collect();
    let collectives: Vec<_> = rows(&status, "collectives")
        .iter()
        .map(|g| Collective {
            id: field(g, "collective_id"),
            name: field(g, "name"),
            summary: format!("{} Members", g["member_count"]),
        })
        .collect();
    let mut endpoints = bindings(&endpoints, &availability);
    let names: std::collections::HashMap<_, _> =
        collectives.iter().map(|c| (&c.id, &c.name)).collect();
    for b in &mut endpoints {
        if let Some(name) = names.get(&b.collective_id) {
            b.collective_id = (*name).clone();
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
    let requests = if requests.is_null() {
        &models
    } else {
        &requests
    };
    Ok(Snapshot {
        devices: vec![d],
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
        updater: status["updater"].as_str().map(String::from),
    })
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
        let (status, a, e, u, m, r) = tokio::join!(
            self.get("status"),
            self.get("availability"),
            self.get("endpoints"),
            self.get("usage"),
            self.get("models"),
            self.get("requests")
        );
        snapshot(
            status?,
            a.unwrap_or_default(),
            e.unwrap_or_default(),
            u.unwrap_or_default(),
            m.unwrap_or_default(),
            r.unwrap_or_default(),
        )
    }
    async fn dispatch(&self, c: Command) -> Result<Event> {
        let (path, body) = match c {
            Command::Create(name) => ("collectives".into(), json!({"name":name})),
            Command::Control(TrayCommand::Stop) => ("control/stop-now".into(), json!({})),
            Command::Control(TrayCommand::Resume) => ("control/resume".into(), json!({})),
            Command::Control(TrayCommand::Pause) => {
                ("control/pause".into(), json!({"seconds":7200}))
            }
            Command::Quota(gb) => (
                "control/quota".into(),
                json!({"bytes":u64::from(gb)*1_000_000_000}),
            ),
            Command::Invite(id) => (format!("collectives/{}/invite", segment(&id)?), json!({})),
            Command::Accept(id, false) => (format!("requests/{}/accept", segment(&id)?), json!({})),
            Command::Accept(id, true) => {
                let list = self.get("models").await?;
                let r = rows(&list, "requests")
                    .iter()
                    .find(|r| r["id"] == id)
                    .context("Request closed")?;
                (
                    "models/install".into(),
                    json!({"descriptor":r["candidates"][0],"pin":true}),
                )
            }
            Command::Install(target, m) => (
                "models/install".into(),
                json!({"target_id":target,"descriptor":m,"pin":true}),
            ),
            Command::Propose(id, m) => (
                "requests".into(),
                json!({"collective_id":id,"candidates":[m],"desired_node_count":1}),
            ),
            Command::Quiet(start, end) => {
                let status = self.get("status").await?;
                let mut schedule: popcorn_core::QuietHoursSchedule =
                    serde_json::from_value(status["quiet_hours"].clone())?;
                schedule.windows = (0..7)
                    .map(|day_of_week| popcorn_core::QuietWindow {
                        day_of_week,
                        start_minute: start,
                        end_minute: end,
                    })
                    .collect();
                schedule.validate()?;
                ("control/quiet-hours".into(), json!(schedule))
            }
            Command::Policy(target, id, choice) => {
                let list = self.get("models").await?;
                let p = serde_json::from_value(list["policies"][&target].clone())?;
                let policy = crate::catalog::edit(p, id, &choice);
                (
                    "control/policy".into(),
                    json!({"target_id":target,"policy":policy}),
                )
            }
            Command::Catalog(index, query) => {
                let list = self.get("models").await?;
                let status = self.get("status").await?;
                let targets: Vec<_> = rows(&status, "targets")
                    .iter()
                    .map(|t| (field(t, "id"), field(t, "label")))
                    .collect();
                let entries = if index == 1 {
                    let page = self
                        .request("models", None)
                        .query(&[("query", query)])
                        .timeout(Duration::from_secs(60))
                        .send()
                        .await?
                        .error_for_status()?
                        .json::<Value>()
                        .await?;
                    rows(&page, "models").to_vec()
                } else {
                    let bytes = tokio::fs::read(&query).await?;
                    popcorn_runtime::ModelCatalogManager::load_json(
                        &bytes,
                        popcorn_core::ModelCatalogOrigin::LocalFile,
                    )?
                    .into_iter()
                    .map(|m| json!(m))
                    .collect()
                };
                let entries = entries
                    .iter()
                    .map(|m| crate::catalog::model(m, &list["policies"], &targets))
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
        let timeout = if path.ends_with("/accept") || path == "models/install" {
            3600
        } else {
            15
        };
        let response = self
            .request(&path, Some(body))
            .timeout(Duration::from_secs(timeout))
            .send()
            .await?
            .error_for_status()?;
        if path.ends_with("/invite") {
            let reply = response.json::<Value>().await?;
            let token = reply["qr_base64url"]
                .as_str()
                .context("Missing Invite Ticket")?;
            popcorn_pqc::qr::QrCommitment::from_token(token)?;
            return Ok(Event::Ticket(
                path.split('/').nth(1).unwrap_or_default().into(),
                token.into(),
            ));
        }
        Ok(Event::Message("Node updated".into()))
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
async fn worker(mut commands: channel::UnboundedReceiver<Command>, events: mpsc::Sender<Event>) {
    let http = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(4))
        .build()
        .expect("HTTP client");
    let mut timer = tokio::time::interval(Duration::from_secs(3));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut polling = None::<tokio::task::JoinHandle<()>>;
    let mut tasks = tokio::task::JoinSet::new();
    loop {
        let cmd = tokio::select! {
            _=timer.tick()=>Command::Refresh,
            c=commands.recv()=>match c{Some(c)=>c,None=>break},
            Some(result)=tasks.join_next()=>{if let Ok(event)=result{let _=events.send(event);}timer.reset_immediately();continue}
        };
        if matches!(cmd, Command::Update) {
            tasks.spawn(async {
                Event::Update(
                    crate::services::check_update()
                        .await
                        .unwrap_or_else(|_| "Update check failed".into()),
                )
            });
            continue;
        }
        let Ok(token) = token() else {
            if events.send(Event::Offline).is_err() {
                break;
            }
            continue;
        };
        let node = Node {
            #[cfg(test)]
            base: API.into(),
            http: http.clone(),
            token,
        };
        if matches!(cmd, Command::Refresh) {
            if polling.as_ref().is_some_and(|t| !t.is_finished()) {
                continue;
            }
            let sender = events.clone();
            polling = Some(tokio::spawn(async move {
                let event = match node.poll().await {
                    Ok(data) => Event::Live(Box::new(data)),
                    Err(_) => Event::Offline,
                };
                let _ = sender.send(event);
            }));
        } else if matches!(
            cmd,
            Command::Accept(..)
                | Command::Install(..)
                | Command::Catalog(..)
                | Command::Create(..)
                | Command::Invite(..)
                | Command::Request(..)
                | Command::Propose(..)
        ) {
            tasks.spawn(async move {
                node.dispatch(cmd)
                    .await
                    .unwrap_or_else(|_| Event::Message("Node request failed".into()))
            });
        } else {
            if let Some(pending) = polling.take() {
                pending.abort();
            }
            let result = node
                .dispatch(cmd)
                .await
                .unwrap_or_else(|_| Event::Message("Node command failed".into()));
            let _ = events.send(result);
            timer.reset_immediately();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
            ("control/quota", json!({"bytes":120000000000u64})),
            ("requests/r_1/accept", json!({})),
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
        Command::Quota(120),
        Command::Accept("r_1".into(), false),
    ] {
        node.dispatch(cmd).await?;
    }
    server.await?
}
