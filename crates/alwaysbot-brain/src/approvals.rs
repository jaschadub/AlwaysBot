//! Tool calls that wait for the user's answer.
//!
//! Symbiont holds a call that needs approval in its escalation queue until
//! someone decides or the time runs out, which counts as no. While a reply
//! is on its way, the front end asks a [`Gatekeeper`] what is held, puts it
//! to the user and passes the answer back. [`SymbiontGate`] does this through
//! the runtime API (`GET /api/v1/approvals`, `POST .../approve` or `.../deny`),
//! which needs the token `symbi up` was started with in `SYMBIONT_API_TOKEN`.

use std::path::PathBuf;
use std::time::Duration;

/// The runtime no longer holds the call: it was answered elsewhere (such
/// as with `alwaysbot approvals allow`) or ran out of time.
pub const GONE: &str = "that request is gone: it ran out of time or was answered";

/// How an answer that came too late reads in a chat.
pub fn late_answer(error: &str) -> String {
    if error == GONE {
        "already answered elsewhere, or it ran out of time".to_string()
    } else {
        format!("the answer did not reach the runtime: {error}")
    }
}

use alwaysbot_core::approval::{Held, Standing};
use alwaysbot_core::config::{BrainConfig, BrainKind, SymbiontConfig};
use alwaysbot_core::paths::Paths;
use alwaysbot_core::skills::queue;
use alwaysbot_core::symbiont_env;
use async_trait::async_trait;
use serde_json::{json, Value};

use crate::lookups::{self, Ruling};

/// The answer to a held tool call, and for a no, why it is a no: the model
/// is told, so its reply does not read as if the tool had failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Yes,
    /// The user said no.
    No,
    /// The user did not answer in time.
    NoAnswer,
    /// The user's settings turn every tool call down.
    Locked,
}

impl Verdict {
    pub fn from_allow(allow: bool) -> Self {
        if allow {
            Self::Yes
        } else {
            Self::No
        }
    }

    pub fn allows(self) -> bool {
        self == Self::Yes
    }

    /// What the runtime passes on to the model with the answer.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Yes => "allowed by the user",
            Self::No => {
                "the user said no to this tool call, so it was not run. The tool \
                 itself works. Do not call it again for this request; tell the user \
                 you did not do it because they said no"
            }
            Self::NoAnswer => {
                "the user did not answer the question about this tool call in time, \
                 so it was not run. The tool itself works. Do not call it again for \
                 this request; tell the user you did not do it because they did not \
                 answer"
            }
            Self::Locked => {
                "the user's settings turn down every tool call (permissions are \
                 locked), so it was not run. Do not call it again; tell the user that \
                 their settings do not let you use tools"
            }
        }
    }
}

/// Something that knows which tool calls wait for an answer and takes it.
#[async_trait]
pub trait Gatekeeper: Send + Sync {
    /// The calls waiting now.
    async fn held(&self) -> Result<Vec<Held>, String>;
    /// Lets the call run, or turns it down.
    async fn decide(&self, id: &str, allow: bool) -> Result<(), String>;
    /// Like [`Gatekeeper::decide`], with why a no is a no where the
    /// runtime can pass that on.
    async fn answer(&self, id: &str, answer: Verdict) -> Result<(), String> {
        self.decide(id, answer.allows()).await
    }
}

/// Symbiont's approval queue, through its runtime API.
pub struct SymbiontGate {
    client: reqwest::Client,
    base: String,
    token_env: String,
    /// The Symbiont project whose `.env` holds the token when the
    /// environment does not.
    project: Option<PathBuf>,
}

