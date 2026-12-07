//! Pluggable brains for AlwaysBot.
//!
//! A [`Brain`] turns a request (instructions, recent history, what the user
//! said) into a streamed text reply. Three families exist:
//!
//! * [`SymbiontBrain`]: an agent in a local Symbiont runtime, where tools run
//!   under the user's policies.
//! * [`DirectBrain`]: any OpenAI-compatible endpoint, local or cloud.
//! * [`CliAgentBrain`]: a coding agent's command line (Claude Code, Codex,
//!   Cursor).

pub mod approvals;
mod cli_agent;
pub mod converse;
mod direct;
pub mod discover;
mod fallback;
mod symbiont;

use std::time::Duration;

use alwaysbot_core::config::{BrainConfig, BrainKind, CloudFallback};
use alwaysbot_core::memory::{Role, Turn};
use alwaysbot_core::reach::Reach;
use async_trait::async_trait;
use tokio::sync::mpsc::UnboundedSender;

pub use approvals::{gatekeeper, Gatekeeper, SymbiontGate};
pub use cli_agent::CliAgentBrain;
pub use direct::{model_status, DirectBrain, ModelStatus};
pub use fallback::FallbackBrain;
pub use symbiont::SymbiontBrain;

#[derive(Debug, thiserror::Error)]
pub enum BrainError {
    /// The brain could not be reached at all, so another brain may be tried.
    #[error("{brain} is not reachable: {reason}")]
    Unavailable { brain: String, reason: String },
    /// The brain was reached and refused or failed the request.
    #[error("{brain} failed: {reason}")]
    Failed { brain: String, reason: String },
    #[error("{brain} did not answer within {seconds} seconds")]
    Timeout { brain: String, seconds: u64 },
}

impl BrainError {
    pub(crate) fn unavailable(brain: &str, reason: impl ToString) -> Self {
        Self::Unavailable {
            brain: brain.to_string(),
            reason: reason.to_string(),
        }
    }

    pub(crate) fn failed(brain: &str, reason: impl ToString) -> Self {
        Self::Failed {
            brain: brain.to_string(),
            reason: reason.to_string(),
        }
    }
}

/// Everything a brain needs for one reply.
#[derive(Debug, Clone, Default)]
pub struct BrainRequest {
    /// Who the bot is and how to format replies.
    pub system: String,
    /// Recent exchanges, oldest first.
    pub history: Vec<Turn>,
    /// What the user just said.
    pub user: String,
    /// The same request with nothing private in it: no memory, notes,
    /// earlier conversation or location. A fallback in the cloud gets this
    /// in place of the request (see [`CloudFallback`]). `None` means the
    /// request makes no sense without its private parts, so it never goes
    /// to such a fallback at all.
    pub question_only: Option<Box<BrainRequest>>,
}

impl BrainRequest {
    /// The history and the new message as one text, for brains that take a
    /// single prompt instead of a message list.
    pub fn folded_prompt(&self) -> String {
        if self.history.is_empty() {
            return self.user.clone();
        }
        let mut prompt = String::from("The conversation so far:\n");
        for turn in &self.history {
            let who = match turn.role {
                Role::User => "User",
                Role::Bot => "You",
            };
            prompt.push_str(&format!("{who}: {}\n", turn.text));
        }
        prompt.push_str("\nThe user now says:\n");
        prompt.push_str(&self.user);
        prompt
    }
}

/// Who answered a request, for showing the user where their words went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    /// The brain's short name, such as "direct" or "claude-code".
    pub brain: String,
    pub reach: Reach,
    /// The brain was given only the question, without memory, notes or
    /// history, because it is a fallback in the cloud.
    pub question_only: bool,
}

impl Origin {
    /// Whether the request went anywhere but this computer.
    pub fn left_this_computer(&self) -> bool {
        self.reach != Reach::ThisComputer
    }

    /// A short line for a chat, such as "this computer · direct".
    pub fn label(&self) -> String {
        let mut label = format!("{} · {}", self.reach.label(), self.brain);
        if self.question_only {
            label.push_str(" · just the question");
        }
        label
    }
}

/// A finished reply and who gave it.
#[derive(Debug, Clone)]
pub struct Answer {
    pub text: String,
    pub origin: Origin,
}

#[async_trait]
pub trait Brain: Send + Sync {
    /// A short name for messages, such as "symbiont" or "claude-code".
    fn name(&self) -> &str;

    /// Where this brain runs. Unknown counts as the cloud.
    fn reach(&self) -> Reach {
        Reach::Cloud
    }

