//! A brain that drives a coding agent through its command line.
//!
//! The agent runs once per request in non-interactive mode and its standard
//! output is the reply. Claude Code and Codex read the prompt on standard
//! input, so it does not show in the list of running programs; the others
//! get it as an argument. Arguments are passed directly to the program, never
//! through a shell. The chosen model goes to the agent as `--model <name>`,
//! which Claude Code, Codex, Cursor and opencode all understand.
//!
//! The agent is not given any permission flags: it starts in the configured
//! folder (the home folder by default) and acts with the tools and
//! permissions the user set up for it there, as if they ran it themselves.
//! Since nobody can answer its permission prompts, anything that would ask
//! is refused by the agent.
//!
//! Claude Code can keep one conversation instead (`keep_session`, off
//! unless the user turns it on): the first message starts a saved session
//! with an id AlwaysBot picks, later messages continue it with `--resume`
//! and send only the new message, since the session already holds the
//! earlier ones. The user can open the same conversation with
//! `claude --resume` in that folder. Claude Code can lose messages when one
//! session is used by two programs at once, so while it is open there
//! (`claude agents --json` lists it) AlwaysBot answers on a copy
//! (`--fork-session`) that is not saved, and the kept conversation is left
//! alone.
//!
//! Claude Code stays after its answer while something it put in the
//! background runs, and then says how it went. In the desktop app, which
//! can tell the user later, the answer counts as done at once and the run
//! goes on by itself as a job (`alwaysbot_core::jobs`); elsewhere the reply
//! lasts until it is over.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use alwaysbot_core::activity::{self, AllowedBy, Entry, Kind};
use alwaysbot_core::agent_session::{self, KeptSession};
use alwaysbot_core::config::{CliAgentConfig, SESSION_FOLDER};
use alwaysbot_core::jobs;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::reach::Reach;
use async_trait::async_trait;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdout, Command};
use tokio::sync::mpsc::UnboundedSender;

use crate::agent_stream::{self, Piece, StreamReader};
use crate::{Brain, BrainError, BrainRequest};
use alwaysbot_core::skills;
use alwaysbot_core::timing;

pub struct CliAgentBrain {
    name: String,
    command: Vec<String>,
    /// Empty to leave the choice to the agent.
    model: String,
    /// Where the agent starts; `None` leaves the current folder.
    folder: Option<PathBuf>,
    timeout: Duration,
    /// Where the agent's tool use is recorded in the activity log; `None`
    /// records nothing (tests).
    activity: Option<Paths>,
    /// Where the kept conversation's id is saved, while Claude Code keeps
    /// one (`keep_session`); `None` runs every message fresh.
    session: Option<Paths>,
    /// Whose skills it gets, and how long a command of one may wait for the
    /// user's yes; only for Claude Code.
    skills: Option<(Paths, Duration)>,
}

/// The option that makes every run a fresh one, dropped while a
/// conversation is kept.
const NO_PERSISTENCE: &str = "--no-session-persistence";

/// The name the kept conversation gets in Claude Code's session list.
const SESSION_NAME: &str = "AlwaysBot";

/// How a message goes to a kept conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Plan {
    /// Start the conversation with this id, with the history so far.
    Start(String),
    /// Continue it with only the new message.
    Continue(String),
    /// It is open elsewhere: answer on an unsaved copy of it.
    Aside(String),
}

impl CliAgentBrain {
    /// `model` is the model to ask for, already checked
    /// (`BrainConfig::model`); empty leaves it to the agent.
    pub fn new(name: &str, config: &CliAgentConfig, model: &str, timeout: Duration) -> Self {
        Self {
            name: name.to_string(),
            command: config.command.clone(),
            model: model.trim().to_string(),
            folder: config.working_folder(),
            timeout,
            activity: None,
            session: None,
            skills: None,
        }
    }

    /// Gives the agent the skills in `paths`' folder, through an MCP server
    /// of AlwaysBot's. Only for Claude Code, whose options it uses. A
    /// command may wait `ask` for the user's yes on top of the reply.
    pub fn with_skills(mut self, paths: Option<Paths>, ask: Duration) -> Self {
        self.skills = paths.map(|paths| (paths, ask));
        self
    }

    /// The options that bring the skills along in a conversation, when
    /// there are any. The tools ask the user by themselves, so Claude Code
    /// may use them without its own question, which nobody could answer.
    fn skill_options(&self, request: &BrainRequest) -> Vec<String> {
        let Some((paths, _)) = self.skills.as_ref().filter(|_| request.self_report) else {
            return Vec::new();
        };
        if skills::names(&paths.home).is_empty() {
            return Vec::new();
        }
        let Some(program) = alwaysbot_core::program::command_line() else {
            timing::mark("no skills: the alwaysbot program was not found");
            return Vec::new();
        };
        let servers = serde_json::json!({"mcpServers": {skills::SERVER: {
            "type": "stdio",
            "command": program,
            "args": ["skills", "serve"],
            "env": {"ALWAYSBOT_HOME": paths.home},
        }}});
        // With `=`, since both options would take the words after them too.
        vec![
            format!("--mcp-config={servers}"),
            format!("--allowedTools=mcp__{}", skills::SERVER),
        ]
    }

    /// Keeps one conversation, its id saved in `paths`' folder, instead of
    /// a fresh run per message. Only for Claude Code, whose options it uses.
    pub fn keeping_session(mut self, paths: Option<Paths>) -> Self {
        self.session = paths;
        self
    }

    /// Records the tools the agent uses in the activity log in `paths`'
    /// folder.
    pub fn with_activity(mut self, paths: Option<Paths>) -> Self {
        self.activity = paths;
        self
    }

