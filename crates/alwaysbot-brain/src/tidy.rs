//! Runs a memory tidy-up (`alwaysbot_core::tidy`) with a brain: the brain
//! reads the facts and lessons and proposes, the core decides and applies.
//!
//! The request holds remembered facts and the user's own words they came
//! from, so it goes only where `memory.tidy` allows: by default only to a
//! brain on this computer or the user's own server, and never to a
//! fallback in the cloud (the request has no plain version, so
//! `FallbackBrain` refuses it unless `brain.cloud_fallback` is
//! "everything", which counts as the cloud here).

use chrono::Utc;
use tokio::sync::mpsc::unbounded_channel;

use alwaysbot_core::activity::{self, AllowedBy, Entry};
use alwaysbot_core::config::{CloudFallback, Config, TidyMode};
use alwaysbot_core::memory::Memory;
use alwaysbot_core::reach::Reach;
use alwaysbot_core::tidy::{self, Plan, Sheet};

use crate::converse::TurnError;
use crate::{Brain, BrainRequest};

/// Where a tidy-up's request would go: the main brain's place, or the
/// cloud when a cloud fallback would get the whole request.
pub fn reach(config: &Config) -> Reach {
    let brain = &config.brain;
    if brain.fallback_leaves_home() && brain.cloud_fallback == CloudFallback::Everything {
        Reach::Cloud
    } else {
        brain.reach(brain.kind)
    }
}

/// Whether a tidy-up may send memory to the brain. `by_hand` is a tidy-up
/// the user asked for, which `memory.tidy = "off"` does not stop.
pub fn allowed(config: &Config, by_hand: bool) -> Result<(), String> {
    let mode = config.memory.tidy;
    if mode == TidyMode::Off && !by_hand {
        return Err("memory.tidy is \"off\"".to_string());
    }
    if mode != TidyMode::Always && reach(config) == Reach::Cloud {
        return Err(
            "the brain runs in the cloud and memory.tidy only sends memory to a brain on \
             this computer or your own server; set memory.tidy = \"always\" to allow it"
                .to_string(),
        );
    }
    Ok(())
}

/// What a tidy-up did.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub plan: Plan,
    /// Whether memory changed (or suggestions were saved); false for a
    /// dry run.
    pub applied: bool,
    /// Whether the plan was saved as suggestions for the user rather than
    /// carried out (`memory.tidy_ask`).
    pub suggested: bool,
}

impl Outcome {
    /// One line for the chat or the command line.
    pub fn describe(&self) -> String {
        if self.suggested {
            tidy::describe_suggested(&self.plan)
        } else {
            tidy::describe(&self.plan)
        }
    }
}

