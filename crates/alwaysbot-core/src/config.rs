//! User configuration, stored as TOML.

use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::dnd::QuietHours;
use crate::endpoints::{AgentConfig, DirectTarget, ServerConfig};
use crate::look::ThemeChoice;
use crate::notes::Vault;
use crate::reach::Reach;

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
#[serde(default)]
pub struct Config {
    pub bot: BotConfig,
    pub brain: BrainConfig,
    pub dnd: DndConfig,
    pub memory: MemoryConfig,
    pub voice: VoiceConfig,
    /// Clipboard help (`clipboard.rs`).
    pub clipboard: crate::clipboard::ClipboardConfig,
    /// Screenshot questions (`screenshot.rs`).
    pub screenshot: crate::screenshot::ScreenshotConfig,
    /// Notification awareness (`notices.rs`).
    pub notifications: crate::notices::NotificationsConfig,
    /// Looking for a newer release. Left out of the file while default.
    #[serde(skip_serializing_if = "crate::update::UpdatesConfig::is_default")]
    pub updates: crate::update::UpdatesConfig,
    /// Which monitor and workspace the pet lives on. Left out of the file
    /// while default.
    #[serde(skip_serializing_if = "crate::placement::PetConfig::is_default")]
    pub pet: crate::placement::PetConfig,
    /// Looking things up on the web (`alwaysbot search`).
    pub search: crate::web::SearchConfig,
    /// Proton Drive (`alwaysbot drive`). Left out of the file while default.
    #[serde(skip_serializing_if = "crate::drive::DriveConfig::is_default")]
    pub drive: crate::drive::DriveConfig,
    /// The morning brief (`brief.rs`). Left out of the file while default.
    #[serde(skip_serializing_if = "crate::brief::BriefConfig::is_default")]
    pub brief: crate::brief::BriefConfig,
    /// Coding agents calling AlwaysBot (`agent_calls.rs`). Left out of the
    /// file while default.
    #[serde(skip_serializing_if = "crate::agent_calls::AgentCallsConfig::is_default")]
    pub agent_calls: crate::agent_calls::AgentCallsConfig,
    /// Pictures in answers (`pictures.rs`). Left out of the file while
    /// default.
    #[serde(skip_serializing_if = "crate::pictures::PicturesConfig::is_default")]
    pub pictures: crate::pictures::PicturesConfig,
}

/// Who the bot is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BotConfig {
    /// The name the user gave their bot. Also the default wake phrase.
    pub name: String,
    /// Free-form description of how the bot should behave.
    pub personality: String,
    /// What the user says to wake the bot. Defaults to "hey <name>".
    pub wake_phrase: Option<String>,
    /// Keep listening after a reply so the user can continue hands-free.
    pub follow_up: bool,
    /// The day the bot was set up. It celebrates the anniversary.
    pub born: Option<NaiveDate>,
    /// Answer a few playful requests on its own, such as "flip a coin".
    pub easter_eggs: bool,
    /// Where the user is, in their own words, such as "Lisbon, Portugal".
    /// The bot is told with every request, so "what's the weather" needs no
    /// place. Empty tells it nothing.
    pub location: String,
    /// Which measurement units the bot answers in: `auto` (from the country
    /// in `location`, else this computer's region and time zone), `metric`,
    /// `imperial` (US) or `uk`. Left out of the file while automatic; a
    /// choice from a newer build counts as automatic.
    #[serde(skip_serializing_if = "is_auto", deserialize_with = "any_units")]
    pub units: crate::units::UnitsChoice,
    /// How clock times are written: `auto` (from this computer's clock,
    /// region and time zone settings), `12h` or `24h`. Left out of the file
    /// while automatic; a choice from a newer build counts as automatic.
    #[serde(skip_serializing_if = "is_auto_clock", deserialize_with = "any_clock")]
    pub clock: crate::hours::ClockChoice,
    /// What the pet looks like when it roams the screen: the folder name of
    /// a character pack (see `alwaysbot character list`).
    pub character: String,
    /// How lively the pet is, from 1 (calm: mostly sits) to 5 (lively:
    /// roams, climbs and shows off tricks).
    pub pet_activity: u8,
    /// Little surprises from the pet on its own: a ta-da after a big drop,
    /// delight at a fast ride on a window, laps on an empty desktop, a
    /// trick now and then, a parachute when let go high up, dizziness when
    /// shaken, now and then a knock on the screen's glass. Walking,
    /// climbing and napping are always on.
    /// Left out of the file while on, so older builds can still read it.
    #[serde(skip_serializing_if = "is_on")]
    pub pet_surprises: bool,
    /// Big stunts that take the pet across the screen: swinging on a rope,
    /// being thrown into the side of the screen, planting a flag up windows that form steps, the cannon, the
    /// zip line, the balloon ride, the helicopter backpack and the binary
    /// shower. Left out of the file while on.
    #[serde(skip_serializing_if = "is_on")]
    pub pet_stunts: bool,
    /// Very rarely, another of the user's characters walks in, they wave,
    /// and it walks off again. Left out of the file while on.
    #[serde(skip_serializing_if = "is_on")]
    pub pet_visitors: bool,
    /// The pet appears in a puff of smoke when it starts and vanishes in
    /// one when the app quits, like a magician's act. Left out of the file
    /// while on.
    #[serde(skip_serializing_if = "is_on")]
    pub pet_puff: bool,
    /// The pet sweats, fans itself and walks slower while the processor,
    /// memory or swap stay busy, and sits down panting when they are close
    /// to full. Only totals from /proc are read, on this computer, and
    /// nothing is kept or sent. Left out of the file while on.
    #[serde(skip_serializing_if = "is_on")]
    pub pet_sweat: bool,
    /// While music plays, the pet dances now and then, mixed with what it
    /// usually does. Left out of the file while on.
    #[serde(skip_serializing_if = "is_on")]
    pub pet_music: bool,
    /// While a video plays, the pet settles down to watch: no stunts or
    /// tricks, more sitting. Over a full-screen window it keeps out of
    /// sight either way. Left out of the file while on.
    #[serde(skip_serializing_if = "is_on")]
    pub pet_video: bool,
    /// Touch commands in pet mode: stroking, poking, shaking to stop,
    /// flicking it away and tucking it into a corner (see
    /// [`crate::touch`]). Left out of the file while on.
    #[serde(skip_serializing_if = "is_on")]
    pub pet_gestures: bool,
    /// Long answers, such as a summary, open on the Info Sheet: a window of
    /// formatted text next to the bot, while the bot says one line. Off,
    /// they are said in full and kept in the chat. Left out of the file
    /// while on.
    #[serde(skip_serializing_if = "is_on")]
    pub info_sheet: bool,
    /// A tiling desktop, such as Hyprland or Sway, may tile the canvas.
    /// Off, it floats there. Left out of the file while off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub canvas_tiling: bool,
    /// How big the pet is drawn: small, medium (the character's own size)
    /// or large. Left out of the file while medium; a size from a newer
    /// build counts as medium.
    #[serde(skip_serializing_if = "is_medium", deserialize_with = "any_pet_size")]
    pub pet_size: crate::roam::PetSize,
    /// The pet's open chat hides after this many minutes in which nothing
    /// happened in it, up to [`MAX_CHAT_HIDE_MINUTES`]; 0 leaves it open.
    /// Left out of the file while 0.
    #[serde(skip_serializing_if = "is_never")]
    pub pet_chat_hide_minutes: u8,
    /// The chosen character's own moves, such as "kick". Never read from
    /// or written to the file: front ends that show the pet fill it in from
    /// the character pack, so the bot can be told about them.
    #[serde(skip)]
    pub moves: Vec<String>,
    /// The lines the chosen character announces its own moves with, from
    /// its pack's `lines.toml`; empty for the neutral ones. Never in the
    /// file, like `moves`.
    #[serde(skip)]
    pub move_lines: Vec<String>,
    /// Light or dark windows, or as the desktop is set. Left out of the
    /// file while it follows the desktop, so older builds can still read it.
    #[serde(skip_serializing_if = "is_system")]
    pub theme: ThemeChoice,
    /// The accent color of the chat and the face's glow: a preset from
    /// [`crate::look::PRESETS`] or "character" for the character's own
    /// color. A name this build does not know counts as "character". Left
    /// out of the file while it is "character".
    #[serde(skip_serializing_if = "is_character")]
    pub accent: String,
    /// How the Info Sheet looks: a style from
    /// [`crate::sheet_style::STYLES`] or "character" for the character's
    /// own. A name this build does not know counts as "character". Left
    /// out of the file while it is "character".
    #[serde(skip_serializing_if = "is_character")]
    pub sheet: String,
}

fn is_system(value: &ThemeChoice) -> bool {
    *value == ThemeChoice::System
}

fn is_character(value: &String) -> bool {
    value == crate::look::CHARACTER
}

fn any_pet_size<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<crate::roam::PetSize, D::Error> {
    let text = String::deserialize(deserializer)?;
    Ok(crate::roam::PetSize::parse(&text).unwrap_or_default())
}

fn any_units<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<crate::units::UnitsChoice, D::Error> {
    let text = String::deserialize(deserializer)?;
    Ok(crate::units::UnitsChoice::parse(&text).unwrap_or_default())
}

fn any_clock<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<crate::hours::ClockChoice, D::Error> {
    let text = String::deserialize(deserializer)?;
    Ok(crate::hours::ClockChoice::parse(&text).unwrap_or_default())
}

fn is_auto_clock(value: &crate::hours::ClockChoice) -> bool {
    *value == crate::hours::ClockChoice::Auto
}

fn is_auto(value: &crate::units::UnitsChoice) -> bool {
    *value == crate::units::UnitsChoice::Auto
}

fn is_medium(value: &crate::roam::PetSize) -> bool {
    *value == crate::roam::PetSize::Medium
}

fn is_on(value: &bool) -> bool {
    *value
}

fn is_never(minutes: &u8) -> bool {
    *minutes == 0
}

/// The longest the pet's chat can be set to stay open unused.
pub const MAX_CHAT_HIDE_MINUTES: u8 = 30;

