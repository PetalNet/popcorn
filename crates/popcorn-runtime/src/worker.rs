//! One supervisor owns a single Compute Target and a fixed model configuration.
mod canary;
mod process;
mod proxy;
use crate::{
    DisabledClassifier, EligibilityDecision, MemoryPoolCoordinator, PolicyClassifier,
    PreemptionUrgency, Result,
    RuntimeError::{self, Invalid},
    hardware::{Allocation, Lease},
};
pub use canary::CapabilityCanaryRunner;
use popcorn_core::{
    AvailabilityOffer, CapabilityCanaryResult, InterruptionPayload, PopcornErrorCode as Code,
    SpeedBasis,
    WorkloadKind::{self, *},
};
use process::Process;
use reqwest::Client;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::watch,
    time::{Instant, sleep, timeout},
};

#[derive(Clone)]
struct Binding {
    model: PathBuf,
    kind: WorkloadKind,
    context: u32,
    device: String,
    allocation: Allocation,
}

#[derive(Clone)]
pub struct WorkerConfig {
    binding: Option<Binding>,
    pub kind: WorkloadKind,
    pub model: PathBuf,
    pub context: u32,
    /// Allow explicit owner context overrides (e.g. Q8 KV / SWA models) as long as weights fit.
    pub allow_tight_context: bool,
    /// Comma-separated llama.cpp devices from --list-devices, or "none" for explicit CPU.
    pub device: Option<String>,
    pub binary: Option<PathBuf>,
    pub managed_dir: Option<PathBuf>,
    /// Explicit trusted adapters must enforce volatile-only processing and
    /// target selection. Expands {port}, {device}, and {model} in their CLI.
    pub command_args: Option<Vec<String>>,
    pub warm_idle: Duration,
    pub cold_timeout: Duration,
    pub classifier: Arc<dyn PolicyClassifier>,
}
impl WorkerConfig {
    /// Construct a llama.cpp configuration from a selected, enabled Compute Target.
    /// Use exact device names from this binary's --list-devices output.
    pub fn for_llama_target(
        model: impl Into<PathBuf>,
        descriptor: &popcorn_core::ModelDescriptor,
        target: &popcorn_core::ComputeTarget,
        pool: &popcorn_core::PhysicalMemoryPool,
        device: &str,
    ) -> Result<Self> {
        if !matches!(descriptor.workload_kind, ChatCompletions | Embeddings) {
            return Err(Invalid("expected llama workload"));
        }
        let mut config = Self::new(descriptor.workload_kind, model);
        config.context = descriptor.recommended_context;
        config.device = Some(device.into());
        config.bind(descriptor, target, pool)?;
        Ok(config)
    }
    fn bind(
        &mut self,
        descriptor: &popcorn_core::ModelDescriptor,
        target: &popcorn_core::ComputeTarget,
        pool: &popcorn_core::PhysicalMemoryPool,
    ) -> Result<()> {
        use popcorn_core::{ComputeBackend, FitTier, evaluate_fit};
        if !target.enabled || pool.pool_id != target.memory_pool_id {
            return Err(Invalid("disabled or mismatched Compute Target"));
        }
        let fit = evaluate_fit(descriptor, pool, target, 1);
        let budget = fit.available_bytes.saturating_sub(fit.reserve_bytes);
        let fits = if self.allow_tight_context && self.kind == ChatCompletions {
            self.context >= descriptor.min_context
                && descriptor.size_bytes.saturating_add(512 * 1024 * 1024) <= budget
        } else {
            fit.tier == FitTier::GreatFit
        };
        if self.kind != descriptor.workload_kind
            || !fits
            || (matches!(self.kind, ChatCompletions | Embeddings)
                && self.context != descriptor.recommended_context)
        {
            return Err(Invalid("model does not fit at requested context"));
        }
        let device = self
            .device
            .as_deref()
            .ok_or(Invalid("missing backend device"))?;
        let prefixes: &[&str] = match target.backend {
            ComputeBackend::Cpu => &[],
            ComputeBackend::Metal => &["MTL", "Metal"],
            ComputeBackend::Cuda => &["CUDA", "Vulkan"],
            ComputeBackend::Vulkan => &["Vulkan"],
            ComputeBackend::Rocm => &["ROCm", "HIP"],
        };
        if target.backend == ComputeBackend::Cpu {
            if device != "none" {
                return Err(Invalid("invalid backend device"));
            }
        } else {
            let prefix = prefixes
                .iter()
                .copied()
                .find(|prefix| device.starts_with(prefix))
                .ok_or(Invalid("invalid backend device"))?;
            if device.contains(',') {
                let combined_id = format!("{:?}-combined", target.backend).to_ascii_lowercase();
                if target.id.as_str() != combined_id
                    || target.backend == ComputeBackend::Metal
                    || !device.split(',').all(|name| {
                        name.strip_prefix(prefix).is_some_and(|index| {
                            !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit())
                        })
                    })
                {
                    return Err(Invalid("invalid backend device list"));
                }
            }
        }
        self.binding = Some(Binding {
            model: self.model.clone(),
            kind: self.kind,
            context: self.context,
            device: device.into(),
            allocation: Allocation {
                pool: pool.pool_id.clone(),
                bytes: fit
                    .required_bytes
                    .saturating_sub(fit.reserve_bytes)
                    .min(budget),
                budget,
            },
        });
        Ok(())
    }
    pub fn new(kind: WorkloadKind, model: impl Into<PathBuf>) -> Self {
        Self {
            binding: None,
            kind,
            model: model.into(),
            binary: None,
            managed_dir: dirs::data_local_dir().map(|p| p.join("popcorn/runtimes")),
            device: None,
            command_args: None,
            context: 4096,
            allow_tight_context: false,
            warm_idle: Duration::from_secs(600),
            cold_timeout: Duration::from_secs(120),
            classifier: Arc::new(DisabledClassifier),
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Speed {
    pub start_s: Option<f32>,
    pub tok_s: Option<f32>,
    pub basis: SpeedBasis,
}
struct Session {
    process: Process,
    _lease: Lease,
    port: u16,
    caps: Option<CapabilityCanaryResult>,
    cancel: watch::Sender<Option<Code>>,
    busy: bool,
    last_used: Instant,
}
struct State {
    session: Option<Session>,
    paused: bool,
    speed: Speed,
}
struct Inner {
    config: WorkerConfig,
    allocation: Allocation,
    client: Client,
    load_gen: AtomicU64,
    state: Mutex<State>,
}
#[derive(Clone)]
pub struct WorkerSupervisor(Arc<Inner>);
pub type WorkloadWorker = WorkerSupervisor;

fn interrupted(code: Code, partial: Option<String>) -> RuntimeError {
    RuntimeError::Interrupted(InterruptionPayload::new(code, partial, None, None))
}
impl Inner {
    fn gen_id(&self) -> u64 {
        self.load_gen.load(Ordering::SeqCst)
    }
    // Caller holds state through generation change, cancellation and reap.
    fn invalidate(&self, state: &mut State, reason: Code) {
        self.load_gen.fetch_add(1, Ordering::SeqCst);
        if let Some(session) = state.session.take() {
            session.cancel.send_replace(Some(reason));
        }
    }
}
struct Startup<'a> {
    inner: &'a Inner,
    generation: u64,
    pending: bool,
}
impl Drop for Startup<'_> {
    fn drop(&mut self) {
        if self.pending {
            let mut state = self.inner.state.lock().unwrap();
            if self.inner.gen_id() == self.generation {
                self.inner.invalidate(&mut state, Code::NodePreempted)
            }
        }
    }
}

