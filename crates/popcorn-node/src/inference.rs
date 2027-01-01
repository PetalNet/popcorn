use super::*;
use crate::{
    peer::{Packet, Peer},
    state::{Installation, Run},
};
use NodeError::Code as Deny;
use WorkloadKind::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use net::{InferenceFrame as Frame, InferenceRequest};
use tokio::sync::mpsc;

// Execution starts after admission, cold load and capability checks. A
// keepalive alone does not warrant a receipt.
#[derive(Serialize, Deserialize)]
pub(crate) enum Event {
    Started,
    Frame(Frame),
    Failed {
        code: Code,
        #[serde(default)]
        message: Option<String>,
        metrics: Metrics,
    },
}
type Output = mpsc::Sender<Event>;

pub(crate) async fn next_frame(rx: &mut mpsc::Receiver<Event>) -> Option<Frame> {
    loop {
        match rx.recv().await? {
            Event::Started => continue,
            Event::Frame(frame) => return Some(frame),
            Event::Failed {
                code,
                message,
                metrics,
            } => {
                return Some(if code.is_interruption() {
                    Frame::Interrupted(InterruptionPayload::new(
                        code,
                        None,
                        metrics.input,
                        metrics.output,
                    ))
                } else {
                    Frame::Error(WireError::new(
                        code,
                        message.unwrap_or_else(|| code.as_str().into()),
                    ))
                });
            }
        }
    }
}

struct Accounting {
    collective: Arc<CollectiveHandle>,
    binding: EndpointBinding,
    consumer: Option<String>,
    peer: Option<Arc<Peer>>,
}

#[derive(Default)]
struct Progress {
    started: Option<Instant>,
    metrics: Metrics,
    accounting: Option<Accounting>,
}

fn overlaps(a: &state::Target, b: &state::Target) -> bool {
    a.member_targets.contains(&b.info.id) || b.member_targets.contains(&a.info.id)
}

fn check_admission(t: &state::Target, kind: WorkloadKind, is_guest: bool) -> Result<()> {
    if !is_guest {
        return if t.evaluator.stop_now || t.evaluator.is_paused() {
            Err(Deny(Code::NodePreempted))
        } else {
            Ok(())
        };
    }
    let estimate = kind.default_gentle_wake_grace_seconds();
    match t.evaluator.schedule.can_admit_at_tz(Local::now(), estimate) {
        Err("quiet_hours") => Err(Deny(Code::QuietHours)),
        Ok(()) if t.eligible && !t.evaluator.is_paused() && !t.evaluator.stop_now => Ok(()),
        _ => Err(Deny(Code::NodePreempted)),
    }
}

struct Permit {
    node: PopcornNode,
    target: ComputeTargetId,
    id: RequestId,
}
impl Drop for Permit {
    fn drop(&mut self) {
        let mut s = self.node.lock();
        let Some(t) = s.targets.get_mut(&self.target) else {
            return;
        };
        if t.gate.running().is_some_and(|a| a.request_id == self.id) {
            t.run = None;
        }
        t.gate.cancel(&self.id);
        t.wake.notify_waiters();
        self.node.0.changed.notify_one();
    }
}
fn check_policy(
    p: &TargetModelPolicy,
    b: &EndpointBinding,
    m: &ModelDescriptor,
    v: &Value,
    audio: &[u8],
) -> Result<()> {
    let reject = Deny(Code::PolicyRejected);
    let number = |names: &[&str]| -> Result<Option<u32>> {
        let mut max = None;
        for k in names {
            if let Some(n) = v.get(k).filter(|n| !n.is_null()) {
                let n = n
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|v| *v > 0)
                    .ok_or(Deny(Code::PolicyRejected))?;
                max = Some(n.max(max.unwrap_or(0)))
            }
        }
        Ok(max)
    };
    let (mut w, mut h) = (number(&["width"])?, number(&["height"])?);
    if let Some(size) = v.get("size") {
        let (x, y) = size
            .as_str()
            .and_then(|s| s.split_once('x'))
            .ok_or(Deny(Code::PolicyRejected))?;
        w = Some(
            x.parse::<u32>()
                .map_err(|_| Deny(Code::PolicyRejected))?
                .max(w.unwrap_or(0)),
        );
        h = Some(
            y.parse::<u32>()
                .map_err(|_| Deny(Code::PolicyRejected))?
                .max(h.unwrap_or(0)),
        );
    }
    let duration = if audio.len() >= 44
        && &audio[..4] == b"RIFF"
        && &audio[8..16] == b"WAVEfmt "
        && &audio[36..40] == b"data"
    {
        let rate = u32::from_le_bytes(audio[24..28].try_into().unwrap());
        let align = u16::from_le_bytes(audio[32..34].try_into().unwrap());
        rate.checked_mul(align as u32)
            .filter(|x| *x > 0)
            .map(|x| ((audio.len() - 44) as u32).div_ceil(x))
    } else {
        None
    };
    let ctx = PolicyRequestContext {
        collective_id: b.collective_id,
        model_id: m.id.clone(),
        model_sha256: m.sha256.clone(),
        workload_kind: b.workload_kind,
        tags: m.tags.clone(),
        requested_tokens: number(&[
            "max_tokens",
            "max_completion_tokens",
            "n_predict",
            "max_output_tokens",
        ])?,
        requested_diffusion_steps: number(&["steps", "num_inference_steps", "sample_steps"])?,
        requested_image_width: w,
        requested_image_height: h,
        requested_audio_seconds: duration,
    };
    p.evaluate(&ctx).map_err(|_| reject)
}
fn has_tools(v: &Value) -> bool {
    ["tools", "functions"].iter().any(|k| {
        v.get(*k).is_some_and(|val| match val {
            Value::Null => false,
            Value::Array(a) => !a.is_empty(),
            _ => true,
        })
    })
}

