use chrono::{TimeZone, Utc};
use popcorn_core::{AvailabilityState::*, *};
use popcorn_pqc::*;
use popcorn_store::*;
use rusqlite::Connection;
use tempfile::{TempDir, tempdir};

const ID: CollectiveId = CollectiveId([1; 32]);
const DAY: i64 = 86400;
fn key(n: u8) -> MlDsa65KeyPair {
    MlDsa65KeyPair::from_seed(&[n; 32])
}
fn target() -> ComputeTargetId {
    "gpu".into()
}
fn store(dir: &TempDir, id: CollectiveId) -> CollectiveStore {
    let mut s = CollectiveStore::open(dir, id, DEFAULT_COLLECTIVE_DB_BUDGET_BYTES).unwrap();
    s.set_local_writer(key(2).public.node_id(&id), 1);
    s
}
fn count(s: &CollectiveStore, table: &str) -> i64 {
    Connection::open(s.path())
        .unwrap()
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}
fn authority() -> (Roster, NodeDelegation) {
    let root = key(1);
    let member = root.public.member_id(&ID);
    let mut g = CollectiveGenesis::new(GenesisBody {
        collective_id: ID,
        admission_policy: AdmissionPolicy::AnyMember,
        founders: [(
            member,
            MemberRoot {
                generation: 1,
                public_key: root.public.clone(),
            },
        )]
        .into(),
    });
    g.vote(&root).unwrap();
    let roster = g.initial_roster().unwrap();
    let node = key(2);
    let d = NodeDelegation::sign(
        DelegationBody {
            issuer: roster.issuer(member).unwrap(),
            scope: DelegationScope::Worker,
            node_ml_dsa_pk: node.public.clone(),
            node_id: node.public.node_id(&ID),
            node_alias: "Billy".into(),
            lan_endpoint_id: [0; 32],
            wan_endpoint_id: None,
            serial: 7,
            stream_epoch: 1,
            issued_at_unix: 1,
            expires_at_unix: 89 * DAY,
            allowed_targets: vec![target()],
        },
        &root,
    )
    .unwrap();
    (roster, d)
}
fn flush(s: &mut CollectiveStore, now: i64) -> HistoryBatch {
    s.seal_pending_batch(&key(2), 7, 0, now).unwrap().unwrap()
}
#[test]
fn isolation_and_projection() {
    let dir = tempdir().unwrap();
    let other = CollectiveId([2; 32]);
    let mut stores = [store(&dir, ID), store(&dir, other)];
    assert_ne!(stores[0].path(), stores[1].path());
    record_local_target_state_across_collectives(&mut stores, Some(ID), &target(), Busy, 300)
        .unwrap();
    for (s, expected) in stores.iter_mut().zip([Busy, Paused]) {
        flush(s, 300);
        let writer = key(2).public.node_id(&s.collective_id());
        assert_eq!(
            s.observations(writer, &target(), 0).unwrap()[0].state,
            expected
        );
        assert_eq!(count(s, "verified_leaves"), 1);
    }
}
#[test]
fn restart_sync_forks_and_revocation() {
    let (r, d) = authority();
    let (a, b, c) = (tempdir().unwrap(), tempdir().unwrap(), tempdir().unwrap());
    let mut s = store(&a, ID);
    for (i, state) in [Offered, Busy, Offered].into_iter().enumerate() {
        assert_eq!(
            s.record_availability(&target(), state, 300 + i as i64 * 300)
                .unwrap(),
            i as u64 + 1
        )
    }
    drop(s);
    let mut s = store(&a, ID);
    assert!(!s.batch_due(3899).unwrap());
    assert!(s.batch_due(3900).unwrap());
    let first = flush(&mut s, 3900);
    first
        .batch
        .verify_leaves(&key(2).public, &first.leaves)
        .unwrap();
    assert_eq!(
        first.batch.body.merkle_root,
        merkle_root_sha384(&first.leaves)
    );
    s.record_availability(&target(), Quiet, 4000).unwrap();
    let next = flush(&mut s, 4000);
    assert_eq!(
        next.batch.body.prev_seal_digest,
        Some(first.batch.seal_digest().unwrap())
    );
    let mut replica = store(&b, ID);
    assert!(
        replica
            .ingest_signed_batch(&first.batch, &first.leaves, &r, &[])
            .is_err()
    );
    replica.register_delegation(&d, &r).unwrap();
    let heads = s.writer_head_vectors().unwrap();
    assert_eq!(
        replica.missing_ranges_against(&heads).unwrap()[0].through_seq,
        4
    );
    let mut bad = first.clone();
    bad.leaves.swap(0, 1);
    assert!(
        replica
            .ingest_signed_batch(&bad.batch, &bad.leaves, &r, &[])
            .is_err()
    );
    bad.batch.body.merkle_root = merkle_root_sha384(&bad.leaves);
    bad.batch = SignedHistoryBatch::sign(bad.batch.body, &key(2)).unwrap();
    assert!(
        replica
            .ingest_signed_batch(&bad.batch, &bad.leaves, &r, &[])
            .is_err()
    );
    bad = first.clone();
    bad.batch.signature.0[0] ^= 1;
    assert!(
        replica
            .ingest_signed_batch(&bad.batch, &bad.leaves, &r, &[])
            .is_err()
    );
    assert!(matches!(
        replica.ingest_signed_batch(&next.batch, &next.leaves, &r, &[]),
        Err(StoreError::Gap)
    ));
    let rev = NodeDelegationRevocation::sign(
        RevocationBody {
            issuer: d.body.issuer.clone(),
            serial: 7,
            node_id: d.body.node_id,
            effective_revision: 0,
            accepted_through_seq: Some(3),
        },
        &key(1),
    )
    .unwrap();
    assert!(
        replica
            .ingest_signed_batch(&next.batch, &next.leaves, &r, &[rev])
            .is_err()
    );
    for x in s.export_batches_after(d.body.node_id, 1, 0).unwrap() {
        assert_eq!(
            replica
                .ingest_signed_batch(&x.batch, &x.leaves, &r, &[])
                .unwrap(),
            IngestOutcome::Applied
        )
    }
    assert_eq!(
        replica
            .ingest_signed_batch(&first.batch, &first.leaves, &r, &[])
            .unwrap(),
        IngestOutcome::Duplicate
    );
    let mut fork = store(&c, ID);
    fork.record_availability(&target(), Unknown, 5000).unwrap();
    let alt = flush(&mut fork, 5000);
    assert_eq!(
        replica
            .ingest_signed_batch(&alt.batch, &alt.leaves, &r, &[])
            .unwrap(),
        IngestOutcome::Quarantined
    );
    assert_eq!(count(&replica, "quarantined_forks"), 1);
    assert_eq!(replica.writer_head_vectors().unwrap(), heads);
    assert_eq!(
        replica
            .observations(d.body.node_id, &target(), 0)
            .unwrap()
            .iter()
            .map(|o| o.state)
            .collect::<Vec<_>>(),
        [Offered, Busy, Offered, Quiet]
    );
}
fn receipt(id: &str) -> UsageReceipt {
    UsageReceipt {
        request_id: id.into(),
        collective_id: ID,
        role: ReceiptRole::Provider,
        provider_alias: "Billy".into(),
        consumer_alias: "Dave".into(),
        target_id: target(),
        model_id: "tiny".into(),
        model_revision: "r1".into(),
        workload_kind: WorkloadKind::ChatCompletions,
        started_at_unix: 1,
        ended_at_unix: 101,
        compute_seconds: 100.,
        input_tokens: Some(10),
        output_tokens: Some(90),
        token_basis: TokenCountBasis::Measured,
        request_count: 1,
        outcome: UsageOutcome::Completed,
    }
}
#[test]
fn accounting_and_schema() {
    let dir = tempdir().unwrap();
    let mut s = store(&dir, ID);
    for id in ["ok", "pending", "bad"] {
        s.record_usage_receipt_leaf(&receipt(id), false).unwrap();
    }
    assert_eq!(
        s.record_usage_receipt_leaf(&receipt("excluded"), true)
            .unwrap(),
        None
    );
    let mut own = receipt("own");
    own.provider_alias = own.consumer_alias.clone();
    assert_eq!(s.record_usage_receipt_leaf(&own, false).unwrap(), None);
    flush(&mut s, 200);
    let k = key(3);
    s.set_local_writer(k.public.node_id(&ID), 1);
    for (id, secs) in [("ok", 95.), ("bad", 80.)] {
        let mut r = receipt(id);
        r.role = ReceiptRole::Consumer;
        r.compute_seconds = secs;
        s.record_usage_receipt_leaf(&r, false).unwrap();
    }
    assert_eq!(
        s.reciprocity_summary("Billy", 0)
            .unwrap()
            .pending
            .contributed
            .requests,
        3
    );
    s.seal_pending_batch(&k, 8, 0, 300).unwrap();
    let totals = s.reciprocity_summary("Billy", 0).unwrap();
    assert_eq!(
        totals.confirmed.contributed,
        UsageTotals {
            gpu_seconds: 100.,
            tokens: 100,
            requests: 1
        }
    );
    assert_eq!(totals.pending.contributed.requests, 1);
    assert_eq!(totals.disputed.contributed.requests, 1);
    assert_eq!(
        s.reciprocity_summary("Dave", 0)
            .unwrap()
            .confirmed
            .consumed
            .gpu_seconds,
        95.
    );
    let db = Connection::open(s.path()).unwrap();
    let n:i64=db.query_row("SELECT count(*) FROM sqlite_schema s JOIN pragma_table_info(s.name) p WHERE s.type='table' AND (p.name LIKE '%prompt%' OR p.name LIKE '%completion%' OR p.name LIKE '%output%')",[],|r|r.get(0)).unwrap();
    assert_eq!(n, 0);
}
#[test]
fn retention_and_budget() {
    let dir = tempdir().unwrap();
    let mut s = store(&dir, ID);
    let (r, d) = authority();
    s.register_delegation(&d, &r).unwrap();
    for day in [1, 309, 369, 399] {
        s.record_availability(&target(), Offered, day * DAY)
            .unwrap();
        flush(&mut s, day * DAY);
    }
    for _ in 0..2 {
        let report = s.run_compaction(400 * DAY).unwrap();
        assert_eq!(report.oldest_sample_unix, Some(309 * DAY));
        assert!(!report.truncated);
        for table in [
            "verified_leaves",
            "hourly_availability_summaries",
            "daily_totals",
        ] {
            assert_eq!(count(&s, table), 1)
        }
    }
    // Reopen a populated database with a much smaller allocation.
    for i in 0..18 {
        s.record_availability(
            &ComputeTargetId::new("t".repeat(50000)),
            Offered,
            399 * DAY + i,
        )
        .unwrap();
        flush(&mut s, 400 * DAY);
    }
    drop(s);
    let mut s = CollectiveStore::open(&dir, ID, 1024 * 1024).unwrap();
    let report = s.run_compaction(400 * DAY).unwrap();
    assert!(report.truncated && report.db_bytes <= report.budget_bytes);
    assert_eq!(count(&s, "delegations"), 1);
    assert_eq!(s.writer_head_vectors().unwrap()[0].last_seq, 22);
}
#[test]
fn invite_single_use() {
    let dir = tempdir().unwrap();
    let mut s = store(&dir, ID);
    let (r, d) = authority();
    let t = SignedInviteTicket::sign(
        InviteTicket::new(d.body.issuer, d.body.node_id, [1; 32], &[2; 32], 10).unwrap(),
        &key(1),
    )
    .unwrap();
    let n = &t.body.nonce;
    s.issue_invite(&t, &r, 10).unwrap();
    let m = MemberId([5; 48]);
    s.claim_invite(n, m, 11).unwrap();
    assert!(s.claim_invite(n, MemberId([6; 48]), 11).is_err());
    for _ in 0..2 {
        s.redeem_invite(n, m, 12, "Billy invited Dave").unwrap()
    }
    assert!(!s.cancel_invite(n).unwrap());
    assert_eq!(count(&s, "audit_log"), 1)
}
fn model_request(i: u8) -> SignedModelRequest {
    let k = key(1);
    SignedModelRequest::sign(
        ModelRequest {
            request_id: RequestId::new(format!("r{i}")),
            collective_id: ID,
            requester_member_id: k.public.member_id(&ID),
            desired_node_count: 2,
            ttl_seconds: 86400,
            created_at_unix: 1,
            expires_at_unix: 86401,
            status: ModelRequestStatus::Open,
            note: None,
            candidates: vec![ModelDescriptor {
                id: "tiny".into(),
                name: "tiny".into(),
                family: "qwen".into(),
                quantization: "Q4_K_M".into(),
                revision: "r1".into(),
                sha256: "a".repeat(64),
                size_bytes: 1024 * 1024 * 1024,
                workload_kind: WorkloadKind::ChatCompletions,
                recommended_context: 8192,
                min_context: 4096,
                n_layers: 32,
                n_kv_heads: 8,
                head_dim: 128,
                supports_vision: false,
                supports_tools: true,
                tags: vec![],
                source_urls: vec!["https://example.invalid/model.gguf".into()],
                catalog_origin: ModelCatalogOrigin::HuggingFace,
            }],
        },
        &k,
    )
    .unwrap()
}
#[test]
fn requests_claims_and_alerts() {
    let dir = tempdir().unwrap();
    let mut s = store(&dir, ID);
    let (r, d) = authority();
    for i in 0..5 {
        s.save_model_request(&model_request(i), &r, 10).unwrap()
    }
    assert!(matches!(
        s.save_model_request(&model_request(5), &r, 10),
        Err(StoreError::RequestLimit)
    ));
    let id = RequestId::from("r1");
    let c = SignedFulfillmentClaim::sign(
        FulfillmentClaim {
            request_id: id.clone(),
            collective_id: ID,
            node_id: d.body.node_id,
            claimed_sha256: "a".repeat(64),
            issued_at_unix: 20,
            expires_at_unix: 1820,
        },
        &key(2),
    )
    .unwrap();
    s.save_claim(&c, &d, &r, &[], 21).unwrap();
    assert!(!s.already_claimed(&id, 0, 21).unwrap());
    assert!(s.already_claimed(&id, 1, 1819).unwrap());
    assert!(!s.already_claimed(&id, 1, 1820).unwrap());
    assert_eq!(count(&s, "claims"), 0);
    let now = Utc.with_ymd_and_hms(2026, 1, 5, 12, 0, 0).unwrap();
    let m = d.body.issuer.issuer_member_id;
    assert!(
        !s.try_notification(m, now, &QuietHoursSchedule::all_quiet_fail_closed())
            .unwrap()
    );
    let schedule = QuietHoursSchedule {
        windows: vec![],
        manual_pause: None,
    };
    for i in 0..4 {
        assert_eq!(s.try_notification(m, now, &schedule).unwrap(), i < 3)
    }
    let tomorrow = now + chrono::Duration::days(1);
    assert!(s.try_notification(m, tomorrow, &schedule).unwrap());
    s.mute_member_requests(m).unwrap();
    assert!(s.is_member_muted(m).unwrap());
    assert!(!s.try_notification(m, tomorrow, &schedule).unwrap());
}
#[test]
fn private_registry_and_quota() {
    let dir = tempdir().unwrap();
    let mut n = NodeState::open(&dir).unwrap();
    let b = EndpointBinding {
        binding_id: BindingId::generate(),
        collective_id: ID,
        node_id: NodeId([2; 48]),
        node_alias: "Billy".into(),
        target_id: target(),
        model_id: "tiny".into(),
        model_revision: "r1".into(),
        model_sha256: "a".repeat(64),
        workload_kind: WorkloadKind::ChatCompletions,
        canaries: CapabilityCanaryResult {
            chat: true,
            stream: true,
            tools: false,
            json_schema: false,
            vision: false,
            embeddings: false,
            image_generation: false,
            audio_transcription: false,
            max_context_tokens: 4096,
            verified_at_unix: 1,
        },
        created_at_unix: 2,
        superseded_at_unix: None,
    };
    n.register_binding(&b).unwrap();
    assert_eq!(n.resolve_binding(&b.binding_id).unwrap().as_ref(), Some(&b));
    n.supersede_binding(&b.binding_id, 3).unwrap();
    n.set_storage_quota(100).unwrap();
    n.reserve("hash", 80).unwrap();
    assert!(matches!(n.reserve("other", 21), Err(StoreError::Quota)));
    let model = InstalledModel {
        model_id: "tiny".into(),
        requested_by: "Dave".into(),
        collective: "Friends".into(),
        installed_at_unix: 1,
        last_used_unix: None,
    };
    n.finish_install("hash", &target(), &model).unwrap();
    drop(n);
    let n = NodeState::open(&dir).unwrap();
    assert!(n.register_binding(&b).is_err());
    assert!(matches!(
        n.resolve_binding(&b.binding_id),
        Err(StoreError::Gone)
    ));
    assert_eq!(
        n.binding(&b.binding_id)
            .unwrap()
            .unwrap()
            .superseded_at_unix,
        Some(3)
    );
    assert_eq!(n.storage_quota().unwrap().installed_bytes, 80);
    assert_eq!(
        n.policy(&target()).unwrap().unwrap().pinned_installed,
        ["tiny"]
    );
    assert!(
        n.installed_model("hash")
            .unwrap()
            .unwrap()
            .unused_for_30d(31 * DAY)
    );
    assert!(dir.path().join("node.sqlite").exists());
    assert!(!dir.path().join("collectives").exists());
}

