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

/// Says which of the things voice needs is missing and how to get it, or
/// `None` when all are in place.
pub fn missing_voice_file(paths: &Paths, config: &Config) -> Option<String> {
    let files = [
        (
            paths.wake_model(config),
            "The wake word",
            "Create it with `alwaysbot wake train`.",
        ),
        (
            paths.stt_model(config),
            "The speech recognition model",
            "Download a ggml Whisper model (see docs/voice.md) or set voice.stt_model.",
        ),
    ];
    files
        .into_iter()
        .find(|(path, _, _)| !path.exists())
        .map(|(path, what, how)| format!("{what} is missing at {}. {how}", path.display()))
        .or_else(|| speech_engine(paths, config).err())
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

/// An open microphone: dropping it closes the device.
pub type OpenMic = Box<dyn std::any::Any>;

/// Opens the microphone so that its frames arrive as [`VoiceInput::Frame`]
/// on the sender it is given, and returns what keeps it open, with a note
/// for the user if another device stood in. Dropping it closes the device,
/// so the desktop's microphone light goes off.
pub type MicOpener =
    Box<dyn FnMut(UnboundedSender<VoiceInput>) -> Result<(OpenMic, Option<String>), AudioError>>;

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
    /// The microphone could not be opened again; tell the user once.
    mic_trouble: Option<String>,
    /// A clone of the sender the microphone's frames go to.
    inputs_tx: UnboundedSender<VoiceInput>,
}

impl VoiceLink {
    /// What the user should be told about how voice came up. Empty when
    /// everything is as configured.
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    /// Whether every file voice needs is in place.
    pub fn ready(paths: &Paths, config: &Config) -> bool {
        missing_voice_file(paths, config).is_none()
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
        if let Some(missing) = missing_voice_file(paths, config) {
            return Err(AudioError::Missing(missing));
        }
        let wake =
            crate::wake::RustpotterWake::load(&paths.wake_model(config), voice.wake_threshold)?;
        let transcriber =
            crate::whisper::WhisperTranscriber::load(&paths.stt_model(config), &voice.language)?;
        let synth = open_synth(paths, config)?;
        let canceller = if voice.echo_cancel {
            crate::echo::echo_canceller()
        } else {
            None
        };
        let (talk_over, talk_over_note) = talk_over_allowed(voice, canceller.is_some());
        let tap = crate::EchoTap::new();
        let mut player = SpeakerPlayer::new(voice.output_device.clone())?;
        if canceller.is_some() {
            player = player.with_echo_tap(tap.clone());
        }
        let mut notes: Vec<String> = player.note.clone().into_iter().collect();
        notes.extend(talk_over_note);
        let (mut link, inputs) = Self::from_parts(
            Box::new(wake),
            Box::new(transcriber),
            synth,
            Box::new(player),
            config,
        );

        drop(inputs);
        link.core.set_talk_over(talk_over);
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
            inputs_tx: inputs_tx.clone(),
            core: VoiceCore::new(wake, config.voice.clone(), config.bot.follow_up),
            speech,
            transcriber: Arc::new(Mutex::new(transcriber)),
            inputs,
            guard_samples: 0,
            speaking: false,
            listen_after: false,
            muted: false,
            notes: Vec::new(),
            opener: None,
            microphone: None,
            mute_file: None,
            mic_trouble: None,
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
            self.core.set_mic_off(self.muted);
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

    /// Whether the microphone is needed now: never while muted, and under
    /// do-not-disturb only while recording after push-to-talk, because the
    /// wake word is not listened for then.
    fn wants_microphone(&self) -> bool {
        let machine = self.core.machine();
        !self.muted && (!machine.dnd() || machine.state() == State::Listening)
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
                if let Some(note) = note.filter(|note| !self.notes.contains(note)) {
                    self.notes.push(note);
                }
            }
            Err(e) => self.mic_trouble = Some(format!("could not open the microphone: {e}")),
        }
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
                    if self.speaks() {
                        self.speech.play(chime());
                        self.guard_samples = (CHIME_GUARD_SECONDS * SAMPLE_RATE as f32) as usize;
                    }
                }
                CoreOutput::Effect(Effect::StopSpeaking) => self.cut_off(),
                CoreOutput::Effect(Effect::StartCapture | Effect::StopCapture) => {}
                CoreOutput::Utterance(samples) => utterance = Some(samples),
            }
        }
        self.sync_microphone();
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

    /// Turns the microphone and the bot's voice off, or on again. Muting
    /// closes the microphone device; the choice is kept for the next start.
    pub fn toggle_mute(&mut self) -> bool {
        self.set_muted(!self.muted);
        self.muted
    }

    /// Mutes or unmutes; see [`Self::toggle_mute`].
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        let outputs = self.core.set_mic_off(self.muted);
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
    use std::sync::atomic::{AtomicUsize, Ordering};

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

    fn link(device: &Device, mute_file: Option<std::path::PathBuf>) -> VoiceLink {
        let (link, _inputs) = VoiceLink::from_parts(
            Box::new(MarkerWake),
            Box::new(FixedTranscriber("hi")),
            Box::new(RecordingSynth::default()),
            Box::new(PausingPlayer(std::time::Duration::ZERO)),
            &Config::default(),
        );
        link.with_microphone(device.opener(), mute_file)
    }

    #[tokio::test]
    async fn muting_closes_the_microphone_and_unmuting_opens_it() {
        let device = Device::default();
        let mut link = link(&device, None);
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
        let mut first = link(&device, Some(file.clone()));
        first.toggle_mute();
        drop(first);

        let device = Device::default();
        let mut second = link(&device, Some(file.clone()));
        assert!(second.view().muted);
        assert_eq!(
            device.opened(),
            0,
            "a muted start never opens the microphone"
        );
        second.toggle_mute();
        assert!(device.is_open());

        let device = Device::default();
        let third = link(&device, Some(file));
        assert!(!third.view().muted);
        assert!(device.is_open());
    }

    #[tokio::test]
    async fn do_not_disturb_opens_the_microphone_only_to_record() {
        let device = Device::default();
        let mut link = link(&device, None);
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