fn canary(
    c: &CapabilityCanaryResult,
    kind: WorkloadKind,
    v: &Value,
    stream: bool,
) -> std::result::Result<(), &'static str> {
    match kind {
        ChatCompletions => {
            if !c.chat {
                return Err("missing chat capability");
            }
            if stream && !c.stream {
                return Err("missing stream capability");
            }
            if !c.tools && has_tools(v) {
                return Err("missing tools capability");
            }
            if !c.json_schema && v["response_format"]["type"] == "json_schema" {
                return Err("missing json_schema capability");
            }
            if !c.vision
                && v["messages"].as_array().is_some_and(|a| {
                    a.iter().any(|m| {
                        m["content"]
                            .as_array()
                            .is_some_and(|parts| parts.iter().any(|p| p["type"] == "image_url"))
                    })
                })
            {
                return Err("missing vision capability");
            }
            Ok(())
        }
        Embeddings => c
            .embeddings
            .then_some(())
            .ok_or("missing embeddings capability"),
        ImageGeneration => c
            .image_generation
            .then_some(())
            .ok_or("missing image_generation capability"),
        AudioTranscription => c
            .audio_transcription
            .then_some(())
            .ok_or("missing audio_transcription capability"),
    }
}
#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Metrics {
    input: Option<u64>,
    output: Option<u64>,
    seconds: f64,
    content_chunks: u64,
}
impl Metrics {
    fn merge(&mut self, start: Instant, other: Self) -> Result<()> {
        ensure(
            other.seconds.is_finite()
                && other.seconds >= 0.
                && other.seconds <= start.elapsed().as_secs_f64() + 2.,
        )?;
        self.input = self.input.or(other.input);
        self.output = self.output.or(other.output);
        if self.content_chunks == 0 {
            self.content_chunks = other.content_chunks;
        }
        self.seconds = other.seconds;
        Ok(())
    }
    fn observe(&mut self, v: &Value) {
        if let Some(delta) = v.pointer("/choices/0/delta")
            && (["content", "reasoning_content", "reasoning"]
                .iter()
                .any(|k| delta[*k].as_str().is_some_and(|s| !s.is_empty()))
                || delta["tool_calls"]
                    .as_array()
                    .is_some_and(|a| !a.is_empty()))
        {
            self.content_chunks += 1;
        }
        let usage = &v["usage"];
        self.input = usage["prompt_tokens"].as_u64().or(self.input);
        self.output = usage["completion_tokens"].as_u64().or(self.output);
    }
    fn completed(&self) -> Frame {
        Frame::Completed {
            input_tokens: self.input.unwrap_or(u64::MAX),
            output_tokens: self.output.unwrap_or(u64::MAX),
            compute_seconds: self.seconds,
        }
    }
}
impl PopcornNode {
    pub(crate) fn dispatch(
        &self,
        req: InferenceRequest,
        caller: Option<Arc<Peer>>,
        bypass: bool,
    ) -> mpsc::Receiver<Event> {
        let (tx, rx) = mpsc::channel(128);
        let n = self.clone();
        tokio::spawn(Box::pin(async move {
            let id = req.request_id.clone();
            let mut progress = Progress::default();
            let result = tokio::select! {
                _ = tx.closed() => Err(Deny(Code::PeerDisconnected)),
                r = n.infer(req, caller, bypass, &tx, &mut progress) => r,
            };
            let mut metrics = progress.metrics;
            if let Some(start) = progress.started {
                metrics.seconds = start.elapsed().as_secs_f64();
            }
            if let Err(NodeError::Runtime(rt::RuntimeError::Interrupted(payload))) = &result
                && let Some(usage) = &payload.usage
            {
                metrics.input = usage.input_tokens.or(metrics.input);
                metrics.output = usage.output_tokens.or(metrics.output);
            }
            let failure = result.err().map(|e| {
                let code = e.code().unwrap_or(Code::UnsupportedCapability);
                let message = match &e {
                    NodeError::Wire(w) => Some(w.message.clone()),
                    NodeError::Runtime(rt::RuntimeError::Invalid(reason)) => {
                        Some((*reason).to_owned())
                    }
                    NodeError::Runtime(rt::RuntimeError::Http(err)) => {
                        Some(err.status().map_or_else(
                            || "backend connection failed".into(),
                            |s| format!("backend HTTP {}", s.as_u16()),
                        ))
                    }
                    NodeError::Invalid(reason) => Some((*reason).to_owned()),
                    _ => None,
                };
                if let Some(reason) = &message {
                    tracing::warn!(code = code.as_str(), reason, "inference request rejected");
                }
                (code, message)
            });
            if let Some(a) = progress.accounting {
                let outcome = match &failure {
                    None => UsageOutcome::Completed,
                    Some((code, _)) if code.is_interruption() => UsageOutcome::Preempted,
                    Some(_) => UsageOutcome::Failed,
                };
                if let Err(e) = n.receipt(
                    &a.collective,
                    &a.binding,
                    &id,
                    a.consumer,
                    &metrics,
                    outcome,
                ) {
                    tracing::error!(error=%e, "usage receipt failed");
                } else if let Some(peer) = a.peer {
                    let _ =
                        timeout(Duration::from_secs(10), n.exchange(&a.collective, &peer)).await;
                }
            }
            let terminal = match failure {
                None => Event::Frame(metrics.completed()),
                Some((code, message)) => Event::Failed {
                    code,
                    message,
                    metrics,
                },
            };
            let _ = tx.send(terminal).await;
        }));
        rx
    }
    async fn infer(
        &self,
        mut req: InferenceRequest,
        caller: Option<Arc<Peer>>,
        bypass: bool,
        out: &Output,
        progress: &mut Progress,
    ) -> Result<()> {
        let mapping = self.mapping(&req.binding_id)?;
        let b = &mapping.binding;
        ensure(
            req.workload_kind == b.workload_kind
                && (!req.stream || req.workload_kind == ChatCompletions),
        )?;
        ensure(req.request_id.as_str().parse::<uuid::Uuid>().is_ok())?;
        let c = self.collective(b.collective_id)?;
        if let Some(p) = &caller {
            ensure(
                p.auth.collective_id == c.id
                    && mapping.remote.is_none()
                    && c.node_id() == b.node_id,
            )?;
        }
        let mut body: Value = serde_json::from_slice(&req.payload_json_bytes)?;
        ensure(body.is_object() && body.get("model").is_none_or(|m| m == &b.model_id))?;
        body["model"] = json!(b.model_id);
        if let Some(remote) = mapping.remote {
            let p = {
                let g = c.lock();
                let o = g
                    .offers
                    .get(&(b.node_id, b.target_id.clone()))
                    .ok_or(Deny(Code::PeerDisconnected))?;
                if o.is_expired_at(now()) {
                    return Err(Deny(Code::PeerDisconnected));
                }
                if !o.models.iter().any(|m| m.binding_id == remote) {
                    return Err(Deny(Code::BindingSuperseded));
                }
                g.peers
                    .get(&b.node_id)
                    .cloned()
                    .ok_or(Deny(Code::PeerDisconnected))?
            };
            req.binding_id = remote;
            let (_tx, mut rx) = p.open(&Packet::Infer(req, bypass)).await?;
            let observed = &mut progress.metrics;
            loop {
                match peer::read::<Event>(&mut rx).await? {
                    Event::Started => {
                        ensure(progress.started.is_none())?;
                        progress.started = Some(Instant::now());
                        if !p.auth.is_own_node() {
                            progress.accounting = Some(Accounting {
                                collective: c.clone(),
                                binding: b.clone(),
                                consumer: None,
                                peer: Some(p.clone()),
                            });
                        }
                    }
                    Event::Frame(Frame::Completed {
                        input_tokens,
                        output_tokens,
                        compute_seconds,
                    }) => {
                        observed.merge(
                            progress.started.take().ok_or(Missing)?,
                            Metrics {
                                input: (input_tokens != u64::MAX).then_some(input_tokens),
                                output: (output_tokens != u64::MAX).then_some(output_tokens),
                                seconds: compute_seconds,
                                content_chunks: 0,
                            },
                        )?;
                        return Ok(());
                    }
                    Event::Failed {
                        code,
                        message,
                        metrics,
                    } => {
                        if let Some(start) = progress.started.take() {
                            observed.merge(start, metrics)?;
                        }
                        return Err(match message {
                            Some(msg) => NodeError::Wire(WireError::new(code, msg)),
                            None => Deny(code),
                        });
                    }
                    Event::Frame(Frame::Interrupted(e)) => {
                        if let Some(usage) = e.usage {
                            observed.input = usage.input_tokens.or(observed.input);
                            observed.output = usage.output_tokens.or(observed.output);
                        }
                        return Err(Deny(e.reason));
                    }
                    Event::Frame(Frame::Error(e)) => return Err(NodeError::Wire(e)),
                    Event::Frame(Frame::Chunk(data)) => {
                        ensure(progress.started.is_some())?;
                        let value: Value = serde_json::from_slice(&data)?;
                        ensure(value.is_object())?;
                        if b.workload_kind == ImageGeneration {
                            let images = value["data"].as_array().ok_or(Missing)?;
                            ensure(
                                !images.is_empty()
                                    && images.iter().all(|item| {
                                        item.get("url").is_none() && item["b64_json"].is_string()
                                    }),
                            )?;
                        }
                        observed.observe(&value);
                        out.send(Event::Frame(Frame::Chunk(data)))
                            .await
                            .map_err(|_| Deny(Code::PeerDisconnected))?;
                    }
                    Event::Frame(Frame::KeepAlive) => out
                        .send(Event::Frame(Frame::KeepAlive))
                        .await
                        .map_err(|_| Deny(Code::PeerDisconnected))?,
                }
            }
        }
        let audio = if b.workload_kind == AudioTranscription {
            STANDARD
                .decode(body["audio"].as_str().ok_or(Missing)?)
                .map_err(|_| Invalid("invalid audio"))?
        } else {
            vec![]
        };
        let (install, policy) = {
            let s = self.lock();
            let i = s
                .registry
                .models
                .iter()
                .find(|v| {
                    v.target == b.target_id
                        && v.model.id == b.model_id
                        && v.model.sha256 == b.model_sha256
                        && v.model.revision == b.model_revision
                })
                .cloned()
                .ok_or(Deny(Code::BindingSuperseded))?;
            (i, s.db.policy(&b.target_id)?.unwrap_or_default())
        };
        check_policy(&policy, b, &install.model, &body, &audio)?;
        if policy.policy_classifier_enabled && !self.filtered() {
            return Err(Deny(Code::PolicyRejected));
        }
        if let Some(classifier) = &self.config().policy_classifier
            && classifier.is_enabled()
        {
            classifier
                .enforce(&body.to_string())
                .await
                .map_err(|_| Deny(Code::PolicyRejected))?;
        }
        let guest = caller.as_ref().filter(|p| !p.auth.is_own_node());
        let requester = caller.as_ref().map_or_else(
            || b.node_alias.clone(),
            |p| p.auth.delegation.body.node_alias.clone(),
        );
        let _permit = self
            .admit(
                &req,
                &c,
                b,
                guest.map(|p| p.auth.peer_member_id),
                requester.clone(),
            )
            .await?;
        let worker = self.worker(&install, b, &body, &audio, guest.is_some())?;
        let cold = worker.capabilities().is_none();
        let startup = async {
            if cold {
                models::verify(&install.path, &install.model).await?;
            }
            Ok::<_, NodeError>(worker.start().await?)
        };
        let load = timeout(Duration::from_secs(120), startup);
        tokio::pin!(load);
        let caps = loop {
            tokio::select! {
                result = &mut load => break result.map_err(|_| Deny(Code::ColdStartTimeout))??,
                _ = sleep(Duration::from_secs(2)), if req.stream => {
                    out.send(Event::Frame(Frame::KeepAlive)).await.map_err(|_| Deny(Code::PeerDisconnected))?;
                }
            }
        };
        {
            let mut s = self.lock();
            if let Some(v) = s.registry.bindings.get_mut(&b.binding_id) {
                v.binding.canaries = caps.clone()
            }
            s.db.mark_used(&b.model_sha256, now())?;
        }
        if !bypass && let Err(reason) = canary(&caps, b.workload_kind, &body, req.stream) {
            return Err(NodeError::Wire(WireError::new(
                Code::UnsupportedCapability,
                reason,
            )));
        }
        if caller.is_some() {
            out.send(Event::Started)
                .await
                .map_err(|_| Deny(Code::PeerDisconnected))?;
        }
        progress.started = Some(Instant::now());
        if guest.is_some() {
            progress.accounting = Some(Accounting {
                collective: c,
                binding: b.clone(),
                consumer: Some(requester),
                peer: None,
            });
        }
        Execution {
            node: self,
            binding: b,
            req: &req,
            out,
            metrics: &mut progress.metrics,
        }
        .run(&worker, body, &audio)
        .await
    }
    fn receipt(
        &self,
        c: &CollectiveHandle,
        b: &EndpointBinding,
        id: &RequestId,
        consumer: Option<String>,
        metrics: &Metrics,
        outcome: UsageOutcome,
    ) -> Result<()> {
        let mut g = c.lock();
        let time = now();
        let role = if consumer.is_some() {
            ReceiptRole::Provider
        } else {
            ReceiptRole::Consumer
        };
        // Like the live token counter, use nonempty deltas only as an
        // estimate when the worker never delivered its final usage frame.
        let estimate = (outcome != UsageOutcome::Completed
            && metrics.output.is_none()
            && metrics.content_chunks > 0)
            .then_some(metrics.content_chunks);
        let r = UsageReceipt {
            request_id: id.clone(),
            collective_id: b.collective_id,
            role,
            provider_alias: b.node_alias.clone(),
            consumer_alias: consumer
                .unwrap_or_else(|| g.membership.delegation.body.node_alias.clone()),
            target_id: b.target_id.clone(),
            model_id: b.model_id.clone(),
            model_revision: b.model_revision.clone(),
            workload_kind: b.workload_kind,
            started_at_unix: time - metrics.seconds as i64,
            ended_at_unix: time,
            compute_seconds: metrics.seconds,
            input_tokens: metrics.input,
            output_tokens: metrics.output.or(estimate),
            token_basis: if estimate.is_some() {
                TokenCountBasis::Estimated
            } else if metrics.input.is_none() && metrics.output.is_none() {
                TokenCountBasis::Missing
            } else {
                TokenCountBasis::Measured
            },
            request_count: 1,
            outcome,
        };
        if g.store.batch_due(time)? {
            c.seal(&mut g)?;
        }
        g.store.record_usage_receipt_leaf(&r, false)?;
        c.seal(&mut g)?;
        drop(g);
        self.lock().db.record_personal_usage(&r)?;
        Ok(())
    }
    async fn admit(
        &self,
        req: &InferenceRequest,
        c: &CollectiveHandle,
        b: &EndpointBinding,
        guest: Option<MemberId>,
        requester: String,
    ) -> Result<Permit> {
        let is_guest = guest.is_some();
        let id = &req.request_id;
        let wake = {
            let mut s = self.lock();
            let priority = s.db.priority()?.unwrap_or_default();
            let t = s.targets.get_mut(&b.target_id).ok_or(Missing)?;
            check_admission(t, b.workload_kind, is_guest)?;
            if t.run.as_ref().is_some_and(|r| {
                r.binding.model_sha256 != b.model_sha256
                    || r.binding.model_revision != b.model_revision
                    || r.binding.model_id != b.model_id
            }) {
                return Err(Deny(Code::TargetBusyOtherModel));
            }
            let own = guest.is_none();
            let rank = priority.rank_for(own, &c.id, &guest.unwrap_or_else(|| c.member_id()));
            let preempt = t.gate.guest_to_preempt_for_own_workload(own, &priority);
            if t.gate.try_admit(id.clone(), rank, own) == AdmissionDecision::QueueFull {
                return Err(Deny(Code::QueueFull));
            }
            if preempt.is_some()
                && let Some((_, w)) = &t.worker
            {
                w.hard_reap()
            }
            t.wake.notify_waiters();
            t.wake.clone()
        };
        self.0.changed.notify_one();
        let permit = Permit {
            node: self.clone(),
            target: b.target_id.clone(),
            id: id.clone(),
        };
        loop {
            let notified = wake.notified();
            {
                let mut s = self.lock();
                let t = s.targets.get_mut(&b.target_id).ok_or(Missing)?;
                check_admission(t, b.workload_kind, is_guest)?;
                if t.gate.running().is_some_and(|v| &v.request_id == id) {
                    t.run = Some(Run {
                        binding: b.clone(),
                        requester,
                        start: Instant::now(),
                        tokens: 0,
                    });
                    return Ok(permit);
                }
                if !t.gate.waiting().is_some_and(|v| &v.request_id == id) {
                    return Err(Deny(Code::QueueFull));
                }
            }
            notified.await;
        }
    }
    fn worker(
        &self,
        i: &Installation,
        b: &EndpointBinding,
        body: &Value,
        audio: &[u8],
        is_guest: bool,
    ) -> Result<rt::WorkerSupervisor> {
        let mut s = self.lock();
        if s.db.resolve_binding(&b.binding_id)?.is_none() {
            return Err(Missing);
        }
        check_policy(
            &s.db.policy(&i.target)?.unwrap_or_default(),
            b,
            &i.model,
            body,
            audio,
        )?;
        let t = s.targets.get(&i.target).ok_or(Missing)?;
        check_admission(t, b.workload_kind, is_guest)?;
        // Check every member before evicting any idle worker.
        let mut evict = Vec::new();
        for other in s.targets.values().filter(|other| overlaps(t, other)) {
            if other.run.is_some() {
                return Err(Deny(Code::QueueFull));
            }
            if other.worker.is_some() {
                evict.push(other.info.id.clone());
            }
        }
        for id in evict {
            if let Some((_, w)) = s.targets.get_mut(&id).and_then(|other| other.worker.take()) {
                w.hard_reap();
            }
        }
        let t = s.targets.get_mut(&i.target).ok_or(Missing)?;
        let mut model = i.model.clone();
        if let Some(ctx) = i.context_override {
            model.recommended_context = ctx;
        }
        let m = &model;
        let identity = format!(
            "{}:{}:{:?}:{}",
            m.sha256, m.revision, m.workload_kind, m.recommended_context
        );
        if let Some((key, w)) = &t.worker
            && key == &identity
        {
            w.set_admitting(true);
            return Ok(w.clone());
        }
        if let Some((_, w)) = t.worker.take() {
            w.hard_reap()
        }
        let mut cfg = self
            .config()
            .workers
            .get(&m.workload_kind)
            .cloned()
            .unwrap_or_else(|| rt::WorkerConfig::new(m.workload_kind, &i.path));
        cfg.model = i.path.clone();
        cfg.device = Some(t.device.clone());
        cfg.context = m.recommended_context;
        cfg.allow_tight_context = i.context_override.is_some();
        if let Some(classifier) = &self.config().policy_classifier {
            cfg.classifier = classifier.clone()
        }
        let worker = rt::WorkerSupervisor::load_checked(cfg, m, &t.info, &t.pool)?;
        worker.set_admitting(true);
        t.worker = Some((identity, worker.clone()));
        Ok(worker)
    }
}

