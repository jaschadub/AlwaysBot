//! User configuration, stored as TOML.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::dnd::QuietHours;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("could not read {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("could not write {path}: {source}")]
    Write {
        path: String,
        source: std::io::Error,
    },
    #[error("{path} is not valid configuration: {source}")]
    Parse {
        path: String,
        source: toml::de::Error,
    },
    #[error("configuration could not be serialised: {0}")]
    Serialise(#[from] toml::ser::Error),
    #[error("invalid configuration: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub bot: BotConfig,
    pub brain: BrainConfig,
    pub dnd: DndConfig,
    pub memory: MemoryConfig,
}

/// Who the bot is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BotConfig {
    /// The name the user gave their bot. Also the default wake phrase.
    pub name: String,
    /// Free-form description of how the bot should behave.
    pub personality: String,
    /// What the user says to wake the bot. Defaults to "hey <name>".
    pub wake_phrase: Option<String>,
    /// Keep listening after a reply so the user can continue hands-free.
    pub follow_up: bool,
}

impl Default for BotConfig {
    fn default() -> Self {
        Self {
            name: "Buddy".to_string(),
            personality: "You are curious, warm and a little playful. Keep answers short: \
                          one to three sentences, unless the user asks for more detail."
                .to_string(),
            wake_phrase: None,
            follow_up: true,
        }
    }
}

impl BotConfig {
    pub fn wake_phrase(&self) -> String {
        self.wake_phrase
            .clone()
            .unwrap_or_else(|| format!("hey {}", self.name.to_lowercase()))
    }
}

/// Which brain answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BrainKind {
    /// An agent in a local Symbiont runtime. Tools and permissions apply.
    Symbiont,
    /// An OpenAI-compatible endpoint called directly (Ollama, LM Studio, a
    /// cloud API). No tools.
    Direct,
    /// The Claude Code command line.
    ClaudeCode,
    /// The Codex command line.
    Codex,
    /// The Cursor agent command line.
    Cursor,
}

impl BrainKind {
    pub const ALL: [BrainKind; 5] = [
        BrainKind::Symbiont,
        BrainKind::Direct,
        BrainKind::ClaudeCode,
        BrainKind::Codex,
        BrainKind::Cursor,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            BrainKind::Symbiont => "symbiont",
            BrainKind::Direct => "direct",
            BrainKind::ClaudeCode => "claude-code",
            BrainKind::Codex => "codex",
            BrainKind::Cursor => "cursor",
        }
    }
}

impl std::str::FromStr for BrainKind {
    type Err = ConfigError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        BrainKind::ALL
            .into_iter()
            .find(|k| k.as_str() == s)
            .ok_or_else(|| {
                let known: Vec<_> = BrainKind::ALL.iter().map(|k| k.as_str()).collect();
                ConfigError::Invalid(format!(
                    "unknown brain '{s}', expected one of: {}",
                    known.join(", ")
                ))
            })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BrainConfig {
    /// The brain used for every reply.
    pub kind: BrainKind,
    /// Used when the main brain cannot be reached. Off unless set.
    pub fallback: Option<BrainKind>,
    /// Seconds to wait for a reply before giving up.
    pub timeout_seconds: u64,
    pub symbiont: SymbiontConfig,
    pub direct: DirectConfig,
    pub claude_code: CliAgentConfig,
    pub codex: CliAgentConfig,
    pub cursor: CliAgentConfig,
}

impl Default for BrainConfig {
    fn default() -> Self {
        Self {
            kind: BrainKind::Symbiont,
            fallback: None,
            timeout_seconds: 120,
            symbiont: SymbiontConfig::default(),
            direct: DirectConfig::default(),
            claude_code: CliAgentConfig::claude_code(),
            codex: CliAgentConfig::codex(),
            cursor: CliAgentConfig::cursor(),
        }
    }
}

impl BrainConfig {
    pub fn cli_agent(&self, kind: BrainKind) -> Option<&CliAgentConfig> {
        match kind {
            BrainKind::ClaudeCode => Some(&self.claude_code),
            BrainKind::Codex => Some(&self.codex),
            BrainKind::Cursor => Some(&self.cursor),
            BrainKind::Symbiont | BrainKind::Direct => None,
        }
    }
}

/// How to reach the bot's agent in a local Symbiont runtime (`symbi up`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SymbiontConfig {
    /// Base URL of Symbiont's HTTP input server.
    pub url: String,
    /// Request path. `symbi up` serves a single agent at `/webhook` and
    /// several agents at `/webhook/<agent>`.
    pub path: String,
    /// Environment variable holding the bearer token that was passed to
    /// `symbi up --http.token`.
    pub token_env: String,
    /// Base URL of the runtime API, used for health checks.
    pub api_url: String,
}

impl Default for SymbiontConfig {
    fn default() -> Self {
        Self {
            url: "http://127.0.0.1:8081".to_string(),
            path: "/webhook".to_string(),
            token_env: "ALWAYSBOT_SYMBIONT_TOKEN".to_string(),
            api_url: "http://127.0.0.1:8080".to_string(),
        }
    }
}

/// An OpenAI-compatible chat completions endpoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DirectConfig {
    /// Base URL ending in `/v1`. The default is a local Ollama.
    pub base_url: String,
    pub model: String,
    /// Environment variable holding the API key. Leave empty for local models.
    pub api_key_env: String,
    pub temperature: f32,
}

impl Default for DirectConfig {
    fn default() -> Self {
        Self {
            base_url: "http://127.0.0.1:11434/v1".to_string(),
            model: "llama3.2:3b".to_string(),
            api_key_env: String::new(),
            temperature: 0.7,
        }
    }
}

