//! The welcome window: on the first start it finds a model on this computer,
//! offers to download one when there is none, lets the user hear the bot's
//! first answer and then opens the chat.
//!
//! Finding and downloading live in `alwaysbot_brain::discover`; this file
//! only turns the user's picks into configuration.

use alwaysbot_brain::discover::{self, Download, FoundServer, NextStep, Progress, DOWNLOADS};
use alwaysbot_brain::unsloth;
use alwaysbot_core::config::{BrainKind, Config, DirectConfig};
use alwaysbot_core::persona::Persona;
use serde::{Deserialize, Serialize};

use crate::services::{self, Notes, Service};
use crate::settings::PersonaChoice;
use alwaysbot_core::keys::CloudProvider;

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
    pub ollama_install: Option<&'static str>,
    /// The command that starts an installed Ollama.
    pub ollama_start: &'static str,
    /// Where Ollama is downloaded from.
    pub ollama_download: &'static str,
    /// Cloud services that answer with an API key.
    pub services: Vec<Service>,
    /// Privacy and cost notes for brains outside this computer.
    pub notes: Notes,
    /// The service the configuration already uses, if any.
    pub current_service: Option<&'static str>,
    /// Coding agents whose program is installed, as (brain, label).
    pub agents: Vec<(String, String)>,
    /// Whether Symbiont runs on this system, so the page may mention it.
    pub symbiont_offered: bool,
    /// Whether there is a Symbiont project to answer through.
    pub symbiont_project: bool,
    /// How to get to a Symbiont project from here, when there is none.
    pub symbiont_steps: Option<String>,
    /// Whether the window can make the project itself, with a button.
    pub symbiont_can_set_up: bool,
    /// The user's own model server from before, to start from.
    pub server: OwnServer,
}

/// The user's own model server, as saved.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct OwnServer {
    /// Whether it answers now.
    pub on: bool,
    pub address: String,
    pub model: String,
}

/// The brain name the page uses for the user's own server.
const MY_SERVER: &str = crate::settings::MY_SERVER;

/// Whether the Symbiont project is there.
pub fn symbiont_project() -> bool {
    alwaysbot_core::paths::Paths::discover()
        .map(|paths| paths.symbiont().join("symbiont.toml").exists())
        .unwrap_or(false)
}

/// What the user picked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct SetupChoice {
    pub name: String,
    /// A persona's name, or empty to keep the personality as it is.
    pub persona: String,
    /// `direct`, `my-server` or a coding agent's brain name.
    pub brain: String,
    /// For `direct`: a cloud service's id, or empty for a model on this
    /// computer.
    #[serde(default)]
    pub service: String,
    pub base_url: String,
    pub model: String,
    /// For a model on this computer: the variable holding its server's key,
    /// as the scan said.
    #[serde(default)]
    pub key_env: String,
}

