//! The settings window's view of the configuration: the handful of things
//! people change, as plain text and switches. Everything else stays as it is
//! in the configuration file.

use std::path::{Path, PathBuf};
use std::str::FromStr;

use alwaysbot_core::brief::{BriefConfig, CalendarFrom, MailFrom};
use alwaysbot_core::character;
use alwaysbot_core::config::{
    validate_model, BrainConfig, BrainKind, CloudFallback, Config, DirectConfig, VoiceEngine,
};
use alwaysbot_core::dnd::QuietHours;
use alwaysbot_core::endpoints::{self, AgentPreset, DirectTarget};
use alwaysbot_core::hours::{self, ClockChoice};
use alwaysbot_core::keys::{self, CloudProvider};
use alwaysbot_core::look;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::permissions::{self, Preset};
use alwaysbot_core::persona::Persona;
use alwaysbot_core::roam::PetSize;
use alwaysbot_core::sheet_style;
use alwaysbot_core::units::{self, UnitsChoice};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub name: String,
    pub personality: String,
    pub easter_eggs: bool,
    /// Where the user is, for the weather and other local questions.
    pub location: String,
    /// Measurement units: `auto`, `metric`, `imperial` or `uk`.
    #[serde(default = "auto_units")]
    pub units: String,
    /// How clock times are written: `auto`, `12h` or `24h`.
    #[serde(default = "auto_clock")]
    pub clock: String,
    /// Keep listening after a reply.
    pub follow_up: bool,
    /// How long it listens after a spoken reply, in seconds; 0 for not at
    /// all.
    #[serde(default = "usual_follow_up")]
    pub follow_up_seconds: f32,
    pub brain: String,
    /// The brain to try when the main one is not running; empty for none.
    pub fallback: String,
    /// What a fallback in the cloud is sent: `just-the-question`,
    /// `everything` or `never`.
    #[serde(default)]
    pub cloud_fallback: String,
    /// When memory is tidied while the user is away: `local`, `always` or
    /// `off`.
    #[serde(default)]
    pub memory_tidy: String,
    /// A tidy-up only suggests; nothing goes until the user says so.
    #[serde(default = "on")]
    pub memory_tidy_ask: bool,
    /// Address and model for the `direct` brain.
    pub direct_url: String,
    pub direct_model: String,
    /// A new API key for the cloud service at `direct_url`; empty keeps the
    /// saved one. Never read back from the configuration.
    #[serde(default)]
    pub direct_key: String,
    /// The user's own server, used while `brain` is `my-server`.
    #[serde(default)]
    pub server_url: String,
    #[serde(default)]
    pub server_model: String,
    /// The personal agent's model name (OpenClaw's agent), used while
    /// `brain` is `openclaw` or `hermes`.
    #[serde(default)]
    pub agent_model: String,
    /// The model each coding agent brain asks for; empty for the agent's
    /// own default.
    #[serde(default)]
    pub claude_code_model: String,
    #[serde(default)]
    pub codex_model: String,
    #[serde(default)]
    pub cursor_model: String,
    /// Claude Code keeps one conversation the user can open with
    /// `claude --resume` in its folder. Off by default.
    #[serde(default)]
    pub claude_code_keep_session: bool,
    /// The folder Claude Code runs in; empty for the default (the home
    /// folder, or AlwaysBot's own `claude-code` folder while it keeps a
    /// conversation).
    #[serde(default)]
    pub claude_code_folder: String,
    #[serde(default)]
    pub opencode_model: String,
    /// Text-only chat: no microphone and no spoken replies.
    #[serde(default)]
    pub text_only: bool,
    pub voice_engine: String,
    /// The voice's name on the speech server.
    pub voice_name: String,
    /// The Piper voice file; empty for the default one.
    pub piper_voice: String,
    /// Microphone and speakers; empty for the system default.
    pub microphone: String,
    pub speakers: String,
    pub language: String,
    /// A second language the user speaks; empty for none.
    #[serde(default)]
    pub second_language: String,
    /// The Piper voice for the second language; empty for the usual voice.
    #[serde(default)]
    pub second_voice: String,
    pub wake_threshold: f32,
    /// How long a pause ends what the user says, in seconds.
    pub pause_seconds: f32,
    /// Answer right after a short pause when a request is clearly whole.
    #[serde(default)]
    pub quick_finish: bool,
    /// Begin on an answer while the user pauses.
    #[serde(default = "on")]
    pub start_early: bool,
    /// Names and words to expect, comma separated.
    #[serde(default)]
    pub hearing_words: String,
    /// Take the bot's own voice out of the microphone's sound.
    pub echo_cancel: bool,
    /// Talking over the bot interrupts it.
    pub talk_over: bool,
    /// Mute while the user is on a call.
    pub mute_during_calls: bool,
    /// Over a video, answers to typed questions are only shown.
    #[serde(default = "on")]
    pub quiet_during_video: bool,
    /// A surer wake word while music or a video plays.
    #[serde(default = "on")]
    pub stricter_wake_during_media: bool,
    /// Double-check the wake word with speech recognition.
    #[serde(default = "on")]
    pub check_wake_word: bool,
    /// Check that what is heard without the wake word was meant for it.
    #[serde(default = "on")]
    pub check_follow_up: bool,
    /// Pause the music while it listens and answers.
    #[serde(default = "on")]
    pub pause_music_on_wake: bool,
    /// The song and its buttons under the pet's chat.
    #[serde(default = "on")]
    pub now_playing: bool,
    /// Tell the brain what plays.
    #[serde(default)]
    pub share_now_playing: bool,
    pub hotkey: String,
    /// The key that hands the selected text to the bot.
    #[serde(default)]
    pub selection_hotkey: String,
    /// Daily do-not-disturb periods, such as "22:00-07:00, 13:00-14:00".
    pub quiet_hours: String,
    /// The pet's character pack.
    #[serde(default)]
    pub character: String,
    /// How lively the pet is, 1 (calm) to 5 (lively).
    #[serde(default = "usual_liveliness")]
    pub pet_activity: u8,
    /// The pet's little surprises: ta-da, fast rides, laps, tricks.
    #[serde(default = "on")]
    pub pet_surprises: bool,
    /// The pet's big stunts across the screen: the rope swing, the flag,
    /// the cannon, the zip line, the balloon, the helicopter
    /// backpack and the shower.
    #[serde(default = "on")]
    pub pet_stunts: bool,
    /// Now and then another of the user's characters visits.
    #[serde(default = "on")]
    pub pet_visitors: bool,
    /// The pet comes and goes in a puff of smoke.
    #[serde(default = "on")]
    pub pet_puff: bool,
    /// The pet sweats while the computer works hard.
    #[serde(default = "on")]
    pub pet_sweat: bool,
    /// The pet dances now and then while music plays.
    #[serde(default = "on")]
    pub pet_music: bool,
    /// The pet settles down to watch while a video plays.
    #[serde(default = "on")]
    pub pet_video: bool,
    /// Touch commands: stroke, poke, shake to stop, flick away, tuck in.
    #[serde(default = "on")]
    pub pet_gestures: bool,
    /// Long answers open on the Info Sheet.
    #[serde(default = "on")]
    pub info_sheet: bool,
    /// A tiling desktop may tile the canvas.
    #[serde(default)]
    pub canvas_tiling: bool,
    /// How big the pet is drawn: small, medium or large.
    #[serde(default = "medium")]
    pub pet_size: String,
    /// After how many quiet minutes the pet's chat hides; 0 is never.
    #[serde(default)]
    pub pet_chat_hide_minutes: u8,
    /// Light, dark or `system` (as the desktop is set).
    #[serde(default = "system")]
    pub theme: String,
    /// The chat's accent: a preset's name or `character`.
    #[serde(default = "character_accent")]
    pub accent: String,
    /// The Info Sheet's style: a style's name or `character`.
    #[serde(default = "character_accent")]
    pub sheet: String,
    /// Clipboard help ("explain what I copied"); it asks before reading.
    #[serde(default = "on")]
    pub clipboard_help: bool,
    /// Screenshot questions ("what is this error?"); each one asks first.
    #[serde(default = "on")]
    pub screen_questions: bool,
    /// A model for pictures on the direct brain's server; empty for its
    /// own.
    #[serde(default)]
    pub vision_model: String,
    /// Notice desktop notifications.
    #[serde(default)]
    pub notifications: bool,
    /// Let coding agents show cards, say lines and ask through the bot.
    #[serde(default)]
    pub agent_calls: bool,
    /// Programs whose notifications are never looked at, comma separated.
    #[serde(default)]
    pub notification_ignore: String,
    /// Which monitor the pet lives on: `follow`, `primary` or a name.
    #[serde(default = "follow")]
    pub pet_monitor: String,
    /// `follow` (every workspace) or `stay` (one workspace).
    #[serde(default = "follow")]
    pub pet_workspace: String,
    /// Look for a newer release once a day.
    #[serde(default = "on")]
    pub updates_check: bool,
    /// `beta` or `stable`.
    #[serde(default = "usual_channel")]
    pub updates_channel: String,
    /// The morning brief (`[brief]`): on, when, which days (comma
    /// separated), what goes in, and the place for the weather.
    #[serde(default)]
    pub brief_enabled: bool,
    #[serde(default = "brief_time")]
    pub brief_time: String,
    #[serde(default = "brief_days")]
    pub brief_days: String,
    #[serde(default = "on")]
    pub brief_calendar: bool,
    #[serde(default = "on")]
    pub brief_weather: bool,
    #[serde(default = "on")]
    pub brief_reminders: bool,
    #[serde(default = "on")]
    pub brief_mail: bool,
    #[serde(default)]
    pub brief_location: String,
    /// The tools of programs on this computer (MCP) that list today's
    /// events and unread mail, by name; empty for none.
    #[serde(default)]
    pub brief_calendar_tool: String,
    #[serde(default)]
    pub brief_mail_tool: String,
    /// Where calendar and mail come from (`calendar_from`, `mail_from`):
    /// empty for "the one set up", or files/link/tool and
    /// folder/notmuch/imap/tool.
    #[serde(default)]
    pub brief_calendar_from: String,
    #[serde(default)]
    pub brief_calendar_files: String,
    #[serde(default)]
    pub brief_mail_from: String,
    #[serde(default)]
    pub brief_mail_folder: String,
    #[serde(default)]
    pub brief_notmuch_query: String,
    #[serde(default)]
    pub brief_imap_server: String,
    #[serde(default)]
    pub brief_imap_user: String,
    #[serde(default)]
    pub brief_imap_folder: String,
    /// A newly typed private calendar link and IMAP password: saved to
    /// `keys.env`, never to the configuration, and never sent back to the
    /// window.
    #[serde(default)]
    pub brief_calendar_link: String,
    #[serde(default)]
    pub brief_imap_password: String,
    /// Whether a link and a password are saved already (shown, not edited).
    #[serde(default)]
    pub brief_link_saved: bool,
    #[serde(default)]
    pub brief_password_saved: bool,
    /// The permissions preset of the Symbiont project: a preset's name,
    /// `custom` for a policy edited by hand, or empty when there is no
    /// project yet. Not part of the configuration file.
    #[serde(default)]
    pub permissions: String,
    /// Start at login: AlwaysBot's XDG autostart entry, or its start line
    /// in the Hyprland or Sway configuration. Not part of the configuration
    /// file.
    #[serde(default)]
    pub autostart: bool,
}

fn brief_time() -> String {
    alwaysbot_core::brief::BriefConfig::default().time
}

