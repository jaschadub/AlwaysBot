//! Hearing the user talk while the bot speaks.
//!
//! The microphone's sound has had the bot's own voice taken out, but never
//! all of it: what is left of the echo rises and falls with the bot's
//! voice, the room and the speakers' volume. So the detector follows that
//! leftover level and only counts sound well above it, and never below the
//! configured `talk_over_level`.

use crate::vad::rms;
use crate::SAMPLE_RATE;

/// How long the user has to talk before the bot stops. Shorter would stop
/// it for a cough or a door.
const TALK_SECONDS: f32 = 0.3;
/// Time after the voice starts in which talking does not count yet, so the
/// echo canceller can settle on the first words.
const HOLD_SECONDS: f32 = 0.3;
/// Audio kept, so the start of what the user said is part of the recording.
const KEEP_SECONDS: f32 = 0.8;
/// How far above the leftover echo the user has to be.
const ABOVE_LEFTOVER: f32 = 3.0;
/// How fast the leftover level follows sound that is louder (slowly, so the
/// user's own voice does not raise it in time to hide it) and quieter.
const LEFTOVER_RISE_SECONDS: f32 = 3.0;
const LEFTOVER_FALL_SECONDS: f32 = 0.15;
/// How often the debug readout prints.
const REPORT_SECONDS: f32 = 0.5;

fn samples(seconds: f32) -> usize {
    (seconds * SAMPLE_RATE as f32) as usize
}

/// What the detector heard over the last half second, for the readout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TalkOverReport {
    /// Loudest frame.
    pub peak: f32,
    /// What is left of the echo, as followed by the detector.
    pub leftover: f32,
    /// The level a frame has to reach to count as the user talking.
    pub threshold: f32,
    /// How much talking has been counted, in seconds; at 0.3 the bot stops.
    pub talk_seconds: f32,
}

#[derive(Debug, Clone)]
pub struct TalkOverDetector {
    /// The lowest level that counts, from the configuration.
    level: f32,
    /// Samples heard since the voice started.
    heard: usize,
    /// Talking counted: loud frames add, quiet ones take away, so short
    /// pauses between words do not reset it.
    talk: usize,
    leftover: f32,
    recent: Vec<f32>,
    peak: f32,
    since_report: usize,
}

impl TalkOverDetector {
    pub fn new(level: f32) -> Self {
        Self {
            level,
            heard: 0,
            talk: 0,
            leftover: 0.0,
            recent: Vec::new(),
            peak: 0.0,
            since_report: 0,
        }
    }

    /// Starts over for the next time the bot speaks. The leftover level is
    /// kept: the room and the speakers stay the same.
    pub fn reset(&mut self) {
        self.heard = 0;
        self.talk = 0;
        self.recent.clear();
        self.peak = 0.0;
        self.since_report = 0;
    }

    pub fn threshold(&self) -> f32 {
        self.level.max(self.leftover * ABOVE_LEFTOVER)
    }

    fn follow_leftover(&mut self, level: f32, len: usize) {
        let seconds = len as f32 / SAMPLE_RATE as f32;
        let time = if level > self.leftover {
            LEFTOVER_RISE_SECONDS
        } else {
            LEFTOVER_FALL_SECONDS
        };
        let step = 1.0 - (-seconds / time).exp();
        self.leftover += (level - self.leftover) * step;
    }

    /// Feeds the next frame heard while the bot's voice plays. Returns what
    /// the user has said so far once they talked long enough.
    pub fn push(&mut self, frame: &[f32]) -> Option<Vec<f32>> {
        self.heard += frame.len();
        self.recent.extend_from_slice(frame);
        let keep = samples(KEEP_SECONDS);
        if self.recent.len() > keep {
            let extra = self.recent.len() - keep;
            self.recent.drain(..extra);
        }
        let level = rms(frame);
        self.peak = self.peak.max(level);
        self.since_report += frame.len();
        if self.heard < samples(HOLD_SECONDS) {
            self.follow_leftover(level, frame.len());
            return None;
        }
        if level >= self.threshold() {
            self.talk += frame.len();
        } else {
            self.talk = self.talk.saturating_sub(frame.len());
        }
        self.follow_leftover(level, frame.len());
        if self.talk < samples(TALK_SECONDS) {
            return None;
        }
        Some(std::mem::take(&mut self.recent))
    }

