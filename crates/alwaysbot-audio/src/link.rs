//! Voice for a front end that has its own event loop.

use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

use alwaysbot_core::config::VoiceEngine;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::presence::VoiceView;
use alwaysbot_core::state::{Effect, Event, State};
use alwaysbot_core::Config;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinHandle;

use crate::speech::chime;
use crate::{
    AudioError, CoreOutput, Player, SpeechEvent, SpeechQueue, Synth, Transcriber, VoiceCore,
    WakeDetector, SAMPLE_RATE,
};

/// Microphone audio ignored after the chime, so the bot does not record its
/// own "I'm listening" sound.
const CHIME_GUARD_SECONDS: f32 = 0.35;

/// Which engine will speak, once [`VoiceEngine::Auto`] is settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeechEngine {
    Server,
    Piper,
}

/// Picks the engine that speaks. `auto` prefers a running speech server and
/// falls back to Piper. The error says what is missing and how to get it.
pub fn speech_engine(paths: &Paths, config: &Config) -> Result<SpeechEngine, String> {
    let voice = &config.voice;
    let piper_voice = paths.voice_model(config);
    match voice.engine {
        VoiceEngine::Server => Ok(SpeechEngine::Server),
        VoiceEngine::Piper if piper_voice.exists() => Ok(SpeechEngine::Piper),
        VoiceEngine::Piper => Err(format!(
            "The voice is missing at {}. Download a Piper voice (see docs/voice.md) \
             or set voice.voice_model.",
            piper_voice.display()
        )),
        VoiceEngine::Auto if crate::server::reachable(&voice.server) => Ok(SpeechEngine::Server),
        VoiceEngine::Auto if piper_voice.exists() => Ok(SpeechEngine::Piper),
        VoiceEngine::Auto => Err(format!(
            "There is no voice: no speech server answers at {} and no Piper voice is at {}. \
             Start a Kokoro speech server or download a Piper voice (see docs/voice.md).",
            voice.server.url,
            piper_voice.display()
        )),
    }
}

