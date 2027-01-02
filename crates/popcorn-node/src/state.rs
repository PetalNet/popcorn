use super::*;
use crate::{membership::Membership, peer::Peer};
use std::{
    fs,
    io::{Read, Write},
    sync::MutexGuard,
};
use tokio::sync::Notify;

pub(crate) fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    staged(path, &serde_json::to_vec(value)?)?
        .persist(path)
        .map_err(|err| err.error)?;
    Ok(())
}

// Keep temporary files on the destination volume. NamedTempFile owns cleanup
// on write, sync or publish failure and creates files with mode 0600 on Unix.
fn staged(path: &Path, data: &[u8]) -> Result<tempfile::NamedTempFile> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or(Missing)?)?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    Ok(file)
}

// A concurrent first launch must never overwrite another node's credentials.
fn private_write(path: &Path, data: &[u8]) -> Result<()> {
    staged(path, data)?
        .persist_noclobber(path)
        .map_err(|err| err.error)?;
    Ok(())
}

fn validate_private(meta: &fs::Metadata) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        ensure(meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)?;
    }
    #[cfg(unix)]
    ensure(std::os::unix::fs::MetadataExt::nlink(meta) == 1)?;
    ensure(meta.is_file())
}

// Keep the checked handle for all reads and permission changes. The data
// directory itself is trusted, but individual entries may have been replaced.
fn open_private(path: &Path) -> Result<Option<fs::File>> {
    let before = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    validate_private(&before)?;
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    // Reject a symlink or FIFO swapped in between the metadata check and open.
    // O_NOFOLLOW | O_NONBLOCK have different values across Unix ABIs.
    #[cfg(target_vendor = "apple")]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut opts, 0x100 | 0x4);
    #[cfg(all(target_os = "linux", any(target_arch = "x86", target_arch = "x86_64")))]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut opts, 0x20000 | 0x800);
    #[cfg(all(target_os = "linux", any(target_arch = "arm", target_arch = "aarch64")))]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut opts, 0x8000 | 0x800);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        opts.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = opts.open(path)?;
    let meta = file.metadata()?;
    validate_private(&meta)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        ensure((before.dev(), before.ino()) == (meta.dev(), meta.ino()))?;
        if meta.mode() & 0o7777 != 0o600 {
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
    }
    Ok(Some(file))
}