    /// Notes one of the agent's own tools in the activity log: used, or
    /// refused by the agent's settings. Only the tool's name is kept.
    fn record_tool(&self, tool: &str, refused: bool) {
        let Some(paths) = &self.activity else { return };
        // AlwaysBot's own tools log what they ran.
        if tool.starts_with(&format!("mcp__{}__", skills::SERVER)) {
            return;
        }
        let what = if refused {
            format!("{} was not allowed to use {tool}", self.name)
        } else {
            format!("{} used {tool}", self.name)
        };
        activity::record(
            paths,
            Entry::new(Kind::Tool, what)
                .target(tool.to_string())
                .allowed_by(AllowedBy::AgentPermissions)
                .reach(Reach::Cloud)
                .brain(self.name.clone()),
        );
    }

    /// The command with the model in it: at a `{model}` placeholder when
    /// the command has one, otherwise as `--model <name>` at the end. With no
    /// model, a placeholder is dropped together with the option in front of
    /// it.
    fn command_with_model(&self) -> Vec<String> {
        let slot = self.command.iter().position(|arg| arg == "{model}");
        let mut command = self.command.clone();
        match (slot, self.model.is_empty()) {
            (Some(at), false) => command[at] = self.model.clone(),
            (Some(at), true) => {
                command.remove(at);
                if at > 1 && command[at - 1].starts_with('-') {
                    command.remove(at - 1);
                }
            }
            (None, false) => command.extend(["--model".to_string(), self.model.clone()]),
            (None, true) => {}
        }
        command
    }

    /// The arguments for a fresh run, with the history folded into the
    /// prompt.
    fn arguments(&self, request: &BrainRequest) -> Filled {
        let mut command = self.command_with_model();
        command.extend(self.skill_options(request));
        fill(command, request, request.folded_prompt())
    }

    /// The arguments for a message to a kept conversation. A conversation
    /// that already holds the earlier messages gets only the new one. The
    /// instructions are sent fresh every time (`--system-prompt-snapshot
    /// off`), so what the bot learns reaches the conversation too.
    fn session_arguments(&self, request: &BrainRequest, plan: &Plan, extras: bool) -> Filled {
        let mut command = self.command_with_model();
        let (prompt, options) = match plan {
            Plan::Start(id) => {
                command.retain(|arg| arg != NO_PERSISTENCE);
                let mut options = vec!["--session-id".to_string(), id.clone()];
                if extras {
                    options.extend(["--name".to_string(), SESSION_NAME.to_string()]);
                }
                (request.folded_prompt(), options)
            }
            Plan::Continue(id) => {
                command.retain(|arg| arg != NO_PERSISTENCE);
                (
                    request.user.clone(),
                    vec!["--resume".to_string(), id.clone()],
                )
            }
            Plan::Aside(id) => {
                if !command.iter().any(|arg| arg == NO_PERSISTENCE) {
                    command.push(NO_PERSISTENCE.to_string());
                }
                let options = vec![
                    "--resume".to_string(),
                    id.clone(),
                    "--fork-session".to_string(),
                ];
                (request.user.clone(), options)
            }
        };
        command.extend(options);
        command.extend(self.skill_options(request));
        if extras {
            command.extend(["--system-prompt-snapshot".to_string(), "off".to_string()]);
        }
        fill(command, request, prompt)
    }