struct Execution<'a> {
    node: &'a PopcornNode,
    binding: &'a EndpointBinding,
    req: &'a InferenceRequest,
    out: &'a Output,
    metrics: &'a mut Metrics,
}
impl Execution<'_> {
    async fn run(
        &mut self,
        worker: &rt::WorkerSupervisor,
        body: Value,
        audio: &[u8],
    ) -> Result<()> {
        let value = match self.binding.workload_kind {
            ChatCompletions => {
                let mut chat = Completion::default();
                let text = worker
                    .execute_chat_stream(body, |frame| {
                        self.metrics.observe(&frame);
                        let mut s = self.node.lock();
                        if let Some(run) = s
                            .targets
                            .get_mut(&self.binding.target_id)
                            .and_then(|t| t.run.as_mut())
                        {
                            run.tokens = self.metrics.output.unwrap_or(self.metrics.content_chunks);
                        }
                        drop(s);
                        if self.req.stream {
                            self.out
                                .try_send(Event::Frame(Frame::Chunk(serde_json::to_vec(&frame)?)))
                                .map_err(|_| rt::RuntimeError::Code(Code::PeerDisconnected))?;
                        } else {
                            chat.observe(&frame);
                        }
                        Ok(())
                    })
                    .await?;
                if self.req.stream {
                    return Ok(());
                }
                chat.finish(self.binding, &self.req.request_id, text)
            }
            Embeddings => worker.execute_embeddings(body).await?,
            ImageGeneration => worker.execute_image_generation(body).await?,
            AudioTranscription => worker.execute_audio_transcription(audio).await?,
        };
        self.metrics.observe(&value);
        self.out
            .send(Event::Frame(Frame::Chunk(serde_json::to_vec(&value)?)))
            .await
            .map_err(|_| Deny(Code::PeerDisconnected))
    }
}