fn local_key(path: &Path) -> Result<String> {
    let file = match open_private(path)? {
        Some(file) => file,
        None => {
            let key = hex::encode(generate_bootstrap_secret()?);
            private_write(path, key.as_bytes())?;
            return Ok(key);
        }
    };
    let mut key = String::new();
    file.take(65).read_to_string(&mut key)?;
    ensure(key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()))?;
    Ok(key)
}
fn identity(dir: &Path) -> Result<RecoverySecret> {
    let path = dir.join("identity.enc");
    let existing = open_private(&path)?;
    let password = match std::env::var("POPCORN_KEYFILE_PASSWORD") {
        Ok(p) => p,
        Err(_) => local_key(&dir.join("keystore.key"))?,
    };
    if let Some(file) = existing {
        let file: EncryptedKeyfile = serde_json::from_reader(std::io::BufReader::new(file))?;
        return Ok(file.open(password)?.0);
    }
    let secret = RecoverySecret::generate()?;
    // Anchor the private keystore before enrollment in any shared Collective.
    let id = CollectiveId(generate_bootstrap_secret()?);
    let root = secret.derive_collective_root(&id, 1);
    let genesis = membership::genesis(id, &root, AdmissionPolicy::AnyMember)?;
    let manifest = RecoveryManifest {
        collective_id: id,
        generation: 1,
        pinned_genesis_digest: genesis.genesis_digest_sha384()?,
    };
    let file = EncryptedKeyfile::seal(&secret, &[manifest], password)?;
    private_write(&path, &serde_json::to_vec(&file)?)?;
    Ok(secret)
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Installation {
    pub model: ModelDescriptor,
    pub path: PathBuf,
    pub target: ComputeTargetId,
    pub pin: bool,
    pub provenance: String,
    #[serde(default)]
    pub context_override: Option<u32>,
}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Mapping {
    pub binding: EndpointBinding,
    pub remote: Option<BindingId>,
}
#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Registry {
    #[serde(default)]
    pub node_alias: Option<String>,
    #[serde(default)]
    pub onboarding_completed: bool,
    pub models: Vec<Installation>,
    pub bindings: BTreeMap<BindingId, Mapping>,
    pub profiles: BTreeMap<ComputeTargetId, SharingProfile>,
    pub quota: Option<u64>,
    pub notifications: Option<(chrono::NaiveDate, u32)>,
}
pub(crate) struct Run {
    pub binding: EndpointBinding,
    pub requester: String,
    pub start: Instant,
    pub tokens: u64,
}
pub(crate) struct Target {
    pub info: ComputeTarget,
    pub pool: PhysicalMemoryPool,
    pub gate: PriorityAdmissionGate,
    pub evaluator: rt::EligibilityEvaluator,
    pub eligible: bool,
    pub worker: Option<(String, rt::WorkerSupervisor)>,
    pub run: Option<Run>,
    pub wake: Arc<Notify>,
    pub device: String,
    pub member_targets: Vec<ComputeTargetId>,
}
impl Target {
    fn new(info: ComputeTarget, pool: PhysicalMemoryPool, device: String) -> Self {
        Self {
            evaluator: rt::EligibilityEvaluator::new(info.sharing_profile),
            info,
            pool,
            device,
            member_targets: Vec::new(),
            gate: Default::default(),
            eligible: false,
            worker: None,
            run: None,
            wake: Arc::new(Notify::new()),
        }
    }
}

fn combined_label(members: &[&Target]) -> String {
    let first = members[0].info.label.trim();
    if members.iter().all(|t| t.info.label.trim() == first) {
        return format!("{}× {first} (Combined)", members.len());
    }
    let labels = members
        .iter()
        .map(|t| t.info.label.trim())
        .collect::<Vec<_>>()
        .join(" + ");
    if labels.chars().count() > 53 {
        return format!(
            "{}… (Combined)",
            labels.chars().take(52).collect::<String>()
        );
    }
    format!("{labels} (Combined)")
}