fn brief_days() -> String {
    alwaysbot_core::brief::BriefConfig::default()
        .days
        .join(", ")
}

fn system() -> String {
    look::ThemeChoice::System.as_str().to_string()
}

fn auto_units() -> String {
    UnitsChoice::Auto.as_str().to_string()
}

fn auto_clock() -> String {
    ClockChoice::Auto.as_str().to_string()
}

/// What "Automatic" means here for the clock, for the settings window:
/// such as "12-hour (3:40 PM), from this computer's time zone".
pub fn automatic_clock() -> String {
    let (hours, why) = hours::automatic();
    format!("{}, {why}", hours.label())
}

/// What "Automatic" means here, for the settings window: such as "US
/// (miles, inches, °F), from where you are".
pub fn automatic_units(location: &str) -> String {
    let (system, why) = units::resolve(UnitsChoice::Auto, location, &units::Hints::from_system());
    format!("{}, {why}", system.label())
}

fn medium() -> String {
    PetSize::Medium.as_str().to_string()
}

fn character_accent() -> String {
    look::CHARACTER.to_string()
}

fn on() -> bool {
    true
}

fn usual_follow_up() -> f32 {
    alwaysbot_core::config::VoiceConfig::default().follow_up_seconds
}

/// The longest follow-up window the settings window offers.
const MAX_FOLLOW_UP_SECONDS: f32 = 30.0;
fn follow() -> String {
    "follow".to_string()
}

fn usual_channel() -> String {
    alwaysbot_core::update::Channel::default()
        .as_str()
        .to_string()
}

fn usual_liveliness() -> u8 {
    alwaysbot_core::roam::Liveliness::default().level()
}

/// What the permissions picker shows for a hand-edited policy.
pub const CUSTOM_PERMISSIONS: &str = "custom";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PersonaChoice {
    pub name: &'static str,
    pub summary: &'static str,
    pub personality: &'static str,
}

/// One entry of a picker: what is saved and what the user reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

impl Choice {
    fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

/// An accent the window offers, with the color of its swatch in each
/// theme.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccentChoice {
    pub value: String,
    pub label: String,
    pub dark: String,
    pub light: String,
}

/// The accents: the character's own color first, then the presets.
fn accent_choices() -> Vec<AccentChoice> {
    let mut choices = vec![AccentChoice {
        value: look::CHARACTER.to_string(),
        label: "The character's color".to_string(),
        // The page fills these in for the character being looked at.
        dark: String::new(),
        light: String::new(),
    }];
    choices.extend(look::PRESETS.iter().map(|preset| {
        let palette = look::palette(preset.seed, preset.seed);
        AccentChoice {
            value: preset.id.to_string(),
            label: preset.label.to_string(),
            dark: palette.dark.accent,
            light: palette.light.accent,
        }
    }));
    choices
}

/// The Info Sheet styles: the character's own first, then each style.
fn sheet_choices() -> Vec<Choice> {
    let mut choices = vec![Choice::new(sheet_style::CHARACTER, "The character's style")];
    choices.extend(
        sheet_style::STYLES
            .iter()
            .map(|style| Choice::new(style.id, style.label)),
    );
    choices
}

/// What the window's pickers offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Choices {
    pub autostart_supported: bool,
    /// Light, dark or as the desktop is set.
    pub themes: Vec<Choice>,
    pub pet_sizes: Vec<Choice>,
    pub accents: Vec<AccentChoice>,
    /// Info Sheet styles: the character's own first, then each style.
    pub sheets: Vec<Choice>,
    /// What can answer: the brains, then the user's own server and the
    /// personal agents, which the `direct` brain talks to.
    pub main_brains: Vec<&'static str>,
    /// What can stand in when the main brain is not running.
    pub brains: Vec<&'static str>,
    /// Models offered for each coding agent brain. Others can be typed in.
    pub claude_code_models: Vec<Choice>,
    pub codex_models: Vec<Choice>,
    pub cursor_models: Vec<Choice>,
    pub opencode_models: Vec<Choice>,
    pub voice_engines: Vec<&'static str>,
    pub personas: Vec<PersonaChoice>,
    /// Voices of the speech server.
    pub voices: Vec<Choice>,
    /// Whether `voices` came from the running server or is the usual set.
    pub voices_from_server: bool,
    pub piper_voices: Vec<Choice>,
    pub microphones: Vec<Choice>,
    pub speakers: Vec<Choice>,
    /// The sound server that decides which devices are used, when one runs.
    pub sound_server: Option<&'static str>,
    /// Says that a sound card named directly in the file will be replaced
    /// by the system default on saving, and why.
    pub device_notice: Option<String>,
    pub languages: Vec<Choice>,
    /// The second language: none, or one of the languages.
    pub second_languages: Vec<Choice>,
    /// Piper voices for the second language; the first entry is the usual
    /// voice.
    pub second_voices: Vec<Choice>,
    /// The permissions presets; empty when there is no Symbiont project.
    pub permissions: Vec<Choice>,
    /// The character packs: built-in ones, then the user's.
    pub characters: Vec<Choice>,
    /// For each pack, who made it and under what license.
    pub character_details: Vec<Choice>,
    /// The folder for the user's own packs, and packs there that failed
    /// their checks, with why.
    pub characters_folder: String,
    pub broken_characters: Vec<Choice>,
    /// Cloud services the direct brain can use with an API key.
    pub services: Vec<crate::services::Service>,
    /// Privacy and cost notes for brains outside this computer.
    pub notes: crate::services::Notes,
}

/// The brains the settings offer. Symbiont confines its tools with Linux
/// kernel features, so on other systems it is only listed while the file
/// already names it.
fn offered_brains(config: &Config) -> Vec<&'static str> {
    let in_use =
        [Some(config.brain.kind), config.brain.fallback].contains(&Some(BrainKind::Symbiont));
    BrainKind::ALL
        .iter()
        .filter(|kind| {
            **kind != BrainKind::Symbiont || alwaysbot_core::symbiont_setup::supported() || in_use
        })
        .map(|kind| kind.as_str())
        .collect()
}

/// The brain picker's value for the user's own server.
pub const MY_SERVER: &str = "my-server";

/// The brain picker's value for a paid model service (OpenAI, Anthropic,
/// OpenRouter) with the user's API key: the `direct` brain at the
/// service's address.
pub const API: &str = "api";

/// What the brain picker offers: a model on this computer, a paid API,
/// the user's own server, then the other brains and the personal agents.
fn main_brains(config: &Config) -> Vec<&'static str> {
    let mut brains: Vec<&'static str> = vec![BrainKind::Direct.as_str(), API, MY_SERVER];
    brains.extend(
        offered_brains(config)
            .into_iter()
            .filter(|kind| *kind != BrainKind::Direct.as_str()),
    );
    brains.extend(AgentPreset::ALL.iter().map(|preset| preset.as_str()));
    brains
}

/// The models offered for a coding agent.
fn model_choices(kind: BrainKind) -> Vec<Choice> {
    kind.suggested_models()
        .iter()
        .map(|model| Choice::new(model.name, model.label))
        .collect()
}

/// Kokoro's English voices, for when no server is running to ask.
const USUAL_VOICES: [&str; 28] = [
    "af_heart",
    "af_bella",
    "af_nicole",
    "af_aoede",
    "af_kore",
    "af_sarah",
    "af_nova",
    "af_sky",
    "af_alloy",
    "af_jessica",
    "af_river",
    "am_michael",
    "am_fenrir",
    "am_puck",
    "am_echo",
    "am_eric",
    "am_liam",
    "am_onyx",
    "am_adam",
    "am_santa",
    "bf_emma",
    "bf_isabella",
    "bf_alice",
    "bf_lily",
    "bm_george",
    "bm_fable",
    "bm_lewis",
    "bm_daniel",
];

