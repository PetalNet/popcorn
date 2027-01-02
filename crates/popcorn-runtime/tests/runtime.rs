use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use popcorn_core::{
    AvailabilityOffer, AvailabilityState, CollectiveId, ComputeBackend, ComputeTarget,
    ModelCatalogOrigin, ModelDescriptor, NodeId, PhysicalMemoryPool, PopcornErrorCode as Code,
    QuietHoursSchedule, SharingProfile, SpeedBasis, TargetModelPolicy, WorkloadKind::*,
};
use popcorn_runtime::*;
use serde_json::{Value, json};
use std::{fs, sync::Arc, time::Duration};
use tokio::time::{sleep, timeout};

fn idle(t: i64, n: u64) -> ActivitySnapshot {
    MockActivityMonitor(ActivitySnapshot {
        idle_seconds: n,
        on_ac_power: true,
        observed_at_unix: t,
        ..Default::default()
    })
    .snapshot()
}
#[test]
fn eligibility() {
    for (kind, grace) in [(ChatCompletions, 15), (ImageGeneration, 45)] {
        let mut e = EligibilityEvaluator::default();
        assert!(e.is_paused());
        assert!(!e.evaluate(&idle(0, 500), 10, kind).eligible);
        assert!(!e.evaluate(&idle(11, 299), 11, kind).eligible);
        assert!(e.evaluate(&idle(12, 300), 12, kind).eligible);
        let bump = e.evaluate(&idle(13, 0), 13, kind);
        assert!(!bump.eligible);
        assert_eq!(bump.urgency, PreemptionUrgency::None);
        assert!(e.evaluate(&idle(16, 3), 16, kind).eligible);
        assert!(e.evaluate(&idle(17, 4), 17, kind).eligible);
        assert!(!e.evaluate(&idle(20, 0), 20, kind).eligible);
        assert_eq!(
            e.evaluate(&idle(23, 0), 23, kind).urgency,
            PreemptionUrgency::GentleWake { grace_secs: grace }
        );
        e.idle_threshold_secs = 1;
        assert!(!e.evaluate(&idle(142, 119), 142, kind).eligible);
        assert!(e.evaluate(&idle(143, 120), 143, kind).eligible);
    }
}
#[test]
fn overrides() {
    for i in 0..6 {
        let mut e = EligibilityEvaluator::default();
        let mut s = idle(100, 360);
        assert!(e.evaluate(&s, 100, ChatCompletions).eligible);
        match i {
            0 => s.on_ac_power = false,
            1 => s.thermal_veto = true,
            2 => s.fullscreen_app_active = true,
            3 => s.game_mode_active = true,
            4 => s.watchlist_hit = Some("Blender".into()),
            _ => e.stop_now = true,
        }
        assert!(matches!(
            e.evaluate(&s, 100, ImageGeneration).urgency,
            PreemptionUrgency::ImmediateHardReap { .. }
        ));
    }
    for profile in [SharingProfile::Dedicated, SharingProfile::Manual] {
        let mut e = EligibilityEvaluator::new(profile);
        let s = idle(1, 0);
        assert_eq!(
            e.evaluate(&s, 1, Embeddings).eligible,
            profile == SharingProfile::Dedicated
        );
        e.manual_enabled = true;
        assert!(e.evaluate(&s, 1, Embeddings).eligible);
        e.schedule = QuietHoursSchedule {
            manual_pause: None,
            ..QuietHoursSchedule::all_quiet_fail_closed()
        };
        assert_eq!(
            e.evaluate(&s, 1, Embeddings).urgency,
            PreemptionUrgency::ImmediateHardReap {
                reason: "quiet_hours"
            }
        );
    }
}