// Preserve streamed function arguments when building an ordinary OpenAI response.
#[derive(Default)]
struct Completion {
    usage: Value,
    calls: BTreeMap<u64, Value>,
    finish_reason: Option<String>,
}
impl Completion {
    fn observe(&mut self, frame: &Value) {
        if frame["usage"].is_object() {
            self.usage = frame["usage"].clone()
        }
        let choice = &frame["choices"][0];
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.finish_reason = Some(reason.to_owned())
        }
        for tool in choice["delta"]["tool_calls"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let index = tool["index"].as_u64().unwrap_or(0);
            let call = self
                .calls
                .entry(index)
                .or_insert_with(|| json!({"function":{}}));
            for k in ["type", "id"] {
                if !tool[k].is_null() {
                    call[k] = tool[k].clone()
                }
            }
            for k in ["name", "arguments"] {
                if let Some(part) = tool["function"][k].as_str() {
                    let previous = call["function"][k].as_str().unwrap_or_default();
                    call["function"][k] = json!(format!("{previous}{part}"));
                }
            }
        }
    }
    fn finish(self, b: &EndpointBinding, id: &RequestId, text: String) -> Value {
        let mut message = json!({"role":"assistant","content":text});
        if !self.calls.is_empty() {
            message["tool_calls"] = json!(self.calls.into_values().collect::<Vec<_>>())
        }
        json!({
            "object":"chat.completion","model":b.model_id,"created":now(),"id":id,
            "choices":[{"index":0,"message":message,"finish_reason":self.finish_reason.as_deref().unwrap_or("stop")}],
            "usage":self.usage
        })
    }
}

