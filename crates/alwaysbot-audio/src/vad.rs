//! Speech detection by loudness, and the recorder that cuts one utterance out
//! of the microphone stream.

use crate::SAMPLE_RATE;

/// Root mean square loudness of `samples`, 0 for silence.
pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f32 = samples.iter().map(|s| s * s).sum();
    (sum / samples.len() as f32).sqrt()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecorderSettings {
    /// Loudness above which a frame counts as speech.
    pub speech_level: f32,
    /// Pause after speech that ends the utterance.
    pub silence_seconds: f32,
    /// Hard limit on the utterance length.
    pub max_seconds: f32,
    /// How long to wait for speech to begin.
    pub wait_seconds: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RecorderStatus {
    /// Still waiting or recording.
    Recording,
    /// The user finished speaking; here is what they said.
    Done(Vec<f32>),
    /// Nobody spoke within the waiting time.
    Silence,
}

/// Collects one utterance. Feed it frames until it stops returning
/// [`RecorderStatus::Recording`].
#[derive(Debug)]
pub struct Recorder {
    settings: RecorderSettings,
    samples: Vec<f32>,
    /// Samples since the last frame that counted as speech.
    quiet: usize,
    /// Samples seen in total.
    seen: usize,
    heard_speech: bool,
}

/// Audio kept from before speech starts, so the first syllable is not cut.
const PRE_ROLL_SECONDS: f32 = 0.3;

fn to_samples(seconds: f32) -> usize {
    (seconds * SAMPLE_RATE as f32) as usize
}

impl Recorder {
    pub fn new(settings: RecorderSettings) -> Self {
        Self {
            settings,
            samples: Vec::new(),
            quiet: 0,
            seen: 0,
            heard_speech: false,
        }
    }

    pub fn push(&mut self, frame: &[f32]) -> RecorderStatus {
        self.seen += frame.len();
        self.samples.extend_from_slice(frame);

        if rms(frame) >= self.settings.speech_level {
            self.heard_speech = true;
            self.quiet = 0;
        } else {
            self.quiet += frame.len();
        }

        if !self.heard_speech {
            if self.seen >= to_samples(self.settings.wait_seconds) {
                return RecorderStatus::Silence;
            }
            // Keep only a short pre-roll while waiting.
            let keep = to_samples(PRE_ROLL_SECONDS);
            if self.samples.len() > keep {
                let cut = self.samples.len() - keep;
                self.samples.drain(..cut);
            }
            return RecorderStatus::Recording;
        }

        let paused = self.quiet >= to_samples(self.settings.silence_seconds);
        let too_long = self.samples.len() >= to_samples(self.settings.max_seconds);
        if paused || too_long {
            return RecorderStatus::Done(std::mem::take(&mut self.samples));
        }
        RecorderStatus::Recording
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: usize = 1600; // 0.1 s

    fn settings() -> RecorderSettings {
        RecorderSettings {
            speech_level: 0.02,
            silence_seconds: 0.5,
            max_seconds: 3.0,
            wait_seconds: 1.0,
        }
    }

    fn quiet() -> Vec<f32> {
        vec![0.001; FRAME]
    }

    fn loud() -> Vec<f32> {
        (0..FRAME)
            .map(|i| if i % 2 == 0 { 0.3 } else { -0.3 })
            .collect()
    }

    #[test]
    fn rms_measures_loudness() {
        assert_eq!(rms(&[]), 0.0);
        assert!((rms(&loud()) - 0.3).abs() < 1e-4);
        assert!(rms(&quiet()) < 0.02);
    }

    #[test]
    fn records_speech_until_a_pause() {
        let mut recorder = Recorder::new(settings());
        for _ in 0..5 {
            assert_eq!(recorder.push(&quiet()), RecorderStatus::Recording);
        }
        for _ in 0..8 {
            assert_eq!(recorder.push(&loud()), RecorderStatus::Recording);
        }
        for _ in 0..4 {
            assert_eq!(recorder.push(&quiet()), RecorderStatus::Recording);
        }
        let RecorderStatus::Done(samples) = recorder.push(&quiet()) else {
            panic!("expected the utterance to end after the pause");
        };
        // 0.3 s pre-roll, 0.8 s speech, 0.5 s trailing pause.
        assert_eq!(samples.len(), to_samples(0.3) + 8 * FRAME + 5 * FRAME);
    }

    #[test]
    fn gives_up_when_nobody_speaks() {
        let mut recorder = Recorder::new(settings());
        for _ in 0..9 {
            assert_eq!(recorder.push(&quiet()), RecorderStatus::Recording);
        }
        assert_eq!(recorder.push(&quiet()), RecorderStatus::Silence);
    }

    #[test]
    fn stops_at_the_maximum_length() {
        let mut recorder = Recorder::new(settings());
        let mut frames = 0;
        loop {
            frames += 1;
            if let RecorderStatus::Done(samples) = recorder.push(&loud()) {
                assert_eq!(samples.len(), to_samples(3.0));
                break;
            }
            assert!(frames < 100, "the recorder never stopped");
        }
        assert_eq!(frames, 30);
    }

    #[test]
    fn a_short_pause_inside_speech_does_not_end_it() {
        let mut recorder = Recorder::new(settings());
        recorder.push(&loud());
        for _ in 0..3 {
            assert_eq!(recorder.push(&quiet()), RecorderStatus::Recording);
        }
        assert_eq!(recorder.push(&loud()), RecorderStatus::Recording);
    }
}