impl SymbiontGate {
    pub fn new(config: &SymbiontConfig) -> Self {
        Self {
            // The runtime is on this machine; a proxy must not see the token.
            client: reqwest::Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(5))
                .build()
                .unwrap_or_default(),
            base: config.api_url.trim_end_matches('/').to_string(),
            token_env: config.api_token_env.clone(),
            project: Paths::discover().ok().map(|paths| paths.symbiont()),
        }
    }

    /// Reads the token from this project's `.env` (when the environment
    /// does not set it) instead of the one in AlwaysBot's folder.
    pub fn with_project(mut self, project: Option<PathBuf>) -> Self {
        self.project = project;
        self
    }

    /// The held calls AlwaysBot lets run without asking, by id.
    pub(crate) async fn runs_by_itself(&self) -> Result<Vec<String>, String> {
        let list = self.read("approvals").await?;
        Ok(self
            .ruled(&list)
            .into_iter()
            .filter(|(_, ruling)| *ruling == Ruling::Runs)
            .map(|(held, _)| held.id)
            .collect())
    }

    /// The held calls in `list`, each with what AlwaysBot does about it.
    fn ruled(&self, list: &Value) -> Vec<(Held, Ruling)> {
        let standing = Paths::discover()
            .map(|paths| Standing::load(&paths.standing_answers()))
            .unwrap_or_default();
        list.as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let mut held = parse_held(entry)?;
                let ruling = match &self.project {
                    Some(project) => lookups::rule(project, &standing, &held.tool, entry),
                    None => Ruling::Ask,
                };
                held.after_private = ruling == Ruling::AfterPrivate;
                Some((held, ruling))
            })
            .collect()
    }

    fn token(&self) -> Result<String, String> {
        let from_file = self.project.as_deref().and_then(|dir| {
            symbiont_env::read(&symbiont_env::env_file(dir)).remove(symbiont_env::API_TOKEN)
        });
        std::env::var(&self.token_env)
            .ok()
            .filter(|token| !token.is_empty())
            .or(from_file)
            .filter(|token| !token.is_empty())
            .ok_or_else(|| {
                format!(
                    "set {} to the SYMBIONT_API_TOKEN that `symbi up` was started with \
                     (or run `alwaysbot symbiont init`, which keeps it in the Symbiont \
                     project's .env), so the bot can ask you before a tool runs",
                    self.token_env
                )
            })
    }

    /// Whether a token for the runtime API is set.
    pub fn has_token(&self) -> bool {
        self.token().is_ok()
    }

    /// Reads `what` from the runtime API, such as "agents".
    pub async fn read(&self, what: &str) -> Result<Value, String> {
        let response = self
            .send(self.client.get(format!("{}/api/v1/{what}", self.base)))
            .await?;
        if !response.status().is_success() {
            return Err(format!(
                "the runtime API answered {} when asked for {what}",
                response.status()
            ));
        }
        response
            .json()
            .await
            .map_err(|e| format!("the runtime API sent something unreadable: {e}"))
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<reqwest::Response, String> {
        let response = request
            .bearer_auth(self.token()?)
            .send()
            .await
            .map_err(|e| format!("the runtime API at {} did not answer: {e}", self.base))?;
        let status = response.status();
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(format!(
                "the runtime API refused the token in {}; it must match SYMBIONT_API_TOKEN \
                 where `symbi up` runs",
                self.token_env
            ));
        }
        Ok(response)
    }
}

/// The commands of skills a coding agent wants to run for the bot
/// ([`alwaysbot_core::skills::queue`]).
pub struct SkillGate {
    /// AlwaysBot's folder.
    home: PathBuf,
}

#[async_trait]
impl Gatekeeper for SkillGate {
    async fn held(&self) -> Result<Vec<Held>, String> {
        queue::attend(&self.home);
        Ok(queue::held(&self.home))
    }

    async fn decide(&self, id: &str, allow: bool) -> Result<(), String> {
        self.answer(id, Verdict::from_allow(allow)).await
    }

    async fn answer(&self, id: &str, answer: Verdict) -> Result<(), String> {
        let said = if answer.allows() {
            Ok(())
        } else {
            Err(answer.reason())
        };
        match queue::settle(&self.home, id, said) {
            Ok(true) => Ok(()),
            Ok(false) => Err(GONE.into()),
            Err(e) => Err(format!("could not write the answer: {e}")),
        }
    }
}