#[test]
fn staging_limits_and_atomic_recovery() {
    let dir = tempdir().unwrap();
    let mut s = store(&dir, ID);
    for i in 0..256 {
        s.record_availability(&target(), Busy, i).unwrap();
    }
    assert!(s.batch_due(256).unwrap());
    assert!(matches!(
        s.record_availability(&target(), Busy, 256),
        Err(StoreError::SealRequired)
    ));
    assert!(s.seal_pending_batch(&key(3), 7, 0, 256).is_err());
    assert_eq!(flush(&mut s, 256).leaves.len(), 256);
    s.record_availability(&target(), Paused, 300).unwrap();
    assert!(matches!(
        s.record_availability(&target(), Busy, 3900),
        Err(StoreError::SealRequired)
    ));
    assert_eq!(flush(&mut s, 3900).batch.body.first_seq, 257);
    let big = ComputeTargetId::new("t".repeat(33000));
    s.record_availability(&big, Busy, 4000).unwrap();
    assert!(matches!(
        s.record_availability(&big, Busy, 4001),
        Err(StoreError::SealRequired)
    ));
    flush(&mut s, 4001);
    let mut r = receipt("duplicate");
    r.ended_at_unix = 4100;
    s.record_usage_receipt_leaf(&r, false).unwrap();
    assert!(s.record_usage_receipt_leaf(&r, false).is_err());
    assert_eq!(flush(&mut s, 4100).leaves.len(), 1);
    assert!(s.record_usage_receipt_leaf(&r, false).is_err());
}