impl BotConfig {
    /// After how many quiet minutes the pet's chat hides; 0 is never.
    pub fn pet_chat_minutes(&self) -> u8 {
        self.pet_chat_hide_minutes.min(MAX_CHAT_HIDE_MINUTES)
    }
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
            born: None,
            easter_eggs: true,
            location: String::new(),
            units: crate::units::UnitsChoice::Auto,
            clock: crate::hours::ClockChoice::Auto,
            character: crate::character::DEFAULT.to_string(),
            pet_activity: 3,
            pet_surprises: true,
            pet_stunts: true,
            pet_visitors: true,
            pet_puff: true,
            pet_sweat: true,
            pet_music: true,
            pet_video: true,
            pet_gestures: true,
            info_sheet: true,
            canvas_tiling: false,
            pet_size: crate::roam::PetSize::Medium,
            pet_chat_hide_minutes: 0,
            moves: Vec::new(),
            move_lines: Vec::new(),
            theme: ThemeChoice::System,
            accent: crate::look::CHARACTER.to_string(),
            sheet: crate::sheet_style::CHARACTER.to_string(),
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
    /// The opencode command line, with whichever provider or local model
    /// it is set up for.
    #[serde(rename = "opencode")]
    OpenCode,
}

impl BrainKind {
    pub const ALL: [BrainKind; 6] = [
        BrainKind::Symbiont,
        BrainKind::Direct,
        BrainKind::ClaudeCode,
        BrainKind::Codex,
        BrainKind::Cursor,
        BrainKind::OpenCode,
    ];

    /// The coding agents, in the order they are offered.
    pub const CLI_AGENTS: [BrainKind; 4] = [
        BrainKind::ClaudeCode,
        BrainKind::Codex,
        BrainKind::Cursor,
        BrainKind::OpenCode,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            BrainKind::Symbiont => "symbiont",
            BrainKind::Direct => "direct",
            BrainKind::ClaudeCode => "claude-code",
            BrainKind::Codex => "codex",
            BrainKind::Cursor => "cursor",
            BrainKind::OpenCode => "opencode",
        }
    }

    /// The model AlwaysBot asks a coding agent for when the configuration
    /// names none. Claude Code gets its fastest model, since a spoken chat
    /// wants a quick answer; the others are left to choose, as they have no
    /// name for "the fast one" that stays valid.
    pub fn default_model(self) -> &'static str {
        match self {
            BrainKind::ClaudeCode => "haiku",
            _ => "",
        }
    }

    /// Models the settings window offers for a coding agent. Any other name
    /// can be typed in.
    pub fn suggested_models(self) -> &'static [AgentModel] {
        match self {
            BrainKind::ClaudeCode => &CLAUDE_CODE_MODELS,
            BrainKind::Codex => &CODEX_MODELS,
            BrainKind::Cursor => &CURSOR_MODELS,
            BrainKind::OpenCode => &OPENCODE_MODELS,
            BrainKind::Symbiont | BrainKind::Direct => &[],
        }
    }

    pub fn is_cli_agent(self) -> bool {
        matches!(
            self,
            BrainKind::ClaudeCode | BrainKind::Codex | BrainKind::Cursor | BrainKind::OpenCode
        )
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
#[serde(default)]
pub struct BrainConfig {
    /// The brain used for every reply.
    pub kind: BrainKind,
    /// Used when the main brain cannot be reached. Off unless set.
    pub fallback: Option<BrainKind>,
    /// What the fallback is sent when it runs in the cloud and the main
    /// brain does not: by default just the question.
    pub cloud_fallback: CloudFallback,
    /// Seconds to wait for a reply before giving up.
    pub timeout_seconds: u64,
    pub symbiont: SymbiontConfig,
    pub direct: DirectConfig,
    /// The user's own model server, which the `direct` brain answers with
    /// while it is on (`alwaysbot server use`).
    #[serde(skip_serializing_if = "ServerConfig::is_unset")]
    pub server: ServerConfig,
    /// A personal agent, which the `direct` brain answers with while it is
    /// on (`alwaysbot brain set openclaw`).
    #[serde(skip_serializing_if = "AgentConfig::is_unset")]
    pub agent: AgentConfig,
    pub claude_code: CliAgentConfig,
    pub codex: CliAgentConfig,
    pub cursor: CliAgentConfig,
    pub opencode: CliAgentConfig,
}

impl Default for BrainConfig {
    fn default() -> Self {
        Self {
            // A model on this computer answers out of the box. Symbiont,
            // which brings tools under the user's policy, is a choice.
            kind: BrainKind::Direct,
            fallback: None,
            cloud_fallback: CloudFallback::default(),
            timeout_seconds: 120,
            symbiont: SymbiontConfig::default(),
            direct: DirectConfig::default(),
            server: ServerConfig::default(),
            agent: AgentConfig::default(),
            claude_code: CliAgentConfig::claude_code(),
            codex: CliAgentConfig::codex(),
            cursor: CliAgentConfig::cursor(),
            opencode: CliAgentConfig::opencode(),
        }
    }
}

impl BrainConfig {
    /// Where a brain runs: the `reach` line of its table when there is one,
    /// otherwise read from its address. Coding agents run on their maker's
    /// service.
    pub fn reach(&self, kind: BrainKind) -> Reach {
        match kind {
            BrainKind::Symbiont => self
                .symbiont
                .reach
                .unwrap_or_else(|| Reach::of_url(&self.symbiont.url)),
            BrainKind::Direct => match self.direct_target() {
                DirectTarget::Agent(_) => self.agent.reach(),
                DirectTarget::MyServer => self.server.reach(),
                DirectTarget::Model => self.local_reach(),
            },
            BrainKind::ClaudeCode | BrainKind::Codex | BrainKind::Cursor | BrainKind::OpenCode => {
                self.cli_agent(kind)
                    .and_then(|agent| agent.reach)
                    .unwrap_or(Reach::Cloud)
            }
        }
    }

    /// Where the `direct` brain sends requests: a personal agent that is on
    /// comes first, then the user's own server, then the model in
    /// `[brain.direct]`.
    pub fn direct_target(&self) -> DirectTarget {
        if self.agent.on {
            DirectTarget::Agent(self.agent.preset)
        } else if self.server.on && !self.server.base_url.trim().is_empty() {
            DirectTarget::MyServer
        } else {
            DirectTarget::Model
        }
    }

    /// Where the model in `[brain.direct]` runs, whatever the `direct`
    /// brain answers with now.
    pub fn local_reach(&self) -> Reach {
        self.direct
            .reach
            .unwrap_or_else(|| Reach::of_model(&self.direct.base_url, &self.direct.model))
    }

    /// The `direct` brain's name for people: "direct", "my server" or the
    /// agent's name. Other brains are named as in the file.
    pub fn display_name(&self, kind: BrainKind) -> String {
        match (kind, self.direct_target()) {
            (BrainKind::Direct, DirectTarget::MyServer) => {
                format!("direct, on my server ({})", self.server.model)
            }
            (BrainKind::Direct, DirectTarget::Agent(preset)) => {
                format!("{}, with its own permissions", preset.title())
            }
            _ => kind.as_str().to_string(),
        }
    }

    /// Whether a turn that falls back goes from a brain off the cloud to
    /// one in it, so [`BrainConfig::cloud_fallback`] applies.
    pub fn fallback_leaves_home(&self) -> bool {
        self.fallback.is_some_and(|fallback| {
            fallback != self.kind
                && self.reach(fallback) == Reach::Cloud
                && self.reach(self.kind) != Reach::Cloud
        })
    }

    pub fn cli_agent(&self, kind: BrainKind) -> Option<&CliAgentConfig> {
        match kind {
            BrainKind::ClaudeCode => Some(&self.claude_code),
            BrainKind::Codex => Some(&self.codex),
            BrainKind::Cursor => Some(&self.cursor),
            BrainKind::OpenCode => Some(&self.opencode),
            BrainKind::Symbiont | BrainKind::Direct => None,
        }
    }

    /// Gives a coding agent whose table names no command, only a model,
    /// its usual command, and brings a command saved as an earlier default
    /// up to date.
    fn fill_commands(&mut self) {
        let usual = BrainConfig::default();
        if OLD_CLAUDE_CODE_COMMANDS
            .iter()
            .any(|old| self.claude_code.command == *old)
        {
            self.claude_code.command = usual.claude_code.command.clone();
        }
        for kind in BrainKind::ALL.into_iter().filter(|k| k.is_cli_agent()) {
            let agent = self.cli_agent_mut(kind).expect("cli brain kind");
            if agent.command.is_empty() {
                agent.command = usual
                    .cli_agent(kind)
                    .expect("cli brain kind")
                    .command
                    .clone();
            }
        }
    }

    pub fn cli_agent_mut(&mut self, kind: BrainKind) -> Option<&mut CliAgentConfig> {
        match kind {
            BrainKind::ClaudeCode => Some(&mut self.claude_code),
            BrainKind::Codex => Some(&mut self.codex),
            BrainKind::Cursor => Some(&mut self.cursor),
            BrainKind::OpenCode => Some(&mut self.opencode),
            BrainKind::Symbiont | BrainKind::Direct => None,
        }
    }

    /// The model a coding agent is asked for: the configured one, or
    /// AlwaysBot's default for that agent when the file names none. An
    /// empty string leaves the choice to the agent. Empty for brains that
    /// are not coding agents.
    pub fn model(&self, kind: BrainKind) -> &str {
        self.cli_agent(kind)
            .and_then(|agent| agent.model.as_deref())
            .unwrap_or_else(|| kind.default_model())
            .trim()
    }

    /// Sets a coding agent's model after checking it. Setting what is
    /// already in use changes nothing, so the file stays as it was.
    pub fn set_model(&mut self, kind: BrainKind, name: &str) -> Result<(), ConfigError> {
        let name = name.trim();
        validate_model(name)?;
        validate_agent_model(kind, name)?;
        if self.model(kind) == name {
            return Ok(());
        }
        let agent = self.cli_agent_mut(kind).ok_or_else(|| {
            ConfigError::Invalid(format!(
                "the {} brain has no model setting here",
                kind.as_str()
            ))
        })?;
        agent.model = Some(name.to_string());
        Ok(())
    }
}

/// What a fallback brain in the cloud is sent when the main brain, which is
/// not in the cloud, cannot be reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CloudFallback {
    /// Only what the user just said, with the bot's name, personality and
    /// the time: no memory, notes, earlier conversation or location.
    #[default]
    JustTheQuestion,
    /// The same request the main brain would have had.
    Everything,
    /// Nothing: the turn fails as if no fallback were set.
    Never,
}

