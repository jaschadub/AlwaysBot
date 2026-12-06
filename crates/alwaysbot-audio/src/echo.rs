//! Echo cancellation: taking the bot's own voice out of what the microphone
//! hears, so the user can talk over it without the bot hearing itself.
//!
//! The speakers write what they play into an [`EchoTap`]. The microphone
//! takes the same amount of it for every frame it records, at the moment it
//! records it, so the two stay in step however late the frames are
//! processed. An [`EchoCanceller`] then removes the played sound from the
//! recorded sound. The echo reaches the microphone a little after the tap
//! saw it (the sound system's buffers and the way through the room); the
//! canceller finds that delay by itself.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::SAMPLE_RATE;

/// Played audio kept for the microphone at most. More than this means the
/// microphone has stopped taking it; the oldest goes.
const TAP_LIMIT_SECONDS: usize = 2;

/// What the speakers played, as mono 16 kHz audio, waiting to be matched
/// with what the microphone records. Clones share the same buffer.
#[derive(Debug, Clone, Default)]
pub struct EchoTap(Arc<Mutex<VecDeque<f32>>>);

impl EchoTap {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds audio that was just handed to the speakers.
    pub fn push(&self, samples: &[f32]) {
        let mut played = self.0.lock().unwrap_or_else(|e| e.into_inner());
        played.extend(samples);
        let limit = TAP_LIMIT_SECONDS * SAMPLE_RATE as usize;
        if played.len() > limit {
            let extra = played.len() - limit;
            played.drain(..extra);
        }
    }

    /// Takes the next `count` samples, silence where nothing was played.
    pub fn take(&self, count: usize) -> Vec<f32> {
        let mut played = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let have = count.min(played.len());
        let mut out: Vec<f32> = played.drain(..have).collect();
        out.resize(count, 0.0);
        out
    }
}

/// What the canceller found out about the room, when it knows.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EchoStats {
    /// How late the echo reaches the microphone.
    pub delay_ms: Option<i32>,
    /// How much quieter the canceller made the echo, in dB.
    pub reduction_db: Option<f64>,
}

/// Removes played sound from recorded sound.
pub trait EchoCanceller: Send {
    /// `recorded` and `played` are the same length and were taken at the
    /// same moment. Returns cleaned audio; it may lag behind by part of a
    /// frame, so its length can differ from the input's.
    fn process(&mut self, recorded: &[f32], played: &[f32]) -> Vec<f32>;

    fn stats(&self) -> EchoStats {
        EchoStats::default()
    }
}

/// Ten milliseconds at 16 kHz: the step the canceller works in.
const STEP: usize = SAMPLE_RATE as usize / 100;

/// Cuts any frame length into ten-millisecond steps.
#[derive(Debug, Default)]
struct Steps {
    recorded: Vec<f32>,
    played: Vec<f32>,
}

impl Steps {
    fn push(&mut self, recorded: &[f32], played: &[f32]) {
        self.recorded.extend_from_slice(recorded);
        self.played.extend_from_slice(played);
    }

    /// The next whole step of both, if there is one.
    fn next(&mut self) -> Option<(Vec<f32>, Vec<f32>)> {
        if self.recorded.len() < STEP || self.played.len() < STEP {
            return None;
        }
        let recorded = self.recorded.drain(..STEP).collect();
        let played = self.played.drain(..STEP).collect();
        Some((recorded, played))
    }
}

/// The echo canceller from WebRTC (AEC3), in its pure Rust port.
#[cfg(feature = "echo-cancel")]
pub struct WebRtcEcho {
    processor: sonora::AudioProcessing,
    steps: Steps,
}

#[cfg(feature = "echo-cancel")]
impl WebRtcEcho {
    pub fn new() -> Self {
        use sonora::config::{EchoCanceller as Aec, HighPassFilter};
        use sonora::{Config, StreamConfig};

        let config = Config {
            echo_canceller: Some(Aec::default()),
            high_pass_filter: Some(HighPassFilter::default()),
            ..Default::default()
        };
        let stream = StreamConfig::new(SAMPLE_RATE, 1);
        let processor = sonora::AudioProcessing::builder()
            .config(config)
            .capture_config(stream)
            .render_config(stream)
            .build();
        Self {
            processor,
            steps: Steps::default(),
        }
    }
}

#[cfg(feature = "echo-cancel")]
impl Default for WebRtcEcho {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "echo-cancel")]
impl EchoCanceller for WebRtcEcho {
    fn process(&mut self, recorded: &[f32], played: &[f32]) -> Vec<f32> {
        self.steps.push(recorded, played);
        let mut out = Vec::with_capacity(recorded.len() + STEP);
        while let Some((recorded, played)) = self.steps.next() {
            let mut sink = [0.0f32; STEP];
            let mut clean = [0.0f32; STEP];
            // The tap keeps both sides in step, so no outside delay is
            // known; the canceller estimates the rest.
            let _ = self.processor.set_stream_delay_ms(0);
            let rendered = self
                .processor
                .process_render_f32(&[&played], &mut [&mut sink]);
            let captured = self
                .processor
                .process_capture_f32(&[&recorded], &mut [&mut clean]);
            if rendered.is_ok() && captured.is_ok() {
                out.extend_from_slice(&clean);
            } else {
                // Better the raw sound than none.
                out.extend_from_slice(&recorded);
            }
        }
        out
    }

