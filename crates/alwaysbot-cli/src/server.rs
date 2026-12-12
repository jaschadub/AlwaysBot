//! `alwaysbot server`: answering with a model on the user's own server, such
//! as a computer with a big graphics card at home, and `brain set` for a
//! personal agent.

use alwaysbot_brain::myserver::{self, ServerCheck};
use alwaysbot_core::config::{BrainKind, Config};
use alwaysbot_core::endpoints::{self, AgentPreset, DirectTarget, SERVER_AWAY};
use alwaysbot_core::reach::Reach;
use anyhow::{bail, Result};

use crate::paths::Paths;

/// What goes to the server with each message, and what never does.
pub const WHAT_GOES: &str = "With each message the server gets the bot's character, what it \
     remembers about you (saved facts and journal lines), the recent conversation and the note \
     excerpts that match, as a model on this computer would. The microphone, speech \
     recognition, the memory database and the notes index stay on this computer.";

/// What a personal agent may do, for `brain set`, `brain show` and `doctor`.
pub fn agent_warning(preset: AgentPreset, send_memory: bool) -> String {
    let sent = if send_memory {
        "everything a model on this computer would get, including what the bot remembers \
         and matching notes (brain.agent.send_memory is on)"
    } else {
        "the bot's character, the conversation so far and your message; not what the bot \
         remembers or your notes"
    };
    format!(
        "{agent} acts with its own tools and permissions, outside Symbiont: AlwaysBot's \
         policy and asking first do not apply. It may send your words to a cloud model or \
         a web service, so its answers are labeled cloud. It gets {sent}.",
        agent = preset.title()
    )
}

/// The size of a model for people, when known.
fn size(bytes: Option<u64>) -> String {
    match bytes {
        Some(bytes) => format!(" ({:.1} GB)", bytes as f64 / 1e9),
        None => String::new(),
    }
}

fn print_check(check: &ServerCheck) {
    println!(
        "{} answers at {} ({}).",
        check.api.label(),
        check.base_url,
        check.reach.label()
    );
    if check.models.is_empty() {
        println!("It has no chat model yet.");
        return;
    }
    println!("Its models:");
    for model in &check.models {
        println!("  {}{}", model.name, size(model.size));
    }
}

/// Settings for `server use`.
pub struct UseServer {
    pub address: Option<String>,
    pub model: Option<String>,
    pub key_env: Option<String>,
    pub reach: Option<Reach>,
}

/// Tests the server, picks a model, finds the model on this computer that
/// stands in, and saves it all.
pub async fn use_server(paths: &Paths, mut config: Config, options: UseServer) -> Result<()> {
    let saved = &config.brain.server;
    let base_url = match options.address.as_deref() {
        Some(address) => endpoints::server_base_url(address)?,
        None if !saved.base_url.is_empty() => saved.base_url.clone(),
        None => bail!("which server? Run `alwaysbot server use <address>`, such as 192.168.1.20"),
    };
    let key_env = options
        .key_env
        .unwrap_or_else(|| saved.api_key_env.clone())
        .trim()
        .to_string();
    let check = myserver::check(&base_url, &key_env).await?;
    print_check(&check);
    let current = if saved.base_url == base_url {
        saved.model.clone()
    } else {
        String::new()
    };
    let Some(model) =
        endpoints::pick_server_model(&check.models, options.model.as_deref(), &current)?
    else {
        bail!("the server has no chat model; download one there first (for Ollama: `ollama pull qwen3.8:27b`)");
    };

    let reach = options
        .reach
        .or(saved.reach.filter(|_| saved.base_url == base_url));
    let server = &mut config.brain.server;
    server.on = true;
    server.base_url = base_url;
    server.model = model.clone();
    server.api_key_env = key_env;
    server.reach = reach;
    config.brain.agent.on = false;
    config.brain.kind = BrainKind::Direct;
    if config.brain.fallback == Some(BrainKind::Direct) {
        config.brain.fallback = None;
    }
    let standby = myserver::standby(&config.brain.direct).await;
    if let Some(standby) = &standby {
        config.brain.direct.model = standby.clone();
    }
    config.save(&paths.config())?;

    let reach = config.brain.server.reach();
    println!(
        "Answering with {model} on your server, labeled \"{}\".",
        reach.label()
    );
    if reach == Reach::Cloud {
        println!(
            "That address could be anywhere, so answers are labeled cloud. If it is your own \
             machine, add --reach my-server."
        );
    }
    println!("{}", away_line(standby.as_deref()));
    println!("{WHAT_GOES}");
    if options.model.is_none() && check.models.len() > 1 {
        println!("Pick another with `alwaysbot server use --model <name>`.");
    }
    Ok(())
}

/// What happens while the user's own server is away, given the model on this
/// computer that stands in. `server use` and `brain show` both say this.
pub fn away_line(standby: Option<&str>) -> String {
    match standby {
        Some(standby) => format!(
            "When the server is away the chat says \"{SERVER_AWAY}\" and {standby} on this \
             computer answers."
        ),
        None => "No model on this computer can stand in, so when the server is away the bot \
                 says it cannot answer. `alwaysbot init` finds or downloads a small one."
            .to_string(),
    }
}