    /// Produces a reply. Text is sent to `sink` as it arrives and the whole
    /// reply is returned at the end. A closed sink is not an error.
    async fn reply(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Result<String, BrainError>;

    /// Like [`Brain::reply`], and says who answered: a brain that hands a
    /// request on to another one names that one.
    async fn answer(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Result<Answer, BrainError> {
        let text = self.reply(request, sink).await?;
        Ok(Answer {
            text,
            origin: Origin {
                brain: self.name().to_string(),
                reach: self.reach(),
                question_only: false,
            },
        })
    }
}

/// A brain with the place it runs, as the configuration says.
struct Placed {
    brain: Box<dyn Brain>,
    reach: Reach,
}

#[async_trait]
impl Brain for Placed {
    fn name(&self) -> &str {
        self.brain.name()
    }

    fn reach(&self) -> Reach {
        self.reach
    }

    async fn reply(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Result<String, BrainError> {
        self.brain.reply(request, sink).await
    }
}

fn build_one(config: &BrainConfig, kind: BrainKind) -> Box<dyn Brain> {
    Box::new(Placed {
        brain: build_backend(config, kind),
        reach: config.reach(kind),
    })
}

fn build_backend(config: &BrainConfig, kind: BrainKind) -> Box<dyn Brain> {
    let timeout = Duration::from_secs(config.timeout_seconds);
    match kind {
        // A tool call may wait for the user's answer on top of the reply.
        BrainKind::Symbiont => Box::new(SymbiontBrain::new(
            &config.symbiont,
            timeout + Duration::from_secs(config.symbiont.ask_seconds),
        )),
        BrainKind::Direct => Box::new(DirectBrain::new(&config.direct, timeout)),
        BrainKind::ClaudeCode | BrainKind::Codex | BrainKind::Cursor => {
            let agent = config.cli_agent(kind).expect("cli brain kind");
            Box::new(CliAgentBrain::new(
                kind.as_str(),
                agent,
                config.model(kind),
                timeout,
            ))
        }
    }
}

/// The brain for one turn: the running one, or a new one built from `now`
/// when a coding agent in use was given another model since the running
/// brain was built from `built`.
pub enum TurnBrain<'a> {
    Running(&'a dyn Brain),
    Fresh(Box<dyn Brain>),
}

impl TurnBrain<'_> {
    pub fn get(&self) -> &dyn Brain {
        match self {
            TurnBrain::Running(brain) => *brain,
            TurnBrain::Fresh(brain) => brain.as_ref(),
        }
    }
}

/// Picks the brain for a turn; see [`TurnBrain`]. Only the models and
/// [`BrainConfig::cloud_fallback`] are compared: which brain answers changes
/// with a restart.
pub fn for_turn<'a>(
    running: &'a dyn Brain,
    built: &BrainConfig,
    now: &BrainConfig,
) -> TurnBrain<'a> {
    let in_use = [Some(built.kind), built.fallback];
    let changed = in_use
        .into_iter()
        .flatten()
        .any(|kind| kind.is_cli_agent() && built.model(kind) != now.model(kind));
    // What leaves the computer on a fallback counts from the next message.
    let changed = changed || built.cloud_fallback != now.cloud_fallback;
    if changed {
        TurnBrain::Fresh(build(now))
    } else {
        TurnBrain::Running(running)
    }
}

/// Builds the configured brain, wrapped with its fallback when one is set.
/// A fallback in the cloud behind a brain that is not gets only what
/// [`BrainConfig::cloud_fallback`] allows.
pub fn build(config: &BrainConfig) -> Box<dyn Brain> {
    let primary = build_one(config, config.kind);
    match config.fallback {
        Some(kind) if kind != config.kind => {
            let secondary = build_one(config, kind);
            let handoff = if config.fallback_leaves_home() {
                config.cloud_fallback
            } else {
                CloudFallback::Everything
            };
            Box::new(FallbackBrain::new(primary, secondary).with_handoff(handoff))
        }
        _ => primary,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_free::turn;

    /// Test helpers that avoid a direct chrono dependency in this crate.
    mod chrono_free {
        use super::{Role, Turn};

        pub fn turn(role: Role, text: &str) -> Turn {
            Turn {
                role,
                text: text.to_string(),
                at: Default::default(),
            }
        }
    }

    #[test]
    fn folded_prompt_includes_history() {
        let request = BrainRequest {
            system: String::new(),
            history: vec![turn(Role::User, "hi"), turn(Role::Bot, "hello")],
            user: "how are you?".to_string(),
            ..Default::default()
        };
        assert_eq!(
            request.folded_prompt(),
            "The conversation so far:\nUser: hi\nYou: hello\n\nThe user now says:\nhow are you?"
        );
    }

    #[test]
    fn folded_prompt_without_history_is_the_message() {
        let request = BrainRequest {
            system: String::new(),
            history: Vec::new(),
            user: "hi".to_string(),
            ..Default::default()
        };
        assert_eq!(request.folded_prompt(), "hi");
    }

    #[test]
    fn build_wraps_the_fallback() {
        let mut config = BrainConfig::default();
        assert_eq!(build(&config).name(), "direct");
        config.kind = BrainKind::Symbiont;
        config.fallback = Some(BrainKind::Direct);
        assert_eq!(build(&config).name(), "symbiont");
        config.kind = BrainKind::Codex;
        assert_eq!(build(&config).name(), "codex");
    }

    #[test]
    fn a_new_model_gets_a_new_brain_for_the_turn() {
        let built = BrainConfig {
            kind: BrainKind::ClaudeCode,
            ..Default::default()
        };
        let running = build(&built);
        let same = for_turn(running.as_ref(), &built, &built.clone());
        assert!(matches!(same, TurnBrain::Running(_)));

        let mut now = built.clone();
        now.set_model(BrainKind::ClaudeCode, "sonnet").unwrap();
        let fresh = for_turn(running.as_ref(), &built, &now);
        assert!(matches!(fresh, TurnBrain::Fresh(_)));
        assert_eq!(fresh.get().name(), "claude-code");

        // A model for an agent that is not in use changes nothing.
        let mut other = built.clone();
        other.set_model(BrainKind::Codex, "gpt-6-luna").unwrap();
        assert!(matches!(
            for_turn(running.as_ref(), &built, &other),
            TurnBrain::Running(_)
        ));
    }
}
