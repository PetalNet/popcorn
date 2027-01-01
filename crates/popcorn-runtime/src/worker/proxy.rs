use super::*;

struct Request<'a> {
    inner: &'a Inner,
    generation: u64,
    cancel: watch::Receiver<Option<Code>>,
    url: String,
    in_flight: bool,
}
impl Drop for Request<'_> {
    fn drop(&mut self) {
        let mut state = self.inner.state.lock().unwrap();
        if self.inner.gen_id() != self.generation {
            return;
        }
        if self.in_flight {
            // Atomic workers may keep computing after TCP disconnect. Never
            // release the slot to another request while that work survives.
            self.inner.invalidate(&mut state, Code::PeerDisconnected);
        } else if let Some(s) = &mut state.session {
            s.busy = false;
            s.last_used = Instant::now();
        }
    }
}
impl Request<'_> {
    fn record(&self, start: f32, rate: Option<f32>, basis: SpeedBasis) {
        let mut state = self.inner.state.lock().unwrap();
        if self.inner.gen_id() != self.generation {
            return;
        }
        let speed = &mut state.speed;
        if basis == SpeedBasis::Bench && speed.basis == SpeedBasis::Recent {
            return;
        }
        let blend = |old: Option<f32>, new: f32| {
            Some(if speed.basis == basis {
                old.map_or(new, |v| v * 0.75 + new * 0.25)
            } else {
                new
            })
        };
        speed.start_s = blend(speed.start_s, start);
        if let Some(rate) = rate.filter(|n| n.is_finite() && *n > 0.) {
            speed.tok_s = blend(speed.tok_s, rate)
        }
        speed.basis = basis;
    }
}

