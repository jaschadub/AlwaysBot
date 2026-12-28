//! The voice loop: wake word, listen, think, speak. Also wake word training.

use std::io::Write;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use alwaysbot_audio::devices::{chime, Microphone, SpeakerPlayer};
use alwaysbot_audio::wake::{self, RustpotterWake, MIN_RECORDINGS};
use alwaysbot_audio::whisper::WhisperTranscriber;
use alwaysbot_audio::{
    echo_canceller, open_synth, talk_over_allowed, CoreOutput, EchoTap, NoVoice, NoWake, Recorder,
    RecorderSettings, RecorderStatus, SpeechEvent, SpeechQueue, Synth, Transcriber, VoiceCore,
    VoiceReadiness, WakeDetector, SAMPLE_RATE,
};
use alwaysbot_brain::converse::take_turn;
use alwaysbot_brain::Brain;
use alwaysbot_core::dnd::{active_reason, DndSwitch};
use alwaysbot_core::pictures::in_words;
use alwaysbot_core::reply::ReplyEvent;
use alwaysbot_core::state::{Effect, Event, State};
use alwaysbot_core::{Config, Memory};
use anyhow::{bail, Context, Result};
use chrono::{Local, Utc};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};
use uuid::Uuid;

use crate::paths::Paths;
use crate::remind::{Desk, Place};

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
    /// Whether replies are spoken; without a voice they are only printed.
    voiced: bool,
    /// Whether the wake word starts listening; without it only Enter does.
    hands_free: bool,
    /// Reminders set, listed and rung here.
    desk: std::cell::RefCell<Desk>,
}