    /// Every half second, what was heard; `None` in between.
    pub fn report(&mut self) -> Option<TalkOverReport> {
        if self.since_report < samples(REPORT_SECONDS) {
            return None;
        }
        let report = TalkOverReport {
            peak: self.peak,
            leftover: self.leftover,
            threshold: self.threshold(),
            talk_seconds: self.talk as f32 / SAMPLE_RATE as f32,
        };
        self.peak = 0.0;
        self.since_report = 0;
        Some(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: usize = 160; // 10 ms, as the echo canceller delivers.

    fn tone(level: f32) -> Vec<f32> {
        (0..FRAME)
            .map(|i| if i % 2 == 0 { level } else { -level })
            .collect()
    }

    /// Feeds `seconds` of sound at `level`; true if the bot was stopped.
    fn feed(detector: &mut TalkOverDetector, level: f32, seconds: f32) -> bool {
        let frames = (seconds * 100.0) as usize;
        (0..frames).any(|_| detector.push(&tone(level)).is_some())
    }

    #[test]
    fn a_voice_above_the_level_stops_the_bot_after_a_moment() {
        let mut detector = TalkOverDetector::new(0.02);
        assert!(!feed(&mut detector, 0.001, 0.5));
        assert!(!feed(&mut detector, 0.03, 0.25));
        assert!(feed(&mut detector, 0.03, 0.1));

        // Also when the user is already talking as the bot starts.
        let mut detector = TalkOverDetector::new(0.02);
        assert!(feed(&mut detector, 0.05, 1.0));
    }

    #[test]
    fn what_was_said_comes_back_from_the_first_word() {
        let mut detector = TalkOverDetector::new(0.02);
        feed(&mut detector, 0.001, 1.0);
        let mut heard = None;
        for _ in 0..100 {
            heard = detector.push(&tone(0.05));
            if heard.is_some() {
                break;
            }
        }
        let heard = heard.unwrap();
        let loud = heard.iter().filter(|s| s.abs() > 0.04).count();
        assert_eq!(loud, 30 * FRAME);
        assert!(heard.len() > loud, "some quiet before the first word stays");
    }

    #[test]
    fn steady_leftover_echo_raises_the_bar() {
        let mut detector = TalkOverDetector::new(0.02);
        // Echo the canceller could not take out, just below the configured
        // level, on and on.
        assert!(!feed(&mut detector, 0.018, 10.0));
        assert!(detector.threshold() > 0.05);
        // A louder sentence of the bot's does not stop it, the next reply
        // starts with the bar where it was, and a voice clearly above it
        // still gets through.
        assert!(!feed(&mut detector, 0.035, 1.0));
        detector.reset();
        assert!(!feed(&mut detector, 0.035, 1.0));
        assert!(feed(&mut detector, 0.2, 0.5));
    }

    #[test]
    fn the_first_moments_and_short_noises_do_not_count() {
        let mut detector = TalkOverDetector::new(0.02);
        assert!(!feed(&mut detector, 0.2, 0.3));
        detector.reset();
        assert!(!feed(&mut detector, 0.001, 0.4));
        for _ in 0..10 {
            assert!(!feed(&mut detector, 0.2, 0.1));
            assert!(!feed(&mut detector, 0.001, 0.1));
        }
    }

    #[test]
    fn reports_twice_a_second() {
        let mut detector = TalkOverDetector::new(0.02);
        feed(&mut detector, 0.01, 0.4);
        assert!(detector.report().is_none());
        feed(&mut detector, 0.01, 0.1);
        let report = detector.report().unwrap();
        assert!((report.peak - 0.01).abs() < 1e-4);
        assert!(report.threshold >= 0.02);
        assert!(detector.report().is_none());
    }
}
