use anyhow::{Context, Result, bail, ensure};
use futures::TryStreamExt;
use reqwest::{Client, Response, Url};
use serde_json::{Value, json};
use std::{
    io::{self, Write},
    path::Path,
    time::Duration,
};
use tokio::io::AsyncBufReadExt;
use tokio_util::io::StreamReader;
use zeroize::Zeroizing;

pub struct Node {
    pub base: String,
    token: Zeroizing<String>,
    http: Client,
}

pub fn segment(id: &str) -> Result<&str> {
    ensure!(
        !matches!(id, "" | "." | "..")
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b)),
        "invalid ID"
    );
    Ok(id)
}

pub fn origin(url: &str) -> Result<String> {
    let u = Url::parse(url)?;
    ensure!(
        u.scheme() == "http"
            && u.host_str() == Some("127.0.0.1")
            && u.username().is_empty()
            && u.password().is_none()
            && u.path() == "/"
            && u.query().is_none()
            && u.fragment().is_none(),
        "expected http://127.0.0.1:PORT"
    );
    Ok(u.origin().ascii_serialization())
}

impl Node {
    pub fn new(url: &str, dir: &Path) -> Result<Self> {
        let base = origin(url)?;
        let token = std::env::var("POPCORN_LOCAL_TOKEN")
            .or_else(|_| std::fs::read_to_string(dir.join("local_token")))
            .context("set POPCORN_LOCAL_TOKEN or supply data_dir/local_token")?;
        let token = Zeroizing::new(token.trim().to_owned());
        ensure!(!token.is_empty(), "empty local credential");
        let http = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(5))
            .read_timeout(Duration::from_secs(120))
            .build()?;
        Ok(Self { http, base, token })
    }

    // Sanitize before encoding the text fallback, including escaped values and keys.
    pub fn redact(&self, v: &mut Value) {
        let clean = |s: &str| s.replace(self.token.as_str(), "[redacted]");
        match v {
            Value::String(s) => *s = clean(s),
            Value::Array(a) => a.iter_mut().for_each(|v| self.redact(v)),
            Value::Object(m) => {
                for (k, mut v) in std::mem::take(m) {
                    if matches!(
                        k.to_ascii_lowercase().as_str(),
                        "authorization" | "local_token" | "popcorn_local_token"
                    ) {
                        continue;
                    }
                    self.redact(&mut v);
                    m.insert(clean(&k), v);
                }
            }
            _ => {}
        }
    }

    pub async fn get(&self, path: &str, query: &Value) -> Result<Value> {
        let request = self
            .http
            .get(format!("{}/api/v1/{path}", self.base))
            .query(query);
        self.send(request).await
    }
    pub async fn post(&self, path: &str, body: Value) -> Result<Value> {
        self.send(
            self.http
                .post(format!("{}/api/v1/{path}", self.base))
                .json(&body),
        )
        .await
    }
    async fn send(&self, request: reqwest::RequestBuilder) -> Result<Value> {
        let response = request.bearer_auth(self.token.as_str()).send().await?;
        let status = response.status();
        let bytes = response.bytes().await?;
        let mut value = if bytes.is_empty() {
            json!({})
        } else {
            serde_json::from_slice(&bytes).context("invalid Node response")?
        };
        self.redact(&mut value);
        ensure!(
            status.is_success(),
            "Node HTTP {status}: {}",
            reason(&value).unwrap_or("request failed")
        );
        Ok(value)
    }
    pub async fn endpoint(&self, id: &str) -> Result<Value> {
        self.get(&format!("endpoints/{}", segment(id)?), &json!({}))
            .await
    }
    pub async fn chat(&self, id: &str, mut body: Value, stream: bool, live: bool) -> Result<Value> {
        // The immutable path determines the model. The Node fills it from the binding.
        let id = popcorn_core::BindingId::try_new(id)?;
        body["stream"] = json!(stream);
        if stream {
            body["stream_options"] = json!({"include_usage":true});
        }
        let url = format!("{}/e/{id}/v1/chat/completions", self.base);
        let response = self
            .http
            .post(url)
            .bearer_auth(self.token.as_str())
            .json(&body)
            .send()
            .await?;
        let status = response.status();
        let mut result = if response
            .headers()
            .get("content-type")
            .and_then(|h| h.to_str().ok())
            .is_some_and(|s| s.starts_with("text/event-stream"))
        {
            read_stream(response, live).await?
        } else {
            let mut v: Value = response.json().await.context("invalid chat response")?;
            self.redact(&mut v);
            let mut state = Completion::default();
            if let Some(done) = state.consume(&v, false, live)? {
                done
            } else {
                ensure!(
                    status.is_success() && v.pointer("/choices/0/message").is_some(),
                    "invalid chat response ({status})"
                );
                state.finish(None)
            }
        };
        self.redact(&mut result);
        Ok(result)
    }
}

