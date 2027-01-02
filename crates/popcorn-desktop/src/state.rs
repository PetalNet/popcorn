use crate::services::DesktopPrefs;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_QUOTA_GB: u32 = 500;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Page {
    #[default]
    Home,
    Usage,
    Endpoints,
    Models,
    Settings,
}
impl Page {
    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Usage => "Usage",
            Self::Endpoints => "Connect",
            Self::Models => "Models",
            Self::Settings => "Settings",
        }
    }
}
#[derive(Default, PartialEq, Eq, Copy, Clone)]
pub enum Sheet {
    #[default]
    None,
    QrInvite,
    PairMobile,
    RequestModel,
    CreateCollective,
    JoinCollective,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayCommand {
    Open,
    Pause,
    Resume,
    Stop,
    Quit,
}
#[derive(Clone)]
pub enum Command {
    Refresh,
    RenameNode(String),
    CompleteOnboarding {
        pair_phone: bool,
    },
    SetProfile(String),
    ClearQuiet,
    Workdays,
    JoinCollective(String),
    RemoveModel(String, String),
    ImportLocal(String, String),
    SyncOpenCode,
    ConnectTool(String),
    CancelRequest(String),
    CopyToken,
    DetectTools,
    AcceptTarget {
        id: String,
        anyway: bool,
        target: String,
        model: String,
        sha256: String,
    },
    Control(TrayCommand),
    Quota(u32),
    Policy(String, String, String),
    SetModelContext(String, String, u32),
    CheckUpdate {
        silent: bool,
    },
    InstallUpdate(String, String),
    TestEndpoint(String),
    Confirm(String, String, bool),
    Catalog(usize, String, String),
    Install(String, Box<popcorn_core::ModelDescriptor>),
    Propose(String, Box<popcorn_core::ModelDescriptor>),
    Quiet(u16, u16),
    Invite(String, bool, u64),
    PairPhone(String, u64),
    Create(String),
    Accept(String, bool),
    Request(String, String),
}
#[derive(Clone, Deserialize, Default)]
#[serde(default)]
pub struct Device {
    #[serde(default)]
    pub node_version: String,
    pub name: String,
    pub target: String,
    pub profile: String,
    pub manual_paused: bool,
    pub quiet_now: bool,
    pub quiet_schedule: String,
    pub eligible_any: bool,
    pub standby_reason: String,
    pub targets_summary: String,
    pub vram_gb: f32,
    pub reserve_gb: f32,
    pub manual_pause_until_unix: Option<i64>,
    pub paused: bool,
    pub running: Option<Run>,
    pub filtered: Option<bool>,
    pub quota_gb: u32,
    pub pinned_gb: f32,
}
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct Run {
    pub model: String,
    pub requester: String,
    pub collective: String,
    pub harness: String,
    pub binding_id: String,
    pub metrics: [String; 4],
    pub combined: bool,
    pub vram: [f32; 4],
}
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct PeerInfo {
    pub node_alias: String,
    pub target_label: String,
    pub available_vram_gb: f32,
    pub state: String,
    pub model_count: usize,
}
#[derive(Default, Deserialize)]
pub struct Collective {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub pending_redemptions: Vec<String>,
    #[serde(default)]
    pub peers: Vec<PeerInfo>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Usage {
    pub confirmed: Option<[f32; 2]>,
    pub pending: Option<u32>,
    pub disputed: Option<u32>,
    pub hours: Option<[[u8; 24]; 7]>,
    pub days: Option<[[f32; 2]; 7]>,
    pub recent: Vec<String>,
    #[serde(default, deserialize_with = "crate::telemetry::recent_runs")]
    pub recent_runs: Vec<RecentRun>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct RecentRun {
    pub role: String,
    pub model_id: String,
    pub provider_alias: Option<String>,
    pub consumer_alias: Option<String>,
    pub ended_at_unix: i64,
    pub compute_seconds: f32,
}
#[derive(Deserialize, Default, Clone)]
pub struct Binding {
    #[serde(default)]
    pub workload_kind: String,
    #[serde(skip)]
    pub local: bool,
    #[serde(skip)]
    pub display: String,
    #[serde(skip)]
    pub state: String,
    #[serde(skip)]
    pub tok_s: Option<f64>,
    #[serde(default)]
    pub target_label: String,
    pub binding_id: String,
    pub model_id: String,
    #[serde(default)]
    pub node_id: String,
    #[serde(default)]
    pub model_sha256: String,
    pub node_alias: String,
    #[serde(default)]
    pub target_id: String,
    #[serde(default)]
    pub collective_id: String,
    #[serde(default)]
    pub verified: Vec<String>,
    #[serde(default)]
    pub policy_filtered: bool,
}
impl Binding {
    pub fn is_chat(&self) -> bool {
        self.workload_kind == "chat_completions"
            || (self.workload_kind.is_empty() && self.verified.iter().any(|v| v == "chat"))
    }
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:7410/e/{}/v1", self.binding_id)
    }
}
pub fn groups<'a>(bindings: &'a [Binding], query: &str) -> BTreeMap<&'a str, Vec<&'a Binding>> {
    let q = query.trim().to_lowercase();
    let mut result = BTreeMap::<_, Vec<_>>::new();
    for b in bindings {
        if q.is_empty()
            || [
                &b.model_id,
                &b.display,
                &b.target_label,
                &b.node_alias,
                &b.target_id,
                &b.binding_id,
                &b.collective_id,
            ]
            .iter()
            .any(|s| s.to_lowercase().contains(&q))
        {
            result.entry(b.model_id.as_str()).or_default().push(b);
        }
    }
    result
}
#[derive(Deserialize)]
pub struct Request {
    #[serde(default)]
    pub collective_id: String,
    pub id: String,
    pub model: String,
    pub claims: u32,
    pub desired: u32,
    #[serde(default)]
    pub accepted: bool,
    #[serde(default)]
    pub candidates: Vec<popcorn_core::ModelDescriptor>,
    #[serde(default)]
    pub already_claimed: bool,
}
impl Request {
    pub fn full(&self) -> bool {
        self.already_claimed || self.claims >= self.desired
    }
    #[cfg(test)]
    fn accept(&mut self, anyway: bool) {
        if !self.accepted && (!self.full() || anyway) {
            self.accepted = true;
            self.claims += 1
        }
    }
}
#[derive(Default)]
pub struct InstalledModel {
    pub sha256: String,
    pub model_id: String,
    pub name: String,
    pub target_id: String,
    pub target_label: String,
    pub size_gb: f32,
    pub quantization: String,
    pub context_length: u32,
    pub is_chat: bool,
    pub pinned: bool,
    pub policy: String,
}
impl InstalledModel {
    pub fn matches(&self, m: &Model) -> bool {
        self.model_id == m.id || (!self.sha256.is_empty() && self.sha256 == m.sha256)
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum ModelSort {
    #[default]
    Official,
    Downloads,
    Likes,
    Newest,
    FitsBest,
    Smallest,
}
impl ModelSort {
    pub const ALL: [Self; 6] = [
        Self::Official,
        Self::Downloads,
        Self::Likes,
        Self::Newest,
        Self::FitsBest,
        Self::Smallest,
    ];
    pub const LOCAL: [Self; 3] = [Self::FitsBest, Self::Smallest, Self::Official];
    pub fn label(self) -> &'static str {
        match self {
            Self::Downloads => "Popular",
            Self::Official => "Official",
            Self::Likes => "Most Liked",
            Self::Newest => "Newest",
            Self::FitsBest => "Best Fit",
            Self::Smallest => "Smallest",
        }
    }
    pub fn api_key(self) -> &'static str {
        match self {
            Self::Downloads => "downloads",
            Self::Official => "official",
            Self::Likes => "likes",
            Self::Newest => "newest",
            Self::FitsBest | Self::Smallest => "downloads",
        }
    }
    pub fn is_remote(self) -> bool {
        matches!(
            self,
            Self::Downloads | Self::Official | Self::Likes | Self::Newest
        )
    }
}
#[derive(Default, Clone)]
pub struct Model {
    pub sha256: String,
    pub size_gb: f32,
    pub quantization: String,
    pub context_length: u32,
    pub workload: String,
    pub installed: bool,
    pub descriptor: Option<popcorn_core::ModelDescriptor>,
    pub id: String,
    pub per_target: BTreeMap<String, (String, String)>,
    pub catalog: String,
    pub repo: String,
    pub trust: String,
    pub name: String,
    pub fit: String,
}
#[derive(Default)]
pub struct GpuTarget {
    pub id: String,
    pub label: String,
    pub backend: String,
    pub vendor: String,
    pub vram_gb: f32,
    pub reserve_gb: f32,
}
#[derive(Default)]
pub struct Snapshot {
    pub onboarding_completed: bool,
    pub installed: Vec<InstalledModel>,
    pub has_local_token: bool,
    pub devices: Vec<Device>,
    pub targets: Vec<GpuTarget>,
    pub collectives: Vec<Collective>,
    pub usage: Usage,
    pub bindings: Vec<Binding>,
    pub requests: Vec<Request>,
    pub models: Vec<Model>,
    pub autostart: Option<bool>,
}
#[derive(Default)]
pub struct State {
    pub page: Page,
    pub dark: bool,
    pub selected: usize,
    pub sheet: Sheet,
    pub expanded: Option<String>,
    pub limit: usize,
    pub catalog: usize,
    pub target: usize,
    pub model_sort: ModelSort,
    pub hf_query: String,
    pub extra: [Vec<Model>; 2],
    pub update: crate::services::UpdateState,
    pub later: bool,
    pub confirm_on_redeem: bool,
    pub invite_generation: u64,
    pub tests: BTreeMap<String, Option<Result<String, String>>>,
    pub data: Snapshot,
    pub live: bool,
    pub message: String,
    pub qr: Option<String>,
    pub onboarding_active: bool,
    pub onboarding_step: usize,
    pub onboarding_auto_checked: bool,
    pub onboarding_collective_tab: usize,
    pub invite_loading: bool,
    pub searching: bool,
    pub searched: bool,
    pub importing: bool,
    pub removing: Option<(String, String)>,
    pub renaming: bool,
    pub storage_open: bool,
    pub group_busy: bool,
    pub advance_after_group: bool,
    pub invite_tab: usize,
    pub downloading: BTreeSet<(String, String)>,
    pub harness_status: Vec<(String, bool)>,
    pub copied_at: Option<std::time::Instant>,
    pub quiet_custom_open: bool,
    pub collective: usize,
}
impl Snapshot {
    pub fn model_name(&self, id: &str) -> String {
        let name = self
            .models
            .iter()
            .find(|m| m.id == id)
            .map(|m| m.name.as_str())
            .or_else(|| {
                self.installed
                    .iter()
                    .find(|m| m.model_id == id)
                    .map(|m| m.name.as_str())
            })
            .unwrap_or(id);
        friendly(name, "Shared model")
    }
}
pub const SETUP_STEPS: [&str; 6] = ["Name", "Sharing", "Group", "Models", "Connect", "Phone"];

impl State {
    pub fn model_name(&self, id: &str) -> String {
        self.data.model_name(id)
    }
    pub fn reconcile_downloads(&mut self, next: &Snapshot) {
        self.downloading.retain(|(target, id)| {
            !next
                .installed
                .iter()
                .any(|m| &m.model_id == id && &m.target_id == target)
        })
    }
    pub fn target_id(&self) -> &str {
        self.data.targets.get(self.target).map_or("", |t| &t.id)
    }
    pub fn resolve_accept(&self, command: Command) -> Command {
        let Command::Accept(id, anyway) = command else {
            return command;
        };
        let candidate = self
            .data
            .requests
            .iter()
            .find(|r| r.id == id)
            .and_then(|r| r.candidates.first());
        match (candidate, self.data.targets.get(self.target)) {
            (Some(m), Some(t)) if !m.sha256.is_empty() => Command::AcceptTarget {
                id,
                anyway,
                target: t.id.clone(),
                model: m.id.clone(),
                sha256: m.sha256.clone(),
            },
            _ => Command::Accept(id, anyway),
        }
    }
    pub fn check_setup(&mut self, data: &Snapshot, prefs: &DesktopPrefs) -> bool {
        if self.onboarding_auto_checked {
            return false;
        }
        self.onboarding_auto_checked = true;
        self.onboarding_active = !data.onboarding_completed && !prefs.onboarding_paused;
        if !data.onboarding_completed {
            self.onboarding_step = prefs
                .onboarding_step
                .unwrap_or(0)
                .min(SETUP_STEPS.len() - 1);
        }
        self.onboarding_active
    }
    #[cfg(test)]
    pub fn new() -> Self {
        Self {
            data: sample(),
            ..Self::default()
        }
    }
    pub fn navigate(&mut self, p: Page) {
        self.page = p;
        self.sheet = Sheet::None;
    }
    pub fn toggle(&mut self) {
        self.dark = !self.dark
    }
    pub fn node(&self) -> &Device {
        &self.data.devices[self.selected]
    }
    pub fn at_cap(&self) -> bool {
        self.node().pinned_gb >= self.node().quota_gb as f32
    }
    #[cfg(test)]
    pub fn simulate(&mut self, c: &Command) {
        let d = &mut self.data.devices[self.selected];
        match c {
            Command::Control(TrayCommand::Pause) => d.paused = true,
            Command::Control(TrayCommand::Resume) => d.paused = false,
            Command::Control(TrayCommand::Stop) => {
                d.paused = true;
                d.running = None;
            }
            Command::Quota(gb) => d.quota_gb = (*gb).min(MAX_QUOTA_GB),
            Command::Accept(id, anyway) => {
                if let Some(r) = self.data.requests.iter_mut().find(|r| r.id == *id) {
                    r.accept(*anyway)
                }
            }
            Command::Create(name) => self.data.collectives.push(Collective {
                pending_redemptions: vec![],
                peers: vec![],
                id: name.clone(),
                name: name.clone(),
                summary: "Sample Collective".into(),
            }),
            Command::Request(_, model) => {
                self.message = format!("Sample request for {model} • Nothing sent")
            }
            _ => {}
        }
    }
}
#[cfg(test)]
fn sample() -> Snapshot {
    let mut data = Snapshot::default();
    for (i, (name, target)) in [
        ("Studio", "M4 Max · 64 GB"),
        ("Workstation", "RTX 4090 · 24 GB"),
        ("Notebook", "M3 Pro · 18 GB"),
    ]
    .into_iter()
    .enumerate()
    {
        data.devices.push(Device {
            name: name.into(),
            target: target.into(),
            profile: "Auto".into(),
            quiet_schedule: "23:00 – 07:00".into(),
            filtered: Some(true),
            quota_gb: 80 - i as u32 * 20,
            pinned_gb: 32.4,
            running: (i == 0).then(|| Run {
                model: "Qwen3 32B".into(),
                requester: "Maya".into(),
                collective: "Family".into(),
                harness: "OpenCode".into(),
                binding_id: "b_001".into(),
                metrics: ["42.8 tok/s", "2,354", "00:55", "0 / 2"].map(String::from),
                combined: false,
                vram: [19.6, 4.4, 32., 8.],
            }),
            ..Default::default()
        });
    }
    for (id, summary) in [
        ("Family", "6 Members · 9 Nodes"),
        ("Lab", "18 Members · 27 Nodes"),
    ] {
        data.collectives.push(Collective {
            pending_redemptions: vec![],
            peers: vec![],
            id: id.into(),
            name: id.into(),
            summary: summary.into(),
        });
    }
    for (i, name) in ["Studio", "Avery", "Rowan", "Jules", "Sam", "Lee", "Kai"]
        .into_iter()
        .enumerate()
    {
        data.bindings.push(Binding {
            workload_kind: "chat_completions".into(),
            binding_id: format!("b_{:03}", i + 1),
            model_id: ["Qwen3 32B", "Gemma 3 12B", "Llama 3.2 3B"][i % 3].into(),
            node_alias: name.into(),
            target_id: ["Metal", "CUDA"][i % 2].into(),
            collective_id: data.collectives[i % 2].name.clone(),
            verified: vec!["Chat".into(), "Tools".into()],
            policy_filtered: i % 2 == 0,
            ..Default::default()
        });
    }
    data.usage = Usage {
        confirmed: Some([24.6, 11.8]),
        pending: Some(3),
        disputed: Some(1),
        hours: Some(std::array::from_fn(|d| {
            std::array::from_fn(|h| {
                if !(7..23).contains(&h) {
                    4
                } else {
                    ((h * h + d * 3 + h * d) % 7).min(3) as u8
                }
            })
        })),
        days: Some([
            [3., 1.],
            [2., 1.5],
            [4., 2.],
            [3., 1.],
            [5., 3.],
            [4., 2.],
            [3.6, 1.3],
        ]),
        recent_runs: vec![],
        recent: vec![
            "Qwen3 32B    Family    18 min    Confirmed".into(),
            "Gemma 3 12B    Lab    6 min    Pending".into(),
        ],
    };
    for (i, name) in [
        "Qwen3 8B",
        "Gemma 3 27B",
        "Llama 3.1 70B",
        "DeepSeek R1 14B",
        "Lab GGUF",
    ]
    .into_iter()
    .enumerate()
    {
        if i < 2 {
            data.requests.push(Request {
                id: i.to_string(),
                model: name.into(),
                claims: i as u32,
                desired: 1,
                accepted: false,
                candidates: vec![],
                already_claimed: false,
                collective_id: String::new(),
            });
        }
        data.models.push(Model {
            descriptor: None,
            id: name.into(),
            per_target: Default::default(),
            catalog: CATALOGS[i.saturating_sub(2)].into(),
            name: name.into(),
            fit: ["Great Fit", "Tight Fit", "Won't Fit"][i % 3].into(),
            ..Default::default()
        });
    }
    data
}
pub const CATALOGS: [&str; 3] = ["Starter", "Hugging Face", "Local File"];
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn navigation_controls_and_claims() {
        let mut s = State::new();
        s.navigate(Page::Models);
        s.toggle();
        assert!(s.dark && s.page == Page::Models);
        s.simulate(&Command::Control(TrayCommand::Pause));
        assert!(s.node().paused);
        s.simulate(&Command::Control(TrayCommand::Resume));
        assert!(!s.node().paused);
        s.simulate(&Command::Control(TrayCommand::Stop));
        assert!(s.node().running.is_none());
        s.simulate(&Command::Quota(32));
        assert!(s.at_cap());
        for (requested, expected) in [(150, 150), (500, 500), (501, 500)] {
            s.simulate(&Command::Quota(requested));
            assert_eq!(s.node().quota_gb, expected);
        }
        for anyway in [false, true, true] {
            s.simulate(&Command::Accept("1".into(), anyway));
            assert_eq!(s.data.requests[1].accepted, anyway);
        }
        assert_eq!(s.data.requests[1].claims, 2);
    }
    #[test]
    fn large_collective() {
        let bindings: Vec<_> = (0..1500)
            .map(|i| Binding {
                binding_id: format!("b_{i}"),
                model_id: format!("model {}", i % 5),
                node_alias: format!("Node {i}"),
                ..Default::default()
            })
            .collect();
        let start = std::time::Instant::now();
        let all = groups(&bindings, "");
        assert_eq!(all.len(), 5);
        assert_eq!(all["model 3"].len(), 300);
        for b in &bindings {
            assert_eq!(
                b.url(),
                format!("http://127.0.0.1:7410/e/{}/v1", b.binding_id)
            );
        }
        let one = groups(&bindings, " NODE 1499 ");
        assert_eq!(one["model 4"].len(), 1);
        assert_eq!(one["model 4"][0].binding_id, "b_1499");
        assert!(start.elapsed() < std::time::Duration::from_secs(1));
    }
}

