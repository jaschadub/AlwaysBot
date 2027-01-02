//! Voice for AlwaysBot: wake word, speech capture, speech recognition and
//! speech output.
//!
//! The crate is split so the logic can be tested without hardware:
//!
//! * [`VoiceCore`] turns microphone frames into state-machine events and
//!   finished utterances. It is pure and synchronous.
//! * [`SpeechQueue`] speaks sentences one after another on its own thread.
//! * The traits [`WakeDetector`], [`Transcriber`], [`Synth`] and [`Player`]
//!   are the seams to real engines, which live behind cargo features.
//!
//! All audio inside the crate is mono, 16 kHz, `f32` in the range -1 to 1,
//! except synthesised speech, which keeps the voice's own sample rate.

#[cfg(feature = "stt-whisper")]
pub mod bench;
pub mod bilingual;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod briefly;
pub mod calls;
mod core;
#[cfg(feature = "devices")]
pub mod devices;
pub mod echo;
pub mod fetch;
pub mod knobs;
mod link;
pub mod media;
pub mod miccheck;
pub mod piper;
pub mod piper_app;
pub mod player;
mod ready;
mod resample;
mod room;
pub mod server;
pub mod silence;
mod speech;
pub mod system;
pub mod talkover;
#[doc(hidden)]
pub mod testing;
#[cfg(feature = "stt-tinyasr")]
pub mod tinyasr;
mod vad;
#[cfg(feature = "wake-rustpotter")]
pub mod wake;
#[cfg(all(feature = "wake-rustpotter", feature = "stt-whisper"))]
pub mod wakebench;
pub mod wakecheck;
pub mod wav;
#[cfg(feature = "stt-whisper")]
pub mod whisper;

pub use crate::core::{CoreOutput, VoiceCore, QUICK_PAUSE_SECONDS};
pub use echo::{echo_canceller, EchoCanceller, EchoStats, EchoTap};
pub use link::{
    open_synth, piper_install, program_found, speech_engine, talk_over_allowed, NoVoice, NoWake,
    SpeechEngine, VoiceInput, VoiceLink, VoiceNews,
};
pub use ready::{FeatureStatus, VoiceFeature, VoiceReadiness};
pub use resample::Resampler;
pub use speech::{chime, Pcm, Player, SpeechEvent, SpeechQueue, Synth, VoiceFinder};
pub use system::SystemVoice;
pub use vad::{rms, Recorder, RecorderSettings, RecorderStatus};

/// Sample rate of all captured audio.
pub const SAMPLE_RATE: u32 = 16_000;

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("audio device problem: {0}")]
    Device(String),
    #[error("wake word problem: {0}")]
    Wake(String),
    #[error("speech recognition problem: {0}")]
    Transcribe(String),
    #[error("speech output problem: {0}")]
    Speak(String),
    /// A file voice needs is not there; the text says how to get it.
    #[error("{0}")]
    Missing(String),
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

/// Listens for the wake word in a stream of audio.
pub trait WakeDetector: Send {
    /// Feeds the next samples; returns `true` when the wake word was heard.
    fn process(&mut self, samples: &[f32]) -> bool;

    /// Asks for a surer match than the configured threshold, such as while
    /// music plays, so sung or spoken words do not wake the bot; `None`
    /// goes back to the threshold. Detectors that cannot do this ignore it.
    fn set_bar(&mut self, _bar: Option<f32>) {}

    /// After [`Self::process`] returned `true`: the audio of the wake word
    /// and of what came after it, if the detector keeps it. The detector
    /// reports a moment after the word ends, so `after` can already hold
    /// the start of the request.
    fn take_heard(&mut self) -> Option<WakeHeard> {
        None
    }
}

/// What a detector heard when it reported the wake word.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WakeHeard {
    /// The wake word, with a little audio before it.
    pub word: Vec<f32>,
    /// Everything after the wake word up to now.
    pub after: Vec<f32>,
    /// How sure the detector was, 0 to 1.
    pub score: f32,
}

/// Turns a recorded utterance into text.
pub trait Transcriber: Send {
    fn transcribe(&mut self, samples: &[f32]) -> Result<String, AudioError>;

    /// The language the last utterance was in, when this transcriber
    /// tells languages apart (a second language is set); `None` otherwise.
    fn heard_language(&self) -> Option<String> {
        None
    }

    /// How sure the transcriber was of the last transcript's words, as
    /// their mean log probability; `None` when it does not tell.
    fn sureness(&self) -> Option<f32> {
        None
    }
}