    fn stats(&self) -> EchoStats {
        let stats = self.processor.statistics();
        EchoStats {
            delay_ms: stats.delay_ms,
            reduction_db: stats.echo_return_loss_enhancement,
        }
    }
}

/// The echo canceller this build has, if any.
pub fn echo_canceller() -> Option<Box<dyn EchoCanceller>> {
    #[cfg(feature = "echo-cancel")]
    {
        Some(Box::new(WebRtcEcho::new()))
    }
    #[cfg(not(feature = "echo-cancel"))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tap_hands_out_what_was_played_then_silence() {
        let tap = EchoTap::new();
        let speakers = tap.clone();
        speakers.push(&[0.1, 0.2, 0.3]);
        assert_eq!(tap.take(2), [0.1, 0.2]);
        assert_eq!(tap.take(3), [0.3, 0.0, 0.0]);
        assert_eq!(tap.take(2), [0.0, 0.0]);
    }

    #[test]
    fn the_tap_forgets_old_audio_nobody_took() {
        let tap = EchoTap::new();
        let limit = TAP_LIMIT_SECONDS * SAMPLE_RATE as usize;
        tap.push(&vec![0.5; limit]);
        tap.push(&[0.9; 10]);
        let all = tap.take(limit);
        assert_eq!(all.len(), limit);
        assert_eq!(all[limit - 1], 0.9);
        assert_eq!(all[limit - 11], 0.5);
    }

    #[test]
    fn steps_are_ten_milliseconds_whatever_comes_in() {
        let mut steps = Steps::default();
        steps.push(&[1.0; 100], &[2.0; 100]);
        assert!(steps.next().is_none());
        steps.push(&[1.0; 300], &[2.0; 300]);
        let (recorded, played) = steps.next().unwrap();
        assert_eq!((recorded.len(), played.len()), (STEP, STEP));
        steps.next().unwrap();
        assert!(steps.next().is_none());
    }

    /// A noise source that sounds like nothing in particular and is the
    /// same on every run.
    #[cfg(feature = "echo-cancel")]
    fn noise(seed: &mut u32) -> f32 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
    }

    #[cfg(feature = "echo-cancel")]
    fn energy(samples: &[f32]) -> f32 {
        samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32
    }

    /// The bot's voice comes back through the room late and quieter. After
    /// a few seconds the canceller removes most of it, and a voice in the
    /// room that the speakers did not play still gets through.
    #[cfg(feature = "echo-cancel")]
    #[test]
    fn the_bots_own_voice_is_removed_and_the_users_is_kept() {
        // A quick sound system, and a slow one with Bluetooth-like buffers.
        for delay_ms in [40, 200] {
            cancels_echo_delayed_by(delay_ms);
        }
    }

    #[cfg(feature = "echo-cancel")]
    fn cancels_echo_delayed_by(delay_ms: usize) {
        let rate = SAMPLE_RATE as usize;
        let delay = rate * delay_ms / 1000;
        let mut seed = 7;
        let played: Vec<f32> = (0..rate * 8).map(|_| noise(&mut seed) * 0.6).collect();
        let echo = |i: usize| {
            if i >= delay {
                played[i - delay] * 0.5
            } else {
                0.0
            }
        };
        // The user speaks quietly (a 300 Hz tone, a third of the echo's
        // level, as into a webcam across the desk) in the last two seconds.
        let user = |i: usize| (i as f32 / rate as f32 * 300.0 * std::f32::consts::TAU).sin() * 0.04;

        let mut canceller = WebRtcEcho::new();
        let mut cleaned = Vec::new();
        let mut raw = Vec::new();
        let frame = 320; // Frames of 20 ms, not the canceller's 10 ms.
        for start in (0..played.len()).step_by(frame) {
            let recorded: Vec<f32> = (start..start + frame)
                .map(|i| echo(i) + if i >= rate * 6 { user(i) } else { 0.0 })
                .collect();
            raw.extend_from_slice(&recorded);
            cleaned.extend(canceller.process(&recorded, &played[start..start + frame]));
        }
        assert_eq!(cleaned.len(), raw.len());

        // Talking over: the bot's own echo never stops it, from the very
        // first word, and the user does.
        let mut detector = crate::talkover::TalkOverDetector::new(0.02);
        let stopped_at = cleaned
            .chunks(STEP)
            .position(|frame| detector.push(frame).is_some())
            .map(|frame| frame * STEP);
        let stopped_at = stopped_at.expect("the user's voice never stopped the bot");
        assert!(
            (rate * 6..rate * 7).contains(&stopped_at),
            "{delay_ms} ms: stopped at {:.2} s",
            stopped_at as f32 / rate as f32
        );

        // Echo alone, after the canceller has had four seconds to learn.
        let echo_only = rate * 4..rate * 6;
        let reduction =
            10.0 * (energy(&raw[echo_only.clone()]) / energy(&cleaned[echo_only])).log10();
        assert!(
            reduction > 25.0,
            "{delay_ms} ms: echo only reduced by {reduction:.1} dB"
        );

        // The user's voice survives the canceller, well above what is left
        // of the echo.
        let user_energy = energy(&(rate * 6..rate * 8).map(user).collect::<Vec<_>>());
        let kept = energy(&cleaned[rate * 6..]) / user_energy;
        assert!(
            kept > 0.3,
            "{delay_ms} ms: only {:.0} % of the user's voice is left",
            kept * 100.0
        );
    }
}
