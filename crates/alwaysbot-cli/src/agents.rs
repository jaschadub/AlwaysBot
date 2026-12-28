//! `alwaysbot agents`: which coding agents the canvas's agents sheet
//! watches through their hooks.

use std::io::Read;

use alwaysbot_core::agent_hooks::{self, Tool};
use alwaysbot_core::autostart;
use alwaysbot_core::paths::{tilde, Paths};
use anyhow::{Context, Result};
use clap::{Subcommand, ValueEnum};
use serde_json::Value;

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum Which {
    Codex,
    Antigravity,
}

impl From<Which> for Tool {
    fn from(which: Which) -> Self {
        match which {
            Which::Codex => Tool::Codex,
            Which::Antigravity => Tool::Antigravity,
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum Action {
    /// Say which coding agents are watched
    List,
    /// Watch an agent's sessions: adds AlwaysBot's command to its hooks file
    Watch { tool: Which },
    /// Stop watching: takes the command out again
    Unwatch { tool: Which },
    /// Take in one event; the agents' hooks run this
    #[command(hide = true)]
    Heard { tool: Which },
}

pub fn run(paths: &Paths, action: Action) -> Result<()> {
    match action {
        Action::List => {
            println!("Claude Code  watched (needs nothing turned on)");
            for tool in Tool::ALL {
                let state = match (agent_hooks::is_on(tool), tool.is_here()) {
                    (true, _) => format!("watched, through {}", tilde(&tool.file())),
                    (false, true) => {
                        format!("not watched; `alwaysbot agents watch {}`", tool.id())
                    }
                    (false, false) => "not found here".to_string(),
                };
                println!("{:<11}  {state}", tool.name());
            }
        }
        Action::Watch { tool } => {
            let tool = Tool::from(tool);
            let exe = std::env::current_exe().context("cannot tell where alwaysbot is")?;
            let program = autostart::program_for(&exe);
            // An app started from a menu may not have the terminal's PATH.
            let program = program
                .to_str()
                .filter(|_| program.is_relative())
                .and_then(autostart::on_path)
                .unwrap_or(program);
            let command = agent_hooks::command(tool, &program);
            let file = tool.file();
            let changed =
                agent_hooks::switch(&file, tool, Some(&command)).map_err(anyhow::Error::msg)?;
            let file = tilde(&file);
            if changed {
                println!("Added AlwaysBot's command to {file}. Your own hooks are as they were.");
            } else {
                println!("{} is watched already, through {file}.", tool.name());
            }
            match tool {
                Tool::Codex => println!(
                    "Next: start Codex and trust the new hooks when it asks (or type /hooks). \
                     Until then it does not run them."
                ),
                Tool::Antigravity => println!("Sessions show up after their next message."),
            }
            println!("To stop: alwaysbot agents unwatch {}", tool.id());
        }
        Action::Unwatch { tool } => {
            let tool = Tool::from(tool);
            let file = tool.file();
            let changed = agent_hooks::switch(&file, tool, None).map_err(anyhow::Error::msg)?;
            agent_hooks::forget(&paths.home, tool);
            if changed {
                println!("Took AlwaysBot's command out of {}.", tilde(&file));
            } else {
                println!("{} was not watched.", tool.name());
            }
        }
        Action::Heard { tool } => heard(paths, tool),
    }
    Ok(())
}

/// Takes in the event on standard input. Nothing that goes wrong here may
/// reach the agent's session.
pub fn heard(paths: &Paths, tool: Which) {
    let tool = Tool::from(tool);
    let mut bytes = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut bytes);
    let event: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    if std::env::var_os(alwaysbot_core::agent_calls::OWN).is_none() {
        let now = chrono::Local::now().timestamp();
        let _ = agent_hooks::hear(&paths.home, tool, &event, now);
    }
    print!("{}", tool.reply(&event));
}
