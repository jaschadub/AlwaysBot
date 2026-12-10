//! A brain that runs as an agent in a local Symbiont runtime.
//!
//! AlwaysBot posts each request to Symbiont's HTTP input server (started by
//! `symbi up`). Symbiont runs its governed reasoning loop: the model call and
//! every tool call pass through the project's policies and are recorded in
//! its audit journal. The reply comes back in one piece.

use std::path::PathBuf;
use std::time::Duration;

use alwaysbot_core::config::SymbiontConfig;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::symbiont_env;
use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedSender;
use uuid::Uuid;

use crate::{Answer, Brain, BrainError, BrainRequest, Origin};

const NAME: &str = "symbiont";

/// Symbiont truncates caller instructions beyond this many bytes, so longer
/// instructions travel in the prompt instead.
const MAX_SYSTEM_PROMPT_BYTES: usize = 4096;

pub struct SymbiontBrain {
    client: reqwest::Client,
    url: String,
    token_env: String,
    /// The Symbiont project whose `.env` holds the token when the
    /// environment does not.
    project: Option<PathBuf>,
    timeout: Duration,
}

impl SymbiontBrain {
    pub fn new(config: &SymbiontConfig, timeout: Duration) -> Self {
        let path = config.path.trim_start_matches('/');
        Self {
            client: reqwest::Client::new(),
            url: format!("{}/{path}", config.url.trim_end_matches('/')),
            token_env: config.token_env.clone(),
            project: Paths::discover().ok().map(|paths| paths.symbiont()),
            timeout,
        }
    }

    /// Reads the token from this project's `.env` (when the environment
    /// does not set it) instead of the one in AlwaysBot's folder.
    pub fn with_project(mut self, project: Option<PathBuf>) -> Self {
        self.project = project;
        self
    }

    fn body(request: &BrainRequest) -> Value {
        let prompt = request.folded_prompt();
        if request.system.len() <= MAX_SYSTEM_PROMPT_BYTES {
            json!({"prompt": prompt, "system_prompt": request.system})
        } else {
            json!({"prompt": format!("{}\n\n{prompt}", request.system)})
        }
    }

    async fn call(&self, request: &BrainRequest) -> Result<(String, bool), BrainError> {
        let token = match &self.project {
            Some(dir) => symbiont_env::lookup_in(dir, &self.token_env, &self.token_env),
            None => std::env::var(&self.token_env)
                .ok()
                .filter(|token| !token.is_empty()),
        };
        // Symbiont requires a fresh identifier for every intended task.
        let mut http = self
            .client
            .post(&self.url)
            .header("Idempotency-Key", Uuid::new_v4().to_string())
            .json(&Self::body(request));
        if let Some(token) = &token {
            http = http.bearer_auth(token);
        }

        let response = http.send().await.map_err(|e| {
            if e.is_connect() {
                BrainError::unavailable(
                    NAME,
                    format!(
                        "nothing is listening at {}; start the runtime with `alwaysbot symbiont up`",
                        self.url
                    ),
                )
            } else {
                BrainError::failed(NAME, e)
            }
        })?;

        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|e| BrainError::failed(NAME, e))?;
        let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);

        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            let hint = if token.is_some() {
                format!("the token in {} was refused", self.token_env)
            } else {
                format!(
                    "set {} to the token given to `symbi up --http.token`, or run \
                     `alwaysbot symbiont init`, which keeps it in the Symbiont project's .env",
                    self.token_env
                )
            };
            return Err(BrainError::failed(NAME, format!("{status}: {hint}")));
        }
        if !status.is_success() {
            let detail = ["error", "message", "status"]
                .iter()
                .find_map(|key| body[key].as_str())
                .map(str::to_string)
                .unwrap_or_else(|| text.chars().take(300).collect());
            return Err(BrainError::failed(NAME, format!("{status}: {detail}")));
        }

        match body["response"].as_str() {
            Some(reply) if !reply.trim().is_empty() => {
                Ok((reply.to_string(), looked_up(&body["tool_runs"])))
            }
            _ => Err(BrainError::failed(
                NAME,
                "the runtime returned no response text",
            )),
        }
    }
}

/// Whether any of the runtime's `tool_runs` was a web lookup: the search
/// tool or the page reader. Symbiont names a run that reached ToolClad
/// `toolclad:<name>`, and a refused one by the bare name; both count, so
/// the label errs on the side of saying words left this computer.
fn looked_up(tool_runs: &Value) -> bool {
    tool_runs.as_array().into_iter().flatten().any(|run| {
        let tool = run["tool"].as_str().unwrap_or_default();
        let tool = tool.strip_prefix("toolclad:").unwrap_or(tool);
        tool == alwaysbot_core::web::SEARCH_TOOL || tool == alwaysbot_core::web::READER_TOOL
    })
}

impl SymbiontBrain {
    async fn timed(&self, request: &BrainRequest) -> Result<(String, bool), BrainError> {
        tokio::time::timeout(self.timeout, self.call(request))
            .await
            .map_err(|_| BrainError::Timeout {
                brain: NAME.to_string(),
                seconds: self.timeout.as_secs(),
            })?
    }
}