pub fn field<'a>(v: &'a Value, names: &[&str]) -> Result<&'a str> {
    [v, &v["binding"], &v["endpoint"]]
        .into_iter()
        .find_map(|obj| names.iter().find_map(|k| obj[k].as_str()))
        .filter(|s| !s.is_empty())
        .context("missing endpoint field")
}

fn reason(v: &Value) -> Option<&str> {
    [
        "/interruption/reason",
        "/error/reason",
        "/error/code",
        "/reason",
        "/code",
        "/error/type",
        "/error",
        "/type",
    ]
    .iter()
    .find_map(|p| v.pointer(p)?.as_str())
}

#[derive(Default)]
struct Completion {
    text: String,
    usage: Value,
    calls: std::collections::BTreeMap<u64, Value>,
}

impl Completion {
    fn finish(&self, error: Option<&str>) -> Value {
        let usage = if self.usage.is_object() {
            self.usage.clone()
        } else {
            json!({})
        };
        if let Some(reason) = error {
            return json!({"status":"interrupted","reason":reason,"partial_text":self.text,"usage":usage});
        }
        let mut result = json!({"status":"completed","text":self.text,"usage":usage});
        if !self.calls.is_empty() {
            result["tool_calls"] = json!(self.calls.values().collect::<Vec<_>>());
        }
        result
    }
    fn consume(&mut self, v: &Value, error_event: bool, live: bool) -> Result<Option<Value>> {
        for obj in [v, &v["error"], &v["interruption"]] {
            if obj["usage"].is_object() {
                self.usage = obj["usage"].clone();
            }
        }
        let code = reason(v).unwrap_or("stream_error");
        let interrupted = matches!(code, "node_preempted" | "quiet_hours" | "peer_disconnected");
        if interrupted || error_event || v["status"] == "interrupted" || !v["error"].is_null() {
            if !interrupted && !error_event && v["status"] != "interrupted" {
                bail!("chat rejected: {code}")
            }
            if let Some(partial) = v["partial_text"]
                .as_str()
                .or(v["error"]["partial_text"].as_str())
                .or(v["interruption"]["partial_text"].as_str())
                .filter(|s| !s.is_empty())
            {
                self.text = partial.to_owned();
            }
            return Ok(Some(self.finish(Some(code))));
        }
        let Some(choice) = v.pointer("/choices/0") else {
            return Ok(None);
        };
        let msg = choice.get("delta").unwrap_or(&choice["message"]);
        if let Some(text) = msg["content"].as_str() {
            self.text.push_str(text);
            if live {
                eprint!("{text}");
                io::stderr().flush()?;
            }
        }
        if let Some(calls) = msg["tool_calls"].as_array() {
            for (i, delta) in calls.iter().enumerate() {
                let call = self
                    .calls
                    .entry(delta["index"].as_u64().unwrap_or(i as u64))
                    .or_insert_with(|| json!({"function":{}}));
                for key in ["id", "type"] {
                    if !delta[key].is_null() {
                        call[key] = delta[key].clone();
                    }
                }
                for key in ["name", "arguments"] {
                    if let Some(s) = delta["function"][key].as_str() {
                        let prev = call["function"][key].as_str().unwrap_or_default();
                        call["function"][key] = json!(format!("{prev}{s}"));
                    }
                }
            }
        }
        Ok(None)
    }
}

async fn read_stream(response: Response, live: bool) -> Result<Value> {
    let mut lines = StreamReader::new(response.bytes_stream().map_err(io::Error::other)).lines();
    let mut state = Completion::default();
    let mut data = Vec::new();
    let mut event = String::new();
    loop {
        let line = lines.next_line().await.ok().flatten();
        match line.as_deref() {
            None | Some("") => {
                if !data.is_empty() {
                    let payload = data.join("\n");
                    if payload.trim() == "[DONE]" {
                        return Ok(state.finish(None));
                    }
                    let Ok(v) = serde_json::from_str(&payload) else {
                        return Ok(state.finish(Some("invalid_event")));
                    };
                    if let Some(done) = state.consume(&v, event == "error", live)? {
                        return Ok(done);
                    }
                }
                if line.is_none() {
                    return Ok(state.finish(Some("peer_disconnected")));
                }
                event.clear();
                data.clear();
            }
            Some(s) if s.starts_with("data:") => data.push(s[5..].trim_start().to_owned()),
            Some(s) if s.starts_with("event:") => event = s[6..].trim().to_owned(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loopback_only() {
        for url in [
            "https://127.0.0.1",
            "http://127.0.0.1@evil.com",
            "http://localhost",
            "http://127.0.0.1/path",
            "http://127.0.0.1?x",
        ] {
            assert!(origin(url).is_err())
        }
        for id in ["..", "a/b", "%2e", "x?y", "a#b"] {
            assert!(segment(id).is_err())
        }
    }
}
