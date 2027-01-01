//! A brain that calls an OpenAI-compatible chat completions endpoint and
//! streams the answer. Works with Ollama, LM Studio, llama.cpp and cloud APIs.

use std::sync::Arc;
use std::time::Duration;

use alwaysbot_core::config::DirectConfig;
use alwaysbot_core::memory::Role;
use alwaysbot_core::reach::Reach;
use async_trait::async_trait;
use futures_util::future::BoxFuture;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedSender;

use crate::unsloth::OwnTools;
use crate::{Brain, BrainError, BrainRequest};

const NAME: &str = "direct";

/// Adds the key to a request. Anthropic's model list wants its own header
/// beside the bearer token that its OpenAI-style chat endpoint takes.
pub fn authorize(http: reqwest::RequestBuilder, url: &str, key: &str) -> reqwest::RequestBuilder {
    let http = http.bearer_auth(key);
    if url.starts_with("https://api.anthropic.com/") {
        http.header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
    } else {
        http
    }
}

/// How long to wait for a server to take the connection. A computer at home
/// that is switched off never refuses, so without this a turn would wait for
/// the whole reply timeout before the model on this computer stands in.
const CONNECT_SECONDS: u64 = 4;

pub struct DirectBrain {
    name: String,
    client: reqwest::Client,
    url: String,
    model: String,
    api_key: Option<String>,
    /// Keeps the tools an Unsloth server has of its own off.
    own_tools: Arc<OwnTools>,
    temperature: f32,
    timeout: Duration,
    /// Whether whatever answers may have tools of its own: unknown for an
    /// agent or a server, none for a plain model.
    may_use_tools: bool,
    /// Whether an answer may be begun and thrown away: a model server, not
    /// an agent.
    starts_early: bool,
}

/// How long the model may take to load and read what is known already.
const READY_SECONDS: u64 = 120;

impl DirectBrain {
    pub fn new(config: &DirectConfig, timeout: Duration) -> Self {
        let client = client_for(&config.base_url);
        let api_key = api_key(&config.api_key_env);
        Self {
            name: NAME.to_string(),
            own_tools: Arc::new(OwnTools::new(
                client.clone(),
                &config.base_url,
                api_key.as_deref(),
            )),
            client,
            url: format!("{}/chat/completions", config.base_url.trim_end_matches('/')),
            model: config.model.clone(),
            api_key,
            temperature: config.temperature,
            timeout,
            may_use_tools: true,
            starts_early: false,
        }
    }

    /// A plain model that AlwaysBot hands no tools, so it looks nothing up
    /// and every value in its answer comes from what it was told or from
    /// its training.
    pub fn plain_model(mut self) -> Self {
        self.may_use_tools = false;
        self.starting_early()
    }

    /// A model server, where an answer begun too early does nothing but
    /// keep the model busy.
    pub fn starting_early(mut self) -> Self {
        self.starts_early = true;
        self
    }

    /// A personal agent, by its name in errors and answer labels. Its tools
    /// are its own business.
    pub fn agent(mut self, name: &str) -> Self {
        self.own_tools = Arc::new(OwnTools::left_alone(self.client.clone()));
        self.name = name.to_string();
        self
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
        if request.images.is_empty() {
            messages.push(json!({"role": "user", "content": request.user}));
        } else {
            // OpenAI-style content parts; Ollama's compatible endpoint
            // takes the same.
            let mut parts = vec![json!({"type": "text", "text": request.user})];
            for image in &request.images {
                parts.push(json!({"type": "image_url", "image_url": {"url": image.data_url()}}));
            }
            messages.push(json!({"role": "user", "content": parts}));
        }
        let model = request
            .vision_model
            .as_deref()
            .filter(|model| !request.images.is_empty() && !model.trim().is_empty())
            .unwrap_or(&self.model);
        let mut body = json!({
            "model": model,
            "messages": messages,
            "stream": true,
        });
        // 1 is every service's own default, and some newer models refuse
        // the setting altogether, so it is only sent when it says more.
        if (self.temperature - 1.0).abs() > f32::EPSILON {
            body["temperature"] = json!(self.temperature);
        }
        body
    }