impl WorkerSupervisor {
    /// Validate a selected target before constructing a paused supervisor.
    pub fn load_checked(
        mut config: WorkerConfig,
        descriptor: &popcorn_core::ModelDescriptor,
        target: &popcorn_core::ComputeTarget,
        pool: &popcorn_core::PhysicalMemoryPool,
    ) -> Result<Self> {
        config.bind(descriptor, target, pool)?;
        Self::new(config)
    }
    pub fn new(config: WorkerConfig) -> Result<Self> {
        if config.classifier.is_enabled() && !config.classifier.supports_workload(config.kind) {
            return Err(RuntimeError::Code(Code::UnsupportedCapability));
        }
        let binding = config
            .binding
            .as_ref()
            .filter(|b| {
                b.model == config.model
                    && b.kind == config.kind
                    && b.context == config.context
                    && Some(&b.device) == config.device.as_ref()
            })
            .ok_or(Invalid("use load_checked with an enabled target"))?;
        let allocation = binding.allocation.clone();
        Ok(Self(Arc::new(Inner {
            config,
            allocation,
            client: crate::local_client()?,
            load_gen: AtomicU64::new(0),
            state: Mutex::new(State {
                session: None,
                paused: true,
                speed: Speed {
                    start_s: None,
                    tok_s: None,
                    basis: SpeedBasis::Unknown,
                },
            }),
        })))
    }
    pub fn load_gen(&self) -> u64 {
        self.0.gen_id()
    }
    pub fn pid(&self) -> Option<u32> {
        self.0
            .state
            .lock()
            .unwrap()
            .session
            .as_ref()
            .map(|s| s.process.pid())
    }
    pub fn capabilities(&self) -> Option<CapabilityCanaryResult> {
        let mut state = self.0.state.lock().unwrap();
        if state.paused {
            return None;
        }
        let s = state.session.as_mut()?;
        if !s.process.alive() {
            self.0.invalidate(&mut state, Code::PeerDisconnected);
            return None;
        }
        s.caps.clone()
    }
    pub fn speed(&self) -> Speed {
        self.0.state.lock().unwrap().speed
    }
    pub fn apply_to_offer(&self, offer: &mut AvailabilityOffer) {
        self.0.config.classifier.apply_to_offer(offer);
        let speed = self.speed();
        offer.start_s = speed.start_s;
        offer.tok_s = speed.tok_s;
        offer.basis = speed.basis;
    }
    pub async fn start(&self) -> Result<CapabilityCanaryResult> {
        let inner = &self.0;
        let config = &inner.config;
        let (generation, port, mut cancel) = {
            let mut state = inner.state.lock().unwrap();
            if state.paused {
                return Err(interrupted(Code::NodePreempted, None));
            }
            if let Some(s) = &mut state.session {
                if s.process.alive() {
                    return s.caps.clone().ok_or(RuntimeError::Code(Code::QueueFull));
                }
                inner.invalidate(&mut state, Code::PeerDisconnected);
            }
            let lease = MemoryPoolCoordinator::acquire(&inner.allocation)?;
            let port = std::net::TcpListener::bind(("127.0.0.1", 0))?
                .local_addr()?
                .port();
            let generation = inner.load_gen.fetch_add(1, Ordering::SeqCst) + 1;
            let (tx, rx) = watch::channel(None);
            state.session = Some(Session {
                process: Process::spawn(config, port)?,
                _lease: lease,
                port,
                caps: None,
                cancel: tx,
                busy: false,
                last_used: Instant::now(),
            });
            (generation, port, rx)
        };
        let mut startup = Startup {
            inner,
            generation,
            pending: true,
        };
        let load = async {
            let runner = CapabilityCanaryRunner::new()?;
            loop {
                {
                    let mut state = inner.state.lock().unwrap();
                    if inner.gen_id() != generation {
                        return Err(interrupted(Code::NodePreempted, None));
                    }
                    if !state.session.as_mut().is_some_and(|s| s.process.alive()) {
                        return Err(Invalid("worker exited during load"));
                    }
                }
                match runner.run(port, config.kind, config.context).await {
                    Err(RuntimeError::Http(e))
                        if e.is_connect()
                            || e.status() == Some(reqwest::StatusCode::SERVICE_UNAVAILABLE) =>
                    {
                        sleep(Duration::from_millis(100)).await
                    }
                    result => return result,
                }
            }
        };
        let caps = tokio::select! {biased;
        _=cancel.changed()=>return Err(interrupted(cancel.borrow().unwrap_or(Code::NodePreempted),None)),
        result=timeout(config.cold_timeout,load)=>result.map_err(|_|RuntimeError::Code(Code::ColdStartTimeout))??,
        };
        if !(caps.chat || caps.embeddings || caps.image_generation || caps.audio_transcription) {
            return Err(RuntimeError::Code(Code::UnsupportedCapability));
        }
        if matches!(config.kind, ChatCompletions | Embeddings)
            && (caps.max_context_tokens == 0 || caps.max_context_tokens < config.context)
        {
            return Err(Invalid("backend truncated context"));
        }
        {
            let mut state = inner.state.lock().unwrap();
            if inner.gen_id() != generation || state.paused {
                return Err(interrupted(Code::NodePreempted, None));
            }
            let s = state.session.as_mut().ok_or(Invalid("missing session"))?;
            if !s.process.alive() {
                return Err(Invalid("worker exited during startup"));
            }
            s.caps = Some(caps.clone());
            s.last_used = Instant::now();
            startup.pending = false;
        }
        self.schedule_unload(generation);
        Ok(caps)
    }
    fn schedule_unload(&self, generation: u64) {
        let weak = Arc::downgrade(&self.0);
        let mut delay = self.0.config.warm_idle;
        tokio::spawn(async move {
            loop {
                sleep(delay).await;
                let Some(inner) = weak.upgrade() else { break };
                let mut state = inner.state.lock().unwrap();
                if generation != inner.gen_id() {
                    break;
                }
                let Some(s) = state.session.as_mut() else {
                    break;
                };
                let remaining = inner.config.warm_idle.saturating_sub(s.last_used.elapsed());
                if !s.process.alive() || (!s.busy && remaining.is_zero()) {
                    inner.invalidate(&mut state, Code::NodePreempted);
                    break;
                }
                delay = if s.busy {
                    Duration::from_millis(250)
                } else {
                    remaining
                };
            }
        });
    }
    pub fn set_admitting(&self, admitting: bool) {
        self.0.state.lock().unwrap().paused = !admitting
    }
    pub async fn apply_eligibility_decision(&self, decision: &EligibilityDecision) {
        match decision.urgency {
            PreemptionUrgency::None => self.set_admitting(decision.can_admit(0)),
            PreemptionUrgency::GentleWake { grace_secs } => self.preempt_gentle(grace_secs).await,
            PreemptionUrgency::ImmediateHardReap { reason } => self.preempt_immediate(reason).await,
        }
    }
    pub fn hard_reap(&self) {
        self.stop(Code::NodePreempted)
    }
    pub fn stop(&self, reason: Code) {
        let mut state = self.0.state.lock().unwrap();
        state.paused = true;
        self.0.invalidate(&mut state, reason)
    }
    pub async fn preempt_immediate(&self, reason: &str) {
        self.stop(if reason == "quiet_hours" {
            Code::QuietHours
        } else {
            Code::NodePreempted
        })
    }
    pub async fn preempt_gentle(&self, grace_secs: u64) {
        let start = Instant::now();
        let grace = Duration::from_secs(grace_secs);
        let generation = {
            let mut state = self.0.state.lock().unwrap();
            state.paused = true;
            self.load_gen()
        };
        let mut guard = Startup {
            inner: &self.0,
            generation,
            pending: true,
        };
        loop {
            {
                let mut state = self.0.state.lock().unwrap();
                if generation != self.load_gen() {
                    return;
                }
                if !state.session.as_ref().is_some_and(|s| s.busy) || start.elapsed() >= grace {
                    self.0.invalidate(&mut state, Code::NodePreempted);
                    guard.pending = false;
                    return;
                }
            }
            sleep(Duration::from_millis(10)).await;
        }
    }
}

