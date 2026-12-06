//! A brain that drives a coding agent through its command line.
//!
//! The agent runs once per request in non-interactive mode and its standard
//! output is the reply. Arguments are passed directly to the program, never
//! through a shell.

use std::process::Stdio;
use std::time::Duration;

use alwaysbot_core::config::CliAgentConfig;
use async_trait::async_trait;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc::UnboundedSender;

use crate::{Brain, BrainError, BrainRequest};

pub struct CliAgentBrain {
    name: String,
    command: Vec<String>,
    timeout: Duration,
}

impl CliAgentBrain {
    pub fn new(name: &str, config: &CliAgentConfig, timeout: Duration) -> Self {
        Self {
            name: name.to_string(),
            command: config.command.clone(),
            timeout,
        }
    }

    /// Fills the `{prompt}` and `{system}` placeholders. Without a `{system}`
    /// placeholder the instructions go in front of the prompt.
    fn arguments(&self, request: &BrainRequest) -> Vec<String> {
        let has_system_slot = self.command.iter().any(|arg| arg.contains("{system}"));
        let prompt = if has_system_slot {
            request.folded_prompt()
        } else {
            format!("{}\n\n{}", request.system, request.folded_prompt())
        };
        self.command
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

        let mut child = Command::new(program)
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

        let mut full = String::new();
        let mut lines = BufReader::new(stdout).lines();
        while let Some(line) = lines
            .next_line()
            .await
            .map_err(|e| BrainError::failed(&self.name, e))?
        {
            let line = format!("{line}\n");
            full.push_str(&line);
            let _ = sink.send(line);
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
        let config = CliAgentConfig {
            command: command.iter().map(|a| (*a).to_string()).collect(),
        };
        CliAgentBrain::new("test-agent", &config, Duration::from_secs(5))
    }

    fn request() -> BrainRequest {
        BrainRequest {
            system: "be brief".to_string(),
            history: Vec::new(),
            user: "say $(whoami); echo hi".to_string(),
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
    async fn a_slow_program_times_out() {
        let config = CliAgentConfig {
            command: vec!["sleep".to_string(), "5".to_string()],
        };
        let brain = CliAgentBrain::new("slow", &config, Duration::from_millis(100));
        let (tx, _rx) = unbounded_channel();
        assert!(matches!(
            brain.reply(&request(), &tx).await,
            Err(BrainError::Timeout { .. })
        ));
    }
}