impl CloudFallback {
    pub const ALL: [CloudFallback; 3] = [
        CloudFallback::JustTheQuestion,
        CloudFallback::Everything,
        CloudFallback::Never,
    ];

    /// What happens, in a few words, for status lines.
    pub fn describe(self) -> &'static str {
        match self {
            CloudFallback::JustTheQuestion => {
                "it gets just the question, without memory, notes, location or the \
                 conversation so far"
            }
            CloudFallback::Everything => {
                "it gets everything the main brain would, including memory, notes, \
                 location and the conversation so far"
            }
            CloudFallback::Never => "it is never used",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            CloudFallback::JustTheQuestion => "just-the-question",
            CloudFallback::Everything => "everything",
            CloudFallback::Never => "never",
        }
    }
}

impl std::str::FromStr for CloudFallback {
    type Err = ConfigError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        CloudFallback::ALL
            .into_iter()
            .find(|c| c.as_str() == s.trim())
            .ok_or_else(|| {
                ConfigError::Invalid(format!(
                    "'{s}' is not one of just-the-question, everything, never"
                ))
            })
    }
}

/// A model name goes to the agent as one argument. It must not look like an
/// option, so a name cannot switch on something else in the agent.
pub fn validate_model(name: &str) -> Result<(), ConfigError> {
    let fine = name.len() <= 100
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-:/[]@".contains(c));
    if fine {
        Ok(())
    } else {
        Err(ConfigError::Invalid(format!(
            "'{name}' is not a model name; use letters, digits and . _ - : / [ ] @, \
             not starting with -"
        )))
    }
}

/// Checks what a particular coding agent needs of a model name, after
/// [`validate_model`]: opencode names every model `provider/model`.
pub fn validate_agent_model(kind: BrainKind, name: &str) -> Result<(), ConfigError> {
    if kind == BrainKind::OpenCode && !name.is_empty() && !name.contains('/') {
        return Err(ConfigError::Invalid(format!(
            "opencode names models as provider/model, such as ollama/{name}; \
             `opencode models` lists the ones it knows"
        )));
    }
    Ok(())
}

/// How to reach the bot's agent in a local Symbiont runtime (`symbi up`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SymbiontConfig {
    /// Base URL of Symbiont's HTTP input server.
    pub url: String,
    /// Request path. `symbi up` serves a single agent at `/webhook` and
    /// several agents at `/webhook/<agent>`.
    pub path: String,
    /// Environment variable holding the bearer token that was passed to
    /// `symbi up --http.token`.
    pub token_env: String,
    /// Base URL of the runtime API, used for health checks and for
    /// answering tool calls that wait for approval.
    pub api_url: String,
    /// Environment variable holding the runtime API's token: the value
    /// `symbi up` was started with in `SYMBIONT_API_TOKEN`. Without it the
    /// bot cannot ask before a tool runs, and such calls are refused.
    pub api_token_env: String,
    /// Seconds the bot waits for an answer before a held tool call counts as
    /// refused.
    pub ask_seconds: u64,
    /// Where the model behind `symbi up` runs. AlwaysBot only sees the
    /// runtime's address, so set this to `cloud` when `symbi up` was given
    /// a cloud model.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reach: Option<Reach>,
}

impl Default for SymbiontConfig {
    fn default() -> Self {
        Self {
            url: "http://127.0.0.1:8081".to_string(),
            path: "/webhook".to_string(),
            token_env: "ALWAYSBOT_SYMBIONT_TOKEN".to_string(),
            api_url: "http://127.0.0.1:8080".to_string(),
            api_token_env: "ALWAYSBOT_SYMBIONT_API_TOKEN".to_string(),
            ask_seconds: 60,
            reach: None,
        }
    }
}

/// Writes a number the way it was typed: 0.7, not 0.699999988079071. The
/// values are kept in single precision, which a file format with double
/// precision would otherwise spell out digit by digit.
fn tidy<S: serde::Serializer>(value: &f32, serializer: S) -> Result<S::Ok, S::Error> {
    let shortest = value
        .to_string()
        .parse::<f64>()
        .unwrap_or(f64::from(*value));
    serializer.serialize_f64(shortest)
}

/// The local model a new configuration names: the everyday model that setup
/// recommends for most computers. Setup (`alwaysbot init`, the desktop's
/// first start) may pick another one that fits the computer or is already
/// installed, and says which.
pub const DEFAULT_LOCAL_MODEL: &str = "gemma4:e4b";

/// An OpenAI-compatible chat completions endpoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DirectConfig {
    /// Base URL ending in `/v1`. The default is a local Ollama.
    pub base_url: String,
    pub model: String,
    /// Environment variable holding the API key. Leave empty for local models.
    pub api_key_env: String,
    #[serde(serialize_with = "tidy")]
    pub temperature: f32,
    /// Where the endpoint runs, for an address that does not show it, such
    /// as a name of your own server that public DNS resolves.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reach: Option<Reach>,
}

impl Default for DirectConfig {
    fn default() -> Self {
        Self {
            base_url: "http://127.0.0.1:11434/v1".to_string(),
            model: DEFAULT_LOCAL_MODEL.to_string(),
            api_key_env: String::new(),
            temperature: 0.7,
            reach: None,
        }
    }
}

/// A coding agent driven through its command line.
///
/// `command` is the program and its arguments. `{prompt}` is replaced by the
/// user's request and `{system}` by the bot's instructions. Without a
/// `{system}` placeholder the instructions are put in front of the prompt.
///
/// `model` picks the agent's model: it is passed as `--model <name>` after
/// the command, or wherever the command has a `{model}` placeholder. An
/// empty name leaves the choice to the agent. Without the line, AlwaysBot's
/// default for that agent applies ([`BrainConfig::model`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CliAgentConfig {
    /// Left out, the agent's usual command is used.
    #[serde(default)]
    pub command: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Where the agent's model runs. Coding agents count as the cloud unless
    /// this says otherwise, for one pointed at a model of your own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach: Option<Reach>,
    /// The folder the agent starts in. The agent reads its own settings
    /// for that folder (for Claude Code, `.claude/settings.json` and
    /// `.claude/settings.local.json` there) on top of the user's own, so it
    /// acts with the permissions the user already gave it when they run it
    /// there themselves. Left out, the home folder. A leading `~/` means
    /// the home folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    /// Claude Code only, off unless set: keep one saved conversation in
    /// the agent's folder and continue it on every message, instead of a
    /// fresh run each time, so `claude --resume` in that folder shows and
    /// picks up the same conversation. Without a `folder`, it runs in
    /// AlwaysBot's own `claude-code` folder.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_session: bool,
}

/// The folder in AlwaysBot's own folder that Claude Code runs in while it
/// keeps a conversation and no other folder is set.
pub const SESSION_FOLDER: &str = "claude-code";

impl CliAgentConfig {
    /// The folder the agent starts in: [`CliAgentConfig::folder`] with `~`
    /// expanded, or, left out, AlwaysBot's own [`SESSION_FOLDER`] while it
    /// keeps a conversation and the home folder otherwise. `None` only when
    /// there is no home folder to fall back on.
    pub fn working_folder(&self) -> Option<PathBuf> {
        let home = crate::agent_access::home_folder();
        match &self.folder {
            None if self.keep_session => crate::paths::Paths::discover()
                .ok()
                .map(|paths| paths.home.join(SESSION_FOLDER)),
            None => home,
            Some(folder) => match folder.strip_prefix("~") {
                Ok(rest) => home.map(|home| home.join(rest)),
                Err(_) => Some(folder.clone()),
            },
        }
    }
}

/// A model a coding agent offers, for pickers: the name passed to the agent
/// and what people read. An empty name means the agent's own default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentModel {
    pub name: &'static str,
    pub label: &'static str,
}

const fn model(name: &'static str, label: &'static str) -> AgentModel {
    AgentModel { name, label }
}

/// Claude Code takes the aliases `haiku`, `sonnet` and `opus`, which follow
/// the newest model of each kind, so this list does not go out of date.
const CLAUDE_CODE_MODELS: [AgentModel; 4] = [
    model("haiku", "Haiku: fastest, good for chatting"),
    model("sonnet", "Sonnet: smarter, a little slower"),
    model("opus", "Opus: smartest, slowest"),
    model("", "Claude Code's own default"),
];

/// Codex has no aliases; these are the model names its documentation lists
/// as quick. Others are typed in by hand.
const CODEX_MODELS: [AgentModel; 3] = [
    model("", "Codex's own default"),
    model("gpt-6.1-terra", "GPT-6.1 Terra: fast"),
    model("gpt-6-luna", "GPT-6 Luna: quickest, for simple things"),
];

/// Cursor's models depend on the plan, so only its own choice is offered.
const CURSOR_MODELS: [AgentModel; 1] = [model("", "Cursor's own default")];

/// opencode's models are whatever providers the user set up, named
/// `provider/model` (`opencode models` lists them), so only its own choice
/// is offered.
const OPENCODE_MODELS: [AgentModel; 1] = [model("", "opencode's own default")];

/// Claude Code's earlier default commands: before it replaced Claude
/// Code's own instructions, and before it streamed. Files that still hold
/// one get the current one.
const OLD_CLAUDE_CODE_COMMANDS: [&[&str]; 2] = [
    &[
        "claude",
        "-p",
        "{prompt}",
        "--append-system-prompt",
        "{system}",
        "--output-format",
        "text",
    ],
    &[
        "claude",
        "-p",
        "{prompt}",
        "--system-prompt",
        "{system}",
        "--output-format",
        "text",
    ],
];

impl CliAgentConfig {
    fn from_args(args: &[&str], model: &str) -> Self {
        Self {
            command: args.iter().map(|a| (*a).to_string()).collect(),
            model: Some(model.to_string()),
            reach: None,
            folder: None,
            keep_session: false,
        }
    }