/// Languages Whisper understands that people most often ask for.
const LANGUAGES: [(&str, &str); 24] = [
    ("en", "English"),
    ("de", "German"),
    ("es", "Spanish"),
    ("fr", "French"),
    ("it", "Italian"),
    ("pt", "Portuguese"),
    ("nl", "Dutch"),
    ("sv", "Swedish"),
    ("da", "Danish"),
    ("no", "Norwegian"),
    ("fi", "Finnish"),
    ("pl", "Polish"),
    ("cs", "Czech"),
    ("uk", "Ukrainian"),
    ("ru", "Russian"),
    ("tr", "Turkish"),
    ("el", "Greek"),
    ("he", "Hebrew"),
    ("ar", "Arabic"),
    ("hi", "Hindi"),
    ("zh", "Chinese"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("id", "Indonesian"),
];

fn capitalised(word: &str) -> String {
    let mut letters = word.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

/// A Kokoro voice id as a name: `af_heart` is "Heart (American, female)".
/// Ids that do not follow Kokoro's pattern are shown as they are.
pub fn voice_label(id: &str) -> String {
    let Some((prefix, name)) = id.split_once('_') else {
        return id.to_string();
    };
    let mut letters = prefix.chars();
    let (Some(language), Some(gender), None) = (letters.next(), letters.next(), letters.next())
    else {
        return id.to_string();
    };
    let language = match language {
        'a' => "American",
        'b' => "British",
        'e' => "Spanish",
        'f' => "French",
        'h' => "Hindi",
        'i' => "Italian",
        'j' => "Japanese",
        'p' => "Portuguese",
        'z' => "Chinese",
        _ => return id.to_string(),
    };
    let gender = match gender {
        'f' => "female",
        'm' => "male",
        _ => return id.to_string(),
    };
    if name.is_empty() {
        return id.to_string();
    }
    let name: Vec<String> = name.split('_').map(capitalised).collect();
    format!("{} ({language}, {gender})", name.join(" "))
}

/// A Piper voice file as a name: `en_US-lessac-medium.onnx` is
/// "Lessac (en_US, medium)".
pub fn piper_label(file: &Path) -> String {
    let stem = file
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let parts: Vec<&str> = stem.split('-').collect();
    match parts.as_slice() {
        [language, name, quality] if !name.is_empty() => {
            let name: Vec<String> = name.split('_').map(capitalised).collect();
            format!("{} ({language}, {quality})", name.join(" "))
        }
        _ if stem == "voice" => "Default voice".to_string(),
        _ => stem,
    }
}

/// Makes sure the value in use can be seen in its picker, even when it is
/// not among the choices found (a device that is unplugged, say).
fn with_current(
    mut choices: Vec<Choice>,
    current: &str,
    label: impl FnOnce() -> String,
) -> Vec<Choice> {
    if !choices.iter().any(|choice| choice.value == current) {
        choices.push(Choice::new(current, label()));
    }
    choices
}

fn voice_choices(ids: &[String], current: &str) -> Vec<Choice> {
    let choices = ids
        .iter()
        .map(|id| Choice::new(id, voice_label(id)))
        .collect();
    with_current(choices, current, || voice_label(current))
}

fn piper_choices(default: &Path, found: Vec<PathBuf>, current: &str) -> Vec<Choice> {
    let mut choices = vec![Choice::new("", piper_label(default))];
    for file in found {
        if file != default {
            choices.push(Choice::new(file.to_string_lossy(), piper_label(&file)));
        }
    }
    with_current(choices, current, || piper_label(Path::new(current)))
}

/// The entries of a device picker. With a sound server (`shared`), a sound
/// card named directly in the file is left out, so the picker shows the
/// system default and saving puts that back: such a name takes the device
/// away from the sound server and every other program.
fn device_choices(
    devices: &[alwaysbot_audio::devices::AudioDevice],
    current: &str,
    shared: bool,
) -> Vec<Choice> {
    let mut choices = vec![Choice::new("", alwaysbot_audio::devices::SYSTEM_DEFAULT)];
    choices.extend(
        devices
            .iter()
            .filter(|device| !device.name.is_empty())
            .map(|device| Choice::new(&device.name, &device.label)),
    );
    // The configuration may name a device the readable way.
    if choices
        .iter()
        .any(|choice| choice.label.eq_ignore_ascii_case(current))
    {
        return choices;
    }
    if shared && alwaysbot_audio::devices::addresses_card(current) {
        return choices;
    }
    with_current(choices, current, || {
        format!("{current} (may not be available)")
    })
}

/// The notice for sound cards named directly while a sound server runs.
/// Words written comma separated, or one per line, as a list without
/// empty entries.
fn words_list(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .map(|word| word.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|word| !word.is_empty())
        .collect()
}

fn card_notice(server: &str, voice: &alwaysbot_core::config::VoiceConfig) -> Option<String> {
    let named: Vec<&str> = [
        voice.input_device.as_deref(),
        voice.output_device.as_deref(),
    ]
    .into_iter()
    .flatten()
    .filter(|name| alwaysbot_audio::devices::addresses_card(name))
    .collect();
    if named.is_empty() {
        return None;
    }
    Some(format!(
        "Your configuration names {} directly. That takes the device away from {server}, so \
         other programs lose it and AlwaysBot cannot use it twice. Saving sets it back to the \
         system default; choose the device in your desktop's sound settings instead.",
        named.join(" and ")
    ))
}

/// The value a device picker shows for what the configuration holds.
fn device_value(choices: &[Choice], configured: &str) -> String {
    choices
        .iter()
        .find(|choice| choice.value == configured || choice.label.eq_ignore_ascii_case(configured))
        // Left out on purpose (see `device_choices`): the system default.
        .map_or_else(String::new, |choice| choice.value.clone())
}

fn language_choices(current: &str) -> Vec<Choice> {
    let choices = LANGUAGES
        .iter()
        .map(|(code, name)| Choice::new(*code, *name))
        .collect();
    with_current(choices, current, || current.to_string())
}

fn second_language_choices(current: &str) -> Vec<Choice> {
    let mut choices = vec![Choice::new("", "None")];
    choices.extend(
        language_choices(current)
            .into_iter()
            .filter(|c| !c.value.is_empty()),
    );
    choices
}

/// Voices for the second language: the usual one, then each Piper voice
/// found, by its file name so the configuration stays short.
fn second_voice_choices(found: Vec<PathBuf>, current: &str) -> Vec<Choice> {
    let mut choices = vec![Choice::new("", "The usual voice")];
    for file in found {
        if let Some(name) = file.file_name() {
            choices.push(Choice::new(name.to_string_lossy(), piper_label(&file)));
        }
    }
    with_current(choices, current, || piper_label(Path::new(current)))
}

fn permission_choices(project: &Path) -> Vec<Choice> {
    if !project.join("symbiont.toml").exists() {
        return Vec::new();
    }
    let label = |preset: Preset| {
        let name = match preset {
            Preset::Open => "Open",
            Preset::Ask => "Ask first",
            Preset::Locked => "Locked",
        };
        format!("{name}: {}", preset.describe())
    };
    let choices = Preset::ALL
        .into_iter()
        .map(|preset| Choice::new(preset.name(), label(preset)))
        .collect();
    let current = permissions::current(project).map_or(CUSTOM_PERMISSIONS, Preset::name);
    with_current(choices, current, || {
        "Your own policy (policies/alwaysbot.cedar was edited)".to_string()
    })
}

/// Writes or removes the autostart entry in `folder` so that it matches
/// `wanted`; `program` is what the entry starts. Says whether it changed
/// anything. An entry AlwaysBot did not write is left alone.
pub fn apply_autostart_in(folder: &Path, wanted: bool, program: &Path) -> Result<bool, String> {
    use alwaysbot_core::autostart::{self, Status};
    match (wanted, autostart::status(folder)) {
        (true, Status::On { .. }) | (false, Status::Off | Status::Other) => Ok(false),
        (true, _) => autostart::enable(folder, program)
            .map(|()| true)
            .map_err(|e| format!("could not set up starting at login: {e}")),
        (false, Status::On { .. }) => {
            autostart::disable(folder).map_err(|e| format!("could not stop starting at login: {e}"))
        }
    }
}

/// [`apply_autostart_in`] for this user, starting this program (or the
/// AppImage it runs from).
pub fn apply_autostart(wanted: bool) -> Result<bool, String> {
    // Saving unrelated preferences visits this switch too. There is nothing
    // to remove where we cannot install a login entry.
    if let Some(reason) = alwaysbot_core::autostart::unsupported() {
        return if wanted {
            Err(reason.into())
        } else {
            Ok(false)
        };
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let program = alwaysbot_core::autostart::program_for(&exe);
    // Hyprland and Sway start what their own configuration says.
    if let Some(compositor) = alwaysbot_core::autostart::Compositor::of_session() {
        let path = compositor.config().ok_or(
            "neither XDG_CONFIG_HOME nor HOME is set, so there is no configuration folder",
        )?;
        return alwaysbot_core::autostart::set_compositor_line(&path, compositor, wanted, &program)
            .map_err(|e| format!("could not change starting at login: {e}"));
    }
    let folder = alwaysbot_core::autostart::folder()
        .ok_or(alwaysbot_core::autostart::unsupported().unwrap_or(
            "neither XDG_CONFIG_HOME nor HOME is set, so there is no autostart folder",
        ))?;
    apply_autostart_in(&folder, wanted, &program)
}

/// The permissions in the Symbiont project, as the picker names them.
pub fn current_permissions(paths: &Paths) -> String {
    let project = paths.symbiont();
    if !project.join("symbiont.toml").exists() {
        return String::new();
    }
    permissions::current(&project)
        .map_or(CUSTOM_PERMISSIONS, Preset::name)
        .to_string()
}

/// Switches the Symbiont project to the chosen preset when it changed.
/// Returns whether it did. A hand-edited policy stays as it is until a
/// preset is chosen.
pub fn apply_permissions(paths: &Paths, chosen: &str) -> Result<bool, String> {
    let chosen = chosen.trim();
    if chosen.is_empty() || chosen == CUSTOM_PERMISSIONS || chosen == current_permissions(paths) {
        return Ok(false);
    }
    let preset = Preset::from_str(chosen).map_err(|e| e.to_string())?;
    let project = paths.symbiont();
    if !project.join("symbiont.toml").exists() {
        return Err(alwaysbot_core::symbiont_setup::Readiness::here()
            .no_project("permissions belong to the Symbiont project"));
    }
    permissions::apply(&project, preset).map_err(|e| e.to_string())?;
    Ok(true)
}

/// A line about a pack: what it is, who made it and its license.
fn character_detail(pack: &character::Pack) -> String {
    let manifest = &pack.manifest;
    let mut line = manifest.description.trim().to_string();
    if !line.is_empty() && !line.ends_with('.') {
        line.push('.');
    }
    if !line.is_empty() {
        line.push(' ');
    }
    line.push_str(&format!(
        "By {}, {}.",
        manifest.author.trim(),
        manifest.license.trim()
    ));
    line
}

struct CharacterChoices {
    choices: Vec<Choice>,
    details: Vec<Choice>,
    broken: Vec<Choice>,
}

/// The character picker's lists, the same fields as in [`Choices`], for
/// refilling the picker after a pack was added or removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CharacterList {
    pub characters: Vec<Choice>,
    pub character_details: Vec<Choice>,
    pub characters_folder: String,
    pub broken_characters: Vec<Choice>,
}

impl CharacterList {
    pub fn gather(paths: &Paths, current: &str) -> Self {
        let lists = character_choices(paths, current);
        Self {
            characters: lists.choices,
            character_details: lists.details,
            characters_folder: character::user_folder(paths).to_string_lossy().into_owned(),
            broken_characters: lists.broken,
        }
    }
}

fn character_choices(paths: &Paths, current: &str) -> CharacterChoices {
    let (packs, broken) = character::available(paths);
    let details = packs
        .iter()
        .map(|pack| Choice::new(&pack.id, character_detail(pack)))
        .collect();
    let from_store = alwaysbot_core::store::installed(paths);
    let choices = packs
        .iter()
        .map(|pack| {
            let mine = if pack.built_in {
                ""
            } else if from_store.contains_key(&pack.id) {
                " (from the store)"
            } else {
                " (yours)"
            };
            Choice::new(&pack.id, format!("{}{mine}", pack.manifest.name))
        })
        .collect();
    let broken = broken
        .into_iter()
        .map(|broken| {
            let name = broken
                .folder
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            Choice::new(name, broken.problems.to_string())
        })
        .collect();
    let choices = with_current(choices, current, || {
        format!("{current} (missing; the robot shows instead)")
    });
    CharacterChoices {
        choices,
        details,
        broken,
    }
}

/// The `.onnx` files in a folder, sorted.
fn onnx_files(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "onnx"))
        .collect();
    files.sort();
    files
}

impl Choices {
    /// Looks at what this computer offers: its sound devices, the speech
    /// server's voices and the Piper voices that were downloaded.
    pub fn gather(paths: &Paths, config: &Config) -> Self {
        let voice = &config.voice;
        let from_server = alwaysbot_audio::server::voices(&voice.server);
        let voices_from_server = from_server.is_some();
        let ids =
            from_server.unwrap_or_else(|| USUAL_VOICES.iter().map(|id| id.to_string()).collect());
        let default_piper = paths.home.join("models").join("voice.onnx");
        let piper = voice
            .voice_model
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default();
        let devices = alwaysbot_audio::devices::list();
        let characters = character_choices(paths, &config.bot.character);
        Self {
            pet_sizes: vec![
                Choice::new("small", "Small"),
                Choice::new("medium", "Medium"),
                Choice::new("large", "Large"),
            ],
            autostart_supported: alwaysbot_core::autostart::unsupported().is_none(),
            themes: vec![
                Choice::new("system", "As the desktop is set"),
                Choice::new("light", "Light"),
                Choice::new("dark", "Dark"),
            ],
            accents: accent_choices(),
            sheets: sheet_choices(),
            main_brains: main_brains(config),
            brains: offered_brains(config),
            claude_code_models: model_choices(BrainKind::ClaudeCode),
            codex_models: model_choices(BrainKind::Codex),
            cursor_models: model_choices(BrainKind::Cursor),
            opencode_models: model_choices(BrainKind::OpenCode),
            voice_engines: VoiceEngine::ALL.iter().map(|e| e.as_str()).collect(),
            personas: Persona::ALL
                .iter()
                .map(|persona| PersonaChoice {
                    name: persona.as_str(),
                    summary: persona.summary(),
                    personality: persona.personality(),
                })
                .collect(),
            voices: voice_choices(&ids, &voice.server.voice),
            voices_from_server,
            piper_voices: piper_choices(
                &default_piper,
                onnx_files(&paths.home.join("models")),
                &piper,
            ),
            microphones: device_choices(
                &devices.inputs,
                voice.input_device.as_deref().unwrap_or_default(),
                devices.sound_server.is_some(),
            ),
            speakers: device_choices(
                &devices.outputs,
                voice.output_device.as_deref().unwrap_or_default(),
                devices.sound_server.is_some(),
            ),
            device_notice: devices
                .sound_server
                .and_then(|server| card_notice(server, voice)),
            sound_server: devices.sound_server,
            languages: language_choices(&voice.language),
            second_languages: second_language_choices(&voice.second_language),
            second_voices: second_voice_choices(
                onnx_files(&paths.home.join("models")),
                &voice
                    .second_voice
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            ),
            permissions: permission_choices(&paths.symbiont()),
            characters: characters.choices,
            character_details: characters.details,
            characters_folder: character::user_folder(paths).to_string_lossy().into_owned(),
            broken_characters: characters.broken,
            services: crate::services::all(),
            notes: crate::services::notes(),
        }
    }
}

