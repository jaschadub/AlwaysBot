//! A brain that runs as an agent in a local Symbiont runtime.
//!
//! AlwaysBot posts each request to Symbiont's HTTP input server (started by
//! `symbi up`). Symbiont runs its governed reasoning loop: the model call and
//! every tool call pass through the project's policies and are recorded in
//! its audit journal. The reply comes back in one piece.

use std::path::PathBuf;
use std::time::Duration;

use alwaysbot_core::activity;
use alwaysbot_core::config::SymbiontConfig;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::source_page::{self, SourcePage};
use alwaysbot_core::symbiont_env;
use alwaysbot_core::web;
use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedSender;
use uuid::Uuid;

use crate::approvals::SymbiontGate;
use crate::lookups;
use crate::{Answer, Brain, BrainError, BrainRequest, Origin};

mod unfinished;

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
    /// Answers for lookups on the web that need no question.
    gate: SymbiontGate,
    timeout: Duration,
    /// Where tool runs are recorded in the activity log; `None` records
    /// nothing (tests).
    activity: Option<Paths>,
}

impl SymbiontBrain {
    pub fn new(config: &SymbiontConfig, timeout: Duration) -> Self {
        let path = config.path.trim_start_matches('/');
        Self {
            client: reqwest::Client::new(),
            url: format!("{}/{path}", config.url.trim_end_matches('/')),
            token_env: config.token_env.clone(),
            project: Paths::discover().ok().map(|paths| paths.symbiont()),
            gate: SymbiontGate::new(config),
            timeout,
            activity: None,
        }
    }

    /// Records the tools Symbiont ran for a reply in the activity log in
    /// `paths`' folder.
    pub fn with_activity(mut self, paths: Option<Paths>) -> Self {
        self.activity = paths;
        self
    }

    /// Notes each tool call of the reply in the activity log: the ones that
    /// ran, with where their data went, and the ones that were turned down.
    fn record_tools(&self, body: &Value) {
        self.record_runs(tool_runs(body));
    }

    fn record_runs(&self, runs: impl IntoIterator<Item = ToolRun>) {
        let Some(paths) = &self.activity else { return };
        let project = paths.symbiont();
        for run in runs {
            let entry = match run {
                ToolRun::Ran(tool) => activity::tool_entry(
                    &project,
                    activity::Kind::Tool,
                    format!("ran {tool}"),
                    &tool,
                ),
                // Nothing reached the tool, so nothing left this computer.
                ToolRun::Refused(tool) => {
                    activity::Entry::new(activity::Kind::Tool, format!("did not run {tool}"))
                        .target(tool)
                }
            };
            activity::record(
                paths,
                entry.allowed_by(activity::preset_of(&project)).brain(NAME),
            );
        }
    }

    /// Reads the token from this project's `.env` (when the environment
    /// does not set it) instead of the one in AlwaysBot's folder.
    pub fn with_project(mut self, project: Option<PathBuf>) -> Self {
        self.gate = self.gate.with_project(project.clone());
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

    /// Asks the runtime, and once more when the model stopped without a
    /// word after looking things up (a "no-progress turn", which small
    /// local models do now and then) and every tool it ran only reads, so
    /// running them again does no harm. The same goes for a tool that only
    /// reads and failed, which ends the whole request in Symbiont (see
    /// [`unfinished`]).
    ///
    /// When the user asks for the web ("find online"), the prompt says to
    /// use the search tool now, and an answer given without any search is
    /// asked for once more: small local models otherwise reach for the
    /// user's own tools again, or say they searched when they did not.
    async fn call(&self, request: &BrainRequest) -> Result<Called, BrainError> {
        let note = self.web_note(request);
        let first = match self.call_once(request, false, note).await {
            Err(Failure {
                again: Some(why), ..
            }) => {
                return self
                    .call_once(request, true, &format!("{note}{why}"))
                    .await
                    .map_err(|failure| failure.error)
            }
            other => other.map_err(|failure| failure.error)?,
        };
        let repeatable = first.ran.iter().all(|tool| {
            self.project
                .as_deref()
                .is_some_and(|project| alwaysbot_core::permissions::repeatable(project, tool))
        });
        if note != web::WEB_ASKED_NOTE || first.looked_up || !repeatable {
            return Ok(first);
        }
        match self
            .call_once(
                request,
                true,
                &format!("{note}{}", web::WEB_NOT_SEARCHED_NOTE),
            )
            .await
        {
            Ok(second) if second.looked_up => Ok(second),
            _ => Ok(first),
        }
    }

    /// What the prompt gets when the user asks for the web: use the search
    /// tool, or say there is none. Empty otherwise.
    fn web_note(&self, request: &BrainRequest) -> &'static str {
        if !web::asks_for_web(&request.user) {
            return "";
        }
        let has_search = self.project.as_deref().is_some_and(|project| {
            project
                .join("tools")
                .join(format!("{}.clad.toml", web::SEARCH_TOOL))
                .exists()
        });
        if has_search {
            web::WEB_ASKED_NOTE
        } else {
            web::NO_SEARCH_NOTE
        }
    }