/// Runs one tidy-up: reads the next batch of facts and the lessons, asks
/// `brain` what to take out and checks its answer. With
/// `memory.tidy_ask` on, what passes the checks is saved as suggestions;
/// otherwise it is taken out. A dry run changes nothing.
pub async fn tidy_memory(
    brain: &dyn Brain,
    memory: &Memory,
    config: &Config,
    dry_run: bool,
) -> Result<Outcome, TurnError> {
    let now = Utc::now();
    let ask = config.memory.tidy_ask;
    if !dry_run {
        tidy::expire(memory, now)?;
    }
    let sheet = Sheet::read(memory)?;
    if memory.private()? || sheet.is_empty() {
        if !dry_run {
            tidy::finished(memory, &sheet)?;
        }
        return Ok(Outcome {
            plan: Plan::default(),
            applied: !dry_run,
            suggested: ask,
        });
    }
    let request = BrainRequest {
        system: tidy::tidy_prompt(&config.bot.name),
        history: Vec::new(),
        user: sheet.listing(),
        question_only: None,
        self_report: false,
        ..Default::default()
    };
    let (sink, _chunks) = unbounded_channel();
    let answer = brain.answer(&request, &sink).await?;
    if answer.origin.left_this_computer() {
        activity::record_for(
            memory,
            Entry::new(activity::Kind::Sent, "sent remembered facts for a tidy-up")
                .brain(answer.origin.brain.clone())
                .reach(answer.origin.reach)
                .allowed_by(AllowedBy::Setting("memory.tidy".to_string())),
        );
    }
    let plan = tidy::plan(&sheet, &tidy::parse(&answer.text));
    if dry_run {
        return Ok(Outcome {
            plan,
            applied: false,
            suggested: ask,
        });
    }
    // The brain may have taken a while: apply and propose check every
    // fact again, so what the user changed meanwhile wins.
    let run = now.to_rfc3339();
    let count = if ask {
        tidy::propose(memory, &plan, &run)?
    } else {
        tidy::apply(memory, &config.memory.vaults, &plan, &run)?
    };
    tidy::finished(memory, &sheet)?;
    if count > 0 {
        activity::record_for(
            memory,
            Entry::new(
                activity::Kind::Memory,
                if ask {
                    format!("tidy-up suggested taking out {count} item(s)")
                } else {
                    format!("tidied memory: took out {count} item(s)")
                },
            )
            .allowed_by(AllowedBy::Setting("memory.tidy".to_string())),
        );
    }
    Ok(Outcome {
        plan,
        applied: true,
        suggested: ask,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alwaysbot_core::config::BrainKind;
    use async_trait::async_trait;
    use std::sync::Mutex;
    use tokio::sync::mpsc::UnboundedSender;

    struct Fixed {
        reply: &'static str,
        seen: Mutex<Vec<BrainRequest>>,
    }

    #[async_trait]
    impl Brain for Fixed {
        fn name(&self) -> &str {
            "fixed"
        }
        fn reach(&self) -> Reach {
            Reach::ThisComputer
        }
        async fn reply(
            &self,
            request: &BrainRequest,
            _sink: &UnboundedSender<String>,
        ) -> Result<String, crate::BrainError> {
            self.seen.lock().unwrap().push(request.clone());
            Ok(self.reply.to_string())
        }
    }

    #[tokio::test]
    async fn a_tidy_up_takes_out_what_the_brain_found_and_can_be_undone() {
        let memory = Memory::in_memory().unwrap();
        let source = memory
            .add_turn(
                "s1",
                alwaysbot_core::memory::Role::User,
                "what's the weather in Oslo?",
            )
            .unwrap();
        memory.remember_from("lives in Oslo", source).unwrap();
        for f in [
            "has a cat",
            "likes tea",
            "plays chess",
            "bakes bread",
            "runs on Sundays",
        ] {
            memory.remember(f).unwrap();
        }
        let brain = Fixed {
            reply: "Wrong: F1\n",
            seen: Mutex::new(Vec::new()),
        };
        let mut config = Config::default();
        config.memory.tidy_ask = false;
        let out = tidy_memory(&brain, &memory, &config, false).await.unwrap();
        assert!(out.applied);
        assert!(!out.suggested);
        assert_eq!(out.plan.removals.len(), 1);
        assert!(!memory
            .facts(10)
            .unwrap()
            .iter()
            .any(|f| f.text == "lives in Oslo"));
        let seen = brain.seen.lock().unwrap();
        assert!(seen[0].user.contains("weather in Oslo"));
        assert!(seen[0].question_only.is_none(), "never a plain question");
        assert_eq!(memory.tidied().unwrap().len(), 1);
        assert!(!tidy::due(&memory, Utc::now()).unwrap(), "marked as done");
    }

    #[tokio::test]
    async fn a_dry_run_changes_nothing() {
        let memory = Memory::in_memory().unwrap();
        memory.remember("likes tea").unwrap();
        memory.remember("Likes tea.").unwrap();
        let brain = Fixed {
            reply: "Nothing",
            seen: Mutex::new(Vec::new()),
        };
        let out = tidy_memory(&brain, &memory, &Config::default(), true)
            .await
            .unwrap();
        assert_eq!(out.plan.removals.len(), 1);
        assert!(!out.applied);
        assert_eq!(memory.facts(10).unwrap().len(), 2);
    }

    #[test]
    fn memory_stays_home_unless_the_user_says_otherwise() {
        let mut config = Config::default();
        config.brain.kind = BrainKind::Direct;
        assert!(allowed(&config, false).is_ok(), "local model");
        config.brain.kind = BrainKind::ClaudeCode;
        assert!(allowed(&config, false).is_err());
        assert!(allowed(&config, true).is_err(), "by hand too");
        config.memory.tidy = TidyMode::Always;
        assert!(allowed(&config, false).is_ok());
        config.brain.kind = BrainKind::Direct;
        config.memory.tidy = TidyMode::Off;
        assert!(allowed(&config, false).is_err());
        assert!(allowed(&config, true).is_ok());
    }

    #[tokio::test]
    async fn by_default_a_tidy_up_only_suggests() {
        let memory = Memory::in_memory().unwrap();
        for f in ["likes tea", "Likes tea.", "has a cat", "plays chess"] {
            memory.remember(f).unwrap();
        }
        let brain = Fixed {
            reply: "Nothing",
            seen: Mutex::new(Vec::new()),
        };
        let out = tidy_memory(&brain, &memory, &Config::default(), false)
            .await
            .unwrap();
        assert!(out.suggested);
        assert_eq!(out.plan.removals.len(), 1);
        assert_eq!(memory.facts(10).unwrap().len(), 4, "nothing taken out");
        assert_eq!(tidy::waiting(&memory).unwrap().len(), 1);
        assert!(out.describe().contains("Nothing goes unless you say so"));
    }
}
