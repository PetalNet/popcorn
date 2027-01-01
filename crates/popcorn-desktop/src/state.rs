use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Page {
    #[default]
    Home,
    Usage,
    Endpoints,
    Models,
}
#[derive(Default, PartialEq, Eq, Copy, Clone)]
pub enum Sheet {
    #[default]
    None,
    Settings,
    QrInvite,
    RequestModel,
    Onboarding,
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
    Control(TrayCommand),
    Quota(u32),
    Policy(String, String, String),
    Update,
    Catalog(usize, String),
    Install(String, Box<popcorn_core::ModelDescriptor>),
    Propose(String, Box<popcorn_core::ModelDescriptor>),
    Quiet(u16, u16),
    Invite(String),
    Create(String),
    Accept(String, bool),
    Request(String, String),
}
#[derive(Clone, Deserialize, Default)]
#[serde(default)]
pub struct Device {
    pub name: String,
    pub target: String,
    pub profile: String,
    pub quiet: String,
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
#[derive(Default, Deserialize)]
pub struct Collective {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub summary: String,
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
}
#[derive(Deserialize, Default, Clone)]
pub struct Binding {
    pub binding_id: String,
    pub model_id: String,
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
    pub id: String,
    pub model: String,
    pub claims: u32,
    pub desired: u32,
    #[serde(default)]
    pub accepted: bool,
}
impl Request {
    pub fn full(&self) -> bool {
        self.claims >= self.desired
    }
    fn accept(&mut self, anyway: bool) {
        if !self.accepted && (!self.full() || anyway) {
            self.accepted = true;
            self.claims += 1
        }
    }
}
#[derive(Deserialize)]
pub struct Model {
    pub descriptor: Option<popcorn_core::ModelDescriptor>,
    pub id: String,
    pub per_target: BTreeMap<String, (String, String)>,
    pub catalog: String,
    pub name: String,
    pub fit: String,
    pub policy: String,
}
#[derive(Default)]
pub struct Snapshot {
    pub devices: Vec<Device>,
    pub targets: Vec<(String, String)>,
    pub collectives: Vec<Collective>,
    pub usage: Usage,
    pub bindings: Vec<Binding>,
    pub requests: Vec<Request>,
    pub models: Vec<Model>,
    pub autostart: Option<bool>,
    pub updater: Option<String>,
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
    pub extra: [Vec<Model>; 2],
    pub update_status: String,
    pub data: Snapshot,
    pub live: bool,
    pub message: String,
    pub qr: Option<String>,
    pub pairing: bool,
    pub collective: usize,
}
impl State {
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
    pub fn simulate(&mut self, c: &Command) {
        let d = &mut self.data.devices[self.selected];
        match c {
            Command::Control(TrayCommand::Pause) => d.paused = true,
            Command::Control(TrayCommand::Resume) => d.paused = false,
            Command::Control(TrayCommand::Stop) => {
                d.paused = true;
                d.running = None;
            }
            Command::Quota(gb) => d.quota_gb = (*gb).min(120),
            Command::Accept(id, anyway) => {
                if let Some(r) = self.data.requests.iter_mut().find(|r| r.id == *id) {
                    r.accept(*anyway)
                }
            }
            Command::Create(name) => self.data.collectives.push(Collective {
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
            quiet: "23:00 – 07:00".into(),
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
            binding_id: format!("b_{:03}", i + 1),
            model_id: ["Qwen3 32B", "Gemma 3 12B", "Llama 3.2 3B"][i % 3].into(),
            node_alias: name.into(),
            target_id: ["Metal", "CUDA"][i % 2].into(),
            collective_id: data.collectives[i % 2].name.clone(),
            verified: vec!["Chat".into(), "Tools".into()],
            policy_filtered: i % 2 == 0,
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
            });
        }
        data.models.push(Model {
            descriptor: None,
            id: name.into(),
            per_target: Default::default(),
            catalog: CATALOGS[i.saturating_sub(2)].into(),
            name: name.into(),
            fit: ["Great Fit", "Tight Fit", "Won't Fit"][i % 3].into(),
            policy: ["Pinned", "Allowed", "Blocked"][i % 3].into(),
        });
    }
    data
}
pub const CATALOGS: [&str; 3] = ["Starter", "Hugging Face", "Custom"];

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
        s.simulate(&Command::Quota(130));
        assert_eq!(s.node().quota_gb, 120);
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