    /// Whether every tool the runtime ran for `body` can run again.
    fn repeatable(&self, body: &Value) -> bool {
        tool_runs(body).iter().all(|run| match run {
            ToolRun::Refused(_) => true,
            ToolRun::Ran(tool) => self
                .project
                .as_deref()
                .is_some_and(|project| alwaysbot_core::permissions::repeatable(project, tool)),
        })
    }

    /// The failure for a request whose outcome Symbiont does not know, and
    /// how to ask once more when that cannot do anything twice.
    fn unfinished(&self, body: &Value, retry: bool) -> Failure {
        let project = self.project.as_deref();
        let run = project.and_then(|project| unfinished::read(project, body));
        if let Some(run) = &run {
            self.record_runs(run.tools.iter().cloned().map(ToolRun::Ran));
        }
        let again = match (&run, project) {
            (Some(run), Some(project)) if !retry && run.repeatable(project) => {
                Some(run.retry_note())
            }
            _ => None,
        };
        Failure {
            error: BrainError::Unfinished(unfinished::explain(run.as_ref(), project)),
            again,
        }
    }

    async fn call_once(
        &self,
        request: &BrainRequest,
        retry: bool,
        note: &str,
    ) -> Result<Called, Failure> {
        let mut body = Self::body(request);
        if !note.is_empty() {
            let prompt = body["prompt"].as_str().unwrap_or_default().to_string();
            body["prompt"] = Value::String(format!("{prompt}{note}"));
        }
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
            .json(&body);
        if let Some(token) = &token {
            http = http.bearer_auth(token);
        }

        let send = http.send();
        let sent = match (&self.project, self.gate.has_token()) {
            (Some(project), true) => lookups::while_answering(&self.gate, project, send).await,
            _ => send.await,
        };
        let response = sent.map_err(|e| {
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
            return Err(BrainError::failed(NAME, format!("{status}: {hint}")).into());
        }
        if status == reqwest::StatusCode::CONFLICT && unfinished::is_unresolved(&body) {
            return Err(self.unfinished(&body, retry));
        }
        if !status.is_success() {
            let detail = failure_detail(&body, &text);
            let again = !retry && no_progress(&body) && self.repeatable(&body);
            if again {
                // Those tools really ran; the log shows them.
                self.record_tools(&body);
            }
            return Err(Failure {
                error: BrainError::failed(NAME, format!("{status}: {detail}")),
                again: again.then(|| RETRY_NOTE.to_string()),
            });
        }

        self.record_tools(&body);
        match body["response"].as_str() {
            Some(reply) if !reply.trim().is_empty() => Ok(Called {
                text: reply.to_string(),
                looked_up: looked_up(&body["tool_runs"]),
                ran: ran_tools(&body),
                page: self.source_page(&body),
            }),
            _ => Err(BrainError::failed(NAME, "the runtime returned no response text").into()),
        }
    }
}

/// Added to the prompt when a reply is tried once more.
const RETRY_NOTE: &str = "\n\n(Your last try looked things up but stopped without a reply. \
                          Now answer exactly what was asked, in one or two short sentences.)";

/// A call that did not answer.
struct Failure {
    error: BrainError,
    /// What to add to the prompt to try once more, when that is safe.
    again: Option<String>,
}

impl From<BrainError> for Failure {
    fn from(error: BrainError) -> Self {
        Failure { error, again: None }
    }
}

/// Whether the runtime stopped because the model gave neither text nor a
/// tool call.
fn no_progress(body: &Value) -> bool {
    let reason = &body["termination_reason"];
    [
        reason["Error"]["message"].as_str(),
        body["error"].as_str(),
        reason.as_str(),
    ]
    .into_iter()
    .flatten()
    .any(|text| text.contains("no-progress"))
}

/// Why the runtime did not answer, in words: its own error, else why its
/// reasoning stopped, with what to do where that is known. A bare "failed"
/// tells the user nothing.
fn failure_detail(body: &Value, text: &str) -> String {
    let said = ["error", "message"]
        .iter()
        .find_map(|key| body[key].as_str())
        .map(str::to_string);
    let stopped = &body["termination_reason"];
    let why = said.or_else(|| match stopped {
        Value::String(reason) => Some(
            match reason.as_str() {
                "MaxIterations" => "it took too many steps and gave up",
                "MaxTokens" => "it ran out of its token budget",
                "Timeout" => "the model took too long to answer",
                "UnconfirmedEffects" => "a tool's outcome could not be confirmed",
                other => other,
            }
            .to_string(),
        ),
        Value::Object(_) => stopped["Error"]["message"]
            .as_str()
            .or_else(|| stopped["PolicyDenial"]["reason"].as_str())
            .map(str::to_string),
        _ => None,
    });
    let Some(why) = why.filter(|w| !w.trim().is_empty()) else {
        let start: String = text.chars().take(300).collect();
        return if start.trim().is_empty() || body["status"].as_str() == Some("failed") {
            "the runtime could not answer; `alwaysbot doctor` checks its model and \
             symbiont.log in AlwaysBot's folder shows why"
                .to_string()
        } else {
            start
        };
    };
    let model = body["model"].as_str().unwrap_or_default();
    let lower = why.to_lowercase();
    if lower.contains("not found") && (lower.contains("model") || !model.is_empty()) {
        let which = if model.is_empty() {
            "Symbiont's model".to_string()
        } else {
            format!("Symbiont's model {model}")
        };
        return format!(
            "{which} is not installed ({why}); `alwaysbot doctor` says how to get it or \
             pick another"
        );
    }
    why
}

/// What the runtime answered: the reply, whether it looked something up on
/// the web, and the tools that really ran.
struct Called {
    text: String,
    looked_up: bool,
    ran: Vec<String>,
    page: Option<SourcePage>,
}

/// The tools that really ran for a reply (refused calls left out).
fn ran_tools(body: &Value) -> Vec<String> {
    tool_runs(body)
        .into_iter()
        .filter_map(|run| match run {
            ToolRun::Ran(tool) => Some(tool),
            ToolRun::Refused(_) => None,
        })
        .collect()
}

/// One entry of a reply's `tool_runs`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ToolRun {
    /// The call reached the tool. Symbiont names it by the executor that
    /// ran it, such as `toolclad:weather`; the name here has that part off.
    Ran(String),
    /// The call was turned down (by a policy or a "no") or rejected before
    /// it reached any tool; Symbiont keeps the bare name for those.
    Refused(String),
}

