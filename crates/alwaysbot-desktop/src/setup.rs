//! The welcome window: on the first start it finds a model on this computer,
//! offers to download one when there is none, lets the user hear the bot's
//! first answer and then opens the chat.
//!
//! Finding and downloading live in `alwaysbot_brain::discover`; this file
//! only turns the user's picks into configuration.

use alwaysbot_brain::discover::{self, Download, FoundServer, NextStep, Progress, DOWNLOADS};
use alwaysbot_core::config::{BrainKind, Config, DirectConfig};
use alwaysbot_core::persona::Persona;
use serde::{Deserialize, Serialize};

use crate::settings::PersonaChoice;

/// What the welcome window shows.
#[derive(Debug, Clone, Serialize)]
pub struct SetupPage {
    /// False when the window was opened again from the menu.
    pub first_run: bool,
    pub name: String,
    pub personas: Vec<PersonaChoice>,
    pub servers: Vec<FoundServer>,
    pub step: NextStep,
    pub downloads: Vec<Download>,
    pub ollama_install: &'static str,
    /// The command that starts an installed Ollama.
    pub ollama_start: &'static str,
    /// Coding agents whose program is installed, as (brain, label).
    pub agents: Vec<(String, String)>,
}

/// What the user picked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct SetupChoice {
    pub name: String,
    /// A persona's name, or empty to keep the personality as it is.
    pub persona: String,
    /// `direct` or a coding agent's brain name.
    pub brain: String,
    pub base_url: String,
    pub model: String,
}

fn agent_label(kind: BrainKind) -> &'static str {
    match kind {
        BrainKind::ClaudeCode => "Claude Code (uses your Claude Code sign-in; not local)",
        BrainKind::Codex => "Codex (uses your Codex sign-in; not local)",
        BrainKind::Cursor => "Cursor (uses your Cursor sign-in; not local)",
        BrainKind::Symbiont | BrainKind::Direct => "",
    }
}

/// Coding agents whose program can be found.
fn installed_agents(config: &Config, found: impl Fn(&str) -> bool) -> Vec<(String, String)> {
    BrainKind::ALL
        .into_iter()
        .filter(|kind| kind.is_cli_agent())
        .filter(|kind| {
            config
                .brain
                .cli_agent(*kind)
                .and_then(|agent| agent.command.first())
                .is_some_and(|program| found(program))
        })
        .map(|kind| (kind.as_str().to_string(), agent_label(kind).to_string()))
        .collect()
}

/// Looks around this computer and builds the page.
pub async fn page(config: &Config, first_run: bool) -> SetupPage {
    let servers = discover::scan().await;
    let step = discover::next_step(
        &servers,
        &config.brain.direct.model,
        discover::on_path("ollama"),
        discover::total_memory(),
    );
    SetupPage {
        first_run,
        name: config.bot.name.clone(),
        personas: Persona::ALL
            .iter()
            .map(|persona| PersonaChoice {
                name: persona.as_str(),
                summary: persona.summary(),
                personality: persona.personality(),
            })
            .collect(),
        servers,
        step,
        downloads: DOWNLOADS.to_vec(),
        ollama_install: discover::OLLAMA_INSTALL,
        ollama_start: discover::OLLAMA_START_COMMAND,
        agents: installed_agents(config, discover::on_path),
    }
}

/// An address on this computer, the only kind setup downloads through.
pub fn is_loopback(url: &str) -> bool {
    ["http://127.0.0.1:", "http://localhost:", "http://[::1]:"]
        .iter()
        .any(|start| url.starts_with(start))
}

fn check_url(url: &str) -> Result<&str, String> {
    let url = url.trim();
    if url.starts_with("http://") || url.starts_with("https://") {
        Ok(url)
    } else {
        Err("the model address must start with http:// or https://".to_string())
    }
}

/// Has Ollama on this computer download one of the offered models.
pub async fn download(
    base_url: &str,
    model: &str,
    report: impl FnMut(Progress),
) -> Result<(), String> {
    if !is_loopback(base_url) {
        return Err("setup only downloads through Ollama on this computer".to_string());
    }
    discover::pull(base_url, model, report).await
}

/// Asks the chosen model for a first hello.
pub async fn hello(name: &str, base_url: &str, model: &str) -> Result<String, String> {
    let config = DirectConfig {
        base_url: check_url(base_url)?.to_string(),
        model: model.trim().to_string(),
        ..DirectConfig::default()
    };
    if config.model.is_empty() {
        return Err("pick a model first".to_string());
    }
    let name = if name.trim().is_empty() {
        "your buddy"
    } else {
        name.trim()
    };
    discover::say_hello(&config, name).await
}