impl Settings {
    /// Points the device pickers at the entries that stand for what the
    /// configuration names, which may be a device's readable name.
    pub fn matched_to(mut self, choices: &Choices) -> Self {
        self.microphone = device_value(&choices.microphones, &self.microphone);
        self.speakers = device_value(&choices.speakers, &self.speakers);
        self
    }

    /// The settings to save from a window that was filled with `loaded`
    /// and now shows `self`: what the user changed in the window, and for
    /// everything else what `current` (the saved configuration as it is now)
    /// says. So a model picked in another window since this one opened is
    /// kept, not written back to the old one.
    pub fn edits_over(&self, loaded: &Settings, current: &Settings) -> Result<Settings, String> {
        let as_map = |settings: &Settings| match serde_json::to_value(settings) {
            Ok(serde_json::Value::Object(map)) => Ok(map),
            Ok(_) => Err("the settings are not a table".to_string()),
            Err(e) => Err(e.to_string()),
        };
        let (edited, loaded) = (as_map(self)?, as_map(loaded)?);
        let mut merged = as_map(current)?;
        for (key, value) in edited {
            if loaded.get(&key) != Some(&value) {
                merged.insert(key, value);
            }
        }
        serde_json::from_value(serde_json::Value::Object(merged)).map_err(|e| e.to_string())
    }

    /// Saves a newly typed API key for the cloud service at `direct_url`.
    /// Call after [`Settings::apply`] accepted the settings.
    pub fn save_direct_key(&self) -> Result<(), String> {
        let key = self.direct_key.trim();
        if key.is_empty() {
            return Ok(());
        }
        let provider = CloudProvider::by_url(&self.direct_url)
            .ok_or("an API key is only kept for OpenAI, Anthropic and OpenRouter")?;
        crate::services::save_key(provider, key)
    }

    pub fn from_config(config: &Config) -> Self {
        let quiet_hours: Vec<String> = config
            .dnd
            .quiet_hours
            .iter()
            .map(|hours| format!("{}-{}", hours.start, hours.end))
            .collect();
        Self {
            name: config.bot.name.clone(),
            personality: config.bot.personality.clone(),
            easter_eggs: config.bot.easter_eggs,
            location: config.bot.location.clone(),
            units: config.bot.units.as_str().to_string(),
            clock: config.bot.clock.as_str().to_string(),
            follow_up: config.bot.follow_up,
            follow_up_seconds: config.voice.follow_up_seconds,
            brain: match (config.brain.kind, config.brain.direct_target()) {
                (BrainKind::Direct, DirectTarget::MyServer) => MY_SERVER.to_string(),
                (BrainKind::Direct, DirectTarget::Agent(preset)) => preset.as_str().to_string(),
                (BrainKind::Direct, DirectTarget::Model)
                    if CloudProvider::by_url(&config.brain.direct.base_url).is_some() =>
                {
                    API.to_string()
                }
                (kind, _) => kind.as_str().to_string(),
            },
            fallback: config
                .brain
                .fallback
                .map(|kind| kind.as_str().to_string())
                .unwrap_or_default(),
            cloud_fallback: config.brain.cloud_fallback.as_str().to_string(),
            memory_tidy: config.memory.tidy.as_str().to_string(),
            memory_tidy_ask: config.memory.tidy_ask,
            direct_url: config.brain.direct.base_url.clone(),
            direct_model: config.brain.direct.model.clone(),
            direct_key: String::new(),
            server_url: config.brain.server.base_url.clone(),
            server_model: config.brain.server.model.clone(),
            agent_model: config.brain.agent.model.clone(),
            claude_code_model: config.brain.model(BrainKind::ClaudeCode).to_string(),
            codex_model: config.brain.model(BrainKind::Codex).to_string(),
            cursor_model: config.brain.model(BrainKind::Cursor).to_string(),
            claude_code_keep_session: config.brain.claude_code.keep_session,
            claude_code_folder: config
                .brain
                .claude_code
                .folder
                .as_ref()
                .map(|folder| folder.to_string_lossy().into_owned())
                .unwrap_or_default(),
            opencode_model: config.brain.model(BrainKind::OpenCode).to_string(),
            voice_engine: config.voice.engine.as_str().to_string(),
            voice_name: config.voice.server.voice.clone(),
            piper_voice: config
                .voice
                .voice_model
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default(),
            microphone: config.voice.input_device.clone().unwrap_or_default(),
            speakers: config.voice.output_device.clone().unwrap_or_default(),
            language: config.voice.language.clone(),
            second_language: config.voice.second_language.clone(),
            second_voice: config
                .voice
                .second_voice
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default(),
            wake_threshold: config.voice.wake_threshold,
            pause_seconds: config.voice.silence_seconds,
            quick_finish: config.voice.quick_finish,
            start_early: config.voice.start_early,
            hearing_words: config.voice.words.join(", "),
            echo_cancel: config.voice.echo_cancel,
            talk_over: config.voice.talk_over,
            mute_during_calls: config.voice.mute_during_calls,
            quiet_during_video: config.voice.quiet_during_video,
            stricter_wake_during_media: config.voice.stricter_wake_during_media,
            check_wake_word: config.voice.check_wake_word,
            check_follow_up: config.voice.check_follow_up,
            pause_music_on_wake: config.voice.pause_music_on_wake,
            now_playing: config.voice.now_playing,
            share_now_playing: config.voice.share_now_playing,
            text_only: config.voice.text_only,
            hotkey: config.voice.hotkey.clone(),
            selection_hotkey: config.voice.selection_hotkey.clone(),
            quiet_hours: quiet_hours.join(", "),
            character: config.bot.character.clone(),
            pet_activity: config.bot.pet_activity,
            pet_surprises: config.bot.pet_surprises,
            pet_stunts: config.bot.pet_stunts,
            pet_visitors: config.bot.pet_visitors,
            pet_puff: config.bot.pet_puff,
            pet_sweat: config.bot.pet_sweat,
            pet_music: config.bot.pet_music,
            pet_video: config.bot.pet_video,
            pet_gestures: config.bot.pet_gestures,
            info_sheet: config.bot.info_sheet,
            canvas_tiling: config.bot.canvas_tiling,
            pet_size: config.bot.pet_size.as_str().to_string(),
            pet_chat_hide_minutes: config.bot.pet_chat_minutes(),
            theme: config.bot.theme.as_str().to_string(),
            accent: config.bot.accent.clone(),
            sheet: config.bot.sheet.clone(),
            clipboard_help: config.clipboard.enabled,
            screen_questions: config.screenshot.enabled,
            vision_model: config.screenshot.vision_model.clone(),
            notifications: config.notifications.enabled,
            agent_calls: config.agent_calls.enabled,
            notification_ignore: config.notifications.ignore.join(", "),
            pet_monitor: config.pet.monitor.clone(),
            pet_workspace: config.pet.workspace.as_str().to_string(),
            updates_check: config.updates.check,
            updates_channel: config.updates.channel.as_str().to_string(),
            brief_enabled: config.brief.enabled,
            brief_time: config.brief.time.clone(),
            brief_days: config.brief.days.join(", "),
            brief_calendar: config.brief.sources.calendar,
            brief_weather: config.brief.sources.weather,
            brief_reminders: config.brief.sources.reminders,
            brief_mail: config.brief.sources.mail,
            brief_location: config.brief.location.clone(),
            brief_calendar_tool: config.brief.calendar_tool.clone(),
            brief_mail_tool: config.brief.mail_tool.clone(),
            brief_calendar_from: config.brief.calendar_from.as_str().to_string(),
            brief_calendar_files: config.brief.calendar_files.clone(),
            brief_mail_from: config.brief.mail_from.as_str().to_string(),
            brief_mail_folder: config.brief.mail_folder.clone(),
            brief_notmuch_query: config.brief.notmuch_query.clone(),
            brief_imap_server: config.brief.imap_server.clone(),
            brief_imap_user: config.brief.imap_user.clone(),
            brief_imap_folder: config.brief.imap_folder.clone(),
            brief_calendar_link: String::new(),
            brief_imap_password: String::new(),
            brief_link_saved: false,
            brief_password_saved: false,
            permissions: String::new(),
            autostart: false,
        }
    }

    /// Adds what lives outside the configuration file.
    pub fn with_permissions(mut self, paths: &Paths) -> Self {
        self.permissions = current_permissions(paths);
        self.autostart = alwaysbot_core::autostart::is_on();
        self
    }

    /// Writes the settings into `config`. Nothing is changed when any of
    /// them is not acceptable; the error says which and why.
    pub fn apply(&self, config: &mut Config) -> Result<(), String> {
        let mut next = config.clone();

        next.bot.name = self.name.trim().to_string();
        let personality = self.personality.trim();
        if personality.is_empty() {
            return Err("the personality is empty; describe how the bot should behave".to_string());
        }
        next.bot.personality = personality.to_string();
        next.bot.easter_eggs = self.easter_eggs;
        next.bot.location = self.location.trim().to_string();
        next.bot.units = UnitsChoice::parse(&self.units).ok_or_else(|| {
            format!(
                "'{}' is not auto, metric, imperial or uk",
                self.units.trim()
            )
        })?;
        next.bot.clock = ClockChoice::parse(&self.clock)
            .ok_or_else(|| format!("'{}' is not auto, 12h or 24h", self.clock.trim()))?;
        next.bot.follow_up = self.follow_up;

        self.apply_brain(&mut next.brain)?;
        next.brain.fallback = match self.fallback.trim() {
            "" => None,
            kind => Some(BrainKind::from_str(kind).map_err(|e| e.to_string())?),
        };
        next.brain.cloud_fallback = match self.cloud_fallback.trim() {
            "" => CloudFallback::default(),
            choice => CloudFallback::from_str(choice).map_err(|e| e.to_string())?,
        };
        next.memory.tidy = match self.memory_tidy.trim() {
            "" => alwaysbot_core::config::TidyMode::default(),
            choice => alwaysbot_core::config::TidyMode::parse(choice)
                .ok_or_else(|| format!("unknown memory tidy choice “{choice}”"))?,
        };
        let url = self.direct_url.trim();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err("the model address must start with http:// or https://".to_string());
        }
        if url != config.brain.direct.base_url
            && config.brain.direct.api_key_env == alwaysbot_brain::unsloth::KEY_VAR
        {
            // The token is Unsloth's alone.
            next.brain.direct.api_key_env.clear();
        }
        next.brain.direct.base_url = url.to_string();
        let model = self.direct_model.trim();
        if model.is_empty() {
            return Err("the model name is empty".to_string());
        }
        next.brain.direct.model = model.to_string();
        let was = CloudProvider::by_url(&config.brain.direct.base_url);
        match CloudProvider::by_url(url) {
            Some(provider) => {
                if was != Some(provider) {
                    next.brain.direct.api_key_env = provider.key_var.to_string();
                    // The service's own default; some newer models refuse
                    // any other.
                    next.brain.direct.temperature = 1.0;
                }
                let uses_direct =
                    [Some(next.brain.kind), next.brain.fallback].contains(&Some(BrainKind::Direct));
                if uses_direct
                    && self.direct_key.trim().is_empty()
                    && keys::lookup(&next.brain.direct.api_key_env).is_none()
                {
                    return Err(format!("paste your {} API key", provider.name));
                }
            }
            None if was.is_some() => {
                next.brain.direct.api_key_env.clear();
                next.brain.direct.temperature = DirectConfig::default().temperature;
            }
            None => {}
        }
        for (kind, model) in [
            (BrainKind::ClaudeCode, &self.claude_code_model),
            (BrainKind::Codex, &self.codex_model),
            (BrainKind::Cursor, &self.cursor_model),
            (BrainKind::OpenCode, &self.opencode_model),
        ] {
            next.brain
                .set_model(kind, model)
                .map_err(|e| format!("{} model: {e}", kind.as_str()))?;
        }
        next.brain.claude_code.keep_session = self.claude_code_keep_session;
        next.brain.claude_code.folder = match self.claude_code_folder.trim() {
            "" => None,
            folder => {
                let path = PathBuf::from(folder);
                if !folder.starts_with("~/") && !path.is_absolute() {
                    return Err(format!(
                        "Claude Code folder: give a full path such as ~/alwaysbot, not '{folder}'"
                    ));
                }
                let changed = next.brain.claude_code.folder.as_ref() != Some(&path);
                if changed && !alwaysbot_core::paths::expand_home(folder).is_dir() {
                    return Err(format!("Claude Code folder: {folder} does not exist"));
                }
                Some(path)
            }
        };

