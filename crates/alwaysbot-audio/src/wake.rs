//! Wake word detection with rustpotter.
//!
//! A wake word is built from a handful of recordings of the user saying it,
//! which is what lets everyone wake their bot by the name they gave it.

use std::collections::HashMap;
use std::path::Path;

use rustpotter::{
    Rustpotter, RustpotterConfig, WakewordRef, WakewordRefBuildFromBuffers, WakewordSave,
};

use crate::{wav, AudioError, WakeDetector, SAMPLE_RATE};

/// Size of the audio features stored per recording; rustpotter's usual value.
const MFCC_SIZE: u16 = 16;

/// Fewest recordings a wake word can be built from.
pub const MIN_RECORDINGS: usize = 3;

pub struct RustpotterWake {
    detector: Rustpotter,
    /// Samples waiting to fill one detector frame.
    pending: Vec<f32>,
    frame: usize,
    /// A surer match asked for on top of the threshold (see
    /// [`WakeDetector::set_bar`]).
    bar: Option<f32>,
}

fn config(threshold: f32) -> RustpotterConfig {
    let mut config = RustpotterConfig::default();
    config.fmt.sample_rate = SAMPLE_RATE as usize;
    config.fmt.channels = 1;
    config.detector.threshold = threshold;
    // The averaged score is a cheap first check; keep it well below the
    // threshold proper so it never decides on its own.
    config.detector.avg_threshold = threshold / 2.0;
    config
}

impl RustpotterWake {
    /// Loads a wake word file made by [`train`].
    pub fn load(path: &Path, threshold: f32) -> Result<Self, AudioError> {
        let mut detector = Rustpotter::new(&config(threshold)).map_err(AudioError::Wake)?;
        let path_text = path
            .to_str()
            .ok_or_else(|| AudioError::Wake(format!("{} is not a usable path", path.display())))?;
        detector
            .add_wakeword_from_file("wake", path_text)
            .map_err(|e| AudioError::Wake(format!("could not load {}: {e}", path.display())))?;
        let frame = detector.get_samples_per_frame();
        Ok(Self {
            detector,
            pending: Vec::new(),
            frame,
            bar: None,
        })
    }
}

impl WakeDetector for RustpotterWake {
    fn process(&mut self, samples: &[f32]) -> bool {
        self.pending.extend_from_slice(samples);
        let mut heard = false;
        while self.pending.len() >= self.frame {
            let frame: Vec<f32> = self.pending.drain(..self.frame).collect();
            if let Some(found) = self.detector.process_samples(frame) {
                if self.bar.is_none_or(|bar| found.score >= bar) {
                    heard = true;
                }
            }
        }
        heard
    }

    fn set_bar(&mut self, bar: Option<f32>) {
        self.bar = bar;
    }
}

/// Builds a wake word from recordings (mono, 16 kHz) of the user saying it
/// and saves it to `path`.
pub fn train(name: &str, recordings: &[Vec<f32>], path: &Path) -> Result<(), AudioError> {
    if recordings.len() < MIN_RECORDINGS {
        return Err(AudioError::Wake(format!(
            "a wake word needs at least {MIN_RECORDINGS} recordings, got {}",
            recordings.len()
        )));
    }
    let samples: HashMap<String, Vec<u8>> = recordings
        .iter()
        .enumerate()
        .map(|(i, recording)| (format!("{i}.wav"), wav::encode(recording, SAMPLE_RATE)))
        .collect();
    let wakeword =
        WakewordRef::new_from_sample_buffers(name.to_string(), None, None, samples, MFCC_SIZE)
            .map_err(AudioError::Wake)?;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let path_text = path
        .to_str()
        .ok_or_else(|| AudioError::Wake(format!("{} is not a usable path", path.display())))?;
    wakeword.save_to_file(path_text).map_err(AudioError::Wake)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up "word": three tones in a row, with a little variation so the
    /// recordings are not identical.
    fn word(variation: f32) -> Vec<f32> {
        let rate = SAMPLE_RATE as f32;
        let mut samples = vec![0.0; 1600];
        for (i, pitch) in [440.0, 880.0, 660.0].into_iter().enumerate() {
            let pitch = pitch * (1.0 + variation * 0.01);
            for n in 0..4000 {
                let t = n as f32 / rate;
                let fade = (n as f32 / 4000.0 * std::f32::consts::PI).sin();
                let harmonics = (t * pitch * std::f32::consts::TAU).sin()
                    + 0.4 * (t * pitch * 2.0 * std::f32::consts::TAU).sin();
                samples.push(0.25 * fade * harmonics * (1.0 + 0.05 * i as f32));
            }
        }
        samples.extend(vec![0.0; 1600]);
        samples
    }

    fn noise(len: usize) -> Vec<f32> {
        // A fixed pseudo-random hiss, quiet and unlike the word.
        let mut state = 12345u32;
        (0..len)
            .map(|_| {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                ((state >> 16) as f32 / 32768.0 - 1.0) * 0.02
            })
            .collect()
    }

    fn feed(wake: &mut RustpotterWake, audio: &[f32]) -> bool {
        let mut heard = false;
        for chunk in audio.chunks(700) {
            heard |= wake.process(chunk);
        }
        heard
    }

    #[test]
    fn trains_saves_loads_and_detects() {
        let dir = std::env::temp_dir().join(format!("alwaysbot-wake-{}", std::process::id()));
        let path = dir.join("nested").join("wake.rpw");
        let recordings: Vec<_> = [-1.0, 0.0, 1.0, 0.5].into_iter().map(word).collect();
        train("hey pixel", &recordings, &path).unwrap();
        assert!(path.exists());

        let mut wake = RustpotterWake::load(&path, 0.5).unwrap();
        assert!(!feed(&mut wake, &noise(SAMPLE_RATE as usize * 2)));

        let mut stream = noise(SAMPLE_RATE as usize);
        stream.extend(word(0.3));
        stream.extend(noise(SAMPLE_RATE as usize));
        assert!(feed(&mut wake, &stream), "the wake word was not detected");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refuses_too_few_recordings_and_missing_files() {
        let path = std::env::temp_dir().join("alwaysbot-wake-never-written.rpw");
        assert!(train("x", &[word(0.0), word(1.0)], &path).is_err());
        assert!(!path.exists());
        assert!(RustpotterWake::load(Path::new("/no/such/wake.rpw"), 0.5).is_err());
    }
}