/// Builds the gatekeeper for the configured brain: Symbiont holds the calls
/// of its tools, and Claude Code gets the user's skills from AlwaysBot. The
/// other brains have no tools AlwaysBot could ask about.
pub fn gatekeeper(config: &BrainConfig) -> Option<Box<dyn Gatekeeper>> {
    match config.kind {
        BrainKind::Symbiont => Some(Box::new(SymbiontGate::new(&config.symbiont))),
        BrainKind::ClaudeCode => {
            let home = Paths::discover().ok()?.home;
            Some(Box::new(SkillGate { home }))
        }
        _ => None,
    }
}

/// Text for one argument value: strings as they are, anything else as JSON.
fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// Reads one entry of Symbiont's list of held actions. Only tool calls that
/// still wait are kept.
pub fn parse_held(entry: &Value) -> Option<Held> {
    if entry["kind"].as_str()? != "tool_call" {
        return None;
    }
    if entry["status"]
        .as_str()
        .is_some_and(|status| status != "pending")
    {
        return None;
    }
    let id = entry["id"].as_str()?.to_string();
    let invocation = &entry["context_snapshot"]["invocation"];
    let tool = invocation["action"]["name"]
        .as_str()
        .or_else(|| invocation["action"]["ToolCall"]["name"].as_str())
        .or_else(|| entry["summary"].as_str()?.strip_prefix("tool_call "))
        .unwrap_or("a tool")
        .trim()
        .to_string();
    let mut arguments = Vec::new();
    match &invocation["arguments"] {
        Value::Object(map) => {
            for (name, value) in map {
                arguments.push((name.clone(), shown(value)));
            }
        }
        Value::Null => {}
        other => arguments.push(("arguments".to_string(), shown(other))),
    }
    Some(Held {
        id,
        tool,
        arguments,
        after_private: false,
    })
}

#[async_trait]
impl Gatekeeper for SymbiontGate {
    async fn held(&self) -> Result<Vec<Held>, String> {
        let list = self.read("approvals").await?;
        // What runs by itself is answered by the brain that waits for the
        // reply (`lookups::while_answering`), so it is no question.
        Ok(self
            .ruled(&list)
            .into_iter()
            .filter(|(_, ruling)| *ruling != Ruling::Runs)
            .map(|(held, _)| held)
            .collect())
    }

    async fn decide(&self, id: &str, allow: bool) -> Result<(), String> {
        self.answer(id, Verdict::from_allow(allow)).await
    }

    async fn answer(&self, id: &str, answer: Verdict) -> Result<(), String> {
        self.answer_as(id, answer, answer.reason()).await
    }
}