        next.voice.engine = VoiceEngine::ALL
            .into_iter()
            .find(|engine| engine.as_str() == self.voice_engine)
            .ok_or_else(|| format!("unknown voice engine '{}'", self.voice_engine))?;
        let voice = self.voice_name.trim();
        if voice.is_empty() {
            return Err("the voice name is empty".to_string());
        }
        next.voice.server.voice = voice.to_string();
        let chosen = |text: &str| Some(text.trim().to_string()).filter(|text| !text.is_empty());
        next.voice.voice_model = chosen(&self.piper_voice).map(PathBuf::from);
        next.voice.input_device = chosen(&self.microphone);
        next.voice.output_device = chosen(&self.speakers);
        let language = self.language.trim();
        if language.is_empty() {
            return Err("the language is empty; use a code such as en".to_string());
        }
        next.voice.language = language.to_string();
        let second = self.second_language.trim();
        if !second.is_empty() && !alwaysbot_core::languages::code_ok(second) {
            return Err(format!("'{second}' is not a language code such as de"));
        }
        // The same language twice is no second language.
        next.voice.second_language = if second == language {
            String::new()
        } else {
            second.to_string()
        };
        next.voice.second_voice = chosen(&self.second_voice).map(PathBuf::from);
        next.voice.wake_threshold = self.wake_threshold;
        if !(0.3..=3.0).contains(&self.pause_seconds) {
            return Err("the pause before answering must be between 0.3 and 3 seconds".to_string());
        }
        next.voice.silence_seconds = self.pause_seconds;
        if !(0.0..=MAX_FOLLOW_UP_SECONDS).contains(&self.follow_up_seconds) {
            return Err(format!(
                "listening after a reply must be between 0 and {MAX_FOLLOW_UP_SECONDS} seconds"
            ));
        }
        next.voice.follow_up_seconds = self.follow_up_seconds;
        next.voice.quick_finish = self.quick_finish;
        next.voice.start_early = self.start_early;
        next.voice.words = words_list(&self.hearing_words);
        next.voice.echo_cancel = self.echo_cancel;
        next.voice.talk_over = self.talk_over;
        next.voice.mute_during_calls = self.mute_during_calls;
        next.voice.quiet_during_video = self.quiet_during_video;
        next.voice.stricter_wake_during_media = self.stricter_wake_during_media;
        next.voice.check_wake_word = self.check_wake_word;
        next.voice.check_follow_up = self.check_follow_up;
        next.voice.pause_music_on_wake = self.pause_music_on_wake;
        next.voice.now_playing = self.now_playing;
        next.voice.share_now_playing = self.share_now_playing;
        next.voice.text_only = self.text_only;
        next.voice.hotkey = self.hotkey.trim().to_string();
        next.voice.selection_hotkey = self.selection_hotkey.trim().to_string();

        next.dnd.quiet_hours = parse_quiet_hours(&self.quiet_hours)?;

        let character = self.character.trim();
        if !character.is_empty() {
            if !character::id_ok(character) {
                return Err(format!("'{character}' is not a character pack's name"));
            }
            next.bot.character = character.to_string();
        }
        use alwaysbot_core::roam::Liveliness;
        if !(Liveliness::CALMEST..=Liveliness::LIVELIEST).contains(&self.pet_activity) {
            return Err(format!(
                "the pet's activity must be from {} to {}",
                Liveliness::CALMEST,
                Liveliness::LIVELIEST
            ));
        }
        next.bot.pet_activity = self.pet_activity;
        next.bot.pet_surprises = self.pet_surprises;
        next.bot.pet_stunts = self.pet_stunts;
        next.bot.pet_visitors = self.pet_visitors;
        next.bot.pet_puff = self.pet_puff;
        next.memory.tidy_ask = self.memory_tidy_ask;
        next.bot.pet_sweat = self.pet_sweat;
        next.bot.pet_music = self.pet_music;
        next.bot.pet_video = self.pet_video;
        next.bot.pet_gestures = self.pet_gestures;
        next.bot.info_sheet = self.info_sheet;
        next.bot.canvas_tiling = self.canvas_tiling;
        next.bot.pet_size = PetSize::parse(self.pet_size.trim())
            .ok_or_else(|| format!("'{}' is not small, medium or large", self.pet_size))?;
        let most = alwaysbot_core::config::MAX_CHAT_HIDE_MINUTES;
        if self.pet_chat_hide_minutes > most {
            return Err(format!("hiding the chat must be after 0 to {most} minutes"));
        }
        next.bot.pet_chat_hide_minutes = self.pet_chat_hide_minutes;

        next.bot.theme = look::ThemeChoice::parse(self.theme.trim())
            .ok_or_else(|| format!("'{}' is not light, dark or system", self.theme))?;
        let accent = self.accent.trim();
        // A name from a newer version stays as it is until the user picks
        // another.
        if !look::accent_ok(accent) && accent != config.bot.accent {
            return Err(format!("'{accent}' is not one of the accent colors"));
        }
        next.bot.accent = accent.to_string();
        let sheet = self.sheet.trim();
        if !sheet_style::choice_ok(sheet) && sheet != config.bot.sheet {
            return Err(format!("'{sheet}' is not one of the Info Sheet styles"));
        }
        next.bot.sheet = sheet.to_string();

        next.clipboard.enabled = self.clipboard_help;
        next.screenshot.enabled = self.screen_questions;
        let vision = self.vision_model.trim();
        if vision.starts_with('-') || vision.chars().any(char::is_whitespace) {
            return Err(format!("'{vision}' is not a model name"));
        }
        next.screenshot.vision_model = vision.to_string();
        next.notifications.enabled = self.notifications;
        next.agent_calls.enabled = self.agent_calls;
        next.notifications.ignore = words_list(&self.notification_ignore);
        next.pet.monitor = match self.pet_monitor.trim() {
            "" => "follow".to_string(),
            monitor => monitor.to_string(),
        };
        next.pet.workspace = alwaysbot_core::placement::WorkspaceChoice::parse(&self.pet_workspace)
            .ok_or_else(|| format!("'{}' is not follow or stay", self.pet_workspace))?;
        next.updates.check = self.updates_check;
        next.updates.channel = alwaysbot_core::update::Channel::parse(&self.updates_channel)
            .ok_or_else(|| format!("'{}' is not beta or stable", self.updates_channel))?;
        next.brief.enabled = self.brief_enabled;
        next.brief.time = self.brief_time.trim().to_string();
        next.brief.days = words_list(&self.brief_days)
            .into_iter()
            .map(|day| day.to_lowercase())
            .collect();
        next.brief.sources = alwaysbot_core::brief::BriefSources {
            calendar: self.brief_calendar,
            weather: self.brief_weather,
            reminders: self.brief_reminders,
            mail: self.brief_mail,
        };
        next.brief.location = self.brief_location.trim().to_string();
        next.brief.calendar_tool = self.brief_calendar_tool.trim().to_string();
        next.brief.mail_tool = self.brief_mail_tool.trim().to_string();
        self.apply_brief_sources(&mut next.brief)?;

        next.validate().map_err(|e| e.to_string())?;
        *config = next;
        Ok(())
    }
}

impl Settings {
    /// Where the brief's calendar and mail come from.
    fn apply_brief_sources(&self, brief: &mut BriefConfig) -> Result<(), String> {
        brief.calendar_from = CalendarFrom::parse(&self.brief_calendar_from)
            .ok_or_else(|| format!("'{}' is not a calendar source", self.brief_calendar_from))?;
        brief.mail_from = MailFrom::parse(&self.brief_mail_from)
            .ok_or_else(|| format!("'{}' is not a mail source", self.brief_mail_from))?;
        brief.calendar_files = self.brief_calendar_files.trim().to_string();
        brief.mail_folder = self.brief_mail_folder.trim().to_string();
        brief.notmuch_query = self.brief_notmuch_query.trim().to_string();
        brief.imap_server = self.brief_imap_server.trim().to_string();
        brief.imap_user = self.brief_imap_user.trim().to_string();
        brief.imap_folder = self.brief_imap_folder.trim().to_string();
        if !self.brief_calendar_link.trim().is_empty() {
            alwaysbot_core::brief::calendar_link(&self.brief_calendar_link)
                .map_err(|e| format!("Private calendar link: {e}"))?;
        }
        if self.brief_imap_password.chars().any(char::is_control) {
            return Err("The mail password must be one line".to_string());
        }
        Ok(())
    }

    /// Marks which of the brief's secrets are saved in `home`.
    pub fn with_brief_secrets(mut self, home: &Path) -> Self {
        use alwaysbot_core::brief::{CALENDAR_LINK_VAR, IMAP_PASSWORD_VAR};
        self.brief_link_saved = keys::lookup_in(home, CALENDAR_LINK_VAR).is_some();
        self.brief_password_saved = keys::lookup_in(home, IMAP_PASSWORD_VAR).is_some();
        self
    }

    /// Saves a newly typed private link and mail password to `keys.env` in
    /// `home`. Call after [`Settings::apply`] accepted the settings.
    pub fn save_brief_secrets(&self, home: &Path) -> Result<(), String> {
        use alwaysbot_core::brief::{CALENDAR_LINK_VAR, IMAP_PASSWORD_VAR};
        let link = self.brief_calendar_link.trim();
        if !link.is_empty() {
            keys::save_secret(home, CALENDAR_LINK_VAR, link)
                .map_err(|e| format!("The private link could not be saved: {e}"))?;
        }
        let password = self.brief_imap_password.trim();
        if !password.is_empty() {
            keys::save_secret(home, IMAP_PASSWORD_VAR, password)
                .map_err(|e| format!("The mail password could not be saved: {e}"))?;
        }
        Ok(())
    }