impl WorkerSupervisor {
    async fn admit(&self, kind: WorkloadKind, body: &Value) -> Result<Request<'_>> {
        if self.0.config.kind != kind {
            return Err(RuntimeError::Code(Code::UnsupportedCapability));
        }
        let caps = self.start().await?;
        if matches!(kind, ChatCompletions | Embeddings) {
            check_context(body, caps.max_context_tokens)?;
        }
        if kind == ChatCompletions
            && (!caps.stream
                || (!caps.tools
                    && body.get("tools").is_some_and(|v| match v {
                        Value::Null => false,
                        Value::Array(a) => !a.is_empty(),
                        _ => true,
                    }))
                || (!caps.json_schema && body["response_format"]["type"] == "json_schema")
                || (!caps.vision
                    && body["messages"].as_array().is_some_and(|a| {
                        a.iter().any(|m| {
                            m["content"]
                                .as_array()
                                .is_some_and(|parts| parts.iter().any(|p| p["type"] == "image_url"))
                        })
                    })))
        {
            return Err(RuntimeError::Code(Code::UnsupportedCapability));
        }
        let mut state = self.0.state.lock().unwrap();
        if state.paused {
            return Err(interrupted(Code::NodePreempted, None));
        }
        let s = state
            .session
            .as_mut()
            .filter(|s| s.caps.is_some())
            .ok_or(interrupted(Code::NodePreempted, None))?;
        if s.busy {
            return Err(RuntimeError::Code(Code::QueueFull));
        }
        s.busy = true;
        Ok(Request {
            inner: &self.0,
            generation: self.load_gen(),
            cancel: s.cancel.subscribe(),
            in_flight: false,
            url: format!("http://127.0.0.1:{}{}", s.port, kind.openai_subpath()),
        })
    }
    pub async fn execute_embeddings(&self, body: Value) -> Result<Value> {
        self.atomic(Embeddings, body, None).await
    }
    pub async fn execute_image_generation(&self, mut body: Value) -> Result<Value> {
        if !body.is_object() {
            return Err(Invalid("expected image request object"));
        }
        body["response_format"] = json!("b64_json");
        self.atomic(ImageGeneration, body, None).await
    }
    pub async fn execute_audio_transcription(&self, wav: &[u8]) -> Result<Value> {
        self.atomic(AudioTranscription, Value::Null, Some(wav))
            .await
    }
    async fn atomic(&self, kind: WorkloadKind, body: Value, wav: Option<&[u8]>) -> Result<Value> {
        let mut request = self.admit(kind, &body).await?;
        let mut cancel = request.cancel.clone();
        let classifier = &self.0.config.classifier;
        let start = Instant::now();
        let work = async {
            if classifier.is_enabled() {
                let input = wav.map(hex::encode).unwrap_or_else(|| body.to_string());
                classifier.enforce(&input).await?
            }
            request.in_flight = true;
            let builder = match wav {
                Some(audio) => canary::audio_request(&self.0.client, &request.url, audio),
                None => self.0.client.post(&request.url).json(&body),
            };
            let value: Value = builder.send().await?.error_for_status()?.json().await?;
            request.in_flight = false;
            if kind == ImageGeneration {
                let images = value["data"]
                    .as_array()
                    .ok_or(Invalid("missing image data"))?;
                if images.is_empty()
                    || images.iter().any(|v| {
                        v.get("url").is_some()
                            || !v["b64_json"].as_str().is_some_and(canary::image_header)
                    })
                {
                    return Err(Invalid("expected inline images"));
                }
            }
            if classifier.is_enabled() {
                classify_atomic(classifier.as_ref(), &value).await?;
            }
            request.record(start.elapsed().as_secs_f32(), None, SpeedBasis::Recent);
            Ok(value)
        };
        tokio::select! {biased;
        _=cancel.changed()=>Err(interrupted(cancel.borrow().unwrap_or(Code::NodePreempted),None)),
        value=work=>map_disconnect(value,None),
        }
    }
    /// Each callback receives a complete OpenAI SSE JSON frame. Dropping this
    /// future drops the HTTP body and releases the slot without a detached pump.
    pub async fn execute_chat_stream(
        &self,
        body: Value,
        emit: impl FnMut(Value) -> Result<()> + Send,
    ) -> Result<String> {
        self.stream(body, emit, SpeedBasis::Recent).await
    }
    pub async fn micro_benchmark(&self) -> Result<Speed> {
        self.start().await?;
        let body =
            json!({"messages":[{"role":"user","content":"Count from 1 to 100"}],"max_tokens":32});
        if let Ok(r) = timeout(
            Duration::from_secs(2),
            self.stream(body, |_| Ok(()), SpeedBasis::Bench),
        )
        .await
        {
            r?;
        }
        Ok(self.speed())
    }
    async fn stream(
        &self,
        mut body: Value,
        mut emit: impl FnMut(Value) -> Result<()> + Send,
        basis: SpeedBasis,
    ) -> Result<String> {
        if !body.is_object() {
            return Err(Invalid("expected chat object"));
        }
        body["stream"] = json!(true);
        if body.get("stream_options").is_none() {
            body["stream_options"] = json!({"include_usage":true});
        }
        let mut request = self.admit(ChatCompletions, &body).await?;
        let mut cancel = request.cancel.clone();
        let classifier = &self.0.config.classifier;
        let mut partial = String::new();
        let mut outputs = StreamOutputs::default();
        let start = Instant::now();
        let work = async {
            if classifier.is_enabled() {
                classifier.enforce(&body.to_string()).await?
            }
            request.in_flight = true;
            let mut response = self
                .0
                .client
                .post(&request.url)
                .json(&body)
                .send()
                .await?
                .error_for_status()?;
            let mut buffer = Vec::new();
            let mut first = None;
            let mut chunks = 0u64;
            let mut measured = None;
            while let Some(bytes) = response.chunk().await? {
                buffer.extend_from_slice(&bytes);
                while let Some(i) = buffer.iter().position(|b| *b == b'\n') {
                    let line = buffer.drain(..=i).collect::<Vec<_>>();
                    let line = std::str::from_utf8(&line).map_err(|_| Invalid("invalid SSE"))?;
                    let Some(data) = line.strip_prefix("data:").map(str::trim) else {
                        continue;
                    };
                    if let Some(reason) = *request.cancel.borrow() {
                        return Err(interrupted(reason, None));
                    }
                    if data == "[DONE]" {
                        request.in_flight = false;
                        if let Some(t) = first {
                            let tokens = measured.unwrap_or(chunks);
                            let rate = tokens.saturating_sub(1) as f32
                                / (start.elapsed().as_secs_f32() - t);
                            request.record(t, Some(rate), basis);
                        }
                        return Ok(());
                    }
                    let frame: Value = serde_json::from_str(data)?;
                    if frame.get("error").is_some() {
                        return Err(interrupted(Code::PeerDisconnected, None));
                    }
                    if let Some(n) = frame
                        .pointer("/usage/completion_tokens")
                        .and_then(Value::as_u64)
                    {
                        measured = Some(n)
                    }
                    if classifier.is_enabled() {
                        outputs.check(classifier.as_ref(), &frame).await?;
                    }
                    if let Some(delta) = frame["choices"]
                        .as_array()
                        .and_then(|choices| {
                            choices
                                .iter()
                                .enumerate()
                                .find(|(i, c)| c["index"].as_u64().unwrap_or(*i as u64) == 0)
                        })
                        .and_then(|(_, choice)| choice["delta"]["content"].as_str())
                        .filter(|s| !s.is_empty())
                    {
                        let t = *first.get_or_insert_with(|| start.elapsed().as_secs_f32());
                        chunks += 1;
                        partial.push_str(delta);
                        if basis == SpeedBasis::Bench && chunks > 1 {
                            request.record(
                                t,
                                Some((chunks - 1) as f32 / (start.elapsed().as_secs_f32() - t)),
                                basis,
                            );
                        }
                    }
                    if let Some(reason) = *request.cancel.borrow() {
                        return Err(interrupted(reason, None));
                    }
                    emit(frame)?;
                }
            }
            Err(interrupted(Code::PeerDisconnected, None))
        };
        let result = tokio::select! {biased;
        _=cancel.changed()=>Err(interrupted(cancel.borrow().unwrap_or(Code::NodePreempted),None)),
        value=work=>value,
        };
        match result {
            Ok(()) => Ok(partial),
            Err(RuntimeError::Interrupted(mut p)) => {
                p.partial_text = Some(partial);
                Err(RuntimeError::Interrupted(p))
            }
            Err(e) => map_disconnect(Err(e), Some(partial)),
        }
    }
}
fn map_disconnect<T>(res: Result<T>, partial: Option<String>) -> Result<T> {
    match res {
        Err(RuntimeError::Http(e))
            if e.is_connect() || e.is_body() || e.is_request() || e.is_decode() =>
        {
            Err(interrupted(Code::PeerDisconnected, partial))
        }
        other => other,
    }
}

