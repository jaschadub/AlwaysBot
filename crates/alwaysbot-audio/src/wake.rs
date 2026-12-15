//! Wake word detection with rustpotter-ng.
//!
//! A wake word is built from a handful of recordings of the user saying it,
//! which is what lets everyone wake their bot by the name they gave it.
//!
//! rustpotter-ng compares the live audio with those recordings. To keep that
//! cheap while the bot listens all day, the comparison only runs while a
//! small voice detector hears someone talking (the "gate"). Teaching the
//! wake word also picks the threshold from the recordings themselves.

use std::collections::VecDeque;
use std::path::Path;

use rustpotter_ng::{Rustpotter, RustpotterConfig, WakewordLoad, WakewordRef, WakewordSave};

use crate::vad::VoiceDetector;
use crate::{AudioError, WakeDetector, WakeHeard, SAMPLE_RATE};

pub use rustpotter_ng::Calibration;

/// Size of the audio features stored per recording; rustpotter's usual value.
const MFCC_SIZE: u16 = 16;

/// Fewest recordings a wake word can be built from.
pub const MIN_RECORDINGS: usize = 3;

/// How many recordings teaching the wake word asks for: more takes give
/// the comparison more ways the user says it, and calibration more to go on.
pub const SUGGESTED_RECORDINGS: usize = 5;

/// Voice detector score from which the gate opens. Lower than what starts a
/// recording, because a missed wake word costs more than a little work.
const GATE_VOICE: f32 = 0.3;

/// The gate stays open this long after the voice, on top of the wake word's
/// own length, so the end of the word is still compared.
const GATE_HOLD_SECONDS: f32 = 0.4;

/// Audio kept for [`WakeHeard`]: the longest wake word and what follows.
const HISTORY_SECONDS: f32 = 4.0;

/// Audio kept before and after the wake word in [`WakeHeard::word`]: the
/// detector's idea of where the word starts and ends is rough.
const WORD_LEAD_SECONDS: f32 = 0.3;
const WORD_TAIL_SECONDS: f32 = 0.3;

/// How the detector runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeMode {
    /// rustpotter-ng as AlwaysBot uses it: compared only while someone
    /// talks.
    Gated,
    /// Compared on every frame, as AlwaysBot used rustpotter 3.0.2. For the
    /// A/B comparison.
    Classic,
}

pub struct RustpotterWake {
    detector: Rustpotter,
    /// Samples waiting to fill one detector frame.
    pending: Vec<f32>,
    frame: usize,
    /// A surer match asked for on top of the threshold (see
    /// [`WakeDetector::set_bar`]).
    bar: Option<f32>,
    mode: WakeMode,
    voice: VoiceDetector,
    /// Samples fed so far, and until when the gate stays open.
    position: usize,
    open_until: usize,
    hold: usize,
    /// Frames compared and frames seen, for the benchmark.
    compared: u64,
    frames: u64,
    history: VecDeque<f32>,
    heard: Option<WakeHeard>,
    debug: bool,
}

fn config(threshold: f32) -> RustpotterConfig {
    let mut config = RustpotterConfig::default();
    config.fmt.sample_rate = SAMPLE_RATE as usize;
    config.fmt.channels = 1;
    config.fmt.sample_format = rustpotter_ng::SampleFormat::F32;
    config.detector.threshold = threshold;
    // The averaged score is a cheap first check; keep it well below the
    // threshold proper so it never decides on its own.
    config.detector.avg_threshold = threshold / 2.0;
    config
}

fn seconds(seconds: f32) -> usize {
    (seconds * SAMPLE_RATE as f32) as usize
}

impl RustpotterWake {
    /// Loads a wake word file made by [`train`].
    pub fn load(path: &Path, threshold: f32) -> Result<Self, AudioError> {
        Self::load_with(path, threshold, WakeMode::Gated)
    }

    pub fn load_with(path: &Path, threshold: f32, mode: WakeMode) -> Result<Self, AudioError> {
        let mut detector = Rustpotter::new(&config(threshold)).map_err(AudioError::Wake)?;
        let path_text = path
            .to_str()
            .ok_or_else(|| AudioError::Wake(format!("{} is not a usable path", path.display())))?;
        detector
            .add_wakeword_from_file("wake", path_text)
            .map_err(|e| AudioError::Wake(format!("could not load {}: {e}", path.display())))?;
        let frame = detector.get_samples_per_frame();
        let hold = detector.wakeword_samples() + seconds(GATE_HOLD_SECONDS);
        Ok(Self {
            detector,
            pending: Vec::new(),
            frame,
            bar: None,
            mode,
            voice: VoiceDetector::default(),
            position: 0,
            open_until: 0,
            hold,
            compared: 0,
            frames: 0,
            history: VecDeque::with_capacity(seconds(HISTORY_SECONDS)),
            heard: None,
            debug: std::env::var_os("ALWAYSBOT_VOICE_DEBUG")
                .is_some_and(|v| !v.is_empty() && v != "0"),
        })
    }

