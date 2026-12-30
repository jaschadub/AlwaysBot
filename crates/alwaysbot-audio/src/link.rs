//! Voice for a front end that has its own event loop.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use alwaysbot_core::config::VoiceEngine;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::presence::VoiceView;
use alwaysbot_core::state::{Effect, Event, State};
use alwaysbot_core::Config;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinHandle;

use crate::speech::{chime, VoiceFinder};
use crate::system::SystemVoice;
use crate::{
    AudioError, CoreOutput, Player, SpeechEvent, SpeechQueue, Synth, Transcriber, VoiceCore,
    WakeDetector, SAMPLE_RATE,
};

/// How often a voice that stopped working is looked for again.
const VOICE_RETRY: std::time::Duration = std::time::Duration::from_secs(15);

/// A change in whether the bot can speak, for the front end to tell the
/// user once: replies that are suddenly only shown are otherwise a mystery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceNews {
    /// Nothing can speak; why, and how to fix it.
    Lost(String),
    /// The usual voice failed and this other one speaks for now.
    StandIn { why: String, voice: String },
    /// A voice speaks again; its name.
    Back(String),
}

/// Microphone audio ignored after the chime, so the bot does not record its
/// own "I'm listening" sound.
pub(crate) const CHIME_GUARD_SECONDS: f32 = 0.35;

/// Microphone audio ignored when a follow-up window opens, so the last
/// moment of the bot's own voice in the room does not start a recording.
const ECHO_TAIL_SECONDS: f32 = 0.3;

/// Listening without the wake word once the bot's voice has stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfterVoice {
    /// The bot asked a question: listen for the answer, after the chime.
    Answer,
    /// The bot answered out loud: listen quietly for a while, so the user
    /// can go on without the wake word (`voice.follow_up_seconds`).
    FollowUp,
}

/// Which engine will speak, once [`VoiceEngine::Auto`] is settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeechEngine {
    Server,
    Piper,
    /// The voice the system brings, when neither of the others can speak.
    System(SystemVoice),
}

/// Picks the engine that speaks. `auto` prefers a running speech server,
/// then Piper, then the system's own voice. The error says what is missing
/// and how to get it.
pub fn speech_engine(paths: &Paths, config: &Config) -> Result<SpeechEngine, String> {
    speech_engine_with(paths, config, SystemVoice::find)
}

/// [`speech_engine`] with the search for a system voice given, for tests.
fn speech_engine_with(
    paths: &Paths,
    config: &Config,
    system_voice: impl FnOnce() -> Option<SystemVoice>,
) -> Result<SpeechEngine, String> {
    let voice = &config.voice;
    let piper_voice = paths.voice_model(config);
    let piper_ready = || piper_voice.exists() && crate::piper_app::installed(paths, config);
    match voice.engine {
        VoiceEngine::Server => Ok(SpeechEngine::Server),
        VoiceEngine::Piper if piper_ready() => Ok(SpeechEngine::Piper),
        VoiceEngine::Piper => Err(piper_missing(paths, config)),
        VoiceEngine::Auto if crate::server::reachable(&voice.server) => Ok(SpeechEngine::Server),
        VoiceEngine::Auto if piper_ready() => Ok(SpeechEngine::Piper),
        VoiceEngine::Auto => {
            if let Some(system) = voice.system_voice.then(system_voice).flatten() {
                return Ok(SpeechEngine::System(system));
            }
            let mut text = format!(
                "There is no voice: no speech server answers at {}, and {}",
                voice.server.url,
                lowercase_first(&piper_missing(paths, config)),
            );
            if voice.system_voice && !cfg!(target_os = "macos") {
                text.push_str(
                    " For a plain voice until then, install espeak-ng (Ubuntu and Debian: \
                     `sudo apt install espeak-ng`).",
                );
            }
            Err(text)
        }
    }
}

/// The command that installs the Piper program on this system, for people
/// who want their own and for systems the app has none for (see
/// [`crate::piper_app`]).
pub fn piper_install() -> &'static str {
    if cfg!(target_os = "macos") {
        if program_found("brew") {
            "brew install pipx && pipx install piper-tts"
        } else {
            // Not every Mac has Homebrew. The Python of Apple's command
            // line tools installs pipx; pipx puts `piper` in ~/.local/bin,
            // which the app adds to its PATH (`user_path`). Homebrew's own
            // Python refuses `pip install --user`, hence the split.
            "python3 -m pip install --user pipx && python3 -m pipx install piper-tts"
        }
    } else {
        "pipx install piper-tts"
    }
}

/// Says which half of Piper (the program or the voice file) is missing,
/// and how to get it.
fn piper_missing(paths: &Paths, config: &Config) -> String {
    let program = &config.voice.piper;
    let voice_file = &paths.voice_model(config);
    let program_there = crate::piper_app::installed(paths, config);
    if crate::piper_app::can_set_up(paths, config) {
        let what = if voice_file.exists() {
            format!(
                "The Piper voice is in place at {}, but the `{program}` program that speaks it \
                 is not installed",
                voice_file.display()
            )
        } else {
            format!(
                "The `{program}` program is not installed and there is no Piper voice at {}",
                voice_file.display()
            )
        };
        return format!(
            "{what}. Settings under Voice downloads what is missing (or install Piper yourself \
             with `{}`). See {VOICE_DOCS}.",
            piper_install()
        );
    }
    let voice_there = voice_file.exists();
    let install = piper_install();
    let text = match (program_there, voice_there) {
        (false, true) => format!(
            "The Piper voice is in place at {}, but the `{program}` program that speaks it is \
             not installed. Install it with `{install}`",
            voice_file.display()
        ),
        (false, false) => format!(
            "The `{program}` program is not installed and there is no Piper voice at {}. \
             Install Piper with `{install}`, then download a voice in Settings under Voice",
            voice_file.display()
        ),
        _ => format!(
            "There is no Piper voice at {}. Download one in Settings under Voice",
            voice_file.display()
        ),
    };
    format!("{text}. See {VOICE_DOCS} or set voice.piper and voice.voice_model.")
}

fn lowercase_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Where the voice setup is explained, for people who installed a package
/// and have no copy of the repository.
pub const VOICE_DOCS: &str = "https://docs.alwaysbot.org/voice/";

/// Whether `program` can be started: a path to a file, or a name found on
/// PATH. Piper is run by name, so a missing program would otherwise only
/// show up as a reply that is never spoken.
pub fn program_found(program: &str) -> bool {
    alwaysbot_core::program::found(program)
}

/// Builds the engine [`speech_engine`] picks.
pub fn open_synth(paths: &Paths, config: &Config) -> Result<Box<dyn Synth>, AudioError> {
    open_engine(
        speech_engine(paths, config).map_err(AudioError::Missing)?,
        paths,
        config,
    )
}

/// A name for the engine, as the user knows it.
pub fn engine_name(engine: SpeechEngine) -> String {
    match engine {
        SpeechEngine::Server => "the speech server".to_string(),
        SpeechEngine::Piper => "Piper".to_string(),
        SpeechEngine::System(voice) => voice.name().to_string(),
    }
}

/// The voice that should speak now and its name, the way the link starts
/// one, for looking again after it stopped working. A speech server picked
/// by name (`voice.engine = "server"`) counts only once it answers.
fn find_voice(paths: &Paths, config: &Config) -> Result<(Box<dyn Synth>, String), String> {
    let engine = speech_engine(paths, config)?;
    if engine == SpeechEngine::Server && !crate::server::reachable(&config.voice.server) {
        return Err(server_down(config));
    }
    let synth = open_engine(engine, paths, config).map_err(|e| e.to_string())?;
    Ok((
        crate::bilingual::with_second_voice(paths, config, synth),
        engine_name(engine),
    ))
}

/// Why a speech server picked by name does not speak.
fn server_down(config: &Config) -> String {
    format!(
        "No speech server answers at {}. Start it again, or set voice.engine to auto \
         or piper. See {VOICE_DOCS}.",
        config.voice.server.url
    )
}

/// Whether the user set a voice up, so its absence is worth a word at
/// start: a voice picked by name, a Piper voice downloaded, or a speech
/// server of their own. Someone who never set one up is not told at every
/// start; Settings and `alwaysbot doctor` say what is missing.
fn voice_expected(paths: &Paths, config: &Config) -> bool {
    let voice = &config.voice;
    voice.engine != VoiceEngine::Auto
        || paths.voice_model(config).exists()
        || voice.server.url != alwaysbot_core::config::SpeechServerConfig::default().url
}

/// What to tell the user when nothing can speak: `why`, the command that
/// starts a stopped Kokoro container when there is one, and that the bot
/// will speak again by itself.
fn lost_voice_text(why: &str, server: &alwaysbot_core::config::SpeechServerConfig) -> String {
    let mut text = format!(
        "I can't speak right now, so my replies are text only. {}",
        why.trim()
    );
    if let Some(command) = crate::server::start_command(server) {
        text.push_str(&format!(
            " The Kokoro speech server is stopped: start it with `{command}`."
        ));
    }
    text.push_str(" I'll talk again by myself once a voice works.");
    text
}

/// Builds one engine.
fn open_engine(
    engine: SpeechEngine,
    paths: &Paths,
    config: &Config,
) -> Result<Box<dyn Synth>, AudioError> {
    match engine {
        SpeechEngine::Server => Ok(Box::new(crate::server::ServerSynth::new(
            &config.voice.server,
        )?)),
        SpeechEngine::Piper => Ok(Box::new(crate::piper::PiperSynth::open(
            paths,
            config,
            &paths.voice_model(config),
        )?)),
        SpeechEngine::System(voice) => Ok(Box::new(crate::system::SystemSynth::new(
            voice,
            &config.voice.language,
        ))),
    }
}

/// Never hears a wake word: for a bot without one, which listens on a key
/// or a click only.
pub struct NoWake;

impl WakeDetector for NoWake {
    fn process(&mut self, _: &[f32]) -> bool {
        false
    }
}

/// Stands in for a voice when there is none. Nothing is ever given to it,
/// because a link without a voice does not speak.
pub struct NoVoice;

impl Synth for NoVoice {
    fn synthesise(&mut self, _: &str) -> Result<crate::Pcm, AudioError> {
        Err(AudioError::Speak("there is no voice".to_string()))
    }
}

/// Whether talking over the bot may interrupt it, and what to tell the
/// user if it may not. With `echo_cancel` on but no canceller to do it, the
/// bot would hear itself through the speakers and stop at every reply.
/// With `echo_cancel` off the user has said a headset or the desktop's
/// sound system keeps the bot's voice out of the microphone.
pub fn talk_over_allowed(
    voice: &alwaysbot_core::config::VoiceConfig,
    have_canceller: bool,
) -> (bool, Option<String>) {
    if !voice.talk_over {
        return (false, None);
    }
    if voice.echo_cancel && !have_canceller {
        return (
            false,
            Some(
                "This build has no echo canceller, so talking over the bot is off. \
                 With a headset, turn echo canceling off in the settings to use it."
                    .to_string(),
            ),
        );
    }
    (true, None)
}

/// Something the voice side has to react to.
pub enum VoiceInput {
    /// Audio from the microphone.
    Frame(Vec<f32>),
    Speech(SpeechEvent),
    /// Speech recognition's verdict on a wake word (see
    /// [`CoreOutput::CheckWake`]).
    WakeChecked {
        id: u64,
        heard: bool,
    },
}

/// An open microphone: dropping it closes the device.
pub type OpenMic = Box<dyn std::any::Any>;

/// Opens the microphone so that its frames arrive as [`VoiceInput::Frame`]
/// on the sender it is given, and returns what keeps it open, with a note
/// for the user if another device stood in. Dropping it closes the device,
/// so the desktop's microphone light goes off.
pub type MicOpener =
    Box<dyn FnMut(UnboundedSender<VoiceInput>) -> Result<(OpenMic, Option<String>), AudioError>>;

/// Names the microphone that would be opened now, if that can be told.
type MicNow = Box<dyn FnMut() -> Option<String>>;