impl WorkerSupervisor {
    /// Abort the returned task to stop monitoring and reap the worker.
    /// Sampling runs off the executor so a slow OS probe cannot delay eviction.
    pub fn spawn_eligibility_loop(
        &self,
        mut evaluator: crate::EligibilityEvaluator,
        monitor: Arc<dyn crate::ActivityMonitor>,
        interval: Duration,
    ) -> tokio::task::JoinHandle<()> {
        struct Controller(WorkerSupervisor);
        impl Drop for Controller {
            fn drop(&mut self) {
                self.0.hard_reap()
            }
        }
        self.set_admitting(false);
        let controller = Controller(self.clone());
        tokio::spawn(async move {
            let worker = &controller.0;
            let mut delay = Duration::ZERO;
            let mut cutoff = None;
            let mut drain: Option<futures::future::BoxFuture<'_, ()>> = None;
            loop {
                let monitor = monitor.clone();
                let sample = async move {
                    sleep(delay).await;
                    tokio::task::spawn_blocking(move || monitor.snapshot()).await
                };
                tokio::pin!(sample);
                let snapshot = loop {
                    tokio::select! {
                        biased;
                        reason = async {
                            let (at, reason) = cutoff.unwrap();
                            tokio::time::sleep_until(at).await;
                            reason
                        }, if cutoff.is_some() => {
                            worker.preempt_immediate(reason).await;
                            cutoff = None;
                            drain = None;
                        }
                        _ = async { drain.as_mut().unwrap().await }, if drain.is_some() => drain = None,
                        result = &mut sample => match result {
                            Ok(s) => break s,
                            Err(_) => return,
                        },
                    }
                };
                delay = interval;
                let at = Instant::now();
                let now = chrono::Local::now();
                let decision = evaluator.evaluate(&snapshot, now.timestamp(), worker.0.config.kind);
                let deadline = |secs| {
                    at + Duration::from_secs(secs)
                        .saturating_sub(Duration::from_nanos(now.timestamp_subsec_nanos().into()))
                };
                cutoff = decision
                    .quiet_in_s
                    .filter(|s| *s > 0)
                    .map(|s| (deadline(s), "quiet_hours"));
                if evaluator.profile == popcorn_core::SharingProfile::Auto {
                    let expires = snapshot
                        .observed_at_unix
                        .saturating_add(evaluator.freshness_secs)
                        .saturating_add(1);
                    if expires > now.timestamp() {
                        let stale = deadline(expires.abs_diff(now.timestamp()));
                        if cutoff.is_none_or(|(at, _)| stale < at) {
                            cutoff = Some((stale, "stale_activity"));
                        }
                    }
                }
                match decision.urgency {
                    PreemptionUrgency::GentleWake { grace_secs } => {
                        worker.set_admitting(false);
                        drain = Some(Box::pin(worker.preempt_gentle(grace_secs)));
                    }
                    PreemptionUrgency::ImmediateHardReap { .. } => {
                        worker.apply_eligibility_decision(&decision).await;
                        drain = None;
                    }
                    PreemptionUrgency::None if drain.is_none() => {
                        worker.apply_eligibility_decision(&decision).await
                    }
                    _ => {}
                }
            }
        })
    }
}