impl Session<'_> {
    fn show_state(&self) {
        let state = match self.core.machine().state() {
            State::Idle if self.core.machine().dnd() => "do not disturb",
            State::Idle if !self.hands_free => "press Enter to talk",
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
                        // Words said right after the wake word are kept.
                        if !self.core.speech_started() {
                            self.guard_samples =
                                (CHIME_GUARD_SECONDS * SAMPLE_RATE as f32) as usize;
                        }
                    }
                }
                // The wake word check is the desktop face's; here the
                // detector alone decides.
                CoreOutput::CheckWake(_, id) => queue.extend(self.core.wake_checked(id, true)),
                CoreOutput::Effect(Effect::StopSpeaking) => {
                    // The flush lets later audio, such as the chime, through.
                    self.speech.stop();
                    self.speech.finish_reply();
                    self.core.set_playing(false);
                }
                CoreOutput::Effect(Effect::StartCapture | Effect::StopCapture) => {}
                // Recognizing ahead is the desktop face's; here the full
                // pause ends what was said.
                CoreOutput::Paused(..) => {}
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
        println!("you: {}", crate::term::clean(&text));

        let name = &self.config.bot.name;
        let may_speak = self.voiced && self.core.machine().may_speak();
        // Watches, reminders, notes and muting are done here, without the
        // brain. Watches come first: "remind me before my meetings" is one.
        let watched = crate::watch::answer_here(&text);
        if watched.is_none() {
            let reminded = self.desk.borrow_mut().answer(&text);
            if let Some(events) = reminded {
                self.tell(&events, may_speak);
                return self.reply_started(may_speak);
            }
        }
        let line = match watched.or_else(|| crate::chores::answer_here(&text, self.memory)) {
            Some(line) => Some(line),
            None => crate::home::answer_here(&text, name).await,
        };
        if let Some(line) = line {
            println!("{name}: {line}");
            if may_speak {
                if let Some(words) = alwaysbot_core::reply::speakable(&line) {
                    self.speech.say(&words);
                }
            }
            return self.reply_started(may_speak);
        }
        let speech = &self.speech;
        // The sheet is printed as it streams in; its last line is ended
        // once the reply is done.
        let sheet_mid_line = std::cell::Cell::new(false);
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
                    println!("{name}: {}", crate::term::clean(sentence));
                    if may_speak {
                        if let Some(words) = alwaysbot_core::reply::speakable(sentence) {
                            speech.say(&words);
                        }
                    }
                }
                // The mood is a face's to show; the terminal has none.
                ReplyEvent::Mood(_) => {}
                ReplyEvent::Shown(line) => println!("  {}", crate::term::clean(&in_words(line))),
                ReplyEvent::Trick(trick) => println!("  *{name} does a {trick}*"),
                // Only a move the character has is claimed.
                ReplyEvent::Move(what) if config.bot.moves.contains(what) => {
                    println!("  *{name} does a {}*", crate::term::clean(what))
                }
                ReplyEvent::Move(_) => {}
                ReplyEvent::Remember(fact) => {
                    println!("  (remembered: {})", crate::term::clean(fact))
                }
                ReplyEvent::Forget(_) => {}
                ReplyEvent::Note(text) => println!("  ({})", crate::term::clean(text)),
                ReplyEvent::Card(card) => println!("  [{}]", crate::term::clean(&card.line())),
                ReplyEvent::Remind { .. } => {
                    let events = self.desk.borrow_mut().brain_asked(event.clone());
                    self.tell(&events, may_speak);
                }
                ReplyEvent::Sheet(title) => {
                    println!("  [Info Sheet: {}]", crate::term::clean(title))
                }
                ReplyEvent::SheetText(text) => {
                    let text = crate::term::clean(text);
                    if !text.is_empty() {
                        print!("{text}");
                        let _ = std::io::Write::flush(&mut std::io::stdout());
                        sheet_mid_line.set(!text.ends_with('\n'));
                    }
                }
            },
        )
        .await;
        if sheet_mid_line.get() {
            println!();
        }

        match result {
            Ok(outcome) => {
                if let Some(origin) = outcome.origin.filter(|o| o.worth_saying()) {
                    println!("  (answered by {})", origin.label());
                }
                self.reply_started(may_speak)
            }
            Err(e) => {
                eprintln!("  {name} could not answer: {e}");
                self.speech.stop();
                self.speech.finish_reply();
                self.core.event(Event::ReplyFailed)
            }
        }
    }

    /// Prints what the bot says by itself and, with `aloud`, says it.
    fn tell(&self, events: &[ReplyEvent], aloud: bool) {
        for event in events {
            match event {
                ReplyEvent::Sentence(text) => {
                    println!("{}: {}", self.config.bot.name, crate::term::clean(text));
                    if let Some(words) = alwaysbot_core::reply::speakable(text).filter(|_| aloud) {
                        self.speech.say(&words);
                    }
                }
                ReplyEvent::Note(text) => println!("  ({})", crate::term::clean(text)),
                ReplyEvent::Card(card) => println!("  [{}]", crate::term::clean(&card.line())),
                _ => {}
            }
        }
    }

    /// Prints and says the reminders that are due, unless something else is
    /// going on.
    fn ring(&mut self) {
        if !matches!(self.core.machine().state(), State::Idle | State::Sleeping) {
            return;
        }
        let rung = self.desk.borrow_mut().ring();
        if rung.is_empty() {
            return;
        }
        let aloud = self.voiced && self.core.machine().may_speak();
        for events in &rung {
            self.tell(events, aloud);
        }
        if aloud {
            self.speech.finish_reply();
            self.core.set_playing(true);
        }
    }

    /// A reply was given: it ends once spoken, or right away when silent.
    fn reply_started(&mut self, may_speak: bool) -> Vec<CoreOutput> {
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
            // Only a queue that looks for its voice again sends these.
            Input::Speech(SpeechEvent::VoiceLost(why) | SpeechEvent::VoiceStandIn { why, .. }) => {
                eprintln!("  could not speak: {why}");
                Vec::new()
            }
            Input::Speech(SpeechEvent::VoiceBack(_)) => Vec::new(),
            Input::PushToTalk => self.core.event(Event::PushToTalk),
            Input::Tick => {
                self.ring();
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
    let readiness = VoiceReadiness::check(paths, config);
    if let Err(missing) = &readiness.hearing {
        bail!("{missing}");
    }
    let hands_free = readiness.wake.is_ok();
    let wake: Box<dyn WakeDetector> = if hands_free {
        let mut notes = Vec::new();
        let threshold = alwaysbot_audio::wake::upgraded_threshold(paths, config, &mut notes);
        for note in notes {
            println!("{note}.");
        }
        Box::new(RustpotterWake::load(&paths.wake_model(config), threshold)?)
    } else {
        Box::new(NoWake)
    };
    let transcriber = WhisperTranscriber::for_config(paths, config)?;
    let synth: Option<Box<dyn Synth>> = match &readiness.speaking {
        Ok(_) => match open_synth(paths, config) {
            Ok(synth) => Some(synth),
            Err(e) => {
                eprintln!("Replies are not spoken: {e}");
                None
            }
        },
        Err(why) => {
            eprintln!("Replies are shown, not spoken. {why}");
            None
        }
    };
    let voiced = synth.is_some();
    let synth = synth.unwrap_or_else(|| Box::new(NoVoice));
    let canceller = if voice.echo_cancel && voiced {
        echo_canceller()
    } else {
        None
    };
    let (talk_over, talk_over_note) = if voiced {
        talk_over_allowed(voice, canceller.is_some())
    } else {
        (false, None)
    };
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
        core: VoiceCore::new(wake, voice.clone(), config.bot.follow_up),
        speech,
        transcriber: Arc::new(Mutex::new(transcriber)),
        session: Uuid::new_v4().to_string(),
        guard_samples: 0,
        voiced,
        hands_free,
        desk: std::cell::RefCell::new(Desk::new(paths, Place::TheBot)),
    };
    session.core.set_talk_over(talk_over);
    session.core.set_voice_detector(true);
    if hands_free {
        println!(
            "{} is listening through the {} brain. Say \"{}\", or press Enter to talk. \
             Ctrl-C quits.",
            config.bot.name,
            brain.name(),
            config.bot.wake_phrase()
        );
    } else {
        println!(
            "{} is listening through the {} brain. Press Enter to talk. Ctrl-C quits. \
             (`alwaysbot wake train` adds a wake word.)",
            config.bot.name,
            brain.name()
        );
    }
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
            bail!("canceled");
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
    let calibration = wake::train(&phrase, &taken, &path)?;
    // Matches the settings slider, which moves in steps of 0.05.
    let threshold = wake::slider_threshold(calibration.threshold);
    let mut saved = Config::load(&paths.config())?;
    saved.voice.wake_threshold = threshold;
    saved.save(&paths.config())?;
    println!(
        "Wake word saved to {}, with strictness {threshold:.2} picked from your \
         recordings (voice.wake_threshold). Restart AlwaysBot, or press Save in its \
         settings, to use it; `alwaysbot listen` tries it here.",
        path.display()
    );
    if !calibration.separated {
        println!(
            "Your recordings sounded close to other sounds, so it may wake by accident. \
             Recording again in a quieter spot usually helps."
        );
    }
    Ok(())
}