    /// The brain picker: a brain, the user's own server or a personal
    /// agent. The last two are the `direct` brain answering elsewhere.
    fn apply_brain(&self, brain: &mut BrainConfig) -> Result<(), String> {
        let chosen = self.brain.trim();
        if chosen == MY_SERVER {
            let base_url =
                endpoints::server_base_url(&self.server_url).map_err(|e| e.to_string())?;
            let model = self.server_model.trim();
            if model.is_empty() {
                return Err("pick your server's model; Test lists them".to_string());
            }
            validate_model(model).map_err(|e| e.to_string())?;
            if base_url != brain.server.base_url {
                brain.server.reach = None;
            }
            brain.kind = BrainKind::Direct;
            brain.agent.on = false;
            brain.server.on = true;
            brain.server.base_url = base_url;
            brain.server.model = model.to_string();
            return Ok(());
        }
        if chosen == API {
            if CloudProvider::by_url(&self.direct_url).is_none() {
                return Err("pick OpenAI, Anthropic or OpenRouter under Service".to_string());
            }
            brain.kind = BrainKind::Direct;
            brain.server.on = false;
            brain.agent.on = false;
            return Ok(());
        }
        if let Ok(preset) = AgentPreset::from_str(chosen) {
            let same = brain.agent.preset == preset;
            brain.kind = BrainKind::Direct;
            brain.agent.choose(preset);
            let model = self.agent_model.trim();
            if same && !model.is_empty() {
                let model = preset.model_for(model);
                validate_model(&model).map_err(|e| e.to_string())?;
                brain.agent.model = model;
            }
            return Ok(());
        }
        brain.kind = BrainKind::from_str(chosen).map_err(|e| e.to_string())?;
        if brain.kind == BrainKind::Direct {
            brain.server.on = false;
            brain.agent.on = false;
        }
        Ok(())
    }
}

/// What the Test button found at the user's server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServerFound {
    /// The address that will be saved, ending in `/v1`.
    pub base_url: String,
    /// One line for the window, such as "Ollama answers at ... (my server)".
    pub summary: String,
    pub models: Vec<Choice>,
}

/// Asks the server the user typed for its models.
pub async fn test_server(address: &str, key_env: &str) -> Result<ServerFound, String> {
    let base_url = endpoints::server_base_url(address).map_err(|e| e.to_string())?;
    let found = alwaysbot_brain::myserver::check(&base_url, key_env)
        .await
        .map_err(|e| e.to_string())?;
    Ok(server_found(found))
}

fn server_found(found: alwaysbot_brain::myserver::ServerCheck) -> ServerFound {
    let count = match found.models.len() {
        0 => "no chat models yet".to_string(),
        1 => "1 model".to_string(),
        n => format!("{n} models"),
    };
    ServerFound {
        summary: format!(
            "{} answers at {}, {count}. Answers will be labeled \"{}\".",
            found.api.label(),
            found.base_url,
            found.reach.label()
        ),
        base_url: found.base_url,
        models: found
            .models
            .iter()
            .map(|model| {
                let label = match model.size {
                    Some(bytes) => format!("{} ({:.1} GB)", model.name, bytes as f64 / 1e9),
                    None => model.name.clone(),
                };
                Choice::new(&model.name, label)
            })
            .collect(),
    }
}