#[async_trait]
impl Brain for SymbiontBrain {
    fn name(&self) -> &str {
        NAME
    }

    async fn reply(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Result<String, BrainError> {
        let (reply, _) = self.timed(request).await?;
        let _ = sink.send(reply.clone());
        Ok(reply)
    }

    async fn answer(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Result<Answer, BrainError> {
        let (text, looked_up) = self.timed(request).await?;
        let _ = sink.send(text.clone());
        Ok(Answer {
            text,
            origin: Origin {
                brain: NAME.to_string(),
                reach: self.reach(),
                question_only: false,
                looked_up,
                asides: Vec::new(),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc::unbounded_channel;
    use wiremock::matchers::{body_json, header, header_exists, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn brain(url: String, token_env: &str) -> SymbiontBrain {
        let config = SymbiontConfig {
            url,
            token_env: token_env.to_string(),
            ..SymbiontConfig::default()
        };
        SymbiontBrain::new(&config, Duration::from_secs(5)).with_project(None)
    }

    fn request() -> BrainRequest {
        BrainRequest {
            system: "You are Pixel.".to_string(),
            history: Vec::new(),
            user: "hi".to_string(),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn posts_the_prompt_and_reads_the_response() {
        std::env::set_var("ALWAYSBOT_TEST_TOKEN_OK", "s3cret");
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/webhook"))
            .and(header("Authorization", "Bearer s3cret"))
            .and(header_exists("Idempotency-Key"))
            .and(body_json(
                json!({"prompt": "hi", "system_prompt": "You are Pixel."}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "status": "completed",
                "response": "[happy] Hello!",
                "tool_runs": [],
            })))
            .mount(&server)
            .await;

        let (tx, mut rx) = unbounded_channel();
        let reply = brain(server.uri(), "ALWAYSBOT_TEST_TOKEN_OK")
            .reply(&request(), &tx)
            .await
            .unwrap();
        assert_eq!(reply, "[happy] Hello!");
        assert_eq!(rx.recv().await.unwrap(), "[happy] Hello!");
    }

    #[tokio::test]
    async fn a_web_lookup_is_reported_with_the_answer() {
        std::env::set_var("ALWAYSBOT_TEST_TOKEN_LOOKUP", "s3cret");
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "status": "completed",
                "response": "[happy] Version 3.",
                "tool_runs": [
                    {"tool": "toolclad:weather", "input": {}, "output_preview": "{}"},
                    {"tool": "toolclad:search", "input": {"query": "x"}, "output_preview": "{}"}
                ],
            })))
            .mount(&server)
            .await;
        let (tx, _rx) = unbounded_channel();
        let brain = brain(
            format!("{}/webhook", server.uri()),
            "ALWAYSBOT_TEST_TOKEN_LOOKUP",
        );
        let answer = brain.answer(&request(), &tx).await.unwrap();
        assert_eq!(answer.text, "[happy] Version 3.");
        assert!(answer.origin.looked_up);

        assert!(looked_up(&json!([{"tool": "read_page"}])));
        assert!(!looked_up(&json!([{"tool": "toolclad:weather"}])));
        assert!(!looked_up(&json!([])));
        assert!(!looked_up(&Value::Null));
    }

    #[tokio::test]
    async fn long_instructions_move_into_the_prompt() {
        let mut request = request();
        request.system = "x".repeat(MAX_SYSTEM_PROMPT_BYTES + 1);
        let body = SymbiontBrain::body(&request);
        assert!(body.get("system_prompt").is_none());
        assert!(body["prompt"].as_str().unwrap().ends_with("\n\nhi"));
    }

    #[tokio::test]
    async fn explains_a_missing_token() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        let (tx, _rx) = unbounded_channel();
        let error = brain(server.uri(), "ALWAYSBOT_TEST_TOKEN_UNSET")
            .reply(&request(), &tx)
            .await
            .unwrap_err();
        assert!(matches!(error, BrainError::Failed { .. }));
        assert!(error.to_string().contains("ALWAYSBOT_TEST_TOKEN_UNSET"));
    }

    #[tokio::test]
    async fn surfaces_runtime_refusals() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(422)
                    .set_body_json(json!({"status": "failed", "error": "policy denied"})),
            )
            .mount(&server)
            .await;
        let (tx, _rx) = unbounded_channel();
        let error = brain(server.uri(), "ALWAYSBOT_TEST_TOKEN_UNSET")
            .reply(&request(), &tx)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("policy denied"));
    }

    #[tokio::test]
    async fn a_stopped_runtime_is_unavailable() {
        let (tx, _rx) = unbounded_channel();
        let error = brain(
            "http://127.0.0.1:1".to_string(),
            "ALWAYSBOT_TEST_TOKEN_UNSET",
        )
        .reply(&request(), &tx)
        .await
        .unwrap_err();
        assert!(matches!(error, BrainError::Unavailable { .. }));
        assert!(error.to_string().contains("alwaysbot symbiont up"));
    }
}
