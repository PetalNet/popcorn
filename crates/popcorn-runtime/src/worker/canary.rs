use super::*;

pub(super) fn audio_request(client: &Client, url: &str, audio: &[u8]) -> reqwest::RequestBuilder {
    let boundary = uuid::Uuid::new_v4().to_string();
    let mut data=format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"sample.wav\"\r\nContent-Type: audio/wav\r\n\r\n").into_bytes();
    data.extend(audio);
    data.extend(format!("\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"response_format\"\r\n\r\njson\r\n--{boundary}--\r\n").bytes());
    client
        .post(url)
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(data)
}

fn silence() -> Vec<u8> {
    // 1 second of mono PCM at 16 kHz.
    let mut wav = b"RIFF".to_vec();
    wav.extend(32036u32.to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 1, 0]);
    wav.extend(16000u32.to_le_bytes());
    wav.extend(32000u32.to_le_bytes());
    wav.extend([2, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend(32000u32.to_le_bytes());
    wav.resize(32044, 0);
    wav
}

fn has_text(obj: &Value) -> bool {
    ["content", "reasoning_content", "reasoning"]
        .iter()
        .any(|k| obj[*k].as_str().is_some_and(|s| !s.is_empty()))
}

fn empty_tool_args(v: &Value) -> bool {
    match v.as_str() {
        Some(s) if s.trim().is_empty() => true,
        Some(s) => serde_json::from_str::<Value>(s).ok() == Some(json!({})),
        None => v.is_null() || v == &json!({}),
    }
}

pub struct CapabilityCanaryRunner {
    client: Client,
}
impl CapabilityCanaryRunner {
    pub fn new() -> Result<Self> {
        Ok(Self {
            client: crate::local_client()?,
        })
    }
    async fn json(&self, url: &str, body: Value) -> Result<Value> {
        Ok(self
            .client
            .post(url)
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }
    pub async fn run(
        &self,
        port: u16,
        kind: WorkloadKind,
        context: u32,
    ) -> Result<CapabilityCanaryResult> {
        let base = format!("http://127.0.0.1:{port}");
        let health = self.client.get(format!("{base}/health")).send().await?;
        if kind == ImageGeneration && health.status().as_u16() == 404 {
            self.client
                .get(format!("{base}/v1/models"))
                .send()
                .await?
                .error_for_status()?;
        } else {
            let health = health.error_for_status()?;
            if !health.status().is_success()
                || health
                    .json::<Value>()
                    .await
                    .ok()
                    .and_then(|v| v["status"].as_str().map(|s| s != "ok" && s != "ready"))
                    .unwrap_or(false)
            {
                return Err(Invalid("worker unhealthy"));
            }
        }
        let mut caps = CapabilityCanaryResult {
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
        };
        let url = format!("{base}{}", kind.openai_subpath());
        match kind {
            ChatCompletions => {
                let mut body = json!({
                    "messages":[{"role":"user","content":"Say OK"}],
                    "max_tokens":32,
                    "temperature":0,
                    "reasoning_budget":0,
                    "chat_template_kwargs":{"enable_thinking":false}
                });
                let reply = self.json(&url, body.clone()).await?;
                caps.chat = reply.pointer("/choices/0/message").is_some_and(has_text);
                body["stream"] = json!(true);
                if let Ok(r) = self.client.post(&url).json(&body).send().await
                    && r.status().is_success()
                    && r.headers()
                        .get("content-type")
                        .and_then(|s| s.to_str().ok())
                        .is_some_and(|v| v.starts_with("text/event-stream"))
                    && let Ok(text) = r.text().await
                {
                    let mut delta = false;
                    for line in text
                        .lines()
                        .filter_map(|l| l.strip_prefix("data:"))
                        .map(str::trim)
                    {
                        if line == "[DONE]" {
                            caps.stream = delta;
                            break;
                        }
                        let Ok(v) = serde_json::from_str::<Value>(line) else {
                            break;
                        };
                        delta |= v.pointer("/choices/0/delta").is_some_and(has_text);
                    }
                }
                for (tool_choice, temp) in [
                    (json!("required"), 0.2),
                    (json!({"type":"function","function":{"name":"ping"}}), 0.6),
                ] {
                    let tool = json!({
                        "messages":[{"role":"user","content":"Call ping with no arguments."}],
                        "tools":[{"type":"function","function":{"name":"ping","parameters":{"type":"object","properties":{}}}}],
                        "tool_choice":tool_choice,
                        "max_tokens":256,
                        "temperature":temp,
                        "repeat_penalty":1.2,
                        "reasoning_budget":0,
                        "chat_template_kwargs":{"enable_thinking":false}
                    });
                    if let Ok(v) = self.json(&url, tool).await
                        && let Some(f) = v.pointer("/choices/0/message/tool_calls/0/function")
                        && f["name"] == "ping"
                        && empty_tool_args(&f["arguments"])
                    {
                        caps.tools = true;
                        break;
                    }
                }
                let schema = json!({
                    "messages":[{"role":"user","content":"Return the requested object."}],
                    "response_format":{"type":"json_schema","json_schema":{"name":"probe","strict":true,"schema":{"type":"object","properties":{"ok":{"type":"boolean","enum":[true]}},"required":["ok"],"additionalProperties":false}}},
                    "max_tokens":64,
                    "reasoning_budget":0,
                    "chat_template_kwargs":{"enable_thinking":false}
                });
                if let Ok(v) = self.json(&url, schema).await {
                    caps.json_schema = v
                        .pointer("/choices/0/message/content")
                        .and_then(Value::as_str)
                        .and_then(|s| serde_json::from_str::<Value>(s).ok())
                        == Some(json!({"ok":true}));
                }
            }
            Embeddings => {
                let v = self.json(&url, json!({"input":"test"})).await?;
                caps.embeddings = v
                    .pointer("/data/0/embedding")
                    .and_then(Value::as_array)
                    .is_some_and(|a| !a.is_empty() && a.iter().all(Value::is_number));
            }
            ImageGeneration => {
                let v=self.json(&url,json!({"prompt":"blue","size":"256x256","n":1,"response_format":"b64_json"})).await?;
                caps.image_generation = v
                    .pointer("/data/0/b64_json")
                    .and_then(Value::as_str)
                    .is_some_and(image_header);
            }
            AudioTranscription => {
                let v: Value = audio_request(&self.client, &url, &silence())
                    .send()
                    .await?
                    .error_for_status()?
                    .json()
                    .await?;
                caps.audio_transcription = v["text"].is_string();
            }
        }
        if matches!(kind, ChatCompletions | Embeddings)
            && let Ok(resp) = self.client.get(format!("{base}/props")).send().await
            && resp.status().is_success()
            && let Ok(props) = resp.json::<Value>().await
        {
            if let Some(n) = props
                .pointer("/default_generation_settings/n_ctx")
                .and_then(Value::as_u64)
            {
                caps.max_context_tokens = n.min(context as u64) as u32;
            }
            if kind == ChatCompletions && props["modalities"]["vision"] == true {
                // Solid red PNG. Require actual image interpretation.
                let vision = json!({
                    "messages":[{"role":"user","content":[
                        {"type":"image_url","image_url":{"url":"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC"}},
                        {"type":"text","text":"What color is the image? One word."}
                    ]}],"max_tokens":8,"temperature":0
                });
                if let Ok(v) = self.json(&url, vision).await {
                    caps.vision = v
                        .pointer("/choices/0/message/content")
                        .and_then(Value::as_str)
                        .is_some_and(|s| {
                            s.trim().trim_end_matches('.').eq_ignore_ascii_case("red")
                        });
                }
            }
        }
        if matches!(kind, ChatCompletions | Embeddings) && caps.max_context_tokens == 0 {
            return Err(Invalid("unverified context capacity"));
        }
        caps.verified_at_unix = chrono::Utc::now().timestamp();
        Ok(caps)
    }
}

// Decode only the magic bytes, without allocating another image-sized buffer.
pub(super) fn image_header(encoded: &str) -> bool {
    let data = encoded.trim_end_matches('=');
    if !encoded.len().is_multiple_of(4) || encoded.len() - data.len() > 2 {
        return false;
    }
    let mut header = [0u8; 8];
    let mut bits = 0u16;
    let mut count = 0;
    let mut len = 0;
    for byte in data.bytes() {
        let digit = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return false,
        };
        if len < header.len() {
            bits = (bits << 6) | u16::from(digit);
            count += 6;
            if count >= 8 {
                count -= 8;
                header[len] = (bits >> count) as u8;
                len += 1;
            }
        }
    }
    header == *b"\x89PNG\r\n\x1a\n" || header.starts_with(b"\xff\xd8\xff")
}

#[test]
fn checks_media_signature() {
    assert!(!image_header("AQID"));
    assert!(!image_header("iVBORw0KGgo!"));
    assert!(image_header("/9j/4AAQ"));
    assert!(image_header("iVBORw0KGgo="));
}

#[test]
fn reasoning_models_pass_text_and_empty_tool_arg_checks() {
    assert!(has_text(&json!({"content": "OK"})));
    assert!(has_text(
        &json!({"content": "", "reasoning_content": "thinking..."})
    ));
    assert!(has_text(&json!({"reasoning": "step 1"})));
    assert!(!has_text(&json!({"content": "", "reasoning_content": ""})));
    assert!(empty_tool_args(&json!("{}")));
    assert!(empty_tool_args(&json!("")));
    assert!(empty_tool_args(&json!({})));
    assert!(!empty_tool_args(&json!("{\"x\":1}")));
}
