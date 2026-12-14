//! A brain that drives a coding agent through its command line.
//!
//! The agent runs once per request in non-interactive mode and its standard
//! output is the reply. Arguments are passed directly to the program, never
//! through a shell. The chosen model goes to the agent as `--model <name>`,
//! which Claude Code, Codex, Cursor and opencode all understand.
//!
//! The agent is not given any permission flags: it starts in the configured
//! folder (the home folder by default) and acts with the tools and
//! permissions the user set up for it there, as if they ran it themselves.
//! Since nobody can answer its permission prompts, anything that would ask
//! is refused by the agent.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use alwaysbot_core::activity::{self, AllowedBy, Entry, Kind};
use alwaysbot_core::config::CliAgentConfig;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::reach::Reach;
use async_trait::async_trait;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc::UnboundedSender;

use crate::agent_stream::{self, Piece, StreamReader};
use crate::{Brain, BrainError, BrainRequest};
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
        }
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

    /// Fills the `{prompt}` and `{system}` placeholders. Without a `{system}`
    /// placeholder the instructions go in front of the prompt.
    fn arguments(&self, request: &BrainRequest) -> Vec<String> {
        let command = self.command_with_model();
        let has_system_slot = command.iter().any(|arg| arg.contains("{system}"));
        let prompt = if has_system_slot {
            request.folded_prompt()
        } else {
            format!("{}\n\n{}", request.system, request.folded_prompt())
        };
        command
            .iter()
            .map(|arg| match arg.as_str() {
                "{prompt}" => prompt.clone(),
                "{system}" => request.system.clone(),
                _ => arg.clone(),
            })
            .collect()
    }

    async fn run(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Result<String, BrainError> {
        let arguments = self.arguments(request);
        let (program, rest) = arguments
            .split_first()
            .ok_or_else(|| BrainError::failed(&self.name, "the command is empty"))?;

        timing::mark(&format!("starting {program}"));
        let mut command = Command::new(program);
        if let Some(folder) = &self.folder {
            if !folder.is_dir() {
                return Err(BrainError::unavailable(
                    &self.name,
                    format!("its folder {} does not exist", folder.display()),
                ));
            }
            command.current_dir(folder);
        }
        let mut child = command
            .args(rest)
            .stdin(Stdio::null())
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
        let mut lines = BufReader::new(stdout).lines();
        while let Some(line) = lines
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
                        finish = Some(done);
                    }
                }
            }
        }
        if let Some(done) = &finish {
            if let Some(error) = &done.error {
                let detail: String = error.trim().chars().take(300).collect();
                return Err(BrainError::failed(
                    &self.name,
                    format!("`{program}`: {detail}"),
                ));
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
            ));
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
            ));
        }
        if full.trim().is_empty() {
            return Err(BrainError::failed(
                &self.name,
                format!("`{program}` printed nothing"),
            ));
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
        tokio::time::timeout(self.timeout, self.run(request, sink))
            .await
            .map_err(|_| BrainError::Timeout {
                brain: self.name.clone(),
                seconds: self.timeout.as_secs(),
            })?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let args =
            brain(&["agent", "-p", "{prompt}", "--system", "{system}"]).arguments(&request());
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
        assert_eq!(&args[3..], ["--model", "haiku"]);
        assert_eq!(args[2], "be brief\n\nsay $(whoami); echo hi");
    }

    #[test]
    fn no_model_leaves_the_command_alone() {
        let args = brain(&["codex", "exec", "{prompt}"]).arguments(&request());
        assert_eq!(args.len(), 3);
        assert!(!args.iter().any(|arg| arg == "--model"));
    }

    #[test]
    fn a_model_placeholder_takes_the_model() {
        let command = ["agent", "-m", "{model}", "{prompt}"];
        let args = brain_with_model(&command, "fast-one").arguments(&request());
        assert_eq!(&args[..3], ["agent", "-m", "fast-one"]);
        assert_eq!(args.len(), 4);

        let args = brain(&command).arguments(&request());
        assert_eq!(args[0], "agent");
        assert_eq!(args.len(), 2, "the placeholder and its option are dropped");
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
        let args = agent.arguments(&request());
        assert_eq!(args[0], "claude");
        assert_eq!(&args[args.len() - 2..], ["--model", "haiku"]);
    }

    #[test]
    fn prepends_instructions_without_a_system_slot() {
        let args = brain(&["agent", "{prompt}"]).arguments(&request());
        assert_eq!(args[1], "be brief\n\nsay $(whoami); echo hi");
    }

    #[tokio::test]
    async fn returns_stdout_without_shell_expansion() {
        let (tx, mut rx) = unbounded_channel();
        let reply = brain(&["echo", "{prompt}"])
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
        let error = brain(&["sh", "-c", "echo boom >&2; exit 3", "{prompt}"])
            .reply(&request(), &tx)
            .await
            .unwrap_err();
        assert!(matches!(error, BrainError::Failed { .. }));
        assert!(error.to_string().contains("boom"));
    }

    #[tokio::test]
    async fn a_streaming_agent_is_passed_on_as_it_writes() {
        let script = r#"printf '%s\n' \
'{"type":"system","subtype":"init"}' \
'{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"[happy] It is "}}}' \
'{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"sunny."}}}' \
'{"type":"result","subtype":"success","is_error":false,"result":"[happy] It is sunny."}'"#;
        let brain = brain(&[
            "sh",
            "-c",
            script,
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

    #[test]
    fn opencode_gets_the_model_and_the_message_after_a_separator() {
        let config = alwaysbot_core::config::BrainConfig::default();
        let opencode = |model: &str| {
            CliAgentBrain::new("opencode", &config.opencode, model, Duration::from_secs(5))
                .arguments(&request())
        };
        let args = opencode("ollama/qwen3:8b");
        assert_eq!(
            &args[..7],
            [
                "opencode",
                "run",
                "--format",
                "json",
                "--model",
                "ollama/qwen3:8b",
                "--"
            ]
        );
        assert_eq!(args[7], "be brief\n\nsay $(whoami); echo hi");
        assert_eq!(args.len(), 8);
        // Without a model opencode picks its own.
        let args = opencode("");
        assert_eq!(&args[..5], ["opencode", "run", "--format", "json", "--"]);
        assert_eq!(args.len(), 6);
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
        let script = r#"printf '%s\n' '{"type":"result","subtype":"success","is_error":true,"result":"Not logged in"}'"#;
        let brain = brain(&[
            "sh",
            "-c",
            script,
            "{prompt}",
            "--output-format",
            "stream-json",
        ]);
        let (tx, _rx) = unbounded_channel();
        let error = brain.reply(&request(), &tx).await.unwrap_err();
        assert!(error.to_string().contains("Not logged in"), "{error}");
    }

    #[tokio::test]
    async fn the_agent_starts_in_its_folder() {
        let folder = tempfile::tempdir().unwrap();
        let config = CliAgentConfig {
            command: vec!["sh".into(), "-c".into(), "pwd".into(), "{prompt}".into()],
            model: None,
            reach: None,
            folder: Some(folder.path().to_path_buf()),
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
            command: vec!["sleep".to_string(), "5".to_string()],
            model: None,
            reach: None,
            folder: None,
        };
        let brain = CliAgentBrain::new("slow", &config, "", Duration::from_millis(100));
        let (tx, _rx) = unbounded_channel();
        assert!(matches!(
            brain.reply(&request(), &tx).await,
            Err(BrainError::Timeout { .. })
        ));
    }
}