/// Asks the saved server, or the one at `address`, for its models without
/// changing anything.
pub async fn test_server(config: &Config, address: Option<&str>) -> Result<()> {
    let server = &config.brain.server;
    let base_url = match address {
        Some(address) => endpoints::server_base_url(address)?,
        None if !server.base_url.is_empty() => server.base_url.clone(),
        None => bail!("no server yet; run `alwaysbot server use <address>`"),
    };
    let check = myserver::check(&base_url, &server.api_key_env).await?;
    print_check(&check);
    if base_url == server.base_url {
        let has = check
            .models
            .iter()
            .any(|m| endpoints::same_model(&m.name, &server.model));
        if !has {
            bail!(
                "the saved model {} is not on the server; pick one with `alwaysbot server use --model <name>`",
                server.model
            );
        }
        let state = if config.brain.direct_target() == DirectTarget::MyServer {
            "in use"
        } else {
            "saved but off; `alwaysbot server use` turns it on"
        };
        println!("{} is ready ({state}).", server.model);
    }
    Ok(())
}

/// Goes back to the model on this computer and keeps the server's address.
pub fn server_off(paths: &Paths, mut config: Config) -> Result<()> {
    config.brain.server.on = false;
    config.save(&paths.config())?;
    println!(
        "Answers come from {} at {} again. `alwaysbot server use` turns your server back on.",
        config.brain.direct.model, config.brain.direct.base_url
    );
    Ok(())
}

/// Whether the agent's key can be found, without showing it.
pub fn agent_key_found(config: &Config) -> bool {
    let name = config.brain.agent.api_key_env.trim();
    !name.is_empty()
        && (alwaysbot_core::symbiont_env::lookup(name, name).is_some()
            || std::env::var(name).is_ok_and(|key| !key.is_empty()))
}

/// Settings for `brain set openclaw|hermes`.
pub struct SetAgent {
    pub preset: AgentPreset,
    /// OpenClaw's agent id, or a whole model name.
    pub agent: Option<String>,
    pub url: Option<String>,
    pub key_env: Option<String>,
}

/// Makes a personal agent the brain. Its key stays in the environment or
/// the Symbiont project's `.env`; only the variable's name is saved.
pub fn set_agent(config: &mut Config, options: SetAgent) -> Result<()> {
    let agent = &mut config.brain.agent;
    agent.choose(options.preset);
    if let Some(name) = options.agent {
        let model = options.preset.model_for(&name);
        alwaysbot_core::config::validate_model(&model)?;
        agent.model = model;
    }
    if let Some(url) = options.url {
        let url = url.trim().trim_end_matches('/');
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            bail!(
                "the agent's address must start with http:// or https://, such as {}",
                options.preset.base_url()
            );
        }
        agent.base_url = url.to_string();
    }
    if let Some(key_env) = options.key_env {
        agent.api_key_env = key_env.trim().to_string();
    }
    config.brain.kind = BrainKind::Direct;
    if config.brain.fallback == Some(BrainKind::Direct) {
        config.brain.fallback = None;
    }
    config.validate()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setting_an_agent_keeps_the_key_out_of_the_file() {
        let mut config = Config::default();
        set_agent(
            &mut config,
            SetAgent {
                preset: AgentPreset::Openclaw,
                agent: Some("main".to_string()),
                url: None,
                key_env: None,
            },
        )
        .unwrap();
        let agent = &config.brain.agent;
        assert!(agent.on);
        assert_eq!(agent.model, "openclaw/main");
        assert_eq!(agent.base_url, "http://127.0.0.1:18789/v1");
        assert_eq!(agent.api_key_env, "OPENCLAW_GATEWAY_TOKEN");
        assert_eq!(config.brain.kind, BrainKind::Direct);
        assert_eq!(config.brain.reach(BrainKind::Direct), Reach::Cloud);

        set_agent(
            &mut config,
            SetAgent {
                preset: AgentPreset::Hermes,
                agent: None,
                url: Some("http://127.0.0.1:9000/v1/".to_string()),
                key_env: Some("MY_HERMES_KEY".to_string()),
            },
        )
        .unwrap();
        let agent = &config.brain.agent;
        assert_eq!(agent.model, "hermes-agent");
        assert_eq!(agent.base_url, "http://127.0.0.1:9000/v1");
        assert_eq!(agent.api_key_env, "MY_HERMES_KEY");

        let bad = set_agent(
            &mut config,
            SetAgent {
                preset: AgentPreset::Hermes,
                agent: Some("--rm".to_string()),
                url: None,
                key_env: None,
            },
        );
        assert!(bad.is_err());
    }

    #[test]
    fn the_warning_says_what_is_sent_and_who_decides() {
        let off = agent_warning(AgentPreset::Hermes, false);
        assert!(off.contains("Hermes Agent acts with its own tools and permissions"));
        assert!(off.contains("labeled cloud"));
        assert!(off.contains("not what the bot remembers"));
        let on = agent_warning(AgentPreset::Openclaw, true);
        assert!(on.contains("send_memory is on"));
    }
}