    pub fn claude_code() -> Self {
        Self::from_args(
            &[
                "claude",
                "-p",
                "{prompt}",
                // Replaces Claude Code's own instructions, so the bot does
                // not answer as a coding assistant.
                "--system-prompt",
                "{system}",
                // Streams the reply as it is written, so the voice starts
                // with the first sentence instead of after the last.
                "--output-format",
                "stream-json",
                "--verbose",
                "--include-partial-messages",
                // Every message is a fresh run; keeping each one as a
                // resumable session only costs time and fills the
                // agent's session list.
                "--no-session-persistence",
            ],
            BrainKind::ClaudeCode.default_model(),
        )
    }

    pub fn codex() -> Self {
        Self::from_args(
            &["codex", "exec", "--skip-git-repo-check", "{prompt}"],
            BrainKind::Codex.default_model(),
        )
    }

    pub fn cursor() -> Self {
        Self::from_args(
            &["cursor-agent", "-p", "{prompt}", "--output-format", "text"],
            BrainKind::Cursor.default_model(),
        )
    }

    pub fn opencode() -> Self {
        Self::from_args(
            &[
                "opencode", "run",
                // One JSON event per line: the reply, the tools it used and
                // the ones its settings refused.
                "--format", "json", "--model", "{model}",
                // Everything after this is the message, even when it starts
                // with a dash.
                "--", "{prompt}",
            ],
            BrainKind::OpenCode.default_model(),
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DndConfig {
    /// Daily periods in which do-not-disturb turns itself on.
    pub quiet_hours: Vec<QuietHours>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryConfig {
    /// How many past exchanges are sent to the brain word for word.
    pub history_turns: usize,
    /// How many remembered facts are sent to the brain.
    pub max_facts: usize,
    /// Folders of Markdown notes (an Obsidian vault, a file-based wiki) the
    /// bot may look things up in.
    pub vaults: Vec<Vault>,
    /// How many note excerpts are sent to the brain per request.
    pub note_excerpts: usize,
    /// Longest note excerpt, in characters.
    pub note_excerpt_chars: usize,
    /// When the bot tidies its memory while the user is away (see
    /// `alwaysbot-core/src/tidy.rs`).
    pub tidy: TidyMode,
    /// Whether a tidy-up only suggests what to take out, so nothing goes
    /// until the user says so. On by default.
    pub tidy_ask: bool,
}

/// When memory is tidied while the user is away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TidyMode {
    /// Only when the brain runs on this computer or the user's own server,
    /// so remembered facts never leave home for it.
    #[default]
    Local,
    /// With any brain, the cloud included.
    Always,
    /// Never on its own; `alwaysbot memory tidy` still works.
    Off,
}

impl TidyMode {
    pub const ALL: [TidyMode; 3] = [TidyMode::Local, TidyMode::Always, TidyMode::Off];

    pub fn as_str(self) -> &'static str {
        match self {
            TidyMode::Local => "local",
            TidyMode::Always => "always",
            TidyMode::Off => "off",
        }
    }

    pub fn parse(text: &str) -> Option<TidyMode> {
        Self::ALL.into_iter().find(|m| m.as_str() == text.trim())
    }
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            history_turns: 8,
            max_facts: 50,
            vaults: Vec::new(),
            note_excerpts: 3,
            note_excerpt_chars: 600,
            tidy: TidyMode::Local,
            tidy_ask: true,
        }
    }
}

/// What turns the bot's replies into sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VoiceEngine {
    /// The speech server when it is running, otherwise Piper, otherwise
    /// the system's own voice (`voice.system_voice`).
    #[default]
    Auto,
    /// A local speech server with an OpenAI-style `/v1/audio/speech`
    /// endpoint, such as one that serves Kokoro. The best-sounding choice.
    Server,
    /// The Piper program. Light enough for any machine.
    Piper,
}

impl VoiceEngine {
    pub const ALL: [VoiceEngine; 3] = [VoiceEngine::Auto, VoiceEngine::Server, VoiceEngine::Piper];

    pub fn as_str(self) -> &'static str {
        match self {
            VoiceEngine::Auto => "auto",
            VoiceEngine::Server => "server",
            VoiceEngine::Piper => "piper",
        }
    }
}

/// A local speech server. The defaults fit Kokoro-FastAPI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeechServerConfig {
    /// Full address of the speech endpoint.
    pub url: String,
    pub model: String,
    /// The voice's name on the server.
    pub voice: String,
    /// Speaking speed; 1 is normal.
    #[serde(serialize_with = "tidy")]
    pub speed: f32,
    /// Sample rate of the raw audio the server returns.
    pub sample_rate: u32,
    /// Environment variable that holds an API key, for servers that want one.
    pub api_key_env: Option<String>,
}

impl SpeechServerConfig {
    /// Where the speech server runs. The bot's replies are sent there to be
    /// spoken.
    pub fn reach(&self) -> Reach {
        Reach::of_url(&self.url)
    }
}

impl Default for SpeechServerConfig {
    fn default() -> Self {
        Self {
            url: "http://127.0.0.1:8880/v1/audio/speech".to_string(),
            model: "kokoro".to_string(),
            voice: "af_heart".to_string(),
            speed: 1.0,
            sample_rate: 24_000,
            api_key_env: None,
        }
    }
}

/// Microphone, wake word, speech recognition and speech output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceConfig {
    /// Text-only chat: no microphone and no spoken replies, only typing.
    /// The microphone is never opened and no voice model is loaded.
    pub text_only: bool,
    /// Microphone name; the system default when unset.
    pub input_device: Option<String>,
    /// Speaker name; the system default when unset.
    pub output_device: Option<String>,
    /// Wake word file made by `alwaysbot wake train`. Defaults to `wake.rpw`
    /// in AlwaysBot's folder.
    pub wake_model: Option<PathBuf>,
    /// How sure the wake word detector must be, 0 to 1. Raise it if the bot
    /// wakes by accident, lower it if it ignores you.
    #[serde(serialize_with = "tidy")]
    pub wake_threshold: f32,
    /// Whisper model file (ggml). Defaults to `models/ggml-base.en.bin` in
    /// AlwaysBot's folder.
    pub stt_model: Option<PathBuf>,
    /// Language spoken to the bot, as a two-letter code.
    pub language: String,
    /// A second language the user speaks, such as "de"; empty for none.
    /// Speech recognition then tells the two apart, the brain is told which
    /// one was spoken and the answer is said in `second_voice`. Needs a
    /// Whisper model that is not English-only.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub second_language: String,
    /// The Piper voice (`.onnx`) that speaks the second language: a path,
    /// or a file name in the `models` folder. Unset, the usual voice says
    /// it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub second_voice: Option<PathBuf>,
    /// Names and words the bot should expect to hear, such as people,
    /// places or programs it often mishears. The bot's own name is always
    /// included.
    pub words: Vec<String>,
    /// What speaks the replies.
    pub engine: VoiceEngine,
    /// The speech server, for the `server` and `auto` engines.
    pub server: SpeechServerConfig,
    /// A key combination that makes the bot listen at once, from any
    /// window, and interrupts it if it is talking. Empty for none.
    pub hotkey: String,
    /// A key combination that hands the text selected in any window to
    /// the bot, which catches it as if it were dropped. Empty for none.
    pub selection_hotkey: String,
    /// The Piper program used for speech output.
    pub piper: String,
    /// Piper voice file (.onnx). Defaults to `models/voice.onnx` in
    /// AlwaysBot's folder.
    pub voice_model: Option<PathBuf>,
    /// When neither a speech server nor Piper can speak, speak with the
    /// voice the system brings: `say` on a Mac, `espeak-ng` on Linux when
    /// it is installed. Off, the replies are only shown then.
    pub system_voice: bool,
    /// Loudness (0 to 1) above which sound counts as speech.
    #[serde(serialize_with = "tidy")]
    pub speech_level: f32,
    /// Pause that ends what the user is saying.
    #[serde(serialize_with = "tidy")]
    pub silence_seconds: f32,
    /// Answer after a short pause when what was said is clearly a whole
    /// request, instead of waiting the full `silence_seconds`. Faster, but
    /// a pause between two sentences can end the request early.
    pub quick_finish: bool,
    /// Load the model when the bot starts listening and begin an answer at
    /// each short pause, used only when nothing more is said. Only with a
    /// plain model on this computer or the user's own server. Left out of
    /// the file while on.
    #[serde(skip_serializing_if = "is_on")]
    pub start_early: bool,
    /// Longest single request.
    #[serde(serialize_with = "tidy")]
    pub max_listen_seconds: f32,
    /// How long the bot waits for the user to start after the wake word.
    #[serde(serialize_with = "tidy")]
    pub wait_seconds: f32,
    /// How long the bot keeps listening after a spoken reply, so the user
    /// can answer back without the wake word; 0 turns it off.
    #[serde(serialize_with = "tidy")]
    pub follow_up_seconds: f32,
    /// Idle time after which the bot falls asleep; 0 means never.
    #[serde(serialize_with = "tidy")]
    pub sleep_after_minutes: f32,
    /// Take the bot's own voice out of what the microphone hears, so it
    /// does not hear itself through the speakers. Turn it off with a
    /// headset, or when the desktop's sound system cancels echo already.
    pub echo_cancel: bool,
    /// Start talking while the bot speaks and it stops to listen, without
    /// the wake word. Needs echo cancellation or a headset.
    pub talk_over: bool,
    /// How loud (0 to 1) talking over the bot has to be at least; the bar
    /// rises by itself with echo that is left. Raise it if the bot stops by
    /// itself, lower it if it does not stop for you. `alwaysbot echo-test`
    /// measures a good value.
    #[serde(serialize_with = "tidy")]
    pub talk_over_level: f32,
    /// Mute the microphone and the bot's voice while the user is on a call,
    /// noticed by another program using the microphone or the camera.
    pub mute_during_calls: bool,
    /// How long after a call ends the bot waits before it listens again.
    #[serde(serialize_with = "tidy")]
    pub call_end_seconds: f32,
    /// Programs that use the microphone or camera without being on a call,
    /// such as a recorder; matched against the program's name.
    pub call_ignore: Vec<String>,
    /// While a video plays, answers to typed questions are only shown and
    /// nothing is said unasked; questions asked out loud are still answered
    /// out loud. Left out of the file while on.
    #[serde(skip_serializing_if = "is_on")]
    pub quiet_during_video: bool,
    /// While the microphone picks up music or a video that plays, the wake
    /// word has to be a surer match (`wake_threshold` plus 0.05), so lyrics
    /// and dialogue do not wake the bot. With headphones on nothing
    /// changes. Left out of the file while on.
    #[serde(skip_serializing_if = "is_on")]
    pub stricter_wake_during_media: bool,
    /// When the wake word is heard, speech recognition listens to it again
    /// and the bot wakes only if it hears its name, so sounds that merely
    /// resemble the wake word do not wake it. Left out of the file while on.
    #[serde(skip_serializing_if = "is_on")]
    pub check_wake_word: bool,
    /// Check that what is heard without the wake word (in the follow-up
    /// window after a reply, or said over the bot) was meant for the bot,
    /// not said to someone else in the room. Clear cases are decided by
    /// rule; the rest by the model in `[brain.direct]` when it runs on this
    /// computer or the user's own server, else by rule. Left out of the
    /// file while on.
    #[serde(skip_serializing_if = "is_on")]
    pub check_follow_up: bool,
    /// A folder with a Laya model tuned to tell talk meant for the bot from
    /// talk in the room, asked instead of `[brain.direct]`'s model. It runs
    /// inside AlwaysBot, in builds with the `laya` feature. Empty for none,
    /// and then left out of the file.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub overheard_model: String,
    /// Players never counted as music or video, matched against the
    /// program's name, such as "firefox".
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub media_ignore: Vec<String>,
    /// Pause the music while the bot listens and answers, and play it again
    /// after; players that do not speak MPRIS are turned down instead.
    /// Left out of the file while on.
    #[serde(skip_serializing_if = "is_on")]
    pub pause_music_on_wake: bool,
    /// Show the song that plays, with previous, play/pause and next, under
    /// the pet's chat. The title is shown only, never kept. Left out of the
    /// file while on.
    #[serde(skip_serializing_if = "is_on")]
    pub now_playing: bool,
    /// Tell the brain the title and artist of the song that plays, so "what
    /// song is this?" can be answered. Off unless turned on.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub share_now_playing: bool,
}