#[test]
fn catalog_import() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("test-Q8_0.gguf");
    fs::write(&f, b"GGUF\x03\0\0\0example").unwrap();
    let m = ModelCatalogManager::import_gguf(&f).unwrap();
    assert_eq!(m.size_bytes, 15);
    assert_eq!(m.sha256, popcorn_core::sha256_hex(&fs::read(&f).unwrap()));
    assert_eq!(m.tags.last().unwrap(), "gguf-v3");
    fs::write(&f, b"otherxxx").unwrap();
    assert!(ModelCatalogManager::import_gguf(&f).is_err());
    let catalog = ModelCatalogManager::bundled();
    assert_eq!(catalog.len(), 8);
    let origin = ModelCatalogOrigin::CollectiveCatalog("home".into());
    let loaded =
        ModelCatalogManager::load_json(&serde_json::to_vec(&catalog).unwrap(), origin.clone())
            .unwrap();
    assert!(
        loaded
            .iter()
            .all(|m| m.catalog_origin == origin && m.sha256.len() == 64)
    );
}
async fn serve(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    url
}
#[tokio::test]
async fn reservation_and_download() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let pins = TargetModelPolicy {
        pinned_installed: vec!["keep".into()],
        ..Default::default()
    };
    fs::write(p.join(&pins.pinned_installed[0]), b"pinned").unwrap();
    fs::write(p.join("runtime"), b"abc").unwrap();
    fs::write(p.join("model.part"), b"ab").unwrap();
    let manager = ModelStorageManager::new(p, 15).unwrap();
    let r = manager.reserve(4).unwrap();
    assert!(matches!(
        manager.reserve(1),
        Err(RuntimeError::QuotaExceeded)
    ));
    drop(r);
    let url = serve(Router::new().route(
        "/",
        get(|h: HeaderMap| async move {
            assert_eq!(h["range"], "bytes=2-");
            (
                StatusCode::PARTIAL_CONTENT,
                [("Content-Range", "bytes 2-5/6")],
                "cdef",
            )
        }),
    ))
    .await;
    let hash = popcorn_core::sha256_hex(b"abcdef");
    let result = manager
        .download_verified(&url, "model", 6, &hash)
        .await
        .unwrap();
    assert_eq!(fs::read(result).unwrap(), b"abcdef");
    assert!(!p.join("model.part").exists());
    assert!(
        manager
            .download_verified(&url, "keep", 6, &hash)
            .await
            .is_err()
    );
    assert_eq!(fs::read(p.join("keep")).unwrap(), b"pinned");
    assert!(manager.reserve(1).is_err());
}
#[tokio::test]
async fn mismatch_removes_partial() {
    let dir = tempfile::tempdir().unwrap();
    let manager = ModelStorageManager::new(dir.path(), 5).unwrap();
    let url = serve(Router::new().route("/", get(|| async { "wrong" }))).await;
    let hash = popcorn_core::sha256_hex(b"right");
    assert!(matches!(
        manager.download_verified(&url, "model", 5, &hash).await,
        Err(RuntimeError::HashMismatch)
    ));
    assert!(!dir.path().join("model.part").exists());
    assert!(!dir.path().join("model").exists());
    assert!(manager.reserve(5).is_ok());
}

#[tokio::test]
async fn policy() {
    let mut offer = AvailabilityOffer {
        collective_id: CollectiveId([0; 32]),
        node_alias: "test".into(),
        node_id: NodeId([0; 48]),
        target_id: "gpu".into(),
        target_label: "GPU".into(),
        available_vram_bytes: 0,
        workload_kind: ChatCompletions,
        state: AvailabilityState::Offered,
        models: vec![],
        queue_depth: 0,
        max_queue: 1,
        start_s: None,
        tok_s: None,
        basis: SpeedBasis::Unknown,
        quiet_in_s: None,
        next_open_s: None,
        policy_filtered: false,
        issued_at_unix: 0,
        expires_at_unix: 90,
        seq: 1,
    };
    DisabledClassifier.apply_to_offer(&mut offer);
    assert!(!offer.policy_filtered);
    let classifier = KeywordRuleClassifier {
        rules: vec![("secret".into(), "sensitive".into())],
    };
    offer.workload_kind = ImageGeneration;
    classifier.apply_to_offer(&mut offer);
    assert!(!offer.policy_filtered);
    offer.workload_kind = ChatCompletions;
    classifier.apply_to_offer(&mut offer);
    assert!(offer.policy_filtered);
    let err = classifier.enforce("SECRET").await.unwrap_err();
    assert_eq!(err.code(), Some(Code::PolicyRejected));
    assert_eq!(format!("{err:?}"), "policy_rejected");
    assert!(LocalHttpClassifier::new("http://example.com").is_err());
    let url =
        serve(Router::new().route("/", post(|| async { Json(json!({"verdict":"allow"})) }))).await;
    assert!(
        LocalHttpClassifier::new(&url)
            .unwrap()
            .enforce("test")
            .await
            .is_ok()
    );
}