impl ToolRun {
    fn of(name: &str) -> ToolRun {
        match name.split_once(':') {
            Some((_, tool)) if !tool.is_empty() => ToolRun::Ran(tool.to_string()),
            _ => ToolRun::Refused(name.to_string()),
        }
    }
}

/// The tool calls in a reply's `tool_runs`, ran or refused.
fn tool_runs(body: &Value) -> Vec<ToolRun> {
    tool_run_names(body)
        .iter()
        .map(|name| ToolRun::of(name))
        .collect()
}

/// The names of the tools in a reply's `tool_runs`, however each run is
/// written: a name, or an object with `tool`, `name` or `tool_name`.
fn tool_run_names(body: &Value) -> Vec<String> {
    body["tool_runs"]
        .as_array()
        .map(|runs| {
            runs.iter()
                .filter_map(|run| {
                    run.as_str()
                        .or_else(|| run["tool"].as_str())
                        .or_else(|| run["name"].as_str())
                        .or_else(|| run["tool_name"].as_str())
                        .or_else(|| run["tool"]["name"].as_str())
                })
                .map(|name| name.chars().take(60).collect())
                .collect()
        })
        .unwrap_or_default()
}

/// Whether any of the runtime's `tool_runs` was a web lookup: the search
/// tool, the page reader or the browser. Symbiont names a run that reached ToolClad
/// `toolclad:<name>`, and a refused one by the bare name; both count, so
/// the label errs on the side of saying words left this computer.
fn looked_up(tool_runs: &Value) -> bool {
    tool_runs.as_array().into_iter().flatten().any(|run| {
        let tool = run["tool"].as_str().unwrap_or_default();
        let tool = tool.strip_prefix("toolclad:").unwrap_or(tool);
        [web::SEARCH_TOOL, web::READER_TOOL, web::BROWSER_TOOL].contains(&tool)
    })
}