#[cfg(test)]
mod multi_gpu_tests {
    use super::*;

    async fn gpu_node(dir: &Path, count: usize) -> PopcornNode {
        let mut hw = HardwareSnapshot {
            cpu_name: "CPU".into(),
            os_name: "Test".into(),
            total_ram_bytes: 32 << 30,
            targets: Vec::new(),
            pools: Vec::new(),
        };
        for index in 0..count {
            let pool_id = MemoryPoolId::new(format!("gpu-{index}"));
            hw.pools.push(PhysicalMemoryPool {
                pool_id: pool_id.clone(),
                total_bytes: 12 << 30,
                available_bytes: 11 << 30,
                is_unified: false,
                recommended_max_working_set_bytes: None,
            });
            hw.targets.push(ComputeTarget {
                id: ComputeTargetId::new(format!("cuda-{index}")),
                label: " GPU ".into(),
                backend: ComputeBackend::Cuda,
                memory_pool_id: pool_id,
                vram_bytes: 12 << 30,
                reserve_bytes: 1 << 30,
                sharing_profile: SharingProfile::Auto,
                enabled: true,
            });
        }
        let mut worker = rt::WorkerConfig::new(ChatCompletions, "");
        worker.binary = Some(dir.join("missing-llama-server"));
        let config = NodeConfig {
            data_dir: dir.into(),
            workers: BTreeMap::from([(ChatCompletions, worker)]),
            sharing_profile_override: Some(SharingProfile::Dedicated),
            activity_monitor: Arc::new(rt::MockActivityMonitor(rt::ActivitySnapshot::default())),
            enable_mdns_lan: false,
            ..Default::default()
        };
        PopcornNode::with_hardware(config, hw).await.unwrap()
    }

