//! The voice loop: wake word, listen, think, speak. Also wake word training.

use std::io::Write;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use alwaysbot_audio::devices::{chime, Microphone, SpeakerPlayer};
use alwaysbot_audio::piper::PiperSynth;
use alwaysbot_audio::wake::{self, RustpotterWake, MIN_RECORDINGS};
use alwaysbot_audio::whisper::WhisperTranscriber;
use alwaysbot_audio::{
    AudioError, CoreOutput, Player, Recorder, RecorderSettings, RecorderStatus, SpeechEvent,
    SpeechQueue, Synth, Transcriber, VoiceCore, WakeDetector, SAMPLE_RATE,
};
use alwaysbot_brain::converse::take_turn;
use alwaysbot_brain::Brain;
use alwaysbot_core::dnd::{active_reason, DndSwitch};
use alwaysbot_core::reply::ReplyEvent;
use alwaysbot_core::state::{Effect, Event, State};
use alwaysbot_core::{Config, Memory};
use anyhow::{bail, Context, Result};
use chrono::{Local, Utc};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::paths::Paths;

/// Microphone audio ignored after the chime, so the bot does not record its
/// own "I'm listening" sound.
const CHIME_GUARD_SECONDS: f32 = 0.35;

enum Input {
    Frame(Vec<f32>),
    Speech(SpeechEvent),
    /// The user pressed Enter: listen without the wake word.
    PushToTalk,
    /// Time to re-check do-not-disturb.
    Tick,
}

fn dnd_active(paths: &Paths, config: &Config) -> bool {
    let now = Local::now();
    active_reason(
        &DndSwitch::load(&paths.dnd()),
        &config.dnd.quiet_hours,
        now.with_timezone(&Utc),
        now.time(),
    )
    .is_some()
}

/// Explains which voice files are missing and how to get them.
fn require_file(path: &std::path::Path, what: &str, how: &str) -> Result<()> {
    if path.exists() {
        return Ok(());
    }
    bail!("{what} is missing at {}. {how}", path.display())
}

struct Session<'a> {
    paths: &'a Paths,
    config: &'a Config,
    brain: &'a dyn Brain,
    memory: &'a Memory,
    core: VoiceCore,
    speech: SpeechQueue,
    transcriber: Arc<Mutex<WhisperTranscriber>>,
    session: String,
    /// Samples still to ignore after the chime.
    guard_samples: usize,
}

impl Session<'_> {
    fn show_state(&self) {
        let state = match self.core.machine().state() {
            State::Idle if self.core.machine().dnd() => "do not disturb",
            State::Idle => "waiting for the wake word",
            State::Listening => "listening",
            State::Thinking => "thinking",
            State::Speaking => "speaking",
            State::Sleeping => "asleep",
        };
        println!("  [{state}]");
    }

    async fn handle(&mut self, outputs: Vec<CoreOutput>, inputs: &mut UnboundedReceiver<Input>) {
        let mut queue = std::collections::VecDeque::from(outputs);
        let changed = !queue.is_empty();
        while let Some(output) = queue.pop_front() {
            match output {
                CoreOutput::Effect(Effect::Chime) => {
                    if self.core.machine().may_speak() {
                        self.speech.play(chime());
                        self.guard_samples = (CHIME_GUARD_SECONDS * SAMPLE_RATE as f32) as usize;
                    }
                }
                CoreOutput::Effect(Effect::StopSpeaking) => {
                    // The flush lets later audio, such as the chime, through.
                    self.speech.stop();
                    self.speech.finish_reply();
                }
                CoreOutput::Effect(Effect::StartCapture | Effect::StopCapture) => {}
                CoreOutput::Utterance(samples) => {
                    queue.extend(self.answer(samples).await);
                    // Audio that arrived while the brain was busy is stale.
                    let mut kept = Vec::new();
                    while let Ok(input) = inputs.try_recv() {
                        if !matches!(input, Input::Frame(_)) {
                            kept.push(input);
                        }
                    }
                    for input in kept {
                        queue.extend(self.step(input));
                    }
                }
            }
        }
        if changed {
            self.show_state();
        }
    }

    /// Transcribes an utterance, asks the brain and starts speaking.
    async fn answer(&mut self, samples: Vec<f32>) -> Vec<CoreOutput> {
        let transcriber = Arc::clone(&self.transcriber);
        let heard = tokio::task::spawn_blocking(move || {
            let mut transcriber = transcriber.lock().unwrap_or_else(|e| e.into_inner());
            transcriber.transcribe(&samples)
        })
        .await;
        let text = match heard {
            Ok(Ok(text)) if !text.trim().is_empty() => text,
            Ok(Ok(_)) => return self.core.event(Event::ReplyFailed),
            Ok(Err(e)) => {
                eprintln!("  could not understand that: {e}");
                return self.core.event(Event::ReplyFailed);
            }
            Err(e) => {
                eprintln!("  speech recognition stopped: {e}");
                return self.core.event(Event::ReplyFailed);
            }
        };
        println!("you: {text}");

        let name = &self.config.bot.name;
        let may_speak = self.core.machine().may_speak();
        let speech = &self.speech;
        let result = take_turn(
            self.brain,
            self.memory,
            self.config,
            &self.session,
            &text,
            |event| match event {
                ReplyEvent::Sentence(sentence) => {
                    println!("{name}: {sentence}");
                    if may_speak {
                        speech.say(sentence);
                    }
                }
                ReplyEvent::Mood(mood) => println!("  ({mood})"),
                ReplyEvent::Trick(trick) => println!("  *{name} does a {trick}*"),
                ReplyEvent::Remember(fact) => println!("  (remembered: {fact})"),
                ReplyEvent::Forget(what) => println!("  (forgot: {what})"),
            },
        )
        .await;

        match result {
            Ok(_) => {
                let mut out = self.core.event(Event::ReplyStarted);
                if may_speak {
                    // `SpeechEvent::Idle` ends the reply once it was spoken.
                    self.speech.finish_reply();
                } else {
                    out.extend(self.core.event(Event::ReplyFinished));
                }
                out
            }
            Err(e) => {
                eprintln!("  {name} could not answer: {e}");
                self.speech.stop();
                self.speech.finish_reply();
                self.core.event(Event::ReplyFailed)
            }
        }
    }

    fn step(&mut self, input: Input) -> Vec<CoreOutput> {
        match input {
            Input::Frame(frame) => {
                if self.guard_samples > 0 {
                    self.guard_samples = self.guard_samples.saturating_sub(frame.len());
                    return Vec::new();
                }
                self.core.feed(&frame)
            }
            Input::Speech(SpeechEvent::Idle) => {
                if self.core.machine().state() == State::Speaking {
                    self.core.event(Event::ReplyFinished)
                } else {
                    Vec::new()
                }
            }
            Input::Speech(SpeechEvent::Failed(why)) => {
                eprintln!("  could not speak: {why}");
                Vec::new()
            }
            Input::PushToTalk => self.core.event(Event::PushToTalk),
            Input::Tick => {
                let on = dnd_active(self.paths, self.config);
                self.core.set_dnd(on)
            }
        }
    }
}