async fn chat(Json(body): Json<Value>) -> axum::response::Response {
    use axum::response::IntoResponse;
    if body["stream"] == true {
        let text = "data: {\"choices\":[{\"delta\":{\"content\":\"Hi\"}}]}\r\n\r\n";
        let delay = if body["wait"] == true {
            5000
        } else {
            body["delay"].as_u64().unwrap_or(5)
        };
        let data = futures::stream::unfold(0, move |i| async move {
            if i == 1 {
                sleep(Duration::from_millis(delay)).await
            }
            let frame = match i {
                0 => text,
                1 => "data: {\"choices\":[{\"delta\":{\"content\":\"!\"}}]}\n\ndata: [DONE]\n\n",
                _ => return None,
            };
            Some((Ok::<_, std::io::Error>(frame), i + 1))
        });
        return (
            [("content-type", "text/event-stream")],
            axum::body::Body::from_stream(data),
        )
            .into_response();
    }
    let message = if body.get("tools").is_some() {
        json!({"tool_calls":[{"function":{"name":"ping","arguments":"{}"}}]})
    } else if body.get("response_format").is_some() {
        json!({"content":"{\"ok\":true}"})
    } else {
        json!({"content":"OK"})
    };
    Json(json!({"choices":[{"message":message}]})).into_response()
}