/// Keeps an eye on the open microphone. A headset that is unplugged, or a
/// sound system that comes back after the computer slept, can leave a
/// stream that is open and never sends anything again. A working
/// microphone sends sound many times a second, silence included, so one
/// that sends nothing is opened again: soon at first, then less and less
/// often until it works.
#[derive(Debug, Default)]
struct MicWatch {
    /// The last sign of life: a frame, or the moment the stream was
    /// opened. `None` right after one, until the next look says when.
    alive: Option<Instant>,
    /// Whether this stream has sent anything yet.
    heard: bool,
    /// How often it was opened again since the last sound.
    tries: u32,
    /// The user was told that it does not work.
    told: bool,
    /// The clock on the wall at the last look, which goes on while the
    /// computer sleeps.
    looked: Option<SystemTime>,
    /// When the system's choice of microphone was last asked for, and what
    /// it was.
    choice: Option<(Instant, Option<String>)>,
}

/// A microphone that was sending sound and sends none for this long is
/// opened again.
const MIC_SILENT: Duration = Duration::from_secs(3);
/// How long one that was just opened may take to send its first sound. A
/// Bluetooth headset switching over needs a few seconds. Doubles with every
/// try, up to [`MIC_RETRY_MOST`].
const MIC_STARTING: Duration = Duration::from_secs(8);
/// The first wait after it could not even be opened, doubled the same way:
/// the sound system may be back in a moment.
const MIC_REFUSED: Duration = Duration::from_secs(2);
const MIC_RETRY_MOST: Duration = Duration::from_secs(60);
/// The wall clock moving on this much between two looks, which come many
/// times a second, means the computer slept.
const SLEPT: Duration = Duration::from_secs(10);
/// How often the system's choice of microphone is asked for.
const MIC_CHOICE_EVERY: Duration = Duration::from_secs(5);

impl MicWatch {
    /// How long the microphone may stay silent, or closed because opening
    /// it failed, before it is opened again.
    fn patience(&self, open: bool) -> Duration {
        if !open {
            return MIC_REFUSED
                .saturating_mul(1 << self.tries.saturating_sub(1).min(6))
                .min(MIC_RETRY_MOST);
        }
        if self.heard {
            return MIC_SILENT;
        }
        MIC_STARTING
            .saturating_mul(1 << self.tries.min(6))
            .min(MIC_RETRY_MOST)
    }
}

/// Voice for a front end that has its own event loop, such as the face: the
/// wake word, recording, speech recognition and speech output, without the
/// brain. The front end feeds it inputs and tells it how each reply went.
pub struct VoiceLink {
    core: VoiceCore,
    speech: SpeechQueue,
    transcriber: Arc<Mutex<Box<dyn Transcriber>>>,
    inputs: UnboundedReceiver<VoiceInput>,
    /// Samples still to ignore after the chime.
    guard_samples: usize,
    /// Whether the microphone may hear the chime, so the moment after it is
    /// not recorded. Not with an echo canceller, which takes the chime out,
    /// or with a headset: then words the user says right as the chime plays
    /// are kept.
    chime_guard: bool,
    speaking: bool,
    /// Ends of replies sent to the speech thread and not yet answered with
    /// [`SpeechEvent::Idle`], and whether audio was queued after the last
    /// one. Only the answer to the last, with nothing queued after it,
    /// means the bot has stopped talking: the one a cut-off sends can come
    /// back after the next reply's first sentence started.
    flushes: usize,
    queued_after_flush: bool,
    /// Start listening once the current speech ends: for the answer to a
    /// question, or for the user to go on after a spoken reply.
    listen_after: Option<AfterVoice>,
    /// How long the follow-up window after a spoken reply waits for
    /// speech; `None` when it is off.
    follow_up: Option<f32>,
    muted: bool,
    /// Muted because the user is on a call. Kept apart from `muted`, so the
    /// user's own choice is neither saved over nor lost when the call ends.
    call_muted: bool,
    /// A video plays: replies the user did not ask for out loud are only
    /// shown (see [`VoiceLink::set_hushed`]).
    hushed: bool,
    /// No follow-up window until then: the user said the bot answered
    /// talk that was not for it.
    follow_up_paused_until: Option<std::time::Instant>,
    /// No follow-up window after the reply being worked out now: the bot
    /// has answered talk heard without its name long enough.
    skip_follow_up: bool,
    /// The microphone test, while it runs. It takes the microphone's
    /// frames in place of the wake word and recording, so the test uses
    /// the stream the link already has instead of opening a second one,
    /// which the sound system may refuse.
    check: Option<crate::miccheck::MicCheck>,
    /// What the test found since the front end last asked.
    check_events: Vec<crate::miccheck::CheckEvent>,
    /// Whether there is a voice to say replies with. It can go away and
    /// come back while the link runs (see [`VoiceNews`]).
    voiced: bool,
    /// Whether talking over the bot may interrupt it once it has a voice.
    talk_over_ok: bool,
    /// Changes in whether the bot can speak, for the front end.
    voice_news: Vec<VoiceNews>,
    /// The speech server, for the words that say how to start it again.
    speech_server: alwaysbot_core::config::SpeechServerConfig,
    /// Whether a wake word can start listening.
    hands_free: bool,
    /// Things the user should be told about how voice came up, such as a
    /// device that was replaced by the system default.
    notes: Vec<String>,
    /// Opens the microphone again after a mute; `None` when the frames
    /// come from elsewhere, as in tests.
    opener: Option<MicOpener>,
    /// Keeps the microphone open while it is needed: not while muted, and
    /// under do-not-disturb only while recording.
    microphone: Option<OpenMic>,
    /// Where the mute choice is kept, so it survives a restart.
    mute_file: Option<std::path::PathBuf>,
    /// Something about the microphone to tell the user once: it could not
    /// be opened, went silent, or works again.
    mic_trouble: Option<String>,
    /// Watches that the open microphone still sends sound.
    mic_watch: MicWatch,
    /// Names the microphone that would be opened now, where a running
    /// stream does not follow the system's choice by itself.
    mic_now: Option<MicNow>,
    /// A clone of the sender the microphone's frames go to.
    inputs_tx: UnboundedSender<VoiceInput>,
    /// What was said up to a short pause, being recognized ahead.
    ahead: Option<Ahead>,
    /// How many recognitions ahead were asked for: the newest one's number.
    aheads: Arc<AtomicU64>,
    /// Answer on a whole request after the short pause.
    quick_finish: bool,
    /// Recognition ahead that covers the utterance just handed out, and
    /// that utterance's length: [`VoiceLink::transcribe`] answers with it.
    recognized: Arc<Mutex<Option<(usize, AheadResult)>>>,
    /// The language the last utterance was recognized in, when a second
    /// language is set (see [`Transcriber::heard_language`]).
    heard_language: Arc<Mutex<Option<String>>>,
    /// The language the voice speaks in now; `None` for the usual one.
    speaking_language: Option<String>,
    /// The wake phrase and the bot's name, for checking a wake word.
    wake_phrase: String,
    bot_name: String,
}

/// What was recognized, or nothing when it is most likely speech
/// recognition making words out of noise, music or a click
/// ([`alwaysbot_core::hearing::not_speech`]): such a line never reaches the
/// chat or the brain.
fn speech_only(
    text: Result<String, AudioError>,
    sureness: Option<f32>,
) -> Result<String, AudioError> {
    let heard = text?;
    let text = alwaysbot_core::hearing::without_sound_labels(&heard);
    if text.is_empty() && !heard.trim().is_empty() {
        if voice_debug() {
            eprintln!("heard {heard:?}, dropped: only sounds, no words");
        }
        return Ok(String::new());
    }
    match alwaysbot_core::hearing::not_speech(&text, sureness) {
        Some(why) => {
            if voice_debug() {
                eprintln!(
                    "heard {text:?} (sureness {}), dropped: {why}",
                    sureness.map_or("unknown".to_string(), |s| format!("{s:.2}"))
                );
            }
            Ok(String::new())
        }
        None => {
            if voice_debug() {
                eprintln!(
                    "heard {text:?} (sureness {})",
                    sureness.map_or("unknown".to_string(), |s| format!("{s:.2}"))
                );
            }
            Ok(text)
        }
    }
}

/// Whether `ALWAYSBOT_VOICE_DEBUG` asks for what the voice loop hears.
fn voice_debug() -> bool {
    std::env::var_os("ALWAYSBOT_VOICE_DEBUG").is_some_and(|v| !v.is_empty() && v != "0")
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

type AheadResult = Arc<Mutex<Option<Result<String, AudioError>>>>;

/// Recognition running while the user pauses.
struct Ahead {
    /// The recorder's speech count when the pause began.
    mark: u64,
    result: AheadResult,
    /// Its text was looked at and did not read as whole.
    checked: bool,
    /// Its text was handed out by [`VoiceLink::pause`].
    told: bool,
}

/// What the user said up to the short pause going on now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pause {
    /// The user has not said more since.
    pub on: bool,
    /// The text, once per pause, as soon as it is recognized.
    pub said: Option<String>,
}

impl VoiceLink {
    /// What the user should be told about how voice came up. Empty when
    /// everything is as configured.
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    /// Whether voice can start: the bot can hear. A voice and a wake word
    /// add to it but are not needed (see [`crate::VoiceReadiness`]).
    pub fn ready(paths: &Paths, config: &Config) -> bool {
        crate::VoiceReadiness::check(paths, config).can_hear()
    }

    /// Whether replies can be spoken at all, muted or not.
    pub fn voiced(&self) -> bool {
        self.voiced
    }

    /// Whether a question can be asked out loud and its answer heard: a
    /// voice that may speak now, and a microphone that is not off.
    pub fn may_ask(&self) -> bool {
        self.speaks()
    }

    /// Whether the wake word starts listening. Without it the bot listens
    /// on the talk key, the button or `alwaysbot-desktop --talk`.
    pub fn hands_free(&self) -> bool {
        self.hands_free
    }

    /// Changes in whether the bot can speak since the last call, oldest
    /// first, for the front end to tell the user.
    pub fn take_voice_news(&mut self) -> Vec<VoiceNews> {
        std::mem::take(&mut self.voice_news)
    }

    /// The voice went away or came back.
    fn set_voiced(&mut self, voiced: bool) {
        self.set_abilities(self.hands_free, voiced);
        if voiced {
            self.core.set_talk_over(self.talk_over_ok);
        }
    }

    /// Says which parts of voice this link has. A link without a voice
    /// never speaks and cannot be talked over; one without a wake word
    /// only listens when asked to.
    pub fn set_abilities(&mut self, hands_free: bool, voiced: bool) {
        self.hands_free = hands_free;
        self.voiced = voiced;
        if !voiced {
            self.core.set_talk_over(false);
        }
        self.sync_microphone();
    }