    async fn stream(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Result<String, BrainError> {
        let unreachable =
            || BrainError::unavailable(&self.name, not_there(&self.url, cfg!(target_os = "macos")));
        let mut body = self.body(request);
        if self.own_tools.turn_off(&mut body).await.is_err() {
            return Err(unreachable());
        }
        let mut http = self.client.post(&self.url).json(&body);
        if let Some(key) = &self.api_key {
            http = authorize(http, &self.url, key);
        }
        let response = http.send().await.map_err(|e| {
            if e.is_connect() {
                unreachable()
            } else {
                BrainError::failed(&self.name, e)
            }
        })?;

        let status = response.status();
        if !status.is_success() {
            let detail = response.text().await.unwrap_or_default();
            let detail: String = detail.chars().take(300).collect();
            return Err(BrainError::failed(
                &self.name,
                format!("{} answered {status}: {detail}", self.url),
            ));
        }

        let mut full = String::new();
        let mut buffer: Vec<u8> = Vec::new();
        let mut bytes = response.bytes_stream();
        while let Some(chunk) = bytes.next().await {
            let chunk = chunk.map_err(|e| {
                // The model's server went away in the middle of the answer,
                // as when the system ends it for want of memory.
                BrainError::failed(
                    &self.name,
                    format!(
                        "the model stopped answering partway ({e}); it may have run out of \
                         memory, so try a smaller model"
                    ),
                )
            })?;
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
            return Err(BrainError::failed(&self.name, "the model returned no text"));
        }
        Ok(full)
    }
}

/// Whether the configured model can be used at the endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelStatus {
    /// The endpoint lists the model.
    Available,
    /// The endpoint answered with its models and this one is not among them.
    Missing { available: Vec<String> },
    /// The endpoint gave no usable list, so nothing can be said.
    Unknown(String),
}

/// Asks the endpoint which models it has and looks for the configured one.
///
/// A model server that is listening can still lack the model, and then every
/// chat request fails. This check finds that before the first chat does.
pub async fn model_status(config: &DirectConfig) -> ModelStatus {
    let url = format!("{}/models", config.base_url.trim_end_matches('/'));
    let mut http = client_for(&config.base_url)
        .get(&url)
        .timeout(Duration::from_secs(5));
    if let Some(key) = api_key(&config.api_key_env) {
        http = authorize(http, &url, &key);
    }
    let response = match http.send().await {
        Ok(response) => response,
        Err(error) => return ModelStatus::Unknown(format!("{url} did not answer: {error}")),
    };
    if !response.status().is_success() {
        return ModelStatus::Unknown(format!("{url} answered {}", response.status()));
    }
    let Ok(listing) = response.json::<Value>().await else {
        return ModelStatus::Unknown(format!("{url} did not answer with a model list"));
    };
    let Some(models) = listing["data"].as_array() else {
        return ModelStatus::Unknown(format!("{url} did not answer with a model list"));
    };
    let available: Vec<String> = models
        .iter()
        .filter_map(|model| model["id"].as_str())
        .map(str::to_string)
        .collect();
    if available.iter().any(|id| same_model(id, &config.model)) {
        ModelStatus::Available
    } else {
        ModelStatus::Missing { available }
    }
}

/// Whether `model` on the `direct` brain's server takes pictures. Ollama
/// says so itself (`/api/show`, "vision" among its capabilities); for other
/// servers, or when Ollama does not answer, the model's name decides
/// (`alwaysbot_core::screenshot::likely_vision`).
pub async fn sees_images(config: &DirectConfig, model: &str) -> bool {
    let base = config.base_url.trim_end_matches('/');
    let root = base.strip_suffix("/v1").unwrap_or(base);
    let asked = reqwest::Client::new()
        .post(format!("{root}/api/show"))
        .timeout(Duration::from_secs(5))
        .json(&json!({"model": model}))
        .send()
        .await;
    if let Ok(response) = asked {
        if response.status().is_success() {
            if let Ok(shown) = response.json::<Value>().await {
                if let Some(capabilities) = shown["capabilities"].as_array() {
                    return capabilities.iter().any(|c| c.as_str() == Some("vision"));
                }
            }
        }
    }
    alwaysbot_core::screenshot::likely_vision(model)
}

