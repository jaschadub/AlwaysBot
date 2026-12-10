//! Where AlwaysBot keeps its files.

use std::path::PathBuf;

use directories::ProjectDirs;

use crate::Config;

/// All of AlwaysBot's files live in one folder: `$ALWAYSBOT_HOME` when set,
/// otherwise the platform's configuration folder (`~/.config/alwaysbot`).
#[derive(Debug, Clone)]
pub struct Paths {
    pub home: PathBuf,
}

/// No folder for the bot's files could be worked out.
#[derive(Debug, thiserror::Error)]
#[error("could not find a home folder; set ALWAYSBOT_HOME")]
pub struct NoHome;

impl Paths {
    pub fn discover() -> Result<Self, NoHome> {
        if let Some(home) = std::env::var_os("ALWAYSBOT_HOME").filter(|h| !h.is_empty()) {
            return Ok(Self { home: home.into() });
        }
        let dirs = ProjectDirs::from("", "", "alwaysbot").ok_or(NoHome)?;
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

    /// Whether the user muted the microphone, kept across restarts.
    pub fn mic(&self) -> PathBuf {
        self.home.join("mic.json")
    }

    /// The wake word built by `alwaysbot wake train`.
    pub fn wake_model(&self, config: &Config) -> PathBuf {
        config
            .voice
            .wake_model
            .clone()
            .unwrap_or_else(|| self.home.join("wake.rpw"))
    }

    /// The Whisper speech recognition model.
    pub fn stt_model(&self, config: &Config) -> PathBuf {
        config
            .voice
            .stt_model
            .clone()
            .unwrap_or_else(|| self.home.join("models").join("ggml-base.en.bin"))
    }

    /// The Piper voice.
    pub fn voice_model(&self, config: &Config) -> PathBuf {
        config
            .voice
            .voice_model
            .clone()
            .unwrap_or_else(|| self.home.join("models").join("voice.onnx"))
    }

    /// Tools the user said "always" or "never" to, so they are not asked
    /// about again.
    pub fn standing_answers(&self) -> PathBuf {
        self.home.join("standing-answers.json")
    }

    /// Reminders that wait to be handed over.
    pub fn reminders(&self) -> PathBuf {
        self.home.join("reminders.json")
    }

    /// The search index of the connected note vaults. It holds copies of
    /// the notes' text and is rebuilt from them whenever it is missing.
    pub fn notes_index(&self) -> PathBuf {
        self.home.join("notes-index.db")
    }

    /// The Symbiont project that holds the bot's agent, tools and policies.
    pub fn symbiont(&self) -> PathBuf {
        self.home.join("symbiont")
    }
}