/// How much surer the wake word must be while music or a video is heard. The
/// calibrated threshold sits only about 0.13 under what the user's own voice
/// scores, so a raise of 0.15 left the bot deaf (1 of 42 calls heard in a
/// quiet room, against 40 with 0.05; neither woke it to songs or talk).
pub const MEDIA_WAKE_RAISE: f32 = 0.05;

impl VoiceConfig {
    /// The wake word's bar while music or a video plays, when it is to be
    /// raised then: the threshold plus [`MEDIA_WAKE_RAISE`], at most 0.95,
    /// and never below the threshold itself.
    pub fn media_wake_bar(&self) -> Option<f32> {
        self.stricter_wake_during_media.then(|| {
            (self.wake_threshold + MEDIA_WAKE_RAISE)
                .min(0.95)
                .max(self.wake_threshold)
        })
    }
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            text_only: false,
            input_device: None,
            output_device: None,
            wake_model: None,
            wake_threshold: 0.5,
            stt_model: None,
            language: "en".to_string(),
            second_language: String::new(),
            second_voice: None,
            words: Vec::new(),
            engine: VoiceEngine::Auto,
            server: SpeechServerConfig::default(),
            hotkey: "ctrl+alt+space".to_string(),
            selection_hotkey: "ctrl+alt+a".to_string(),
            piper: "piper".to_string(),
            voice_model: None,
            system_voice: true,
            speech_level: 0.02,
            silence_seconds: 0.8,
            quick_finish: false,
            start_early: true,
            max_listen_seconds: 12.0,
            wait_seconds: 5.0,
            follow_up_seconds: 8.0,
            sleep_after_minutes: 10.0,
            echo_cancel: true,
            talk_over: true,
            talk_over_level: 0.02,
            mute_during_calls: true,
            call_end_seconds: 15.0,
            call_ignore: Vec::new(),
            quiet_during_video: true,
            stricter_wake_during_media: true,
            check_wake_word: true,
            check_follow_up: true,
            overheard_model: String::new(),
            media_ignore: Vec::new(),
            pause_music_on_wake: true,
            now_playing: true,
            share_now_playing: false,
        }
    }
}

impl VoiceConfig {
    fn validate(&self) -> Result<(), ConfigError> {
        let positive = [
            ("silence_seconds", self.silence_seconds),
            ("max_listen_seconds", self.max_listen_seconds),
            ("wait_seconds", self.wait_seconds),
        ];
        for (name, value) in positive {
            if !(value.is_finite() && value > 0.0) {
                return Err(ConfigError::Invalid(format!(
                    "voice.{name} must be greater than zero"
                )));
            }
        }
        let unit = [
            ("wake_threshold", self.wake_threshold),
            ("speech_level", self.speech_level),
            ("talk_over_level", self.talk_over_level),
        ];
        for (name, value) in unit {
            if !(0.0..=1.0).contains(&value) {
                return Err(ConfigError::Invalid(format!(
                    "voice.{name} must be between 0 and 1"
                )));
            }
        }
        if !(self.server.speed.is_finite() && (0.25..=4.0).contains(&self.server.speed)) {
            return Err(ConfigError::Invalid(
                "voice.server.speed must be between 0.25 and 4".to_string(),
            ));
        }
        if !(8_000..=96_000).contains(&self.server.sample_rate) {
            return Err(ConfigError::Invalid(
                "voice.server.sample_rate must be between 8000 and 96000".to_string(),
            ));
        }
        if !(self.server.url.starts_with("http://") || self.server.url.starts_with("https://")) {
            return Err(ConfigError::Invalid(
                "voice.server.url must start with http:// or https://".to_string(),
            ));
        }
        let second = self.second_language.trim();
        if !second.is_empty() && !crate::languages::code_ok(second) {
            return Err(ConfigError::Invalid(format!(
                "voice.second_language '{second}' is not a language code such as de"
            )));
        }
        let not_negative = [
            ("follow_up_seconds", self.follow_up_seconds),
            ("sleep_after_minutes", self.sleep_after_minutes),
            ("call_end_seconds", self.call_end_seconds),
        ];
        for (name, value) in not_negative {
            if !(value.is_finite() && value >= 0.0) {
                return Err(ConfigError::Invalid(format!(
                    "voice.{name} must not be negative"
                )));
            }
        }
        Ok(())
    }
}

/// Parses a configuration file, also returning the settings this build does
/// not know, each as its path of table keys (`["bot", "pet_activity"]`).
/// An unknown key inside a list, such as a vault's, is reported with the
/// list's index as one of its parts.
fn parse_reporting(text: &str) -> Result<(Config, Vec<Vec<String>>), toml::de::Error> {
    let mut unknown = Vec::new();
    let deserializer = toml::Deserializer::new(text);
    let config = serde_ignored::deserialize(deserializer, |path| {
        unknown.push(key_path(&path));
    })?;
    Ok((config, unknown))
}

fn key_path(path: &serde_ignored::Path<'_>) -> Vec<String> {
    use serde_ignored::Path as P;
    let mut parts = match path {
        P::Root => return Vec::new(),
        P::Seq { parent, .. }
        | P::Map { parent, .. }
        | P::Some { parent }
        | P::NewtypeStruct { parent }
        | P::NewtypeVariant { parent } => key_path(parent),
    };
    match path {
        P::Seq { index, .. } => parts.push(index.to_string()),
        P::Map { key, .. } => parts.push(key.clone()),
        _ => {}
    }
    parts
}

/// Copies the setting at `key` from `from` into `into`, when every part of
/// its path is a table in both (settings inside lists stay behind).
fn carry_over(from: &toml::Table, into: &mut toml::Table, key: &[String]) {
    let Some((last, tables)) = key.split_last() else {
        return;
    };
    let (mut from, mut into) = (from, into);
    for part in tables {
        let (Some(next_from), Some(next_into)) = (
            from.get(part).and_then(toml::Value::as_table),
            into.get_mut(part).and_then(toml::Value::as_table_mut),
        ) else {
            return;
        };
        (from, into) = (next_from, next_into);
    }
    if let Some(value) = from.get(last) {
        into.entry(last.clone()).or_insert_with(|| value.clone());
    }
}

/// Whether a configuration file says which brain answers.
fn names_brain(text: &str) -> bool {
    toml::from_str::<toml::Table>(text)
        .ok()
        .and_then(|table| table.get("brain")?.as_table()?.get("kind").cloned())
        .is_some()
}