    #[tokio::test]
    async fn single_gpu_has_no_combined_target() {
        let dir = tempfile::tempdir().unwrap();
        let node = gpu_node(dir.path(), 1).await;
        assert_eq!(node.targets().len(), 1);
        assert_eq!(node.targets()[0].id.as_str(), "cuda-0");
        node.shutdown().await;
    }

    #[tokio::test]
    async fn large_model_fits_only_on_combined_gpus() {
        let dir = tempfile::tempdir().unwrap();
        let node = gpu_node(dir.path(), 2).await;
        let mut model = rt::ModelCatalogManager::bundled().remove(0);
        model.size_bytes = 16 << 30;
        {
            let s = node.lock();
            assert_eq!(s.targets.len(), 3);
            let combined = &s.targets[&ComputeTargetId::new("cuda-combined")];
            assert_eq!(combined.info.label, "2× GPU (Combined)");
            assert_eq!(combined.info.vram_bytes, 24 << 30);
            assert_eq!(combined.info.reserve_bytes, 2 << 30);
            assert_eq!(combined.pool.total_bytes, 24 << 30);
            assert_eq!(combined.pool.available_bytes, 22 << 30);
            assert_eq!(combined.device, "CUDA0,CUDA1");
            assert_eq!(
                combined.member_targets,
                [
                    ComputeTargetId::new("cuda-0"),
                    ComputeTargetId::new("cuda-1")
                ]
            );
            assert_eq!(
                evaluate_fit(&model, &combined.pool, &combined.info, 1).tier,
                FitTier::GreatFit
            );
            for id in &combined.member_targets {
                let gpu = &s.targets[id];
                assert!(gpu.member_targets.is_empty());
                assert_eq!(
                    evaluate_fit(&model, &gpu.pool, &gpu.info, 1).tier,
                    FitTier::WontFit
                );
            }
        }
        node.shutdown().await;
    }