/// The paths of the three files voice needs, with what each one is and how
/// to get it.
fn voice_files(
    paths: &Paths,
    config: &Config,
) -> [(std::path::PathBuf, &'static str, &'static str); 3] {
    [
        (
            paths.wake_model(config),
            "The wake word",
            "Create it with `alwaysbot wake train`.",
        ),
        (
            paths.stt_model(config),
            "The speech recognition model",
            "Download a ggml Whisper model (see the README) or set voice.stt_model.",
        ),
        (
            paths.voice_model(config),
            "The voice",
            "Download a Piper voice (see the README) or set voice.voice_model.",
        ),
    ]
}

/// Something the voice side has to react to.
pub enum VoiceInput {
    /// Audio from the microphone.
    Frame(Vec<f32>),
    Speech(SpeechEvent),
}

/// What a front end shows about the voice side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceView {
    pub state: State,
    /// The microphone is off and replies are not spoken.
    pub muted: bool,
    /// Whether replies are spoken at the moment (not muted, no do-not-disturb).
    pub speaks: bool,
    /// Whether the bot is saying something right now.
    pub speaking: bool,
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
    muted: bool,
    _microphone: Option<Microphone>,
}

impl VoiceLink {
    /// Whether every file voice needs is in place.
    pub fn ready(paths: &Paths, config: &Config) -> bool {
        voice_files(paths, config)
            .iter()
            .all(|(path, _, _)| path.exists())
    }

