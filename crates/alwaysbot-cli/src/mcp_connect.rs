//! `alwaysbot mcp connect` and `disconnect`: adds AlwaysBot to a coding
//! agent as an MCP server, through the agent's own command, and lets
//! agents call. `alwaysbot mcp calls` only flips the setting.

use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};
use serde_json::json;

use alwaysbot_core::paths::Paths;
use alwaysbot_core::Config;

/// The name AlwaysBot goes by in the agent's list of servers.
const NAME: &str = "alwaysbot";

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Agent {
    ClaudeCode,
    Codex,
    /// Print what to add to any other agent's settings
    Other,
}

impl Agent {
    fn name(self) -> &'static str {
        match self {
            Agent::ClaudeCode => "Claude Code",
            Agent::Codex => "Codex",
            Agent::Other => "another agent",
        }
    }

    fn program(self) -> &'static str {
        match self {
            Agent::ClaudeCode => "claude",
            Agent::Codex => "codex",
            Agent::Other => "",
        }
    }
}

/// The arguments that add AlwaysBot to `agent`, for every folder. `home` is
/// AlwaysBot's folder when it is not the usual one.
fn add_args(agent: Agent, alwaysbot: &str, home: Option<&str>) -> Vec<String> {
    let mut args = vec!["mcp", "add"];
    if agent == Agent::ClaudeCode {
        args.extend(["--scope", "user"]);
    }
    args.push(NAME);
    let mut args: Vec<String> = args.into_iter().map(str::to_string).collect();
    if let Some(home) = home {
        args.push("--env".into());
        args.push(format!("ALWAYSBOT_HOME={home}"));
    }
    args.extend(["--", alwaysbot, "mcp", "serve"].map(str::to_string));
    args
}

fn remove_args(agent: Agent) -> Vec<&'static str> {
    match agent {
        Agent::ClaudeCode => vec!["mcp", "remove", "--scope", "user", NAME],
        _ => vec!["mcp", "remove", NAME],
    }
}

/// The settings most other agents take.
fn snippet(alwaysbot: &str, home: Option<&str>) -> String {
    let mut server = json!({"command": alwaysbot, "args": ["mcp", "serve"]});
    if let Some(home) = home {
        server["env"] = json!({"ALWAYSBOT_HOME": home});
    }
    serde_json::to_string_pretty(&json!({"mcpServers": {NAME: server}})).unwrap_or_default()
}

/// Turns calls from coding agents on or off. Returns whether that changed
/// anything.
pub fn allow(paths: &Paths, on: bool) -> Result<bool> {
    let mut config = Config::load(&paths.config())?;
    if config.agent_calls.enabled == on {
        return Ok(false);
    }
    config.agent_calls.enabled = on;
    config.save(&paths.config())?;
    Ok(true)
}

pub fn calls(paths: &Paths, on: bool) -> Result<()> {
    allow(paths, on)?;
    println!(
        "{}",
        if on {
            "Coding agents may show cards, say lines and ask you things through AlwaysBot. \
             Connect one with `alwaysbot mcp connect claude-code` (or codex, other)."
        } else {
            "Calls from coding agents are turned down from now on."
        }
    );
    Ok(())
}

fn this_program() -> Result<String> {
    let program = std::env::current_exe().context("could not find the alwaysbot program")?;
    if std::env::var_os("APPIMAGE").is_some() || program.starts_with("/tmp/.mount_") {
        bail!(
            "this alwaysbot runs from inside an AppImage, which an agent cannot start later. \
             Use an installed one (the .deb, .rpm or Arch package)"
        );
    }
    Ok(program.to_string_lossy().into_owned())
}

fn program_of(agent: Agent) -> Result<std::path::PathBuf> {
    alwaysbot_core::program::find(agent.program()).with_context(|| {
        format!(
            "{} is not installed here (no `{}` on the PATH); nothing was changed",
            agent.name(),
            agent.program()
        )
    })
}

/// Runs the agent's own command; its last words when it fails.
fn run(program: &Path, args: &[String]) -> Result<(), String> {
    let done = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if done.status.success() {
        return Ok(());
    }
    let said = [&done.stderr, &done.stdout]
        .map(|out| String::from_utf8_lossy(out).trim().to_string())
        .into_iter()
        .find(|text| !text.is_empty())
        .unwrap_or_else(|| done.status.to_string());
    Err(alwaysbot_core::text::clean_controls(&said).into_owned())
}

pub fn connect(paths: &Paths, agent: Agent) -> Result<()> {
    let alwaysbot = this_program()?;
    let home = std::env::var("ALWAYSBOT_HOME")
        .ok()
        .filter(|h| !h.is_empty());
    let home = home.as_deref();
    if agent == Agent::Other {
        allow(paths, true)?;
        println!(
            "Coding agents may call AlwaysBot now. Add this to the agent's MCP settings:\n\n{}",
            snippet(&alwaysbot, home)
        );
        return Ok(());
    }
    let program = program_of(agent)?;
    // An entry from before may point at another place.
    let remove: Vec<String> = remove_args(agent).iter().map(|a| a.to_string()).collect();
    let _ = run(&program, &remove);
    run(&program, &add_args(agent, &alwaysbot, home))
        .map_err(|e| anyhow::anyhow!("{} did not take it: {e}", agent.name()))?;
    allow(paths, true)?;
    println!(
        "{} can call AlwaysBot now, from its next session on. The desktop app has to run. Try \
         asking it: \"ask me through alwaysbot which color I like\".",
        agent.name()
    );
    Ok(())
}

pub fn disconnect(agent: Agent) -> Result<()> {
    if agent == Agent::Other {
        bail!("take \"{NAME}\" out of that agent's MCP settings yourself");
    }
    let program = program_of(agent)?;
    let remove: Vec<String> = remove_args(agent).iter().map(|a| a.to_string()).collect();
    run(&program, &remove)
        .map_err(|e| anyhow::anyhow!("{} did not remove it: {e}", agent.name()))?;
    println!(
        "{} does not know AlwaysBot any more. `alwaysbot mcp calls off` turns every agent down.",
        agent.name()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_agent_is_given_the_command_after_two_dashes() {
        assert_eq!(
            add_args(Agent::ClaudeCode, "/usr/bin/alwaysbot", None).join(" "),
            "mcp add --scope user alwaysbot -- /usr/bin/alwaysbot mcp serve"
        );
        assert_eq!(
            add_args(Agent::Codex, "/usr/bin/alwaysbot", Some("/tmp/a b")),
            [
                "mcp",
                "add",
                "alwaysbot",
                "--env",
                "ALWAYSBOT_HOME=/tmp/a b",
                "--",
                "/usr/bin/alwaysbot",
                "mcp",
                "serve"
            ]
        );
        let text = snippet("C:\\bots\\alwaysbot.exe", None);
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            value["mcpServers"]["alwaysbot"]["command"],
            "C:\\bots\\alwaysbot.exe"
        );
    }

    #[test]
    fn the_setting_is_kept_and_everything_else_too() {
        let folder = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: folder.path().to_path_buf(),
        };
        let mut config = Config::default();
        config.bot.name = "Pixel".into();
        config.save(&paths.config()).unwrap();
        assert!(allow(&paths, true).unwrap());
        assert!(!allow(&paths, true).unwrap());
        let config = Config::load(&paths.config()).unwrap();
        assert!(config.agent_calls.enabled);
        assert_eq!(config.bot.name, "Pixel");
        assert!(allow(&paths, false).unwrap());
    }
}