// Spawn this test executable as the real HTTP worker, passing its port via
// the harness's unused skip filter. No interpreter or installed models needed.
#[tokio::test]
async fn helper_server() {
    let Some(port) = std::env::args()
        .skip_while(|a| a != "--skip")
        .nth(1)
        .and_then(|v| v.parse::<u16>().ok())
    else {
        return;
    };
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_none());
    let router = Router::new()
        .route("/health", get(|| async { Json(json!({"status":"ok"})) }))
        .route(
            "/props",
            get(|| async { Json(json!({"default_generation_settings":{"n_ctx":4096}})) }),
        )
        .route(ChatCompletions.openai_subpath(), post(chat))
        .route(
            Embeddings.openai_subpath(),
            post(|| async { Json(json!({"data":[{"embedding":[1.0]}]})) }),
        )
        .route(
            ImageGeneration.openai_subpath(),
            post(|Json(body):Json<Value>| async move {
                assert_eq!(body["response_format"],"b64_json");
                Json(json!({"data":[{"b64_json":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC"}]}))
            }),
        )
        .route(
            AudioTranscription.openai_subpath(),
            post(|data: axum::body::Bytes| async move {
                assert!(data.windows(4).any(|b| b == b"RIFF"));
                Json(json!({"text":"ok"}))
            }),
        );
    axum::serve(
        tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .unwrap(),
        router,
    )
    .await
    .unwrap()
}
fn config(kind: popcorn_core::WorkloadKind) -> WorkerConfig {
    let mut c = WorkerConfig::new(kind, "model");
    c.device = Some("CUDA0".into());
    c.binary = Some(std::env::current_exe().unwrap());
    c.command_args = Some(
        ["--exact", "helper_server", "--skip", "{port}"]
            .map(String::from)
            .to_vec(),
    );
    c.cold_timeout = Duration::from_secs(5);
    c
}
#[tokio::test]
async fn canaries_proxy_and_unload() {
    for kind in [
        ChatCompletions,
        Embeddings,
        ImageGeneration,
        AudioTranscription,
    ] {
        let mut c = config(kind);
        c.warm_idle = Duration::from_millis(100);
        let w = admitting(c);
        let caps = w.start().await.unwrap();
        match kind {
            ChatCompletions => {
                assert!(caps.chat && caps.stream && caps.tools && caps.json_schema);
                assert_eq!(caps.max_context_tokens, 4096);
                assert_eq!(w.micro_benchmark().await.unwrap().basis, SpeedBasis::Bench);
                assert_eq!(
                    w.execute_chat_stream(json!({}), |_| Ok(())).await.unwrap(),
                    "Hi!"
                );
                assert_eq!(w.speed().basis, SpeedBasis::Recent);
                assert!(w.speed().tok_s.unwrap() > 0.);
            }
            Embeddings => {
                assert!(caps.embeddings);
                w.execute_embeddings(json!({"input":"ok"})).await.unwrap();
            }
            ImageGeneration => {
                assert!(caps.image_generation);
                w.execute_image_generation(json!({"prompt":"ok","response_format":"url"}))
                    .await
                    .unwrap();
            }
            AudioTranscription => {
                assert!(caps.audio_transcription);
                w.execute_audio_transcription(b"RIFF").await.unwrap();
            }
        }
        timeout(Duration::from_secs(2), async {
            while w.pid().is_some() {
                sleep(Duration::from_millis(10)).await
            }
        })
        .await
        .unwrap();
        assert!(w.capabilities().is_none());
    }
}
#[tokio::test]
async fn interrupt_partial_and_drop() {
    let w = admitting(config(ChatCompletions));
    for abort in [true, false] {
        let worker = w.clone();
        let signal = Arc::new(tokio::sync::Notify::new());
        let notify = signal.clone();
        let task = tokio::spawn(async move {
            worker
                .execute_chat_stream(json!({"wait":true}), move |_| {
                    notify.notify_one();
                    Ok(())
                })
                .await
        });
        timeout(Duration::from_secs(4), signal.notified())
            .await
            .unwrap();
        if abort {
            task.abort();
            assert!(task.await.unwrap_err().is_cancelled());
            assert!(w.pid().is_none());
            continue;
        }
        w.preempt_immediate("stop_now").await;
        let err = task.await.unwrap().unwrap_err();
        assert!(!format!("{err:?}").contains("Hi"));
        let RuntimeError::Interrupted(p) = err else {
            panic!()
        };
        assert_eq!(p.reason, Code::NodePreempted);
        assert_eq!(p.partial_text.as_deref(), Some("Hi"));
        assert!(w.pid().is_none());
    }
}
#[cfg(unix)]
#[tokio::test]
async fn startup_reap_tree() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("pid");
    let mut c = config(ChatCompletions);
    c.binary = Some("/bin/sh".into());
    c.command_args = Some(vec![
        "-c".into(),
        "trap '' TERM; sleep 30 & echo $! > \"$1\"; wait".into(),
        "sh".into(),
        marker.to_string_lossy().into_owned(),
    ]);
    let w = admitting(c);
    let copy = w.clone();
    let load = tokio::spawn(async move { copy.start().await });
    let child = timeout(Duration::from_secs(2), async {
        loop {
            if let Ok(pid) = fs::read_to_string(&marker)
                && !pid.trim().is_empty()
            {
                break pid.trim().to_owned();
            }
            sleep(Duration::from_millis(10)).await
        }
    })
    .await
    .unwrap();
    let parent = w.pid().unwrap().to_string();
    let generation = w.load_gen();
    w.hard_reap();
    assert!(w.load_gen() > generation);
    assert_eq!(
        load.await.unwrap().unwrap_err().code(),
        Some(Code::NodePreempted)
    );
    assert!(w.capabilities().is_none());
    for pid in [parent, child] {
        timeout(Duration::from_secs(2), async {
            loop {
                let status = std::process::Command::new("ps")
                    .args(["-p", &pid, "-o", "stat="])
                    .output()
                    .unwrap();
                if !status.status.success() || status.stdout.starts_with(b"Z") {
                    break;
                }
                sleep(Duration::from_millis(20)).await
            }
        })
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn drain_rejects_new_work() {
    let w = admitting(config(ChatCompletions));
    let copy = w.clone();
    let signal = Arc::new(tokio::sync::Notify::new());
    let first = signal.clone();
    let task = tokio::spawn(async move {
        copy.execute_chat_stream(json!({"delay":150}), move |_| {
            first.notify_one();
            Ok(())
        })
        .await
    });
    timeout(Duration::from_secs(4), signal.notified())
        .await
        .unwrap();
    let copy = w.clone();
    let drain = tokio::spawn(async move { copy.preempt_gentle(15).await });
    tokio::task::yield_now().await;
    assert_eq!(
        w.start().await.unwrap_err().code(),
        Some(Code::NodePreempted)
    );
    assert_eq!(task.await.unwrap().unwrap(), "Hi!");
    drain.await.unwrap();
    assert!(w.pid().is_none());
}

#[tokio::test]
async fn stream_policy_checks_both_directions() {
    let mut c = config(ChatCompletions);
    c.classifier = Arc::new(KeywordRuleClassifier {
        rules: vec![
            ("Hi!".into(), "output".into()),
            ("deny".into(), "input".into()),
        ],
    });
    let w = admitting(c);
    for (body, expected) in [
        (json!({"messages":[{"content":"deny"}]}), 0),
        (json!({}), 1),
    ] {
        let mut count = 0;
        let result = w
            .execute_chat_stream(body, |_| {
                count += 1;
                Ok(())
            })
            .await;
        assert_eq!(result.unwrap_err().code(), Some(Code::PolicyRejected));
        assert_eq!(count, expected);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn cold_timeout() {
    let mut c = config(ChatCompletions);
    c.cold_timeout = Duration::from_millis(50);
    c.binary = Some("/bin/sh".into());
    c.command_args = Some(vec!["-c".into(), "sleep 20".into()]);
    let w = admitting(c);
    assert_eq!(
        w.start().await.unwrap_err().code(),
        Some(Code::ColdStartTimeout)
    );
    assert!(w.pid().is_none());
}
#[test]
fn local_inventory() {
    let s = HardwareProfiler::profile();
    assert!(
        s.targets
            .iter()
            .any(|t| t.backend == popcorn_core::ComputeBackend::Cpu && !t.enabled)
    );
    assert!(s.targets.iter().all(|t| {
        s.pools
            .iter()
            .filter(|p| p.pool_id == t.memory_pool_id)
            .count()
            == 1
    }));
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    assert_eq!(s.pools[0].pool_id.as_str(), "apple-unified");
}

#[tokio::test]
async fn optional_canaries_do_not_trust_http_success() {
    let url = serve(
        Router::new()
            .route("/health", get(|| async { Json(json!({"status":"ok"})) }))
            .route(
                ChatCompletions.openai_subpath(),
                post(|| async { Json(json!({"choices":[{"message":{"content":"OK"}}]})) }),
            ),
    )
    .await;
    let port = reqwest::Url::parse(&url).unwrap().port().unwrap();
    let result = CapabilityCanaryRunner::new()
        .unwrap()
        .run(port, ChatCompletions, 4096)
        .await;
    assert!(matches!(
        result,
        Err(RuntimeError::Invalid("unverified context capacity"))
    ));
}

#[test]
fn command_contracts() {
    for kind in [
        ChatCompletions,
        Embeddings,
        AudioTranscription,
        ImageGeneration,
    ] {
        let mut c = WorkerConfig::new(kind, "model-file");
        c.binary = Some("server".into());
        let cmd = c.command(7890).unwrap();
        assert!(cmd.get_envs().all(|(k, _)| {
            let k = k.to_string_lossy();
            matches!(
                k.as_ref(),
                "PATH"
                    | "HOME"
                    | "TMPDIR"
                    | "CUDA_VISIBLE_DEVICES"
                    | "VK_ICD_FILENAMES"
                    | "SystemRoot"
                    | "WINDIR"
            ) || k.starts_with("METAL_")
                || (cfg!(windows) && k.eq_ignore_ascii_case("path"))
        }));
        let args = cmd
            .get_args()
            .map(|s| s.to_str().unwrap())
            .collect::<Vec<_>>();
        assert!(args.contains(&"127.0.0.1") && args.contains(&"7890"));
        assert!(args.windows(2).any(|w| w == ["--model", "model-file"]));
        if matches!(kind, ChatCompletions | Embeddings) {
            assert!(args.windows(2).any(|w| w == ["--cache-ram", "0"]));
            assert!(args.windows(2).any(|w| w == ["--parallel", "1"]));
            assert!(args.contains(&"--no-webui"));
            assert!(args.contains(&"--log-disable"));
            assert_eq!(args.contains(&"--embedding"), kind == Embeddings);
        }
        if kind == AudioTranscription {
            assert!(args.contains(&kind.openai_subpath()))
        }
        if kind == ImageGeneration {
            assert!(args.contains(&"--listen-port"))
        }
    }
}

fn fixture(c: &WorkerConfig) -> (ModelDescriptor, ComputeTarget, PhysicalMemoryPool) {
    let mut descriptor = ModelCatalogManager::bundled().remove(0);
    descriptor.workload_kind = c.kind;
    descriptor.recommended_context = c.context;
    let pool = PhysicalMemoryPool {
        pool_id: uuid::Uuid::new_v4().to_string().into(),
        total_bytes: 2 << 30,
        available_bytes: 2 << 30,
        is_unified: false,
        recommended_max_working_set_bytes: None,
    };
    let target = ComputeTarget {
        id: "cuda".into(),
        label: "GPU".into(),
        backend: ComputeBackend::Cuda,
        memory_pool_id: pool.pool_id.clone(),
        vram_bytes: pool.total_bytes,
        sharing_profile: SharingProfile::Auto,
        enabled: true,
        reserve_bytes: 1 << 30,
    };
    (descriptor, target, pool)
}
fn paused(c: WorkerConfig) -> WorkerSupervisor {
    let (d, t, p) = fixture(&c);
    WorkerSupervisor::load_checked(c, &d, &t, &p).unwrap()
}
fn admitting(c: WorkerConfig) -> WorkerSupervisor {
    let w = paused(c);
    w.set_admitting(true);
    w
}

#[tokio::test]
async fn boot_and_veto() {
    let w = paused(config(ChatCompletions));
    assert_eq!(
        w.execute_chat_stream(json!({}), |_| Ok(()))
            .await
            .unwrap_err()
            .code(),
        Some(Code::NodePreempted)
    );
    assert_eq!(w.load_gen(), 0);
    let mut e = EligibilityEvaluator::default();
    let s = idle(1, 500);
    w.apply_eligibility_decision(&e.evaluate(&s, 1, ChatCompletions))
        .await;
    w.start().await.unwrap();
    e.stop_now = true;
    w.apply_eligibility_decision(&e.evaluate(&s, 2, ChatCompletions))
        .await;
    assert!(w.pid().is_none());
    assert!(w.start().await.is_err());
}

#[tokio::test]
async fn checked_pool_lifetime() {
    let mut c = config(ChatCompletions);
    assert!(WorkerSupervisor::new(c.clone()).is_err());
    let (d, mut t, mut p) = fixture(&c);
    t.enabled = false;
    assert!(WorkerSupervisor::load_checked(c.clone(), &d, &t, &p).is_err());
    t.enabled = true;
    p.available_bytes = 1 << 30;
    assert!(WorkerSupervisor::load_checked(c.clone(), &d, &t, &p).is_err());
    p.available_bytes = p.total_bytes;
    let first = WorkerSupervisor::load_checked(c.clone(), &d, &t, &p).unwrap();
    t.backend = ComputeBackend::Vulkan;
    c.device = Some("Vulkan0".into());
    let second = WorkerSupervisor::load_checked(c, &d, &t, &p).unwrap();
    first.set_admitting(true);
    second.set_admitting(true);
    first.start().await.unwrap();
    assert!(matches!(
        second.start().await,
        Err(RuntimeError::Invalid("shared memory pool exhausted"))
    ));
    first.hard_reap();
    second.start().await.unwrap();
}

#[tokio::test]
async fn context_limits() {
    let w = admitting(config(ChatCompletions));
    for body in [
        json!({"max_tokens":4097}),
        json!({"max_tokens":4095,"messages":[{"content":"Hello"}]}),
        json!({"max_tokens":-1}),
    ] {
        assert!(matches!(
            w.execute_chat_stream(body, |_| Ok(())).await,
            Err(RuntimeError::Invalid(_))
        ));
    }
    let w = admitting(config(Embeddings));
    assert!(
        w.execute_embeddings(json!({"input":"a".repeat(4096 * 4 + 1)}))
            .await
            .is_err()
    );
}

#[test]
fn independent_grace_and_local_deadline() {
    use chrono::{Datelike, Local, Timelike};
    let now = Local::now();
    for (kind, grace) in [(ChatCompletions, 8), (ImageGeneration, 71)] {
        let mut e = EligibilityEvaluator::default();
        e.bump_secs = 0;
        e.llm_gentle_grace_secs = 8;
        e.image_gentle_grace_secs = 71;
        let next = now + chrono::Duration::minutes(2);
        let minute = (next.hour() * 60 + next.minute()) as u16;
        e.schedule.windows.push(popcorn_core::QuietWindow {
            day_of_week: next.weekday().num_days_from_monday() as u8,
            start_minute: minute,
            end_minute: minute + 1,
        });
        let t = now.timestamp();
        let decision = e.evaluate(&idle(t, 500), t, kind);
        assert_eq!(decision.quiet_in_s, e.schedule.seconds_until_quiet_tz(now));
        assert!(!e.can_admit_at(t, 121));
        assert_eq!(
            e.evaluate(&idle(t, 0), t, kind).urgency,
            PreemptionUrgency::GentleWake { grace_secs: grace }
        );
    }
}

#[test]
fn unsupported_media_policy() {
    for kind in [ImageGeneration, AudioTranscription] {
        let mut c = config(kind);
        c.classifier = Arc::new(KeywordRuleClassifier { rules: vec![] });
        let (d, t, p) = fixture(&c);
        assert!(matches!(
            WorkerSupervisor::load_checked(c, &d, &t, &p),
            Err(RuntimeError::Code(Code::UnsupportedCapability))
        ));
    }
}

#[tokio::test]
async fn quiet_boundary_reaps_between_samples() {
    use chrono::{Datelike, Local, Timelike};
    let worker = admitting(config(ChatCompletions));
    worker.start().await.unwrap();
    let mut evaluator = EligibilityEvaluator::new(SharingProfile::Dedicated);
    let next = Local::now() + chrono::Duration::minutes(2);
    let minute = (next.hour() * 60 + next.minute()) as u16;
    evaluator.schedule.windows.push(popcorn_core::QuietWindow {
        day_of_week: next.weekday().num_days_from_monday() as u8,
        start_minute: minute,
        end_minute: minute + 1,
    });
    let controller = worker.spawn_eligibility_loop(
        evaluator,
        Arc::new(MockActivityMonitor(ActivitySnapshot::default())),
        Duration::from_secs(3600),
    );
    timeout(Duration::from_secs(2), async {
        while worker.capabilities().is_none() {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(121)).await;
    tokio::task::yield_now().await;
    assert!(worker.pid().is_none());
    assert!(worker.start().await.is_err());
    controller.abort();
    assert!(controller.await.unwrap_err().is_cancelled());
}

#[cfg(unix)]
#[test]
fn spring_forward_countdown() {
    // Isolate TZ from parallel tests and chrono's per-thread timezone cache.
    if std::env::var_os("POPCORN_DST_TEST").is_none() {
        assert!(
            std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "spring_forward_countdown"])
                .env("TZ", "America/Chicago")
                .env("POPCORN_DST_TEST", "1")
                .status()
                .unwrap()
                .success()
        );
        return;
    }
    let t = chrono::DateTime::parse_from_rfc3339("2026-03-08T01:59:30-06:00")
        .unwrap()
        .timestamp();
    let mut e = EligibilityEvaluator::default();
    e.schedule.windows.push(popcorn_core::QuietWindow {
        day_of_week: 6,
        start_minute: 180,
        end_minute: 240,
    });
    let decision = e.evaluate(&idle(t, 500), t, ChatCompletions);
    assert_eq!(decision.quiet_in_s, Some(30));
    assert!(e.can_admit_at(t, 30));
    assert!(!e.can_admit_at(t, 31));
}

#[test]
fn built_in_logging_flags_cannot_be_overridden() {
    let mut c = config(ChatCompletions);
    c.binary = Some("llama-server".into());
    c.command_args = Some(vec!["--log-file".into(), "payload.log".into()]);
    assert!(c.command(7890).is_err());
}

struct MediaPolicy;

#[async_trait::async_trait]
impl PolicyClassifier for MediaPolicy {
    fn is_enabled(&self) -> bool {
        true
    }
    fn supports_workload(&self, kind: popcorn_core::WorkloadKind) -> bool {
        matches!(kind, ImageGeneration | AudioTranscription)
    }
    async fn evaluate(&self, text: &str) -> Result<PolicyVerdict> {
        if text.starts_with("iVBOR") || text == hex::encode(b"RIFF") {
            Ok(PolicyVerdict::Reject {
                category: "media".into(),
                reason: "test".into(),
            })
        } else {
            Ok(PolicyVerdict::Allow)
        }
    }
}

#[tokio::test]
async fn media_policy_sees_image_output_and_audio_input() {
    for kind in [ImageGeneration, AudioTranscription] {
        let mut c = config(kind);
        c.classifier = Arc::new(MediaPolicy);
        let w = admitting(c);
        let result = if kind == ImageGeneration {
            w.execute_image_generation(json!({"prompt":"ok"})).await
        } else {
            w.execute_audio_transcription(b"RIFF").await
        };
        assert_eq!(result.unwrap_err().code(), Some(Code::PolicyRejected));
    }
}