pub(crate) use alwaysbot_core::endpoints::same_model;

/// The key in the variable `name`: from this process's environment, else
/// from AlwaysBot's `keys.env` (keys saved in the settings window), else
/// from the Symbiont project's `.env`, so a key is set once and never
/// written to the configuration. `None` for no variable or an empty one.
pub(crate) fn api_key(name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    alwaysbot_core::keys::lookup(name).or_else(|| alwaysbot_core::symbiont_env::lookup(name, name))
}

/// An HTTP client for `base_url`. A proxy would carry a request meant for
/// this computer or the user's own network somewhere else, so only the
/// cloud goes through one.
pub(crate) fn client_for(base_url: &str) -> reqwest::Client {
    let builder = reqwest::Client::builder().connect_timeout(Duration::from_secs(CONNECT_SECONDS));
    let builder = if Reach::of_url(base_url) == Reach::Cloud {
        builder
    } else {
        builder.no_proxy()
    };
    builder.build().unwrap_or_default()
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
        &self.name
    }

    fn may_use_tools(&self) -> bool {
        self.may_use_tools
    }

    fn can_start_early(&self) -> bool {
        self.starts_early
    }

    /// Asks for a single token, so the server loads the model and keeps
    /// its work on everything before the user's words.
    fn get_ready(&self, request: &BrainRequest) -> Option<BoxFuture<'static, ()>> {
        let mut body = self.body(request);
        body["stream"] = json!(false);
        body["max_tokens"] = json!(1);
        let mut http = self
            .client
            .post(&self.url)
            .timeout(Duration::from_secs(READY_SECONDS));
        if let Some(key) = &self.api_key {
            http = authorize(http, &self.url, key);
        }
        let own_tools = Arc::clone(&self.own_tools);
        Some(Box::pin(async move {
            // A server that is not there shows when the message is sent.
            if own_tools.turn_off(&mut body).await.is_ok() {
                let _ = http.json(&body).send().await;
            }
        }))
    }

    async fn reply(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Result<String, BrainError> {
        tokio::time::timeout(self.timeout, self.stream(request, sink))
            .await
            .map_err(|_| BrainError::Timeout {
                brain: self.name.clone(),
                seconds: self.timeout.as_secs(),
            })?
    }
}