pub(crate) struct Data {
    pub db: db::NodeState,
    pub registry: Registry,
    pub targets: BTreeMap<ComputeTargetId, Target>,
    pub schedule: QuietHoursSchedule,
    pub groups: BTreeMap<CollectiveId, Arc<CollectiveHandle>>,
    pub monitor: rt::ActivitySnapshot,
    pub port: u16,
}
pub struct CollectiveHandle {
    pub(crate) id: CollectiveId,
    pub(crate) endpoint: iroh::Endpoint,
    pub(crate) lan: Option<Arc<net::HouseholdLanEndpoint>>,
    pub(crate) root: MlDsa65KeyPair,
    pub(crate) key: MlDsa65KeyPair,
    pub(crate) path: PathBuf,
    pub(crate) state: Mutex<Group>,
}
pub(crate) struct Group {
    pub membership: Membership,
    pub store: db::CollectiveStore,
    pub peers: BTreeMap<NodeId, Arc<Peer>>,
    pub confirmations: BTreeMap<String, std::sync::mpsc::Sender<bool>>,
    pub offers: BTreeMap<(NodeId, ComputeTargetId), AvailabilityOffer>,
    pub last: BTreeMap<ComputeTargetId, (AvailabilityState, i64)>,
    pub seq: u64,
}
impl CollectiveHandle {
    pub(crate) fn lock(&self) -> MutexGuard<'_, Group> {
        self.state.lock().unwrap()
    }
    pub(crate) fn persist(&self, g: &Group) -> Result<()> {
        save(&self.path, &g.membership)
    }
    pub fn endpoint_addr(&self) -> EndpointAddr {
        self.endpoint.addr()
    }
    pub fn node_id(&self) -> NodeId {
        self.key.public.node_id(&self.id)
    }
    pub fn member_id(&self) -> MemberId {
        self.root.public.member_id(&self.id)
    }
    pub(crate) fn seal(&self, g: &mut Group) -> Result<Option<db::HistoryBatch>> {
        let m = &g.membership;
        Ok(g.store.seal_pending_batch(
            &self.key,
            m.delegation.body.serial,
            m.roster.revision,
            now(),
        )?)
    }
}
pub(crate) struct Inner {
    pub config: NodeConfig,
    pub secret: RecoverySecret,
    pub token: String,
    pub state: Mutex<Data>,
    pub storage: Mutex<Option<rt::ModelStorageManager>>,
    pub changed: Arc<Notify>,
    pub shutdown: tokio::sync::watch::Sender<bool>,
}
#[derive(Clone)]
pub struct PopcornNode(pub(crate) Arc<Inner>);
impl PopcornNode {
    pub async fn new(config: NodeConfig) -> Result<Self> {
        let hardware = tokio::task::spawn_blocking(rt::HardwareProfiler::profile)
            .await
            .map_err(|_| Invalid("hardware scan failed"))?;
        Self::with_hardware(config, hardware).await
    }
    pub async fn with_hardware(mut config: NodeConfig, hw: HardwareSnapshot) -> Result<Self> {
        ensure(
            config.loopback_bind.ip() == std::net::Ipv4Addr::LOCALHOST
                && !config.node_alias.trim().is_empty(),
        )?;
        let dir = config.data_dir.clone();
        fs::create_dir_all(&dir)?;
        let file = dir.join("registry.json");
        let mut registry: Registry = if file.try_exists()? {
            serde_json::from_slice(&fs::read(file)?)?
        } else {
            Registry::default()
        };
        let bundled = rt::ModelCatalogManager::bundled();
        for inst in &mut registry.models {
            if let Some(ctx) = inst.context_override {
                inst.model.recommended_context = ctx;
                continue;
            }
            if let Some(fresh) = bundled.iter().find(|m| m.sha256 == inst.model.sha256) {
                if fresh.recommended_context > inst.model.recommended_context {
                    inst.model.recommended_context = fresh.recommended_context;
                }
            } else if inst.model.workload_kind == WorkloadKind::ChatCompletions
                && inst.model.tags.iter().any(|t| t == "estimated-metadata")
                && inst.model.size_bytes >= 100_000_000
            {
                let (ctx, layers, kv_heads) = if inst.model.size_bytes < 3_000_000_000 {
                    (32768, 28, 4)
                } else if inst.model.size_bytes < 17_500_000_000 {
                    (32768, 32, 4)
                } else {
                    (16384, 48, 4)
                };
                if ctx > inst.model.recommended_context {
                    inst.model.recommended_context = ctx;
                    inst.model.n_layers = layers;
                    inst.model.n_kv_heads = kv_heads;
                }
            }
        }
        let onboarding = dir.join("onboarding.json");
        let settings: Value = if onboarding.try_exists()? {
            serde_json::from_slice(&fs::read(onboarding)?)?
        } else {
            Value::Null
        };
        if let Some(alias) = settings["node_alias"].as_str() {
            config.node_alias = alias.to_owned();
        }
        if let Some(profile) = config.sharing_profile_override {
            config.sharing_profile = profile;
        } else if let Some(profile) = settings.get("sharing_profile") {
            config.sharing_profile = serde_json::from_value(profile.clone())?
        }
        // WorkerConfig already discovers managed, Homebrew and PATH binaries
        // (including the platform executable suffix) when no override is set.
        if let Some(binary) = std::env::var_os("POPCORN_LLAMA_SERVER").filter(|p| !p.is_empty()) {
            for kind in [WorkloadKind::ChatCompletions, WorkloadKind::Embeddings] {
                config.workers.entry(kind).or_insert_with(|| {
                    let mut worker = rt::WorkerConfig::new(kind, "");
                    worker.binary = Some(PathBuf::from(&binary));
                    worker
                });
            }
        }
        let quota = registry
            .quota
            .or(settings["quota_bytes"].as_u64())
            .unwrap_or(config.storage_quota_bytes);
        let storage = rt::ModelStorageManager::new(dir.join("weights"), quota)?;
        let token = local_key(&dir.join("local_token"))?;
        let monitor = config.activity_monitor.clone();
        let work = dir.clone();
        let (secret, snapshot) =
            tokio::task::spawn_blocking(move || identity(&work).map(|s| (s, monitor.snapshot())))
                .await
                .map_err(|_| Invalid("initialization failed"))??;
        let mut db = db::NodeState::open(&dir)?;
        db.set_storage_quota(quota)?;
        let schedule = db.quiet_hours()?.unwrap_or(config.quiet_hours.clone());
        db.set_quiet_hours(&schedule)?;
        let mut targets = BTreeMap::new();
        let mut indices = BTreeMap::new();
        let llama_devices = detect_llama_devices(&config);
        let profile = |id: &ComputeTargetId| {
            config
                .sharing_profile_override
                .or_else(|| registry.profiles.get(id).copied())
                .unwrap_or(config.sharing_profile)
        };
        for mut info in hw.targets {
            let pool = hw
                .pools
                .iter()
                .find(|x| x.pool_id == info.memory_pool_id)
                .ok_or(Missing)?
                .clone();
            info.sharing_profile = profile(&info.id);
            if config.enable_cpu && info.backend == ComputeBackend::Cpu {
                info.enabled = true
            }
            let prefix = match info.backend {
                ComputeBackend::Cpu => "none",
                ComputeBackend::Cuda => {
                    if llama_devices.iter().any(|d| d.starts_with("CUDA"))
                        || !llama_devices.iter().any(|d| d.starts_with("Vulkan"))
                    {
                        "CUDA"
                    } else {
                        "Vulkan"
                    }
                }
                ComputeBackend::Metal => {
                    if llama_devices.iter().any(|d| d.starts_with("MTL"))
                        || llama_devices.is_empty()
                    {
                        "MTL"
                    } else {
                        "Metal"
                    }
                }
                ComputeBackend::Vulkan => "Vulkan",
                ComputeBackend::Rocm => "ROCm",
            };
            let index = indices.entry(prefix).or_insert(0);
            let device = if prefix == "none" {
                prefix.into()
            } else {
                format!("{prefix}{index}")
            };
            *index += 1;
            targets.insert(info.id.clone(), Target::new(info, pool, device));
        }
        // BTreeMap iteration keeps each device list in target ID order.
        let mut groups = std::collections::HashMap::new();
        for t in targets.values() {
            if t.info.enabled
                && !matches!(t.info.backend, ComputeBackend::Cpu | ComputeBackend::Metal)
            {
                groups
                    .entry(t.info.backend)
                    .or_insert_with(Vec::new)
                    .push(t);
            }
        }
        let mut combined = Vec::new();
        for (backend, members) in groups {
            if members.len() < 2 {
                continue;
            }
            let name = format!("{backend:?}-combined").to_ascii_lowercase();
            let id = ComputeTargetId::new(name.clone());
            let pool_id = MemoryPoolId::new(name);
            let sum = |bytes: fn(&Target) -> u64| {
                members
                    .iter()
                    .map(|t| bytes(t))
                    .fold(0, u64::saturating_add)
            };
            let info = ComputeTarget {
                sharing_profile: profile(&id),
                id,
                backend,
                label: combined_label(&members),
                memory_pool_id: pool_id.clone(),
                vram_bytes: sum(|t| t.info.vram_bytes),
                reserve_bytes: sum(|t| t.info.reserve_bytes),
                enabled: true,
            };
            let pool = PhysicalMemoryPool {
                pool_id,
                total_bytes: sum(|t| t.pool.total_bytes),
                available_bytes: sum(|t| t.pool.available_bytes),
                is_unified: false,
                recommended_max_working_set_bytes: None,
            };
            let device = members
                .iter()
                .map(|t| t.device.as_str())
                .collect::<Vec<_>>()
                .join(",");
            let mut target = Target::new(info, pool, device);
            target.member_targets = members.iter().map(|t| t.info.id.clone()).collect();
            combined.push((target.info.id.clone(), target));
        }
        targets.extend(combined);
        let data = Data {
            db,
            registry,
            targets,
            schedule,
            groups: Default::default(),
            monitor: snapshot,
            port: config.loopback_bind.port(),
        };
        let node = Self(Arc::new(Inner {
            config,
            secret,
            token,
            state: Mutex::new(data),
            storage: Mutex::new(Some(storage)),
            changed: Arc::new(Notify::new()),
            shutdown: tokio::sync::watch::channel(false).0,
        }));
        node.evaluate();
        for file in fs::read_dir(&dir)? {
            let path = file?.path();
            if path.extension().is_some_and(|s| s == "membership") {
                node.restore(serde_json::from_slice(&fs::read(path)?)?)
                    .await?;
            }
        }
        let path = dir.join("genesis.json");
        if path.try_exists()? {
            let genesis: CollectiveGenesis = serde_json::from_slice(&fs::read(path)?)?;
            if node.collective(genesis.body.collective_id).is_err() {
                node.enroll_founder(
                    settings["collective_name"]
                        .as_str()
                        .unwrap_or("My Collective")
                        .into(),
                    genesis,
                    true,
                )
                .await?;
            }
        }
        node.background();
        Ok(node)
    }
    pub fn local_token(&self) -> &str {
        &self.0.token
    }
    pub fn node_alias(&self) -> String {
        self.lock()
            .registry
            .node_alias
            .clone()
            .unwrap_or_else(|| self.config().node_alias.clone())
    }
    pub fn set_node_alias(&self, alias: String) -> Result<String> {
        let alias = alias.trim();
        ensure(!alias.is_empty() && alias.chars().count() <= 48)?;
        let mut s = self.lock();
        s.registry.node_alias = Some(alias.to_owned());
        self.save(&s)?;
        self.0.changed.notify_one();
        Ok(alias.to_owned())
    }
    pub fn set_onboarding_completed(&self, completed: bool) -> Result<bool> {
        let mut s = self.lock();
        s.registry.onboarding_completed = completed;
        self.save(&s)?;
        Ok(completed)
    }
    pub fn config(&self) -> &NodeConfig {
        &self.0.config
    }
    pub(crate) fn lock(&self) -> MutexGuard<'_, Data> {
        self.0.state.lock().unwrap()
    }
    pub(crate) fn save(&self, s: &Data) -> Result<()> {
        save(&self.config().data_dir.join("registry.json"), &s.registry)
    }
    pub fn collective(&self, id: CollectiveId) -> Result<Arc<CollectiveHandle>> {
        self.lock().groups.get(&id).cloned().ok_or(Missing)
    }
    pub(crate) fn groups(&self) -> Vec<Arc<CollectiveHandle>> {
        self.lock().groups.values().cloned().collect()
    }
    pub fn targets(&self) -> Vec<ComputeTarget> {
        self.lock()
            .targets
            .values()
            .map(|t| t.info.clone())
            .collect()
    }
    pub fn bindings(&self) -> Vec<EndpointBinding> {
        self.lock()
            .registry
            .bindings
            .values()
            .filter(|m| !m.binding.is_superseded())
            .map(|m| m.binding.clone())
            .collect()
    }
    pub(crate) fn mapping(&self, id: &BindingId) -> Result<Mapping> {
        let s = self.lock();
        let m = s.registry.bindings.get(id).ok_or(Missing)?;
        if m.binding.is_superseded() || s.db.resolve_binding(id)?.is_none() {
            return Err(NodeError::Code(Code::BindingSuperseded));
        }
        Ok(m.clone())
    }
    fn evaluate(&self) {
        let mut s = self.lock();
        let schedule = s.schedule.clone();
        let snapshot = s.monitor.clone();
        for t in s.targets.values_mut() {
            t.evaluator.schedule = schedule.clone();
            let kind = t
                .run
                .as_ref()
                .map_or(WorkloadKind::ChatCompletions, |r| r.binding.workload_kind);
            let decision = t.evaluator.evaluate(&snapshot, now(), kind);
            let allowed = t.info.enabled && decision.eligible;
            if allowed != t.eligible {
                self.0.changed.notify_one()
            }
            t.eligible = allowed;
            if !allowed {
                t.wake.notify_waiters()
            }
            let explicit_stop = t.evaluator.stop_now || t.evaluator.is_paused();
            let own_running = t.gate.running().is_some_and(|a| a.is_own_node);
            if let Some((_, worker)) = &t.worker {
                if own_running && !explicit_stop {
                    worker.set_admitting(true);
                } else {
                    match decision.urgency {
                        rt::PreemptionUrgency::ImmediateHardReap { reason } => {
                            worker.stop(if reason == "quiet_hours" {
                                Code::QuietHours
                            } else {
                                Code::NodePreempted
                            })
                        }
                        rt::PreemptionUrgency::GentleWake { grace_secs } => {
                            let w = worker.clone();
                            tokio::spawn(async move {
                                w.preempt_gentle(grace_secs).await;
                            });
                        }
                        _ => worker.set_admitting(allowed),
                    }
                }
            }
        }
    }
    pub fn stop_now(&self) -> Result<()> {
        self.pause(None, "stop_now")
    }
    fn pause(&self, until_unix: Option<i64>, reason: &str) -> Result<()> {
        self.set_manual_pause(Some(ManualPause {
            until_unix,
            reason: reason.into(),
        }))
    }
    pub fn pause_for(&self, seconds: u64) -> Result<()> {
        ensure(seconds > 0 && seconds < i64::MAX as u64 - now() as u64)?;
        self.pause(Some(now() + seconds as i64), "manual")
    }
    pub fn resume_auto(&self) -> Result<()> {
        self.set_manual_pause(None)
    }
    fn set_manual_pause(&self, pause: Option<ManualPause>) -> Result<()> {
        self.update_schedule(|s| {
            for t in s.targets.values_mut() {
                if t.info.sharing_profile == SharingProfile::Manual {
                    t.evaluator.manual_enabled = pause.is_none();
                }
            }
            s.schedule.manual_pause = pause;
        })
    }
    pub fn update_quiet_hours(&self, schedule: QuietHoursSchedule) -> Result<()> {
        schedule.validate()?;
        self.update_schedule(|s| s.schedule = schedule)
    }
    fn update_schedule(&self, update: impl FnOnce(&mut Data)) -> Result<()> {
        {
            let mut s = self.lock();
            update(&mut s);
            let persisted = s.db.set_quiet_hours(&s.schedule);
            drop(s);
            self.evaluate();
            persisted?;
        }
        self.0.changed.notify_one();
        Ok(())
    }
    pub fn set_sharing_profile(&self, id: ComputeTargetId, p: SharingProfile) -> Result<()> {
        self.apply_profile(Some(id), p)
    }
    pub fn set_all_sharing_profiles(&self, p: SharingProfile) -> Result<()> {
        self.apply_profile(None, p)
    }
    fn apply_profile(&self, id: Option<ComputeTargetId>, p: SharingProfile) -> Result<()> {
        {
            let mut s = self.lock();
            let Data {
                targets, registry, ..
            } = &mut *s;
            if id.as_ref().is_some_and(|id| !targets.contains_key(id)) {
                return Err(Missing);
            }
            for (key, t) in targets {
                if id.as_ref().map_or(t.info.enabled, |id| id == key) {
                    t.info.sharing_profile = p;
                    t.evaluator = rt::EligibilityEvaluator::new(p);
                    registry.profiles.insert(key.clone(), p);
                }
            }
            self.save(&s)?;
        }
        self.evaluate();
        self.0.changed.notify_one();
        Ok(())
    }
    pub fn set_priority(&self, p: &PriorityTierConfig) -> Result<()> {
        self.lock().db.set_priority(p)?;
        Ok(())
    }
    pub fn set_policy(&self, id: &ComputeTargetId, p: &TargetModelPolicy) -> Result<()> {
        ensure(!p.policy_classifier_enabled || self.filtered())?;
        let s = self.lock();
        let t = s.targets.get(id).ok_or(Missing)?;
        s.db.set_policy(id, p)?;
        if let Some((_, w)) = &t.worker {
            w.hard_reap()
        }
        self.0.changed.notify_one();
        Ok(())
    }
    pub(crate) fn filtered(&self) -> bool {
        self.config()
            .policy_classifier
            .as_ref()
            .is_some_and(|p| p.is_enabled())
    }
    fn background(&self) {
        let weak = Arc::downgrade(&self.0);
        let mut stop = self.0.shutdown.subscribe();
        tokio::spawn(async move {
            loop {
                tokio::select! {_=stop.changed()=>break,_=sleep(Duration::from_secs(1))=>{}}
                let Some(inner) = weak.upgrade() else { break };
                let n = Self(inner);
                let m = n.config().activity_monitor.clone();
                if let Ok(Ok(sample)) = timeout(
                    Duration::from_millis(750),
                    tokio::task::spawn_blocking(move || m.snapshot()),
                )
                .await
                {
                    n.lock().monitor = sample;
                }
                n.evaluate();
            }
        });
        let weak = Arc::downgrade(&self.0);
        let mut stop = self.0.shutdown.subscribe();
        let changed = self.0.changed.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _=stop.changed()=>break,
                    _=changed.notified()=>{},
                    _=sleep(Duration::from_secs(30))=>{}
                }
                let Some(inner) = weak.upgrade() else { break };
                let n = Self(inner);
                for c in n.groups() {
                    if n.publish(&c).await.is_err() {
                        tracing::warn!("offer refresh failed")
                    }
                }
            }
        });
        let weak = Arc::downgrade(&self.0);
        let mut stop = self.0.shutdown.subscribe();
        tokio::spawn(async move {
            let inflight: Arc<Mutex<BTreeSet<(CollectiveId, NodeId)>>> = Default::default();
            let mut delay = Duration::from_secs(2);
            loop {
                tokio::select! {
                    _ = stop.changed() => break,
                    _ = sleep(delay) => {}
                }
                delay = Duration::from_secs(15);
                let Some(inner) = weak.upgrade() else { break };
                let n = Self(inner);
                for c in n.groups() {
                    let targets: Vec<_> = {
                        let g = c.lock();
                        let own = c.node_id();
                        g.membership
                            .known_peers
                            .iter()
                            .filter(|(nid, _)| {
                                **nid != own
                                    && !g.peers.contains_key(*nid)
                                    && !g.membership.blocked.contains(*nid)
                            })
                            .map(|(nid, addr)| (*nid, addr.clone()))
                            .collect()
                    };
                    for (nid, addr) in targets {
                        let key = (c.id, nid);
                        if !inflight.lock().unwrap().insert(key) {
                            continue;
                        }
                        let (node, inflight) = (n.clone(), inflight.clone());
                        tokio::spawn(async move {
                            let _ =
                                timeout(Duration::from_secs(12), node.connect_peer(key.0, addr))
                                    .await;
                            inflight.lock().unwrap().remove(&key);
                        });
                    }
                }
            }
        });
    }
    pub async fn shutdown(&self) {
        self.0.shutdown.send_replace(true);
        for t in self.lock().targets.values() {
            if let Some((_, w)) = &t.worker {
                w.hard_reap()
            }
        }
        for c in self.groups() {
            c.lock().confirmations.clear();
            let _ = c.seal(&mut c.lock());
            c.endpoint.close().await;
            if let Some(l) = &c.lan {
                l.close().await
            }
        }
    }
}

