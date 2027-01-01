use super::*;
use crate::{
    peer::{Packet, Peer},
    state::{Data, Group, Installation, Mapping},
};
use tokio::io::AsyncReadExt;

pub enum ModelSource {
    Local(PathBuf),
    Descriptor(Box<ModelDescriptor>),
    /// Explicit local metadata for a non-chat GGUF revision.
    VerifiedLocal(PathBuf, Box<ModelDescriptor>),
}
impl From<PathBuf> for ModelSource {
    fn from(p: PathBuf) -> Self {
        Self::Local(p)
    }
}
impl From<ModelDescriptor> for ModelSource {
    fn from(m: ModelDescriptor) -> Self {
        Self::Descriptor(Box::new(m))
    }
}

pub(crate) fn unknown() -> CapabilityCanaryResult {
    CapabilityCanaryResult {
        chat: false,
        stream: false,
        tools: false,
        json_schema: false,
        vision: false,
        embeddings: false,
        image_generation: false,
        audio_transcription: false,
        max_context_tokens: 0,
        verified_at_unix: 0,
    }
}
impl Data {
    pub(crate) fn supersede(&mut self, id: &BindingId) -> Result<()> {
        let at = now();
        self.db.supersede_binding(id, at)?;
        self.registry
            .bindings
            .get_mut(id)
            .ok_or(Missing)?
            .binding
            .superseded_at_unix = Some(at);
        Ok(())
    }
    pub(crate) fn register(&mut self, b: EndpointBinding, remote: Option<BindingId>) -> Result<()> {
        self.db.register_binding(&b)?;
        self.registry
            .bindings
            .insert(b.binding_id.clone(), Mapping { binding: b, remote });
        Ok(())
    }
    fn bind_model(&mut self, c: &CollectiveHandle, i: &Installation) -> Result<EndpointBinding> {
        let m = &i.model;
        if let Some(v) = self.registry.bindings.values().find(|v| {
            v.remote.is_none()
                && !v.binding.is_superseded()
                && v.binding.collective_id == c.id
                && v.binding.target_id == i.target
                && v.binding.model_id == m.id
        }) {
            return Ok(v.binding.clone());
        }
        let b = EndpointBinding {
            binding_id: BindingId::generate(),
            collective_id: c.id,
            node_id: c.node_id(),
            node_alias: c.lock().membership.delegation.body.node_alias.clone(),
            target_id: i.target.clone(),
            model_id: m.id.clone(),
            model_revision: m.revision.clone(),
            model_sha256: m.sha256.clone(),
            workload_kind: m.workload_kind,
            canaries: unknown(),
            created_at_unix: now(),
            superseded_at_unix: None,
        };
        self.register(b.clone(), None)?;
        Ok(b)
    }
    fn retire(&mut self, target: &ComputeTargetId, model: &str) -> Result<()> {
        let ids: Vec<_> = self
            .registry
            .bindings
            .iter()
            .filter(|(_, v)| {
                v.remote.is_none()
                    && v.binding.target_id == *target
                    && v.binding.model_id == model
                    && !v.binding.is_superseded()
            })
            .map(|(k, _)| k.clone())
            .collect();
        for id in ids {
            self.supersede(&id)?
        }
        if let Some(ix) = self
            .registry
            .models
            .iter()
            .position(|i| i.model.id == model && i.target == *target)
        {
            let old = self.registry.models.remove(ix);
            if let Some(t) = self.targets.get_mut(target)
                && t.worker
                    .as_ref()
                    .is_some_and(|(h, _)| h.starts_with(&old.model.sha256))
                && let Some((_, w)) = t.worker.take()
            {
                w.hard_reap()
            }
            let mut p = self.db.policy(target)?.unwrap_or_default();
            p.pinned_installed.retain(|v| v != model);
            self.db.set_policy(target, &p)?;
            if !self
                .registry
                .models
                .iter()
                .any(|i| i.model.sha256 == old.model.sha256)
            {
                if old.path.is_file() {
                    std::fs::remove_file(old.path)?
                }
                self.db.release(&old.model.sha256)?;
            }
        }
        Ok(())
    }
}
struct Reservation {
    node: PopcornNode,
    hash: String,
    pending: bool,
}
impl Drop for Reservation {
    fn drop(&mut self) {
        if self.pending {
            let _ = self.node.lock().db.release(&self.hash);
        }
    }
}
impl PopcornNode {
    pub(crate) fn bind_installed(&self, c: &CollectiveHandle) -> Result<()> {
        let mut s = self.lock();
        for model in s.registry.models.clone() {
            s.bind_model(c, &model)?;
        }
        self.save(&s)
    }
    pub fn set_quota(&self, bytes: u64) -> Result<()> {
        let mut s = self.lock();
        ensure(s.db.storage_quota()?.reserved_bytes == 0)?;
        let mut slot = self.0.storage.lock().unwrap();
        let previous = s.db.storage_quota()?.limit_bytes;
        s.db.set_storage_quota(bytes)?;
        slot.take();
        let path = self.config().data_dir.join("weights");
        match rt::ModelStorageManager::new(&path, bytes) {
            Ok(m) => *slot = Some(m),
            Err(e) => {
                s.db.set_storage_quota(previous)?;
                *slot = Some(rt::ModelStorageManager::new(path, previous)?);
                return Err(e.into());
            }
        }
        s.registry.quota = Some(bytes);
        self.save(&s)
    }
    pub fn set_model_context(
        &self,
        target: &ComputeTargetId,
        model: &str,
        context_tokens: u32,
    ) -> Result<()> {
        ensure((4096..=262_144).contains(&context_tokens))?;
        let groups: Vec<_> = {
            let mut s = self.lock();
            let Some(inst) = s
                .registry
                .models
                .iter_mut()
                .find(|i| i.target == *target && i.model.id == model)
            else {
                return Err(Missing);
            };
            ensure(inst.model.workload_kind == WorkloadKind::ChatCompletions)?;
            let sha = inst.model.sha256.clone();
            inst.context_override = Some(context_tokens);
            inst.model.recommended_context = context_tokens;
            for mapping in s.registry.bindings.values_mut() {
                if mapping.remote.is_none()
                    && mapping.binding.target_id == *target
                    && mapping.binding.model_sha256 == sha
                {
                    mapping.binding.canaries = unknown();
                }
            }
            if let Some(t) = s.targets.get_mut(target)
                && t.worker.as_ref().is_some_and(|(h, _)| h.starts_with(&sha))
                && let Some((_, w)) = t.worker.take()
            {
                w.hard_reap();
            }
            self.save(&s)?;
            s.groups.values().cloned().collect()
        };
        for c in groups {
            let _ = self.offers(&c);
        }
        self.0.changed.notify_one();
        Ok(())
    }
    pub fn remove_model(&self, target: &ComputeTargetId, model: &str) -> Result<()> {
        let mut s = self.lock();
        s.retire(target, model)?;
        self.save(&s)?;
        self.0.changed.notify_one();
        Ok(())
    }
    fn reserve_model(&self, m: &ModelDescriptor, target: &ComputeTargetId) -> Result<Reservation> {
        m.validate()?;
        let mut s = self.lock();
        let t = s.targets.get(target).ok_or(Missing)?;
        ensure(
            t.info.enabled
                && evaluate_fit(m, &t.pool, &t.info, 1).tier == FitTier::GreatFit
                && !m.revision.as_str().is_empty(),
        )?;
        if s.db.policy(target)?.unwrap_or_default().is_model_blocked(
            None,
            &m.id,
            &m.sha256,
            m.workload_kind,
            &m.tags,
        ) {
            return Err(NodeError::Code(Code::PolicyRejected));
        }
        let pending = s.db.installed_model(&m.sha256)?.is_none();
        if pending {
            s.db.reserve(&m.sha256, m.size_bytes)?;
        }
        Ok(Reservation {
            node: self.clone(),
            hash: m.sha256.clone(),
            pending,
        })
    }
    pub async fn install_model(
        &self,
        source: impl Into<ModelSource>,
        target: ComputeTargetId,
        pin: bool,
    ) -> Result<Vec<EndpointBinding>> {
        let (m, path) = match source.into() {
            ModelSource::Descriptor(m) => (*m, None),
            other => {
                let (path, descriptor) = match other {
                    ModelSource::Local(p) => (p, None),
                    ModelSource::VerifiedLocal(p, m) => (p, Some(m)),
                    _ => unreachable!(),
                };
                let p = path.clone();
                let imported =
                    tokio::task::spawn_blocking(move || rt::ModelCatalogManager::import_gguf(&p))
                        .await
                        .map_err(|_| Invalid("import failed"))??;
                let m = if let Some(m) = descriptor {
                    ensure(m.sha256 == imported.sha256 && m.size_bytes == imported.size_bytes)?;
                    *m
                } else {
                    imported
                };
                (m, Some(path))
            }
        };
        let reserve = self.reserve_model(&m, &target)?;
        let file = self.acquire(&m, path, None).await?;
        self.commit(
            Installation {
                model: m,
                path: file,
                target,
                pin,
                provenance: "Local install".into(),
                context_override: None,
            },
            reserve,
        )
    }
    async fn acquire(
        &self,
        m: &ModelDescriptor,
        source: Option<PathBuf>,
        group: Option<&CollectiveHandle>,
    ) -> Result<PathBuf> {
        let root = self.config().data_dir.join("weights");
        let name = format!("{}.gguf", m.sha256);
        let dest = root.join(&name);
        let storage = self.0.storage.lock().unwrap().clone().ok_or(Missing)?;
        if dest.try_exists()? {
            verify(&dest, m).await?;
            return Ok(dest);
        }
        let part = root.join(format!("{}.stage", m.sha256));
        if let Some(src) = source {
            let _guard = storage.reserve(m.size_bytes)?;
            let mut file = tokio::fs::File::create_new(&part).await?;
            let result = async {
                let mut input = tokio::fs::File::open(src).await?.take(m.size_bytes);
                tokio::io::copy(&mut input, &mut file).await?;
                file.sync_all().await?;
                verify(&part, m).await?;
                tokio::fs::rename(&part, &dest).await?;
                Ok(dest)
            }
            .await;
            if result.is_err() {
                let _ = tokio::fs::remove_file(part).await;
            }
            return result;
        }
        if let Some(c) = group
            && let Some(lan) = &c.lan
        {
            for p in c.peers() {
                let addr = p.lan.lock().unwrap().clone();
                let Some(addr) = addr else { continue };
                if !c.lock().offers.values().any(|o| {
                    o.node_id == p.auth.peer_node_id
                        && o.models.iter().any(|x| x.sha256 == m.sha256)
                }) {
                    continue;
                }
                let _guard = storage.reserve(m.size_bytes)?;
                let file = tokio::fs::File::create_new(&part).await?;
                let transfer = async {
                    let (mut tx, mut rx) = p.open(&Packet::Seed(m.sha256.clone())).await?;
                    ensure(peer::read::<bool>(&mut rx).await?)?;
                    let ctx = c.auth(true);
                    let lan = lan.clone();
                    let session =
                        tokio::spawn(Box::pin(async move { lan.connect(addr, &ctx).await }))
                            .await
                            .map_err(|_| net::NetError::Transport)??;
                    net::fetch_lan_weight_transfer(&session, m, file).await?;
                    session.revalidate(&c.auth(true))?;
                    peer::write(&mut tx, &true).await?;
                    Ok::<_, NodeError>(())
                };
                let result = timeout(Duration::from_secs(1800), transfer).await;
                if let Ok(Err(_)) = &result {
                    tracing::debug!("Household transfer unavailable");
                }
                if matches!(result, Ok(Ok(()))) {
                    tokio::fs::rename(&part, &dest).await?;
                    return Ok(dest);
                }
                let _ = tokio::fs::remove_file(&part).await;
            }
        }
        let url = m
            .source_urls
            .iter()
            .find(|v| v.starts_with("https://"))
            .ok_or(Invalid("missing HTTPS source"))?;
        Ok(storage
            .download_verified(url, &name, m.size_bytes, &m.sha256)
            .await?)
    }
    pub(crate) async fn seed(
        &self,
        c: &CollectiveHandle,
        p: &Peer,
        hash: String,
        tx: &mut iroh::endpoint::SendStream,
        rx: &mut iroh::endpoint::RecvStream,
    ) -> Result<()> {
        let lan = c.lan.as_ref().ok_or(Missing)?;
        ensure(p.lan.lock().unwrap().is_some())?;
        let i = {
            let s = self.lock();
            let i = s
                .registry
                .models
                .iter()
                .find(|i| i.model.sha256 == hash)
                .ok_or(Missing)?;
            let m = &i.model;
            ensure(
                !s.db
                    .policy(&i.target)?
                    .unwrap_or_default()
                    .is_model_blocked(Some(&c.id), &m.id, &hash, m.workload_kind, &m.tags),
            )?;
            i.clone()
        };
        let file = tokio::fs::File::open(i.path).await?;
        peer::write(tx, &true).await?;
        let session = timeout(Duration::from_secs(15), lan.accept(&c.auth(true)))
            .await
            .map_err(|_| net::NetError::Timeout)??;
        timeout(
            Duration::from_secs(1800),
            net::serve_lan_weight_transfer(&session, &i.model, file),
        )
        .await
        .map_err(|_| net::NetError::Timeout)??;
        // Keep the QUIC session alive until the receiver has checked EOF and the digest.
        ensure(
            timeout(Duration::from_secs(30), peer::read::<bool>(rx))
                .await
                .map_err(|_| net::NetError::Timeout)??,
        )?;
        drop(session);
        Ok(())
    }
    fn commit(&self, i: Installation, mut reserve: Reservation) -> Result<Vec<EndpointBinding>> {
        let mut s = self.lock();
        let m = &i.model;
        if let Some(old) = s
            .registry
            .models
            .iter()
            .find(|v| v.target == i.target && v.model.id == m.id)
        {
            if old.model.sha256 == m.sha256 && old.model.revision == m.revision {
                ensure(old.model.workload_kind == m.workload_kind)?;
                s.registry
                    .models
                    .retain(|v| v.target != i.target || v.model.id != m.id);
            } else if old.model.sha256 == m.sha256 {
                let ids: Vec<_> = s
                    .registry
                    .bindings
                    .values()
                    .filter(|v| {
                        v.remote.is_none()
                            && v.binding.target_id == i.target
                            && v.binding.model_id == m.id
                            && !v.binding.is_superseded()
                    })
                    .map(|v| v.binding.binding_id.clone())
                    .collect();
                for id in ids {
                    s.supersede(&id)?;
                }
                if let Some(t) = s.targets.get_mut(&i.target)
                    && let Some((_, w)) = t.worker.take()
                {
                    w.hard_reap()
                }
                s.registry
                    .models
                    .retain(|v| v.target != i.target || v.model.id != m.id);
            } else {
                s.retire(&i.target, &m.id)?
            }
        }
        if reserve.pending {
            s.db.finish_install(
                &m.sha256,
                &i.target,
                &db::InstalledModel {
                    model_id: m.id.clone(),
                    requested_by: i.provenance.clone(),
                    collective: String::new(),
                    installed_at_unix: now(),
                    last_used_unix: None,
                },
            )?;
            reserve.pending = false;
        }
        let mut policy = s.db.policy(&i.target)?.unwrap_or_default();
        policy.pinned_installed.retain(|id| id != &m.id);
        if i.pin {
            policy.pinned_installed.push(m.id.clone())
        }
        s.db.set_policy(&i.target, &policy)?;
        let mut out = vec![];
        for c in s.groups.values().cloned().collect::<Vec<_>>() {
            out.push(s.bind_model(&c, &i)?)
        }
        s.registry.models.push(i);
        self.save(&s)?;
        drop(s);
        for c in self.groups() {
            self.fulfill_requests(&c)?;
        }
        self.0.changed.notify_one();
        Ok(out)
    }
    pub async fn submit_model_request(
        &self,
        id: CollectiveId,
        candidates: Vec<ModelDescriptor>,
        desired_node_count: u8,
    ) -> Result<ModelRequest> {
        self.submit_with_ttl(
            id,
            candidates,
            desired_node_count,
            DEFAULT_MODEL_REQUEST_TTL_SECS,
        )
        .await
    }
    pub(crate) async fn submit_with_ttl(
        &self,
        id: CollectiveId,
        mut candidates: Vec<ModelDescriptor>,
        desired_node_count: u8,
        ttl_seconds: u64,
    ) -> Result<ModelRequest> {
        let c = self.collective(id)?;
        let time = now();
        // Local paths must never leave the importing Node.
        for m in &mut candidates {
            m.source_urls.retain(|url| url.starts_with("https://"));
        }
        let mut body = ModelRequest {
            request_id: RequestId::generate(),
            collective_id: id,
            requester_member_id: c.member_id(),
            candidates,
            desired_node_count,
            ttl_seconds,
            created_at_unix: time,
            expires_at_unix: time
                .checked_add_unsigned(ttl_seconds)
                .ok_or(Invalid("invalid TTL"))?,
            status: ModelRequestStatus::Open,
            note: None,
        };
        body.validate()?;
        if hosting(&self.lock(), &c.lock(), &body)?.len() >= desired_node_count as usize {
            body.status = ModelRequestStatus::Fulfilled;
        }
        let r = SignedModelRequest::sign(body.clone(), &c.root)?;
        self.record_request(&c, &r, false)?;
        self.broadcast(&c, &Packet::BroadcastModelRequest(Box::new(r)))
            .await;
        Ok(body)
    }
    pub(crate) fn record_request(
        &self,
        c: &CollectiveHandle,
        r: &SignedModelRequest,
        notify: bool,
    ) -> Result<()> {
        let fresh = {
            let mut g = c.lock();
            let Group {
                store,
                membership: m,
                ..
            } = &mut *g;
            store.save_model_request(r, &m.roster, now())?;
            let fresh = if r.body.status == ModelRequestStatus::Open {
                m.requests.insert(r.body.request_id.clone())
            } else {
                m.requests.remove(&r.body.request_id);
                false
            };
            c.persist(&g)?;
            fresh
        };
        if notify && fresh && self.config().ntfy_webhook_url.is_some() {
            self.notify_webhook(c, &r.body)?
        }
        Ok(())
    }
    pub(crate) fn request_group(&self, id: &RequestId) -> Result<Arc<CollectiveHandle>> {
        let mut matches = self
            .groups()
            .into_iter()
            .filter(|c| c.lock().membership.requests.contains(id));
        let c = matches.next().ok_or(Missing)?;
        ensure(matches.next().is_none())?;
        Ok(c)
    }
    pub async fn cancel_model_request(&self, id: RequestId) -> Result<ModelRequest> {
        let c = self.request_group(&id)?;
        let mut body = c.lock().store.model_request(&id)?.ok_or(Missing)?.body;
        ensure(body.requester_member_id == c.member_id() && body.is_open_at(now()))?;
        body.status = ModelRequestStatus::Cancelled;
        let signed = SignedModelRequest::sign(body.clone(), &c.root)?;
        self.record_request(&c, &signed, false)?;
        self.broadcast(&c, &Packet::BroadcastModelRequest(Box::new(signed)))
            .await;
        Ok(body)
    }
    // Only the requester's root may sign the terminal transition. Never
    // wait for a reverse RPC while handling an incoming offer.
    pub(crate) fn fulfill_requests(&self, c: &CollectiveHandle) -> Result<()> {
        let mut updates = vec![];
        {
            let s = self.lock();
            let mut g = c.lock();
            for id in g.membership.requests.clone() {
                let Some(request) = g.store.model_request(&id)? else {
                    continue;
                };
                let mut body = request.body;
                if body.requester_member_id != c.member_id()
                    || !body.is_open_at(now())
                    || hosting(&s, &g, &body)?.len() < body.desired_node_count as usize
                {
                    continue;
                }
                body.status = ModelRequestStatus::Fulfilled;
                let signed = SignedModelRequest::sign(body, &c.root)?;
                let Group {
                    store, membership, ..
                } = &mut *g;
                store.save_model_request(&signed, &membership.roster, now())?;
                membership.requests.remove(&id);
                updates.push(signed);
            }
            if !updates.is_empty() {
                c.persist(&g)?;
            }
        }
        if !updates.is_empty() {
            let node = self.clone();
            let group = self.collective(c.id)?;
            tokio::spawn(async move {
                for signed in updates {
                    node.broadcast(&group, &Packet::BroadcastModelRequest(Box::new(signed)))
                        .await;
                }
            });
        }
        Ok(())
    }
    fn candidate(
        &self,
        r: &ModelRequest,
        sha: Option<&str>,
        target: Option<&ComputeTargetId>,
    ) -> Result<(ModelDescriptor, ComputeTargetId)> {
        let s = self.lock();
        let q = s.db.storage_quota()?;
        let installed = s
            .registry
            .models
            .iter()
            .map(|v| v.model.sha256.clone())
            .collect();
        let mut best = None;
        for t in s
            .targets
            .values()
            .filter(|t| target.is_none_or(|id| *id == t.info.id))
        {
            let mut request = r.clone();
            request
                .candidates
                .retain(|m| sha.is_none_or(|h| h == m.sha256));
            if let Some((m, _)) = select_best_candidate_at(
                &request,
                &t.info,
                &t.pool,
                q.limit_bytes - q.installed_bytes - q.reserved_bytes,
                &installed,
                &s.db.policy(&t.info.id)?.unwrap_or_default(),
                now(),
            ) {
                let index = r.candidates.iter().position(|v| v == m).ok_or(Missing)?;
                if best.as_ref().is_none_or(|(i, _, _)| index < *i) {
                    best = Some((index, m.clone(), t.info.id.clone()))
                }
            }
        }
        best.map(|(_, m, t)| (m, t))
            .ok_or(Invalid("no fitting candidate"))
    }
    fn notify_webhook(&self, c: &CollectiveHandle, r: &ModelRequest) -> Result<()> {
        let Some(url) = self.config().ntfy_webhook_url.clone() else {
            return Ok(());
        };
        if self.candidate(r, None, None).is_err() {
            return Ok(());
        }
        let mut s = self.lock();
        let g = c.lock();
        let date = Local::now().date_naive();
        let count = s
            .registry
            .notifications
            .filter(|(d, _)| *d == date)
            .map_or(0, |(_, n)| n);
        let (hosts, claims) = coverage(&s, &g, r)?;
        if count >= 3
            || hosts.contains(&c.node_id())
            || is_already_claimed(hosts.len(), claims.len(), r.desired_node_count)
            || !g
                .store
                .try_notification(r.requester_member_id, Local::now(), &s.schedule)?
        {
            return Ok(());
        }
        s.registry.notifications = Some((date, count + 1));
        self.save(&s)?;
        tokio::spawn(async move {
            let _ = reqwest::Client::new()
                .post(url)
                .timeout(Duration::from_secs(10))
                .body("A Collective Model Request fits your Node.")
                .send()
                .await;
        });
        Ok(())
    }
    async fn claim(
        &self,
        c: &CollectiveHandle,
        r: &ModelRequest,
        m: &ModelDescriptor,
    ) -> Result<FulfillmentClaim> {
        let time = now();
        let body = FulfillmentClaim {
            request_id: r.request_id.clone(),
            collective_id: c.id,
            claimed_sha256: m.sha256.clone(),
            node_id: c.node_id(),
            issued_at_unix: time,
            expires_at_unix: time + 1800,
        };
        let signed = SignedFulfillmentClaim::sign(body.clone(), &c.key)?;
        {
            let mut g = c.lock();
            let Group {
                store,
                membership: m,
                ..
            } = &mut *g;
            store.save_claim(&signed, &m.delegation, &m.roster, &m.revocations, time)?;
        }
        self.broadcast(c, &Packet::BroadcastFulfillmentClaim(Box::new(signed)))
            .await;
        Ok(body)
    }
    pub async fn accept_model_request(
        &self,
        id: RequestId,
        sha: Option<String>,
    ) -> Result<FulfillmentClaim> {
        self.accept_on_target(id, sha, None, false).await
    }
    pub(crate) async fn accept_on_target(
        &self,
        id: RequestId,
        sha: Option<String>,
        selected: Option<ComputeTargetId>,
        install_anyway: bool,
    ) -> Result<FulfillmentClaim> {
        let c = self.request_group(&id)?;
        let r = c.lock().store.model_request(&id)?.ok_or(Missing)?.body;
        let (model, target) = self.candidate(&r, sha.as_deref(), selected.as_ref())?;
        if !install_anyway {
            let (hosts, claims) = coverage(&self.lock(), &c.lock(), &r)?;
            ensure(
                !hosts.contains(&c.node_id())
                    && !is_already_claimed(hosts.len(), claims.len(), r.desired_node_count),
            )?;
        }
        let reserve = self.reserve_model(&model, &target)?;
        let claim = self.claim(&c, &r, &model).await?;
        sleep(Duration::from_millis(1750 + rand::random::<u64>() % 501)).await;
        if !install_anyway {
            let (hosts, mut claims) = coverage(&self.lock(), &c.lock(), &r)?;
            claims.sort_by_key(|v| (v.body.issued_at_unix, v.body.node_id));
            ensure(
                claims
                    .iter()
                    .take((r.desired_node_count as usize).saturating_sub(hosts.len()))
                    .any(|v| v.body.node_id == c.node_id()),
            )?;
        }
        let path = {
            let download = self.acquire(&model, None, Some(&c));
            tokio::pin!(download);
            loop {
                tokio::select! {
                    res = &mut download => break res?,
                    _ = sleep(Duration::from_secs(1200)) => { self.claim(&c,&r,&model).await?; }
                }
            }
        };
        ensure(
            c.lock()
                .store
                .model_request(&id)?
                .is_some_and(|v| v.body.is_open_at(now())),
        )?;
        let provenance = format!(
            "Requested by {} ({})",
            r.requester_member_id,
            c.lock().membership.name
        );
        self.commit(
            Installation {
                model,
                path,
                target,
                pin: true,
                provenance,
                context_override: None,
            },
            reserve,
        )?;
        self.broadcast(&c, &Packet::Offer(self.offers(&c)?)).await;
        Ok(claim)
    }
}
fn hosting(s: &Data, g: &Group, r: &ModelRequest) -> Result<BTreeSet<NodeId>> {
    let time = now();
    let matches = |hash: &str| r.candidates.iter().any(|m| m.sha256 == hash);
    let mut hosts = g
        .offers
        .values()
        .filter(|o| !o.is_expired_at(time) && o.models.iter().any(|v| matches(&v.sha256)))
        .map(|o| o.node_id)
        .collect::<BTreeSet<_>>();
    for i in &s.registry.models {
        let m = &i.model;
        if matches(&m.sha256)
            && !s
                .db
                .policy(&i.target)?
                .unwrap_or_default()
                .is_model_blocked(
                    Some(&r.collective_id),
                    &m.id,
                    &m.sha256,
                    m.workload_kind,
                    &m.tags,
                )
        {
            hosts.insert(g.membership.delegation.body.node_id);
            break;
        }
    }
    Ok(hosts)
}

pub(crate) fn coverage(
    s: &Data,
    g: &Group,
    r: &ModelRequest,
) -> Result<(BTreeSet<NodeId>, Vec<SignedFulfillmentClaim>)> {
    let hosts = hosting(s, g, r)?;
    let mut counted = hosts.clone();
    let mut claims = g.store.active_claims(&r.request_id, now())?;
    claims.retain(|claim| counted.insert(claim.body.node_id));
    Ok((hosts, claims))
}
pub(crate) async fn verify(path: &Path, m: &ModelDescriptor) -> Result<()> {
    use sha2::{Digest, Sha256};
    let mut f = tokio::fs::File::open(path).await?;
    ensure(f.metadata().await?.len() == m.size_bytes)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 131072];
    loop {
        let n = f.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    ensure(hex::encode(hash.finalize()) == m.sha256)
}
