use axum::{
    Json, Router,
    extract::Query,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    process::{Command, Output, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use tempfile::tempdir;
use tokio::{io::AsyncWriteExt, net::TcpListener};

const BIN: &str = env!("CARGO_BIN_EXE_popcorn");
const TOKEN: &str = "test-private-bearer-token";

fn success(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

async fn mock() -> (String, Arc<AtomicUsize>) {
    let count = Arc::new(AtomicUsize::new(0));
    let tally = count.clone();
    let app=Router::new()
        .route("/api/v1/availability",get(|headers:HeaderMap,Query(q):Query<HashMap<String,String>>|async move{
            assert_eq!(headers["authorization"],format!("Bearer {TOKEN}"));
            Json(json!({"cols":["id"],"rows":[["a"]],"ttl_s":30,"forecasts":q,"private":TOKEN}))
        }))
        .route("/api/v1/endpoints",get(||async{Json(json!({"endpoints":[
            {"binding_id":"a","model_id":"qwen","node_alias":"mac-m4"},
            {"binding_id":"b","model_id":"qwen","node_alias":"win-3060"}
        ]}))}))
        .route("/api/v1/endpoints/a",get(||async{Json(json!({"model_id":"qwen","canaries":{"chat":true},"debug":{(TOKEN):TOKEN}}))}))
        .route("/api/v1/endpoints/b",get(||async{(StatusCode::GONE,Json(json!({"error":{"code":TOKEN}})))}))
        .route("/e/a/v1/chat/completions",post(move |headers:HeaderMap,Json(body):Json<Value>|async move{
            assert_eq!(headers["authorization"],format!("Bearer {TOKEN}"));
            assert!(body.get("model").is_none());
            assert_eq!(body["stream"],true);
            tally.fetch_add(1,Ordering::SeqCst);
            let end=match body["messages"][0]["content"].as_str().unwrap(){
                "ok"=>format!("data: {}\n\ndata: [DONE]\n\n",json!({"choices":[{"delta":{"content":TOKEN}}],"usage":{"total_tokens":4}})),
                "eof"=>String::new(),
                _=>{
                    assert_eq!(body["max_tokens"],12);
                    "event: error\ndata: {\"error\":{\"code\":\"node_preempted\"},\"usage\":{\"output_tokens\":2}}\n\n".into()
                }
            };
            ([("content-type","text/event-stream; charset=utf-8")],format!(": loading\r\n\r\ndata: {{\"choices\":[{{\"delta\":{{\"content\":\"Hello 🍿\"}}}}]}}\r\n\r\n{end}"))
        }));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, count)
}

fn cli(url: &str) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(BIN);
    command
        .args(["--node-url", url])
        .env("POPCORN_LOCAL_TOKEN", TOKEN);
    command
}

#[tokio::test]
async fn mcp_stdio() {
    let (url, count) = mock().await;
    let mut process = cli(&url)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = process.stdin.take().unwrap();
    let call = |id, name: &str, args| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}});
    for request in [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        call(
            3,
            "popcorn_availability",
            json!({"horizon_s":90,"collective":"family","model":"a & b"}),
        ),
        call(4, "popcorn_endpoint_info", json!({"endpoint_id":"a"})),
        call(
            5,
            "popcorn_chat",
            json!({"endpoint_id":"a","messages":[{"role":"user","content":"hi"}],"max_tokens":12,"tools":[],"response_format":{"type":"text"}}),
        ),
        call(
            6,
            "popcorn_chat",
            json!({"endpoint_id":"a","messages":[{"role":"user","content":"ok"}]}),
        ),
        call(7, "popcorn_endpoint_info", json!({"endpoint_id":"b"})),
        call(8, "popcorn_chat", json!({"messages":[]})),
        call(9, "popcorn_router", json!({})),
    ] {
        stdin
            .write_all(format!("{request}\n").as_bytes())
            .await
            .unwrap();
    }
    drop(stdin);
    let stdout = success(process.wait_with_output().await.unwrap());
    assert!(!stdout.contains(TOKEN));
    let rows: Vec<Value> = stdout
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(rows.len(), 9);
    assert_eq!(rows[0]["result"]["protocolVersion"], "2025-06-18");
    let names: Vec<_> = rows[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "popcorn_availability",
            "popcorn_endpoint_info",
            "popcorn_chat"
        ]
    );
    let result = |n: usize| &rows[n]["result"]["structuredContent"];
    assert_eq!(
        result(2)["forecasts"],
        json!({"model":"a & b","collective":"family","horizon_s":"90"})
    );
    assert_eq!(result(3)["canaries"]["chat"], true);
    assert_eq!(
        result(4),
        &json!({"status":"interrupted","reason":"node_preempted","partial_text":"Hello 🍿","usage":{"output_tokens":2}})
    );
    assert_eq!(result(5)["status"], "completed");
    assert_eq!(result(5)["text"], "Hello 🍿[redacted]");
    assert_eq!(rows[6]["result"]["isError"], true);
    for row in &rows[7..] {
        assert_eq!(row["error"]["code"], -32602)
    }
    assert_eq!(count.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn cli_truncation_never_retries() {
    let (url, count) = mock().await;
    let stdout = success(
        cli(&url)
            .args([
                "chat",
                "--endpoint",
                "a",
                "--prompt",
                "eof",
                "--stream",
                "--json",
            ])
            .output()
            .await
            .unwrap(),
    );
    let reply: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(reply["reason"], "peer_disconnected");
    assert_eq!(reply["partial_text"], "Hello 🍿");
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn explicit_providers_and_safe_merge() {
    let (url, _) = mock().await;
    let stdout = success(
        cli(&url)
            .env(
                "POPCORN_DATA_DIR",
                dirs::home_dir().unwrap().join("popcorn-test"),
            )
            .args(["opencode", "export"])
            .output()
            .await
            .unwrap(),
    );
    assert!(!stdout.contains(TOKEN));
    let doc: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(doc["provider"].as_object().unwrap().len(), 2);
    for (node, id) in [("mac-m4", "a"), ("win-3060", "b")] {
        let p = &doc["provider"][format!("popcorn-{node}")];
        assert_eq!(p["models"]["qwen"]["name"], "qwen");
        assert_eq!(p["npm"], "@ai-sdk/openai-compatible");
        assert_eq!(p["name"], format!("Popcorn · {node}"));
        #[cfg(unix)]
        assert_eq!(p["options"]["apiKey"], "{file:~/popcorn-test/local_token}");
        assert_eq!(p["options"]["baseURL"], format!("{url}/e/{id}/v1"));
    }
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("opencode.json");
    let original = r#"{"provider":{"mine":{}},"theme":"custom"}"#;
    fs::write(&path, original).unwrap();
    success(
        cli(&url)
            .args(["opencode", "export", "--merge-config"])
            .arg(&path)
            .output()
            .await
            .unwrap(),
    );
    assert_eq!(
        fs::read_to_string(path.with_extension("json.bak")).unwrap(),
        original
    );
    let merged: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(merged["provider"].as_object().unwrap().len(), 3);
    assert_eq!(merged["theme"], "custom");
}

#[test]
fn signed_release() {
    let tmp = tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new(BIN)
            .current_dir(tmp.path())
            .args(args)
            .output()
            .unwrap()
    };
    fs::write(tmp.path().join("seed"), [42; 32]).unwrap();
    fs::write(
        tmp.path().join("unsigned"),
        json!([
            "1.0",
            [[
                "linux",
                "amd64",
                "https://example.org/release",
                "ab".repeat(32),
                12
            ]]
        ])
        .to_string(),
    )
    .unwrap();
    let public = success(run(&[
        "manifest", "sign", "--in", "unsigned", "--key", "seed", "--out", "signed",
    ]));
    let verify = [
        "manifest",
        "verify",
        "--in",
        "signed",
        "--pubkey",
        public.trim(),
    ];
    success(run(&verify));
    let path = tmp.path().join("signed");
    let data = fs::read_to_string(&path).unwrap();
    fs::write(path, data.replace("\"1.0\"", "\"1.1\"")).unwrap();
    assert!(!run(&verify).status.success());
}

#[test]
fn offline_onboarding() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let run = || {
        Command::new(BIN)
            .env_remove("POPCORN_LOCAL_TOKEN")
            .env("POPCORN_KEYFILE_PASSWORD", "private-test")
            .arg("--data-dir")
            .arg(dir)
            .args([
                "init",
                "--non-interactive",
                "--name",
                "Ana",
                "--node-alias",
                "desk",
                "--sharing-profile",
                "dedicated",
                "--quota-gb",
                "12",
                "--collective-name",
                "Home",
            ])
            .output()
            .unwrap()
    };
    let recovery = success(run());
    assert_eq!(recovery.split_whitespace().count(), 24);
    let key = dir.join("identity.enc");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&key).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let bytes = fs::read(&key).unwrap();
    let encrypted: popcorn_pqc::EncryptedKeyfile = serde_json::from_slice(&bytes).unwrap();
    let (secret, manifest) = encrypted.open("private-test").unwrap();
    assert_eq!(secret.to_mnemonic().as_str(), recovery.trim());
    let genesis: popcorn_pqc::CollectiveGenesis =
        serde_json::from_slice(&fs::read(dir.join("genesis.json")).unwrap()).unwrap();
    genesis.verify().unwrap();
    assert_eq!(
        genesis.genesis_digest_sha384().unwrap(),
        manifest[0].pinned_genesis_digest
    );
    let config: Value =
        serde_json::from_slice(&fs::read(dir.join("onboarding.json")).unwrap()).unwrap();
    assert!(!config["hardware"]["targets"].as_array().unwrap().is_empty());
    assert!(!config["recommendations"].as_array().unwrap().is_empty());
    assert_eq!(config["sharing_profile"], "dedicated");
    assert_eq!(
        popcorn_store::NodeState::open(dir)
            .unwrap()
            .storage_quota()
            .unwrap()
            .limit_bytes,
        12_000_000_000
    );
    assert!(!run().status.success());
    assert_eq!(fs::read(key).unwrap(), bytes);
}

