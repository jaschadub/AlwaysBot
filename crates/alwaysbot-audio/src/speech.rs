//! Speech output: a queue that synthesises and plays sentences one after
//! another on its own thread, and can be cut off at any moment.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::AudioError;

/// Synthesised speech.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pcm {
    pub samples: Vec<i16>,
    pub sample_rate: u32,
}

/// Turns text into speech audio.
pub trait Synth: Send {
    fn synthesise(&mut self, text: &str) -> Result<Pcm, AudioError>;

    /// Speaks what follows in the voice for `language` (a code such as
    /// "de"), or the usual voice for `None`. Engines with one voice ignore
    /// it.
    fn set_language(&mut self, _language: Option<&str>) {}
}

/// Plays audio and blocks until it finished or `stop` became true.
pub trait Player: Send {
    fn play(&mut self, audio: &Pcm, stop: &AtomicBool) -> Result<(), AudioError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpeechEvent {
    /// Everything queued so far has been spoken (or was cut off).
    Idle,
    /// A sentence could not be spoken.
    Failed(String),
    /// The voice stopped working and nothing else can speak; says why and
    /// how to get it back. Only from a queue that can look for a voice
    /// again ([`SpeechQueue::start_recovering`]), and only once per loss.
    VoiceLost(String),
    /// The usual voice stopped working and this one speaks in its place.
    VoiceStandIn { why: String, voice: String },
    /// A voice works again after [`SpeechEvent::VoiceLost`], or for the
    /// first time; names it.
    VoiceBack(String),
}

/// Opens the voice that should speak now, as settings and the computer
/// stand, and names it. The error says what is missing and how to get it.
pub type VoiceFinder = Box<dyn FnMut() -> Found + Send>;

/// A voice and its name, or why there is none.
pub type Found = Result<(Box<dyn Synth>, String), String>;

/// The words a voice that was found is tried on before it counts as back,
/// so a speech server that answers but cannot speak is not announced.
const TRY_WORDS: &str = "Hello.";

enum Command {
    Say(String),
    /// Ready-made audio, such as the listening chime.
    Play(Pcm),
    /// Marks the end of a reply; answered with [`SpeechEvent::Idle`].
    Flush,
    /// What follows is in this language (see [`Synth::set_language`]).
    Language(Option<String>),
}

pub struct SpeechQueue {
    commands: Sender<Command>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl SpeechQueue {
    /// Starts the speech thread. Events arrive on `events`.
    pub fn start(
        synth: Box<dyn Synth>,
        player: Box<dyn Player>,
        events: Sender<SpeechEvent>,
    ) -> Self {
        Self::spawn(
            Voice {
                synth: Some(synth),
                name: None,
                finder: None,
                language: None,
            },
            Duration::MAX,
            player,
            events,
        )
    }

    /// Starts the speech thread with a voice that can go away and come
    /// back. When `synth` fails, `finder` is asked for a voice once more
    /// (the same one, started again, or another that can stand in); when
    /// none works, [`SpeechEvent::VoiceLost`] says why and the queue asks
    /// again every `retry` until one does, then sends
    /// [`SpeechEvent::VoiceBack`]. `synth` is the voice and its name, or
    /// `None` when there is no voice to begin with.
    pub fn start_recovering(
        synth: Option<(Box<dyn Synth>, String)>,
        finder: VoiceFinder,
        retry: Duration,
        player: Box<dyn Player>,
        events: Sender<SpeechEvent>,
    ) -> Self {
        Self::spawn(
            Voice {
                name: synth.as_ref().map(|(_, name)| name.clone()),
                synth: synth.map(|(synth, _)| synth),
                finder: Some(finder),
                language: None,
            },
            retry,
            player,
            events,
        )
    }

    fn spawn(
        mut voice: Voice,
        retry: Duration,
        mut player: Box<dyn Player>,
        events: Sender<SpeechEvent>,
    ) -> Self {
        let (commands, inbox): (Sender<Command>, Receiver<Command>) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let worker = std::thread::spawn(move || {
            let mut next_try = Instant::now().checked_add(retry);
            loop {
                let command = match (voice.looking(), next_try) {
                    (true, Some(at)) => {
                        let wait = at.saturating_duration_since(Instant::now());
                        match inbox.recv_timeout(wait) {
                            Ok(command) => command,
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                                if let Some(name) = voice.look_again() {
                                    let _ = events.send(SpeechEvent::VoiceBack(name));
                                }
                                next_try = Instant::now().checked_add(retry);
                                continue;
                            }
                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    }
                    _ => match inbox.recv() {
                        Ok(command) => command,
                        Err(_) => break,
                    },
                };
                match command {
                    Command::Say(text) => {
                        if stop_flag.load(Ordering::SeqCst) {
                            continue; // Cut off: drop what was still queued.
                        }
                        let made = Instant::now();
                        let Some(audio) = voice.synthesise(&text, &events) else {
                            if voice.looking() {
                                next_try = Instant::now().checked_add(retry);
                            }
                            continue;
                        };
                        alwaysbot_core::timing::first_sound(made.elapsed());
                        if let Err(e) = player.play(&audio, &stop_flag) {
                            let _ = events.send(SpeechEvent::Failed(e.to_string()));
                        }
                    }
                    Command::Play(audio) => {
                        if stop_flag.load(Ordering::SeqCst) {
                            continue;
                        }
                        if let Err(e) = player.play(&audio, &stop_flag) {
                            let _ = events.send(SpeechEvent::Failed(e.to_string()));
                        }
                    }
                    Command::Flush => {
                        stop_flag.store(false, Ordering::SeqCst);
                        let _ = events.send(SpeechEvent::Idle);
                    }
                    Command::Language(language) => voice.set_language(language),
                }
            }
        });
        Self {
            commands,
            stop,
            worker: Some(worker),
        }
    }

    /// Queues a sentence.
    pub fn say(&self, text: &str) {
        let _ = self.commands.send(Command::Say(text.to_string()));
    }

    /// Queues ready-made audio.
    pub fn play(&self, audio: Pcm) {
        let _ = self.commands.send(Command::Play(audio));
    }

    /// Marks the end of a reply. [`SpeechEvent::Idle`] follows once everything
    /// before it has been spoken.
    pub fn finish_reply(&self) {
        let _ = self.commands.send(Command::Flush);
    }

    /// Says the sentences queued after this in the voice for `language`.
    pub fn set_language(&self, language: Option<String>) {
        let _ = self.commands.send(Command::Language(language));
    }

    /// Cuts off the current sentence and drops the rest of the reply.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Drop for SpeechQueue {
    fn drop(&mut self) {
        self.stop();
        // Closing the channel ends the worker's loop.
        let (closed, _) = channel();
        self.commands = closed;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// The voice on the speech thread, and how to find one again.
struct Voice {
    synth: Option<Box<dyn Synth>>,
    /// The name of the voice that speaks, as the finder gave it.
    name: Option<String>,
    finder: Option<VoiceFinder>,
    /// The language last asked for, for a voice found later.
    language: Option<String>,
}

impl Voice {
    /// Whether there is no voice and one is being looked for.
    fn looking(&self) -> bool {
        self.synth.is_none() && self.finder.is_some()
    }

    fn set_language(&mut self, language: Option<String>) {
        if let Some(synth) = self.synth.as_mut() {
            synth.set_language(language.as_deref());
        }
        self.language = language;
    }

    /// A fresh voice from the finder, in the language asked for.
    fn find(&mut self) -> Option<Found> {
        let found = (self.finder.as_mut()?)();
        Some(found.map(|(mut synth, name)| {
            synth.set_language(self.language.as_deref());
            (synth, name)
        }))
    }

    /// Says `text` into audio. When the voice fails, a fresh one is tried
    /// once; when that fails too, the loss is reported and `None` returned.
    fn synthesise(&mut self, text: &str, events: &Sender<SpeechEvent>) -> Option<Pcm> {
        // Without a voice, while one is being looked for, the sentence is
        // dropped: the front end was told and shows replies as text.
        let synth = self.synth.as_mut()?;
        let failure = match synth.synthesise(text) {
            Ok(audio) => return Some(audio),
            Err(e) => e.to_string(),
        };
        let Some(found) = self.find() else {
            let _ = events.send(SpeechEvent::Failed(failure));
            return None;
        };
        self.synth = None;
        let why = match found {
            Ok((mut fresh, name)) => match fresh.synthesise(text) {
                Ok(audio) => {
                    // The same voice, started again, says nothing new; a
                    // different one standing in is worth a word.
                    if self.name.as_ref() != Some(&name) {
                        let _ = events.send(SpeechEvent::VoiceStandIn {
                            why: failure,
                            voice: name.clone(),
                        });
                    }
                    self.synth = Some(fresh);
                    self.name = Some(name);
                    return Some(audio);
                }
                Err(e) => format!("{name} could not speak: {e}"),
            },
            Err(why) => why,
        };
        let _ = events.send(SpeechEvent::VoiceLost(why));
        None
    }

    /// Looks for a voice once more. Returns its name when one was found
    /// and could say a word.
    fn look_again(&mut self) -> Option<String> {
        let (mut synth, name) = self.find()?.ok()?;
        synth.synthesise(TRY_WORDS).ok()?;
        self.synth = Some(synth);
        self.name = Some(name.clone());
        Some(name)
    }
}

/// A short rising two-note sound that says "I'm listening".
pub fn chime() -> Pcm {
    let rate = 22_050u32;
    let mut samples = Vec::new();
    for pitch in [660.0f32, 990.0] {
        let len = rate as usize / 12;
        for n in 0..len {
            let t = n as f32 / rate as f32;
            let fade = (n as f32 / len as f32 * std::f32::consts::PI).sin();
            let value = (t * pitch * std::f32::consts::TAU).sin() * fade * 0.25;
            samples.push((value * f32::from(i16::MAX)) as i16);
        }
    }
    Pcm {
        samples,
        sample_rate: rate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chime_is_short_and_not_clipped() {
        let chime = chime();
        let seconds = chime.samples.len() as f32 / chime.sample_rate as f32;
        assert!((0.1..0.3).contains(&seconds));
        assert!(chime.samples.iter().all(|s| s.unsigned_abs() < 10_000));
        assert_eq!(chime.samples[0], 0);
    }

    use std::sync::Mutex;
    use std::time::Duration;

    struct EchoSynth;

    impl Synth for EchoSynth {
        fn synthesise(&mut self, text: &str) -> Result<Pcm, AudioError> {
            if text == "fail" {
                return Err(AudioError::Speak("no voice".to_string()));
            }
            Ok(Pcm {
                samples: vec![0; text.len()],
                sample_rate: 22_050,
            })
        }
    }

    /// Records the length of what it played; "plays" for a moment so a stop
    /// can arrive in between.
    struct LogPlayer(Arc<Mutex<Vec<usize>>>);

    impl Player for LogPlayer {
        fn play(&mut self, audio: &Pcm, stop: &AtomicBool) -> Result<(), AudioError> {
            self.0.lock().unwrap().push(audio.samples.len());
            for _ in 0..20 {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(())
        }
    }

    fn queue() -> (SpeechQueue, Receiver<SpeechEvent>, Arc<Mutex<Vec<usize>>>) {
        let played = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = channel();
        let queue = SpeechQueue::start(
            Box::new(EchoSynth),
            Box::new(LogPlayer(Arc::clone(&played))),
            tx,
        );
        (queue, rx, played)
    }

    #[test]
    fn speaks_sentences_in_order_then_reports_idle() {
        let (queue, events, played) = queue();
        queue.say("one");
        queue.play(Pcm {
            samples: vec![0; 7],
            sample_rate: 22_050,
        });
        queue.say("three");
        queue.finish_reply();
        assert_eq!(
            events.recv_timeout(Duration::from_secs(5)).unwrap(),
            SpeechEvent::Idle
        );
        assert_eq!(*played.lock().unwrap(), [3, 7, 5]);
    }

    #[test]
    fn stop_drops_the_rest_of_the_reply_but_not_the_next_one() {
        let (queue, events, played) = queue();
        queue.say("first");
        queue.say("second!");
        queue.say("third!!!");
        queue.finish_reply();
        std::thread::sleep(Duration::from_millis(20));
        queue.stop();
        assert_eq!(
            events.recv_timeout(Duration::from_secs(5)).unwrap(),
            SpeechEvent::Idle
        );
        assert_eq!(*played.lock().unwrap(), [5]);

        queue.say("next reply");
        queue.finish_reply();
        assert_eq!(
            events.recv_timeout(Duration::from_secs(5)).unwrap(),
            SpeechEvent::Idle
        );
        assert_eq!(*played.lock().unwrap(), [5, 10]);
    }

    #[test]
    fn a_failed_sentence_is_reported_and_the_queue_goes_on() {
        let (queue, events, played) = queue();
        queue.say("fail");
        queue.say("ok");
        queue.finish_reply();
        assert!(matches!(
            events.recv_timeout(Duration::from_secs(5)).unwrap(),
            SpeechEvent::Failed(_)
        ));
        assert_eq!(
            events.recv_timeout(Duration::from_secs(5)).unwrap(),
            SpeechEvent::Idle
        );
        assert_eq!(*played.lock().unwrap(), [2]);
    }

    /// A voice that works until `broken` is set.
    struct Breakable(Arc<AtomicBool>);

    impl Synth for Breakable {
        fn synthesise(&mut self, text: &str) -> Result<Pcm, AudioError> {
            if self.0.load(Ordering::SeqCst) {
                return Err(AudioError::Speak(
                    "the speech server did not answer".to_string(),
                ));
            }
            EchoSynth.synthesise(text)
        }
    }

    fn next(events: &Receiver<SpeechEvent>) -> SpeechEvent {
        events.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    #[test]
    fn a_lost_voice_is_reported_once_and_found_again() {
        let broken = Arc::new(AtomicBool::new(false));
        let finder_broken = Arc::clone(&broken);
        let finder: VoiceFinder = Box::new(move || {
            if finder_broken.load(Ordering::SeqCst) {
                Err("No speech server answers.".to_string())
            } else {
                Ok((
                    Box::new(Breakable(Arc::clone(&finder_broken))) as Box<dyn Synth>,
                    "the speech server".to_string(),
                ))
            }
        });
        let played = Arc::new(Mutex::new(Vec::new()));
        let (tx, events) = channel();
        let queue = SpeechQueue::start_recovering(
            Some((
                Box::new(Breakable(Arc::clone(&broken))),
                "the speech server".to_string(),
            )),
            finder,
            Duration::from_millis(50),
            Box::new(LogPlayer(Arc::clone(&played))),
            tx,
        );
        queue.say("one");
        queue.finish_reply();
        assert_eq!(next(&events), SpeechEvent::Idle);

        broken.store(true, Ordering::SeqCst);
        queue.say("two");
        queue.say("three");
        queue.finish_reply();
        assert_eq!(
            next(&events),
            SpeechEvent::VoiceLost("No speech server answers.".to_string())
        );
        // The rest of the reply is dropped without another word.
        assert_eq!(next(&events), SpeechEvent::Idle);
        std::thread::sleep(Duration::from_millis(200));
        assert!(events.try_recv().is_err(), "looking again is quiet");

        broken.store(false, Ordering::SeqCst);
        assert_eq!(
            next(&events),
            SpeechEvent::VoiceBack("the speech server".to_string())
        );
        queue.say("four");
        queue.finish_reply();
        assert_eq!(next(&events), SpeechEvent::Idle);
        assert_eq!(*played.lock().unwrap(), [3, 4]);
    }

    #[test]
    fn a_voice_that_was_never_there_is_found_later() {
        let ready = Arc::new(AtomicBool::new(false));
        let found = Arc::clone(&ready);
        let finder: VoiceFinder = Box::new(move || {
            if found.load(Ordering::SeqCst) {
                Ok((Box::new(EchoSynth) as Box<dyn Synth>, "Piper".to_string()))
            } else {
                Err("no voice".to_string())
            }
        });
        let (tx, events) = channel();
        let played = Arc::new(Mutex::new(Vec::new()));
        let _queue = SpeechQueue::start_recovering(
            None,
            finder,
            Duration::from_millis(30),
            Box::new(LogPlayer(played)),
            tx,
        );
        std::thread::sleep(Duration::from_millis(100));
        assert!(events.try_recv().is_err());
        ready.store(true, Ordering::SeqCst);
        assert_eq!(next(&events), SpeechEvent::VoiceBack("Piper".to_string()));
    }

    #[test]
    fn another_voice_standing_in_is_reported_and_the_same_one_is_not() {
        let broken = Arc::new(AtomicBool::new(true));
        let name = Arc::new(Mutex::new("the speech server".to_string()));
        let finder_name = Arc::clone(&name);
        let finder: VoiceFinder = Box::new(move || {
            Ok((
                Box::new(EchoSynth) as Box<dyn Synth>,
                finder_name.lock().unwrap().clone(),
            ))
        });
        let (tx, events) = channel();
        let played = Arc::new(Mutex::new(Vec::new()));
        let queue = SpeechQueue::start_recovering(
            Some((
                Box::new(Breakable(Arc::clone(&broken))),
                "the speech server".to_string(),
            )),
            finder,
            Duration::from_secs(60),
            Box::new(LogPlayer(Arc::clone(&played))),
            tx,
        );
        // Started again, the same voice speaks: nothing to tell.
        queue.say("one");
        queue.finish_reply();
        assert_eq!(next(&events), SpeechEvent::Idle);
        assert_eq!(*played.lock().unwrap(), [3]);

        let (tx2, events2) = channel();
        *name.lock().unwrap() = "espeak-ng".to_string();
        let finder_name = Arc::clone(&name);
        let finder: VoiceFinder = Box::new(move || {
            Ok((
                Box::new(EchoSynth) as Box<dyn Synth>,
                finder_name.lock().unwrap().clone(),
            ))
        });
        let queue2 = SpeechQueue::start_recovering(
            Some((Box::new(Breakable(broken)), "the speech server".to_string())),
            finder,
            Duration::from_secs(60),
            Box::new(LogPlayer(played)),
            tx2,
        );
        queue2.say("two");
        queue2.finish_reply();
        assert!(matches!(
            next(&events2),
            SpeechEvent::VoiceStandIn { voice, .. } if voice == "espeak-ng"
        ));
        assert_eq!(next(&events2), SpeechEvent::Idle);
        drop(queue);
    }
}
