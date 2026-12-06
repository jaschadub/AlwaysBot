//! Stand-ins for the real engines, for tests of front ends that use voice.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::{AudioError, Pcm, Player, Synth, Transcriber, WakeDetector};

/// Samples in a tenth of a second.
pub const FRAME: usize = 1600;

/// Hears the wake word in any frame that starts with 9.0.
pub struct MarkerWake;

impl WakeDetector for MarkerWake {
    fn process(&mut self, samples: &[f32]) -> bool {
        samples.first() == Some(&9.0)
    }
}

/// A frame [`MarkerWake`] takes for the wake word.
pub fn wake_frame() -> Vec<f32> {
    let mut frame = vec![0.0; FRAME];
    frame[0] = 9.0;
    frame
}

/// What a microphone delivers for the wake word, the pause for the chime,
/// half a second of speech and half a second of silence.
pub fn spoken_request() -> Vec<Vec<f32>> {
    let mut frames = vec![wake_frame()];
    frames.extend(std::iter::repeat_n(vec![0.0; FRAME], 4));
    frames.extend(std::iter::repeat_n(vec![0.5; FRAME], 5));
    frames.extend(std::iter::repeat_n(vec![0.0; FRAME], 5));
    frames
}

/// Understands every utterance as the same words.
pub struct FixedTranscriber(pub &'static str);

impl Transcriber for FixedTranscriber {
    fn transcribe(&mut self, _: &[f32]) -> Result<String, AudioError> {
        Ok(self.0.to_string())
    }
}

/// Writes down what it was asked to say.
#[derive(Clone, Default)]
pub struct RecordingSynth(pub Arc<Mutex<Vec<String>>>);

impl RecordingSynth {
    pub fn said(&self) -> Vec<String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Synth for RecordingSynth {
    fn synthesise(&mut self, text: &str) -> Result<Pcm, AudioError> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(text.to_string());
        Ok(Pcm {
            samples: vec![0; 16],
            sample_rate: 16_000,
        })
    }
}

/// Plays nothing, and takes `0` to do it unless it is told to stop. The
/// chime, which is longer than what [`RecordingSynth`] makes, takes no time.
pub struct PausingPlayer(pub Duration);

impl Player for PausingPlayer {
    fn play(&mut self, audio: &Pcm, stop: &AtomicBool) -> Result<(), AudioError> {
        if audio.samples.len() > 16 {
            return Ok(());
        }
        let until = Instant::now() + self.0;
        while Instant::now() < until && !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }
}