    /// Answers through the kept conversation: picks how (see [`Plan`]),
    /// remembers a conversation once it started, and starts a new one when
    /// Claude Code no longer has the old one. `None` when no conversation
    /// can be kept here, so the message runs fresh.
    async fn run_in_session(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Option<Result<String, BrainError>> {
        let paths = self.session.as_ref()?;
        // Only the conversation itself goes there, not the bot's own
        // housekeeping such as writing the journal.
        if !request.self_report {
            return None;
        }
        let folder = self.folder.clone()?;
        if folder == paths.home.join(SESSION_FOLDER) {
            let _ = std::fs::create_dir_all(&folder);
        }
        let mut plan = match agent_session::load(paths, &folder) {
            None => Plan::Start(uuid::Uuid::new_v4().to_string()),
            // Its last answer still has a job running in it.
            Some(kept) if self.works_on() => Plan::Aside(kept.id),
            Some(kept) if self.open_elsewhere(&kept.id).await => {
                timing::mark("the kept conversation is open elsewhere; answering on a copy");
                Plan::Aside(kept.id)
            }
            Some(kept) => Plan::Continue(kept.id),
        };
        let mut extras = true;
        loop {
            let arguments = self.session_arguments(request, &plan, extras);
            match self.run(arguments, sink).await {
                Ok(reply) => {
                    if let Plan::Start(id) = &plan {
                        let kept = KeptSession {
                            id: id.clone(),
                            folder: folder.clone(),
                        };
                        if let Err(e) = agent_session::save(paths, &kept) {
                            timing::mark(&format!("could not save the conversation's id: {e}"));
                        }
                    }
                    return Some(Ok(reply));
                }
                Err(Failure::NoSuchSession) if !matches!(plan, Plan::Start(_)) => {
                    // Deleted in Claude Code: start over with the history.
                    agent_session::drop(paths);
                    plan = Plan::Start(uuid::Uuid::new_v4().to_string());
                }
                // A Claude Code from before these options: once more
                // without them. Each message is then sent with the
                // instructions it had at the start.
                Err(Failure::Brain(e)) if extras && unknown_option(&e) => extras = false,
                Err(Failure::NoSuchSession) => {
                    return Some(Err(BrainError::failed(
                        &self.name,
                        "Claude Code could not start the kept conversation",
                    )))
                }
                Err(Failure::Brain(e)) => return Some(Err(e)),
            }
        }
    }

    /// Whether the conversation `id` is open in Claude Code right now, as
    /// `claude agents --json` lists it. Not knowing counts as no.
    async fn open_elsewhere(&self, id: &str) -> bool {
        let Some(program) = self.command.first() else {
            return false;
        };
        let mut command = Command::new(program);
        command
            .args(["agents", "--json"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        if let Some(folder) = self.folder.as_ref().filter(|f| f.is_dir()) {
            command.current_dir(folder);
        }
        let listed = tokio::time::timeout(Duration::from_secs(3), command.output()).await;
        match listed {
            Ok(Ok(out)) if out.status.success() => lists_session(&out.stdout, id),
            _ => false,
        }
    }

    /// AlwaysBot's folder, where a job is written down, when this program
    /// can tell the user later how it went.
    fn reports_to(&self) -> Option<&Path> {
        let paths = self.activity.as_ref().filter(|_| jobs::reports_here())?;
        Some(&paths.home)
    }

    /// Whether an earlier run still has a job going.
    fn works_on(&self) -> bool {
        self.reports_to().is_some_and(|home| {
            jobs::running(home)
                .iter()
                .any(|job| job.kind == jobs::Kind::Agent)
        })
    }

    async fn run(&self, filled: Filled, sink: &UnboundedSender<String>) -> Result<String, Failure> {
        let inline = filled
            .system_file
            .is_some()
            .then(|| filled.clone().inline());
        match (self.run_once(filled, sink).await, inline) {
            // A Claude Code from before the option.
            (Err(Failure::Brain(e)), Some(inline)) if no_system_file(&e) => {
                self.run_once(inline, sink).await
            }
            (done, _) => done,
        }
    }

    /// Writes down what still runs after the answer. `None` when nobody
    /// could be told how it ends, so the reply waits for it.
    fn keep_as_job(&self, tasks: &[String]) -> Option<AgentJob> {
        let home = self.reports_to()?;
        let owner = jobs::this_program();
        let what = tasks.join(", ");
        match jobs::start(home, jobs::Kind::Agent, &self.name, &what, &owner) {
            Ok(job) => Some(AgentJob {
                home: home.to_path_buf(),
                id: job.id,
                ended: false,
            }),
            Err(e) => {
                timing::mark(&format!("no job: {e}"));
                None
            }
        }
    }

    async fn run_once(
        &self,
        filled: Filled,
        sink: &UnboundedSender<String>,
    ) -> Result<String, Failure> {
        // Kept until the agent is done, then deleted.
        let system_file = filled
            .system_file
            .as_deref()
            .map(PrivateFile::new)
            .transpose()
            .map_err(|e| {
                BrainError::failed(&self.name, format!("could not write its instructions: {e}"))
            })?;
        let mut arguments = filled.arguments;
        if let Some(file) = &system_file {
            for argument in &mut arguments {
                if argument == SYSTEM_FILE {
                    *argument = file.0.display().to_string();
                }
            }
        }
        let (program, rest) = arguments
            .split_first()
            .ok_or_else(|| BrainError::failed(&self.name, "the command is empty"))?;

        timing::mark(&format!("starting {program}"));
        // Windows runs `codex.cmd` only by its full name; the standard
        // library adds only `.exe` by itself.
        let resolved = if cfg!(windows) {
            alwaysbot_core::program::find(program)
        } else {
            None
        };
        let mut command = match &resolved {
            Some(path) => Command::new(path),
            None => Command::new(program),
        };
        if let Some(folder) = &self.folder {
            if !folder.is_dir() {
                return Err(BrainError::unavailable(
                    &self.name,
                    format!("its folder {} does not exist", folder.display()),
                )
                .into());
            }
            command.current_dir(folder);
        }
        let mut child = command
            .args(rest)
            // Not one of the user's own sessions: it must not call the bot
            // it answers for.
            .env(alwaysbot_core::agent_calls::OWN, "1")
            .envs(self.reports_to().map(|_| {
                // Its own limit on jobs that go on after the answer is
                // shorter than ours.
                (JOB_LIMIT, jobs::LONGEST.as_millis().to_string())
            }))
            .stdin(if filled.stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    BrainError::unavailable(&self.name, format!("`{program}` is not installed"))
                } else {
                    BrainError::failed(&self.name, format!("could not start `{program}`: {e}"))
                }
            })?;

        if let (Some(text), Some(mut stdin)) = (filled.stdin, child.stdin.take()) {
            // On its own, since the agent may write before it read it all.
            // One that stops early says why itself.
            tokio::spawn(async move {
                let _ = stdin.write_all(text.as_bytes()).await;
                let _ = stdin.shutdown().await;
            });
        }
        let stdout = child.stdout.take().expect("stdout is piped");
        let mut stderr = child.stderr.take().expect("stderr is piped");
        let errors = tokio::spawn(async move {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text).await;
            text
        });

        let streaming = agent_stream::wanted(&arguments);
        let mut reader = StreamReader::default();
        let mut finish = None;
        let mut refused: Vec<String> = Vec::new();
        let mut full = String::new();
        let mut follow = None;
        let mut lines = BufReader::new(stdout).lines();
        'output: while let Some(line) = lines
            .next_line()
            .await
            .map_err(|e| BrainError::failed(&self.name, e))?
        {
            if !streaming {
                let line = format!("{line}\n");
                full.push_str(&line);
                let _ = sink.send(line);
                continue;
            }
            for piece in reader.read(&line) {
                match piece {
                    Piece::Text(text) => {
                        full.push_str(&text);
                        let _ = sink.send(text);
                    }
                    Piece::Ready => timing::mark(&format!("{program} has started up")),
                    Piece::Tool(name) => {
                        timing::mark(&format!("{program} uses {name}"));
                        self.record_tool(&name, false);
                    }
                    Piece::Refused(name) => {
                        timing::mark(&format!(
                            "{program} was refused: {name} (not allowed in its settings)"
                        ));
                        self.record_tool(&name, true);
                        refused.push(name);
                    }
                    Piece::Done(done) => {
                        timing::mark(&match done.api_ms {
                            Some(ms) => format!("{program} is done ({ms} ms of that in its model)"),
                            None => format!("{program} is done"),
                        });
                        if !done.refused.is_empty() {
                            timing::mark(&format!(
                                "{program} was refused: {} (not allowed in its settings)",
                                done.refused.join(", ")
                            ));
                            for tool in &done.refused {
                                self.record_tool(tool, true);
                            }
                        }
                        let failed = done.error.is_some();
                        finish = Some(done);
                        if !failed && !reader.background.is_empty() {
                            follow = self.keep_as_job(&reader.background);
                            if follow.is_some() {
                                break 'output;
                            }
                        }
                    }
                }
            }
        }
        if let Some(done) = &finish {
            if done.no_such_session {
                return Err(Failure::NoSuchSession);
            }
            if let Some(error) = &done.error {
                let detail: String = error.trim().chars().take(300).collect();
                return Err(
                    BrainError::failed(&self.name, format!("`{program}`: {detail}")).into(),
                );
            }
            // Text that was not streamed, such as from an older version
            // without partial messages, still makes the reply.
            if !reader.any_text {
                if let Some(result) = done.result.as_deref().filter(|r| !r.trim().is_empty()) {
                    full.push_str(result);
                    let _ = sink.send(result.to_string());
                }
            }
        }

        if let Some(job) = follow {
            timing::mark(&format!("{program} goes on with a job"));
            tokio::spawn(job.finish(child, lines, reader, system_file));
            if full.trim().is_empty() {
                full.push_str("I'm on it.");
                let _ = sink.send(full.clone());
            }
            return Ok(full.trim_end().to_string());
        }
        let status = child
            .wait()
            .await
            .map_err(|e| BrainError::failed(&self.name, e))?;
        if !status.success() {
            let errors = errors.await.unwrap_or_default();
            let detail: String = errors.trim().chars().take(300).collect();
            return Err(BrainError::failed(
                &self.name,
                format!("`{program}` exited with {status}: {detail}"),
            )
            .into());
        }
        if full.trim().is_empty() && !refused.is_empty() {
            // opencode stops at a refused tool, so nothing was said.
            return Err(BrainError::failed(
                &self.name,
                format!(
                    "`{program}` wanted to use {} but its settings ask first, and nobody \
                     can answer here; allow it in the agent's own settings",
                    refused.join(", ")
                ),
            )
            .into());
        }
        if full.trim().is_empty() {
            return Err(
                BrainError::failed(&self.name, format!("`{program}` printed nothing")).into(),
            );
        }
        Ok(full.trim_end().to_string())
    }
}