fn parse_quiet_hours(text: &str) -> Result<Vec<QuietHours>, String> {
    text.split([',', ';', '\n'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (start, end) = part
                .split_once('-')
                .ok_or_else(|| format!("'{part}' is not a period; write it like 22:00-07:00"))?;
            let hours = QuietHours {
                start: start.trim().to_string(),
                end: end.trim().to_string(),
            };
            hours.validate()?;
            Ok(hours)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_through_the_configuration() {
        let mut config = Config::default();
        config.dnd.quiet_hours = vec![QuietHours {
            start: "22:00".to_string(),
            end: "07:00".to_string(),
        }];
        let before = config.clone();
        let settings = Settings::from_config(&config);
        assert_eq!(settings.quiet_hours, "22:00-07:00");
        assert_eq!(settings.fallback, "");
        settings.apply(&mut config).unwrap();
        assert_eq!(config, before);
    }

    #[test]
    fn what_the_bot_may_look_at_is_switched_here() {
        let mut config = Config::default();
        let mut settings = Settings::from_config(&config);
        assert!(settings.clipboard_help && settings.screen_questions);
        assert!(
            !settings.notifications,
            "notifications are off unless turned on"
        );
        assert!(!settings.agent_calls, "agents cannot call until allowed");
        settings.agent_calls = true;
        settings.notifications = true;
        settings.notification_ignore = "Spotify, Steam ,".to_string();
        settings.vision_model = " qwen2.5vl:7b ".to_string();
        settings.clipboard_help = false;
        settings.apply(&mut config).unwrap();
        assert!(config.agent_calls.enabled);
        assert!(config.notifications.enabled);
        assert_eq!(config.notifications.ignore, ["Spotify", "Steam"]);
        assert_eq!(config.screenshot.vision_model, "qwen2.5vl:7b");
        assert!(!config.clipboard.enabled);
        settings.vision_model = "--help".to_string();
        assert!(settings.apply(&mut config).is_err());
    }

    #[test]
    fn the_pet_placement_and_updates_are_set() {
        let mut config = Config::default();
        let mut settings = Settings::from_config(&config);
        assert_eq!(
            (
                settings.pet_monitor.as_str(),
                settings.pet_workspace.as_str()
            ),
            ("follow", "follow")
        );
        settings.pet_monitor = "DP-2".to_string();
        settings.pet_workspace = "stay".to_string();
        settings.updates_check = false;
        settings.updates_channel = "stable".to_string();
        settings.apply(&mut config).unwrap();
        assert_eq!(config.pet.monitor, "DP-2");
        assert_eq!(
            config.pet.workspace,
            alwaysbot_core::placement::WorkspaceChoice::Stay
        );
        assert!(!config.updates.check);
        settings.pet_workspace = "sometimes".to_string();
        assert!(settings.apply(&mut config).is_err());
    }

    #[test]
    fn a_paid_api_is_its_own_choice_in_the_brain_picker() {
        let brains = main_brains(&Config::default());
        assert_eq!(&brains[..3], &["direct", API, MY_SERVER]);
        assert_eq!(brains.iter().filter(|b| **b == "direct").count(), 1);

        let mut config = Config::default();
        let mut settings = Settings::from_config(&config);
        assert_eq!(settings.brain, "direct");
        settings.brain = API.to_string();
        assert!(
            settings.apply(&mut config).is_err(),
            "no service picked yet"
        );
        settings.direct_url = "https://openrouter.ai/api/v1".to_string();
        settings.direct_model = "some/model".to_string();
        let applied = settings.apply_brain(&mut config.brain);
        assert!(applied.is_ok());
        assert_eq!(config.brain.kind, BrainKind::Direct);
        assert!(!config.brain.server.on && !config.brain.agent.on);

        config.brain.direct.base_url = "https://openrouter.ai/api/v1".to_string();
        assert_eq!(Settings::from_config(&config).brain, API);
        config.brain.direct.base_url = "http://127.0.0.1:11434/v1".to_string();
        assert_eq!(Settings::from_config(&config).brain, "direct");
    }

    #[test]
    fn the_brain_picker_offers_my_server_and_the_agents() {
        let brains = main_brains(&Config::default());
        assert!(brains.contains(&"direct"));
        for extra in ["my-server", "openclaw", "hermes"] {
            assert!(brains.contains(&extra), "{extra}");
        }

        let mut config = Config::default();
        let mut settings = Settings::from_config(&config);
        settings.brain = MY_SERVER.to_string();
        assert!(settings.apply(&mut config).is_err(), "no address yet");
        settings.server_url = "192.168.1.20".to_string();
        assert!(settings.apply(&mut config).is_err(), "no model yet");
        settings.server_model = "qwen3.8:27b".to_string();
        settings.apply(&mut config).unwrap();
        assert_eq!(config.brain.direct_target(), DirectTarget::MyServer);
        assert_eq!(config.brain.server.base_url, "http://192.168.1.20:11434/v1");
        let shown = Settings::from_config(&config);
        assert_eq!(shown.brain, "my-server");
        assert_eq!(shown.server_url, "http://192.168.1.20:11434/v1");

        let mut settings = shown;
        settings.brain = "openclaw".to_string();
        settings.apply(&mut config).unwrap();
        assert_eq!(
            config.brain.direct_target(),
            DirectTarget::Agent(AgentPreset::Openclaw)
        );
        let mut settings = Settings::from_config(&config);
        assert_eq!(settings.brain, "openclaw");
        settings.agent_model = "main".to_string();
        settings.apply(&mut config).unwrap();
        assert_eq!(config.brain.agent.model, "openclaw/main");

        // The plain model on this computer turns both off and keeps them.
        let mut settings = Settings::from_config(&config);
        settings.brain = "direct".to_string();
        settings.apply(&mut config).unwrap();
        assert_eq!(config.brain.direct_target(), DirectTarget::Model);
        assert_eq!(config.brain.server.model, "qwen3.8:27b");
        // Neither can stand in as the fallback.
        let mut settings = Settings::from_config(&config);
        settings.fallback = "my-server".to_string();
        assert!(settings.apply(&mut config).is_err());
    }

    #[test]
    fn the_test_button_shows_models_with_sizes() {
        use alwaysbot_core::endpoints::ListedModel;
        use alwaysbot_core::reach::Reach;
        let found = server_found(alwaysbot_brain::myserver::ServerCheck {
            base_url: "http://gpu-box:11434/v1".to_string(),
            api: alwaysbot_brain::myserver::ServerApi::Ollama,
            models: vec![ListedModel {
                name: "qwen3.8:27b".to_string(),
                size: Some(17_000_000_000),
            }],
            reach: Reach::MyServer,
        });
        assert_eq!(
            found.summary,
            "Ollama answers at http://gpu-box:11434/v1, 1 model. Answers will be labeled \"my server\"."
        );
        assert_eq!(found.models[0].label, "qwen3.8:27b (17.0 GB)");
    }

    #[test]
    fn the_morning_brief_is_set_here() {
        let mut config = Config::default();
        let mut settings = Settings::from_config(&config);
        assert!(!settings.brief_enabled, "off unless turned on");
        assert_eq!(settings.brief_days, "mon, tue, wed, thu, fri");
        settings.brief_enabled = true;
        settings.brief_time = " 07:15 ".to_string();
        settings.brief_days = "Sat, sun".to_string();
        settings.brief_mail = false;
        settings.brief_location = "Porto".to_string();
        settings.brief_mail_tool = " mcp_mail_list_unread ".to_string();
        settings.apply(&mut config).unwrap();
        assert!(config.brief.enabled && !config.brief.sources.mail);
        assert_eq!(config.brief.time, "07:15");
        assert_eq!(config.brief.days, ["sat", "sun"]);
        assert_eq!(config.brief.location, "Porto");
        assert_eq!(config.brief.mail_tool, "mcp_mail_list_unread");
        assert_eq!(config.brief.calendar_tool, "");
        settings.brief_time = "7 am".to_string();
        assert!(settings.apply(&mut config).is_err());
        assert_eq!(config.brief.time, "07:15", "a bad value changes nothing");
    }

    #[test]
    fn calendar_and_mail_sources_are_set_here_and_secrets_kept_apart() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        let mut settings = Settings::from_config(&config);
        settings.brief_calendar_from = "link".into();
        settings.brief_calendar_link = "webcal://cal.example.com/private/x.ics".into();
        settings.brief_mail_from = "imap".into();
        settings.brief_imap_server = " imap.example.com ".into();
        settings.brief_imap_user = "me@example.com".into();
        settings.brief_imap_password = "abcd efgh".into();
        settings.apply(&mut config).unwrap();
        settings.save_brief_secrets(dir.path()).unwrap();
        assert_eq!(config.brief.calendar_from, CalendarFrom::Link);
        assert_eq!(config.brief.mail_from, MailFrom::Imap);
        assert_eq!(config.brief.imap_server, "imap.example.com");
        let text = serde_json::to_string(&config).unwrap();
        assert!(
            !text.contains("private/x") && !text.contains("abcd"),
            "{text}"
        );
        let back = Settings::from_config(&config).with_brief_secrets(dir.path());
        assert!(back.brief_link_saved && back.brief_password_saved);
        assert!(back.brief_calendar_link.is_empty() && back.brief_imap_password.is_empty());
        assert_eq!(
            keys::lookup_in(dir.path(), alwaysbot_core::brief::IMAP_PASSWORD_VAR).as_deref(),
            Some("abcd efgh")
        );
        settings.brief_calendar_link = "http://example.com/x.ics".into();
        assert!(settings.apply(&mut config).is_err(), "https only");
        settings.brief_calendar_link.clear();
        settings.brief_mail_from = "pigeon".into();
        assert!(settings.apply(&mut config).is_err());
    }

    #[test]
    fn the_pet_extras_can_be_turned_off() {
        let mut config = Config::default();
        let mut settings = Settings::from_config(&config);
        assert!(settings.pet_surprises && settings.pet_stunts);
        settings.pet_stunts = false;
        settings.apply(&mut config).unwrap();
        assert!(!config.bot.pet_stunts && config.bot.pet_surprises);
        assert!(settings.pet_sweat);
        settings.pet_sweat = false;
        settings.apply(&mut config).unwrap();
        assert!(!config.bot.pet_sweat && config.bot.pet_surprises);
    }

    #[test]
    fn noticing_music_and_video_can_be_turned_off() {
        let mut config = Config::default();
        let mut settings = Settings::from_config(&config);
        assert!(settings.pet_music && settings.pet_video);
        assert!(settings.quiet_during_video && settings.stricter_wake_during_media);
        settings.pet_music = false;
        settings.quiet_during_video = false;
        settings.apply(&mut config).unwrap();
        assert!(!config.bot.pet_music && config.bot.pet_video);
        assert!(!config.voice.quiet_during_video && config.voice.stricter_wake_during_media);
    }

    #[test]
    fn a_name_longer_than_the_limit_is_refused() {
        let mut config = Config::default();
        let mut settings = Settings::from_config(&config);
        settings.name = "n".repeat(33);
        let error = settings.apply(&mut config).unwrap_err();
        assert!(error.contains("at most 32 characters"), "{error}");
        assert_eq!(config, Config::default());
        settings.name = "n".repeat(32);
        settings.apply(&mut config).unwrap();
        assert_eq!(config.bot.name, settings.name);
    }

    #[test]
    fn the_canvas_is_tiled_only_when_asked() {
        let mut config = Config::default();
        let mut settings = Settings::from_config(&config);
        assert!(!settings.canvas_tiling);
        settings.canvas_tiling = true;
        settings.apply(&mut config).unwrap();
        assert!(config.bot.canvas_tiling);
    }

    #[test]
    fn the_info_sheet_can_be_turned_off() {
        let mut config = Config::default();
        let mut settings = Settings::from_config(&config);
        assert!(settings.info_sheet);
        settings.info_sheet = false;
        settings.apply(&mut config).unwrap();
        assert!(!config.bot.info_sheet);
    }

    #[test]
    fn saving_keeps_a_model_picked_in_another_window() {
        let mut config = Config::default();
        config.brain.direct.model = "ornith-1.5:9b".to_string();
        let loaded = Settings::from_config(&config);
        let mut shown = loaded.clone();
        shown.name = "Buddy".to_string();

        // Meanwhile the welcome window switches the model.
        config.brain.direct.model = "gemma4:e4b".to_string();
        let current = Settings::from_config(&config);

        let saved = shown.edits_over(&loaded, &current).unwrap();
        saved.apply(&mut config).unwrap();
        assert_eq!(config.brain.direct.model, "gemma4:e4b");
        assert_eq!(config.bot.name, "Buddy");

        // A model chosen in this window still wins.
        let mut shown = loaded.clone();
        shown.direct_model = "qwen3:8b".to_string();
        let saved = shown.edits_over(&loaded, &current).unwrap();
        saved.apply(&mut config).unwrap();
        assert_eq!(config.brain.direct.model, "qwen3:8b");
    }

    #[test]
    fn changes_reach_the_configuration_and_leave_the_rest_alone() {
        let mut config = Config::default();
        config.memory.history_turns = 3;
        let mut settings = Settings::from_config(&config);
        settings.name = " Pixel ".to_string();
        settings.personality = "You are terse.".to_string();
        settings.location = " Lisbon, Portugal ".to_string();
        settings.units = "imperial".to_string();
        settings.clock = "24h".to_string();
        settings.brain = "direct".to_string();
        settings.fallback = "claude-code".to_string();
        settings.cloud_fallback = "never".to_string();
        settings.direct_model = "gemma4:e4b".to_string();
        settings.claude_code_model = "sonnet".to_string();
        settings.cursor_model = " my-model ".to_string();
        settings.voice_engine = "piper".to_string();
        settings.voice_name = "am_michael".to_string();
        settings.microphone = "plughw:CARD=Webcam,DEV=0".to_string();
        settings.piper_voice = "/voices/en_GB-alba-medium.onnx".to_string();
        settings.hotkey = String::new();
        settings.selection_hotkey = " ctrl+alt+q ".to_string();
        settings.echo_cancel = false;
        settings.text_only = true;
        settings.talk_over = false;
        settings.mute_during_calls = false;
        settings.quick_finish = true;
        settings.start_early = false;
        settings.hearing_words = " Hyprland,  Priya\nOllama , ,".to_string();
        settings.quiet_hours = "22:00 - 07:00; 13:00-14:00".to_string();
        settings.apply(&mut config).unwrap();

        assert_eq!(config.bot.name, "Pixel");
        assert_eq!(config.bot.personality, "You are terse.");
        assert_eq!(config.bot.location, "Lisbon, Portugal");
        assert_eq!(config.bot.units, UnitsChoice::Imperial);
        assert_eq!(config.bot.clock, ClockChoice::H24);
        assert_eq!(config.brain.kind, BrainKind::Direct);
        assert_eq!(config.brain.fallback, Some(BrainKind::ClaudeCode));
        assert_eq!(config.brain.cloud_fallback, CloudFallback::Never);
        assert_eq!(config.brain.direct.model, "gemma4:e4b");
        assert_eq!(config.brain.model(BrainKind::ClaudeCode), "sonnet");
        assert_eq!(config.brain.model(BrainKind::Codex), "");
        assert_eq!(config.brain.model(BrainKind::Cursor), "my-model");
        assert_eq!(config.voice.engine, VoiceEngine::Piper);
        assert_eq!(config.voice.server.voice, "am_michael");
        assert_eq!(
            config.voice.input_device.as_deref(),
            Some("plughw:CARD=Webcam,DEV=0")
        );
        assert_eq!(config.voice.output_device, None);
        assert_eq!(
            config.voice.voice_model,
            Some(PathBuf::from("/voices/en_GB-alba-medium.onnx"))
        );
        assert_eq!(config.voice.hotkey, "");
        assert_eq!(config.voice.selection_hotkey, "ctrl+alt+q");
        assert!(!config.voice.echo_cancel);
        assert!(config.voice.text_only);
        assert!(!config.voice.talk_over);
        assert!(!config.voice.mute_during_calls);
        assert!(config.voice.quick_finish);
        assert!(!config.voice.start_early);
        assert_eq!(config.voice.words, vec!["Hyprland", "Priya", "Ollama"]);
        assert_eq!(config.dnd.quiet_hours.len(), 2);
        assert_eq!(config.dnd.quiet_hours[0].end, "07:00");
        assert_eq!(config.memory.history_turns, 3);
    }

    #[test]
    fn the_follow_up_window_has_a_length_and_can_be_turned_off() {
        let mut config = Config::default();
        let mut settings = Settings::from_config(&config);
        assert_eq!(settings.follow_up_seconds, 8.0);
        settings.follow_up_seconds = 12.0;
        settings.apply(&mut config).unwrap();
        assert_eq!(config.voice.follow_up_seconds, 12.0);
        settings.follow_up_seconds = 0.0;
        settings.apply(&mut config).unwrap();
        assert_eq!(config.voice.follow_up_seconds, 0.0);
        for bad in [-1.0, 45.0, f32::NAN] {
            settings.follow_up_seconds = bad;
            let error = settings.apply(&mut config).unwrap_err();
            assert!(error.contains("listening after a reply"), "{error}");
        }
        // A window from an older version, without the field, gets the usual.
        let mut old = serde_json::to_value(Settings::from_config(&Config::default())).unwrap();
        old.as_object_mut().unwrap().remove("follow_up_seconds");
        let old: Settings = serde_json::from_value(old).unwrap();
        assert_eq!(old.follow_up_seconds, 8.0);
    }

    #[test]
    fn a_second_language_and_its_voice_are_saved() {
        let mut config = Config::default();
        let mut settings = Settings::from_config(&config);
        assert_eq!(settings.second_language, "");
        settings.second_language = "de".to_string();
        settings.second_voice = "de_DE-thorsten-medium.onnx".to_string();
        settings.apply(&mut config).unwrap();
        assert_eq!(config.voice.second_language, "de");
        assert_eq!(
            config.voice.second_voice,
            Some(PathBuf::from("de_DE-thorsten-medium.onnx"))
        );
        assert_eq!(
            Settings::from_config(&config).second_voice,
            "de_DE-thorsten-medium.onnx"
        );
        // Back to one language.
        settings.second_language = "en".to_string();
        settings.second_voice = String::new();
        settings.apply(&mut config).unwrap();
        assert_eq!(config.voice.second_language, "");
        assert_eq!(config.voice.second_voice, None);
        settings.second_language = "Deutsch".to_string();
        assert!(settings.apply(&mut config).unwrap_err().contains("Deutsch"));

        let voices = second_voice_choices(vec![PathBuf::from("/m/de_DE-thorsten-medium.onnx")], "");
        assert_eq!(voices[0].value, "");
        assert_eq!(voices[1].value, "de_DE-thorsten-medium.onnx");
        let languages = second_language_choices("");
        assert_eq!(languages[0].label, "None");
        assert!(languages.iter().any(|c| c.value == "de"));
    }

    #[test]
    fn a_bad_value_changes_nothing_and_says_why() {
        let config = Config::default();
        let reject = |change: fn(&mut Settings), expected: &str| {
            let mut settings = Settings::from_config(&config);
            change(&mut settings);
            let mut edited = config.clone();
            let error = settings.apply(&mut edited).unwrap_err();
            assert!(error.contains(expected), "{error}");
            assert_eq!(edited, config);
        };
        reject(|s| s.name = "  ".to_string(), "name");
        reject(|s| s.personality = String::new(), "personality");
        reject(|s| s.brain = "telepathy".to_string(), "unknown brain");
        reject(|s| s.fallback = s.brain.clone(), "fallback");
        reject(
            |s| s.cloud_fallback = "some".to_string(),
            "just-the-question",
        );
        reject(|s| s.direct_url = "localhost:11434".to_string(), "http://");
        reject(|s| s.codex_model = "--yolo".to_string(), "codex model");
        reject(
            |s| s.claude_code_model = "two words".to_string(),
            "model name",
        );
        reject(|s| s.voice_engine = "opera".to_string(), "voice engine");
        reject(|s| s.wake_threshold = 1.5, "wake_threshold");
        reject(|s| s.pause_seconds = 9.0, "pause before answering");
        reject(
            |s| s.units = "furlongs".to_string(),
            "metric, imperial or uk",
        );
        reject(|s| s.clock = "36h".to_string(), "auto, 12h or 24h");
        reject(|s| s.pet_activity = 0, "activity");
        reject(|s| s.pet_activity = 6, "activity");
        reject(|s| s.pet_chat_hide_minutes = 31, "0 to 30 minutes");
        reject(
            |s| s.pet_size = "huge".to_string(),
            "small, medium or large",
        );
        reject(|s| s.quiet_hours = "late".to_string(), "22:00-07:00");
        reject(|s| s.quiet_hours = "25:00-07:00".to_string(), "time of day");
    }

    #[test]
    fn the_chat_hides_after_the_chosen_minutes_or_never() {
        let mut config = Config::default();
        let mut settings = Settings::from_config(&config);
        assert_eq!(settings.pet_chat_hide_minutes, 0);
        settings.pet_chat_hide_minutes = 5;
        settings.apply(&mut config).unwrap();
        assert_eq!(config.bot.pet_chat_hide_minutes, 5);
        // More than the slider goes to, written by hand.
        config.bot.pet_chat_hide_minutes = 200;
        assert_eq!(Settings::from_config(&config).pet_chat_hide_minutes, 30);
    }

    #[test]
    fn voices_have_names_people_can_read() {
        assert_eq!(voice_label("af_heart"), "Heart (American, female)");
        assert_eq!(voice_label("bm_george"), "George (British, male)");
        assert_eq!(voice_label("jf_alpha"), "Alpha (Japanese, female)");
        assert_eq!(voice_label("alloy"), "alloy");
        assert_eq!(voice_label("my_voice"), "my_voice");
        assert_eq!(voice_label("xx_"), "xx_");
        for id in USUAL_VOICES {
            assert_ne!(voice_label(id), id);
        }
        assert_eq!(
            piper_label(Path::new("/m/en_US-lessac-medium.onnx")),
            "Lessac (en_US, medium)"
        );
        assert_eq!(piper_label(Path::new("/m/voice.onnx")), "Default voice");
        assert_eq!(piper_label(Path::new("/m/custom.onnx")), "custom");
    }

    #[test]
    fn pickers_always_show_the_value_in_use() {
        let ids = vec!["af_heart".to_string()];
        let voices = voice_choices(&ids, "zz_custom");
        assert_eq!(voices.len(), 2);
        assert_eq!(voices[1], Choice::new("zz_custom", "zz_custom"));
        assert_eq!(voice_choices(&ids, "af_heart").len(), 1);

        let languages = language_choices("cy");
        assert_eq!(languages[0], Choice::new("en", "English"));
        assert_eq!(languages.last().unwrap().value, "cy");

        let default = Path::new("/home/models/voice.onnx");
        let found = vec![
            PathBuf::from("/home/models/en_GB-alba-medium.onnx"),
            default.to_path_buf(),
        ];
        let piper = piper_choices(default, found, "");
        assert_eq!(piper[0], Choice::new("", "Default voice"));
        assert_eq!(piper[1].label, "Alba (en_GB, medium)");
        assert_eq!(piper.len(), 2);
    }

    #[test]
    fn devices_are_picked_by_readable_name() {
        use alwaysbot_audio::devices::AudioDevice;
        let devices = vec![
            AudioDevice {
                name: String::new(),
                label: "System default".to_string(),
            },
            AudioDevice {
                name: "plughw:CARD=Webcam,DEV=0".to_string(),
                label: "USB Webcam".to_string(),
            },
        ];
        let choices = device_choices(&devices, "", false);
        assert_eq!(choices[0], Choice::new("", "System default"));
        assert_eq!(
            choices[1],
            Choice::new("plughw:CARD=Webcam,DEV=0", "USB Webcam")
        );
        assert_eq!(choices.len(), 2);

        // A device named the readable way in the file selects its entry.
        let by_label = device_choices(&devices, "usb webcam", false);
        assert_eq!(by_label.len(), 2);
        assert_eq!(
            device_value(&by_label, "usb webcam"),
            "plughw:CARD=Webcam,DEV=0"
        );

        let gone = device_choices(&devices, "plughw:CARD=Old,DEV=0", false);
        assert_eq!(
            gone[2].label,
            "plughw:CARD=Old,DEV=0 (may not be available)"
        );
    }

    #[test]
    fn a_card_named_directly_is_not_kept_under_a_sound_server() {
        use alwaysbot_audio::devices::AudioDevice;
        let devices = vec![AudioDevice {
            name: String::new(),
            label: "System default".to_string(),
        }];
        let brio = "plughw:CARD=B101,DEV=0";
        let choices = device_choices(&devices, brio, true);
        assert_eq!(choices, [Choice::new("", "System default")]);
        // The picker shows the default, so saving writes it back.
        assert_eq!(device_value(&choices, brio), "");
        // Other names are still kept.
        assert_eq!(device_choices(&devices, "pulse", true).len(), 2);

        let voice = alwaysbot_core::config::VoiceConfig {
            input_device: Some(brio.to_string()),
            ..Default::default()
        };
        let notice = card_notice("PipeWire", &voice).unwrap();
        assert!(
            notice.contains(brio) && notice.contains("PipeWire"),
            "{notice}"
        );
        assert!(card_notice("PipeWire", &Default::default()).is_none());
    }

    #[test]
    fn choices_cover_every_brain_engine_and_persona() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        let mut config = Config::default();
        // Nothing listens here, so the usual voices are offered.
        config.voice.server.url = "http://127.0.0.1:1/v1/audio/speech".to_string();
        let choices = Choices::gather(&paths, &config);
        let symbiont_offered = cfg!(target_os = "linux");
        assert_eq!(
            choices.brains.len(),
            BrainKind::ALL.len() - usize::from(!symbiont_offered)
        );
        assert_eq!(choices.brains.contains(&"symbiont"), symbiont_offered);
        config.brain.kind = BrainKind::Symbiont;
        assert!(offered_brains(&config).contains(&"symbiont"));
        assert_eq!(choices.claude_code_models[0].value, "haiku");
        assert!(choices.codex_models.iter().any(|m| m.value.is_empty()));
        assert!(choices.cursor_models.iter().any(|m| m.value.is_empty()));
        assert!(choices.opencode_models.iter().any(|m| m.value.is_empty()));
        assert!(choices.voice_engines.contains(&"auto"));
        assert!(choices.personas.iter().any(|p| p.name == "grumpy"));
        assert!(!choices.voices_from_server);
        assert_eq!(choices.voices.len(), USUAL_VOICES.len());
        assert_eq!(choices.piper_voices.len(), 1);
        assert_eq!(choices.microphones[0].label, "System default");
    }

    #[cfg(windows)]
    #[test]
    fn saving_other_settings_does_not_require_windows_autostart() {
        assert_eq!(apply_autostart(false), Ok(false));
        assert!(apply_autostart(true).is_err());
    }

    #[test]
    fn the_autostart_switch_writes_and_removes_the_entry() {
        use alwaysbot_core::autostart::{status, Status, FILE_NAME};
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("autostart");
        let program = Path::new("alwaysbot-desktop");
        assert!(!apply_autostart_in(&folder, false, program).unwrap());
        assert!(apply_autostart_in(&folder, true, program).unwrap());
        assert!(status(&folder).is_on());
        assert!(!apply_autostart_in(&folder, true, program).unwrap());
        assert!(apply_autostart_in(&folder, false, program).unwrap());
        assert_eq!(status(&folder), Status::Off);
        // A hand-made entry: off leaves it, on says why it cannot.
        std::fs::write(folder.join(FILE_NAME), "[Desktop Entry]\nExec=x\n").unwrap();
        assert!(!apply_autostart_in(&folder, false, program).unwrap());
        assert!(apply_autostart_in(&folder, true, program).is_err());
    }

    #[test]
    fn the_permissions_picker_switches_the_symbiont_project() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        // No project yet: nothing to pick, nothing changes.
        assert!(permission_choices(&paths.symbiont()).is_empty());
        assert_eq!(current_permissions(&paths), "");
        assert!(!apply_permissions(&paths, "").unwrap());
        assert!(apply_permissions(&paths, "ask").is_err());

        let project = paths.symbiont();
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("symbiont.toml"), "").unwrap();
        permissions::apply(&project, Preset::Open).unwrap();
        assert_eq!(permission_choices(&project).len(), 3);
        assert!(apply_permissions(&paths, "ask").unwrap());
        assert_eq!(current_permissions(&paths), "ask");
        assert!(!apply_permissions(&paths, "ask").unwrap());

        std::fs::write(
            project.join(permissions::POLICY_FILE),
            "permit(principal, action, resource);\nforbid(principal, action, resource);",
        )
        .unwrap();
        assert_eq!(current_permissions(&paths), CUSTOM_PERMISSIONS);
        assert_eq!(permission_choices(&project).len(), 4);
        // Saving other settings leaves a hand-edited policy alone.
        assert!(!apply_permissions(&paths, CUSTOM_PERMISSIONS).unwrap());
        assert!(apply_permissions(&paths, "everything").is_err());
    }

    #[test]
    fn the_sheet_style_is_saved_and_checked() {
        let mut config = Config::default();
        let mut settings = Settings::from_config(&config);
        assert_eq!(settings.sheet, "character");
        settings.sheet = "terminal".into();
        settings.apply(&mut config).unwrap();
        assert_eq!(config.bot.sheet, "terminal");

        let mut settings = Settings::from_config(&config);
        settings.sheet = "neon".into();
        let before = config.clone();
        assert!(settings.apply(&mut config).is_err());
        assert_eq!(config, before);

        // A style a newer version saved is kept while the user leaves it.
        config.bot.sheet = "neon".into();
        let settings = Settings::from_config(&config);
        settings.apply(&mut config).unwrap();
        assert_eq!(config.bot.sheet, "neon");

        let offered: Vec<String> = sheet_choices().into_iter().map(|c| c.value).collect();
        assert_eq!(offered[0], "character");
        assert!(offered.iter().any(|v| v == "paper") && offered.len() == 6);
    }

    #[test]
    fn theme_and_accent_are_saved_and_checked() {
        let mut config = Config::default();
        let mut settings = Settings::from_config(&config);
        assert_eq!(
            (settings.theme.as_str(), settings.accent.as_str()),
            ("system", "character")
        );
        settings.theme = "light".into();
        settings.accent = "violet".into();
        settings.apply(&mut config).unwrap();
        assert_eq!(config.bot.theme, look::ThemeChoice::Light);
        assert_eq!(config.bot.accent, "violet");

        for (field, value) in [("theme", "sepia"), ("accent", "#ff0000")] {
            let mut settings = Settings::from_config(&config);
            if field == "theme" {
                settings.theme = value.into();
            } else {
                settings.accent = value.into();
            }
            let before = config.clone();
            assert!(settings.apply(&mut config).is_err());
            assert_eq!(config, before);
        }

        // A color a newer version saved is kept while the user leaves it.
        config.bot.accent = "plaid".into();
        let settings = Settings::from_config(&config);
        settings.apply(&mut config).unwrap();
        assert_eq!(config.bot.accent, "plaid");
    }
}