/// Why a server could not be reached. A Mac keeps apps from the local
/// network until the user allows it, and that looks the same.
fn not_there(url: &str, on_a_mac: bool) -> String {
    let mut why = format!("nothing is listening at {url}");
    if on_a_mac && Reach::of_url(url) == Reach::MyServer {
        why.push_str(
            ", or macOS keeps AlwaysBot from it: see System Settings > Privacy & Security > \
             Local Network",
        );
    }
    why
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
            ..Default::default()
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

    #[test]
    fn pictures_go_as_content_parts_to_the_vision_model() {
        let brain = brain("http://127.0.0.1:1/v1".to_string());
        let plain = brain.body(&request());
        assert_eq!(plain["model"], "test-model");
        assert_eq!(plain["messages"][2]["content"], "hi");
        let seeing = BrainRequest {
            images: vec![crate::Image {
                mime: "image/png".to_string(),
                base64: "iVBORw==".to_string(),
            }],
            vision_model: Some("llava:13b".to_string()),
            ..request()
        };
        let body = brain.body(&seeing);
        assert_eq!(body["model"], "llava:13b");
        assert_eq!(
            body["messages"][2]["content"],
            json!([
                {"type": "text", "text": "hi"},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,iVBORw=="}},
            ])
        );
        // The earlier messages stay text.
        assert_eq!(body["messages"][1]["content"], "earlier");
        // A vision model is only for requests with pictures.
        let no_pictures = BrainRequest {
            vision_model: Some("llava:13b".to_string()),
            ..request()
        };
        assert_eq!(brain.body(&no_pictures)["model"], "test-model");
    }

    #[tokio::test]
    async fn ollama_says_whether_a_model_sees() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/show"))
            .and(body_partial_json(json!({"model": "seeing"})))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"capabilities": ["completion", "vision"]})),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/show"))
            .and(body_partial_json(json!({"model": "gemma4:12b"})))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"capabilities": ["completion"]})),
            )
            .mount(&server)
            .await;
        let config = DirectConfig {
            base_url: format!("{}/v1", server.uri()),
            ..DirectConfig::default()
        };
        assert!(sees_images(&config, "seeing").await);
        // Ollama's word beats the name.
        assert!(!sees_images(&config, "gemma4:12b").await);
        // No answer: the name decides.
        let gone = DirectConfig {
            base_url: "http://127.0.0.1:1/v1".to_string(),
            ..DirectConfig::default()
        };
        assert!(sees_images(&gone, "llava:7b").await);
        assert!(!sees_images(&gone, "qwen3:8b").await);
    }

    #[test]
    fn a_missing_tag_means_latest() {
        assert!(same_model("gemma4:12b", "gemma4:12b"));
        assert!(same_model("llama3:latest", "llama3"));
        assert!(same_model("llama3", "llama3:latest"));
        assert!(!same_model("gemma4:4b", "gemma4:12b"));
        assert!(!same_model("gemma4:latest", "gemma4:12b"));
        assert!(same_model("org/model", "org/model"));
    }

    async fn status_with(listing: Value, model: &str) -> ModelStatus {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .respond_with(ResponseTemplate::new(200).set_body_json(listing))
            .mount(&server)
            .await;
        let config = DirectConfig {
            base_url: format!("{}/v1", server.uri()),
            model: model.to_string(),
            api_key_env: String::new(),
            ..DirectConfig::default()
        };
        model_status(&config).await
    }

    #[tokio::test]
    async fn finds_a_model_the_endpoint_lists() {
        let listing = json!({"data": [{"id": "llama3:latest"}, {"id": "gemma4:12b"}]});
        assert_eq!(
            status_with(listing.clone(), "gemma4:12b").await,
            ModelStatus::Available
        );
        assert_eq!(status_with(listing, "llama3").await, ModelStatus::Available);
    }

    #[tokio::test]
    async fn notices_a_model_that_is_not_downloaded() {
        let listing = json!({"data": [{"id": "llama3:latest"}]});
        assert_eq!(
            status_with(listing, "gemma4:12b").await,
            ModelStatus::Missing {
                available: vec!["llama3:latest".to_string()]
            }
        );
    }

    #[tokio::test]
    async fn an_endpoint_without_a_list_is_unknown() {
        let status = status_with(json!({"error": "nope"}), "gemma4:12b").await;
        assert!(matches!(status, ModelStatus::Unknown(_)));
    }

    #[test]
    fn a_mac_is_told_of_the_local_network_setting() {
        let mine = "http://192.168.1.20:11434/v1/chat/completions";
        assert!(not_there(mine, true).contains("Local Network"));
        assert!(!not_there(mine, false).contains("Local Network"));
        assert!(!not_there("http://127.0.0.1:11434/v1", true).contains("Local Network"));
    }

    #[tokio::test]
    async fn unsloth_answers_without_its_own_tools() {
        let server = crate::unsloth::tests::stand_in("t", json!([])).await;
        let off = json!({"enable_tools": false, "tool_choice": "none"});
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .and(body_partial_json(off))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "data: {\"choices\":[{\"delta\":{\"content\":\"Hi\"}}]}\n\ndata: [DONE]\n\n",
            ))
            .expect(2)
            .mount(&server)
            .await;
        let brain = brain(format!("{}/v1", server.uri()));
        brain.get_ready(&request()).unwrap().await;
        let (tx, _rx) = unbounded_channel();
        assert_eq!(brain.reply(&request(), &tx).await.unwrap(), "Hi");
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
