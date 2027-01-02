use super::*;
use crate::inference::next_frame;
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Path as Route, Query, Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use net::InferenceFrame as Frame;
use tokio::net::TcpListener;

impl IntoResponse for NodeError {
    fn into_response(self) -> Response {
        let detail = match &self {
            NodeError::Wire(w) => Some(w.message.clone()),
            _ => None,
        };
        let code = self.code();
        let status = match code {
            Some(Code::PolicyRejected) => 400,
            Some(c) => c.http_status(),
            None if matches!(self, Missing) => 404,
            None => 400,
        };
        let reason = code.map_or(
            if status == 404 {
                "not_found"
            } else {
                "invalid_request"
            },
            |c| c.as_str(),
        );
        let message = detail.as_deref().unwrap_or(reason);
        (
            StatusCode::from_u16(status).unwrap(),
            Json(json!({"error":{"code":reason,"message":message}})),
        )
            .into_response()
    }
}
fn host(s: &str) -> bool {
    s.strip_prefix("127.0.0.1:").is_some_and(|port| {
        port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|p| p != 0)
    })
}
fn interruption_body(e: &InterruptionPayload) -> Value {
    let mut body = json!({"error":{"code":e.reason,"message":e.reason.as_str()}});
    if let Some(usage) = &e.usage {
        body["usage"] = json!(usage);
    }
    body
}
fn interrupted(e: InterruptionPayload) -> Response {
    (
        StatusCode::from_u16(e.reason.http_status()).unwrap(),
        Json(interruption_body(&e)),
    )
        .into_response()
}
async fn secure(State(n): State<PopcornNode>, req: Request, next: Next) -> Response {
    let h = req.headers();
    if h.contains_key(header::ORIGIN)
        || h.get_all(header::HOST).iter().count() != 1
        || !h
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .is_some_and(host)
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let value = h
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    let token = n.local_token();
    if h.get_all(header::AUTHORIZATION).iter().count() != 1
        || value.len() != token.len()
        || value
            .bytes()
            .zip(token.bytes())
            .fold(0, |d, (a, b)| d | (a ^ b))
            != 0
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    next.run(req).await
}
#[derive(Clone)]
struct Listener {
    node: PopcornNode,
    alias: Option<BindingId>,
}
fn routes(n: PopcornNode, alias: Option<BindingId>) -> Router {
    let router = if alias.is_some() {
        Router::new().route("/v1/{*path}", get(models).post(inference))
    } else {
        Router::new()
            .route("/e/{id}/v1/{*path}", get(models).post(inference))
            .route("/api/v1/{*path}", get(api_get).post(api_post))
    };
    router
        .layer(DefaultBodyLimit::max(16 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(n.clone(), secure))
        .with_state(Listener { node: n, alias })
}
pub fn router(node: PopcornNode) -> Router {
    routes(node, None)
}
impl PopcornNode {
    pub async fn bind_http(&self) -> Result<SocketAddr> {
        self.serve(self.config().loopback_bind, None).await
    }
    pub async fn bind_alias_port(&self, id: BindingId, port: u16) -> Result<SocketAddr> {
        self.mapping(&id)?;
        self.serve(([127, 0, 0, 1], port).into(), Some(id)).await
    }
    async fn serve(&self, addr: SocketAddr, alias: Option<BindingId>) -> Result<SocketAddr> {
        let socket = TcpListener::bind(addr).await?;
        let addr = socket.local_addr()?;
        if alias.is_none() {
            self.lock().port = addr.port()
        }
        let app = routes(self.clone(), alias);
        let mut stop = self.0.shutdown.subscribe();
        tokio::spawn(async move {
            if axum::serve(socket, app)
                .with_graceful_shutdown(async move {
                    let _ = stop.changed().await;
                })
                .await
                .is_err()
            {
                tracing::error!("loopback listener stopped")
            }
        });
        Ok(addr)
    }
}
type Params = BTreeMap<String, String>;
impl Listener {
    fn binding(&self, p: &Params) -> Result<EndpointBinding> {
        let id = match &self.alias {
            Some(id) => id.clone(),
            None => BindingId::try_new(p.get("id").ok_or(Missing)?.clone())?,
        };
        Ok(self.node.mapping(&id)?.binding)
    }
}
async fn models(State(l): State<Listener>, Route(p): Route<Params>) -> Result<Json<Value>> {
    if p["path"] != "models" {
        return Err(Missing);
    }
    let b = l.binding(&p)?;
    Ok(Json(
        json!({"object":"list","data":[{"id":b.model_id,"object":"model","created":b.created_at_unix,"owned_by":b.node_alias}]}),
    ))
}
fn audio_body(content: &str, data: &[u8]) -> Result<Value> {
    let wav = if content.starts_with("multipart/form-data") {
        let boundary = content
            .split(';')
            .find_map(|v| v.trim().strip_prefix("boundary="))
            .ok_or(Missing)?
            .trim_matches('"');
        ensure(!boundary.is_empty() && boundary.len() <= 70)?;
        let end = format!("\r\n--{boundary}");
        let mut rest = data;
        loop {
            let split = rest
                .windows(4)
                .position(|v| v == b"\r\n\r\n")
                .ok_or(Missing)?;
            let head = std::str::from_utf8(&rest[..split]).map_err(|_| Missing)?;
            rest = &rest[split + 4..];
            let len = rest
                .windows(end.len())
                .position(|v| v == end.as_bytes())
                .ok_or(Missing)?;
            if head.contains("name=\"file\"") {
                break &rest[..len];
            }
            rest = &rest[len + end.len()..];
        }
    } else {
        data
    };
    Ok(json!({"audio":STANDARD.encode(wav)}))
}
async fn inference(
    State(l): State<Listener>,
    Route(p): Route<Params>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Response> {
    let b = l.binding(&p)?;
    ensure(format!("/v1/{}", p["path"]) == b.workload_kind.openai_subpath())?;
    let content = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let body: Value = if b.workload_kind == WorkloadKind::AudioTranscription
        && !content.starts_with("application/json")
    {
        audio_body(content, &bytes)?
    } else {
        serde_json::from_slice(&bytes)?
    };
    let stream = body["stream"] == true;
    let req = net::InferenceRequest {
        request_id: RequestId::generate(),
        binding_id: b.binding_id,
        workload_kind: b.workload_kind,
        payload_json_bytes: serde_json::to_vec(&body)?,
        stream,
    };
    let bypass = headers
        .get("X-Popcorn-Bypass-Canary")
        .is_some_and(|v| v == "1");
    let mut rx = l.node.dispatch(req, None, bypass);
    let first = next_frame(&mut rx)
        .await
        .ok_or(NodeError::Code(Code::PeerDisconnected))?;
    match first {
        Frame::Error(e) => return Err(NodeError::Wire(e)),
        Frame::Interrupted(e) => return Ok(interrupted(e)),
        _ => {}
    }
    if !stream {
        let Frame::Chunk(data) = first else {
            return Err(Invalid("expected response"));
        };
        return match next_frame(&mut rx).await {
            Some(Frame::Completed { .. }) => {
                Ok(([(header::CONTENT_TYPE, "application/json")], data).into_response())
            }
            Some(Frame::Error(e)) => Err(NodeError::Wire(e)),
            Some(Frame::Interrupted(e)) => Ok(interrupted(e)),
            _ => Err(NodeError::Code(Code::PeerDisconnected)),
        };
    }
    let events = futures::stream::unfold(
        (Some(first), rx, false),
        |(first, mut rx, end)| async move {
            if end {
                return None;
            }
            let frame = match first {
                Some(f) => Some(f),
                None => next_frame(&mut rx).await,
            };
            let (event, end) = match frame {
                Some(Frame::Chunk(chunk)) => {
                    let data = serde_json::from_slice::<Value>(&chunk).ok()?;
                    (format!("data: {data}\n\n"), false)
                }
                Some(Frame::KeepAlive) => (": keep-alive\n\n".into(), false),
                Some(Frame::Completed { .. }) => ("data: [DONE]\n\n".into(), true),
                other => {
                    let body = match other {
                        Some(Frame::Interrupted(e)) => interruption_body(&e),
                        Some(Frame::Error(e)) => json!({"error":e}),
                        _ => {
                            json!({"error":WireError::new(Code::PeerDisconnected,"peer_disconnected")})
                        }
                    };
                    (format!("event: error\ndata: {body}\n\n"), true)
                }
            };
            Some((Ok::<_, std::convert::Infallible>(event), (None, rx, end)))
        },
    );
    Ok((
        [
            (header::CONTENT_TYPE, "text/event-stream"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Body::from_stream(events),
    )
        .into_response())
}
fn status_response(mut status: Value) -> Value {
    status["version"] = json!(env!("CARGO_PKG_VERSION"));
    status
}

async fn api_get(
    State(l): State<Listener>,
    Route(path): Route<String>,
    Query(q): Query<Params>,
) -> Result<Json<Value>> {
    let n = l.node;
    let parts: Vec<_> = path.split('/').collect();
    Ok(Json(match parts.as_slice() {
        ["status"] => status_response(n.status()?),
        ["collectives"] => n.status()?["collectives"].take(),
        ["usage"] => n.usage()?,
        ["models"] | ["requests"] => {
            if let Some(query) = q.get("query") {
                let sort = q.get("sort").map(String::as_str).unwrap_or("downloads");
                let results =
                    rt::ModelCatalogManager::search_huggingface_gguf_sorted(query, sort).await?;
                n.models_with_catalog(&results)?
            } else {
                n.models()?
            }
        }
        ["availability"] => n.availability(
            q.get("horizon_s")
                .map(|v| v.parse())
                .transpose()
                .map_err(|_| Invalid("invalid horizon"))?,
            q.get("collective").map(String::as_str),
            q.get("model").map(String::as_str),
        )?,
        ["endpoints"] => {
            json!({"endpoints":n.bindings().iter().map(|b|n.endpoint_info(&b.binding_id)).collect::<Result<Vec<_>>>()?})
        }
        ["endpoints", id] => n.endpoint_info(&BindingId::try_new(*id)?)?,
        _ => return Err(Missing),
    }))
}
fn field<T: serde::de::DeserializeOwned>(v: &Value, k: &str) -> Result<T> {
    Ok(serde_json::from_value(v[k].clone())?)
}
fn descriptor(v: &Value) -> Result<ModelDescriptor> {
    if let Some(id) = v.as_str() {
        return rt::ModelCatalogManager::bundled()
            .into_iter()
            .find(|m| m.id == id)
            .ok_or(Missing);
    }
    Ok(serde_json::from_value(v.clone())?)
}
async fn api_post(
    State(l): State<Listener>,
    Route(path): Route<String>,
    bytes: Bytes,
) -> Result<Json<Value>> {
    let v: Value = if bytes.is_empty() {
        json!({})
    } else {
        serde_json::from_slice(&bytes)?
    };
    let n = l.node;
    let parts: Vec<_> = path.split('/').collect();
    let result = match parts.as_slice() {
        ["control", "node-alias"] => {
            let alias = n.set_node_alias(field(&v, "node_alias")?)?;
            json!({"ok":true, "node_alias":alias})
        }
        ["control", "onboarding"] => {
            let completed = n.set_onboarding_completed(field(&v, "completed")?)?;
            json!({"ok":true, "onboarding_completed":completed})
        }
        ["control", action] => {
            match *action {
                "stop-now" => n.stop_now()?,
                "resume" => n.resume_auto()?,
                "pause" => n.pause_for(field(&v, "seconds")?)?,
                "quiet-hours" => n.update_quiet_hours(serde_json::from_value(
                    v.get("schedule").unwrap_or(&v).clone(),
                )?)?,
                "quota" => {
                    n.set_quota(field(&v, "bytes").or_else(|_| field(&v, "quota_bytes"))?)?
                }
                "profile" if v["target_id"].is_null() || v["target_id"] == "all" => {
                    n.set_all_sharing_profiles(field(&v, "profile")?)?
                }
                "profile" => {
                    n.set_sharing_profile(field(&v, "target_id")?, field(&v, "profile")?)?
                }
                "priority" => n.set_priority(&serde_json::from_value(v.clone())?)?,
                "policy" => n.set_policy(&field(&v, "target_id")?, &field(&v, "policy")?)?,
                _ => return Err(Missing),
            }
            json!({"ok":true})
        }
        ["collectives"] => json!(
            n.create_collective(
                field::<String>(&v, "name")?,
                if v["admission_policy"].is_null() {
                    AdmissionPolicy::AnyMember
                } else {
                    field(&v, "admission_policy")?
                }
            )
            .await?
        ),
        ["collectives", "join"] => {
            let qr = if let Some(s) = v["qr_base64url"].as_str().or(v["qr"].as_str()) {
                QrCommitment::from_token(s)?.encode().to_vec()
            } else {
                field(&v, "qr_bytes_146")?
            };
            let addr = serde_json::from_value(
                v.get("peer_addr_override")
                    .unwrap_or(&v["bootstrap_addr"])
                    .clone(),
            )?;
            json!(
                n.redeem_invite_ticket(
                    &qr,
                    addr,
                    v["node_alias"]
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| n.node_alias())
                )
                .await?
            )
        }
        ["collectives", id, "pair-phone"] => {
            json!({"qr_base64url": n.pair_phone(id.parse()?).await?})
        }
        ["collectives", id, "invite"] => {
            let hint = match field::<Option<std::net::SocketAddrV4>>(&v, "contact_hint")? {
                Some(addr) => ContactHint::IPv4Port(addr.ip().octets(), addr.port()),
                None => ContactHint::None,
            };
            json!(
                n.issue_invite_ticket(id.parse()?, v["confirm_on_redeem"] == true, hint)
                    .await?
            )
        }
        ["collectives", id, "confirm"] => {
            n.confirm_redemption(
                id.parse()?,
                &field::<String>(&v, "fingerprint")?,
                field(&v, "approve")?,
            )?;
            json!({"ok":true})
        }
        ["collectives", id, "peers"] => {
            let addr = v
                .get("peer_endpoint_addr")
                .or(v.get("addr"))
                .unwrap_or(&v["peer"]);
            let a = if let Some(txt) = addr.as_str() {
                serde_json::from_str(txt)?
            } else {
                serde_json::from_value(addr.clone())?
            };
            n.connect_peer(id.parse()?, a).await?;
            json!({"ok":true})
        }
        ["collectives", id, "block"] => {
            let id = id.parse()?;
            if v.get("member_id").is_some() {
                n.block_member(id, field(&v, "member_id")?)?
            } else {
                n.block_peer_locally(id, field(&v, "node_id")?)?
            }
            json!({"ok":true})
        }
        ["collectives", id, "revoke"] => {
            n.revoke_node_delegation(id.parse()?, field(&v, "node_id")?, field(&v, "serial")?)
                .await?;
            json!({"ok":true})
        }
        ["models", action] => {
            let target = if v["target_id"].is_null() {
                n.targets()
                    .into_iter()
                    .find(|t| t.enabled)
                    .ok_or(Missing)?
                    .id
            } else {
                field(&v, "target_id")?
            };
            if *action == "remove" {
                n.remove_model(&target, &field::<String>(&v, "model_id")?)?;
                json!({"ok":true})
            } else if *action == "context" {
                n.set_model_context(
                    &target,
                    &field::<String>(&v, "model_id")?,
                    field(&v, "context_tokens")?,
                )?;
                json!({"ok":true})
            } else {
                let source = match *action {
                    "import-local" => {
                        let path = field(&v, "path")?;
                        if let Some(d) = v.get("descriptor") {
                            ModelSource::VerifiedLocal(path, Box::new(descriptor(d)?))
                        } else {
                            ModelSource::Local(path)
                        }
                    }
                    "install" => descriptor(
                        v.get("descriptor")
                            .or(v.get("model"))
                            .unwrap_or(&v["model_id"]),
                    )?
                    .into(),
                    _ => return Err(Missing),
                };
                json!({"bindings":n.install_model(source,target,v["pin"]!=false).await?})
            }
        }
        ["requests"] => {
            let candidates = v["candidates"]
                .as_array()
                .ok_or(Missing)?
                .iter()
                .map(descriptor)
                .collect::<Result<Vec<_>>>()?;
            json!(
                n.submit_with_ttl(
                    field(&v, "collective_id")?,
                    candidates,
                    if v["desired_node_count"].is_null() {
                        1
                    } else {
                        field(&v, "desired_node_count")?
                    },
                    field::<Option<u64>>(&v, "ttl_s")?.unwrap_or(DEFAULT_MODEL_REQUEST_TTL_SECS)
                )
                .await?
            )
        }
        ["requests", id, "cancel"] => json!(n.cancel_model_request(RequestId::new(*id)).await?),
        ["requests", id, "accept"] => {
            let id = RequestId::new(*id);
            let target = match field(&v, "target_id")? {
                Some(target) => target,
                None => {
                    n.targets()
                        .into_iter()
                        .find(|t| t.enabled)
                        .ok_or(Missing)?
                        .id
                }
            };
            let sha = match field(&v, "sha256")? {
                Some(sha) => sha,
                None => {
                    let group = n.request_group(&id)?;
                    let request = group.lock().store.model_request(&id)?.ok_or(Missing)?.body;
                    ensure(request.is_open_at(now()))?;
                    request.candidates.first().ok_or(Missing)?.sha256.clone()
                }
            };
            json!(
                n.accept_on_target(id, Some(sha), Some(target), v["install_anyway"] == true)
                    .await?
            )
        }
        ["bind"] => {
            let addr = n
                .bind_alias_port(field(&v, "binding_id")?, field(&v, "port")?)
                .await?;
            json!({"port":addr.port(),"url":format!("http://{addr}/v1")})
        }
        _ => return Err(Missing),
    };
    Ok(Json(result))
}

#[test]
fn status_includes_package_version() {
    let status = status_response(json!({"node_alias": "Kitchen"}));
    assert_eq!(status["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(status["node_alias"], "Kitchen");
}