    /// The share of audio frames that were compared with the wake word.
    pub fn compared_share(&self) -> f32 {
        if self.frames == 0 {
            0.0
        } else {
            self.compared as f32 / self.frames as f32
        }
    }

    fn remember(&mut self, samples: &[f32]) {
        let keep = seconds(HISTORY_SECONDS);
        self.history.extend(samples.iter().copied());
        let excess = self.history.len().saturating_sub(keep);
        self.history.drain(..excess);
    }

    /// The wake word and what followed, `after` samples back from the end
    /// of the history.
    fn heard(&self, after: usize, score: f32) -> WakeHeard {
        let len = self.history.len();
        let word_end = len.saturating_sub(after);
        let word_start = word_end
            .saturating_sub(self.hold - seconds(GATE_HOLD_SECONDS) + seconds(WORD_LEAD_SECONDS));
        let tail_end = (word_end + seconds(WORD_TAIL_SECONDS)).min(len);
        WakeHeard {
            word: self.history.range(word_start..tail_end).copied().collect(),
            after: self.history.range(word_end..).copied().collect(),
            score,
        }
    }
}

impl WakeDetector for RustpotterWake {
    fn process(&mut self, samples: &[f32]) -> bool {
        self.remember(samples);
        self.pending.extend_from_slice(samples);
        let mut heard = false;
        let mut start = 0;
        while self.pending.len() - start >= self.frame {
            let frame = &self.pending[start..start + self.frame];
            start += self.frame;
            self.position += self.frame;
            self.frames += 1;
            if self.mode == WakeMode::Gated {
                if self.voice.push(frame) >= GATE_VOICE {
                    self.open_until = self.position + self.hold;
                }
                let open = self.position <= self.open_until;
                self.detector.set_voice_gate(Some(open));
                if open {
                    self.compared += 1;
                }
            } else {
                self.compared += 1;
            }
            let Some(found) = self.detector.process_samples(frame.to_vec()) else {
                continue;
            };
            let sure = self.bar.is_none_or(|bar| found.score >= bar);
            if self.debug {
                eprintln!(
                    "wake word: score {:.2}{}",
                    found.score,
                    if sure { "" } else { ", under the bar" }
                );
            }
            if sure {
                heard = true;
                // What came after the word: the detector's wait, plus the
                // samples not yet fed to it.
                let unfed = self.pending.len() - start;
                self.heard = Some(self.heard(found.samples_after + unfed, found.score));
            }
        }
        self.pending.drain(..start);
        heard
    }

    fn set_bar(&mut self, bar: Option<f32>) {
        self.bar = bar;
    }

    fn take_heard(&mut self) -> Option<WakeHeard> {
        self.heard.take()
    }
}

/// Cuts the quiet before and after the word out of a recording, keeping a
/// few hundredths of a second either side. Recordings come with the room's
/// quiet around them (the recorder keeps some before speech and waits for a
/// pause after it), and quiet in the reference makes the comparison
/// costlier, less sure and wrong about where the word ends.
pub fn trim(recording: &[f32]) -> Vec<f32> {
    const PIECE: usize = 160; // 10 ms
    let levels: Vec<f32> = recording.chunks(PIECE).map(crate::vad::rms).collect();
    let loudest = levels.iter().copied().fold(0.0f32, f32::max);
    if loudest <= 0.0 {
        return recording.to_vec();
    }
    // About 26 dB under the loudest part counts as quiet.
    let floor = loudest * 0.05;
    let first = levels.iter().position(|l| *l >= floor).unwrap_or(0);
    let last = levels
        .iter()
        .rposition(|l| *l >= floor)
        .unwrap_or(levels.len() - 1);
    let margin = 5; // 50 ms
    let start = first.saturating_sub(margin) * PIECE;
    let end = ((last + 1 + margin) * PIECE).min(recording.len());
    recording[start..end].to_vec()
}

