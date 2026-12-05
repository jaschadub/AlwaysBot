//! Where AlwaysBot keeps its files.

use std::path::PathBuf;

use anyhow::{Context, Result};
use directories::ProjectDirs;

/// All of AlwaysBot's files live in one folder: `$ALWAYSBOT_HOME` when set,
/// otherwise the platform's configuration folder (`~/.config/alwaysbot`).
#[derive(Debug, Clone)]
pub struct Paths {
    pub home: PathBuf,
}

impl Paths {
    pub fn discover() -> Result<Self> {
        if let Some(home) = std::env::var_os("ALWAYSBOT_HOME").filter(|h| !h.is_empty()) {
            return Ok(Self { home: home.into() });
        }
        let dirs = ProjectDirs::from("", "", "alwaysbot")
            .context("could not find a home folder; set ALWAYSBOT_HOME")?;
        Ok(Self {
            home: dirs.config_dir().to_path_buf(),
        })
    }

    pub fn config(&self) -> PathBuf {
        self.home.join("config.toml")
    }

    pub fn memory(&self) -> PathBuf {
        self.home.join("memory.db")
    }

    pub fn dnd(&self) -> PathBuf {
        self.home.join("dnd.json")
    }

    /// The Symbiont project that holds the bot's agent, tools and policies.
    pub fn symbiont(&self) -> PathBuf {
        self.home.join("symbiont")
    }
}
