//! The voice loop: wake word, listen, think, speak. Also wake word training.

use std::io::Write;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use alwaysbot_audio::devices::{chime, Microphone, SpeakerPlayer};
use alwaysbot_audio::wake::{self, RustpotterWake, MIN_RECORDINGS};
use alwaysbot_audio::whisper::WhisperTranscriber;
use alwaysbot_audio::{
    echo_canceller, missing_voice_file, open_synth, talk_over_allowed, CoreOutput, EchoTap,
    Recorder, RecorderSettings, RecorderStatus, SpeechEvent, SpeechQueue, Transcriber, VoiceCore,
    SAMPLE_RATE,
};
use alwaysbot_brain::converse::take_turn;
use alwaysbot_brain::Brain;
use alwaysbot_core::dnd::{active_reason, DndSwitch};
use alwaysbot_core::reply::ReplyEvent;
use alwaysbot_core::state::{Effect, Event, State};
use alwaysbot_core::{Config, Memory};
use anyhow::{bail, Context, Result};
use chrono::{Local, Utc};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};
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
                    self.core.set_playing(false);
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
        // A vault connected or a model chosen while listening counts from
        // now on.
        let config = self.config.with_live_changes(&self.paths.config());
        let brain = alwaysbot_brain::for_turn(self.brain, &self.config.brain, &config.brain);
        let result = take_turn(
            brain.get(),
            self.memory,
            &config,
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
            Ok(outcome) => {
                if let Some(origin) = outcome.origin.filter(|o| o.left_this_computer()) {
                    println!("  (answered by {})", origin.label());
                }
                let mut out = self.core.event(Event::ReplyStarted);
                if may_speak {
                    // `SpeechEvent::Idle` ends the reply once it was spoken.
                    self.speech.finish_reply();
                    self.core.set_playing(true);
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
                self.core.set_playing(false);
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

/// Runs the voice loop until the process is stopped.
pub async fn listen(
    paths: &Paths,
    config: &Config,
    brain: &dyn Brain,
    memory: &Memory,
) -> Result<()> {
    let voice = &config.voice;
    if let Some(missing) = missing_voice_file(paths, config) {
        bail!(missing);
    }
    let wake_path = paths.wake_model(config);
    let stt_path = paths.stt_model(config);

    let wake = RustpotterWake::load(&wake_path, voice.wake_threshold)?;
    let transcriber = WhisperTranscriber::load(&stt_path, &voice.language)?;
    let synth = open_synth(paths, config)?;
    let canceller = if voice.echo_cancel {
        echo_canceller()
    } else {
        None
    };
    let (talk_over, talk_over_note) = talk_over_allowed(voice, canceller.is_some());
    if let Some(note) = &talk_over_note {
        eprintln!("{note}");
    }
    let tap = EchoTap::new();
    let mut player = SpeakerPlayer::new(voice.output_device.clone())?;
    if canceller.is_some() {
        player = player.with_echo_tap(tap.clone());
    }
    if let Some(note) = &player.note {
        eprintln!("{note}");
    }

    let (inputs_tx, mut inputs) = unbounded_channel::<Input>();

    let (speech_tx, speech_rx) = channel();
    let speech = SpeechQueue::start(synth, Box::new(player), speech_tx);
    let forward = inputs_tx.clone();
    std::thread::spawn(move || {
        for event in speech_rx {
            if forward.send(Input::Speech(event)).is_err() {
                break;
            }
        }
    });

    let (frames_tx, frames_rx) = channel();
    let echo = canceller.map(|canceller| (tap, canceller));
    let _microphone = Microphone::open(voice.input_device.as_deref(), frames_tx, echo)
        .context("could not open the microphone")?;
    if let Some(note) = &_microphone.note {
        eprintln!("{note}");
    }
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
    session.core.set_talk_over(talk_over);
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
        let microphone = Microphone::open(config.voice.input_device.as_deref(), frames_tx, None)
            .context("could not open the microphone")?;
        if let Some(note) = &microphone.note {
            eprintln!("{note}");
        }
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