impl SymbiontGate {
    /// Answers a held call, with the `reason` the runtime keeps.
    pub(crate) async fn answer_as(
        &self,
        id: &str,
        answer: Verdict,
        reason: &str,
    ) -> Result<(), String> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(format!("`{id}` is not an approval id"));
        }
        let verb = if answer.allows() { "approve" } else { "deny" };
        let response = self
            .send(
                self.client
                    .post(format!("{}/api/v1/approvals/{id}/{verb}", self.base))
                    .json(&json!({ "reason": reason })),
            )
            .await?;
        match response.status().as_u16() {
            200..=299 => Ok(()),
            404 | 410 => Err(GONE.into()),
            409 => Err("that request was already answered".into()),
            status => Err(format!("the runtime API answered {status}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// The shape Symbiont 3.0 sends for a held tool call.
    fn entry() -> Value {
        json!({
            "id": "6f1c2d1e-3a7b-4c55-9a0e-1b2c3d4e5f60",
            "agent_id": "alwaysbot",
            "kind": "tool_call",
            "summary": "tool_call set_light",
            "reason": "exact-call human approval required",
            "context_snapshot": {
                "approval_id": "9a0e1b2c-0000-0000-0000-000000000000",
                "invocation": {
                    "fingerprint": "abc",
                    "action": {"ToolCall": {"call_id": "c1", "name": "set_light", "arguments": "{}"}},
                    "arguments": {"room": "kitchen", "on": true},
                    "contract": null,
                    "resolved": null
                },
                "iteration": 1
            },
            "created_at": "2026-12-06T10:00:00Z",
            "expires_at": "2026-12-06T10:02:00Z",
            "status": "pending"
        })
    }

    #[test]
    fn reads_a_held_tool_call() {
        let held = parse_held(&entry()).unwrap();
        assert_eq!(held.id, "6f1c2d1e-3a7b-4c55-9a0e-1b2c3d4e5f60");
        assert_eq!(held.tool, "set_light");
        assert!(held.arguments.contains(&("room".into(), "kitchen".into())));
        assert!(held.arguments.contains(&("on".into(), "true".into())));
    }

    #[test]
    fn falls_back_to_the_summary_and_skips_other_kinds() {
        let mut bare = entry();
        bare["context_snapshot"] = Value::Null;
        let held = parse_held(&bare).unwrap();
        assert_eq!(held.tool, "set_light");
        assert!(held.arguments.is_empty());

        let mut schedule = entry();
        schedule["kind"] = json!("schedule");
        assert!(parse_held(&schedule).is_none());
        let mut done = entry();
        done["status"] = json!("approved");
        assert!(parse_held(&done).is_none());
    }

    fn gate(server: &MockServer, token_env: &str) -> SymbiontGate {
        let config = SymbiontConfig {
            api_url: server.uri(),
            api_token_env: token_env.to_string(),
            ..SymbiontConfig::default()
        };
        SymbiontGate::new(&config).with_project(None)
    }

    #[tokio::test]
    async fn lists_and_answers_through_the_runtime_api() {
        std::env::set_var("ALWAYSBOT_TEST_API_TOKEN_OK", "adm1n");
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/approvals"))
            .and(header("Authorization", "Bearer adm1n"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([entry()])))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(
                "/api/v1/approvals/6f1c2d1e-3a7b-4c55-9a0e-1b2c3d4e5f60/deny",
            ))
            .and(body_json(json!({"reason": Verdict::No.reason()})))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/v1/approvals/gone-1/approve"))
            .respond_with(ResponseTemplate::new(410))
            .mount(&server)
            .await;

        let gate = gate(&server, "ALWAYSBOT_TEST_API_TOKEN_OK");
        let held = gate.held().await.unwrap();
        assert_eq!(held.len(), 1);
        gate.decide(&held[0].id, false).await.unwrap();
        let gone = gate.decide("gone-1", true).await.unwrap_err();
        assert!(gone.contains("gone"), "{gone}");
        assert!(gate.decide("../agents", true).await.is_err());
    }

    #[tokio::test]
    async fn says_what_to_set_without_a_token() {
        let server = MockServer::start().await;
        let error = gate(&server, "ALWAYSBOT_TEST_API_TOKEN_UNSET")
            .held()
            .await
            .unwrap_err();
        assert!(error.contains("ALWAYSBOT_TEST_API_TOKEN_UNSET"), "{error}");
        assert!(error.contains("SYMBIONT_API_TOKEN"), "{error}");
    }

    #[tokio::test]
    async fn a_skills_command_is_held_and_answered() {
        let dir = tempfile::tempdir().unwrap();
        let gate = SkillGate {
            home: dir.path().to_path_buf(),
        };
        let waiting = queue::put(dir.path(), "a1", "skill_run", "records", "add 5").unwrap();
        assert_eq!(gate.held().await.unwrap()[0].id, "a1");
        gate.answer("a1", Verdict::No).await.unwrap();
        assert!(waiting.answer().unwrap().unwrap_err().contains("said no"));
        drop(waiting);
        assert_eq!(gate.decide("a1", true).await.unwrap_err(), GONE);
    }

    #[test]
    fn only_a_symbiont_brain_has_a_gatekeeper() {
        let mut config = BrainConfig::default();
        assert!(gatekeeper(&config).is_none());
        config.kind = BrainKind::Symbiont;
        assert!(gatekeeper(&config).is_some());
    }
}