/// Puts the user's picks into `config`. Changes nothing when a pick is bad.
pub fn apply(
    config: &mut Config,
    choice: &SetupChoice,
    today: chrono::NaiveDate,
) -> Result<(), String> {
    let mut next = config.clone();
    let name = choice.name.trim();
    if !name.is_empty() {
        next.bot.name = name.to_string();
    }
    if !choice.persona.is_empty() {
        let persona: Persona = choice.persona.parse()?;
        next.bot.personality = persona.personality().to_string();
    }
    let kind: BrainKind = choice
        .brain
        .parse()
        .map_err(|e: alwaysbot_core::config::ConfigError| e.to_string())?;
    match kind {
        BrainKind::Direct => {
            next.brain.direct.base_url = check_url(&choice.base_url)?.to_string();
            let model = choice.model.trim();
            if model.is_empty() {
                return Err("pick a model first".to_string());
            }
            next.brain.direct.model = model.to_string();
        }
        BrainKind::Symbiont => {
            return Err("Symbiont is set up from the settings, not here".to_string());
        }
        _ => {}
    }
    next.brain.kind = kind;
    if next.brain.fallback == Some(kind) {
        next.brain.fallback = None;
    }
    next.bot.born.get_or_insert(today);
    next.validate().map_err(|e| e.to_string())?;
    *config = next;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day() -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
    }

    fn local(model: &str) -> SetupChoice {
        SetupChoice {
            name: "Pixel".to_string(),
            persona: "grumpy".to_string(),
            brain: "direct".to_string(),
            base_url: "http://127.0.0.1:11434/v1".to_string(),
            model: model.to_string(),
        }
    }

    #[test]
    fn a_local_model_is_saved_with_name_and_persona() {
        let mut config = Config::default();
        apply(&mut config, &local("gemma4:e4b"), day()).unwrap();
        assert_eq!(config.bot.name, "Pixel");
        assert_eq!(config.bot.personality, Persona::Grumpy.personality());
        assert_eq!(config.brain.kind, BrainKind::Direct);
        assert_eq!(config.brain.direct.model, "gemma4:e4b");
        assert_eq!(config.bot.born, Some(day()));
    }

    #[test]
    fn a_rerun_keeps_what_was_not_picked() {
        let mut config = Config::default();
        config.bot.personality = "My own words.".to_string();
        config.bot.born = chrono::NaiveDate::from_ymd_opt(2026, 1, 1);
        config.brain.fallback = Some(BrainKind::Codex);
        let choice = SetupChoice {
            name: String::new(),
            persona: String::new(),
            ..local("qwen3:8b")
        };
        apply(&mut config, &choice, day()).unwrap();
        assert_eq!(config.bot.name, Config::default().bot.name);
        assert_eq!(config.bot.personality, "My own words.");
        assert_eq!(config.bot.born, chrono::NaiveDate::from_ymd_opt(2026, 1, 1));
        assert_eq!(config.brain.fallback, Some(BrainKind::Codex));
    }

    #[test]
    fn a_coding_agent_can_be_picked_and_is_not_its_own_fallback() {
        let mut config = Config::default();
        config.brain.fallback = Some(BrainKind::ClaudeCode);
        let choice = SetupChoice {
            brain: "claude-code".to_string(),
            ..SetupChoice::default()
        };
        apply(&mut config, &choice, day()).unwrap();
        assert_eq!(config.brain.kind, BrainKind::ClaudeCode);
        assert_eq!(config.brain.fallback, None);
    }

    #[test]
    fn bad_picks_change_nothing() {
        let before = Config::default();
        let mut config = before.clone();
        for bad in [
            local(""),
            SetupChoice {
                base_url: "localhost:11434".to_string(),
                ..local("m")
            },
            SetupChoice {
                persona: "nobody".to_string(),
                ..local("m")
            },
            SetupChoice {
                brain: "symbiont".to_string(),
                ..local("m")
            },
            SetupChoice {
                name: "x".repeat(200),
                ..local("m")
            },
        ] {
            assert!(apply(&mut config, &bad, day()).is_err(), "{bad:?}");
            assert_eq!(config, before);
        }
    }

    #[test]
    fn only_installed_agents_are_offered() {
        let config = Config::default();
        let agents = installed_agents(&config, |program| program == "codex");
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].0, "codex");
        assert!(installed_agents(&config, |_| false).is_empty());
    }

    #[test]
    fn downloads_go_only_through_this_computer() {
        assert!(is_loopback("http://127.0.0.1:11434/v1"));
        assert!(is_loopback("http://localhost:11434/v1"));
        assert!(!is_loopback("http://192.168.1.5:11434/v1"));
        assert!(!is_loopback("http://127.0.0.1.example.com:11434/v1"));
    }

    #[tokio::test]
    async fn a_download_elsewhere_is_refused() {
        let error = download("http://10.0.0.2:11434/v1", "gemma4:e2b", |_| {})
            .await
            .unwrap_err();
        assert!(error.contains("this computer"));
    }
}