#[tokio::test]
async fn collective_qr_file_and_stdin() {
    use popcorn_pqc::{ContactHint, QrCommitment, QrPurpose};
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("local_token"), format!("{TOKEN}\n")).unwrap();
    let qr = QrCommitment {
        purpose: QrPurpose::InviteTicket,
        genesis_commitment: [11; 32],
        bootstrap_endpoint_id: [22; 32],
        object_commitment: [33; 32],
        bootstrap_secret: [44; 32],
        expires_at_unix: chrono::Utc::now().timestamp() as u64 + 300,
        contact_hint: ContactHint::None,
    };
    let expected = qr.to_token();
    let app = Router::new().route(
        "/api/v1/collectives/join",
        post(move |headers: HeaderMap, Json(v): Json<Value>| async move {
            assert_eq!(headers["authorization"], format!("Bearer {TOKEN}"));
            assert_eq!(v["qr"], expected);
            Json(json!({"collective_id":"home"}))
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let command = || {
        let mut cmd = cli(&url);
        cmd.env_remove("POPCORN_LOCAL_TOKEN")
            .arg("--data-dir")
            .arg(dir)
            .args(["collective", "join"]);
        cmd
    };
    let path = dir.join("qr");
    fs::write(&path, qr.encode()).unwrap();
    assert!(
        !success(command().arg("--file").arg(&path).output().await.unwrap())
            .contains(&qr.to_token())
    );
    let mut child = command()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(qr.to_token().as_bytes())
        .await
        .unwrap();
    success(child.wait_with_output().await.unwrap());
    fs::write(&path, b"invalid").unwrap();
    assert!(
        !command()
            .arg("--file")
            .arg(&path)
            .output()
            .await
            .unwrap()
            .status
            .success()
    );
}

#[tokio::test]
async fn http_interruption_and_redirect_refusal() {
    let app = Router::new()
        .route(
            "/e/b/v1/chat/completions",
            post(|Json(body): Json<Value>| async move {
                assert_eq!(body["stream"], false);
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Json(json!({
                        "status":"interrupted","partial_text":"partial",
                        "reason":"quiet_hours","usage":{"output_tokens":1}
                    })),
                )
            }),
        )
        .route(
            "/api/v1/status",
            get(|| async { axum::response::Redirect::temporary("/wrong") }),
        )
        .route("/wrong", get(|| async { Json(json!({"unexpected":true})) }));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let output = success(
        cli(&url)
            .args(["chat", "--endpoint", "b", "--prompt", "hi", "--json"])
            .output()
            .await
            .unwrap(),
    );
    let result: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(
        result,
        json!({"status":"interrupted","reason":"quiet_hours","partial_text":"partial","usage":{"output_tokens":1}})
    );
    assert!(
        !cli(&url)
            .arg("status")
            .output()
            .await
            .unwrap()
            .status
            .success()
    );
}

#[tokio::test]
async fn worker_pairing_does_not_create_member_keys() {
    use popcorn_pqc::{ContactHint, QrCommitment, QrPurpose};
    let tmp = tempdir().unwrap();
    let qr = QrCommitment {
        purpose: QrPurpose::WorkerPairing,
        genesis_commitment: [1; 32],
        bootstrap_endpoint_id: [2; 32],
        object_commitment: [3; 32],
        bootstrap_secret: [4; 32],
        expires_at_unix: chrono::Utc::now().timestamp() as u64 + 300,
        contact_hint: ContactHint::None,
    };
    let input = tmp.path().join("worker.bin");
    fs::write(&input, qr.encode()).unwrap();
    let app = Router::new()
        .route(
            "/api/v1/collectives/join",
            post(|Json(body): Json<Value>| async move {
                let qr = QrCommitment::from_token(body["qr"].as_str().unwrap()).unwrap();
                assert_eq!(qr.purpose, QrPurpose::WorkerPairing);
                assert_eq!(body["node_alias"], "desk");
                Json(json!({"collective_id":"home"}))
            }),
        )
        .route(
            "/api/v1/control/{action}",
            post(|| async { Json(json!({"ok":true})) }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let output = cli(&url)
        .arg("--data-dir")
        .arg(tmp.path())
        .args([
            "init",
            "--non-interactive",
            "--node-alias",
            "desk",
            "--pair-file",
        ])
        .arg(input)
        .output()
        .await
        .unwrap();
    assert!(!String::from_utf8_lossy(&output.stderr).contains(&qr.to_token()));
    assert!(success(output).is_empty());
    assert!(!tmp.path().join("identity.enc").exists());
    let onboarding = fs::read_to_string(tmp.path().join("onboarding.json")).unwrap();
    assert!(!onboarding.contains(&qr.to_token()));
    let doc: Value = serde_json::from_str(&onboarding).unwrap();
    assert_eq!(doc["collective_id"], "home");
}