// Without a tokenizer use a conservative byte estimate for text, counting
// explicit token IDs individually. Include chat framing and tool schemas.
fn check_context(body: &Value, limit: u32) -> Result<()> {
    let mut completion = 0;
    for key in ["max_tokens", "max_completion_tokens", "n_predict"] {
        if let Some(value) = body.get(key).filter(|v| !v.is_null()) {
            completion =
                completion.max(value.as_u64().ok_or(Invalid("invalid completion budget"))?);
        }
    }
    fn estimate(v: &Value) -> u64 {
        match v {
            Value::String(s) => (s.len() as u64).div_ceil(4),
            Value::Array(a) => a.iter().map(estimate).sum(),
            Value::Number(_) => 1,
            Value::Null => 0,
            _ => (v.to_string().len() as u64).div_ceil(4),
        }
    }
    let prompt: u64 = ["messages", "input", "prompt", "tools", "functions"]
        .iter()
        .map(|key| estimate(&body[key]))
        .sum();
    if limit == 0 || completion.saturating_add(prompt) > u64::from(limit) {
        return Err(Invalid("request exceeds verified context"));
    }
    Ok(())
}

async fn classify_atomic(classifier: &dyn PolicyClassifier, value: &Value) -> Result<()> {
    for item in std::iter::once(value).chain(value["data"].as_array().into_iter().flatten()) {
        for field in ["text", "caption", "b64_json", "revised_prompt"] {
            if let Some(text) = item[field].as_str() {
                classifier.enforce(text).await?;
            }
        }
    }
    Ok(())
}

#[derive(Default)]
struct StreamOutputs(std::collections::HashMap<(u64, Channel), String>);
#[derive(Hash, PartialEq, Eq)]
enum Channel {
    Content,
    Reasoning,
    Tool(u64),
}
impl StreamOutputs {
    async fn append(
        &mut self,
        classifier: &dyn PolicyClassifier,
        index: u64,
        channel: Channel,
        fragment: &Value,
    ) -> Result<()> {
        if fragment.is_null() {
            return Ok(());
        }
        let text = fragment.as_str().ok_or(Invalid("invalid output delta"))?;
        let accumulated = self.0.entry((index, channel)).or_default();
        accumulated.push_str(text);
        classifier.enforce(accumulated).await
    }
    async fn check(&mut self, classifier: &dyn PolicyClassifier, frame: &Value) -> Result<()> {
        for (i, choice) in frame["choices"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let index = choice["index"].as_u64().unwrap_or(i as u64);
            let delta = &choice["delta"];
            self.append(classifier, index, Channel::Content, &delta["content"])
                .await?;
            self.append(
                classifier,
                index,
                Channel::Reasoning,
                &delta["reasoning_content"],
            )
            .await?;
            for (j, tool) in delta["tool_calls"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                let id = tool["index"].as_u64().unwrap_or(j as u64);
                self.append(
                    classifier,
                    index,
                    Channel::Tool(id),
                    &tool["function"]["arguments"],
                )
                .await?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::KeywordRuleClassifier;

    fn policy() -> KeywordRuleClassifier {
        KeywordRuleClassifier {
            rules: vec![("blocked".into(), "test".into())],
        }
    }

    #[tokio::test]
    async fn split_channels_follow_choice_and_tool_indices() {
        for channel in ["content", "reasoning_content", "tool_calls"] {
            let frame = |index: u64, id: u64, text: &str| {
                let delta = if channel == "tool_calls" {
                    json!({"tool_calls":[{"index":id,"function":{"arguments":text}}]})
                } else {
                    json!({(channel):text})
                };
                json!({"choices":[{"index":index,"delta":delta}]})
            };
            let mut outputs = StreamOutputs::default();
            outputs.check(&policy(), &frame(2, 7, "blo")).await.unwrap();
            outputs
                .check(&policy(), &frame(0, 7, "cked"))
                .await
                .unwrap();
            if channel == "tool_calls" {
                outputs
                    .check(&policy(), &frame(2, 8, "cked"))
                    .await
                    .unwrap();
            }
            assert_eq!(
                outputs
                    .check(&policy(), &frame(2, 7, "cked"))
                    .await
                    .unwrap_err()
                    .code(),
                Some(Code::PolicyRejected)
            );
        }
    }

    #[tokio::test]
    async fn atomic_fields_and_data_items() {
        for key in ["caption", "text", "b64_json"] {
            let item = json!({(key):"blocked"});
            for value in [item.clone(), json!({"data":[{},item]})] {
                assert_eq!(
                    classify_atomic(&policy(), &value).await.unwrap_err().code(),
                    Some(Code::PolicyRejected)
                );
            }
        }
    }
}
