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
    /// How loud the room is when nobody speaks: the quietest frames, slowly
    /// let rise again. `None` before the first frame.
    noise: Option<f32>,
    /// The loudest speech frame so far.
    speech_peak: f32,
}

/// The quietest sound that can count as speech, however quiet the room.
const MIN_SPEECH_LEVEL: f32 = 0.004;

/// How far above the room's noise speech has to be (about 12 dB).
const ABOVE_NOISE: f32 = 4.0;

/// Once speech started, sound this far under the loudest speech so far
/// (about 16 dB) counts as a pause, so a hissing microphone whose hiss is
/// above `speech_level` still lets a sentence end.
const PAUSE_UNDER_PEAK: f32 = 1.0 / 6.0;

/// How fast the noise estimate may rise per tenth of a second, so it
/// follows a room that gets louder without taking speech for noise.
const NOISE_RISE: f32 = 1.05;

/// Makes a quiet recording louder so speech recognition hears it: the
/// loudest sample is raised to about 0.9, with at most `MAX_GAIN` times
/// the sound. A webcam's microphone across a desk records speech far
/// below full scale, which Whisper then often takes for silence.
pub fn normalised(samples: &[f32]) -> Vec<f32> {
    const MAX_GAIN: f32 = 20.0;
    let peak = samples.iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
    if peak <= 0.0 {
        return samples.to_vec();
    }
    let gain = (0.9 / peak).clamp(1.0, MAX_GAIN);
    samples
        .iter()
        .map(|s| (s * gain).clamp(-1.0, 1.0))
        .collect()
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
            noise: None,
            speech_peak: 0.0,
        }
    }

    /// The loudness that counts as speech right now. It is the configured
    /// `speech_level` at most, and lower in a quiet room, so a quiet
    /// microphone is still heard: speech has to stand out from the room's
    /// noise by about 12 dB.
    pub fn threshold(&self) -> f32 {
        let level = self.settings.speech_level;
        match self.noise {
            Some(noise) => (noise * ABOVE_NOISE)
                .max(MIN_SPEECH_LEVEL.min(level))
                .min(level),
            None => level,
        }
    }

    /// Whether speech has started.
    pub fn heard_speech(&self) -> bool {
        self.heard_speech
    }

    /// Ends the recording now: what was recorded once speech started, or
    /// `None` when nobody has spoken yet.
    pub fn finish(&mut self) -> Option<Vec<f32>> {
        if !self.heard_speech {
            return None;
        }
        self.heard_speech = false;
        self.speech_peak = 0.0;
        Some(std::mem::take(&mut self.samples))
    }

    fn follow_noise(&mut self, loudness: f32, samples: usize) {
        let rise = NOISE_RISE.powf(samples as f32 / to_samples(0.1) as f32);
        self.noise = Some(match self.noise {
            None => loudness,
            Some(noise) => loudness.min(noise * rise),
        });
    }

    pub fn push(&mut self, frame: &[f32]) -> RecorderStatus {
        self.seen += frame.len();
        self.samples.extend_from_slice(frame);

        let loudness = rms(frame);
        let paused = self.heard_speech && loudness < self.speech_peak * PAUSE_UNDER_PEAK;
        if loudness >= self.threshold() && !paused {
            self.heard_speech = true;
            self.speech_peak = self.speech_peak.max(loudness);
            self.quiet = 0;
        } else {
            self.quiet += frame.len();
        }
        if loudness < self.threshold() || self.noise.is_none() {
            self.follow_noise(loudness, frame.len());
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

    fn level(value: f32) -> Vec<f32> {
        (0..FRAME)
            .map(|i| if i % 2 == 0 { value } else { -value })
            .collect()
    }

    #[test]
    fn quiet_speech_in_a_quiet_room_counts() {
        // A webcam microphone across a desk: the room at 0.0015, speech at
        // 0.012, well under the configured 0.02.
        let mut recorder = Recorder::new(settings());
        for _ in 0..3 {
            assert_eq!(recorder.push(&level(0.0015)), RecorderStatus::Recording);
        }
        assert!(recorder.threshold() < 0.012, "{}", recorder.threshold());
        for _ in 0..5 {
            assert_eq!(recorder.push(&level(0.012)), RecorderStatus::Recording);
        }
        let mut status = RecorderStatus::Recording;
        for _ in 0..6 {
            status = recorder.push(&level(0.0015));
            if status != RecorderStatus::Recording {
                break;
            }
        }
        assert!(matches!(status, RecorderStatus::Done(_)), "{status:?}");
    }

    #[test]
    fn a_noisy_room_does_not_count_as_speech() {
        // Steady noise just under the configured level never starts a
        // recording, and the bar never sinks below the noise.
        let mut recorder = Recorder::new(settings());
        let mut status = RecorderStatus::Recording;
        for _ in 0..10 {
            status = recorder.push(&level(0.015));
        }
        assert_eq!(status, RecorderStatus::Silence);
        assert!((recorder.threshold() - 0.02).abs() < 1e-6);
    }

    #[test]
    fn a_hissing_microphone_still_finds_the_end_of_a_sentence() {
        // Hiss above the configured level: with a fixed level it would all
        // count as speech and the recording would run to its maximum.
        let mut recorder = Recorder::new(settings());
        for _ in 0..3 {
            assert_eq!(recorder.push(&level(0.025)), RecorderStatus::Recording);
        }
        for _ in 0..5 {
            assert_eq!(recorder.push(&level(0.2)), RecorderStatus::Recording);
        }
        assert!(recorder.heard_speech());
        let mut frames = 0;
        let status = loop {
            frames += 1;
            let status = recorder.push(&level(0.025));
            if status != RecorderStatus::Recording {
                break status;
            }
            assert!(frames < 10, "the end was never found");
        };
        assert!(matches!(status, RecorderStatus::Done(_)));
    }

    #[test]
    fn finishing_early_keeps_what_was_said() {
        let mut recorder = Recorder::new(settings());
        recorder.push(&quiet());
        assert_eq!(recorder.finish(), None);
        recorder.push(&loud());
        recorder.push(&loud());
        let samples = recorder.finish().unwrap();
        assert!(samples.len() >= 2 * FRAME);
    }

    #[test]
    fn the_threshold_never_goes_above_the_setting_or_below_the_floor() {
        let mut recorder = Recorder::new(settings());
        assert_eq!(recorder.threshold(), 0.02);
        recorder.push(&level(0.0));
        assert_eq!(recorder.threshold(), MIN_SPEECH_LEVEL);
    }

    #[test]
    fn quiet_recordings_are_made_louder_within_limits() {
        let quiet: Vec<f32> = vec![0.03, -0.045, 0.01];
        let louder = normalised(&quiet);
        assert!((louder[1] + 0.9).abs() < 1e-5, "{louder:?}");
        // Very quiet sound is raised at most twenty times.
        assert!((normalised(&[0.001])[0] - 0.02).abs() < 1e-6);
        // Loud sound is left alone, silence too.
        assert_eq!(normalised(&[0.95, -0.5]), vec![0.95, -0.5]);
        assert_eq!(normalised(&[0.0, 0.0]), vec![0.0, 0.0]);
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