    #[tokio::test]
    async fn publish_rotates_delegation_once_for_new_combined_target() {
        let dir = tempfile::tempdir().unwrap();
        let node = gpu_node(dir.path(), 2).await;
        let id = ComputeTargetId::new("cuda-combined");
        // Enroll with the individual GPU IDs an older node would have advertised.
        let combined = node.lock().targets.remove(&id).unwrap();
        let summary = node
            .create_collective("Test", AdmissionPolicy::AnyMember)
            .await
            .unwrap();
        let group = node.collective(summary.collective_id).unwrap();
        let serial = group.lock().membership.delegation.body.serial;
        node.lock().targets.insert(id.clone(), combined);
        for _ in 0..2 {
            node.publish(&group).await.unwrap();
            let g = group.lock();
            let body = &g.membership.delegation.body;
            assert_eq!(body.serial, serial + 1);
            assert!(body.allowed_targets.contains(&id));
            assert_eq!(body.allowed_targets.len(), 3);
        }
        node.shutdown().await;
    }

    fn binding(node: &PopcornNode, id: &str) -> (Installation, EndpointBinding) {
        let model = rt::ModelCatalogManager::bundled().remove(0);
        let b = EndpointBinding {
            binding_id: BindingId::generate(),
            collective_id: CollectiveId([1; 32]),
            node_id: NodeId([2; 48]),
            node_alias: "test".into(),
            target_id: id.into(),
            model_id: model.id.clone(),
            model_revision: model.revision.clone(),
            model_sha256: model.sha256.clone(),
            workload_kind: model.workload_kind,
            canaries: models::unknown(),
            created_at_unix: now(),
            superseded_at_unix: None,
        };
        node.lock().register(b.clone(), None).unwrap();
        (
            Installation {
                model,
                path: "test.gguf".into(),
                target: id.into(),
                pin: false,
                provenance: String::new(),
                context_override: None,
            },
            b,
        )
    }