fn detect_llama_devices(config: &NodeConfig) -> Vec<String> {
    let bin = config
        .workers
        .get(&WorkloadKind::ChatCompletions)
        .and_then(|w| w.binary.clone())
        .or_else(|| std::env::var_os("POPCORN_LLAMA_SERVER").map(PathBuf::from))
        .unwrap_or_else(|| {
            let exe = format!("llama-server{}", std::env::consts::EXE_SUFFIX);
            let sibling = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join(&exe)))
                .filter(|p| p.is_file());
            let linux_lib = PathBuf::from("/usr/lib/popcorn").join(&exe);
            let brew = PathBuf::from("/opt/homebrew/bin").join(&exe);
            if let Some(p) = sibling {
                p
            } else if cfg!(target_os = "linux") && linux_lib.is_file() {
                linux_lib
            } else if cfg!(target_os = "macos") && brew.is_file() {
                brew
            } else {
                PathBuf::from(exe)
            }
        });
    let mut cmd = std::process::Command::new(bin);
    cmd.arg("--list-devices");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let Ok(out) = cmd.output() else {
        return Vec::new();
    };
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    text.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            let (name, _) = trimmed.split_once(':')?;
            if name.starts_with("MTL")
                || name.starts_with("Metal")
                || name.starts_with("CUDA")
                || name.starts_with("Vulkan")
                || name.starts_with("ROCm")
                || name.starts_with("HIP")
            {
                Some(name.trim().to_string())
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_replaces_existing_file_and_cleans_up_failed_rename() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        save(&path, &1).unwrap();
        save(&path, &2).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "2");

        let blocked = dir.path().join("directory");
        fs::create_dir(&blocked).unwrap();
        assert!(save(&blocked, &3).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn private_creation_cannot_replace_another_launch() {
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("local_token");
        let original = local_key(&key).unwrap();
        assert!(private_write(&key, b"replacement").is_err());
        assert_eq!(local_key(&key).unwrap(), original);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        fs::write(&key, "a".repeat(65)).unwrap();
        assert!(local_key(&key).is_err());
        assert!(local_key(dir.path()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_hard_links_before_changing_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        let key = dir.path().join("local_token");
        fs::write(&target, "a".repeat(64)).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
        fs::hard_link(&target, &key).unwrap();
        assert!(local_key(&key).is_err());
        assert_eq!(
            fs::metadata(target).unwrap().permissions().mode() & 0o777,
            0o644
        );
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn rejects_existing_and_dangling_private_file_symlinks() {
        #[cfg(unix)]
        use std::os::unix::fs::symlink;
        #[cfg(windows)]
        use std::os::windows::fs::symlink_file as symlink;

        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        let key = dir.path().join("local_token");
        if let Err(err) = symlink(&target, &key) {
            // Windows requires Developer Mode or the symlink privilege.
            #[cfg(windows)]
            if err.raw_os_error() == Some(1314) {
                return;
            }
            panic!("cannot create test symlink: {err}");
        }
        symlink(&target, dir.path().join("identity.enc")).unwrap();
        for exists in [false, true] {
            if exists {
                fs::write(&target, "a".repeat(64)).unwrap();
            }
            assert!(matches!(local_key(&key), Err(Invalid(_))));
            assert!(matches!(identity(dir.path()), Err(Invalid(_))));
        }
    }
}
