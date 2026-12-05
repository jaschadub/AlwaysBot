//! Speech output: a queue that synthesises and plays sentences one after
//! another on its own thread, and can be cut off at any moment.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;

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
}

enum Command {
    Say(String),
    /// Ready-made audio, such as the listening chime.
    Play(Pcm),
    /// Marks the end of a reply; answered with [`SpeechEvent::Idle`].
    Flush,
}

pub struct SpeechQueue {
    commands: Sender<Command>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl SpeechQueue {
    /// Starts the speech thread. Events arrive on `events`.
    pub fn start(
        mut synth: Box<dyn Synth>,
        mut player: Box<dyn Player>,
        events: Sender<SpeechEvent>,
    ) -> Self {
        let (commands, inbox): (Sender<Command>, Receiver<Command>) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let worker = std::thread::spawn(move || {
            for command in inbox {
                match command {
                    Command::Say(text) => {
                        if stop_flag.load(Ordering::SeqCst) {
                            continue; // Cut off: drop what was still queued.
                        }
                        let spoken = synth
                            .synthesise(&text)
                            .and_then(|audio| player.play(&audio, &stop_flag));
                        if let Err(e) = spoken {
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

#[cfg(test)]
mod tests {
    use super::*;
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
}