/// Draws the microphone meter as one line of text: the level as a bar and
/// a mark where sound starts to count as speech.
pub fn meter_line(level: f32, mark: f32, width: usize) -> String {
    let filled = (level.clamp(0.0, 1.0) * width as f32).round() as usize;
    let mark = ((mark.clamp(0.0, 1.0) * width as f32).round() as usize).min(width - 1);
    (0..width)
        .map(|i| match (i < filled, i == mark) {
            (_, true) => '|',
            (true, false) => '#',
            (false, false) => '.',
        })
        .collect()
}

/// Shows the microphone level live, records one thing the user says and
/// prints what the bot understood.
pub fn mic_test(paths: &Paths, config: &Config, wait: f32) -> Result<()> {
    use alwaysbot_audio::miccheck::{listen_once, Heard};
    use std::sync::atomic::AtomicBool;

    // A missing model is said before asking the user to speak.
    let readiness = VoiceReadiness::from_parts(paths, config, Err(String::new()));
    if let Err(missing) = readiness.hearing {
        bail!("{missing}");
    }
    println!("Getting the speech recognition ready...");
    println!(
        "Say something, such as \"what's the weather tomorrow\". Speech has to reach the | mark."
    );
    let stop = AtomicBool::new(false);
    let heard = listen_once(paths, config, wait, &stop, |level, mark, _hearing| {
        print!("\r  mic [{}]", meter_line(level, mark, 40));
        let _ = std::io::stdout().flush();
    })
    .map_err(|e| {
        let device = matches!(e, alwaysbot_audio::AudioError::Device(_));
        let e = anyhow::Error::new(e);
        if device {
            e.context(
                "the microphone test could not run (if AlwaysBot's face is running, it may \
                 hold the microphone: use the test in its settings, under Voice, or quit it \
                 first)",
            )
        } else {
            e.context("the microphone test could not run")
        }
    })?;
    println!();
    match heard {
        Heard::Text(text) if text.is_empty() => {
            println!("Something was said, but no words could be made out. Try again, closer to the microphone.");
        }
        Heard::Text(text) => println!("I heard: \"{text}\""),
        Heard::Nothing(advice) => println!("Nothing heard. {advice}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_meter_shows_the_level_and_the_speech_mark() {
        assert_eq!(meter_line(0.0, 0.5, 10), ".....|....");
        assert_eq!(meter_line(0.3, 0.5, 10), "###..|....");
        assert_eq!(meter_line(1.0, 0.5, 10), "#####|####");
        // A mark at the very top stays on the meter.
        assert_eq!(meter_line(0.0, 1.0, 4), "...|");
    }
}