#[test]
fn unknown_and_repeated_observations_do_not_add_weeks() {
    let tz = chrono::FixedOffset::west_opt(6 * 3600).unwrap();
    let now = tz.with_ymd_and_hms(2026, 1, 4, 23, 30, 0).unwrap();
    let observations = [
        (0, Offered),
        (300, Busy),
        (7 * DAY, Unknown),
        (56 * DAY, Busy),
    ]
    .map(|(age, state)| Observation {
        at_unix: now.timestamp() - age,
        state,
        samples: 1,
    });
    let schedule = QuietHoursSchedule {
        windows: vec![QuietWindow {
            day_of_week: 0,
            start_minute: 0,
            end_minute: 60,
        }],
        manual_pause: None,
    };
    let f = AvailabilityForecast::new(now, schedule, &observations);
    assert_eq!(f.build_7x24_heatmap()[6][23].observed_weeks, 1);
    assert_eq!(f.forecast_for_horizon(0).probability, None);
    assert_eq!(f.forecast_for_horizon(3600).probability, Some(0.));
}

#[test]
fn transitions_are_ordered_but_do_not_inflate_coverage() {
    let dir = tempdir().unwrap();
    let mut s = store(&dir, ID);
    let w = key(2).public.node_id(&ID);
    s.record_availability(&target(), Paused, 300).unwrap();
    let events = [(302, Offered), (303, Busy), (304, Offered)];
    for (at, state) in events {
        s.record_transition(&target(), state, at).unwrap();
    }
    flush(&mut s, 600);
    assert_eq!(s.transitions(w, &target(), 0).unwrap(), events);
    for now in [DAY, 31 * DAY] {
        s.run_compaction(now).unwrap();
        let samples = s.observations(w, &target(), 0).unwrap();
        assert_eq!(samples.len(), 1);
        assert_eq!(samples[0].samples, 1);
        assert_eq!(samples[0].state, Paused);
    }
}