impl SymbiontBrain {
    /// The page the reply came from: that of the last tool that ran and
    /// declares one in the project's `tools/<name>.page.toml`.
    fn source_page(&self, body: &Value) -> Option<SourcePage> {
        let tools = self.project.as_ref()?.join("tools");
        let runs = body["tool_runs"].as_array()?;
        source_page::for_runs(
            &tools,
            runs.iter().filter_map(|run| {
                // Only a run that reached the tool counts: Symbiont names
                // those `toolclad:<name>`, refused ones by the bare name.
                let tool = run["tool"].as_str()?.strip_prefix("toolclad:")?;
                Some((tool, &run["input"]))
            }),
        )
    }

    async fn timed(&self, request: &BrainRequest) -> Result<Called, BrainError> {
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
        let reply = self.timed(request).await?.text;
        let _ = sink.send(reply.clone());
        Ok(reply)
    }

    async fn answer(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Result<Answer, BrainError> {
        let Called {
            text,
            looked_up,
            ran,
            page,
        } = self.timed(request).await?;
        let _ = sink.send(text.clone());
        Ok(Answer {
            text,
            origin: Origin {
                brain: NAME.to_string(),
                reach: self.reach(),
                question_only: false,
                looked_up,
                asides: Vec::new(),
                tools_ran: Some(ran),
                page,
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

    #[test]
    fn tool_runs_are_read_in_any_shape() {
        let body = json!({"tool_runs": ["weather", {"tool": "find_place"}, {"name": "read_file"},
            {"tool_name": "grep_files"}, {"tool": {"name": "list_files"}}, 3]});
        assert_eq!(
            tool_run_names(&body),
            [
                "weather",
                "find_place",
                "read_file",
                "grep_files",
                "list_files"
            ]
        );
        assert!(tool_run_names(&json!({})).is_empty());
    }

    #[tokio::test]
    async fn tool_runs_go_to_the_activity_log() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "response": "[happy] Sunny.",
                "tool_runs": [{"tool": "toolclad:weather", "input": {"place": "Lisbon"}}],
            })))
            .mount(&server)
            .await;
        let brain = brain(
            format!("{}/webhook", server.uri()),
            "ALWAYSBOT_TEST_TOKEN_NONE",
        )
        .with_activity(Some(paths.clone()));
        let (tx, _rx) = unbounded_channel();
        brain.reply(&request(), &tx).await.unwrap();
        let log = activity::recent(&paths, 5);
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].entry.what, "ran weather");
        // The arguments the model chose are not kept.
        assert!(!log[0].line().contains("Lisbon"));
    }

    #[tokio::test]
    async fn a_tool_with_a_page_gives_the_answer_its_page() {
        let project = tempfile::tempdir().unwrap();
        let tools = project.path().join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        std::fs::write(
            tools.join("recipe.clad.toml"),
            "[tool]\nname = \"recipe\"\n[http]\nurl = \"http://192.168.0.121:9925/api/recipes/{slug}\"\n",
        )
        .unwrap();
        std::fs::write(
            tools.join("recipe.page.toml"),
            "url = \"http://192.168.0.121:9925/g/home/r/{slug}\"\nlabel = \"Mealie\"\n",
        )
        .unwrap();
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "response": "[sheet: Pad thai] Here it is.",
                "tool_runs": [
                    {"tool": "toolclad:recipe", "input": {"slug": "pad-thai"}},
                    // Refused: it never ran, so its page is not offered.
                    {"tool": "recipe", "input": {"slug": "other"}},
                ],
            })))
            .mount(&server)
            .await;
        let brain = brain(
            format!("{}/webhook", server.uri()),
            "ALWAYSBOT_TEST_TOKEN_NONE",
        )
        .with_project(Some(project.path().to_path_buf()));
        let (tx, _rx) = unbounded_channel();
        let answer = brain.answer(&request(), &tx).await.unwrap();
        let page = answer.origin.page.unwrap();
        assert_eq!(page.label, "Mealie");
        assert_eq!(page.url, "http://192.168.0.121:9925/g/home/r/pad-thai");
    }

    #[test]
    fn refused_calls_keep_the_bare_name_and_ran_calls_the_executor() {
        let body = json!({"tool_runs": [
            {"tool": "find_place", "output_preview": "Policy denied"},
            {"tool": "toolclad:find_place"},
        ]});
        assert_eq!(
            tool_runs(&body),
            [
                ToolRun::Refused("find_place".into()),
                ToolRun::Ran("find_place".into())
            ]
        );
    }

    #[tokio::test]
    async fn a_refused_call_is_not_logged_as_ran_and_a_real_one_shows_its_reach() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        let tools = paths.symbiont().join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        std::fs::write(
            tools.join("find_place.clad.toml"),
            "[tool]\nname = \"find_place\"\n\n[http]\nmethod = \"GET\"\n\
             url = \"https://geocoding-api.open-meteo.com/v1/search\"\n",
        )
        .unwrap();
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "response": "[happy] Found it.",
                "tool_runs": [{"tool": "find_place"}, {"tool": "toolclad:find_place"}],
            })))
            .mount(&server)
            .await;
        let brain = brain(
            format!("{}/webhook", server.uri()),
            "ALWAYSBOT_TEST_TOKEN_NONE",
        )
        .with_activity(Some(paths.clone()));
        let (tx, _rx) = unbounded_channel();
        brain.reply(&request(), &tx).await.unwrap();
        let mut log = activity::recent(&paths, 5);
        log.sort_by_key(|item| item.entry.what.clone());
        let what: Vec<_> = log.iter().map(|item| item.entry.what.as_str()).collect();
        assert_eq!(what, ["did not run find_place", "ran find_place"]);
        assert_eq!(
            log[0].entry.reach,
            alwaysbot_core::reach::Reach::ThisComputer
        );
        assert_ne!(
            log[1].entry.reach,
            alwaysbot_core::reach::Reach::ThisComputer
        );
        assert!(!log.iter().any(|item| item.line().contains("toolclad")));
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
        assert!(looked_up(&json!([{"tool": "toolclad:browse_page"}])));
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

    fn no_progress_body(tool: &str) -> Value {
        json!({
            "status": "failed",
            "tool_runs": [{"tool": format!("toolclad:{tool}"), "input": {}, "output_preview": "[]"}],
            "termination_reason": {"Error": {"message":
                "model produced no tool calls and no text (no-progress turn)"}},
        })
    }

    /// Answers the first request with a no-progress failure after `tool`
    /// ran, and any later one with a reply. Returns how many requests came.
    async fn retried(tool: &str, manifest: &str) -> (Result<String, BrainError>, usize) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("tools")).unwrap();
        std::fs::write(
            dir.path().join("tools").join(format!("{tool}.clad.toml")),
            manifest,
        )
        .unwrap();
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(422).set_body_json(no_progress_body(tool)))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"status": "completed", "response": "[happy] It's from Acme."}),
            ))
            .mount(&server)
            .await;
        let (tx, _rx) = unbounded_channel();
        let reply = brain(server.uri(), "ALWAYSBOT_TEST_TOKEN_UNSET")
            .with_project(Some(dir.path().to_path_buf()))
            .reply(&request(), &tx)
            .await;
        let requests = server.received_requests().await.unwrap();
        if requests.len() == 2 {
            let second: Value = serde_json::from_slice(&requests[1].body).unwrap();
            assert!(second["prompt"]
                .as_str()
                .unwrap()
                .contains("answer exactly what was asked"));
        }
        (reply, requests.len())
    }

    /// A project with a recipe tool and, when `search` is set, the search
    /// tool; and a runtime whose first answer used only the recipe tool and
    /// whose second searched.
    async fn asked_for_the_web(search: bool, user: &str) -> (Answer, Vec<Value>) {
        let dir = tempfile::tempdir().unwrap();
        let tools = dir.path().join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        std::fs::write(
            tools.join("mealie_search.clad.toml"),
            "[tool]\nname = \"mealie_search\"\n[http]\nmethod = \"GET\"\n",
        )
        .unwrap();
        if search {
            std::fs::write(
                tools.join("search.clad.toml"),
                "[tool]\nname = \"search\"\n[http]\nmethod = \"GET\"\n",
            )
            .unwrap();
        }
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "response": "I found Sesame Beef.",
                "tool_runs": [{"tool": "toolclad:mealie_search", "input": {"q": "beef stew"}}],
            })))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "response": "Brown the beef, then simmer it with carrots for two hours.",
                "tool_runs": [{"tool": "toolclad:search", "input": {"query": "beef stew recipe"}}],
            })))
            .mount(&server)
            .await;
        let request = BrainRequest {
            user: user.to_string(),
            ..request()
        };
        let (tx, _rx) = unbounded_channel();
        let answer = brain(server.uri(), "ALWAYSBOT_TEST_TOKEN_UNSET")
            .with_project(Some(dir.path().to_path_buf()))
            .answer(&request, &tx)
            .await
            .unwrap();
        let prompts = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|r| serde_json::from_slice::<Value>(&r.body).unwrap()["prompt"].clone())
            .collect();
        (answer, prompts)
    }

    #[tokio::test]
    async fn asked_for_the_web_it_searches_even_after_using_its_own_tools() {
        let (answer, prompts) = asked_for_the_web(true, "search online for beef stew recipe").await;
        assert_eq!(prompts.len(), 2);
        assert!(prompts[0]
            .as_str()
            .unwrap()
            .contains("Call the search tool now"));
        assert!(prompts[1]
            .as_str()
            .unwrap()
            .contains("You answered without using the search tool"));
        assert!(answer.text.contains("simmer"));
        assert!(answer.origin.looked_up);
    }

    #[tokio::test]
    async fn without_a_request_for_the_web_nothing_is_added() {
        let (answer, prompts) = asked_for_the_web(true, "find me a recipe for beef stew").await;
        assert_eq!(prompts.len(), 1);
        assert_eq!(prompts[0], "find me a recipe for beef stew");
        assert_eq!(answer.text, "I found Sesame Beef.");
    }

    #[tokio::test]
    async fn asked_for_the_web_without_a_search_tool_it_says_so() {
        let (_, prompts) = asked_for_the_web(false, "find online").await;
        assert_eq!(prompts.len(), 1);
        assert!(prompts[0]
            .as_str()
            .unwrap()
            .contains("web search is not set up"));
    }

    #[tokio::test]
    async fn a_silent_model_gets_one_more_try_when_its_tools_only_read() {
        let (reply, requests) = retried(
            "mcp_mail_search_mail",
            "[tool]\nname = \"mcp_mail_search_mail\"\nrisk_tier = \"medium\"\n\
             [http]\nmethod = \"GET\"\n",
        )
        .await;
        assert_eq!(reply.unwrap(), "[happy] It's from Acme.");
        assert_eq!(requests, 2);
    }

    #[tokio::test]
    async fn a_silent_model_is_not_retried_after_a_tool_that_changes_things() {
        for manifest in [
            "[tool]\nname = \"mcp_mail_send_draft\"\nrisk_tier = \"high\"\nhuman_approval = true\n",
            "[tool]\nname = \"mcp_mail_send_draft\"\n[http]\nmethod = \"POST\"\n",
        ] {
            let (reply, requests) = retried("mcp_mail_send_draft", manifest).await;
            assert!(reply.unwrap_err().to_string().contains("no-progress"));
            assert_eq!(requests, 1, "{manifest}");
        }
    }

    const READS: &str = "[tool]\nname = \"weather\"\n[http]\nmethod = \"GET\"\n";
    const READS_BUT_ASKS: &str =
        "[tool]\nname = \"weather\"\nhuman_approval = true\n[http]\nmethod = \"GET\"\n";
    const CHANGES: &str = "[tool]\nname = \"send_mail\"\n[http]\nmethod = \"POST\"\n";
    const RUN_ID: &str = "35b2b4ec-ec3f-46b0-9335-7e7caa2761bc";

    /// The journal Symbiont 3.0.2 leaves behind when a call to `tool` fails,
    /// cut down to what matters here.
    fn failed_run(tool: &str, content: &str) -> Vec<Value> {
        vec![
            json!({"Started": {"config": {}}}),
            json!({"ToolDispatchStarted": {"dispatch_id": "d1", "tool_name": tool}}),
            json!({"ToolDispatchFinished": {"dispatch_id": "d1", "is_error": true}}),
            json!({"ToolBatchCompleted": {"observations": [
                {"source": format!("toolclad:{tool}"), "content": content, "is_error": true}
            ]}}),
            json!({"Terminated": {"reason": "UnconfirmedEffects"}}),
        ]
    }

    /// A project with `tool`, and a runtime that answers 409 `conflicts`
    /// times, pointing to a journal with `events` (none is written when
    /// empty), and with a reply after that. Returns the reply, the requests'
    /// identifiers and prompts, and what the activity log says.
    async fn unresolved(
        tool: &str,
        manifest: &str,
        events: &[Value],
        conflicts: u64,
    ) -> (
        Result<String, BrainError>,
        Vec<(String, String)>,
        Vec<String>,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        let project = paths.symbiont();
        let governed = project.join(".symbiont/governed");
        std::fs::create_dir_all(project.join("tools")).unwrap();
        std::fs::create_dir_all(&governed).unwrap();
        std::fs::write(
            project.join("tools").join(format!("{tool}.clad.toml")),
            manifest,
        )
        .unwrap();
        let journal = governed.join(format!("agent.{RUN_ID}.jsonl"));
        if !events.is_empty() {
            let lines: String = events
                .iter()
                .map(|event| format!("{}\n", json!({"payload": {"entry": {"event": event}}})))
                .collect();
            std::fs::write(&journal, lines).unwrap();
        }
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(409).set_body_json(json!({
                "status": "unresolved",
                "error": "The original outcome requires reconciliation; no work repeated.",
                "audit": {"run_id": RUN_ID, "path": journal, "public_key": "00"},
            })))
            .up_to_n_times(conflicts)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"response": "[calm] I could not find out."})),
            )
            .mount(&server)
            .await;
        let (tx, _rx) = unbounded_channel();
        let reply = brain(server.uri(), "ALWAYSBOT_TEST_TOKEN_UNSET")
            .with_project(Some(project))
            .with_activity(Some(paths.clone()))
            .reply(&request(), &tx)
            .await;
        let requests = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|r| {
                let body: Value = serde_json::from_slice(&r.body).unwrap();
                (
                    r.headers["Idempotency-Key"].to_str().unwrap().to_string(),
                    body["prompt"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        let log = activity::recent(&paths, 10)
            .into_iter()
            .map(|item| item.entry.what)
            .collect();
        (reply, requests, log)
    }

    #[tokio::test]
    async fn a_failed_lookup_is_asked_once_more_as_a_new_request() {
        let events = failed_run("weather", r#"{"status":"error","http_status":503}"#);
        let (reply, requests, log) = unresolved("weather", READS, &events, 1).await;
        assert_eq!(reply.unwrap(), "[calm] I could not find out.");
        assert_eq!(requests.len(), 2);
        assert_ne!(requests[0].0, requests[1].0);
        assert!(requests[1].1.contains("the weather tool did not work"));
        assert!(requests[1].1.contains("HTTP status 503"));
        assert_eq!(log, ["ran weather"]);
    }

    #[tokio::test]
    async fn a_lookup_that_fails_twice_is_explained_and_not_tried_again() {
        let events = failed_run("weather", "ToolClad error: outbound request failed");
        let (reply, requests, _) = unresolved("weather", READS, &events, 9).await;
        let error = reply.unwrap_err();
        assert!(matches!(error, BrainError::Unfinished(_)));
        let said = error.to_string();
        assert!(said.starts_with("the weather tool did not work (outbound request failed)"));
        assert!(said.contains("nothing was changed"), "{said}");
        assert!(!said.contains("409") && !said.contains("reconciliation"));
        assert_eq!(requests.len(), 2);
    }

    #[tokio::test]
    async fn a_failed_tool_that_changes_things_is_never_run_again() {
        let events = failed_run("send_mail", "ToolClad error: timed out");
        let (reply, requests, log) = unresolved("send_mail", CHANGES, &events, 1).await;
        let said = reply.unwrap_err().to_string();
        assert!(said.contains("the send_mail tool was started"), "{said}");
        assert!(said.contains("Check whether it worked"), "{said}");
        assert_eq!(requests.len(), 1);
        assert_eq!(log, ["ran send_mail"]);
    }

    #[tokio::test]
    async fn a_lookup_that_asks_first_is_not_repeated_but_changed_nothing() {
        let events = failed_run("weather", "not from the runtime");
        let (reply, requests, _) = unresolved("weather", READS_BUT_ASKS, &events, 1).await;
        let said = reply.unwrap_err().to_string();
        assert!(
            said.starts_with("the weather tool did not work. "),
            "{said}"
        );
        assert_eq!(requests.len(), 1);
    }

    #[tokio::test]
    async fn without_a_whole_journal_nothing_is_repeated() {
        // No journal here (the runtime is on another computer), and one that
        // stops before the run's end.
        let mut cut = failed_run("weather", "ToolClad error: x");
        cut.pop();
        for (events, expect) in [(vec![], "cannot say"), (cut, "weather tool did not work")] {
            let (reply, requests, _) = unresolved("weather", READS, &events, 1).await;
            let said = reply.unwrap_err().to_string();
            assert!(said.contains(expect), "{said}");
            assert_eq!(requests.len(), 1);
        }
    }

    #[test]
    fn a_journal_is_only_read_from_the_projects_own_folder() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join(format!("agent.{RUN_ID}.jsonl"));
        std::fs::write(&outside, "").unwrap();
        let project = dir.path().join("symbiont");
        let body = json!({"audit": {"run_id": RUN_ID, "path": outside}});
        assert_eq!(unfinished::read(&project, &body), None);
    }

    #[test]
    fn says_why_the_runtime_failed() {
        let missing = json!({
            "status": "failed",
            "model": "gemma4:e4b",
            "termination_reason": {"Error": {"message": "model 'gemma4:e4b' not found"}},
        });
        let said = failure_detail(&missing, &missing.to_string());
        assert!(said.contains("gemma4:e4b is not installed"), "{said}");
        assert!(said.contains("alwaysbot doctor"));
        let slow = json!({"status": "failed", "termination_reason": "Timeout"});
        assert!(failure_detail(&slow, "").contains("too long"));
        let bare = json!({"status": "failed"});
        let said = failure_detail(&bare, &bare.to_string());
        assert!(said.contains("alwaysbot doctor"), "{said}");
        assert!(!said.starts_with("failed"));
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