#[async_trait]
impl Brain for CliAgentBrain {
    fn name(&self) -> &str {
        &self.name
    }

    async fn reply(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Result<String, BrainError> {
        let turn = async {
            if let Some(result) = self.run_in_session(request, sink).await {
                return result;
            }
            self.run(self.arguments(request), sink)
                .await
                .map_err(|failure| failure.into_error(&self.name))
        };
        let ask = match &self.skills {
            Some((paths, ask)) if !skills::names(&paths.home).is_empty() => *ask,
            _ => Duration::ZERO,
        };
        let limit = self.timeout + ask;
        tokio::time::timeout(limit, turn)
            .await
            .map_err(|_| BrainError::Timeout {
                brain: self.name.clone(),
                seconds: limit.as_secs(),
            })?
    }
}

/// How long Claude Code itself waits for its background work, in
/// milliseconds.
const JOB_LIMIT: &str = "CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS";

/// A run that goes on after its answer. Dropped before it ended, as when
/// the app closes, it counts as cut off.
struct AgentJob {
    home: PathBuf,
    id: String,
    ended: bool,
}

impl AgentJob {
    /// Waits for the run to be over and keeps what the agent said last.
    async fn finish(
        mut self,
        mut child: Child,
        mut lines: Lines<BufReader<ChildStdout>>,
        mut reader: StreamReader,
        _system_file: Option<PrivateFile>,
    ) {
        let mut last: Option<agent_stream::Finish> = None;
        let work = async {
            while let Ok(Some(line)) = lines.next_line().await {
                for piece in reader.read(&line) {
                    if let Piece::Done(done) = piece {
                        last = Some(done);
                    }
                }
            }
            child.wait().await.is_ok_and(|status| status.success())
        };
        let went_well = tokio::time::timeout(jobs::LONGEST, work).await;
        let (ok, said) = match (went_well, last) {
            (Err(_), _) => (false, "It took too long and was stopped.".to_string()),
            (Ok(_), Some(done)) => match (done.result, done.error) {
                (_, Some(error)) => (false, error),
                (said, None) => (true, said.unwrap_or_default()),
            },
            (Ok(true), None) => (true, String::new()),
            (Ok(false), None) => (false, "The coding agent stopped.".to_string()),
        };
        self.ended = true;
        jobs::end(&self.home, &self.id, ok, &said);
    }
}

impl Drop for AgentJob {
    fn drop(&mut self) {
        if !self.ended {
            jobs::end(
                &self.home,
                &self.id,
                false,
                "It was cut off when I was closed.",
            );
        }
    }
}

/// Why a run gave no reply.
#[derive(Debug)]
enum Failure {
    /// The conversation to continue does not exist (any more).
    NoSuchSession,
    Brain(BrainError),
}

impl From<BrainError> for Failure {
    fn from(error: BrainError) -> Self {
        Failure::Brain(error)
    }
}

impl Failure {
    fn into_error(self, name: &str) -> BrainError {
        match self {
            Failure::NoSuchSession => {
                BrainError::failed(name, "the conversation to continue was not found")
            }
            Failure::Brain(error) => error,
        }
    }
}

/// Stands in the arguments where the path of the file with the
/// instructions goes.
const SYSTEM_FILE: &str = "{system-file}";

/// A command ready to run.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Filled {
    arguments: Vec<String>,
    /// What the agent reads on standard input.
    stdin: Option<String>,
    /// The instructions, when they go in a file named at [`SYSTEM_FILE`].
    system_file: Option<String>,
}

impl Filled {
    /// The same with the instructions in the arguments.
    fn inline(mut self) -> Self {
        if let Some(system) = self.system_file.take() {
            for at in 0..self.arguments.len() {
                if self.arguments[at] == SYSTEM_FILE {
                    self.arguments[at] = system.clone();
                    if let Some(option) = at.checked_sub(1).and_then(|i| self.arguments.get_mut(i))
                    {
                        *option = option.trim_end_matches("-file").to_string();
                    }
                }
            }
        }
        self
    }
}