    #[tokio::test]
    async fn overlapping_workers_reject_active_runs_and_reap_idle_workers() {
        let dir = tempfile::tempdir().unwrap();
        let node = gpu_node(dir.path(), 2).await;
        let (single, a) = binding(&node, "cuda-0");
        let (_, b) = binding(&node, "cuda-1");
        let (combined, c) = binding(&node, "cuda-combined");
        let idle = node.worker(&single, &a, &json!({}), &[], false).unwrap();
        let generation = idle.load_gen();
        node.lock().targets.get_mut(&b.target_id).unwrap().run = Some(Run {
            binding: b.clone(),
            requester: "test".into(),
            start: Instant::now(),
            tokens: 0,
        });
        assert!(matches!(
            node.worker(&combined, &c, &json!({}), &[], false),
            Err(Deny(Code::QueueFull))
        ));
        assert_eq!(idle.load_gen(), generation);
        node.lock().targets.get_mut(&b.target_id).unwrap().run = None;
        let shared = node.worker(&combined, &c, &json!({}), &[], false).unwrap();
        assert!(idle.load_gen() > generation);
        assert!(node.lock().targets[&a.target_id].worker.is_none());
        let generation = shared.load_gen();
        node.worker(&single, &a, &json!({}), &[], false).unwrap();
        assert!(shared.load_gen() > generation);
        assert!(node.lock().targets[&c.target_id].worker.is_none());
        node.shutdown().await;
    }

    #[tokio::test]
    async fn owner_local_bypasses_auto_idle_gating_while_guest_is_preempted() {
        let dir = tempfile::tempdir().unwrap();
        let node = gpu_node(dir.path(), 1).await;
        {
            let mut s = node.lock();
            let t = s.targets.get_mut(&ComputeTargetId::from("cuda-0")).unwrap();
            t.eligible = false;
            t.evaluator.stop_now = false;
            assert!(check_admission(t, ChatCompletions, false).is_ok());
            assert!(matches!(
                check_admission(t, ChatCompletions, true),
                Err(Deny(Code::NodePreempted))
            ));
            t.evaluator.stop_now = true;
            assert!(matches!(
                check_admission(t, ChatCompletions, false),
                Err(Deny(Code::NodePreempted))
            ));
        }
        node.shutdown().await;
    }
}