/// Builds the engine [`speech_engine`] picks.
pub fn open_synth(paths: &Paths, config: &Config) -> Result<Box<dyn Synth>, AudioError> {
    match speech_engine(paths, config).map_err(AudioError::Missing)? {
        SpeechEngine::Server => Ok(Box::new(crate::server::ServerSynth::new(
            &config.voice.server,
        )?)),
        SpeechEngine::Piper => Ok(Box::new(crate::piper::PiperSynth::new(
            &config.voice.piper,
            &paths.voice_model(config),
        )?)),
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
                 With a headset, turn echo cancelling off in the settings to use it."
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
    speaking: bool,
    /// Start listening once the current speech ends: the bot asked a
    /// question and waits for the answer.
    listen_after: bool,
    muted: bool,
    /// Whether there is a voice to say replies with.
    voiced: bool,
    /// Whether a wake word can start listening.
    hands_free: bool,
    /// Things the user should be told about how voice came up, such as a
    /// device that was replaced by the system default.
    notes: Vec<String>,
    /// Keeps the microphone open for as long as the link lives.
    _microphone: Option<Box<dyn std::any::Any>>,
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

    /// Whether the wake word starts listening. Without it the bot listens
    /// on the talk key, the button or `alwaysbot-desktop --talk`.
    pub fn hands_free(&self) -> bool {
        self.hands_free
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
        let wake: Box<dyn WakeDetector> = match readiness.wake {
            Ok(()) => Box::new(crate::wake::RustpotterWake::load(
                &paths.wake_model(config),
                voice.wake_threshold,
            )?),
            Err(_) => Box::new(NoWake),
        };
        let hands_free = readiness.wake.is_ok();
        let transcriber =
            crate::whisper::WhisperTranscriber::load(&paths.stt_model(config), &voice.language)?;
        let mut notes = Vec::new();
        // A voice that fails to start leaves the bot hearing, not deaf.
        let synth: Option<Box<dyn Synth>> = match &readiness.speaking {
            Ok(_) => match open_synth(paths, config) {
                Ok(synth) => Some(synth),
                Err(e) => {
                    notes.push(format!("Replies are not spoken: {e}"));
                    None
                }
            },
            Err(_) => None,
        };
        let voiced = synth.is_some();
        // Without a voice there is no echo to cancel and nothing to talk over.
        let canceller = if voice.echo_cancel && voiced {
            crate::echo::echo_canceller()
        } else {
            None
        };
        let (talk_over, talk_over_note) = if voiced {
            talk_over_allowed(voice, canceller.is_some())
        } else {
            (false, None)
        };
        let tap = crate::EchoTap::new();
        let mut player = SpeakerPlayer::new(voice.output_device.clone())?;
        if canceller.is_some() {
            player = player.with_echo_tap(tap.clone());
        }
        notes.extend(player.note.clone());
        notes.extend(talk_over_note);
        let (mut link, inputs) = Self::from_parts(
            wake,
            Box::new(transcriber),
            synth.unwrap_or_else(|| Box::new(NoVoice)),
            Box::new(player),
            config,
        );
        link.set_abilities(hands_free, voiced);

        let (frames_tx, frames_rx) = channel();
        let echo = canceller.map(|canceller| (tap, canceller));
        let microphone = Microphone::open(voice.input_device.as_deref(), frames_tx, echo)?;
        link.core.set_talk_over(talk_over && voiced);
        std::thread::spawn(move || {
            for frame in frames_rx {
                if inputs.send(VoiceInput::Frame(frame)).is_err() {
                    break;
                }
            }
        });
        notes.extend(microphone.note.clone());
        link.notes = notes;
        link._microphone = Some(Box::new(microphone));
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
        let (inputs_tx, inputs) = unbounded_channel();
        let (speech_tx, speech_rx) = channel();
        let speech = SpeechQueue::start(synth, player, speech_tx);
        let forward = inputs_tx.clone();
        std::thread::spawn(move || {
            for event in speech_rx {
                if forward.send(VoiceInput::Speech(event)).is_err() {
                    break;
                }
            }
        });
        let link = Self {
            core: VoiceCore::new(wake, config.voice.clone(), config.bot.follow_up),
            speech,
            transcriber: Arc::new(Mutex::new(transcriber)),
            inputs,
            guard_samples: 0,
            speaking: false,
            listen_after: false,
            muted: false,
            voiced: true,
            hands_free: true,
            notes: Vec::new(),
            _microphone: None,
        };
        (link, inputs_tx)
    }

    pub fn view(&self) -> VoiceView {
        VoiceView {
            state: self.core.machine().state(),
            muted: self.muted,
            speaks: self.speaks(),
            speaking: self.speaking,
        }
    }

    /// Whether the bot is recording what the user says right now.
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
        !self.muted && self.core.machine().may_speak()
    }

    /// The next input, or `None` once every source has gone away.
    pub async fn next(&mut self) -> Option<VoiceInput> {
        self.inputs.recv().await
    }

    /// Stops talking at once. The flush lets later audio through again.
    fn cut_off(&mut self) {
        self.speech.stop();
        self.speech.finish_reply();
        self.core.set_playing(false);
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
                        self.guard_samples = (CHIME_GUARD_SECONDS * SAMPLE_RATE as f32) as usize;
                    }
                }
                CoreOutput::Effect(Effect::StopSpeaking) => self.cut_off(),
                CoreOutput::Effect(Effect::StartCapture | Effect::StopCapture) => {}
                CoreOutput::Utterance(samples) => utterance = Some(samples),
            }
        }
        utterance
    }

    /// Handles one input. Returns what the user said once they finished, to
    /// be passed to [`VoiceLink::transcribe`].
    pub fn feed(&mut self, input: VoiceInput) -> Option<Vec<f32>> {
        let outputs = match input {
            VoiceInput::Frame(frame) => {
                if self.guard_samples > 0 {
                    self.guard_samples = self.guard_samples.saturating_sub(frame.len());
                    return None;
                }
                self.core.feed(&frame)
            }
            VoiceInput::Speech(SpeechEvent::Idle) => {
                self.speaking = false;
                self.core.set_playing(false);
                if std::mem::take(&mut self.listen_after) {
                    // The question is out; the microphone opens only now,
                    // so the bot cannot answer itself.
                    self.core.event(Event::PushToTalk)
                } else if self.core.machine().state() == State::Speaking {
                    self.core.event(Event::ReplyFinished)
                } else {
                    Vec::new()
                }
            }
            VoiceInput::Speech(SpeechEvent::Failed(_)) => Vec::new(),
        };
        self.apply(outputs)
    }

    /// Turns an utterance into text, off the event loop.
    pub fn transcribe(&self, samples: Vec<f32>) -> JoinHandle<Result<String, AudioError>> {
        let transcriber = Arc::clone(&self.transcriber);
        tokio::task::spawn_blocking(move || {
            let mut transcriber = transcriber.lock().unwrap_or_else(|e| e.into_inner());
            transcriber.transcribe(&samples)
        })
    }

    /// Speaks one sentence of a reply, unless the bot has to stay quiet.
    pub fn say(&mut self, sentence: &str) {
        if self.speaks() {
            self.speaking = true;
            self.core.set_playing(true);
            self.speech.say(sentence);
        }
    }

    /// Asks the user something and listens for the answer once the question
    /// was said. Without a voice to say it, it listens straight away.
    pub fn ask(&mut self, question: &str) {
        if self.speaks() {
            self.speaking = true;
            self.listen_after = true;
            self.core.set_playing(true);
            self.speech.say(question);
            self.speech.finish_reply();
        } else {
            self.push_to_talk();
        }
    }

    /// The question is settled; do not start listening for its answer.
    pub fn stop_asking(&mut self) {
        self.listen_after = false;
    }

    /// The brain finished a reply, or failed to. `spoken` says whether the
    /// question came in through the microphone.
    pub fn reply_done(&mut self, ok: bool, spoken: bool) {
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
            // `SpeechEvent::Idle` ends the reply once it was spoken.
            self.speech.finish_reply();
        } else if spoken {
            let outputs = self.core.event(Event::ReplyFinished);
            self.apply(outputs);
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

    /// Listens right now, without the wake word.
    pub fn push_to_talk(&mut self) {
        let outputs = self.core.event(Event::PushToTalk);
        self.apply(outputs);
    }

    /// Stops what is being said or recorded.
    pub fn hush(&mut self) {
        self.listen_after = false;
        self.cut_off();
        let outputs = self.core.event(Event::Cancel);
        self.apply(outputs);
    }

    pub fn set_dnd(&mut self, on: bool) {
        let outputs = self.core.set_dnd(on);
        self.apply(outputs);
        if on && self.speaking {
            self.cut_off();
        }
    }

    /// Turns the microphone and the bot's voice off, or on again.
    pub fn toggle_mute(&mut self) -> bool {
        self.muted = !self.muted;
        let outputs = self.core.set_mic_off(self.muted);
        self.apply(outputs);
        if self.muted {
            self.cut_off();
        }
        self.muted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alwaysbot_core::config::VoiceConfig;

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