impl Config {
    /// This configuration with what may change while the bot runs taken
    /// from `path` as it is now: the note vaults and the coding agents'
    /// models.
    ///
    /// Front ends that stay up for hours call this before each turn, so a
    /// vault connected with `alwaysbot notes add`, or a model chosen with
    /// `alwaysbot brain model`, is used from the next message on, without a
    /// restart. A file that cannot be read keeps everything as it was.
    pub fn with_live_changes(&self, path: &Path) -> Cow<'_, Config> {
        let Ok(fresh) = Config::load(path) else {
            return Cow::Borrowed(self);
        };
        let (now, was) = (&fresh.memory, &self.memory);
        let same_notes = now.vaults == was.vaults
            && now.note_excerpts == was.note_excerpts
            && now.note_excerpt_chars == was.note_excerpt_chars;
        let agents = BrainKind::ALL.into_iter().filter(|k| k.is_cli_agent());
        let same_models = agents
            .clone()
            .all(|kind| fresh.brain.model(kind) == self.brain.model(kind));
        if same_notes && same_models {
            return Cow::Borrowed(self);
        }
        let mut config = self.clone();
        for kind in agents {
            let model = fresh.cli_agent_model(kind);
            config
                .brain
                .cli_agent_mut(kind)
                .expect("cli brain kind")
                .model = model;
        }
        config.memory.vaults = fresh.memory.vaults;
        config.memory.note_excerpts = fresh.memory.note_excerpts;
        config.memory.note_excerpt_chars = fresh.memory.note_excerpt_chars;
        Cow::Owned(config)
    }

    fn cli_agent_model(&self, kind: BrainKind) -> Option<String> {
        self.brain
            .cli_agent(kind)
            .and_then(|agent| agent.model.clone())
    }

    /// Loads the configuration, or the defaults when the file does not exist.
    ///
    /// Settings this build does not know are ignored; see
    /// [`Config::load_reporting`] to learn which.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        Self::load_reporting(path).map(|(config, _)| config)
    }

    /// Loads the configuration like [`Config::load`], and also returns the
    /// settings in the file that this build does not know, such as
    /// `bot.pet_activity`.
    ///
    /// Those are ignored rather than refused: a newer AlwaysBot (often the
    /// desktop app, updated before the command line) may have written them,
    /// and one older program must not stop every command. Front ends show
    /// them as a warning, which also catches a misspelt setting.
    pub fn load_reporting(path: &Path) -> Result<(Self, Vec<String>), ConfigError> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok((Self::default(), Vec::new()))
            }
            Err(source) => {
                return Err(ConfigError::Read {
                    path: path.display().to_string(),
                    source,
                })
            }
        };
        let parse_error = |source| ConfigError::Parse {
            path: path.display().to_string(),
            source,
        };
        let (mut config, unknown) = parse_reporting(&text).map_err(parse_error)?;
        if !names_brain(&text) {
            // Before 0.4 a file without a brain meant Symbiont; it still does.
            config.brain.kind = BrainKind::Symbiont;
        }
        config.brain.fill_commands();
        config.validate()?;
        // Every time shown in this program follows the file's clock choice.
        crate::hours::set_choice(config.bot.clock);
        let unknown = unknown.iter().map(|key| key.join(".")).collect();
        Ok((config, unknown))
    }

    /// Whether this is the first start: AlwaysBot has not been set up yet.
    ///
    /// Setting up (`alwaysbot init` or the welcome window) gives the bot its
    /// birthday, `bot.born`. A file without one was written by a single
    /// setting, such as `alwaysbot text-only on`, before that, so the
    /// welcome window still opens and `init` still asks everything. A file
    /// that cannot be read is not a first start; loading it says why.
    pub fn is_first_run(path: &Path) -> bool {
        match fs::read_to_string(path) {
            Ok(text) => toml::from_str::<toml::Table>(&text)
                .is_ok_and(|table| table.get("bot").and_then(|bot| bot.get("born")).is_none()),
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        }
    }

    /// Turns text-only chat on or off in the configuration file at `path`,
    /// leaving everything else as it is. Returns whether anything changed.
    pub fn save_text_only(path: &Path, on: bool) -> Result<bool, ConfigError> {
        let mut config = Config::load(path)?;
        if config.voice.text_only == on {
            return Ok(false);
        }
        config.voice.text_only = on;
        config.save(path)?;
        Ok(true)
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        self.validate()?;
        let mut table = toml::Table::try_from(self)?;
        // Keep what a newer AlwaysBot wrote that this build does not know,
        // so saving here does not quietly reset it there.
        if let Ok(old) = fs::read_to_string(path) {
            if let (Ok(old_table), Ok((_, unknown))) =
                (toml::from_str::<toml::Table>(&old), parse_reporting(&old))
            {
                for key in unknown {
                    carry_over(&old_table, &mut table, &key);
                }
            }
        }
        let text = toml::to_string_pretty(&table)?;
        let write = |source| ConfigError::Write {
            path: path.display().to_string(),
            source,
        };
        // It holds the personality and the vaults' paths: owner-only.
        crate::private::write(path, text).map_err(write)
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        validate_name(&self.bot.name)?;
        let location = &self.bot.location;
        if location.chars().count() > 80 || location.chars().any(char::is_control) {
            return Err(ConfigError::Invalid(
                "bot.location must be one short line, such as \"Lisbon, Portugal\"".to_string(),
            ));
        }
        if self.brain.fallback == Some(self.brain.kind) {
            return Err(ConfigError::Invalid(
                "the fallback brain must differ from the main brain".to_string(),
            ));
        }
        let web = |url: &str| url.starts_with("http://") || url.starts_with("https://");
        let server = &self.brain.server;
        if server.on && (!web(&server.base_url) || server.model.trim().is_empty()) {
            return Err(ConfigError::Invalid(
                "brain.server needs an http:// address and a model; run \
                 `alwaysbot server use <address>`"
                    .to_string(),
            ));
        }
        let agent = &self.brain.agent;
        if agent.on && (!web(&agent.base_url) || agent.model.trim().is_empty()) {
            return Err(ConfigError::Invalid(format!(
                "brain.agent needs an http:// address and a model; run `alwaysbot brain set {}`",
                agent.preset
            )));
        }
        for kind in BrainKind::CLI_AGENTS {
            let agent = self.brain.cli_agent(kind).expect("cli brain kind");
            if agent.command.is_empty() {
                return Err(ConfigError::Invalid(format!(
                    "the {} command is empty",
                    kind.as_str()
                )));
            }
            validate_model(self.brain.model(kind))
                .and_then(|()| validate_agent_model(kind, self.brain.model(kind)))
                .map_err(|e| {
                    ConfigError::Invalid(format!(
                        "brain.{}.model: {e}",
                        kind.as_str().replace('-', "_")
                    ))
                })?;
        }
        if !(10..=600).contains(&self.brain.symbiont.ask_seconds) {
            return Err(ConfigError::Invalid(
                "brain.symbiont.ask_seconds must be between 10 and 600".to_string(),
            ));
        }
        self.pet.validate().map_err(ConfigError::Invalid)?;
        self.brief.validate().map_err(ConfigError::Invalid)?;
        for hours in &self.dnd.quiet_hours {
            hours.validate().map_err(ConfigError::Invalid)?;
        }
        self.voice.validate()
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
        assert_eq!(config.brain.kind, BrainKind::Direct);
        assert!(Config::is_first_run(&dir.path().join("config.toml")));
    }

    #[test]
    fn an_older_file_without_a_brain_keeps_symbiont() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "[bot]\nname = \"Pixel\"\n").unwrap();
        assert_eq!(Config::load(&path).unwrap().brain.kind, BrainKind::Symbiont);
        fs::write(&path, "[brain]\ntimeout_seconds = 30\n").unwrap();
        assert_eq!(Config::load(&path).unwrap().brain.kind, BrainKind::Symbiont);
        fs::write(&path, "[brain]\nkind = \"direct\"\n").unwrap();
        assert_eq!(Config::load(&path).unwrap().brain.kind, BrainKind::Direct);

        // A saved file always names its brain, so it loads as saved.
        let mut config = Config::default();
        config.brain.kind = BrainKind::Codex;
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap().brain.kind, BrainKind::Codex);
    }

    #[test]
    fn a_setting_saved_before_setup_is_still_the_first_run() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        assert!(Config::is_first_run(&path));

        // `alwaysbot text-only on` and the like, before `init`.
        assert!(Config::save_text_only(&path, true).unwrap());
        assert!(path.exists());
        assert!(Config::is_first_run(&path));
        assert!(
            Config::load(&path).unwrap().voice.text_only,
            "kept for setup"
        );

        // Setting up gives the bot its birthday.
        let mut config = Config::load(&path).unwrap();
        config.bot.born = NaiveDate::from_ymd_opt(2026, 12, 10);
        config.save(&path).unwrap();
        assert!(!Config::is_first_run(&path));
        assert!(Config::save_text_only(&path, false).unwrap());
        assert!(
            !Config::is_first_run(&path),
            "later settings keep it set up"
        );

        // A broken file is not a first start: loading it says what is wrong.
        fs::write(&path, "[bot\n").unwrap();
        assert!(!Config::is_first_run(&path));
    }

    #[test]
    fn opencode_models_name_their_provider() {
        let mut brain = BrainConfig::default();
        brain
            .set_model(BrainKind::OpenCode, "ollama/qwen3:8b")
            .unwrap();
        assert_eq!(brain.model(BrainKind::OpenCode), "ollama/qwen3:8b");
        let error = brain
            .set_model(BrainKind::OpenCode, "qwen3:8b")
            .unwrap_err()
            .to_string();
        assert!(error.contains("provider/model"), "{error}");
        // Back to opencode's own choice.
        brain.set_model(BrainKind::OpenCode, "").unwrap();
        assert_eq!(brain.model(BrainKind::OpenCode), "");
        assert_eq!(
            "opencode".parse::<BrainKind>().unwrap(),
            BrainKind::OpenCode
        );
    }

    #[test]
    fn coding_agents_get_a_model() {
        let brain = BrainConfig::default();
        assert_eq!(brain.model(BrainKind::ClaudeCode), "haiku");
        assert_eq!(brain.model(BrainKind::Codex), "");
        assert_eq!(brain.model(BrainKind::Cursor), "");
        assert_eq!(brain.model(BrainKind::OpenCode), "");
        assert_eq!(brain.model(BrainKind::Direct), "");
        for kind in BrainKind::ALL.into_iter().filter(|k| k.is_cli_agent()) {
            let models = kind.suggested_models();
            assert!(models.iter().any(|m| m.name == kind.default_model()));
            for model in models {
                validate_model(model.name).unwrap();
            }
        }
    }

    #[test]
    fn a_file_without_a_model_uses_the_fast_default() {
        let text = r#"
            [brain]
            kind = "claude-code"
            [brain.claude_code]
            command = ["claude", "-p", "{prompt}"]
        "#;
        let config: Config = toml::from_str(text).unwrap();
        assert_eq!(config.brain.claude_code.model, None);
        assert_eq!(config.brain.model(BrainKind::ClaudeCode), "haiku");

        let text = r#"
            [brain.claude_code]
            command = ["claude", "-p", "{prompt}"]
            model = ""
        "#;
        let config: Config = toml::from_str(text).unwrap();
        assert_eq!(config.brain.model(BrainKind::ClaudeCode), "");
    }

    #[test]
    fn an_old_claude_code_command_is_brought_up_to_date() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let old = r#"
            [brain.claude_code]
            command = ["claude", "-p", "{prompt}", "--append-system-prompt", "{system}", "--output-format", "text"]
        "#;
        std::fs::write(&path, old).unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(
            config.brain.claude_code.command,
            CliAgentConfig::claude_code().command
        );
        assert!(config
            .brain
            .claude_code
            .command
            .contains(&"--system-prompt".to_string()));

        // The text-output default from before streaming is updated too.
        let text = r#"
            [brain.claude_code]
            command = ["claude", "-p", "{prompt}", "--system-prompt", "{system}", "--output-format", "text"]
        "#;
        std::fs::write(&path, text).unwrap();
        let config = Config::load(&path).unwrap();
        assert!(config
            .brain
            .claude_code
            .command
            .contains(&"stream-json".to_string()));

        // A command the user changed is theirs.
        let own = "[brain.claude_code]\ncommand = [\"claude\", \"-p\", \"{prompt}\"]\n";
        std::fs::write(&path, own).unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(
            config.brain.claude_code.command,
            ["claude", "-p", "{prompt}"]
        );
    }

    #[test]
    fn a_table_with_only_a_model_keeps_the_usual_command() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "[brain.codex]\nmodel = \"gpt-6-luna\"\n").unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.brain.codex.command, CliAgentConfig::codex().command);
        assert_eq!(config.brain.model(BrainKind::Codex), "gpt-6-luna");
    }

    #[test]
    fn setting_a_model() {
        let mut brain = BrainConfig::default();
        brain.set_model(BrainKind::ClaudeCode, " sonnet ").unwrap();
        assert_eq!(brain.model(BrainKind::ClaudeCode), "sonnet");
        brain.set_model(BrainKind::Codex, "gpt-6.1-terra").unwrap();
        assert_eq!(brain.codex.model.as_deref(), Some("gpt-6.1-terra"));
        brain
            .set_model(BrainKind::ClaudeCode, "sonnet[1m]")
            .unwrap();

        let before = brain.clone();
        for bad in ["--dangerously-skip-permissions", "two words", "a;b", "a\nb"] {
            assert!(
                brain.set_model(BrainKind::ClaudeCode, bad).is_err(),
                "{bad}"
            );
        }
        assert!(brain.set_model(BrainKind::Direct, "x").is_err());
        assert_eq!(brain, before);

        // Choosing what is in use already leaves an older file as it was.
        let mut old = BrainConfig::default();
        old.claude_code.model = None;
        old.set_model(BrainKind::ClaudeCode, "haiku").unwrap();
        assert_eq!(old.claude_code.model, None);
    }

    #[test]
    fn where_each_brain_runs() {
        let mut brain = BrainConfig::default();
        assert_eq!(brain.reach(BrainKind::Symbiont), Reach::ThisComputer);
        assert_eq!(brain.reach(BrainKind::Direct), Reach::ThisComputer);
        for kind in BrainKind::CLI_AGENTS {
            assert_eq!(brain.reach(kind), Reach::Cloud);
        }
        brain.direct.base_url = "http://192.168.1.9:11434/v1".to_string();
        assert_eq!(brain.reach(BrainKind::Direct), Reach::MyServer);
        brain.direct.base_url = "https://api.openai.com/v1".to_string();
        assert_eq!(brain.reach(BrainKind::Direct), Reach::Cloud);
        // The file's own word wins over the address.
        brain.direct.reach = Some(Reach::MyServer);
        assert_eq!(brain.reach(BrainKind::Direct), Reach::MyServer);
        brain.symbiont.reach = Some(Reach::Cloud);
        assert_eq!(brain.reach(BrainKind::Symbiont), Reach::Cloud);
        assert_eq!(SpeechServerConfig::default().reach(), Reach::ThisComputer);
    }

    #[test]
    fn the_direct_brain_answers_with_an_agent_then_a_server_then_its_model() {
        use crate::endpoints::AgentPreset;
        let mut brain = BrainConfig::default();
        assert_eq!(brain.direct_target(), DirectTarget::Model);
        assert_eq!(brain.display_name(BrainKind::Direct), "direct");
        brain.server.base_url = "http://192.168.1.20:11434/v1".to_string();
        brain.server.model = "qwen3.8:27b".to_string();
        assert_eq!(brain.direct_target(), DirectTarget::Model, "off until on");
        brain.server.on = true;
        assert_eq!(brain.direct_target(), DirectTarget::MyServer);
        assert_eq!(brain.reach(BrainKind::Direct), Reach::MyServer);
        assert_eq!(brain.local_reach(), Reach::ThisComputer);
        assert!(brain.display_name(BrainKind::Direct).contains("my server"));
        brain.agent.choose(AgentPreset::Hermes);
        assert_eq!(
            brain.direct_target(),
            DirectTarget::Agent(AgentPreset::Hermes)
        );
        // On this computer's loopback, and labeled by where it may send.
        assert_eq!(brain.reach(BrainKind::Direct), Reach::Cloud);
        assert!(brain
            .display_name(BrainKind::Direct)
            .contains("Hermes Agent, with its own permissions"));
        // A cloud fallback behind an agent is cloud to cloud.
        brain.fallback = Some(BrainKind::ClaudeCode);
        assert!(!brain.fallback_leaves_home());
    }

    #[test]
    fn server_and_agent_tables_stay_out_of_the_file_until_used() {
        let text = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(!text.contains("[brain.server]") && !text.contains("[brain.agent]"));
        let mut config = Config::default();
        config.brain.server.on = true;
        assert!(
            config.validate().is_err(),
            "an address and model are needed"
        );
        config.brain.server.base_url = "http://gpu-box:11434/v1".to_string();
        config.brain.server.model = "qwen3:32b".to_string();
        config.brain.server.api_key_env = "GPU_KEY".to_string();
        config
            .brain
            .agent
            .choose(crate::endpoints::AgentPreset::Openclaw);
        config.validate().unwrap();
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("[brain.server]") && text.contains("[brain.agent]"));
        assert!(text.contains("api_key_env = \"OPENCLAW_GATEWAY_TOKEN\""));
        assert!(text.contains("send_memory = false"));
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.brain, config.brain);
    }

    #[test]
    fn only_a_handoff_from_home_to_the_cloud_counts_as_leaving() {
        let mut brain = BrainConfig {
            kind: BrainKind::Symbiont,
            ..Default::default()
        };
        assert!(!brain.fallback_leaves_home());
        brain.fallback = Some(BrainKind::ClaudeCode);
        assert!(brain.fallback_leaves_home());
        brain.fallback = Some(BrainKind::Direct);
        assert!(!brain.fallback_leaves_home(), "local to local");
        brain.direct.base_url = "https://api.openai.com/v1".to_string();
        assert!(brain.fallback_leaves_home(), "local to a cloud API");
        brain.kind = BrainKind::Codex;
        brain.fallback = Some(BrainKind::ClaudeCode);
        assert!(!brain.fallback_leaves_home(), "cloud to cloud");
    }

    #[test]
    fn pet_extras_are_on_and_left_out_of_the_file_unless_turned_off() {
        let config: Config = toml::from_str("[bot]\nname = \"Pixel\"\n").unwrap();
        assert!(config.bot.pet_surprises && config.bot.pet_stunts && config.bot.pet_visitors);
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(!text.contains("pet_surprises") && !text.contains("pet_stunts"));
        assert!(!text.contains("pet_visitors"));

        let mut config = config;
        config.bot.pet_stunts = false;
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("pet_stunts = false") && !text.contains("pet_surprises"));
        let back: Config = toml::from_str(&text).unwrap();
        assert!(!back.bot.pet_stunts && back.bot.pet_surprises);
    }

    #[test]
    fn media_settings_are_on_and_left_out_of_the_file_unless_turned_off() {
        let config: Config = toml::from_str("[bot]\nname = \"Pixel\"\n").unwrap();
        assert!(config.bot.pet_music && config.bot.pet_video && config.bot.pet_gestures);
        assert!(config.voice.quiet_during_video && config.voice.stricter_wake_during_media);
        let text = toml::to_string_pretty(&config).unwrap();
        for key in [
            "pet_music",
            "pet_video",
            "pet_gestures",
            "quiet_during_video",
            "stricter_wake_during_media",
            "media_ignore",
            "pause_music_on_wake",
            "now_playing",
            "share_now_playing",
        ] {
            assert!(!text.contains(key), "{key}");
        }
        assert_eq!(config.voice.media_wake_bar(), Some(0.55));

        let mut config = config;
        config.bot.pet_music = false;
        config.voice.stricter_wake_during_media = false;
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("pet_music = false"));
        let back: Config = toml::from_str(&text).unwrap();
        assert!(!back.bot.pet_music && back.bot.pet_video);
        assert_eq!(back.voice.media_wake_bar(), None);

        let mut picky = VoiceConfig {
            wake_threshold: 0.93,
            ..VoiceConfig::default()
        };
        assert_eq!(picky.media_wake_bar(), Some(0.95));
        picky.wake_threshold = 0.98;
        assert_eq!(picky.media_wake_bar(), Some(0.98));
    }

    #[test]
    fn the_pets_chat_stays_open_until_minutes_are_chosen() {
        let mut config: Config = toml::from_str("[bot]\nname = \"Pixel\"\n").unwrap();
        assert_eq!(config.bot.pet_chat_minutes(), 0);
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(!text.contains("pet_chat_hide_minutes"));

        config.bot.pet_chat_hide_minutes = 5;
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("pet_chat_hide_minutes = 5"), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.bot.pet_chat_minutes(), 5);

        config.bot.pet_chat_hide_minutes = 200;
        assert_eq!(config.bot.pet_chat_minutes(), MAX_CHAT_HIDE_MINUTES);
    }

    #[test]
    fn pet_size_is_medium_and_left_out_of_the_file_until_chosen() {
        use crate::roam::PetSize;
        let config: Config = toml::from_str("[bot]\nname = \"Pixel\"\n").unwrap();
        assert_eq!(config.bot.pet_size, PetSize::Medium);
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(!text.contains("pet_size"));

        let mut config = config;
        config.bot.pet_size = PetSize::Large;
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("pet_size = \"large\""), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.bot.pet_size, PetSize::Large);

        let newer: Config = toml::from_str("[bot]\npet_size = \"enormous\"\n").unwrap();
        assert_eq!(newer.bot.pet_size, PetSize::Medium);
    }

    #[test]
    fn the_clock_is_automatic_and_left_out_of_the_file_until_chosen() {
        use crate::hours::ClockChoice;
        let config: Config = toml::from_str("[bot]\nname = \"Pixel\"\n").unwrap();
        assert_eq!(config.bot.clock, ClockChoice::Auto);
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(!text.contains("clock"), "{text}");

        let mut config = config;
        config.bot.clock = ClockChoice::H24;
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("clock = \"24h\""), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.bot.clock, ClockChoice::H24);

        let newer: Config = toml::from_str("[bot]\nclock = \"sundial\"\n").unwrap();
        assert_eq!(newer.bot.clock, ClockChoice::Auto);
    }

    #[test]
    fn units_are_automatic_and_left_out_of_the_file_until_chosen() {
        use crate::units::UnitsChoice;
        let config: Config = toml::from_str("[bot]\nname = \"Pixel\"\n").unwrap();
        assert_eq!(config.bot.units, UnitsChoice::Auto);
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(!text.contains("units"), "{text}");

        let mut config = config;
        config.bot.units = UnitsChoice::Imperial;
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("units = \"imperial\""), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.bot.units, UnitsChoice::Imperial);

        let newer: Config = toml::from_str("[bot]\nunits = \"nautical\"\n").unwrap();
        assert_eq!(newer.bot.units, UnitsChoice::Auto);
    }

    #[test]
    fn theme_and_accent_are_left_out_of_the_file_until_chosen() {
        let config: Config = toml::from_str("[bot]\nname = \"Pixel\"\n").unwrap();
        assert_eq!(config.bot.theme, crate::look::ThemeChoice::System);
        assert_eq!(config.bot.accent, "character");
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(!text.contains("theme") && !text.contains("accent"));
        assert!(!text.contains("sheet ="));

        let mut config = config;
        config.bot.theme = crate::look::ThemeChoice::Dark;
        config.bot.accent = "green".into();
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("theme = \"dark\"") && text.contains("accent = \"green\""));
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.bot, config.bot);
    }

    #[test]
    fn a_model_ollama_runs_in_its_cloud_counts_as_the_cloud() {
        let mut brain = BrainConfig::default();
        assert_eq!(brain.reach(BrainKind::Direct), Reach::ThisComputer);
        brain.direct.model = "gpt-oss:120b-cloud".to_string();
        assert_eq!(brain.reach(BrainKind::Direct), Reach::Cloud);
        // As a fallback it gets only the question, like any cloud brain.
        brain.kind = BrainKind::Symbiont;
        brain.fallback = Some(BrainKind::Direct);
        assert!(brain.fallback_leaves_home());
        // The user's own word still wins.
        brain.direct.reach = Some(Reach::ThisComputer);
        assert_eq!(brain.reach(BrainKind::Direct), Reach::ThisComputer);
        // The same goes for a model on the user's own server.
        brain.server.base_url = "http://gpu-box:11434/v1".to_string();
        brain.server.model = "glm-5:cloud".to_string();
        assert_eq!(brain.server.reach(), Reach::Cloud);
    }

    #[test]
    fn reach_and_cloud_fallback_are_read_from_the_file() {
        let config: Config = toml::from_str(
            "[brain]\ncloud_fallback = \"never\"\n\
             [brain.direct]\nreach = \"my-server\"\n\
             [brain.codex]\nreach = \"this-computer\"\n",
        )
        .unwrap();
        assert_eq!(config.brain.cloud_fallback, CloudFallback::Never);
        assert_eq!(config.brain.direct.reach, Some(Reach::MyServer));
        assert_eq!(config.brain.reach(BrainKind::Codex), Reach::ThisComputer);
        // Unset, nothing new is written to the file.
        let text = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(!text.contains("reach"), "{text}");
        assert!(text.contains("cloud_fallback = \"just-the-question\""));
    }

    #[test]
    fn a_bad_model_in_the_file_is_reported() {
        let mut config = Config::default();
        config.brain.codex.model = Some("-x".to_string());
        let error = config.validate().unwrap_err().to_string();
        assert!(error.contains("brain.codex.model"), "{error}");
    }

    #[test]
    fn round_trips_through_toml() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("config.toml");
        let mut config = Config::default();
        config.bot.name = "Pixel".to_string();
        config.bot.born = NaiveDate::from_ymd_opt(2026, 12, 5);
        config.memory.vaults.push(Vault {
            path: PathBuf::from("/home/sam/Notes"),
            write: true,
        });
        config.voice.stt_model = Some(PathBuf::from("/models/ggml-small.bin"));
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
        // Characters count, not bytes.
        assert!(validate_name(&"x".repeat(32)).is_ok());
        assert!(validate_name(&"é".repeat(32)).is_ok());
        assert!(validate_name("Señor Bot 2").is_ok());

        let mut config = Config::default();
        config.brain.fallback = Some(config.brain.kind);
        assert!(config.validate().is_err());

        let mut config = Config::default();
        config.voice.silence_seconds = 0.0;
        assert!(config.validate().is_err());
        let mut config = Config::default();
        config.voice.wake_threshold = 1.5;
        assert!(config.validate().is_err());
        let mut config = Config::default();
        config.voice.talk_over_level = -0.1;
        assert!(config.validate().is_err());

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "[bot]\nname = 7\n").unwrap();
        assert!(matches!(
            Config::load(&path),
            Err(ConfigError::Parse { .. })
        ));
    }

    #[test]
    fn unknown_settings_are_reported_not_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "[bot]\nname = \"Pip\"\nnmae = \"typo\"\nfuture_knob = 3\n\n\
             [later]\nx = 1\n\n\
             [[memory.vaults]]\npath = \"/notes\"\nfrom_later = true\n",
        )
        .unwrap();
        let (config, unknown) = Config::load_reporting(&path).unwrap();
        assert_eq!(config.bot.name, "Pip");
        assert_eq!(config.memory.vaults.len(), 1);
        assert_eq!(
            unknown,
            [
                "bot.nmae",
                "bot.future_knob",
                "later",
                "memory.vaults.0.from_later"
            ]
        );
        assert_eq!(Config::load(&path).unwrap(), config);

        fs::write(&path, "[bot]\nname = \"Pip\"\n").unwrap();
        assert!(Config::load_reporting(&path).unwrap().1.is_empty());
    }

    #[test]
    fn saving_keeps_settings_this_build_does_not_know() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "[bot]\nname = \"Pip\"\nfuture_knob = 3\n\n[later]\nx = 1\n",
        )
        .unwrap();
        let mut config = Config::load(&path).unwrap();
        config.bot.name = "Pippa".to_string();
        config.save(&path).unwrap();

        let (again, unknown) = Config::load_reporting(&path).unwrap();
        assert_eq!(again.bot.name, "Pippa");
        assert_eq!(unknown, ["bot.future_knob", "later"]);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("future_knob = 3"), "{text}");
    }

    #[test]
    fn brain_kind_parses_from_text() {
        assert_eq!(
            "claude-code".parse::<BrainKind>().unwrap(),
            BrainKind::ClaudeCode
        );
        assert!("gpt".parse::<BrainKind>().is_err());
    }
    #[test]
    fn numbers_are_saved_the_way_they_were_typed() {
        let text = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(text.contains("temperature = 0.7\n"), "{text}");
        assert!(text.contains("speech_level = 0.02\n"), "{text}");
        assert!(text.contains("silence_seconds = 0.8\n"), "{text}");
        assert!(text.contains("talk_over_level = 0.02\n"), "{text}");
        assert!(!text.contains("99999"), "{text}");
        assert!(!text.contains("00000"), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back, Config::default());
    }

    #[test]
    fn picks_up_a_model_chosen_while_running() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let running = Config::default();
        running.save(&path).unwrap();

        let mut on_disk = running.clone();
        on_disk
            .brain
            .set_model(BrainKind::ClaudeCode, "sonnet")
            .unwrap();
        on_disk.brain.kind = BrainKind::Codex;
        on_disk.save(&path).unwrap();
        let current = running.with_live_changes(&path);
        assert_eq!(current.brain.model(BrainKind::ClaudeCode), "sonnet");
        // Which brain answers waits for a restart.
        assert_eq!(current.brain.kind, running.brain.kind);
    }

    #[test]
    fn an_older_file_without_models_asks_claude_code_for_haiku() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        // The brain part of a file written before models could be chosen.
        let mut old = toml::to_string_pretty(&Config::default()).unwrap();
        old = old
            .replace("model = \"haiku\"\n", "")
            .replace("model = \"\"\n", "");
        assert!(!old.contains("model = \"haiku\""), "{old}");
        fs::write(&path, old).unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.brain.claude_code.model, None);
        assert_eq!(config.brain.model(BrainKind::ClaudeCode), "haiku");
    }

    #[test]
    fn picks_up_vaults_added_while_running() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut running = Config::default();
        running.bot.name = "Pixel".to_string();
        running.save(&path).unwrap();
        assert!(matches!(running.with_live_changes(&path), Cow::Borrowed(_)));

        // `alwaysbot notes add` changes the file, and also another setting.
        let mut on_disk = running.clone();
        on_disk.memory.vaults.push(Vault {
            path: dir.path().to_path_buf(),
            write: true,
        });
        on_disk.bot.name = "Nova".to_string();
        on_disk.save(&path).unwrap();
        let current = running.with_live_changes(&path);
        assert_eq!(current.memory.vaults, on_disk.memory.vaults);
        // Only the note settings change; the rest waits for a restart.
        assert_eq!(current.bot.name, "Pixel");

        // A broken file keeps what is running.
        fs::write(&path, "not = [valid").unwrap();
        assert!(running.with_live_changes(&path).memory.vaults.is_empty());
    }

    #[test]
    fn text_only_is_saved_without_touching_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut config = Config::default();
        config.bot.name = "Pixel".to_string();
        config.save(&path).unwrap();
        assert!(!Config::load(&path).unwrap().voice.text_only);

        assert!(Config::save_text_only(&path, true).unwrap());
        assert!(!Config::save_text_only(&path, true).unwrap(), "already on");
        let loaded = Config::load(&path).unwrap();
        assert!(loaded.voice.text_only);
        assert_eq!(loaded.bot.name, "Pixel");

        assert!(Config::save_text_only(&path, false).unwrap());
        assert!(!Config::load(&path).unwrap().voice.text_only);
    }
}