#[derive(PartialEq, Debug)]
pub enum Sharing {
    Serving,
    Ready,
    Standby,
    Quiet,
    Paused,
    ManualOff,
}
impl Device {
    pub fn sharing(&self) -> Sharing {
        if self.running.is_some() {
            Sharing::Serving
        } else if self.manual_paused || self.standby_reason == "manual_pause" {
            Sharing::Paused
        } else if self.quiet_now || self.standby_reason == "quiet_hours" {
            Sharing::Quiet
        } else if self.eligible_any || self.standby_reason == "ready" {
            Sharing::Ready
        } else if self.standby_reason == "manual_off" {
            Sharing::ManualOff
        } else {
            Sharing::Standby
        }
    }
}
pub fn friendly(raw: &str, fallback: &str) -> String {
    if raw.trim().is_empty()
        || raw == "—"
        || raw.strip_prefix("Node-").is_some_and(|suffix| {
            suffix.len() >= 8 && suffix.bytes().all(|b| b.is_ascii_hexdigit())
        })
        || raw
            .split(|c: char| !c.is_ascii_hexdigit())
            .any(|part| part.len() >= 12)
    {
        fallback.into()
    } else {
        raw.replace("policy_filtered", "Filtered by policy")
    }
}
impl Command {
    pub fn download_id(&self) -> Option<(String, String)> {
        match self {
            Self::Install(t, m) => Some((t.clone(), m.id.clone())),
            Self::AcceptTarget { target, model, .. } => Some((target.clone(), model.clone())),
            Self::Accept(id, _) => Some((String::new(), id.clone())),
            _ => None,
        }
    }
}