/// Builds a wake word from recordings (mono, 16 kHz) of the user saying it,
/// saves it to `path`, and says which threshold suits it.
pub fn train(name: &str, recordings: &[Vec<f32>], path: &Path) -> Result<Calibration, AudioError> {
    train_with(name, recordings, path, true)
}

/// [`train`], optionally without trimming the recordings, as AlwaysBot
/// built wake words before rustpotter-ng (for the comparison).
pub fn train_with(
    name: &str,
    recordings: &[Vec<f32>],
    path: &Path,
    trimmed: bool,
) -> Result<Calibration, AudioError> {
    let recordings: Vec<Vec<f32>> = if trimmed {
        recordings.iter().map(|r| trim(r)).collect()
    } else {
        recordings.to_vec()
    };
    let recordings = &recordings[..];
    if recordings.len() < MIN_RECORDINGS {
        return Err(AudioError::Wake(format!(
            "a wake word needs at least {MIN_RECORDINGS} recordings, got {}",
            recordings.len()
        )));
    }
    let wakeword =
        rustpotter_ng::build_reference(name, recordings, MFCC_SIZE).map_err(AudioError::Wake)?;
    let calibration =
        rustpotter_ng::calibrate(recordings, &[], MFCC_SIZE).map_err(AudioError::Wake)?;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let path_text = path
        .to_str()
        .ok_or_else(|| AudioError::Wake(format!("{} is not a usable path", path.display())))?;
    wakeword.save_to_file(path_text).map_err(AudioError::Wake)?;
    Ok(calibration)
}

/// The best score a saved wake word reaches in `audio`, on the scale of
/// the threshold: for the benchmark and the settings window's try.
pub fn score(path: &Path, audio: &[f32]) -> Result<f32, AudioError> {
    let path_text = path
        .to_str()
        .ok_or_else(|| AudioError::Wake(format!("{} is not a usable path", path.display())))?;
    let wakeword = WakewordRef::load_from_file(path_text).map_err(AudioError::Wake)?;
    rustpotter_ng::best_score(&wakeword, audio).map_err(AudioError::Wake)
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
        let calibration = train("hey pixel", &recordings, &path).unwrap();
        assert!(calibration.threshold > 0.3 && calibration.threshold < 0.85);
        assert!(path.exists());

        // The made-up word is tones, which the voice detector rightly does
        // not take for a voice, so this compares on every frame.
        let mut wake = RustpotterWake::load_with(&path, 0.5, WakeMode::Classic).unwrap();
        assert!(!feed(&mut wake, &noise(SAMPLE_RATE as usize * 2)));

        let mut stream = noise(SAMPLE_RATE as usize);
        stream.extend(word(0.3));
        let word_end = stream.len();
        stream.extend(noise(SAMPLE_RATE as usize));
        let mut fed = 0;
        let mut heard = None;
        for chunk in stream.chunks(700) {
            fed += chunk.len();
            if wake.process(chunk) {
                heard = wake.take_heard().map(|h| (h, fed));
                break;
            }
        }
        let (heard, fed) = heard.expect("the wake word was not detected");
        // What came after the word starts near where the word really ended.
        let after_start = fed - heard.after.len();
        assert!(
            after_start + 4000 >= word_end && after_start <= word_end + 4000,
            "{after_start} vs {word_end}"
        );
        assert!(heard.word.len() > 8000);
        assert!(heard.score >= 0.5);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn nothing_is_compared_while_nobody_talks() {
        let dir = std::env::temp_dir().join(format!("alwaysbot-wake-gate-{}", std::process::id()));
        let path = dir.join("wake.rpw");
        let recordings: Vec<_> = [-1.0, 0.0, 1.0].into_iter().map(word).collect();
        train("hey pixel", &recordings, &path).unwrap();

        // Sound starting out of nothing looks like a voice for a moment,
        // as it does when the microphone opens; after that, hiss is not.
        let mut gated = RustpotterWake::load(&path, 0.5).unwrap();
        feed(&mut gated, &noise(SAMPLE_RATE as usize * 3));
        let compared = gated.compared;
        feed(&mut gated, &noise(SAMPLE_RATE as usize * 3));
        assert_eq!(gated.compared, compared);

        let mut classic = RustpotterWake::load_with(&path, 0.5, WakeMode::Classic).unwrap();
        feed(&mut classic, &noise(SAMPLE_RATE as usize * 3));
        assert_eq!(classic.compared_share(), 1.0);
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