    /// Loads the models and opens the microphone and speakers.
    #[cfg(all(
        feature = "devices",
        feature = "wake-rustpotter",
        feature = "stt-whisper"
    ))]
    pub fn open(paths: &Paths, config: &Config) -> Result<Self, AudioError> {
        use crate::devices::{Microphone, SpeakerPlayer};

        let voice = &config.voice;
        let readiness = crate::VoiceReadiness::check(paths, config);
        if let Err(missing) = &readiness.hearing {
            return Err(AudioError::Missing(missing.clone()));
        }
        let mut notes = Vec::new();
        let wake: Box<dyn WakeDetector> = match readiness.wake {
            Ok(()) => {
                let threshold = crate::wake::upgraded_threshold(paths, config, &mut notes);
                Box::new(crate::wake::RustpotterWake::load(
                    &paths.wake_model(config),
                    threshold,
                )?)
            }
            Err(_) => Box::new(NoWake),
        };
        let hands_free = readiness.wake.is_ok();
        let transcriber = crate::whisper::WhisperTranscriber::for_config(paths, config)?;
        // A voice that fails to start leaves the bot hearing, not deaf, and
        // the link keeps looking for one, so starting the speech server
        // later brings the voice back without a restart.
        let mut lost = None;
        let synth: Option<(Box<dyn Synth>, String)> = match &readiness.speaking {
            Ok(engine) => match open_engine(*engine, paths, config) {
                Ok(synth) => {
                    if let Some(Err(e)) = crate::bilingual::second_synth(paths, config) {
                        notes.push(e.to_string());
                    }
                    Some((
                        crate::bilingual::with_second_voice(paths, config, synth),
                        engine_name(*engine),
                    ))
                }
                Err(e) => {
                    lost = Some(e.to_string());
                    None
                }
            },
            Err(why) => {
                lost = voice_expected(paths, config).then(|| why.clone());
                None
            }
        };
        let voiced = synth.is_some();
        // Without a voice there is no echo to cancel and nothing to talk over.
        let canceller = if voice.echo_cancel && voiced {
            crate::echo::echo_canceller()
        } else {
            None
        };
        // Worked out even without a voice now, for when one comes back.
        let (talk_over, talk_over_note) = talk_over_allowed(voice, canceller.is_some());
        let talk_over_note = talk_over_note.filter(|_| voiced);
        let tap = crate::EchoTap::new();
        let mut player = SpeakerPlayer::new(voice.output_device.clone())?;
        if canceller.is_some() {
            player = player.with_echo_tap(tap.clone());
        }
        notes.extend(player.note.clone());
        notes.extend(talk_over_note);
        let finder: VoiceFinder = {
            let paths = paths.clone();
            let config = config.clone();
            Box::new(move || find_voice(&paths, &config))
        };
        let player: Box<dyn Player> = Box::new(player);
        let (mut link, inputs) = Self::assemble(
            wake,
            Box::new(transcriber),
            move |events| SpeechQueue::start_recovering(synth, finder, VOICE_RETRY, player, events),
            config,
        );
        link.talk_over_ok = talk_over;
        // A wake word taught before the bot was renamed still listens for
        // the old name, so the name check looks for that one too, and
        // saying the old name keeps waking the bot until the new one is
        // taught. Without this neither name would wake it.
        if hands_free {
            if let Some(taught) = crate::wake::taught_phrase(&paths.wake_model(config))
                .filter(|taught| !crate::wake::fits_phrase(taught, &config.bot.wake_phrase()))
            {
                link.wake_phrase = taught;
                link.bot_name = String::new();
            }
        }
        if let Some(why) = lost {
            link.voice_news
                .push(VoiceNews::Lost(lost_voice_text(&why, &voice.server)));
        }
        link.set_abilities(hands_free, voiced);
        // `echo_cancel` off means a headset, or a desktop that cancels the
        // echo itself.
        link.chime_guard = voice.echo_cancel && canceller.is_none();
        link.core.set_voice_detector(true);
        link.core
            .set_wake_check(hands_free && voice.check_wake_word);
        link.set_recognize_ahead(true, voice.quick_finish);

        drop(inputs);
        link.core.set_talk_over(talk_over && voiced);
        let input_device = voice.input_device.clone();
        let echo_cancel = canceller.is_some();
        // The first opening uses the canceller made above, later ones make
        // a fresh one: the microphone takes it along and drops it on close.
        let mut first_canceller = canceller;
        let opener: MicOpener = Box::new(move |inputs: UnboundedSender<VoiceInput>| {
            let (frames_tx, frames_rx) = channel();
            let canceller = match first_canceller.take() {
                Some(canceller) => Some(canceller),
                None if echo_cancel => crate::echo::echo_canceller(),
                None => None,
            };
            let echo = canceller.map(|canceller| (tap.clone(), canceller));
            let microphone = Microphone::open(input_device.as_deref(), frames_tx, echo)?;
            let note = microphone.note.clone();
            std::thread::spawn(move || {
                for frame in frames_rx {
                    if inputs.send(VoiceInput::Frame(frame)).is_err() {
                        break;
                    }
                }
            });
            Ok((Box::new(microphone) as OpenMic, note))
        });
        link.notes = notes;
        if cfg!(any(target_os = "macos", windows)) {
            let wanted = voice.input_device.clone();
            link.mic_now = Some(Box::new(move || {
                crate::devices::microphone_now(wanted.as_deref())
            }));
        }
        let mut link = link.with_microphone(opener, Some(paths.mic()));
        if let Some(trouble) = link.mic_trouble.take() {
            return Err(AudioError::Missing(trouble));
        }
        Ok(link)
    }

    /// Builds the link from its engines. Microphone audio goes into the
    /// returned sender.
    pub fn from_parts(
        wake: Box<dyn WakeDetector>,
        transcriber: Box<dyn Transcriber>,
        synth: Box<dyn Synth>,
        player: Box<dyn Player>,
        config: &Config,
    ) -> (Self, UnboundedSender<VoiceInput>) {
        Self::assemble(
            wake,
            transcriber,
            move |events| SpeechQueue::start(synth, player, events),
            config,
        )
    }

    /// Builds the link around the speech queue `speech` starts.
    fn assemble(
        wake: Box<dyn WakeDetector>,
        transcriber: Box<dyn Transcriber>,
        speech: impl FnOnce(std::sync::mpsc::Sender<SpeechEvent>) -> SpeechQueue,
        config: &Config,
    ) -> (Self, UnboundedSender<VoiceInput>) {
        let (inputs_tx, inputs) = unbounded_channel();
        let (speech_tx, speech_rx) = channel();
        let speech = speech(speech_tx);
        let forward = inputs_tx.clone();
        std::thread::spawn(move || {
            for event in speech_rx {
                if forward.send(VoiceInput::Speech(event)).is_err() {
                    break;
                }
            }
        });
        let link = Self {
            inputs_tx: inputs_tx.clone(),
            // The link opens the follow-up window itself, once the reply
            // was heard (see `AfterVoice`).
            core: VoiceCore::new(wake, config.voice.clone(), false),
            speech,
            transcriber: Arc::new(Mutex::new(transcriber)),
            inputs,
            guard_samples: 0,
            chime_guard: true,
            speaking: false,
            flushes: 0,
            queued_after_flush: false,
            listen_after: None,
            follow_up: (config.bot.follow_up && config.voice.follow_up_seconds > 0.0)
                .then_some(config.voice.follow_up_seconds),
            muted: false,
            call_muted: false,
            hushed: false,
            follow_up_paused_until: None,
            skip_follow_up: false,
            check: None,
            check_events: Vec::new(),
            voiced: true,
            talk_over_ok: true,
            voice_news: Vec::new(),
            speech_server: config.voice.server.clone(),
            hands_free: true,
            notes: Vec::new(),
            opener: None,
            microphone: None,
            mute_file: None,
            mic_trouble: None,
            mic_watch: MicWatch::default(),
            mic_now: None,
            ahead: None,
            aheads: Arc::default(),
            quick_finish: false,
            recognized: Arc::new(Mutex::new(None)),
            heard_language: Arc::new(Mutex::new(None)),
            speaking_language: None,
            wake_phrase: config.bot.wake_phrase(),
            bot_name: config.bot.name.clone(),
        };
        (link, inputs_tx)
    }

    /// Lets the link open and close the microphone itself, through
    /// `opener`. With `mute_file`, the mute choice is read from it now and
    /// written to it on every change.
    pub fn with_microphone(
        mut self,
        opener: MicOpener,
        mute_file: Option<std::path::PathBuf>,
    ) -> Self {
        if let Some(file) = &mute_file {
            self.muted = alwaysbot_core::mic::MicSwitch::load(file).muted;
            self.core.set_mic_off(self.silenced());
        }
        self.mute_file = mute_file;
        self.opener = Some(opener);
        self.sync_microphone();
        self
    }

    /// Whether the microphone device is open right now.
    pub fn microphone_open(&self) -> bool {
        self.microphone.is_some()
    }

    /// Why the microphone could not be opened again, once.
    pub fn take_mic_trouble(&mut self) -> Option<String> {
        self.mic_trouble.take()
    }

    /// Looks after the microphone; call it on every tick of the front end's
    /// clock. Opens it again when it stopped sending sound, could not be
    /// opened, or the system moved to another one, and after the computer
    /// slept, when half a question from before is dropped too.
    pub fn tend_microphone(&mut self) {
        self.tend(Instant::now(), SystemTime::now());
    }

    fn tend(&mut self, now: Instant, wall: SystemTime) {
        let looked = self.mic_watch.looked.replace(wall);
        let slept = looked
            .and_then(|before| wall.duration_since(before).ok())
            .is_some_and(|gap| gap > SLEPT);
        if self.opener.is_none() {
            return;
        }
        if slept && self.listening() && self.check.is_none() {
            // What was being said when the lid closed is long over.
            self.hush();
        }
        if !self.wants_microphone() {
            self.mic_watch = MicWatch {
                looked: Some(wall),
                ..MicWatch::default()
            };
            return;
        }
        if slept {
            // As a first try: the sound system may need a moment itself.
            self.mic_watch.tries = 1;
            self.reopen_microphone(now);
            return;
        }
        if self.microphone.is_some() && self.choice_changed(now) {
            self.reopen_microphone(now);
            return;
        }
        // Sound is waiting to be handled: the front end was busy, not the
        // microphone silent.
        if !self.inputs.is_empty() {
            return;
        }
        let alive = *self.mic_watch.alive.get_or_insert(now);
        if now.saturating_duration_since(alive)
            <= self.mic_watch.patience(self.microphone.is_some())
        {
            return;
        }
        self.mic_watch.tries += 1;
        if self.mic_watch.tries == 1 {
            eprintln!("The microphone sends no sound; opening it again");
        }
        if self.mic_watch.tries == 2 && self.microphone.is_some() && !self.mic_watch.told {
            self.mic_watch.told = true;
            self.mic_trouble = Some(
                "I can't hear anything: the microphone sends no sound. I'll keep trying. \
                 If you unplugged a headset, check which microphone your desktop's sound \
                 settings use."
                    .to_string(),
            );
        }
        if self.listening() && self.check.is_none() {
            // Nothing arrives, so the recording would never end by itself.
            self.hush();
        }
        self.reopen_microphone(now);
    }

    /// Closes the microphone and opens it afresh.
    fn reopen_microphone(&mut self, now: Instant) {
        self.microphone = None;
        self.mic_watch.heard = false;
        self.sync_microphone();
        // Also when it could not be opened: the next try waits from here.
        self.mic_watch.alive = Some(now);
    }

    /// Whether the system would now pick another microphone than when this
    /// was last asked.
    fn choice_changed(&mut self, now: Instant) -> bool {
        let Some(mic_now) = self.mic_now.as_mut() else {
            return false;
        };
        if let Some((asked, _)) = &self.mic_watch.choice {
            if now.saturating_duration_since(*asked) < MIC_CHOICE_EVERY {
                return false;
            }
        }
        let choice = mic_now();
        let before = self.mic_watch.choice.replace((now, choice.clone()));
        // Not knowing, for a moment or at first, is no change.
        matches!((before, choice), (Some((_, Some(old))), Some(new)) if old != new)
    }

    /// Notes that the microphone sent sound.
    fn heard_microphone(&mut self) {
        let watch = &mut self.mic_watch;
        watch.alive = None;
        watch.heard = true;
        watch.tries = 0;
        if std::mem::take(&mut watch.told) {
            self.mic_trouble = Some("The microphone works again.".to_string());
        }
    }

    /// Whether the microphone is needed now: never while muted; under
    /// do-not-disturb, or without a wake word, only while recording after
    /// push-to-talk (and, without a wake word, while a reply that can be
    /// talked over is on its way).
    fn wants_microphone(&self) -> bool {
        let machine = self.core.machine();
        let state = machine.state();
        // The test was asked for, so it may open a muted microphone.
        if self.check.is_some() {
            return true;
        }
        if self.silenced() {
            return false;
        }
        if state == State::Listening {
            return true;
        }
        if machine.dnd() {
            return false;
        }
        // Without a wake word there is nothing to listen for between
        // questions, except the user talking over a spoken reply.
        self.hands_free
            || (self.core.talk_over() && matches!(state, State::Thinking | State::Speaking))
    }

    /// Opens or closes the microphone to match [`Self::wants_microphone`].
    fn sync_microphone(&mut self) {
        let wanted = self.wants_microphone();
        if !wanted {
            // Dropping it closes the device.
            self.microphone = None;
            return;
        }
        if self.microphone.is_some() {
            return;
        }
        let Some(opener) = self.opener.as_mut() else {
            return;
        };
        match opener(self.inputs_tx.clone()) {
            Ok((microphone, note)) => {
                self.microphone = Some(microphone);
                self.mic_watch.alive = None;
                self.mic_watch.heard = false;
                if let Some(note) = note.filter(|note| !self.notes.contains(note)) {
                    self.notes.push(note);
                }
            }
            Err(e) => {
                // Said once, not at every try, and not when opening it
                // again fails for the first time: that often passes.
                if self.mic_watch.tries != 1 && !std::mem::replace(&mut self.mic_watch.told, true) {
                    self.mic_trouble = Some(format!("could not open the microphone: {e}"));
                }
            }
        }
    }

    pub fn view(&self) -> VoiceView {
        VoiceView {
            state: self.core.machine().state(),
            muted: self.silenced(),
            speaks: self.speaks(),
            speaking: self.speaking,
        }
    }

    /// Whether the bot is recording what the user says right now.
    /// No follow-up window after replies for `how_long`: only the wake word
    /// or push-to-talk start listening. For when the user says the bot took
    /// talk with someone else for a question.
    /// No follow-up window after the next spoken reply: what comes after
    /// it needs the wake word.
    pub fn skip_next_follow_up(&mut self) {
        self.skip_follow_up = true;
    }

    pub fn pause_follow_up(&mut self, how_long: std::time::Duration) {
        self.follow_up_paused_until = Some(std::time::Instant::now() + how_long);
        if self.listen_after == Some(AfterVoice::FollowUp) {
            self.listen_after = None;
        }
    }

    /// Whether the utterance just handed out was asked for with the wake
    /// word or push-to-talk. False for one heard in the follow-up window
    /// after a reply, or by talking over the bot: that can be someone else
    /// in the room (see [`alwaysbot_core::addressed`]).
    pub fn asked(&self) -> bool {
        self.core.asked()
    }

    pub fn listening(&self) -> bool {
        self.core.machine().state() == State::Listening
    }

    /// Whether an utterance is being turned into a reply.
    pub fn thinking(&self) -> bool {
        self.core.machine().state() == State::Thinking
    }

    fn speaks(&self) -> bool {
        self.voiced && self.chimes()
    }

    /// Whether sounds such as the chime may play. The chime also tells a
    /// bot without a voice that it is listening.
    fn chimes(&self) -> bool {
        !self.silenced() && self.core.machine().may_speak()
    }

    /// Whether the microphone and the voice are off, by the user's mute or
    /// for a call.
    fn silenced(&self) -> bool {
        self.muted || self.call_muted
    }

    /// Keeps the bot from talking over a video: while on, typed questions
    /// get their answer in the chat only, and nothing is said unasked.
    /// Questions asked out loud are still answered out loud.
    pub fn set_hushed(&mut self, on: bool) {
        self.hushed = on;
    }

    pub fn hushed(&self) -> bool {
        self.hushed
    }

    /// Asks the wake word for a surer match while music or a video plays,
    /// so lyrics and dialogue do not wake the bot; `None` goes back to the
    /// configured threshold. It only counts while the microphone picks the
    /// music or video up (see [`VoiceLink::set_media_playing`]).
    pub fn set_wake_bar(&mut self, bar: Option<f32>) {
        self.core.set_wake_bar(bar);
    }

    /// Tells the link whether music or a video plays. While it does and the
    /// microphone picks it up, no follow-up window opens after a spoken
    /// reply: the wake word is needed again, so singing or dialogue is not
    /// taken for the user. With headphones on nothing changes.
    pub fn set_media_playing(&mut self, on: bool) {
        self.core.set_media_playing(on);
    }

    /// Whether the user's own mute is on, leaving a call aside.
    pub fn muted_by_user(&self) -> bool {
        self.muted
    }

    /// Whether the bot is muted for a call.
    pub fn call_muted(&self) -> bool {
        self.call_muted
    }

    /// Mutes for a call, or ends that. Works like the user's mute (the
    /// microphone closes, nothing is said) but is not saved, and the user's
    /// own mute is left as it was.
    pub fn set_call_muted(&mut self, on: bool) {
        if self.call_muted == on {
            return;
        }
        self.call_muted = on;
        self.listen_after = None;
        let outputs = self.core.set_mic_off(self.silenced());
        self.apply(outputs);
        if on {
            self.cut_off();
        }
    }

    /// The next input, or `None` once every source has gone away.
    pub async fn next(&mut self) -> Option<VoiceInput> {
        self.inputs.recv().await
    }

    /// Stops talking at once. The flush lets later audio through again.
    fn cut_off(&mut self) {
        self.speech.stop();
        self.flush();
        self.core.set_playing(false);
    }

    /// Ends the reply on the speech thread, which answers with
    /// [`SpeechEvent::Idle`] once everything before it was said.
    fn flush(&mut self) {
        self.speech.finish_reply();
        self.flushes += 1;
        self.queued_after_flush = false;
    }

    /// Whether an [`SpeechEvent::Idle`] that just came means the bot is
    /// done talking, rather than answering an earlier flush.
    fn idle_for_real(&mut self) -> bool {
        self.flushes = self.flushes.saturating_sub(1);
        self.flushes == 0 && !self.queued_after_flush
    }

    /// Carries out what the state machine asked for. Returns an utterance
    /// the user just finished, if there is one.
    fn apply(&mut self, outputs: Vec<CoreOutput>) -> Option<Vec<f32>> {
        let mut utterance = None;
        for output in outputs {
            match output {
                CoreOutput::Effect(Effect::Chime) => {
                    // The user wants to talk: whatever is being said stops.
                    self.cut_off();
                    if self.chimes() {
                        self.speech.play(chime());
                        self.queued_after_flush = true;
                        // The chime is not recorded, unless the user is
                        // already talking: right after the wake word, the
                        // first words would be lost.
                        if self.chime_guard && !self.core.speech_started() {
                            self.guard_samples =
                                (CHIME_GUARD_SECONDS * SAMPLE_RATE as f32) as usize;
                        }
                    }
                }
                CoreOutput::CheckWake(word, id) => self.check_wake(word, id),
                CoreOutput::Effect(Effect::StopSpeaking) => self.cut_off(),
                CoreOutput::Effect(Effect::StartCapture | Effect::StopCapture) => {}
                CoreOutput::Paused(samples, mark) => self.recognize_ahead(samples, mark),
                CoreOutput::Utterance(samples) => {
                    // Recognized ahead with nothing said since: that text
                    // is this utterance's, ready or nearly.
                    if let Some(ahead) = self.ahead.take() {
                        if self.core.last_mark() == Some(ahead.mark) {
                            *lock(&self.recognized) = Some((samples.len(), ahead.result));
                        }
                    }
                    utterance = Some(samples);
                }
            }
        }
        self.sync_microphone();
        utterance
    }

    /// Handles one input. Returns what the user said once they finished, to
    /// be passed to [`VoiceLink::transcribe`].
    pub fn feed(&mut self, input: VoiceInput) -> Option<Vec<f32>> {
        if matches!(input, VoiceInput::Frame(_)) {
            self.heard_microphone();
        }
        let outputs = match input {
            VoiceInput::Frame(frame) if self.check.is_some() => {
                self.check_frame(&frame);
                return None;
            }
            VoiceInput::Frame(frame) => {
                if self.guard_samples > 0 {
                    self.guard_samples = self.guard_samples.saturating_sub(frame.len());
                    return None;
                }
                let mut outputs = self.core.feed(&frame);
                if outputs.is_empty() {
                    outputs = self.finish_if_complete();
                }
                outputs
            }
            VoiceInput::Speech(SpeechEvent::Idle) => {
                if !self.idle_for_real() {
                    // An earlier reply's end; this one is still being said.
                    return None;
                }
                self.speaking = false;
                self.core.set_playing(false);
                let after = self.listen_after.take();
                let mut outputs = Vec::new();
                if after != Some(AfterVoice::Answer)
                    && self.core.machine().state() == State::Speaking
                {
                    outputs = self.core.event(Event::ReplyFinished);
                }
                if let Some(after) = after {
                    outputs.extend(self.listen_after_voice(after));
                }
                outputs
            }
            VoiceInput::Speech(SpeechEvent::Failed(why)) => {
                eprintln!("A sentence was not spoken: {why}");
                Vec::new()
            }
            VoiceInput::Speech(SpeechEvent::VoiceLost(why)) => {
                eprintln!("The voice stopped working: {why}");
                let text = lost_voice_text(&why, &self.speech_server);
                self.voice_news.push(VoiceNews::Lost(text));
                self.set_voiced(false);
                Vec::new()
            }
            VoiceInput::Speech(SpeechEvent::VoiceStandIn { why, voice }) => {
                eprintln!("The voice stopped working ({why}); {voice} speaks instead");
                self.voice_news.push(VoiceNews::StandIn { why, voice });
                Vec::new()
            }
            VoiceInput::Speech(SpeechEvent::VoiceBack(name)) => {
                eprintln!("The voice works again: {name}");
                self.voice_news.push(VoiceNews::Back(name));
                self.set_voiced(true);
                Vec::new()
            }
            VoiceInput::WakeChecked { id, heard } => self.core.wake_checked(id, heard),
        };
        self.apply(outputs)
    }

    /// Listens without the wake word now that the bot's voice has stopped;
    /// the microphone opens only now, so the bot cannot answer itself.
    fn listen_after_voice(&mut self, after: AfterVoice) -> Vec<CoreOutput> {
        match after {
            AfterVoice::Answer => self.core.event(Event::PushToTalk),
            AfterVoice::FollowUp => {
                let Some(seconds) = self.follow_up.filter(|_| self.may_follow_up()) else {
                    return Vec::new();
                };
                let outputs = self.core.listen_window(seconds);
                if voice_debug() && !outputs.is_empty() {
                    eprintln!("listening for a follow-up, {seconds} s, no wake word needed");
                }
                if !outputs.is_empty() {
                    self.guard_samples = (ECHO_TAIL_SECONDS * SAMPLE_RATE as f32) as usize;
                }
                outputs
            }
        }
    }

    /// Whether a follow-up window may open now: the voice may speak (not
    /// muted, not on a call, no do-not-disturb), the microphone picks up no
    /// music or video and the microphone test does not run.
    fn may_follow_up(&self) -> bool {
        self.follow_up.is_some()
            && self
                .follow_up_paused_until
                .is_none_or(|until| std::time::Instant::now() >= until)
            && self.speaks()
            && !self.hushed
            && !self.core.hears_media()
            && self.check.is_none()
    }

    /// Starts the microphone test: what is being said or recorded stops,
    /// and until the test ends the microphone's frames go to it.
    pub fn start_mic_check(&mut self, wait_seconds: f32) {
        // Asked for just now, so say it again if the microphone fails.
        if self.microphone.is_none() {
            self.mic_watch.told = false;
        }
        self.hush();
        self.check_events.clear();
        self.check = Some(crate::miccheck::MicCheck::new(
            self.core.settings(),
            wait_seconds,
        ));
        self.sync_microphone();
    }

    /// Ends the microphone test now: what was said so far, to be
    /// transcribed, or what to check when nothing was said. `None` when no
    /// test was running.
    pub fn stop_mic_check(&mut self) -> Option<Result<Vec<f32>, String>> {
        let finished = self.check.take().map(|mut check| check.finish());
        self.check_events.clear();
        self.sync_microphone();
        finished
    }

    /// Whether the microphone test runs.
    pub fn checking_mic(&self) -> bool {
        self.check.is_some()
    }

    /// What the microphone test found since the last call.
    pub fn take_check_events(&mut self) -> Vec<crate::miccheck::CheckEvent> {
        std::mem::take(&mut self.check_events)
    }

    fn check_frame(&mut self, frame: &[f32]) {
        use crate::miccheck::{CheckEvent, MicCheckStatus};
        let Some(check) = self.check.as_mut() else {
            return;
        };
        let status = check.push(frame);
        self.check_events.push(CheckEvent::Level {
            level: check.level(),
            mark: check.speech_mark(),
            hearing: check.hearing(),
        });
        let done = match status {
            MicCheckStatus::Going => return,
            MicCheckStatus::Heard(samples) => CheckEvent::Heard(samples),
            MicCheckStatus::NothingHeard => CheckEvent::Nothing(check.advice()),
        };
        self.check_events.push(done);
        self.check = None;
        self.sync_microphone();
    }

    /// Recognizes what was said during a short pause, so the text is
    /// ready when the full pause ends it. With `quick_finish` it also
    /// answers right then when what was said is clearly a whole request.
    pub fn set_recognize_ahead(&mut self, on: bool, quick_finish: bool) {
        self.core
            .set_quick_pause(on.then_some(crate::core::QUICK_PAUSE_SECONDS));
        self.quick_finish = on && quick_finish;
    }

    /// What wakes the bot hands-free: the configured wake phrase, or the
    /// phrase the saved wake word was taught as when the bot was renamed
    /// since.
    pub fn wake_phrase(&self) -> &str {
        &self.wake_phrase
    }

    /// Recognizes the wake word's audio on its own thread and tells the
    /// core whether the bot's name is in it.
    fn check_wake(&mut self, word: Vec<f32>, id: u64) {
        let transcriber = Arc::clone(&self.transcriber);
        let answer = self.inputs_tx.clone();
        let (phrase, name) = (self.wake_phrase.clone(), self.bot_name.clone());
        std::thread::spawn(move || {
            let text = lock(&transcriber).transcribe(&crate::wakecheck::prepare(&word));
            let heard = match &text {
                Ok(text) => crate::wakecheck::hears_wake_word(text, &phrase, &name),
                // Speech recognition failing must not make the bot deaf.
                Err(_) => true,
            };
            if voice_debug() {
                eprintln!("wake word check heard {text:?}");
            }
            let _ = answer.send(VoiceInput::WakeChecked { id, heard });
        });
    }

    /// Recognizes what was said up to a short pause, on its own thread, so
    /// the text is ready if the pause turns out to be the end.
    fn recognize_ahead(&mut self, samples: Vec<f32>, mark: u64) {
        // One may still run for an earlier pause; this one waits its turn.
        // When yet another pause comes meanwhile, only the newest matters.
        let turn = self.aheads.fetch_add(1, Ordering::SeqCst) + 1;
        let newest = Arc::clone(&self.aheads);
        let result = Arc::new(Mutex::new(None));
        let done = Arc::clone(&result);
        let transcriber = Arc::clone(&self.transcriber);
        let heard = Arc::clone(&self.heard_language);
        std::thread::spawn(move || {
            let mut transcriber = lock(&transcriber);
            if newest.load(Ordering::SeqCst) != turn {
                // Whoever still waits for this one goes on without it.
                *lock(&done) = Some(Ok(String::new()));
                return;
            }
            let text = transcriber.transcribe(&samples);
            let text = speech_only(text, transcriber.sureness());
            *lock(&heard) = transcriber.heard_language();
            drop(transcriber);
            *lock(&done) = Some(text);
        });
        self.ahead = Some(Ahead {
            mark,
            result,
            checked: false,
            told: false,
        });
    }

    /// What was said up to a short pause, for starting on an answer while
    /// the full pause goes on.
    pub fn pause(&mut self) -> Pause {
        let on = |ahead: &Ahead| self.core.current_mark() == Some(ahead.mark);
        let Some(ahead) = self.ahead.as_ref().filter(|ahead| on(ahead)) else {
            return Pause::default();
        };
        let said = match lock(&ahead.result).as_ref() {
            Some(Ok(text)) if !ahead.told && !text.trim().is_empty() => Some(text.clone()),
            _ => None,
        };
        if let (Some(ahead), true) = (self.ahead.as_mut(), said.is_some()) {
            ahead.told = true;
        }
        Pause { on: true, said }
    }

    /// Ends the recording when the text recognized ahead reads as a whole
    /// request and the user has not gone on talking.
    fn finish_if_complete(&mut self) -> Vec<CoreOutput> {
        if !self.quick_finish {
            return Vec::new();
        }
        let Some(ahead) = self.ahead.as_mut().filter(|ahead| !ahead.checked) else {
            return Vec::new();
        };
        let complete = match lock(&ahead.result).as_ref() {
            None => return Vec::new(),
            Some(Ok(text)) => alwaysbot_core::unfinished::sounds_complete(text),
            Some(Err(_)) => false,
        };
        ahead.checked = true;
        if !complete {
            return Vec::new();
        }
        let mark = ahead.mark;
        let outputs = self.core.finish_early(mark);
        if !outputs.is_empty() {
            alwaysbot_core::timing::mark("whole request recognized during a short pause");
        }
        outputs
    }

    /// Turns an utterance into text, off the event loop.
    pub fn transcribe(&self, samples: Vec<f32>) -> JoinHandle<Result<String, AudioError>> {
        let ahead = lock(&self.recognized)
            .take()
            .filter(|(len, _)| *len == samples.len())
            .map(|(_, result)| result);
        let transcriber = Arc::clone(&self.transcriber);
        let heard = Arc::clone(&self.heard_language);
        tokio::task::spawn_blocking(move || {
            if let Some(result) = ahead {
                // Waits for the recognition that is running anyway rather
                // than starting another behind it.
                loop {
                    if let Some(done) = lock(&result).take() {
                        if done.is_ok() {
                            alwaysbot_core::timing::mark("speech recognized during the pause");
                            return done;
                        }
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
            let mut transcriber = transcriber.lock().unwrap_or_else(|e| e.into_inner());
            let text = transcriber.transcribe(&samples);
            let text = speech_only(text, transcriber.sureness());
            *lock(&heard) = transcriber.heard_language();
            text
        })
    }

    /// The language the last utterance was in, when a second language is
    /// set and speech recognition told them apart; `None` otherwise. Read
    /// it once [`Self::transcribe`] has answered.
    pub fn heard_language(&self) -> Option<String> {
        lock(&self.heard_language).clone()
    }

    /// Speaks one sentence of a reply, unless the bot has to stay quiet.
    /// While hushed for a video, only a reply to something the user said
    /// out loud is spoken.
    pub fn say(&mut self, sentence: &str) {
        let asked_aloud = matches!(
            self.core.machine().state(),
            State::Thinking | State::Speaking | State::Listening
        );
        if self.speaks() && (!self.hushed || asked_aloud) {
            // An answer to something said in the second language is said
            // in its voice; anything else in the usual one.
            let language = if asked_aloud {
                self.heard_language()
            } else {
                None
            };
            if language != self.speaking_language {
                self.speech.set_language(language.clone());
                self.speaking_language = language;
            }
            self.speaking = true;
            self.core.set_playing(true);
            self.speech.say(sentence);
            self.queued_after_flush = true;
        }
    }

    /// Plays a voice sample, such as the settings window's preview, through
    /// the bot's own speakers (so the echo canceller knows it). Refused,
    /// with why, while the bot may not speak or is busy.
    pub fn play_sample(&mut self, audio: crate::Pcm) -> Result<(), &'static str> {
        if self.call_muted {
            return Err("The bot is muted for a call, so it says nothing out loud.");
        }
        if self.muted {
            return Err("The bot is muted. Unmute it to hear the voice.");
        }
        if !self.core.machine().may_speak() {
            return Err("Do-not-disturb is on, so the bot says nothing out loud.");
        }
        let state = self.core.machine().state();
        if self.speaking || !matches!(state, State::Idle | State::Sleeping) {
            return Err("The bot is busy talking or listening. Try again in a moment.");
        }
        self.speaking = true;
        self.core.set_playing(true);
        self.speech.play(audio);
        self.flush();
        Ok(())
    }

    /// Asks the user something and listens for the answer once the question
    /// was said. Without a voice to say it, it listens straight away.
    pub fn ask(&mut self, question: &str) {
        if self.speaks() {
            self.speaking = true;
            self.listen_after = Some(AfterVoice::Answer);
            self.core.set_playing(true);
            self.speech.say(question);
            self.flush();
        } else {
            self.push_to_talk();
        }
    }

    /// The question is settled; do not start listening for its answer.
    pub fn stop_asking(&mut self) {
        if self.listen_after == Some(AfterVoice::Answer) {
            self.listen_after = None;
        }
    }

    /// The brain finished a reply, or failed to. `spoken` says whether the
    /// question came in through the microphone.
    pub fn reply_done(&mut self, ok: bool, spoken: bool) {
        let skip = std::mem::take(&mut self.skip_follow_up);
        if !ok {
            self.cut_off();
            if spoken {
                let outputs = self.core.event(Event::ReplyFailed);
                self.apply(outputs);
            }
            return;
        }
        if spoken {
            let outputs = self.core.event(Event::ReplyStarted);
            self.apply(outputs);
        }
        if self.speaking {
            // A question asked out loud and answered out loud: once the
            // answer was heard, the user may go on without the wake word.
            if spoken && !skip && self.listen_after.is_none() && self.may_follow_up() {
                self.listen_after = Some(AfterVoice::FollowUp);
            }
            // `SpeechEvent::Idle` ends the reply once it was spoken.
            self.flush();
        } else if spoken {
            // Answered in text only: no window, back to the wake word.
            let outputs = self.core.event(Event::ReplyFinished);
            self.apply(outputs);
        }
    }

    /// What the user said was dealt with without the brain, and nothing
    /// more is coming: the thinking ends, once a line still being said is
    /// over. No follow-up window opens; the wake word is next.
    pub fn settled(&mut self) {
        if self.thinking() {
            self.skip_next_follow_up();
            self.reply_done(true, true);
        }
    }

    /// Nothing could be made of what the user said.
    pub fn not_understood(&mut self) {
        let outputs = self.core.event(Event::ReplyFailed);
        self.apply(outputs);
    }

    /// The user clicked the bot or typed to it: wakes it if it nodded off,
    /// and starts its idle time again.
    pub fn nudge(&mut self) {
        let outputs = self.core.event(Event::Touched);
        self.apply(outputs);
    }

    /// Listens again, quietly, right after an utterance that sounded
    /// unfinished, so the user can finish the thought. Gives up after
    /// `wait_seconds` without speech; the link is then idle.
    pub fn listen_on(&mut self, wait_seconds: f32) {
        let outputs = self.core.listen_on(wait_seconds);
        self.apply(outputs);
    }

    /// Listens right now, without the wake word.
    pub fn push_to_talk(&mut self) {
        // Asked for just now, so say it again if the microphone fails.
        if self.microphone.is_none() {
            self.mic_watch.told = false;
        }
        let outputs = self.core.event(Event::PushToTalk);
        self.apply(outputs);
    }

    /// Stops what is being said or recorded.
    pub fn hush(&mut self) {
        self.listen_after = None;
        self.cut_off();
        let outputs = self.core.event(Event::Cancel);
        self.apply(outputs);
    }

    pub fn set_dnd(&mut self, on: bool) {
        if on {
            self.listen_after = None;
        }
        let outputs = self.core.set_dnd(on);
        self.apply(outputs);
        if on && self.speaking {
            self.cut_off();
        }
    }

    /// Turns the microphone and the bot's voice off, or on again. Muting
    /// closes the microphone device; the choice is kept for the next start.
    pub fn toggle_mute(&mut self) -> bool {
        self.set_muted(!self.muted);
        self.muted
    }

    /// Mutes or unmutes; see [`Self::toggle_mute`].
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        if muted {
            self.listen_after = None;
        }
        let outputs = self.core.set_mic_off(self.silenced());
        self.apply(outputs);
        if self.muted {
            self.cut_off();
        }
        if let Some(file) = &self.mute_file {
            let _ = alwaysbot_core::mic::MicSwitch { muted }.save(file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FixedTranscriber, MarkerWake, PausingPlayer, RecordingSynth};
    use alwaysbot_core::config::VoiceConfig;
    use std::sync::atomic::AtomicUsize;

    /// A home with only a Piper voice file, nothing answering as a speech
    /// server and no `piper` program.
    fn voice_file_only() -> (tempfile::TempDir, Paths, Config) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        let mut config = Config::default();
        config.voice.server.url = "http://127.0.0.1:1/v1/audio/speech".to_string();
        config.voice.piper = dir.path().join("no-piper").display().to_string();
        std::fs::create_dir_all(dir.path().join("models")).unwrap();
        std::fs::write(paths.voice_model(&config), b"x").unwrap();
        (dir, paths, config)
    }

    #[test]
    fn the_system_voice_speaks_when_neither_server_nor_piper_can() {
        let (_dir, paths, mut config) = voice_file_only();
        let engine = speech_engine_with(&paths, &config, || Some(SystemVoice::MacSay));
        assert_eq!(engine, Ok(SpeechEngine::System(SystemVoice::MacSay)));

        // Turned off, or asked for Piper by name, it is not used.
        config.voice.system_voice = false;
        assert!(speech_engine_with(&paths, &config, || Some(SystemVoice::MacSay)).is_err());
        config.voice.system_voice = true;
        config.voice.engine = VoiceEngine::Piper;
        assert!(speech_engine_with(&paths, &config, || Some(SystemVoice::Espeak)).is_err());
    }

    #[test]
    fn without_a_voice_the_error_says_which_part_is_missing_and_how_to_get_it() {
        let (_dir, paths, config) = voice_file_only();
        let error = speech_engine_with(&paths, &config, || None).unwrap_err();
        assert!(error.contains("Piper voice is in place"), "{error}");
        assert!(error.contains("is not installed"), "{error}");
        assert!(error.contains(piper_install()), "{error}");

        std::fs::remove_file(paths.voice_model(&config)).unwrap();
        let error = speech_engine_with(&paths, &config, || None).unwrap_err();
        assert!(error.contains("there is no Piper voice"), "{error}");
        assert!(error.contains(piper_install()), "{error}");
    }

    /// Counts how often the microphone was opened and how many are open.
    #[derive(Clone, Default)]
    struct Device {
        opened: Arc<AtomicUsize>,
        open_now: Arc<AtomicUsize>,
    }

    struct Held(Arc<AtomicUsize>);

    impl Drop for Held {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl Device {
        fn opener(&self) -> MicOpener {
            let device = self.clone();
            Box::new(move |_inputs| {
                device.opened.fetch_add(1, Ordering::SeqCst);
                device.open_now.fetch_add(1, Ordering::SeqCst);
                Ok((
                    Box::new(Held(Arc::clone(&device.open_now))) as OpenMic,
                    None,
                ))
            })
        }

        fn opened(&self) -> usize {
            self.opened.load(Ordering::SeqCst)
        }

        fn is_open(&self) -> bool {
            self.open_now.load(Ordering::SeqCst) > 0
        }
    }

    fn mic_link(device: &Device, mute_file: Option<std::path::PathBuf>) -> VoiceLink {
        let (link, _inputs) = VoiceLink::from_parts(
            Box::new(MarkerWake),
            Box::new(FixedTranscriber("hi")),
            Box::new(RecordingSynth::default()),
            Box::new(PausingPlayer(std::time::Duration::ZERO)),
            &Config::default(),
        );
        link.with_microphone(device.opener(), mute_file)
    }

    /// Hears the same words every time and counts how often it was asked.
    struct CountingTranscriber(&'static str, Arc<AtomicUsize>);

    impl Transcriber for CountingTranscriber {
        fn transcribe(&mut self, _: &[f32]) -> Result<String, AudioError> {
            self.1.fetch_add(1, Ordering::SeqCst);
            Ok(self.0.to_string())
        }
    }

    /// A link that hears `words`, recognizing ahead during short pauses,
    /// listening after push-to-talk, past the chime's guard.
    fn ahead_link(words: &'static str, quick: bool) -> (VoiceLink, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let (mut link, _inputs) = VoiceLink::from_parts(
            Box::new(MarkerWake),
            Box::new(CountingTranscriber(words, Arc::clone(&calls))),
            Box::new(RecordingSynth::default()),
            Box::new(PausingPlayer(std::time::Duration::ZERO)),
            &Config::default(),
        );
        link.set_recognize_ahead(true, quick);
        link.push_to_talk();
        for _ in 0..4 {
            assert!(link.feed(VoiceInput::Frame(vec![0.0; 1600])).is_none());
        }
        (link, calls)
    }

    /// Feeds 0.1 s frames of `level` and lets recognition on other threads
    /// run; returns the utterance once there is one, with the frames fed.
    fn feed_frames(link: &mut VoiceLink, level: f32, frames: usize) -> Option<(Vec<f32>, usize)> {
        for i in 1..=frames {
            let frame: Vec<f32> = (0..1600)
                .map(|n| if n % 2 == 0 { level } else { -level })
                .collect();
            if let Some(utterance) = link.feed(VoiceInput::Frame(frame)) {
                return Some((utterance, i));
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        None
    }

    #[tokio::test]
    async fn text_recognized_during_the_pause_is_used_without_recognizing_again() {
        let (mut link, calls) = ahead_link("What's the weather?", false);
        assert!(feed_frames(&mut link, 0.3, 6).is_none());
        // The full 0.8 s pause ends it: no quick finish.
        let (utterance, frames) = feed_frames(&mut link, 0.0, 20).expect("an utterance");
        assert_eq!(frames, 8);
        let text = link.transcribe(utterance).await.unwrap().unwrap();
        assert_eq!(text, "What's the weather?");
        assert_eq!(calls.load(Ordering::SeqCst), 1, "recognized once, ahead");
    }

    #[tokio::test]
    async fn a_short_pause_tells_its_text_once_until_the_user_goes_on() {
        let (mut link, _calls) = ahead_link("Tell me a joke.", false);
        assert!(feed_frames(&mut link, 0.3, 6).is_none());
        assert_eq!(link.pause(), Pause::default());
        assert!(feed_frames(&mut link, 0.0, 5).is_none());
        let told = link.pause();
        assert!(told.on);
        assert_eq!(told.said.as_deref(), Some("Tell me a joke."));
        assert_eq!(
            link.pause(),
            Pause {
                on: true,
                said: None
            }
        );
        assert!(feed_frames(&mut link, 0.3, 1).is_none());
        assert_eq!(link.pause(), Pause::default());
    }

    #[tokio::test]
    async fn a_whole_request_is_answered_after_the_short_pause() {
        let (mut link, calls) = ahead_link("What's the weather?", true);
        assert!(feed_frames(&mut link, 0.3, 6).is_none());
        let (utterance, frames) = feed_frames(&mut link, 0.0, 20).expect("an utterance");
        assert!(frames < 8, "ended after {frames} quiet frames");
        assert!(link.thinking());
        let text = link.transcribe(utterance).await.unwrap().unwrap();
        assert_eq!(text, "What's the weather?");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn an_unfinished_request_waits_for_the_full_pause() {
        let (mut link, calls) = ahead_link("What is the", true);
        assert!(feed_frames(&mut link, 0.3, 6).is_none());
        let (_, frames) = feed_frames(&mut link, 0.0, 20).expect("an utterance");
        assert_eq!(frames, 8);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn talking_on_after_the_short_pause_recognizes_everything_again() {
        let (mut link, calls) = ahead_link("What's the weather?", true);
        assert!(feed_frames(&mut link, 0.3, 6).is_none());
        // A breath, shorter than recognition needs to end it early here:
        // the sleep in `feed_frames` gives the ahead thread time, but
        // speech comes back on the very next frame.
        assert!(link.feed(VoiceInput::Frame(vec![0.0; 1600])).is_none());
        assert!(link.feed(VoiceInput::Frame(vec![0.0; 1600])).is_none());
        assert!(feed_frames(&mut link, 0.3, 4).is_none());
        let (utterance, _) = feed_frames(&mut link, 0.0, 20).expect("an utterance");
        link.transcribe(utterance).await.unwrap().unwrap();
        // Once ahead for the first part (maybe), once ahead for the whole,
        // and nothing after the end.
        let asked = calls.load(Ordering::SeqCst);
        assert!((1..=2).contains(&asked), "{asked}");
    }

    #[tokio::test]
    async fn muting_closes_the_microphone_and_unmuting_opens_it() {
        let device = Device::default();
        let mut link = mic_link(&device, None);
        assert!(device.is_open() && link.microphone_open());

        assert!(link.toggle_mute());
        assert!(!device.is_open(), "the device itself is closed");
        assert!(link.view().muted);
        // Push-to-talk does nothing while muted, so nothing opens.
        link.push_to_talk();
        assert!(!device.is_open());

        assert!(!link.toggle_mute());
        assert!(device.is_open());
        assert_eq!(device.opened(), 2);
    }

    #[tokio::test]
    async fn the_mute_choice_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mic.json");
        let device = Device::default();
        let mut first = mic_link(&device, Some(file.clone()));
        first.toggle_mute();
        drop(first);

        let device = Device::default();
        let mut second = mic_link(&device, Some(file.clone()));
        assert!(second.view().muted);
        assert_eq!(
            device.opened(),
            0,
            "a muted start never opens the microphone"
        );
        second.toggle_mute();
        assert!(device.is_open());

        let device = Device::default();
        let third = mic_link(&device, Some(file));
        assert!(!third.view().muted);
        assert!(device.is_open());
    }

    #[tokio::test]
    async fn a_call_mutes_without_touching_the_users_own_mute() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mic.json");
        let device = Device::default();
        let mut link = mic_link(&device, Some(file.clone()));
        assert!(device.is_open());

        link.set_call_muted(true);
        assert!(!device.is_open(), "a call closes the microphone");
        assert!(link.view().muted && link.call_muted());
        assert!(!link.view().speaks, "and nothing is said");
        link.push_to_talk();
        assert!(!link.listening() && !device.is_open());
        assert!(
            !alwaysbot_core::mic::MicSwitch::load(&file).muted,
            "a call is never saved as the user's mute"
        );

        link.set_call_muted(false);
        assert!(device.is_open(), "back after the call");

        // Muted by hand before the call: still muted after it.
        link.toggle_mute();
        link.set_call_muted(true);
        link.set_call_muted(false);
        assert!(link.muted_by_user() && !device.is_open());
        // Unmuted by hand during a call: the call still keeps it closed.
        link.set_call_muted(true);
        link.toggle_mute();
        assert!(!link.muted_by_user() && !device.is_open());
        link.set_call_muted(false);
        assert!(device.is_open());
    }

    #[tokio::test]
    async fn do_not_disturb_opens_the_microphone_only_to_record() {
        let device = Device::default();
        let mut link = mic_link(&device, None);
        link.set_dnd(true);
        assert!(!device.is_open(), "no wake word to listen for");

        link.push_to_talk();
        assert!(link.listening());
        assert!(device.is_open());
        link.hush();
        assert!(!device.is_open());

        link.set_dnd(false);
        assert!(device.is_open());
    }

    #[tokio::test]
    async fn without_a_wake_word_the_microphone_opens_only_to_record() {
        let device = Device::default();
        let mut link = mic_link(&device, None);
        link.core.set_talk_over(false);
        link.set_abilities(false, true);
        assert!(!device.is_open(), "nothing to listen for");
        link.push_to_talk();
        assert!(device.is_open());
        link.hush();
        assert!(!device.is_open());
    }

    #[tokio::test]
    async fn the_microphone_test_uses_the_links_own_stream() {
        use crate::miccheck::CheckEvent;
        let device = Device::default();
        let mut link = mic_link(&device, None);
        link.core.set_talk_over(false);
        link.set_abilities(false, true);
        assert!(!device.is_open());

        link.start_mic_check(1.0);
        assert!(link.checking_mic());
        assert!(device.is_open(), "the test opens the link's microphone");

        // The wake word and recording do not see the test's sound.
        for _ in 0..5 {
            assert_eq!(link.feed(VoiceInput::Frame(vec![0.3; 1600])), None);
        }
        assert!(!link.listening());
        let mut events = link.take_check_events();
        assert!(matches!(events[0], CheckEvent::Level { level, .. } if level > 0.5));
        for _ in 0..10 {
            link.feed(VoiceInput::Frame(vec![0.0; 1600]));
        }
        events.extend(link.take_check_events());
        assert!(
            matches!(events.last(), Some(CheckEvent::Heard(samples)) if !samples.is_empty()),
            "{:?}",
            events.last().map(|e| matches!(e, CheckEvent::Level { .. }))
        );
        assert!(!link.checking_mic());
        assert!(!device.is_open(), "closed again without a wake word");
    }

    #[tokio::test]
    async fn the_microphone_test_stops_at_once_and_opens_a_muted_microphone() {
        let device = Device::default();
        let mut link = mic_link(&device, None);
        link.toggle_mute();
        assert!(!device.is_open());
        link.start_mic_check(5.0);
        assert!(device.is_open());
        assert!(link.stop_mic_check().unwrap().is_err(), "nothing was said");
        assert!(!link.checking_mic());
        assert!(!device.is_open(), "still muted");
        assert!(link.take_check_events().is_empty());
        assert!(link.stop_mic_check().is_none());

        // Stop while talking keeps what was said.
        link.start_mic_check(5.0);
        link.feed(VoiceInput::Frame(vec![0.3; 1600]));
        let said = link.stop_mic_check().unwrap().unwrap();
        assert!(said.len() >= 1600);
    }

    #[tokio::test]
    async fn listening_on_after_a_fragment_is_quiet_and_gives_up() {
        use crate::testing::{wake_frame, FRAME};
        let (mut link, _synth) = link(true, true);
        link.feed(VoiceInput::Frame(wake_frame()));
        assert!(link.listening());
        // Nothing to go on from while listening.
        link.listen_on(1.0);
        for _ in 0..4 {
            link.feed(VoiceInput::Frame(vec![0.0; FRAME]));
        }
        let mut said = None;
        for frame in [vec![0.5; FRAME], vec![0.5; FRAME]] {
            said = said.or(link.feed(VoiceInput::Frame(frame)));
        }
        for _ in 0..30 {
            said = said.or(link.feed(VoiceInput::Frame(vec![0.0; FRAME])));
        }
        assert!(said.is_some());
        assert!(link.thinking());

        // The fragment sounded unfinished: listen on.
        link.listen_on(0.5);
        assert!(link.listening());
        // Nobody goes on: it gives up and is idle.
        for _ in 0..6 {
            link.feed(VoiceInput::Frame(vec![0.0; FRAME]));
        }
        assert!(!link.listening() && !link.thinking());
    }

    #[tokio::test]
    async fn a_microphone_that_fails_to_open_is_reported() {
        let (link, _inputs) = VoiceLink::from_parts(
            Box::new(MarkerWake),
            Box::new(FixedTranscriber("hi")),
            Box::new(RecordingSynth::default()),
            Box::new(PausingPlayer(std::time::Duration::ZERO)),
            &Config::default(),
        );
        let mut link = link.with_microphone(
            Box::new(|_| Err(AudioError::Missing("no microphone".to_string()))),
            None,
        );
        let trouble = link.take_mic_trouble().unwrap();
        assert!(trouble.contains("no microphone"), "{trouble}");
        assert!(link.take_mic_trouble().is_none());
    }

    /// Lets time pass for a link: a look every tenth of a second.
    struct Clock(Instant, SystemTime);

    impl Clock {
        fn new() -> Self {
            Self(Instant::now(), SystemTime::now())
        }

        fn pass(&mut self, link: &mut VoiceLink, seconds: u64) {
            for _ in 0..seconds * 10 {
                self.0 += Duration::from_millis(100);
                self.1 += Duration::from_millis(100);
                link.tend(self.0, self.1);
            }
        }

        /// The same, with what came in handled before each look, as a front
        /// end does. Needed once the bot made a sound: the end of its chime
        /// comes from the player's thread at a moment of its own, and while
        /// anything waits the microphone does not count as silent.
        fn pass_handling_inputs(&mut self, link: &mut VoiceLink, seconds: u64) {
            for _ in 0..seconds * 10 {
                while let Ok(input) = link.inputs.try_recv() {
                    link.feed(input);
                }
                self.0 += Duration::from_millis(100);
                self.1 += Duration::from_millis(100);
                link.tend(self.0, self.1);
            }
        }

        /// The computer sleeps: only the clock on the wall goes on.
        fn sleep(&mut self, link: &mut VoiceLink, seconds: u64) {
            self.1 += Duration::from_secs(seconds);
            link.tend(self.0, self.1);
        }
    }

    #[tokio::test]
    async fn a_microphone_that_falls_silent_is_opened_again() {
        let device = Device::default();
        let mut link = mic_link(&device, None);
        let mut clock = Clock::new();
        link.feed(VoiceInput::Frame(vec![0.0; 1600]));
        clock.pass(&mut link, 2);
        assert_eq!(device.opened(), 1, "a short gap is no reason");
        clock.pass(&mut link, 3);
        assert_eq!(device.opened(), 2);
        assert!(link.take_mic_trouble().is_none(), "it may work already");
        // It does not: the user hears about it once, and the tries thin out.
        clock.pass(&mut link, 300);
        assert!((5..=9).contains(&device.opened()), "{}", device.opened());
        let trouble = link.take_mic_trouble().unwrap();
        assert!(trouble.contains("sends no sound"), "{trouble}");
        clock.pass(&mut link, 100);
        assert!(link.take_mic_trouble().is_none());
        // Never two streams at once.
        assert_eq!(device.open_now.load(Ordering::SeqCst), 1);
        link.feed(VoiceInput::Frame(vec![0.0; 1600]));
        let news = link.take_mic_trouble().unwrap();
        assert!(news.contains("works again"), "{news}");
    }

    #[tokio::test]
    async fn a_recording_without_sound_ends() {
        let device = Device::default();
        let mut link = mic_link(&device, None);
        let mut clock = Clock::new();
        link.push_to_talk();
        link.feed(VoiceInput::Frame(vec![0.0; 1600]));
        assert!(link.listening());
        clock.pass_handling_inputs(&mut link, 5);
        assert!(!link.listening());
        assert_eq!(device.opened(), 2);
    }

    #[tokio::test]
    async fn after_the_computer_slept_the_microphone_starts_afresh() {
        let device = Device::default();
        let mut link = mic_link(&device, None);
        let mut clock = Clock::new();
        clock.pass(&mut link, 1);
        link.push_to_talk();
        clock.sleep(&mut link, 3600);
        assert_eq!(device.opened(), 2);
        assert!(!link.listening(), "half a question from before is dropped");
        assert!(link.take_mic_trouble().is_none());
    }

    #[tokio::test]
    async fn a_muted_microphone_is_left_alone() {
        let device = Device::default();
        let mut link = mic_link(&device, None);
        let mut clock = Clock::new();
        link.set_muted(true);
        clock.pass(&mut link, 30);
        clock.sleep(&mut link, 3600);
        assert_eq!(device.opened(), 1);
        assert!(!link.microphone_open());
    }

    #[tokio::test]
    async fn sound_still_waiting_to_be_handled_is_no_silence() {
        let device = Device::default();
        let mut link = mic_link(&device, None);
        let mut clock = Clock::new();
        link.inputs_tx
            .send(VoiceInput::Frame(vec![0.0; 1600]))
            .unwrap();
        clock.pass(&mut link, 30);
        assert_eq!(device.opened(), 1);
    }

    #[tokio::test]
    async fn a_microphone_that_could_not_be_opened_is_tried_again() {
        let works = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (link, _inputs) = VoiceLink::from_parts(
            Box::new(MarkerWake),
            Box::new(FixedTranscriber("hi")),
            Box::new(RecordingSynth::default()),
            Box::new(PausingPlayer(Duration::ZERO)),
            &Config::default(),
        );
        let ready = Arc::clone(&works);
        let mut link = link.with_microphone(
            Box::new(move |_| {
                if ready.load(Ordering::SeqCst) {
                    Ok((Box::new(()) as OpenMic, None))
                } else {
                    Err(AudioError::Missing("no microphone".to_string()))
                }
            }),
            None,
        );
        let mut clock = Clock::new();
        assert!(link.take_mic_trouble().is_some());
        clock.pass(&mut link, 30);
        assert!(link.take_mic_trouble().is_none(), "said once");
        assert!(!link.microphone_open());
        works.store(true, Ordering::SeqCst);
        clock.pass(&mut link, 60);
        assert!(link.microphone_open());
    }

    #[tokio::test]
    async fn another_default_microphone_is_followed() {
        let device = Device::default();
        let mut link = mic_link(&device, None);
        let choice = Arc::new(Mutex::new(Some("Built-in".to_string())));
        let asked = Arc::clone(&choice);
        link.mic_now = Some(Box::new(move || lock(&asked).clone()));
        let mut clock = Clock::new();
        clock.pass(&mut link, 6);
        assert_eq!(device.opened(), 1);
        link.feed(VoiceInput::Frame(vec![0.0; 1600]));
        *lock(&choice) = Some("Headset".to_string());
        for _ in 0..6 {
            clock.pass(&mut link, 1);
            link.feed(VoiceInput::Frame(vec![0.0; 1600]));
        }
        assert_eq!(device.opened(), 2);
    }

    fn link(hands_free: bool, voiced: bool) -> (VoiceLink, crate::testing::RecordingSynth) {
        use crate::testing::{MarkerWake, PausingPlayer, RecordingSynth};
        let synth = RecordingSynth::default();
        let wake: Box<dyn WakeDetector> = if hands_free {
            Box::new(MarkerWake)
        } else {
            Box::new(NoWake)
        };
        let (mut link, _inputs) = VoiceLink::from_parts(
            wake,
            Box::new(crate::testing::FixedTranscriber("hello")),
            Box::new(synth.clone()),
            Box::new(PausingPlayer(std::time::Duration::from_millis(1))),
            &Config::default(),
        );
        link.set_abilities(hands_free, voiced);
        (link, synth)
    }

    #[test]
    fn a_voice_that_goes_and_comes_back_is_news_once_each_way() {
        let (mut link, _synth) = link(true, true);
        assert!(link.voiced());
        link.feed(VoiceInput::Speech(SpeechEvent::VoiceLost(
            "No speech server answers at http://127.0.0.1:8880/v1/audio/speech.".to_string(),
        )));
        assert!(!link.voiced(), "replies are shown, not queued for a voice");
        let news = link.take_voice_news();
        assert!(
            matches!(&news[..], [VoiceNews::Lost(text)] if text.contains("8880")
                && text.contains("talk again by myself")),
            "{news:?}"
        );
        assert!(link.take_voice_news().is_empty(), "said once");

        link.feed(VoiceInput::Speech(SpeechEvent::VoiceBack(
            "Piper".to_string(),
        )));
        assert!(link.voiced());
        assert_eq!(
            link.take_voice_news(),
            [VoiceNews::Back("Piper".to_string())]
        );
    }

    #[test]
    fn nobody_is_told_about_a_voice_they_never_set_up() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        let mut config = Config::default();
        assert!(!voice_expected(&paths, &config));
        config.voice.engine = VoiceEngine::Server;
        assert!(voice_expected(&paths, &config));
        config.voice.engine = VoiceEngine::Auto;
        let voice = paths.voice_model(&config);
        std::fs::create_dir_all(voice.parent().unwrap()).unwrap();
        std::fs::write(&voice, b"").unwrap();
        assert!(voice_expected(&paths, &config), "a downloaded Piper voice");
    }

    #[test]
    fn a_speech_server_picked_by_name_counts_only_when_it_answers() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        let mut config = Config::default();
        config.voice.engine = VoiceEngine::Server;
        config.voice.server.url = "http://127.0.0.1:1/v1/audio/speech".to_string();
        let why = find_voice(&paths, &config).err().unwrap();
        assert!(why.contains("127.0.0.1:1"), "{why}");
    }

    /// Asks something by the talk key and has it answered: out loud when
    /// the link may speak.
    fn answer_a_spoken_question(link: &mut VoiceLink) {
        ask_aloud(link);
        answer(link);
    }

    fn answer(link: &mut VoiceLink) {
        link.say("Sunny all day.");
        link.reply_done(true, true);
        // What the speech thread sends once the answer was said.
        all_said(link);
    }

    /// What the speech thread sends once everything was said: an idle for
    /// each end of a reply it was given, the chime's cut-off included.
    fn all_said(link: &mut VoiceLink) {
        for _ in 0..link.flushes.max(1) {
            link.feed(VoiceInput::Speech(SpeechEvent::Idle));
        }
    }

    fn ask_aloud(link: &mut VoiceLink) {
        use crate::testing::FRAME;
        link.push_to_talk();
        let mut said = None;
        for _ in 0..5 {
            said = said.or(link.feed(VoiceInput::Frame(vec![0.5; FRAME])));
        }
        for _ in 0..10 {
            said = said.or(link.feed(VoiceInput::Frame(vec![0.0; FRAME])));
        }
        assert!(said.is_some() && link.thinking());
    }

    /// Feeds quiet until the link stops listening; how many frames that took.
    fn quiet_until_idle(link: &mut VoiceLink) -> usize {
        for frames in 0..200 {
            if !link.listening() {
                return frames;
            }
            link.feed(VoiceInput::Frame(vec![0.0; crate::testing::FRAME]));
        }
        panic!("still listening");
    }

    #[test]
    fn after_a_spoken_answer_it_listens_quietly_for_a_while() {
        let (mut link, _synth) = link(true, true);
        answer_a_spoken_question(&mut link);
        assert!(link.listening());
        // 8 seconds by default, after the moment left for the echo.
        let frames = quiet_until_idle(&mut link);
        assert!((82..=86).contains(&frames), "{frames}");
        assert!(!link.thinking());
    }

    #[test]
    fn a_skipped_follow_up_window_is_skipped_once() {
        let (mut link, _synth) = link(true, true);
        link.skip_next_follow_up();
        answer_a_spoken_question(&mut link);
        assert!(!link.listening());
        answer_a_spoken_question(&mut link);
        assert!(link.listening());
    }

    #[test]
    fn no_follow_up_window_while_paused() {
        let (mut link, _synth) = link(true, true);
        link.pause_follow_up(std::time::Duration::from_secs(600));
        answer_a_spoken_question(&mut link);
        assert!(!link.listening());
        link.pause_follow_up(std::time::Duration::ZERO);
        answer_a_spoken_question(&mut link);
        assert!(link.listening());
    }

    #[test]
    fn no_follow_up_window_while_the_microphone_hears_music() {
        let (mut link, _synth) = link(true, true);
        // Music in headphones: the microphone hears nothing of it.
        link.set_media_playing(true);
        answer_a_spoken_question(&mut link);
        assert!(link.listening());
        link.hush();
        // The same music with its singing in the room.
        link.core.room_hears_voices();
        answer_a_spoken_question(&mut link);
        assert!(!link.listening());
        // Once it stops, the window is back.
        link.set_media_playing(false);
        answer_a_spoken_question(&mut link);
        assert!(link.listening());
    }

    #[tokio::test]
    async fn words_made_out_of_noise_never_reach_the_brain() {
        for (heard, kept) in [
            ("Sm SM SM SM TO SM Qu", ""),
            ("Thanks for watching!", ""),
            ("What time is it?", "What time is it?"),
        ] {
            let (mut link, _inputs) = VoiceLink::from_parts(
                Box::new(crate::testing::MarkerWake),
                Box::new(crate::testing::FixedTranscriber(heard)),
                Box::new(crate::testing::RecordingSynth::default()),
                Box::new(crate::testing::PausingPlayer(std::time::Duration::ZERO)),
                &Config::default(),
            );
            ask_aloud(&mut link);
            link.push_to_talk();
            let mut said = None;
            for level in [0.5; 8].into_iter().chain([0.0; 10]) {
                said = said.or(link.feed(VoiceInput::Frame(vec![level; crate::testing::FRAME])));
            }
            let text = link.transcribe(said.unwrap()).await.unwrap().unwrap();
            assert_eq!(text, kept, "{heard}");
        }
    }

    #[test]
    fn no_follow_up_window_unless_the_answer_was_heard() {
        // Typed and answered out loud.
        let (mut bot, _synth) = link(true, true);
        bot.say("Typed answer.");
        bot.reply_done(true, false);
        all_said(&mut bot);
        assert!(!bot.listening());

        // Asked out loud, but there is no voice to answer with.
        let (mut bot, _synth) = link(true, false);
        answer_a_spoken_question(&mut bot);
        assert!(!bot.listening());

        // Do-not-disturb, or muted, while the answer was coming.
        for silence in [VoiceLink::set_dnd, VoiceLink::set_muted] {
            let (mut bot, _synth) = link(true, true);
            ask_aloud(&mut bot);
            silence(&mut bot, true);
            answer(&mut bot);
            assert!(!bot.listening());
        }

        // Turned off.
        let mut config = Config::default();
        config.voice.follow_up_seconds = 0.0;
        let (mut bot, _inputs) = VoiceLink::from_parts(
            Box::new(crate::testing::MarkerWake),
            Box::new(crate::testing::FixedTranscriber("hello")),
            Box::new(crate::testing::RecordingSynth::default()),
            Box::new(crate::testing::PausingPlayer(std::time::Duration::ZERO)),
            &config,
        );
        answer_a_spoken_question(&mut bot);
        assert!(!bot.listening());
    }

    #[test]
    fn stopping_the_bot_cancels_the_follow_up_window() {
        let (mut link, _synth) = link(true, true);
        answer_a_spoken_question(&mut link);
        assert!(link.listening());
        link.hush();
        assert!(!link.listening());
    }

    /// Hears every utterance in German.
    struct HearsGerman;

    impl Transcriber for HearsGerman {
        fn transcribe(&mut self, _: &[f32]) -> Result<String, AudioError> {
            Ok("Wie wird das Wetter?".to_string())
        }

        fn heard_language(&self) -> Option<String> {
            Some("de".to_string())
        }
    }

    /// Writes down what it said, and in which language.
    #[derive(Clone, Default)]
    struct Tagged(Arc<Mutex<Vec<String>>>, Arc<Mutex<Option<String>>>);

    impl Synth for Tagged {
        fn synthesise(&mut self, text: &str) -> Result<crate::Pcm, AudioError> {
            let language = lock(&self.1).clone().unwrap_or_else(|| "usual".to_string());
            lock(&self.0).push(format!("{language}: {text}"));
            Ok(crate::Pcm {
                samples: vec![0; 16],
                sample_rate: 16_000,
            })
        }

        fn set_language(&mut self, language: Option<&str>) {
            *lock(&self.1) = language.map(str::to_string);
        }
    }

    #[tokio::test]
    async fn an_answer_to_the_second_language_is_said_in_its_voice() {
        let synth = Tagged::default();
        let (mut link, _inputs) = VoiceLink::from_parts(
            Box::new(crate::testing::MarkerWake),
            Box::new(HearsGerman),
            Box::new(synth.clone()),
            Box::new(crate::testing::PausingPlayer(std::time::Duration::ZERO)),
            &Config::default(),
        );
        assert_eq!(link.heard_language(), None);
        link.push_to_talk();
        let mut said = None;
        for level in [0.5; 5].into_iter().chain([0.0; 10]) {
            said = said.or(link.feed(VoiceInput::Frame(vec![level; crate::testing::FRAME])));
        }
        let text = link.transcribe(said.unwrap()).await.unwrap().unwrap();
        assert_eq!(text, "Wie wird das Wetter?");
        assert_eq!(link.heard_language().as_deref(), Some("de"));
        let said_so_far = |count: usize| {
            for _ in 0..200 {
                if lock(&synth.0).len() >= count {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        link.say("Sonnig.");
        link.reply_done(true, true);
        said_so_far(1);
        all_said(&mut link);
        link.hush();
        // A typed question afterwards gets the usual voice.
        link.say("Sunny.");
        said_so_far(2);
        assert_eq!(*lock(&synth.0), ["de: Sonnig.", "usual: Sunny."]);
    }

    #[test]
    fn a_voice_sample_plays_only_when_the_bot_may_speak() {
        let sample = || crate::Pcm {
            samples: vec![0; 16],
            sample_rate: 16_000,
        };
        let (mut bot, _synth) = link(true, true);
        assert!(bot.play_sample(sample()).is_ok());
        all_said(&mut bot);
        assert!(bot.play_sample(sample()).is_ok());
        assert!(bot.play_sample(sample()).unwrap_err().contains("busy"));
        all_said(&mut bot);
        bot.set_muted(true);
        assert!(bot.play_sample(sample()).unwrap_err().contains("muted"));
        bot.set_muted(false);
        bot.set_dnd(true);
        assert!(bot
            .play_sample(sample())
            .unwrap_err()
            .contains("Do-not-disturb"));
        bot.set_dnd(false);
        bot.set_call_muted(true);
        assert!(bot.play_sample(sample()).unwrap_err().contains("call"));
    }

    #[test]
    fn push_to_talk_works_without_a_wake_word_or_a_voice() {
        let (mut link, synth) = link(false, false);
        assert!(!link.hands_free());
        assert!(!link.voiced());
        assert!(!link.core.talk_over());

        // Nothing it hears wakes it.
        link.feed(VoiceInput::Frame(crate::testing::wake_frame()));
        assert!(!link.listening());

        // A key or a click does.
        link.push_to_talk();
        assert!(link.listening());

        // Replies are shown, never spoken.
        link.say("Hi there.");
        assert!(!link.view().speaks);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(synth.said().is_empty());
    }

    #[test]
    fn a_voice_without_a_wake_word_speaks() {
        let (mut link, synth) = link(false, true);
        assert!(link.view().speaks);
        link.say("Hi there.");
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(synth.said(), vec!["Hi there.".to_string()]);
    }

    #[test]
    fn hushed_for_a_video_it_only_answers_out_loud_what_was_asked_out_loud() {
        let (mut link, synth) = link(false, true);
        link.set_hushed(true);
        // A typed question, or something unasked: shown only.
        link.say("Typed answer.");
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(synth.said().is_empty());
        // Asked out loud: the answer is spoken.
        link.push_to_talk();
        link.say("Spoken answer.");
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(synth.said(), vec!["Spoken answer.".to_string()]);
        link.set_hushed(false);
        assert!(!link.hushed());
    }

    #[test]
    fn a_wake_word_without_a_voice_still_wakes_it() {
        let (mut link, _synth) = link(true, false);
        link.feed(VoiceInput::Frame(crate::testing::wake_frame()));
        assert!(link.listening());
    }

    #[test]
    fn talking_over_needs_a_canceller_unless_the_user_says_otherwise() {
        let voice = VoiceConfig::default();
        assert_eq!(talk_over_allowed(&voice, true), (true, None));
        let (allowed, note) = talk_over_allowed(&voice, false);
        assert!(!allowed);
        assert!(note.unwrap().contains("headset"));

        // A headset, or the desktop cancels echo itself.
        let headset = VoiceConfig {
            echo_cancel: false,
            ..VoiceConfig::default()
        };
        assert_eq!(talk_over_allowed(&headset, false), (true, None));

        let off = VoiceConfig {
            talk_over: false,
            ..VoiceConfig::default()
        };
        assert_eq!(talk_over_allowed(&off, true), (false, None));
    }
}
