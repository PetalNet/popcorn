use super::*;
use crate::{
    peer::Peer,
    state::{Data, Mapping},
};
use db::AvailabilityForecast;
fn format_quiet_schedule(schedule: &QuietHoursSchedule) -> String {
    let Some(first) = schedule.windows.first() else {
        return "Off".into();
    };
    let (start, end) = (first.start_minute, first.end_minute);
    if schedule
        .windows
        .iter()
        .any(|w| (w.start_minute, w.end_minute) != (start, end))
    {
        return "Custom schedule".into();
    }
    format!(
        "{:02}:{:02}–{:02}:{:02}",
        start / 60,
        start % 60,
        end / 60,
        end % 60
    )
}

fn forecast(s: &Data, b: &EndpointBinding) -> Result<AvailabilityForecast<Local>> {
    let c = s.groups.get(&b.collective_id).ok_or(Missing)?;
    let history = c
        .lock()
        .store
        .observations(b.node_id, &b.target_id, now() - 56 * 86400)?;
    Ok(AvailabilityForecast::new(
        Local::now(),
        if c.node_id() == b.node_id {
            s.schedule.clone()
        } else {
            Default::default()
        },
        &history,
    ))
}
fn prediction(f: &AvailabilityForecast<Local>, seconds: u64) -> Value {
    let v = f.forecast_for_horizon(seconds);
    json!({"horizon_s":seconds,"probability":v.probability,"observed_weeks":v.observed_weeks,"coverage_fraction":v.coverage_fraction})
}
impl PopcornNode {
    fn policy_filtered(&self, policy: &TargetModelPolicy) -> bool {
        self.filtered() || policy.is_policy_filtered()
    }
    fn snapshot(&self, c: &CollectiveHandle) -> Result<Vec<AvailabilityOffer>> {
        let s = self.lock();
        let mut g = c.lock();
        let time = now();
        let local = Local::now();
        let mut out = vec![];
        let quiet = s.schedule.is_quiet_at_tz(local);
        let quiet_in_s = s.schedule.seconds_until_quiet_tz(local);
        let next_open_s = s.schedule.seconds_until_open_tz(local);
        for t in s.targets.values() {
            let id = &t.info.id;
            let other = t
                .run
                .as_ref()
                .is_some_and(|r| r.binding.collective_id != c.id);
            let state = if quiet {
                AvailabilityState::Quiet
            } else if other || !t.eligible {
                AvailabilityState::Paused
            } else if t.run.is_some() {
                AvailabilityState::Busy
            } else {
                AvailabilityState::Offered
            };
            let policy = s.db.policy(id)?.unwrap_or_default();
            let mut models = vec![];
            for v in s.registry.bindings.values() {
                let b = &v.binding;
                if b.is_superseded()
                    || v.remote.is_some()
                    || b.collective_id != c.id
                    || b.target_id != *id
                {
                    continue;
                }
                let Some(i) = s
                    .registry
                    .models
                    .iter()
                    .find(|v| v.model.id == b.model_id && v.target == *id)
                else {
                    continue;
                };
                if policy.is_model_blocked(
                    Some(&c.id),
                    &b.model_id,
                    &b.model_sha256,
                    b.workload_kind,
                    &i.model.tags,
                ) {
                    continue;
                }
                let loaded = !other
                    && t.worker.as_ref().is_some_and(|(key, w)| {
                        key.starts_with(&b.model_sha256) && w.capabilities().is_some()
                    });
                models.push(OfferedModel {
                    binding_id: b.binding_id.clone(),
                    model_id: b.model_id.clone(),
                    revision: b.model_revision.clone(),
                    sha256: b.model_sha256.clone(),
                    residency: if loaded {
                        ModelResidency::Loaded
                    } else {
                        ModelResidency::Cold
                    },
                    workload_kind: b.workload_kind,
                    canaries: b.canaries.clone(),
                });
            }
            g.seq += 1;
            let available_vram_bytes = if !t.info.enabled {
                0
            } else {
                let floor = if t.pool.is_unified {
                    (t.pool.total_bytes / 4).max(8 * 1024 * 1024 * 1024)
                } else {
                    1024 * 1024 * 1024
                };
                let reserve = t.info.reserve_bytes.max(floor);
                let budget = t.pool.total_bytes.saturating_sub(reserve);
                t.pool
                    .recommended_max_working_set_bytes
                    .map_or(budget, |cap| budget.min(cap))
            };
            let mut o = AvailabilityOffer {
                collective_id: c.id,
                node_alias: g.membership.delegation.body.node_alias.clone(),
                node_id: c.node_id(),
                target_id: id.clone(),
                target_label: t.info.label.clone(),
                available_vram_bytes,
                workload_kind: models
                    .first()
                    .map_or(WorkloadKind::ChatCompletions, |m| m.workload_kind),
                state,
                models,
                queue_depth: if other { 0 } else { t.gate.waiting_count() },
                max_queue: 1,
                start_s: None,
                tok_s: None,
                basis: SpeedBasis::Unknown,
                quiet_in_s,
                next_open_s,
                policy_filtered: self.policy_filtered(&policy),
                issued_at_unix: time,
                expires_at_unix: time + 90,
                seq: g.seq,
            };
            if !other && let Some((_, w)) = &t.worker {
                w.apply_to_offer(&mut o)
            }
            out.push(o)
        }
        Ok(out)
    }
    pub(crate) fn offers(&self, c: &CollectiveHandle) -> Result<Vec<SignedAvailabilityOffer>> {
        let offers = self.snapshot(c)?;
        {
            let mut g = c.lock();
            let time = now();
            if g.store.batch_due(time)? {
                c.seal(&mut g)?;
            }
            for o in &offers {
                let id = &o.target_id;
                let last = g.last.get(id).copied();
                if last.is_none_or(|(_, at)| time - at >= 300) {
                    g.store.record_availability(id, o.state, time)?;
                    g.last.insert(id.clone(), (o.state, time));
                } else if let Some((old, at)) = last
                    && old != o.state
                {
                    g.store.record_transition(id, o.state, time)?;
                    g.last.insert(id.clone(), (o.state, at));
                }
            }
        }
        offers
            .into_iter()
            .map(|o| Ok(SignedAvailabilityOffer::sign(o, &c.key)?))
            .collect()
    }
    pub(crate) fn receive_offers(
        &self,
        c: &CollectiveHandle,
        p: &Peer,
        v: Vec<SignedAvailabilityOffer>,
        lan: Option<String>,
    ) -> Result<()> {
        let d = &p.auth.delegation.body;
        if let Some(l) = lan {
            let addr: EndpointAddr = serde_json::from_str(&l)?;
            ensure(addr.id.as_bytes() == &d.lan_endpoint_id)?;
            *p.lan.lock().unwrap() = Some(addr)
        }
        for signed in v {
            signed.verify(&d.node_ml_dsa_pk)?;
            let o = signed.body;
            ensure(
                o.collective_id == c.id
                    && o.node_id == d.node_id
                    && o.node_alias == d.node_alias
                    && d.allowed_targets.contains(&o.target_id)
                    && !o.is_expired_at(now()),
            )?;
            let mut s = self.lock();
            let mut g = c.lock();
            let key = (d.node_id, o.target_id.clone());
            if g.offers.get(&key).is_some_and(|old| old.seq >= o.seq) {
                continue;
            }
            let mut retired: BTreeSet<_> = s
                .registry
                .bindings
                .iter()
                .filter(|(_, v)| {
                    v.binding.collective_id == c.id
                        && v.binding.node_id == d.node_id
                        && v.binding.target_id == o.target_id
                        && !v.binding.is_superseded()
                })
                .map(|(id, _)| id.clone())
                .collect();
            let mut changed = false;
            for m in &o.models {
                let remote = m.binding_id.clone();
                let existing = s.registry.bindings.values_mut().find(|v| {
                    !v.binding.is_superseded()
                        && v.remote.as_ref() == Some(&remote)
                        && v.binding.node_id == d.node_id
                        && v.binding.collective_id == c.id
                });
                if let Some(old) = existing {
                    let b = &mut old.binding;
                    ensure(
                        !b.is_superseded()
                            && b.target_id == o.target_id
                            && b.model_id == m.model_id
                            && b.model_revision == m.revision
                            && b.model_sha256 == m.sha256
                            && b.workload_kind == m.workload_kind,
                    )?;
                    b.canaries = m.canaries.clone();
                    retired.remove(&b.binding_id);
                } else {
                    let b = EndpointBinding {
                        binding_id: BindingId::generate(),
                        collective_id: c.id,
                        node_id: d.node_id,
                        node_alias: d.node_alias.clone(),
                        target_id: o.target_id.clone(),
                        model_id: m.model_id.clone(),
                        model_revision: m.revision.clone(),
                        model_sha256: m.sha256.clone(),
                        workload_kind: m.workload_kind,
                        canaries: m.canaries.clone(),
                        created_at_unix: now(),
                        superseded_at_unix: None,
                    };
                    s.register(b, Some(remote))?;
                    changed = true;
                }
            }
            for id in retired {
                s.supersede(&id)?;
                changed = true
            }
            if changed {
                self.save(&s)?
            }
            g.offers.insert(key, o);
        }
        self.fulfill_requests(c)?;
        Ok(())
    }
    pub fn availability(
        &self,
        horizon: Option<u64>,
        collective: Option<&str>,
        model: Option<&str>,
    ) -> Result<Value> {
        let mut rows = vec![];
        let mut forecasts = vec![];
        for c in self.groups() {
            if collective.is_some_and(|v| v != c.id.to_hex() && v != c.lock().membership.name) {
                continue;
            }
            let mut offers = self.snapshot(&c)?;
            offers.extend(
                c.lock()
                    .offers
                    .values()
                    .filter(|o| !o.is_expired_at(now()))
                    .cloned(),
            );
            let s = self.lock();
            for o in offers {
                for m in &o.models {
                    if model.is_some_and(|v| !m.model_id.contains(v)) {
                        continue;
                    }
                    let Some(mapping) = s.registry.bindings.values().find(|v| {
                        v.binding.node_id == o.node_id
                            && v.binding.collective_id == c.id
                            && !v.binding.is_superseded()
                            && v.remote.as_ref().unwrap_or(&v.binding.binding_id) == &m.binding_id
                    }) else {
                        continue;
                    };
                    let b = &mapping.binding;
                    rows.push(json!([
                        b.binding_id,
                        c.id,
                        o.node_id,
                        o.node_alias,
                        o.target_id,
                        m.model_id,
                        m.revision,
                        o.state,
                        m.residency,
                        m.workload_kind,
                        o.queue_depth,
                        o.start_s,
                        o.tok_s,
                        o.basis,
                        o.quiet_in_s,
                        o.next_open_s,
                        o.policy_filtered,
                        m.canaries,
                        b.loopback_url(s.port)
                    ]));
                    if let Some(h) = horizon {
                        forecasts.push(prediction(&forecast(&s, b)?, h))
                    }
                }
            }
        }
        let mut out = json!({
            "cols":["binding_id","collective_id","node_id","node_alias","target_id",
                "model","revision","state","residency","workload_kind","queue_depth",
                "start_s","tok_s","basis","quiet_in_s","next_open_s","policy_filtered",
                "canaries","url"],
            "rows":rows,"ttl_s":30
        });
        if horizon.is_some() {
            out["forecasts"] = json!(forecasts)
        }
        Ok(out)
    }
    pub fn endpoint_info(&self, id: &BindingId) -> Result<Value> {
        let Mapping { binding: b, remote } = self.mapping(id)?;
        let s = self.lock();
        let f = forecast(&s, &b)?;
        let mut v = json!(b);
        v["url"] = json!(b.loopback_url(s.port));
        v["remote_binding_id"] = json!(remote);
        v["target_label"] = json!(b.target_id);
        if remote.is_some() {
            let group = s.groups[&b.collective_id].lock();
            let offer = group.offers.get(&(b.node_id, b.target_id.clone()));
            if let Some(o) = offer {
                v["target_label"] = json!(o.target_label);
            }
            v["policy_filtered"] = json!(offer.is_some_and(|o| o.policy_filtered));
        } else {
            if let Some(t) = s.targets.get(&b.target_id) {
                v["target_label"] = json!(t.info.label);
                v["target_backend"] = json!(t.info.backend);
            }
            v["policy_filtered"] =
                json!(self.policy_filtered(&s.db.policy(&b.target_id)?.unwrap_or_default()));
        }
        v["forecasts"] = json!([prediction(&f, 3600), prediction(&f, 86400)]);
        Ok(v)
    }
    pub fn status(&self) -> Result<Value> {
        let node_alias = self.node_alias();
        let s = self.lock();
        let q = s.db.storage_quota()?;
        let groups: Vec<_> = s.groups.values().map(|c| c.summary()).collect();
        let peers: Vec<_> = s
            .groups
            .values()
            .map(|c| {
                let g = c.lock();
                let connected_peers: Vec<_> = g
                    .peers
                    .iter()
                    .filter(|(_, p)| p.auth.delegation.body.scope == DelegationScope::Worker)
                    .map(|(node_id, p)| {
                        let offers: Vec<_> = g
                            .offers
                            .iter()
                            .filter(|((nid, _), o)| nid == node_id && !o.is_expired_at(now()))
                            .map(|(_, o)| {
                                json!({
                                    "target_label": o.target_label,
                                    "available_vram_bytes": o.available_vram_bytes,
                                    "state": o.state,
                                    "model_count": o.models.len(),
                                })
                            })
                            .collect();
                        json!({
                            "node_alias": p.auth.delegation.body.node_alias,
                            "targets": offers,
                        })
                    })
                    .collect();
                json!({
                    "collective_id": c.id,
                    "endpoint_id": c.endpoint.id().to_string(),
                    "endpoint_addr": c.endpoint_addr(),
                    "listen_addresses": c.endpoint.bound_sockets(),
                    "pending_redemptions": g.confirmations.keys().cloned().collect::<Vec<_>>(),
                    "connected_peers": connected_peers,
                })
            })
            .collect();
        let runs: Vec<_> = s
            .targets
            .values()
            .filter_map(|t| {
                let run = t.run.as_ref()?;
                let b = &run.binding;
                let elapsed = run.start.elapsed().as_secs_f64();
                let speed = run.tokens as f64 / elapsed.max(0.001);
                let used = t.pool.total_bytes.saturating_sub(t.pool.available_bytes);
                Some(json!({
                    "model": b.model_id, "target_id": b.target_id, "requester": run.requester,
                    "collective": s.groups.get(&b.collective_id)?.lock().membership.name,
                    "binding_id": b.binding_id, "tok_s": speed, "tokens_out": run.tokens,
                    "elapsed_s": elapsed, "wait_slot": t.gate.waiting_count(),
                    "vram_used_bytes": used, "vram_total_bytes": t.info.vram_bytes,
                    "vram_reserve_bytes": t.info.reserve_bytes
                }))
            })
            .collect();
        let quiet = s.schedule.is_quiet_at_tz(Local::now());
        let eligible_any = s.targets.values().any(|t| t.eligible);
        let pause = s.schedule.manual_pause.as_ref();
        let standby_reason = if eligible_any {
            "ready"
        } else if pause.is_some() {
            "manual_pause"
        } else if quiet {
            "quiet_hours"
        } else if s
            .targets
            .values()
            .filter(|t| t.info.enabled)
            .all(|t| t.info.sharing_profile == SharingProfile::Manual)
        {
            "manual_off"
        } else if s.monitor.game_mode_active || s.monitor.fullscreen_app_active {
            "gaming"
        } else if !s.monitor.on_ac_power {
            "battery"
        } else {
            "active_use"
        };
        Ok(json!({
            "node_alias": node_alias,
            "manual_paused": pause.is_some(),
            "manual_pause_reason": pause.map(|p| &p.reason),
            "manual_pause_until_unix": pause.and_then(|p| p.until_unix),
            "quiet_now": quiet,
            "quiet_schedule_label": format_quiet_schedule(&s.schedule),
            "eligible_any": eligible_any,
            "standby_reason": standby_reason,
            "onboarding_completed": s.registry.onboarding_completed,
            "installed_count": s.registry.models.len(),
            "targets": s.targets.values().map(|t|&t.info).collect::<Vec<_>>(),
            "running": runs.first(), "active_runs": runs,
            "collectives": groups, "p2p": peers,
            "paused": !eligible_any,
            "quiet_hours": s.schedule, "quiet": if quiet{"Quiet Hours"}else{"Open"},
            "quiet_in_s": s.schedule.seconds_until_quiet_tz(Local::now()),
            "storage_quota_bytes": q.limit_bytes, "filtered": self.filtered(), "port": s.port
        }))
    }
    pub fn usage(&self) -> Result<Value> {
        let s = self.lock();
        let mut runs = s.db.personal_usage()?;
        runs.sort_by_key(|v| std::cmp::Reverse(v.ended_at_unix));
        let mut totals = [[[0f64; 3]; 2]; 3];
        let mut history = vec![];
        for c in s.groups.values() {
            let g = c.lock();
            let summary = g
                .store
                .reciprocity_summary(&g.membership.delegation.body.node_alias, now() - 7 * 86400)?;
            for (bucket, b) in
                totals
                    .iter_mut()
                    .zip([summary.confirmed, summary.pending, summary.disputed])
            {
                for (slot, v) in bucket.iter_mut().zip([b.contributed, b.consumed]) {
                    slot[0] += v.gpu_seconds;
                    slot[1] += v.tokens as f64;
                    slot[2] += v.requests as f64;
                }
            }
            if history.is_empty() {
                for id in s.targets.keys() {
                    history.extend(g.store.observations(c.node_id(), id, now() - 56 * 86400)?)
                }
            }
        }
        let forecast = AvailabilityForecast::new(Local::now(), s.schedule.clone(), &history);
        let percent = |slot: db::ForecastSlot| slot.probability.map(|p| (100. * p).round() as u8);
        let hours = forecast.build_7x24_heatmap().map(|row| row.map(percent));
        let mobile = forecast
            .build_7x12_mobile_heatmap()
            .map(|row| row.map(percent));
        let mut days = [[0.; 2]; 7];
        for r in &runs {
            if let Some(date) = chrono::DateTime::from_timestamp(r.ended_at_unix, 0) {
                let age = (Local::now().date_naive() - date.with_timezone(&Local).date_naive())
                    .num_days();
                if (0..7).contains(&age) {
                    days[6 - age as usize][usize::from(r.role == ReceiptRole::Consumer)] +=
                        r.compute_seconds / 3600.
                }
            }
        }
        runs.truncate(30);
        let balance = |i: usize| {
            let item = |v: [f64; 3]| json!({"gpu_seconds":v[0],"tokens":v[1] as u64,"requests":v[2] as u64});
            json!({"contributed":item(totals[i][0]),"consumed":item(totals[i][1])})
        };
        Ok(json!({
            "confirmed":[totals[0][0][0]/3600.,totals[0][1][0]/3600.],
            "pending":(totals[1][0][2]+totals[1][1][2]) as u64,
            "disputed":(totals[2][0][2]+totals[2][1][2]) as u64,
            "totals":{"confirmed":balance(0),"pending":balance(1),"disputed":balance(2)},
            "heatmap":hours,"hours":hours.map(|row|row.map(|v|v.unwrap_or_default())),
            "mobile":mobile,"days":days,"recent_runs":runs,
            "recent":runs.iter().map(|r|format!("{} · {:.2}s",r.model_id,r.compute_seconds)).collect::<Vec<_>>()
        }))
    }
    pub fn models(&self) -> Result<Value> {
        self.models_with_catalog(&rt::ModelCatalogManager::bundled())
    }
    pub(crate) fn models_with_catalog(&self, models: &[ModelDescriptor]) -> Result<Value> {
        let s = self.lock();
        let q = s.db.storage_quota()?;
        let mut requests = vec![];
        let mut claims = vec![];
        for c in s.groups.values() {
            let g = c.lock();
            for id in &g.membership.requests {
                if let Some(r) = g.store.model_request(id)?
                    && r.body.is_open_at(now())
                {
                    let (hosts, active) = models::coverage(&s, &g, &r.body)?;
                    let mut v = json!(r.body);
                    v["id"] = json!(id);
                    v["model"] = json!(r.body.candidates[0].name);
                    v["claims"] = json!(active.len());
                    v["desired"] = json!(r.body.desired_node_count);
                    let hosting = hosts.len();
                    v["hosting"] = json!(hosting);
                    v["already_claimed"] = json!(is_already_claimed(
                        hosting,
                        active.len(),
                        r.body.desired_node_count
                    ));
                    v["accepted"] = json!(
                        hosts.contains(&c.node_id())
                            || active.iter().any(|v| v.body.node_id == c.node_id())
                    );
                    requests.push(v);
                    claims.extend(active.into_iter().map(|v| v.body));
                }
            }
        }
        let mut policies = BTreeMap::new();
        for id in s.targets.keys() {
            policies.insert(id, s.db.policy(id)?.unwrap_or_default());
        }
        let catalog: Vec<_> = models
            .iter()
            .map(|m| model_with_fit(m, s.targets.values().map(|t| (&t.pool, &t.info))))
            .collect();
        Ok(
            json!({"used_bytes":q.installed_bytes,"reserved_bytes":q.reserved_bytes,"quota_bytes":q.limit_bytes,"installed":s.registry.models,"policies":policies,"models":catalog,"requests":requests,"claims":claims}),
        )
    }
}