fn agent_label(kind: BrainKind) -> &'static str {
    match kind {
        BrainKind::ClaudeCode => "Claude Code (uses your Claude Code sign-in; not local)",
        BrainKind::Codex => "Codex (uses your Codex sign-in; not local)",
        BrainKind::Cursor => "Cursor (uses your Cursor sign-in; not local)",
        BrainKind::OpenCode => {
            "opencode (uses the providers you set up in opencode; local only with a local model)"
        }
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
        discover::ollama_installed(),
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
        ollama_install: discover::ollama_install_command(),
        ollama_start: discover::OLLAMA_START_COMMAND,
        ollama_download: discover::OLLAMA_DOWNLOAD_PAGE,
        services: services::all(),
        notes: services::notes(),
        current_service: CloudProvider::by_url(&config.brain.direct.base_url).map(|p| p.id),
        agents: installed_agents(config, discover::on_path),
        symbiont_offered: alwaysbot_core::symbiont_setup::supported(),
        symbiont_project: symbiont_project(),
        symbiont_steps: alwaysbot_core::symbiont_setup::Readiness::here().steps(),
        symbiont_can_set_up: crate::symbiont_run::can_set_up(),
        server: OwnServer {
            on: config.brain.kind == BrainKind::Direct && config.brain.server.on,
            address: config.brain.server.base_url.clone(),
            model: config.brain.server.model.clone(),
        },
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

/// The direct brain's settings for a model on this computer or, with a
/// service's id, in the cloud.
///
/// `key_env` is what the scan gave with the server; only Unsloth's is taken,
/// and only for this computer, so the page cannot send another key somewhere.
fn direct_config(
    service: &str,
    base_url: &str,
    model: &str,
    key_env: &str,
) -> Result<DirectConfig, String> {
    let mut config = DirectConfig {
        model: model.trim().to_string(),
        ..DirectConfig::default()
    };
    if service.is_empty() {
        config.base_url = check_url(base_url)?.to_string();
        if key_env == unsloth::KEY_VAR && is_loopback(base_url) {
            config.api_key_env = key_env.to_string();
        }
    } else {
        let provider = CloudProvider::by_id(service).ok_or("unknown service")?;
        config.base_url = provider.base_url.to_string();
        config.api_key_env = provider.key_var.to_string();
        // Each service's own default; some newer models refuse any other.
        config.temperature = 1.0;
    }
    Ok(config)
}

/// Asks the chosen model for a first hello.
pub async fn hello(
    name: &str,
    service: &str,
    base_url: &str,
    model: &str,
    key_env: &str,
) -> Result<String, String> {
    let config = direct_config(service, base_url, model, key_env)?;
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
#[cfg(test)]
pub fn apply(
    config: &mut Config,
    choice: &SetupChoice,
    today: chrono::NaiveDate,
) -> Result<(), String> {
    apply_to(config, choice, today, false)
}

/// Applies the picks. Symbiont can be picked once its project is there
/// (`symbiont_project`).
pub fn apply_to(
    config: &mut Config,
    choice: &SetupChoice,
    today: chrono::NaiveDate,
    symbiont_project: bool,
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
    let own_server = choice.brain == MY_SERVER;
    let kind = if own_server {
        // The user's server answers through the direct brain.
        BrainKind::Direct
    } else {
        choice
            .brain
            .parse()
            .map_err(|e: alwaysbot_core::config::ConfigError| e.to_string())?
    };
    if kind == BrainKind::Direct {
        next.brain.server.on = own_server;
        next.brain.agent.on = false;
    }
    match kind {
        BrainKind::Direct if own_server => {
            let model = choice.model.trim();
            if model.is_empty() {
                return Err("pick a model on your server first".to_string());
            }
            let server = &mut next.brain.server;
            let base_url = alwaysbot_core::endpoints::server_base_url(&choice.base_url)
                .map_err(|e| e.to_string())?;
            if base_url != server.base_url {
                // Where it runs and its key belonged to the old address.
                server.reach = None;
                server.api_key_env.clear();
            }
            server.base_url = base_url;
            server.model = model.to_string();
        }
        BrainKind::Direct => {
            let picked = direct_config(
                &choice.service,
                &choice.base_url,
                &choice.model,
                &choice.key_env,
            )?;
            if picked.model.is_empty() {
                return Err("pick a model first".to_string());
            }
            if !picked.api_key_env.is_empty()
                && alwaysbot_core::keys::lookup(&picked.api_key_env).is_none()
            {
                return Err("check the key first".to_string());
            }
            let direct = &mut next.brain.direct;
            let was_cloud = CloudProvider::by_url(&direct.base_url).is_some();
            let to_cloud = !choice.service.is_empty();
            if was_cloud || to_cloud {
                // The usual warmth on this computer, the service's own there.
                direct.temperature = picked.temperature;
            }
            if was_cloud || direct.base_url != picked.base_url || !picked.api_key_env.is_empty() {
                // A key belongs to one server.
                direct.api_key_env = picked.api_key_env;
            }
            direct.base_url = picked.base_url;
            direct.model = picked.model;
            direct.reach = None;
        }
        BrainKind::Symbiont if !alwaysbot_core::symbiont_setup::supported() => {
            return Err(alwaysbot_core::symbiont_setup::UNAVAILABLE.to_string());
        }
        BrainKind::Symbiont if !symbiont_project => {
            return Err(alwaysbot_core::symbiont_setup::Readiness::here()
                .no_project("Symbiont answers through its project"));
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
            service: String::new(),
            base_url: "http://127.0.0.1:11434/v1".to_string(),
            model: model.to_string(),
            key_env: String::new(),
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
    fn a_name_longer_than_the_limit_is_refused() {
        let mut config = Config::default();
        let mut choice = local("gemma4:e4b");
        choice.name = "n".repeat(33);
        let error = apply(&mut config, &choice, day()).unwrap_err();
        assert!(error.contains("at most 32 characters"), "{error}");
        assert_eq!(config, Config::default());
        choice.name = "n".repeat(32);
        apply(&mut config, &choice, day()).unwrap();
        assert_eq!(config.bot.name, choice.name);
    }

    #[test]
    fn the_users_own_server_can_be_picked_and_left_again() {
        let mut config = Config::default();
        let choice = SetupChoice {
            brain: "my-server".to_string(),
            base_url: "192.168.1.20".to_string(),
            ..local("qwen3:32b")
        };
        apply(&mut config, &choice, day()).unwrap();
        assert_eq!(config.brain.kind, BrainKind::Direct);
        assert!(config.brain.server.on);
        assert_eq!(config.brain.server.base_url, "http://192.168.1.20:11434/v1");
        assert_eq!(config.brain.server.model, "qwen3:32b");
        // The model on this computer stays as the stand-in.
        assert_eq!(config.brain.direct, Config::default().brain.direct);

        let before = config.clone();
        let nothing = SetupChoice {
            model: String::new(),
            ..choice
        };
        assert!(apply(&mut config, &nothing, day()).is_err());
        assert_eq!(config, before);

        // Back to this computer: the server is off, its address is kept.
        apply(&mut config, &local("gemma4:e4b"), day()).unwrap();
        assert!(!config.brain.server.on);
        assert_eq!(config.brain.server.model, "qwen3:32b");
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
    fn symbiont_can_be_picked_once_its_project_is_there() {
        let mut config = Config::default();
        let choice = SetupChoice {
            brain: "symbiont".to_string(),
            ..SetupChoice::default()
        };
        if alwaysbot_core::symbiont_setup::supported() {
            apply_to(&mut config, &choice, day(), true).unwrap();
            assert_eq!(config.brain.kind, BrainKind::Symbiont);
        } else {
            assert!(apply_to(&mut config, &choice, day(), true).is_err());
        }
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
    fn a_cloud_service_gets_its_address_key_name_and_own_default_warmth() {
        let config = direct_config("anthropic", "ignored", " claude-opus-5-5 ", "").unwrap();
        assert_eq!(config.base_url, "https://api.anthropic.com/v1");
        assert_eq!(config.api_key_env, "ANTHROPIC_API_KEY");
        assert_eq!(config.model, "claude-opus-5-5");
        assert_eq!(config.temperature, 1.0);
        assert!(direct_config("nobody", "", "m", "").is_err());
        let local = direct_config("", "http://127.0.0.1:11434/v1", "m", "").unwrap();
        assert!(local.api_key_env.is_empty());
    }

    #[test]
    fn back_on_this_computer_the_key_name_is_dropped() {
        let mut config = Config::default();
        config.brain.direct.base_url = "https://openrouter.ai/api/v1".to_string();
        config.brain.direct.api_key_env = "OPENROUTER_API_KEY".to_string();
        config.brain.direct.temperature = 1.0;
        apply(&mut config, &local("gemma4:e4b"), day()).unwrap();
        assert!(config.brain.direct.api_key_env.is_empty());
        assert_eq!(
            config.brain.direct.temperature,
            DirectConfig::default().temperature
        );
        assert_eq!(config.brain.direct.base_url, "http://127.0.0.1:11434/v1");
    }

    #[test]
    fn unsloth_keeps_its_token_name_only_on_this_computer() {
        let here = "http://127.0.0.1:8888/v1";
        let taken = |url, env| direct_config("", url, "m", env).unwrap().api_key_env;
        assert_eq!(taken(here, "UNSLOTH_API_KEY"), "UNSLOTH_API_KEY");
        assert_eq!(taken(here, "OPENAI_API_KEY"), "");
        assert_eq!(taken("http://example.com/v1", "UNSLOTH_API_KEY"), "");
        // Moving on to another server leaves the token behind.
        let mut config = Config::default();
        config.brain.direct.base_url = here.to_string();
        config.brain.direct.api_key_env = "UNSLOTH_API_KEY".to_string();
        config.brain.direct.temperature = 0.3;
        apply(&mut config, &local("gemma4:e4b"), day()).unwrap();
        assert_eq!(config.brain.direct.api_key_env, "");
        assert_eq!(config.brain.direct.temperature, 0.3);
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