/// A coding agent driven through its command line.
///
/// `command` is the program and its arguments. `{prompt}` is replaced by the
/// user's request and `{system}` by the bot's instructions. Without a
/// `{system}` placeholder the instructions are put in front of the prompt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CliAgentConfig {
    pub command: Vec<String>,
}

impl CliAgentConfig {
    fn from_args(args: &[&str]) -> Self {
        Self {
            command: args.iter().map(|a| (*a).to_string()).collect(),
        }
    }

    pub fn claude_code() -> Self {
        Self::from_args(&[
            "claude",
            "-p",
            "{prompt}",
            "--append-system-prompt",
            "{system}",
            "--output-format",
            "text",
        ])
    }

    pub fn codex() -> Self {
        Self::from_args(&["codex", "exec", "--skip-git-repo-check", "{prompt}"])
    }

    pub fn cursor() -> Self {
        Self::from_args(&["cursor-agent", "-p", "{prompt}", "--output-format", "text"])
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DndConfig {
    /// Daily periods in which do-not-disturb turns itself on.
    pub quiet_hours: Vec<QuietHours>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MemoryConfig {
    /// How many past exchanges are sent to the brain word for word.
    pub history_turns: usize,
    /// How many remembered facts are sent to the brain.
    pub max_facts: usize,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            history_turns: 8,
            max_facts: 50,
        }
    }
}

impl Config {
    /// Loads the configuration, or the defaults when the file does not exist.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => {
                return Err(ConfigError::Read {
                    path: path.display().to_string(),
                    source,
                })
            }
        };
        let config: Config = toml::from_str(&text).map_err(|source| ConfigError::Parse {
            path: path.display().to_string(),
            source,
        })?;
        config.validate()?;
        Ok(config)
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        self.validate()?;
        let text = toml::to_string_pretty(self)?;
        let write = |source| ConfigError::Write {
            path: path.display().to_string(),
            source,
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(write)?;
        }
        fs::write(path, text).map_err(write)
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        validate_name(&self.bot.name)?;
        if self.brain.fallback == Some(self.brain.kind) {
            return Err(ConfigError::Invalid(
                "the fallback brain must differ from the main brain".to_string(),
            ));
        }
        for kind in [BrainKind::ClaudeCode, BrainKind::Codex, BrainKind::Cursor] {
            let agent = self.brain.cli_agent(kind).expect("cli brain kind");
            if agent.command.is_empty() {
                return Err(ConfigError::Invalid(format!(
                    "the {} command is empty",
                    kind.as_str()
                )));
            }
        }
        for hours in &self.dnd.quiet_hours {
            hours.validate().map_err(ConfigError::Invalid)?;
        }
        Ok(())
    }
}

/// A bot name is spoken, shown and used as a wake phrase, so keep it short and
/// free of control characters.
pub fn validate_name(name: &str) -> Result<(), ConfigError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(ConfigError::Invalid("the bot needs a name".to_string()));
    }
    if trimmed != name {
        return Err(ConfigError::Invalid(
            "the bot's name must not start or end with spaces".to_string(),
        ));
    }
    if name.chars().count() > 32 {
        return Err(ConfigError::Invalid(
            "the bot's name can be at most 32 characters".to_string(),
        ));
    }
    if name
        .chars()
        .any(|c| c.is_control() || "[]{}\"\\".contains(c))
    {
        return Err(ConfigError::Invalid(
            "the bot's name must not contain brackets, quotes or control characters".to_string(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::load(&dir.path().join("config.toml")).unwrap();
        assert_eq!(config, Config::default());
        assert_eq!(config.bot.wake_phrase(), "hey buddy");
    }

    #[test]
    fn round_trips_through_toml() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("config.toml");
        let mut config = Config::default();
        config.bot.name = "Pixel".to_string();
        config.brain.kind = BrainKind::ClaudeCode;
        config.brain.fallback = Some(BrainKind::Direct);
        config.dnd.quiet_hours.push(QuietHours {
            start: "22:00".to_string(),
            end: "07:00".to_string(),
        });
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), config);
    }

    #[test]
    fn every_brain_choice_survives_saving() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        for kind in BrainKind::ALL {
            for fallback in BrainKind::ALL.into_iter().map(Some).chain([None]) {
                if fallback == Some(kind) {
                    continue;
                }
                let mut config = Config::default();
                config.brain.kind = kind;
                config.brain.fallback = fallback;
                config.save(&path).unwrap();
                assert_eq!(Config::load(&path).unwrap(), config);
            }
        }
    }

    #[test]
    fn partial_file_keeps_other_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "[bot]\nname = \"Nova\"\n\n[brain]\nkind = \"codex\"\n",
        )
        .unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.bot.name, "Nova");
        assert_eq!(config.brain.kind, BrainKind::Codex);
        assert_eq!(config.brain.direct, DirectConfig::default());
    }

    #[test]
    fn rejects_bad_values() {
        assert!(validate_name("").is_err());
        assert!(validate_name(" Pip").is_err());
        assert!(validate_name("Pip[1]").is_err());
        assert!(validate_name(&"x".repeat(33)).is_err());
        assert!(validate_name("Señor Bot 2").is_ok());

        let mut config = Config::default();
        config.brain.fallback = Some(config.brain.kind);
        assert!(config.validate().is_err());

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "[bot]\nnmae = \"typo\"\n").unwrap();
        assert!(matches!(
            Config::load(&path),
            Err(ConfigError::Parse { .. })
        ));
    }

    #[test]
    fn brain_kind_parses_from_text() {
        assert_eq!(
            "claude-code".parse::<BrainKind>().unwrap(),
            BrainKind::ClaudeCode
        );
        assert!("gpt".parse::<BrainKind>().is_err());
    }
}
