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

    /// The one-time hints already shown, one name per line, so each is
    /// shown once and never again.
    pub fn hints_shown(&self) -> PathBuf {
        self.home.join("hints-shown")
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

    /// The Piper voice for the second language, when one is set: a path,
    /// or a file name in the `models` folder.
    pub fn second_voice_model(&self, config: &Config) -> Option<PathBuf> {
        let voice = config.voice.second_voice.as_ref()?;
        if voice.as_os_str().is_empty() {
            return None;
        }
        Some(if voice.is_absolute() {
            voice.clone()
        } else {
            self.home.join("models").join(voice)
        })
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

    /// The activity log: what the bot did on the user's behalf
    /// (see [`crate::activity`]).
    pub fn activity(&self) -> PathBuf {
        self.home.join(crate::activity::FILE)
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

/// `path` with a leading `~` replaced by the home folder.
pub fn expand_home(path: &str) -> PathBuf {
    let path = path.trim();
    let home = crate::agent_access::home_folder();
    match (path.strip_prefix('~'), home) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
            home.join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(path),
    }
}

/// `path` with the home folder shown as `~`, for messages.
pub fn tilde(path: &std::path::Path) -> String {
    match crate::agent_access::home_folder()
        .and_then(|home| path.strip_prefix(&home).ok().map(|rest| rest.to_path_buf()))
    {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}