/// A file only the user can read, deleted when dropped.
struct PrivateFile(PathBuf);

impl PrivateFile {
    fn new(text: &str) -> std::io::Result<Self> {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("alwaysbot-{}.txt", uuid::Uuid::new_v4()));
        let mut open = std::fs::OpenOptions::new();
        // Never a file or a link that is already there.
        open.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open.mode(0o600);
        }
        let mut file = open.open(&path)?;
        let kept = Self(path);
        file.write_all(text.as_bytes())?;
        Ok(kept)
    }
}

impl Drop for PrivateFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Fills the `{prompt}` and `{system}` placeholders of `command`. Without a
/// `{system}` placeholder the instructions go in front of the prompt.
///
/// Other users of the computer can read a program's arguments, so Claude
/// Code, Codex and opencode get the prompt on standard input, and Claude Code its
/// instructions in a file. The other agents have the text as an argument.
fn fill(command: Vec<String>, request: &BrainRequest, prompt: String) -> Filled {
    let has_system_slot = command.iter().any(|arg| arg.contains("{system}"));
    let prompt = if has_system_slot {
        prompt
    } else {
        format!("{}\n\n{}", request.system, prompt)
    };
    let program = command
        .first()
        .and_then(|program| Path::new(program).file_stem())
        .map(|stem| stem.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let claude = program == "claude" && command.iter().any(|arg| arg == "-p" || arg == "--print");
    let codex = program == "codex" && command.get(1).is_some_and(|arg| arg == "exec");
    let opencode = program == "opencode" && command.get(1).is_some_and(|arg| arg == "run");
    let one_prompt = command.iter().filter(|arg| *arg == "{prompt}").count() == 1;

    let mut filled = Filled {
        arguments: Vec::new(),
        stdin: None,
        system_file: None,
    };
    for arg in command {
        match arg.as_str() {
            "{prompt}" if claude && one_prompt => filled.stdin = Some(prompt.clone()),
            "{prompt}" if codex && one_prompt => {
                filled.arguments.push("-".to_string());
                filled.stdin = Some(prompt.clone());
            }
            // Without a message opencode takes all of standard input as one.
            "{prompt}" if opencode && one_prompt => {
                filled.arguments.pop_if(|last| last == "--");
                filled.stdin = Some(prompt.clone());
            }
            "{prompt}" => filled.arguments.push(prompt.clone()),
            "{system}" => {
                let option = filled.arguments.last_mut().filter(|option| {
                    claude
                        && ["--system-prompt", "--append-system-prompt"].contains(&option.as_str())
                });
                if let Some(option) = option {
                    option.push_str("-file");
                    filled.system_file = Some(request.system.clone());
                    filled.arguments.push(SYSTEM_FILE.to_string());
                } else {
                    filled.arguments.push(request.system.clone());
                }
            }
            _ => filled.arguments.push(arg),
        }
    }
    filled
}

/// Whether the agent does not know the options that name a file with the
/// instructions, as an older Claude Code.
fn no_system_file(error: &BrainError) -> bool {
    let text = error.to_string();
    text.contains("unknown option") && text.contains("system-prompt-file")
}

/// Whether the agent refused an option it does not know, as an older
/// Claude Code does with `--system-prompt-snapshot` or `--name`.
fn unknown_option(error: &BrainError) -> bool {
    let text = error.to_string();
    text.contains("unknown option")
        && (text.contains("--system-prompt-snapshot") || text.contains("--name"))
}

/// Whether `claude agents --json` output lists the session `id`.
fn lists_session(json: &[u8], id: &str) -> bool {
    let Ok(serde_json::Value::Array(sessions)) = serde_json::from_slice(json) else {
        return false;
    };
    sessions
        .iter()
        .any(|session| session["sessionId"] == id || session["session_id"] == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_program::program;
    use tokio::sync::mpsc::unbounded_channel;

    fn brain(command: &[&str]) -> CliAgentBrain {
        brain_with_model(command, "")
    }

    fn brain_with_model(command: &[&str], model: &str) -> CliAgentBrain {
        let config = CliAgentConfig {
            command: command.iter().map(|a| (*a).to_string()).collect(),
            model: None,
            reach: None,
            folder: None,
            keep_session: false,
        };
        CliAgentBrain::new("test-agent", &config, model, Duration::from_secs(5))
    }

    fn request() -> BrainRequest {
        BrainRequest {
            system: "be brief".to_string(),
            history: Vec::new(),
            user: "say $(whoami); echo hi".to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn fills_both_placeholders() {
        let args = brain(&["agent", "-p", "{prompt}", "--system", "{system}"])
            .arguments(&request())
            .arguments;
        assert_eq!(
            args,
            [
                "agent",
                "-p",
                "say $(whoami); echo hi",
                "--system",
                "be brief"
            ]
        );
    }

    #[test]
    fn the_model_goes_after_the_command() {
        let args = brain_with_model(&["claude", "-p", "{prompt}"], "haiku").arguments(&request());
        assert_eq!(&args.arguments[2..], ["--model", "haiku"]);
        assert_eq!(
            args.stdin.as_deref(),
            Some("be brief\n\nsay $(whoami); echo hi")
        );
    }

    #[test]
    fn no_model_leaves_the_command_alone() {
        let args = brain(&["codex", "exec", "{prompt}"])
            .arguments(&request())
            .arguments;
        assert_eq!(args.len(), 3);
        assert!(!args.iter().any(|arg| arg == "--model"));
    }

    #[test]
    fn a_model_placeholder_takes_the_model() {
        let command = ["agent", "-m", "{model}", "{prompt}"];
        let args = brain_with_model(&command, "fast-one")
            .arguments(&request())
            .arguments;
        assert_eq!(&args[..3], ["agent", "-m", "fast-one"]);
        assert_eq!(args.len(), 4);

        let args = brain(&command).arguments(&request()).arguments;
        assert_eq!(args[0], "agent");
        assert_eq!(args.len(), 2, "the placeholder and its option are dropped");
    }

    #[test]
    fn claude_code_and_codex_get_the_words_off_the_command_line() {
        let config = alwaysbot_core::config::BrainConfig::default();
        let filled = |agent: &CliAgentConfig| {
            CliAgentBrain::new("agent", agent, "", Duration::from_secs(5)).arguments(&request())
        };
        let claude = filled(&config.claude_code);
        assert_eq!(
            &claude.arguments[..4],
            ["claude", "-p", "--system-prompt-file", SYSTEM_FILE]
        );
        assert_eq!(claude.stdin.as_deref(), Some("say $(whoami); echo hi"));
        assert_eq!(claude.system_file.as_deref(), Some("be brief"));
        let inline = claude.inline();
        assert_eq!(
            &inline.arguments[1..4],
            ["-p", "--system-prompt", "be brief"]
        );
        assert_eq!(inline.system_file, None);

        let codex = filled(&config.codex);
        assert_eq!(
            codex.arguments,
            ["codex", "exec", "--skip-git-repo-check", "-"]
        );
        assert_eq!(
            codex.stdin.as_deref(),
            Some("be brief\n\nsay $(whoami); echo hi")
        );
        assert_eq!(filled(&config.cursor).stdin, None);
    }

    /// A stand-in program called `claude` that shows what it was given.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_instructions_go_in_a_private_file_that_is_gone_after() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("claude");
        let script = |old: bool| {
            let refuse = if old {
                "case \"$2\" in *-file) echo \"error: unknown option '$2'\" >&2; exit 1;; esac\n"
            } else {
                ""
            };
            let show = if old {
                "echo \"$3\""
            } else {
                "ls -l \"$3\" | cut -c1-10; echo \"$3\"; cat \"$3\"; echo"
            };
            std::fs::write(&path, format!("#!/bin/sh\n{refuse}{show}\ncat\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        let program = path.display().to_string();
        let brain = brain(&[&program, "-p", "{prompt}", "--system-prompt", "{system}"]);
        let (tx, _rx) = unbounded_channel();

        script(false);
        let reply = brain.reply(&request(), &tx).await.unwrap();
        let lines: Vec<&str> = reply.lines().collect();
        assert_eq!(lines[0], "-rw-------");
        assert!(!Path::new(lines[1]).exists(), "{reply}");
        assert_eq!(&lines[2..], ["be brief", "say $(whoami); echo hi"]);

        // One from before the option gets them as an argument.
        script(true);
        let reply = brain.reply(&request(), &tx).await.unwrap();
        assert_eq!(reply, "be brief\nsay $(whoami); echo hi");
    }

    #[test]
    fn default_commands_ask_for_the_configured_model() {
        let config = alwaysbot_core::config::BrainConfig::default();
        let kind = alwaysbot_core::config::BrainKind::ClaudeCode;
        let agent = CliAgentBrain::new(
            "claude-code",
            &config.claude_code,
            config.model(kind),
            Duration::from_secs(5),
        );
        let args = agent.arguments(&request()).arguments;
        assert_eq!(args[0], "claude");
        assert_eq!(&args[args.len() - 2..], ["--model", "haiku"]);
    }

    #[test]
    fn prepends_instructions_without_a_system_slot() {
        let args = brain(&["agent", "{prompt}"])
            .arguments(&request())
            .arguments;
        assert_eq!(args[1], "be brief\n\nsay $(whoami); echo hi");
    }

    #[tokio::test]
    async fn returns_stdout_without_shell_expansion() {
        let (tx, mut rx) = unbounded_channel();
        let reply = brain(&[program(), "print", "{prompt}"])
            .reply(&request(), &tx)
            .await
            .unwrap();
        assert_eq!(reply, "be brief\n\nsay $(whoami); echo hi");
        assert_eq!(rx.recv().await.unwrap(), "be brief\n");
    }

    #[tokio::test]
    async fn a_missing_program_is_unavailable() {
        let (tx, _rx) = unbounded_channel();
        let error = brain(&["alwaysbot-no-such-program", "{prompt}"])
            .reply(&request(), &tx)
            .await
            .unwrap_err();
        assert!(matches!(error, BrainError::Unavailable { .. }));
    }

    #[tokio::test]
    async fn a_failing_program_reports_its_error_output() {
        let (tx, _rx) = unbounded_channel();
        let error = brain(&[program(), "fail", "{prompt}"])
            .reply(&request(), &tx)
            .await
            .unwrap_err();
        assert!(matches!(error, BrainError::Failed { .. }));
        assert!(error.to_string().contains("boom"));
    }

    #[tokio::test]
    async fn a_streaming_agent_is_passed_on_as_it_writes() {
        let events = r#"{"type":"system","subtype":"init"}
{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"[happy] It is "}}}
{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"sunny."}}}
{"type":"result","subtype":"success","is_error":false,"result":"[happy] It is sunny."}
"#;
        let brain = brain(&[
            program(),
            "print",
            events,
            "{prompt}",
            "--output-format",
            "stream-json",
        ]);
        let (tx, mut rx) = unbounded_channel();
        let reply = brain.reply(&request(), &tx).await.unwrap();
        assert_eq!(reply, "[happy] It is sunny.");
        assert_eq!(rx.recv().await.unwrap(), "[happy] It is ");
        assert_eq!(rx.recv().await.unwrap(), "sunny.");
    }

    #[tokio::test]
    async fn a_job_goes_on_after_the_answer_and_is_reported() {
        jobs::set_reports_here(true);
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let answer = r#"{"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"b1","description":"Fetch the prices"}]}
{"type":"result","subtype":"success","is_error":false,"result":"[happy] I started it."}"#;
        let report = r#"{"type":"system","subtype":"background_tasks_changed","tasks":[]}
{"type":"result","subtype":"success","is_error":false,"result":"[happy] All 757 are priced."}"#;
        let mut agent = brain(&[
            program(),
            "later",
            answer,
            report,
            "{prompt}",
            "--output-format",
            "stream-json",
        ])
        .with_activity(Some(Paths { home: home.clone() }));
        agent.folder = Some(dir.path().to_path_buf());
        let (tx, _rx) = unbounded_channel();
        let reply = agent.reply(&request(), &tx).await.unwrap();
        assert_eq!(reply, "[happy] I started it.");
        let running = jobs::running(&home);
        assert_eq!(running[0].what, "Fetch the prices");
        assert!(agent.works_on());
        // The brain can go, as when the user picks another one.
        drop(agent);
        std::fs::write(dir.path().join("go"), "").unwrap();
        for _ in 0..200 {
            if !jobs::untold(&home).is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let ended = jobs::untold(&home);
        assert!(ended[0].ok);
        assert_eq!(ended[0].said, "[happy] All 757 are priced.");

        let lost = jobs::start(&home, jobs::Kind::Agent, "a", "b", &jobs::this_program()).unwrap();
        drop(AgentJob {
            home: home.clone(),
            id: lost.id.clone(),
            ended: false,
        });
        assert!(!jobs::get(&home, &lost.id).unwrap().ok);
    }

    #[test]
    fn opencode_gets_the_model_and_the_message_on_standard_input() {
        let config = alwaysbot_core::config::BrainConfig::default();
        let opencode = |model: &str| {
            CliAgentBrain::new("opencode", &config.opencode, model, Duration::from_secs(5))
                .arguments(&request())
        };
        let filled = opencode("ollama/qwen3:8b");
        assert_eq!(
            filled.arguments,
            [
                "opencode",
                "run",
                "--format",
                "json",
                "--model",
                "ollama/qwen3:8b"
            ]
        );
        assert_eq!(
            filled.stdin.as_deref(),
            Some("be brief\n\nsay $(whoami); echo hi")
        );
        // Without a model opencode picks its own.
        let args = opencode("").arguments;
        assert_eq!(args, ["opencode", "run", "--format", "json"]);
    }

    /// A stand-in `opencode` program that prints `lines`.
    #[cfg(unix)]
    fn fake_opencode(dir: &std::path::Path, lines: &[&str]) -> String {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("opencode");
        let quoted: Vec<String> = lines.iter().map(|l| format!("'{l}'")).collect();
        std::fs::write(
            &path,
            format!("#!/bin/sh\nprintf '%s\\n' {}\n", quoted.join(" ")),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path.display().to_string()
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn opencode_events_make_the_reply() {
        let dir = tempfile::tempdir().unwrap();
        let program = fake_opencode(
            dir.path(),
            &[
                r#"{"type":"step_start","sessionID":"ses_a","part":{"type":"step-start"}}"#,
                r#"{"type":"text","sessionID":"ses_a","part":{"type":"text","text":"Let me look."}}"#,
                r#"{"type":"tool_use","sessionID":"ses_a","part":{"type":"tool","tool":"webfetch","state":{"status":"completed"}}}"#,
                r#"{"type":"text","sessionID":"ses_a","part":{"type":"text","text":"[happy] It is sunny."}}"#,
            ],
        );
        let brain = brain(&[&program, "run", "--format", "json", "--", "{prompt}"]);
        let (tx, mut rx) = unbounded_channel();
        let reply = brain.reply(&request(), &tx).await.unwrap();
        assert_eq!(reply, "Let me look.\n[happy] It is sunny.");
        assert_eq!(rx.recv().await.unwrap(), "Let me look.");
        assert_eq!(rx.recv().await.unwrap(), "\n");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_opencode_run_stopped_by_a_refusal_says_which_tool() {
        let dir = tempfile::tempdir().unwrap();
        let program = fake_opencode(
            dir.path(),
            &[
                r#"{"type":"tool_use","sessionID":"ses_a","part":{"type":"tool","tool":"bash","state":{"status":"error","error":"The user rejected permission to use this specific tool call."}}}"#,
            ],
        );
        let brain = brain(&[&program, "run", "--format", "json", "--", "{prompt}"]);
        let (tx, _rx) = unbounded_channel();
        let error = brain.reply(&request(), &tx).await.unwrap_err();
        assert!(error.to_string().contains("wanted to use bash"), "{error}");
    }

    #[tokio::test]
    async fn a_failed_streaming_run_is_an_error() {
        let events = r#"{"type":"result","subtype":"success","is_error":true,"result":"Not logged in"}
"#;
        let brain = brain(&[
            program(),
            "print",
            events,
            "{prompt}",
            "--output-format",
            "stream-json",
        ]);
        let (tx, _rx) = unbounded_channel();
        let error = brain.reply(&request(), &tx).await.unwrap_err();
        assert!(error.to_string().contains("Not logged in"), "{error}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_agent_starts_in_its_folder() {
        let folder = tempfile::tempdir().unwrap();
        let config = CliAgentConfig {
            command: vec!["sh".into(), "-c".into(), "pwd".into(), "{prompt}".into()],
            model: None,
            reach: None,
            folder: Some(folder.path().to_path_buf()),
            keep_session: false,
        };
        let brain = CliAgentBrain::new("here", &config, "", Duration::from_secs(5));
        let (tx, _rx) = unbounded_channel();
        let reply = brain.reply(&request(), &tx).await.unwrap();
        let expected = folder.path().canonicalize().unwrap();
        assert_eq!(
            std::path::Path::new(&reply).canonicalize().unwrap(),
            expected
        );

        let gone = CliAgentConfig {
            folder: Some(folder.path().join("missing")),
            ..config
        };
        let brain = CliAgentBrain::new("here", &gone, "", Duration::from_secs(5));
        let error = brain.reply(&request(), &tx).await.unwrap_err();
        assert!(matches!(error, BrainError::Unavailable { .. }));
        assert!(error.to_string().contains("does not exist"));
    }

    #[tokio::test]
    async fn a_slow_program_times_out() {
        let config = CliAgentConfig {
            command: vec![program().into(), "sleep".into()],
            model: None,
            reach: None,
            folder: None,
            keep_session: false,
        };
        let brain = CliAgentBrain::new("slow", &config, "", Duration::from_millis(100));
        let (tx, _rx) = unbounded_channel();
        assert!(matches!(
            brain.reply(&request(), &tx).await,
            Err(BrainError::Timeout { .. })
        ));
    }

    /// A stand-in for Claude Code: logs each run's arguments, lists the
    /// sessions in `agents.json`, says a conversation is gone while a file
    /// `gone` exists and refuses the newer options while `old` exists.
    struct FakeClaude {
        dir: tempfile::TempDir,
        brain: CliAgentBrain,
    }

    impl FakeClaude {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let work = dir.path().join("work");
            std::fs::create_dir(&work).unwrap();
            let mut config = CliAgentConfig::claude_code();
            config.command[0] = program().into();
            config.command.insert(1, "claude".into());
            config.folder = Some(work);
            config.keep_session = true;
            let paths = Paths {
                home: dir.path().join("home"),
            };
            let brain = CliAgentBrain::new("claude-code", &config, "haiku", Duration::from_secs(5))
                .keeping_session(Some(paths));
            Self { dir, brain }
        }

        fn touch(&self, name: &str, text: &str) {
            std::fs::write(self.dir.path().join("work").join(name), text).unwrap();
        }

        fn kept(&self) -> Option<String> {
            let paths = Paths {
                home: self.dir.path().join("home"),
            };
            agent_session::load(&paths, &self.dir.path().join("work")).map(|kept| kept.id)
        }

        /// The arguments of every run so far, one text each.
        fn runs(&self) -> Vec<String> {
            std::fs::read_to_string(self.dir.path().join("work/log"))
                .unwrap_or_default()
                .split("\n<<END>>\n")
                .filter(|run| !run.is_empty())
                .map(str::to_string)
                .collect()
        }

        async fn say(&self, request: &BrainRequest) -> String {
            let (tx, _rx) = unbounded_channel();
            self.brain.reply(request, &tx).await.unwrap()
        }
    }

    fn conversation() -> BrainRequest {
        BrainRequest {
            history: vec![alwaysbot_core::memory::Turn {
                role: alwaysbot_core::memory::Role::User,
                text: "earlier words".to_string(),
                at: chrono::Utc::now(),
            }],
            self_report: true,
            ..request()
        }
    }

    #[tokio::test]
    async fn a_kept_conversation_starts_once_and_continues() {
        let fake = FakeClaude::new();
        assert_eq!(fake.say(&conversation()).await, "ok");
        let id = fake.kept().expect("the conversation is kept");
        let first = &fake.runs()[0];
        assert!(first.contains(&format!("--session-id {id}")), "{first}");
        assert!(first.contains("--name AlwaysBot"));
        assert!(first.contains("--system-prompt-snapshot off"));
        assert!(first.contains("earlier words"), "the history starts it");
        assert!(!first.contains(NO_PERSISTENCE));

        fake.say(&conversation()).await;
        let second = &fake.runs()[1];
        assert!(second.contains(&format!("--resume {id}")), "{second}");
        assert!(!second.contains("earlier words"), "the session has them");
        assert!(!second.contains("--fork-session"));
        assert!(!second.contains(NO_PERSISTENCE));
        assert_eq!(fake.kept(), Some(id));
    }

    #[tokio::test]
    async fn an_open_conversation_is_answered_on_a_copy() {
        let fake = FakeClaude::new();
        fake.say(&conversation()).await;
        let id = fake.kept().unwrap();
        fake.touch(
            "agents.json",
            &format!(r#"[{{"sessionId":"{id}","status":"idle"}}]"#),
        );
        fake.say(&conversation()).await;
        let aside = &fake.runs()[1];
        assert!(
            aside.contains(&format!("--resume {id} --fork-session")),
            "{aside}"
        );
        assert!(aside.contains(NO_PERSISTENCE), "the copy is not saved");
        assert_eq!(fake.kept(), Some(id));
    }

    #[tokio::test]
    async fn a_deleted_conversation_is_started_again() {
        let fake = FakeClaude::new();
        fake.say(&conversation()).await;
        let old = fake.kept().unwrap();
        fake.touch("gone", "");
        assert_eq!(fake.say(&conversation()).await, "ok");
        let new = fake.kept().unwrap();
        assert_ne!(new, old);
        let runs = fake.runs();
        assert_eq!(runs.len(), 3);
        assert!(runs[2].contains(&format!("--session-id {new}")));
        assert!(runs[2].contains("earlier words"));
    }

    #[tokio::test]
    async fn an_older_claude_code_is_asked_without_the_new_options() {
        let fake = FakeClaude::new();
        fake.touch("old", "");
        assert_eq!(fake.say(&conversation()).await, "ok");
        let runs = fake.runs();
        assert_eq!(runs.len(), 2);
        assert!(!runs[1].contains("--system-prompt-snapshot"));
        assert!(!runs[1].contains("--name"));
        assert!(runs[1].contains("--session-id"));
        assert!(fake.kept().is_some());
    }

    #[tokio::test]
    async fn housekeeping_stays_out_of_the_kept_conversation() {
        let fake = FakeClaude::new();
        let journal = BrainRequest {
            self_report: false,
            ..request()
        };
        fake.say(&journal).await;
        assert_eq!(fake.kept(), None);
        let run = &fake.runs()[0];
        assert!(run.contains(NO_PERSISTENCE));
        assert!(!run.contains("--session-id") && !run.contains("--resume"));
    }

    #[test]
    fn agents_output_is_read_for_the_session() {
        let listed = br#"[{"cwd":"/x","sessionId":"abc","status":"busy"}]"#;
        assert!(lists_session(listed, "abc"));
        assert!(!lists_session(listed, "abd"));
        assert!(!lists_session(b"not json", "abc"));
    }
}