#[test]
fn setup_restores_progress_and_respects_pause() {
    for (saved, paused, step) in [
        (None, false, 0),
        (Some(2), false, 2),
        (Some(4), false, 4),
        (Some(5), true, 5),
        (Some(99), false, 5),
        (Some(3), true, 3),
    ] {
        let prefs = DesktopPrefs {
            onboarding_step: saved,
            onboarding_paused: paused,
            ..Default::default()
        };
        let mut state = State::default();
        assert_eq!(state.check_setup(&Snapshot::default(), &prefs), !paused);
        assert_eq!(state.onboarding_active, !paused);
        assert_eq!(state.onboarding_step, step);
    }
}

#[test]
fn setup_is_checked_only_once_per_session() {
    let mut s = State::default();
    let mut data = Snapshot::default();
    assert!(s.check_setup(&data, &DesktopPrefs::default()));
    s.onboarding_step = 3;
    assert!(!s.check_setup(&data, &DesktopPrefs::default()));
    assert_eq!(s.onboarding_step, 3);
    s.onboarding_active = false;
    assert!(!s.check_setup(&data, &DesktopPrefs::default()));
    assert!(!s.onboarding_active);
    data.onboarding_completed = true;
    let mut returning = State::default();
    assert!(!returning.check_setup(&data, &DesktopPrefs::default()));
    assert!(returning.onboarding_auto_checked && !returning.onboarding_active);
}