fn model_with_fit<'a>(
    m: &ModelDescriptor,
    targets: impl Iterator<Item = (&'a PhysicalMemoryPool, &'a ComputeTarget)>,
) -> Value {
    let mut v = json!(m);
    let mut fit = "Won't Fit";
    for (pool, info) in targets {
        let a = evaluate_fit(m, pool, info, 1);
        if info.enabled {
            match a.tier {
                FitTier::GreatFit => fit = "Great Fit",
                FitTier::TightFit { .. } if fit != "Great Fit" => fit = "Tight Fit",
                _ => {}
            }
        }
        v["assessments"][info.id.as_str()] = json!(a)
    }
    v["fit"] = json!(fit);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hugging_face_fit_includes_disabled_targets() {
        let mut model = rt::ModelCatalogManager::bundled().remove(0);
        model.catalog_origin = ModelCatalogOrigin::HuggingFace;
        model.id = "org/model/file.gguf".into();
        let pool = PhysicalMemoryPool {
            pool_id: MemoryPoolId::new("ram"),
            total_bytes: 64 << 30,
            available_bytes: 60 << 30,
            is_unified: false,
            recommended_max_working_set_bytes: None,
        };
        let cpu = ComputeTarget {
            id: "cpu".into(),
            label: "CPU".into(),
            backend: ComputeBackend::Cpu,
            memory_pool_id: pool.pool_id.clone(),
            vram_bytes: pool.total_bytes,
            sharing_profile: SharingProfile::Auto,
            enabled: true,
            reserve_bytes: 1 << 30,
        };
        let disabled = ComputeTarget {
            id: "other".into(),
            enabled: false,
            ..cpu.clone()
        };
        let v = model_with_fit(&model, [(&pool, &cpu), (&pool, &disabled)].into_iter());
        assert_eq!(v["fit"], "Great Fit");
        for target in [cpu, disabled] {
            assert_eq!(
                v["assessments"][target.id.as_str()],
                json!(evaluate_fit(&model, &pool, &target, 1))
            );
        }
    }

    #[test]
    fn quiet_schedule_labels() {
        let mut schedule = QuietHoursSchedule::default();
        assert_eq!(format_quiet_schedule(&schedule), "Off");
        schedule.windows = (0..7)
            .map(|day_of_week| QuietWindow {
                day_of_week,
                start_minute: 23 * 60,
                end_minute: 7 * 60,
            })
            .collect();
        assert_eq!(format_quiet_schedule(&schedule), "23:00–07:00");
        schedule.windows[0].end_minute += 15;
        assert_eq!(format_quiet_schedule(&schedule), "Custom schedule");
    }
}
