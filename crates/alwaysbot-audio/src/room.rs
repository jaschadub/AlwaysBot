//! Whether the microphone picks up the music or video that plays. From
//! speakers, singing and dialogue sound like someone talking to the bot;
//! from headphones the room stays quiet, and the bot need not be careful.
//!
//! Which device plays is no safe guide (a USB sound card can be either), so
//! this goes by what the microphone hears: how much of the last while held
//! a voice. The user calling the bot is a few short words in that time, a
//! song or a film is far more.

use std::collections::VecDeque;

use crate::vad::{rms, VoiceDetector};
use crate::SAMPLE_RATE;

/// Sound is judged in pieces this long (0.1 s).
const PIECE: usize = SAMPLE_RATE as usize / 10;

/// How far back counts, in pieces: 20 seconds.
const WINDOW: usize = 200;

/// Voice within the window from which the room counts as having voices in
/// it, in pieces: 4 seconds, so calling the bot three times in a row is not
/// yet taken for singing.
const VOICED: usize = 40;

/// Voice detector score from which a piece holds a voice.
const VOICE: f32 = 0.5;

/// Sound quieter than this never counts, such as music leaking out of
/// headphones: too quiet to be taken for the user.
const QUIET: f32 = 0.004;

#[derive(Debug, Default)]
pub struct RoomVoices {
    detector: VoiceDetector,
    piece: Vec<f32>,
    /// Whether each recent piece held a voice.
    recent: VecDeque<bool>,
    voiced: usize,
}

impl RoomVoices {
    /// Whether the microphone has been picking up voices.
    pub fn voices(&self) -> bool {
        self.voiced >= VOICED
    }

    /// Feeds microphone audio; returns whether [`Self::voices`] changed.
    pub fn push(&mut self, samples: &[f32]) -> bool {
        let before = self.voices();
        for part in samples.chunks(PIECE) {
            self.piece.extend_from_slice(part);
            if self.piece.len() >= PIECE {
                let voiced = self.detector.push(&self.piece) >= VOICE && rms(&self.piece) >= QUIET;
                self.piece.clear();
                self.note(voiced);
            }
        }
        self.voices() != before
    }

    fn note(&mut self, voiced: bool) {
        self.recent.push_back(voiced);
        self.voiced += usize::from(voiced);
        if self.recent.len() > WINDOW && self.recent.pop_front() == Some(true) {
            self.voiced -= 1;
        }
    }

    /// Stands in for a song with singing, for tests.
    #[cfg(test)]
    pub fn fill(&mut self) {
        for _ in 0..WINDOW {
            self.note(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_words_are_not_singing_and_singing_wears_off() {
        let mut room = RoomVoices::default();
        // Calling the bot three times, a second each, with pauses.
        for _ in 0..3 {
            (0..10).for_each(|_| room.note(true));
            (0..20).for_each(|_| room.note(false));
        }
        assert!(!room.voices());
        room.fill();
        assert!(room.voices());
        // Headphones plugged in: quiet again within the window.
        (0..WINDOW).for_each(|_| room.note(false));
        assert!(!room.voices());
        assert_eq!(room.voiced, 0);
    }

    #[test]
    fn a_quiet_room_and_noise_hold_no_voices() {
        let mut room = RoomVoices::default();
        let mut seed = 1u32;
        for level in [0.0f32, 0.002, 0.05] {
            let sound: Vec<f32> = (0..SAMPLE_RATE * 10)
                .map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (seed as f32 / u32::MAX as f32 * 2.0 - 1.0) * level
                })
                .collect();
            for frame in sound.chunks(160) {
                room.push(frame);
            }
            assert!(!room.voices(), "{level}");
        }
    }
}