#[test]
fn node_settings_and_personal_usage_survive_restart() {
    let dir = tempdir().unwrap();
    let n = NodeState::open(&dir).unwrap();
    let policy = TargetModelPolicy {
        allowed: vec!["tiny".into()],
        blocked: vec!["big".into()],
        collective_overrides: [(
            ID,
            CollectivePolicyOverride {
                resource_caps: Some(ResourceCaps {
                    max_tokens: Some(128),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )]
        .into(),
        ..Default::default()
    };
    let priority = PriorityTierConfig {
        ranked_collectives: vec![ID],
        member_overrides: [(MemberId([2; 48]), 4)].into(),
        own_workloads_preempt_guests: true,
    };
    let quiet = QuietHoursSchedule::all_quiet_fail_closed();
    n.set_policy(&target(), &policy).unwrap();
    n.set_priority(&priority).unwrap();
    n.set_quiet_hours(&quiet).unwrap();
    let mut own = receipt("personal");
    own.provider_alias = own.consumer_alias.clone();
    n.record_personal_usage(&own).unwrap();
    drop(n);
    let n = NodeState::open(&dir).unwrap();
    assert_eq!(n.policy(&target()).unwrap(), Some(policy));
    assert_eq!(n.priority().unwrap(), Some(priority));
    assert_eq!(n.quiet_hours().unwrap(), Some(quiet));
    assert_eq!(n.personal_usage().unwrap(), [own]);
    assert_eq!(count(&store(&dir, ID), "verified_leaves"), 0);
}
