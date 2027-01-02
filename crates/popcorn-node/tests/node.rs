use WorkloadKind::*;
use axum::{
    Json, Router,
    body::Body,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use popcorn_node::*;
use popcorn_runtime::{
    ActivitySnapshot, KeywordRuleClassifier, MockActivityMonitor, ModelCatalogManager, WorkerConfig,
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tempfile::TempDir;
use tokio::time::{sleep, timeout};

async fn chat(Json(v): Json<Value>) -> Response {
    if v["stream"] != true {
        return Json(json!({"choices":[{"message":{"content":"OK"}}]})).into_response();
    }
    let slow = v["messages"][0]["content"] == "slow";
    let failed = v["messages"][0]["content"] == "fail";
    let disconnect = v["messages"][0]["content"] == "disconnect";
    let data = futures::stream::unfold(0, move |i| async move {
        let line = match i {
            0 => {
                "data: {\"choices\":[{\"delta\":{\"content\":\"Hello\"}}],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":1}}\n\n"
            }
            1 if failed => "data: invalid-json\n\n",
            1 if disconnect => return None,
            1 => {
                if slow {
                    sleep(Duration::from_secs(15)).await
                }
                "data: {\"choices\":[{\"delta\":{\"content\":\" world\"}}],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2}}\n\ndata: [DONE]\n\n"
            }
            _ => return None,
        };
        Some((Ok::<_, std::convert::Infallible>(line), i + 1))
    });
    (
        [("content-type", "text/event-stream")],
        Body::from_stream(data),
    )
        .into_response()
}
// Run this same integration-test executable as a real supervised OpenAI process.
#[tokio::test]
async fn mock_worker() {
    let port = std::env::args()
        .find_map(|arg| arg.strip_prefix("worker-port-")?.parse::<u16>().ok())
        .unwrap_or(0);
    let app = Router::new()
        .route("/health", get(async || Json(json!({"status":"ok"}))))
        .route(
            "/props",
            get(async || Json(json!({"default_generation_settings":{"n_ctx":4096}}))),
        )
        .route("/v1/chat/completions", post(chat))
        .route(
            "/v1/embeddings",
            post(async || Json(json!({"data":[{"embedding":[1.,2.]}]}))),
        )
        .route(
            "/v1/images/generations",
            post(async |Json(v): Json<Value>| {
                assert_eq!(v["response_format"], "b64_json");
                Json(json!({"data":[{"b64_json":"iVBORw0KGgo="}]}))
            }),
        )
        .route(
            "/v1/audio/transcriptions",
            post(async || Json(json!({"text":"voice"}))),
        );
    let socket = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .unwrap();
    if port != 0 {
        axum::serve(socket, app).await.unwrap();
        return;
    }
    let local = socket.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
    let caps = popcorn_runtime::CapabilityCanaryRunner::new()
        .unwrap()
        .run(local.port(), ChatCompletions, 4096)
        .await
        .unwrap();
    assert!(caps.chat && caps.stream && !caps.tools && !caps.json_schema);
    server.abort();
}
struct TestNode {
    node: PopcornNode,
    dir: TempDir,
    base: String,
    http: reqwest::Client,
}
impl TestNode {
    async fn new(alias: &str, filter: bool, lan: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = NodeConfig {
            node_alias: alias.into(),
            data_dir: dir.path().to_owned(),
            loopback_bind: ([127, 0, 0, 1], 0).into(),
            enable_mdns_lan: false,
            household_lan: lan,
            sharing_profile_override: Some(SharingProfile::Dedicated),
            activity_monitor: Arc::new(MockActivityMonitor(ActivitySnapshot::default())),
            ..Default::default()
        };
        if filter {
            cfg.policy_classifier = Some(Arc::new(KeywordRuleClassifier {
                rules: vec![("forbidden".into(), "test".into())],
            }))
        }
        for kind in [
            ChatCompletions,
            Embeddings,
            ImageGeneration,
            AudioTranscription,
        ] {
            let mut w = WorkerConfig::new(kind, "");
            w.binary = Some(std::env::current_exe().unwrap());
            w.command_args = Some(vec![
                "--exact".into(),
                "mock_worker".into(),
                "worker-port-{port}".into(),
            ]);
            cfg.workers.insert(kind, w);
        }
        let pool = MemoryPoolId::new(alias);
        let hw = HardwareSnapshot {
            cpu_name: "cpu".into(),
            os_name: "Test".into(),
            total_ram_bytes: 32 << 30,
            pools: vec![PhysicalMemoryPool {
                pool_id: pool.clone(),
                total_bytes: 32 << 30,
                available_bytes: 30 << 30,
                is_unified: false,
                recommended_max_working_set_bytes: None,
            }],
            targets: vec![ComputeTarget {
                id: "cpu".into(),
                label: format!("{alias} CPU"),
                backend: ComputeBackend::Cpu,
                memory_pool_id: pool,
                vram_bytes: 32 << 30,
                sharing_profile: SharingProfile::Auto,
                enabled: true,
                reserve_bytes: 1 << 30,
            }],
        };
        let node = PopcornNode::with_hardware(cfg, hw).await.unwrap();
        let base = format!("http://{}", node.bind_http().await.unwrap());
        Self {
            node,
            dir,
            base,
            http: reqwest::Client::builder().no_proxy().build().unwrap(),
        }
    }
    async fn create(&self) -> CollectiveId {
        self.node
            .create_collective("Family", AdmissionPolicy::AnyMember)
            .await
            .unwrap()
            .collective_id
    }
    async fn install(
        &self,
        kind: WorkloadKind,
        revision: u8,
    ) -> (ModelDescriptor, EndpointBinding) {
        let path = self.dir.path().join(format!("{kind:?}.gguf"));
        let mut bytes = b"GGUF\x03\0\0\0".to_vec();
        bytes.extend([revision, kind as u8]);
        std::fs::write(&path, bytes).unwrap();
        let mut m = ModelCatalogManager::import_gguf(&path).unwrap();
        m.workload_kind = kind;
        let b = self
            .node
            .install_model(
                ModelSource::VerifiedLocal(path, Box::new(m.clone())),
                "cpu".into(),
                true,
            )
            .await
            .unwrap()
            .remove(0);
        (m, b)
    }
    fn post(&self, b: &EndpointBinding, v: Value) -> reqwest::RequestBuilder {
        self.http
            .post(format!(
                "{}/e/{}{}",
                self.base,
                b.binding_id,
                b.workload_kind.openai_subpath()
            ))
            .bearer_auth(self.node.local_token())
            .json(&v)
    }
    async fn run(&self, b: &EndpointBinding, v: Value) -> reqwest::Response {
        self.post(b, v).send().await.unwrap()
    }
}
fn prompt(s: &str, stream: bool) -> Value {
    json!({"messages":[{"role":"user","content":s}],"stream":stream})
}
async fn assert_error(response: reqwest::Response, status: u16, code: &str) {
    assert_eq!(response.status().as_u16(), status);
    assert_eq!(
        response.json::<Value>().await.unwrap()["error"]["code"],
        code
    )
}
#[tokio::test]
async fn security() {
    let n = TestNode::new("security", false, false).await;
    let get = || n.http.get(format!("{}/api/v1/status", n.base));
    assert_eq!(get().send().await.unwrap().status(), 401);
    for (h, v) in [
        ("host", "evil.test"),
        ("host", "localhost:abc"),
        ("host", "localhost"),
        ("host", "localhost:7410"),
        ("host", "127.0.0.1"),
        ("host", "127.0.0.1:"),
        ("host", "127.0.0.1:65536"),
        ("origin", "null"),
    ] {
        assert_eq!(
            get()
                .header(h, v)
                .bearer_auth(n.node.local_token())
                .send()
                .await
                .unwrap()
                .status(),
            403
        )
    }
    assert_eq!(
        get()
            .bearer_auth(n.node.local_token())
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for name in ["identity.enc", "local_token"] {
            assert_eq!(
                std::fs::metadata(n.dir.path().join(name))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            )
        }
    }
    n.node.shutdown().await;
}
#[tokio::test]
async fn immutable_chat_and_canary() {
    let n = TestNode::new("chat", false, false).await;
    n.create().await;
    let (_, b) = n.install(ChatCompletions, 1).await;
    let res = n.run(&b, prompt("ok", true)).await.text().await.unwrap();
    assert!(res.contains("Hello") && res.contains("[DONE]"), "{res}");
    let v = n
        .run(&b, prompt("ok", false))
        .await
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(v["choices"][0]["message"]["content"], "Hello world");
    assert_error(
        n.run(&b, json!({"tools":[{}]})).await,
        400,
        "unsupported_capability",
    )
    .await;
    let mut legacy = prompt("ok", false);
    legacy["functions"] = json!([{"name":"ping"}]);
    assert_error(
        n.run(&b, legacy.clone()).await,
        400,
        "unsupported_capability",
    )
    .await;
    assert_eq!(
        n.post(&b, legacy)
            .header("X-Popcorn-Bypass-Canary", "1")
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    let alias = n
        .node
        .bind_alias_port(b.binding_id.clone(), 0)
        .await
        .unwrap();
    let get = || {
        n.http
            .get(format!("http://{alias}/v1/models"))
            .bearer_auth(n.node.local_token())
    };
    assert_eq!(
        get().send().await.unwrap().json::<Value>().await.unwrap()["data"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (_, new) = n.install(ChatCompletions, 2).await;
    assert_ne!(new.binding_id, b.binding_id);
    assert_error(
        n.run(&b, prompt("ok", false)).await,
        410,
        "binding_superseded",
    )
    .await;
    assert_error(get().send().await.unwrap(), 410, "binding_superseded").await;
    assert!(
        n.node.usage().unwrap()["recent_runs"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    n.node.shutdown().await;
}
#[tokio::test]
async fn queue_and_preempt() {
    let n = TestNode::new("queue", false, false).await;
    n.create().await;
    let (_, b) = n.install(ChatCompletions, 1).await;
    assert_eq!(
        n.node.availability(None, None, None).unwrap()["rows"][0][7],
        "offered"
    );
    let (_, other) = n.install(Embeddings, 1).await;
    let mut first = n.run(&b, prompt("slow", true)).await;
    assert_error(
        n.run(&other, json!({"input":"ok"})).await,
        409,
        "target_busy_other_model",
    )
    .await;
    assert_eq!(first.status(), 200);
    let mut data = first.chunk().await.unwrap().unwrap().to_vec();
    let waiting = tokio::spawn(n.post(&b, prompt("ok", false)).send());
    timeout(Duration::from_secs(4), async {
        while n.node.status().unwrap()["running"]["wait_slot"] != 1 {
            sleep(Duration::from_millis(15)).await
        }
    })
    .await
    .unwrap();
    assert_error(n.run(&b, prompt("ok", false)).await, 429, "queue_full").await;
    n.node.stop_now().unwrap();
    data.extend(
        timeout(Duration::from_secs(2), first.bytes())
            .await
            .unwrap()
            .unwrap(),
    );
    let text = String::from_utf8(data).unwrap();
    assert!(
        text.contains("event: error")
            && text.contains("node_preempted")
            && !text.contains("[DONE]"),
        "{text}"
    );
    assert_eq!(waiting.await.unwrap().unwrap().status(), 503);
    n.node.shutdown().await;
}
#[tokio::test]
async fn workloads() {
    let n = TestNode::new("media", false, false).await;
    n.create().await;
    for (kind, body, path) in [
        (
            ImageGeneration,
            json!({"prompt":"blue","response_format":"url"}),
            "/data/0/b64_json",
        ),
        (Embeddings, json!({"input":"foo"}), "/data/0/embedding"),
        (AudioTranscription, json!({"audio":"UklGRg=="}), "/text"),
    ] {
        let (_, b) = n.install(kind, 1).await;
        let v = n.run(&b, body).await.json::<Value>().await.unwrap();
        assert!(v.pointer(path).is_some(), "{v}")
    }
    n.node.shutdown().await;
}
#[tokio::test]
async fn policy() {
    let n = TestNode::new("policy", true, false).await;
    n.create().await;
    let (_, b) = n.install(ChatCompletions, 1).await;
    let v = n.node.availability(None, None, None).unwrap();
    let ix = v["cols"]
        .as_array()
        .unwrap()
        .iter()
        .position(|v| v == "policy_filtered")
        .unwrap();
    assert_eq!(v["rows"][0][ix], true);
    assert_eq!(
        n.node.endpoint_info(&b.binding_id).unwrap()["policy_filtered"],
        v["rows"][0][ix]
    );
    assert_error(
        n.post(&b, prompt("forbidden", true))
            .header("X-Popcorn-Bypass-Canary", "1")
            .send()
            .await
            .unwrap(),
        400,
        "policy_rejected",
    )
    .await;
    let p = TargetModelPolicy {
        resource_caps: ResourceCaps {
            max_tokens: Some(5),
            ..Default::default()
        },
        ..Default::default()
    };
    n.node.set_policy(&b.target_id, &p).unwrap();
    assert_error(
        n.run(&b, json!({"max_tokens":6})).await,
        400,
        "policy_rejected",
    )
    .await;
    n.node.shutdown().await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pq_pool() {
    let (a, b) = tokio::join!(
        TestNode::new("Provider", false, true),
        TestNode::new("Consumer", false, true)
    );
    let id = a.create().await;
    let (_, local) = a.install(ChatCompletions, 1).await;
    let ticket = a
        .node
        .issue_invite_ticket(id, false, ContactHint::None)
        .await
        .unwrap();
    assert_eq!(ticket.qr_bytes_146.len(), 146);
    let joined = b
        .node
        .redeem_invite_ticket(
            &ticket.qr_bytes_146,
            Some(ticket.bootstrap_addr.clone()),
            "Consumer",
        )
        .await
        .unwrap();
    assert_eq!(joined.collective_id, id);
    let remote = b
        .node
        .bindings()
        .into_iter()
        .find(|v| v.node_id == local.node_id)
        .unwrap();
    assert_ne!(local.binding_id, remote.binding_id);
    let info = a.node.endpoint_info(&local.binding_id).unwrap();
    assert_eq!(info["target_label"], "Provider CPU");
    assert_eq!(info["target_backend"], "cpu");
    let info = b.node.endpoint_info(&remote.binding_id).unwrap();
    assert_eq!(info["target_label"], "Provider CPU");
    assert!(info.get("target_backend").is_none());
    let text = b
        .run(&remote, prompt("remote secret", true))
        .await
        .text()
        .await
        .unwrap();
    assert!(text.contains("Hello") && text.contains("[DONE]"), "{text}");
    for (n, side) in [(&a, "contributed"), (&b, "consumed")] {
        let usage = n.node.usage().unwrap();
        assert_eq!(usage["totals"]["confirmed"][side]["requests"], 1, "{usage}");
        assert!(!usage.to_string().contains("remote secret"));
    }
    let (model, _) = b.install(Embeddings, 1).await;
    let satisfied = b
        .node
        .submit_model_request(id, vec![model.clone()], 2)
        .await
        .unwrap();
    assert_eq!(satisfied.status, ModelRequestStatus::Open);
    let request = b
        .node
        .submit_model_request(id, vec![model.clone()], 3)
        .await
        .unwrap();
    assert!(request.candidates[0].source_urls.is_empty());
    assert!(
        a.node
            .cancel_model_request(request.request_id.clone())
            .await
            .is_err()
    );
    let claim = a
        .node
        .accept_model_request(request.request_id.clone(), None)
        .await
        .unwrap();
    assert_eq!(claim.node_id, local.node_id);
    timeout(Duration::from_secs(5), async {
        while a.node.models().unwrap()["requests"]
            .as_array()
            .unwrap()
            .len()
            != 1
        {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    for n in [&a, &b] {
        let models = n.node.models().unwrap();
        let open = models["requests"].as_array().unwrap();
        assert_eq!(open.len(), 1);
        assert_eq!(open[0]["id"], json!(request.request_id));
        assert_eq!(open[0]["hosting"], 2);
        assert_eq!(open[0]["claims"], 0);
        assert_eq!(open[0]["already_claimed"], false);
    }
    let cancelled = b
        .http
        .post(format!(
            "{}/api/v1/requests/{}/cancel",
            b.base, request.request_id
        ))
        .bearer_auth(b.node.local_token())
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<ModelRequest>()
        .await
        .unwrap();
    assert_eq!(cancelled.status, ModelRequestStatus::Cancelled);
    assert_eq!(
        b.node
            .submit_model_request(id, vec![model], 2)
            .await
            .unwrap()
            .status,
        ModelRequestStatus::Fulfilled
    );
    for n in [&a, &b] {
        assert_eq!(n.node.models().unwrap()["requests"], json!([]));
    }
    assert!(
        b.node
            .redeem_invite_ticket(&ticket.qr_bytes_146, Some(ticket.bootstrap_addr), "again")
            .await
            .is_err()
    );
    let interrupted = b.run(&remote, prompt("disconnect", false)).await;
    assert_eq!(interrupted.status(), 502);
    let body: Value = interrupted.json().await.unwrap();
    assert_eq!(body["error"]["code"], "peer_disconnected");
    assert_eq!(body["usage"], json!({"input_tokens":3,"output_tokens":1}));
    let failed = b
        .run(&remote, prompt("fail", true))
        .await
        .text()
        .await
        .unwrap();
    assert!(
        failed.contains("event: error") && !failed.contains("[DONE]"),
        "{failed}"
    );
    let mut stream = b.run(&remote, prompt("slow", true)).await;
    assert_eq!(stream.status(), 200);
    let mut data = stream.chunk().await.unwrap().unwrap().to_vec();
    a.node
        .update_quiet_hours(QuietHoursSchedule {
            manual_pause: None,
            ..QuietHoursSchedule::all_quiet_fail_closed()
        })
        .unwrap();
    data.extend(
        timeout(Duration::from_secs(5), stream.bytes())
            .await
            .unwrap()
            .unwrap(),
    );
    let text = String::from_utf8(data).unwrap();
    assert!(
        text.contains("quiet_hours")
            && text.contains(r#""output_tokens":1"#)
            && !text.contains("[DONE]"),
        "{text}"
    );
    assert_error(
        b.run(&remote, prompt("rejected", false)).await,
        503,
        "quiet_hours",
    )
    .await;
    for (n, role) in [(&a, ReceiptRole::Provider), (&b, ReceiptRole::Consumer)] {
        let runs: Vec<UsageReceipt> =
            serde_json::from_value(n.node.usage().unwrap()["recent_runs"].clone()).unwrap();
        assert_eq!(runs.len(), 4);
        assert_eq!(
            runs.iter()
                .filter(|r| r.outcome == UsageOutcome::Failed)
                .count(),
            1
        );
        assert_eq!(
            runs.iter()
                .filter(|r| r.outcome == UsageOutcome::Preempted)
                .count(),
            2
        );
        for r in runs.iter().filter(|r| r.outcome != UsageOutcome::Completed) {
            assert_eq!(r.role, role);
            assert_eq!((r.input_tokens, r.output_tokens), (Some(3), Some(1)));
            assert!(r.compute_seconds > 0.);
        }
    }
    a.node.block_peer_locally(id, joined.node_id).unwrap();
    assert_eq!(a.node.collective(id).unwrap().summary().peer_count, 0);
    tokio::join!(a.node.shutdown(), b.node.shutdown());
}

#[tokio::test]
async fn isolation_pause_and_restart() {
    let n = TestNode::new("isolated", false, false).await;
    let a = n.create().await;
    let b = n
        .node
        .create_collective("Friends", AdmissionPolicy::Majority)
        .await
        .unwrap();
    let summary = n.node.collective(a).unwrap().summary();
    assert_ne!(summary.member_id, b.member_id);
    assert_ne!(summary.endpoint_addr.id, b.endpoint_addr.id);
    n.install(ChatCompletions, 1).await;
    let bindings = n.node.bindings();
    assert_eq!(bindings.len(), 2);
    let binding = bindings.iter().find(|v| v.collective_id == a).unwrap();
    let response = n.run(binding, prompt("slow", true)).await;
    let status = n.node.availability(Some(3600), None, None).unwrap();
    for row in status["rows"].as_array().unwrap() {
        assert_eq!(
            row[7],
            if row[1] == a.to_hex() {
                "busy"
            } else {
                "paused"
            }
        );
    }
    n.node.pause_for(7200).unwrap();
    assert!(response.text().await.unwrap().contains("node_preempted"));
    let config = n.node.config().clone();
    let token = n.node.local_token().to_string();
    n.node.shutdown().await;
    drop(n.node);
    drop(n.http);
    sleep(Duration::from_millis(100)).await;
    let restarted = PopcornNode::new(config).await.unwrap();
    assert_eq!(restarted.local_token(), token);
    assert_eq!(
        restarted.collective(a).unwrap().summary().endpoint_addr.id,
        summary.endpoint_addr.id
    );
    assert_eq!(restarted.status().unwrap()["paused"], true);
    assert_eq!(restarted.bindings().len(), 2);
    restarted.resume_auto().unwrap();
    restarted
        .remove_model(&binding.target_id, &binding.model_id)
        .unwrap();
    assert_eq!(
        restarted
            .endpoint_info(&binding.binding_id)
            .unwrap_err()
            .code(),
        Some(PopcornErrorCode::BindingSuperseded)
    );
    restarted.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn http_invites_collect_quorum() {
    let (a, b, c) = tokio::join!(
        TestNode::new("A", false, false),
        TestNode::new("B", false, false),
        TestNode::new("C", false, false)
    );
    let id = a.create().await;
    for n in [&b, &c] {
        let invite = a
            .http
            .post(format!("{}/api/v1/collectives/{id}/invite", a.base))
            .bearer_auth(a.node.local_token())
            .json(&json!({"confirm_on_redeem":true}))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        let status = a
            .http
            .get(format!("{}/api/v1/status", a.base))
            .bearer_auth(a.node.local_token())
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(status["paused"], false);
        assert_eq!(status["p2p"][0]["endpoint_addr"], invite["endpoint_addr"]);
        assert_eq!(invite["qr_bytes_146"].as_array().unwrap().len(), 146);
        let saved: EndpointAddr = serde_json::from_slice(
            &std::fs::read(a.dir.path().join(format!("{id}.endpoint.json"))).unwrap(),
        )
        .unwrap();
        assert_eq!(json!(saved), invite["endpoint_addr"]);
        assert!(
            saved
                .ip_addrs()
                .any(|a| !a.ip().is_unspecified() && a.port() != 0)
        );
        assert_ne!(
            invite["bootstrap_addr"]["id"],
            invite["endpoint_addr"]["id"]
        );
        let join = n
            .http
            .post(format!("{}/api/v1/collectives/join", n.base))
            .bearer_auth(n.node.local_token())
            .json(&if n.base == b.base {
                json!({"qr":invite["qr_base64url"]})
            } else {
                invite
            })
            .send();
        let approve = async {
            let fingerprint = timeout(Duration::from_secs(20), async {
                loop {
                    let status = a.node.status().unwrap();
                    if let Some(key) = status["p2p"][0]["pending_redemptions"][0].as_str() {
                        break key.to_owned();
                    }
                    sleep(Duration::from_millis(25)).await;
                }
            })
            .await
            .unwrap();
            let reply = a
                .http
                .post(format!("{}/api/v1/collectives/{id}/confirm", a.base))
                .bearer_auth(a.node.local_token())
                .json(&json!({"fingerprint":fingerprint,"approve":true}))
                .send()
                .await
                .unwrap();
            assert_eq!(reply.status(), 200);
        };
        let (res, ()) = tokio::join!(join, approve);
        let res = res.unwrap();
        assert!(res.status().is_success(), "{}", res.text().await.unwrap());
    }
    for n in [&a, &b, &c] {
        assert_eq!(n.node.collective(id).unwrap().summary().member_count, 3);
    }
    tokio::join!(a.node.shutdown(), b.node.shutdown(), c.node.shutdown());
}

impl TestNode {
    async fn control(&self, action: &str, body: Value) -> Value {
        self.http
            .post(format!("{}/api/v1/control/{action}", self.base))
            .bearer_auth(self.node.local_token())
            .json(&body)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn onboarding_preferences_survive_restart() {
    let n = TestNode::new("original", false, false).await;
    let status = n.node.status().unwrap();
    assert_eq!(status["node_alias"], "original");
    assert_eq!(status["onboarding_completed"], false);
    assert_eq!(
        n.control("node-alias", json!({"node_alias":"  Studio  "}))
            .await,
        json!({"ok":true,"node_alias":"Studio"})
    );
    assert!(n.node.set_node_alias("  ".into()).is_err());
    assert!(n.node.set_node_alias("é".repeat(49)).is_err());
    assert_eq!(
        n.control("onboarding", json!({"completed":true})).await,
        json!({"ok":true,"onboarding_completed":true})
    );
    let status = n.node.status().unwrap();
    assert_eq!(status["node_alias"], "Studio");
    assert_eq!(status["onboarding_completed"], true);
    let config = n.node.config().clone();
    n.node.shutdown().await;
    drop(n.node);
    drop(n.http);
    let restarted = PopcornNode::new(config).await.unwrap();
    let status = restarted.status().unwrap();
    assert_eq!(status["node_alias"], "Studio");
    assert_eq!(status["onboarding_completed"], true);
    restarted.set_onboarding_completed(false).unwrap();
    assert_eq!(restarted.status().unwrap()["onboarding_completed"], false);
    restarted.shutdown().await;
}

#[tokio::test]
async fn all_profiles_and_manual_standby() {
    let n = TestNode::new("controls", false, false).await;
    for body in [
        json!({"target_id":"all","profile":"manual"}),
        json!({"target_id":null,"profile":"manual"}),
        json!({"profile":"manual"}),
    ] {
        assert_eq!(n.control("profile", body).await, json!({"ok":true}));
        let status = n.node.status().unwrap();
        assert_eq!(status["targets"][0]["sharing_profile"], "manual");
        assert_eq!(status["standby_reason"], "manual_off");
        assert_eq!(status["manual_paused"], false);
        assert_eq!(status["paused"], true);
        n.node.resume_auto().unwrap();
        assert_eq!(n.node.status().unwrap()["standby_reason"], "ready");
    }
    n.node.stop_now().unwrap();
    let status = n.node.status().unwrap();
    assert_eq!(status["standby_reason"], "manual_pause");
    assert_eq!(status["manual_paused"], true);
    assert_eq!(status["manual_pause_reason"], "stop_now");
    assert!(status["manual_pause_until_unix"].is_null());
    n.node.resume_auto().unwrap();
    n.node.pause_for(60).unwrap();
    let status = n.node.status().unwrap();
    assert_eq!(status["manual_pause_reason"], "manual");
    assert!(status["manual_pause_until_unix"].is_i64());
    n.node
        .update_quiet_hours(QuietHoursSchedule::default())
        .unwrap();
    assert_eq!(n.node.status().unwrap()["standby_reason"], "manual_off");
    n.node.shutdown().await;
}

#[test]
fn phone_pair_from_local_api() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    use popcorn_mobile_ffi::api as phone;
                    let desktop = TestNode::new("Desktop", false, false).await;
                    let group = desktop.create().await;
                    let alias = "StrongBox/popcorn-v1".to_owned();
                    let storage = tempfile::tempdir().unwrap();
                    phone::initialize_session(
                        alias.clone(),
                        storage.path().display().to_string(),
                        vec![7; 32],
                    )
                    .await
                    .unwrap();
                    let url = format!("{}/api/v1/collectives/{group}", desktop.base);
                    let reply: Value = desktop
                        .http
                        .post(format!("{url}/pair-phone"))
                        .bearer_auth(desktop.node.local_token())
                        .json(&json!({}))
                        .send()
                        .await
                        .unwrap()
                        .error_for_status()
                        .unwrap()
                        .json()
                        .await
                        .unwrap();
                    let token = reply["qr_base64url"].as_str().unwrap().to_owned();
                    let qr = popcorn_pqc::QrCommitment::from_token(&token).unwrap();
                    qr.matrix().unwrap();
                    assert_eq!(
                        phone::decode_and_classify_qr(token.clone()).unwrap(),
                        phone::QrClassification::MobileAdminRemote
                    );
                    let request = format!("phone-{}", sha256_hex(&qr.object_commitment));
                    let approve = async {
                        loop {
                            let status = desktop.node.status().unwrap();
                            if status["p2p"][0]["pending_redemptions"][0] == request {
                                break;
                            }
                            sleep(Duration::from_millis(50)).await;
                        }
                        desktop
                            .http
                            .post(format!("{url}/confirm"))
                            .bearer_auth(desktop.node.local_token())
                            .json(&json!({"fingerprint":request,"approve":true}))
                            .send()
                            .await
                            .unwrap()
                            .error_for_status()
                            .unwrap();
                    };
                    let (result, _) = tokio::join!(
                        phone::pair_mobile_admin_remote(token, alias, String::new()),
                        timeout(Duration::from_secs(18), approve)
                    );
                    result.unwrap();
                    let snapshot = phone::snapshot(7).await.unwrap();
                    assert!(snapshot.role.is_some());
                    assert_eq!(
                        serde_json::from_str::<Value>(&snapshot.nodes_json).unwrap()[0]["online"],
                        true
                    );
                    assert_eq!(
                        desktop
                            .node
                            .collective(group)
                            .unwrap()
                            .summary()
                            .member_count,
                        1
                    );
                })
        })
        .unwrap()
        .join()
        .unwrap();
}
