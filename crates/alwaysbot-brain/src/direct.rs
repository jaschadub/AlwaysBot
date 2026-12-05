//! A brain that calls an OpenAI-compatible chat completions endpoint and
//! streams the answer. Works with Ollama, LM Studio, llama.cpp and cloud APIs.

use std::time::Duration;

use alwaysbot_core::config::DirectConfig;
use alwaysbot_core::memory::Role;
use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedSender;

use crate::{Brain, BrainError, BrainRequest};

const NAME: &str = "direct";

pub struct DirectBrain {
    client: reqwest::Client,
    url: String,
    model: String,
    api_key: Option<String>,
    temperature: f32,
    timeout: Duration,
}

impl DirectBrain {
    pub fn new(config: &DirectConfig, timeout: Duration) -> Self {
        let api_key = (!config.api_key_env.is_empty())
            .then(|| std::env::var(&config.api_key_env).ok())
            .flatten()
            .filter(|key| !key.is_empty());
        Self {
            client: reqwest::Client::new(),
            url: format!("{}/chat/completions", config.base_url.trim_end_matches('/')),
            model: config.model.clone(),
            api_key,
            temperature: config.temperature,
            timeout,
        }
    }

    fn body(&self, request: &BrainRequest) -> Value {
        let mut messages = vec![json!({"role": "system", "content": request.system})];
        for turn in &request.history {
            let role = match turn.role {
                Role::User => "user",
                Role::Bot => "assistant",
            };
            messages.push(json!({"role": role, "content": turn.text}));
        }
        messages.push(json!({"role": "user", "content": request.user}));
        json!({
            "model": self.model,
            "messages": messages,
            "temperature": self.temperature,
            "stream": true,
        })
    }

    async fn stream(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Result<String, BrainError> {
        let mut http = self.client.post(&self.url).json(&self.body(request));
        if let Some(key) = &self.api_key {
            http = http.bearer_auth(key);
        }
        let response = http.send().await.map_err(|e| {
            if e.is_connect() {
                BrainError::unavailable(NAME, format!("nothing is listening at {}", self.url))
            } else {
                BrainError::failed(NAME, e)
            }
        })?;

        let status = response.status();
        if !status.is_success() {
            let detail = response.text().await.unwrap_or_default();
            let detail: String = detail.chars().take(300).collect();
            return Err(BrainError::failed(
                NAME,
                format!("{} answered {status}: {detail}", self.url),
            ));
        }

        let mut full = String::new();
        let mut buffer: Vec<u8> = Vec::new();
        let mut bytes = response.bytes_stream();
        while let Some(chunk) = bytes.next().await {
            let chunk = chunk.map_err(|e| BrainError::failed(NAME, e))?;
            buffer.extend_from_slice(&chunk);
            while let Some(newline) = buffer.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = buffer.drain(..=newline).collect();
                if let Some(text) = delta_text(&String::from_utf8_lossy(&line)) {
                    full.push_str(&text);
                    let _ = sink.send(text);
                }
            }
        }
        if let Some(text) = delta_text(&String::from_utf8_lossy(&buffer)) {
            full.push_str(&text);
            let _ = sink.send(text);
        }

        if full.trim().is_empty() {
            return Err(BrainError::failed(NAME, "the model returned no text"));
        }
        Ok(full)
    }
}

/// Extracts the text of one server-sent event line, if it carries any.
fn delta_text(line: &str) -> Option<String> {
    let data = line.trim().strip_prefix("data:")?.trim();
    if data == "[DONE]" {
        return None;
    }
    let event: Value = serde_json::from_str(data).ok()?;
    let text = event["choices"][0]["delta"]["content"].as_str()?;
    (!text.is_empty()).then(|| text.to_string())
}

#[async_trait]
impl Brain for DirectBrain {
    fn name(&self) -> &str {
        NAME
    }

    async fn reply(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Result<String, BrainError> {
        tokio::time::timeout(self.timeout, self.stream(request, sink))
            .await
            .map_err(|_| BrainError::Timeout {
                brain: NAME.to_string(),
                seconds: self.timeout.as_secs(),
            })?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alwaysbot_core::memory::Turn;
    use tokio::sync::mpsc::unbounded_channel;
    use wiremock::matchers::{body_partial_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn brain(base_url: String) -> DirectBrain {
        let config = DirectConfig {
            base_url,
            model: "test-model".to_string(),
            ..DirectConfig::default()
        };
        DirectBrain::new(&config, Duration::from_secs(5))
    }

    fn request() -> BrainRequest {
        BrainRequest {
            system: "be brief".to_string(),
            history: vec![Turn {
                role: Role::Bot,
                text: "earlier".to_string(),
                at: Default::default(),
            }],
            user: "hi".to_string(),
        }
    }

    #[test]
    fn parses_event_lines() {
        let line = r#"data: {"choices":[{"delta":{"content":"Hel"}}]}"#;
        assert_eq!(delta_text(line), Some("Hel".to_string()));
        assert_eq!(delta_text("data: [DONE]"), None);
        assert_eq!(delta_text(": keep-alive"), None);
        assert_eq!(delta_text(r#"data: {"choices":[{"delta":{}}]}"#), None);
    }

    #[tokio::test]
    async fn streams_and_joins_the_reply() {
        let server = MockServer::start().await;
        let sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"[happy] Hel\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"lo!\"}}]}\n\n",
            "data: [DONE]\n\n",
        );
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .and(body_partial_json(json!({
                "model": "test-model",
                "stream": true,
                "messages": [
                    {"role": "system", "content": "be brief"},
                    {"role": "assistant", "content": "earlier"},
                    {"role": "user", "content": "hi"},
                ],
            })))
            .respond_with(ResponseTemplate::new(200).set_body_raw(sse, "text/event-stream"))
            .mount(&server)
            .await;

        let (tx, mut rx) = unbounded_channel();
        let reply = brain(format!("{}/v1/", server.uri()))
            .reply(&request(), &tx)
            .await
            .unwrap();
        assert_eq!(reply, "[happy] Hello!");
        assert_eq!(rx.recv().await.unwrap(), "[happy] Hel");
        assert_eq!(rx.recv().await.unwrap(), "lo!");
    }

    #[tokio::test]
    async fn reports_http_errors_as_failures() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(404).set_body_string("model not found"))
            .mount(&server)
            .await;
        let (tx, _rx) = unbounded_channel();
        let error = brain(format!("{}/v1", server.uri()))
            .reply(&request(), &tx)
            .await
            .unwrap_err();
        assert!(matches!(error, BrainError::Failed { .. }));
        assert!(error.to_string().contains("model not found"));
    }

    #[tokio::test]
    async fn reports_a_closed_port_as_unavailable() {
        let (tx, _rx) = unbounded_channel();
        let error = brain("http://127.0.0.1:1/v1".to_string())
            .reply(&request(), &tx)
            .await
            .unwrap_err();
        assert!(matches!(error, BrainError::Unavailable { .. }));
    }
}