    /// Loads the models and opens the microphone and speakers.
    pub fn open(paths: &Paths, config: &Config) -> Result<Self> {
        let voice = &config.voice;
        let [wake_file, stt_file, voice_file] = voice_files(paths, config);
        for (path, what, how) in [&wake_file, &stt_file, &voice_file] {
            require_file(path, what, how)?;
        }
        let wake = RustpotterWake::load(&wake_file.0, voice.wake_threshold)?;
        let transcriber = WhisperTranscriber::load(&stt_file.0, &voice.language)?;
        let synth = PiperSynth::new(&voice.piper, &voice_file.0)?;
        let player = SpeakerPlayer::new(voice.output_device.clone())?;
        let (mut link, inputs) = Self::from_parts(
            Box::new(wake),
            Box::new(transcriber),
            Box::new(synth),
            Box::new(player),
            config,
        );

        let (frames_tx, frames_rx) = channel();
        let microphone = Microphone::open(voice.input_device.as_deref(), frames_tx)
            .context("could not open the microphone")?;
        std::thread::spawn(move || {
            for frame in frames_rx {
                if inputs.send(VoiceInput::Frame(frame)).is_err() {
                    break;
                }
            }
        });
        link._microphone = Some(microphone);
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
            muted: false,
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
                if self.core.machine().state() == State::Speaking {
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
            self.speech.say(sentence);
        }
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

    /// Listens right now, without the wake word.
    pub fn push_to_talk(&mut self) {
        let outputs = self.core.event(Event::PushToTalk);
        self.apply(outputs);
    }

    /// Stops what is being said or recorded.
    pub fn hush(&mut self) {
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

/// Runs the voice loop until the process is stopped.
pub async fn listen(
    paths: &Paths,
    config: &Config,
    brain: &dyn Brain,
    memory: &Memory,
) -> Result<()> {
    let voice = &config.voice;
    let [wake_file, stt_file, voice_file] = voice_files(paths, config);
    for (path, what, how) in [&wake_file, &stt_file, &voice_file] {
        require_file(path, what, how)?;
    }
    let (wake_path, stt_path, voice_path) = (wake_file.0, stt_file.0, voice_file.0);

    let wake = RustpotterWake::load(&wake_path, voice.wake_threshold)?;
    let transcriber = WhisperTranscriber::load(&stt_path, &voice.language)?;
    let synth = PiperSynth::new(&voice.piper, &voice_path)?;
    let player = SpeakerPlayer::new(voice.output_device.clone())?;

    let (inputs_tx, mut inputs) = unbounded_channel::<Input>();

    let (speech_tx, speech_rx) = channel();
    let speech = SpeechQueue::start(Box::new(synth), Box::new(player), speech_tx);
    let forward = inputs_tx.clone();
    std::thread::spawn(move || {
        for event in speech_rx {
            if forward.send(Input::Speech(event)).is_err() {
                break;
            }
        }
    });

    let (frames_tx, frames_rx) = channel();
    let _microphone = Microphone::open(voice.input_device.as_deref(), frames_tx)
        .context("could not open the microphone")?;
    let forward = inputs_tx.clone();
    std::thread::spawn(move || {
        for frame in frames_rx {
            if forward.send(Input::Frame(frame)).is_err() {
                break;
            }
        }
    });

    let forward = inputs_tx.clone();
    std::thread::spawn(move || {
        let mut line = String::new();
        while matches!(std::io::stdin().read_line(&mut line), Ok(n) if n > 0) {
            if forward.send(Input::PushToTalk).is_err() {
                break;
            }
            line.clear();
        }
    });

    let forward = inputs_tx;
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(Duration::from_secs(1));
        loop {
            ticks.tick().await;
            if forward.send(Input::Tick).is_err() {
                break;
            }
        }
    });

    let mut session = Session {
        paths,
        config,
        brain,
        memory,
        core: VoiceCore::new(Box::new(wake), voice.clone(), config.bot.follow_up),
        speech,
        transcriber: Arc::new(Mutex::new(transcriber)),
        session: Uuid::new_v4().to_string(),
        guard_samples: 0,
    };
    println!(
        "{} is listening through the {} brain. Say \"{}\", or press Enter to talk. Ctrl-C quits.",
        config.bot.name,
        brain.name(),
        config.bot.wake_phrase()
    );
    session.show_state();

    while let Some(input) = inputs.recv().await {
        let outputs = session.step(input);
        session.handle(outputs, &mut inputs).await;
    }
    Ok(())
}

/// Records the user saying the wake phrase a few times and builds the wake
/// word from the recordings.
pub fn train_wake_word(paths: &Paths, config: &Config, recordings: usize) -> Result<()> {
    if recordings < MIN_RECORDINGS {
        bail!("a wake word needs at least {MIN_RECORDINGS} recordings");
    }
    let phrase = config.bot.wake_phrase();
    let settings = RecorderSettings {
        speech_level: config.voice.speech_level,
        silence_seconds: 0.6,
        max_seconds: 4.0,
        wait_seconds: 6.0,
    };
    println!(
        "I'll record you saying \"{phrase}\" {recordings} times. \
         Say it the way you normally would, in a quiet room."
    );

    let mut taken: Vec<Vec<f32>> = Vec::new();
    while taken.len() < recordings {
        print!(
            "Recording {} of {recordings}: press Enter, then say \"{phrase}\"... ",
            taken.len() + 1
        );
        std::io::stdout().flush()?;
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line)? == 0 {
            bail!("cancelled");
        }

        let (frames_tx, frames_rx) = channel();
        let microphone = Microphone::open(config.voice.input_device.as_deref(), frames_tx)
            .context("could not open the microphone")?;
        let mut recorder = Recorder::new(settings);
        let recording = loop {
            match frames_rx.recv_timeout(Duration::from_secs(3)) {
                Ok(frame) => match recorder.push(&frame) {
                    RecorderStatus::Recording => {}
                    RecorderStatus::Done(samples) => break Some(samples),
                    RecorderStatus::Silence => break None,
                },
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                    bail!("the microphone delivers no audio")
                }
            }
        };
        drop(microphone);

        match recording {
            Some(samples) => {
                println!(
                    "got it ({:.1} s).",
                    samples.len() as f32 / SAMPLE_RATE as f32
                );
                taken.push(samples);
            }
            None => println!(
                "I heard nothing. If this keeps happening, lower voice.speech_level \
                 in the configuration."
            ),
        }
    }

    let path = paths.wake_model(config);
    wake::train(&phrase, &taken, &path)?;
    println!(
        "Wake word saved to {}. Try it with `alwaysbot listen`.",
        path.display()
    );
    Ok(())
}