#[test]
fn sharing_distinguishes_automatic_standby_from_an_owner_pause() {
    let mut d = Device {
        paused: true,
        ..Default::default()
    };
    for (reason, expected) in [
        ("active_use", Sharing::Standby),
        ("battery", Sharing::Standby),
        ("gaming", Sharing::Standby),
        ("manual_off", Sharing::ManualOff),
        ("ready", Sharing::Ready),
        ("quiet_hours", Sharing::Quiet),
        ("manual_pause", Sharing::Paused),
    ] {
        d.standby_reason = reason.into();
        assert_eq!(d.sharing(), expected);
    }
    d.running = Some(Run::default());
    assert_eq!(d.sharing(), Sharing::Serving);
    assert_eq!(friendly("Node-abcd1234", "This computer"), "This computer");
    assert_eq!(friendly(&"f".repeat(64), "Member"), "Member");
}

#[test]
fn accepting_uses_selected_gpu_and_tracks_the_new_installation() {
    let model = popcorn_runtime::ModelCatalogManager::bundled().remove(0);
    let mut s = State::new();
    s.data.targets = ["a", "b"]
        .map(|id| GpuTarget {
            id: id.into(),
            ..Default::default()
        })
        .into();
    s.target = 1;
    s.data.requests[0].candidates.push(model.clone());
    let command = s.resolve_accept(Command::Accept("0".into(), true));
    assert_eq!(command.download_id(), Some(("b".into(), model.id.clone())));
    assert!(
        matches!(command,Command::AcceptTarget{anyway:true,target,sha256,..} if target=="b" && sha256==model.sha256)
    );
    let installed = |target: &str| InstalledModel {
        model_id: model.id.clone(),
        target_id: target.into(),
        ..Default::default()
    };
    s.data.installed.push(installed("a"));
    s.downloading.insert(("b".into(), model.id.clone()));
    let mut next = Snapshot::default();
    next.installed.push(installed("a"));
    s.reconcile_downloads(&next);
    assert!(s.downloading.contains(&("b".into(), model.id.clone())));
    next.installed.push(installed("b"));
    s.reconcile_downloads(&next);
    assert!(s.downloading.is_empty());
}

#[test]
fn settings_is_a_page() {
    let mut state = State::new();
    state.sheet = Sheet::QrInvite;
    state.navigate(Page::Settings);
    assert_eq!(state.page, Page::Settings);
    assert!(state.sheet == Sheet::None);
    state.navigate(Page::Home);
    assert!(state.sheet == Sheet::None);
}

#[test]
fn same_model_from_another_catalog() {
    let installed = InstalledModel {
        model_id: "starter".into(),
        sha256: "hash".into(),
        ..Default::default()
    };
    let mut hf = Model {
        id: "hf".into(),
        sha256: "hash".into(),
        ..Default::default()
    };
    assert!(installed.matches(&hf));
    hf.sha256.clear();
    assert!(!installed.matches(&hf));
    hf.id = "starter".into();
    assert!(installed.matches(&hf));
}
