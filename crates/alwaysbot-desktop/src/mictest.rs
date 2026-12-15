//! The settings window's microphone test: a live level meter, then what the
//! bot understood. The work is `alwaysbot_audio::miccheck`; this only runs
//! it off the window's thread and turns what it finds into events.

use std::time::{Duration, Instant};

use alwaysbot_audio::miccheck::Heard;
use alwaysbot_audio::{FeatureStatus, VoiceReadiness};
use serde::Serialize;

/// Seconds the test waits for the user to start talking.
pub const WAIT_SECONDS: f32 = 8.0;

/// The meter is redrawn at most this often.
const METER_EVERY: Duration = Duration::from_millis(50);

/// One voice feature as the settings window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FeatureLine {
    pub key: &'static str,
    pub label: &'static str,
    pub ready: bool,
    pub detail: String,
}

impl From<FeatureStatus> for FeatureLine {
    fn from(status: FeatureStatus) -> Self {
        Self {
            key: status.feature.key(),
            label: status.feature.label(),
            ready: status.ready,
            detail: status.detail,
        }
    }
}

/// Every voice feature and whether it can be used.
pub fn feature_lines(readiness: &VoiceReadiness) -> Vec<FeatureLine> {
    readiness
        .features()
        .into_iter()
        .map(FeatureLine::from)
        .collect()
}

/// The meter's position and where speech starts, both from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Level {
    pub level: f32,
    pub mark: f32,
    /// The user is talking; the test waits for a pause or Stop.
    pub hearing: bool,
}

impl Level {
    /// The meter at rest; the mark stays where it was.
    pub const QUIET: Level = Level {
        level: 0.0,
        mark: 0.0,
        hearing: false,
    };
}

/// How a test ended.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    /// What the bot understood.
    Heard { text: String },
    /// Nothing was said; the text says what to check.
    Nothing { advice: String },
    /// The test could not run.
    Failed { error: String },
    /// Something was said, but there is no speech recognition model yet to
    /// make out the words; the text says so.
    Recorded { advice: String },
    /// One recording of the wake phrase was kept.
    Took { taken: usize, needed: usize },
    /// The wake word was built and saved, with the strictness picked for
    /// it and whether the takes stood clearly apart from other sound.
    WakeSaved {
        phrase: String,
        threshold: f32,
        clear: bool,
    },
    /// How close a try came to the saved wake word, on the same scale as
    /// the strictness (`voice.wake_threshold`): at or over it wakes.
    WakeScore { score: f32 },
}

impl Outcome {
    /// A recording of `samples` that no model could turn into words.
    pub fn unrecognized(samples: usize) -> Self {
        let seconds = samples as f32 / alwaysbot_audio::SAMPLE_RATE as f32;
        Outcome::Recorded {
            advice: format!(
                "Heard you ({seconds:.1} s of speech), so the microphone works. Download \
                 speech recognition above to see the words too."
            ),
        }
    }

    pub fn from_result<E: std::fmt::Display>(result: Result<Heard, E>) -> Self {
        match result {
            Ok(Heard::Text(text)) if text.is_empty() => Outcome::Nothing {
                advice: "Something was said, but no words could be made out. Try again, \
                         closer to the microphone."
                    .to_string(),
            },
            Ok(Heard::Text(text)) => Outcome::Heard { text },
            Ok(Heard::Nothing(advice)) => Outcome::Nothing { advice },
            Err(e) => Outcome::Failed {
                error: e.to_string(),
            },
        }
    }
}

/// Passes on meter readings no more often than [`METER_EVERY`], and always
/// the first one.
pub struct Throttle {
    last: Option<Instant>,
}

impl Throttle {
    pub fn new() -> Self {
        Self { last: None }
    }

    pub fn due(&mut self, now: Instant) -> bool {
        match self.last {
            Some(last) if now.duration_since(last) < METER_EVERY => false,
            _ => {
                self.last = Some(now);
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alwaysbot_audio::SpeechEngine;
    use alwaysbot_core::paths::Paths;
    use alwaysbot_core::Config;

    #[test]
    fn every_feature_has_a_line() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        std::fs::create_dir_all(home.path().join("models")).unwrap();
        std::fs::write(home.path().join("models/ggml-base.en.bin"), b"x").unwrap();
        let readiness =
            VoiceReadiness::from_parts(&paths, &Config::default(), Ok(SpeechEngine::Piper));
        let lines = feature_lines(&readiness);
        let keys: Vec<_> = lines.iter().map(|line| line.key).collect();
        assert_eq!(
            keys,
            ["push_to_talk", "spoken_replies", "hands_free", "talk_over"]
        );
        let ready: Vec<_> = lines.iter().map(|line| line.ready).collect();
        assert_eq!(ready, [true, true, false, true]);
        assert!(lines[2].detail.contains("wake train"));
    }

    #[test]
    fn outcomes_say_what_happened() {
        let heard = |result: Result<Heard, String>| Outcome::from_result(result);
        assert_eq!(
            heard(Ok(Heard::Text("hello".to_string()))),
            Outcome::Heard {
                text: "hello".to_string()
            }
        );
        assert!(matches!(
            heard(Ok(Heard::Text(String::new()))),
            Outcome::Nothing { .. }
        ));
        assert!(matches!(
            heard(Err("no microphone".to_string())),
            Outcome::Failed { error } if error == "no microphone"
        ));
        let json = serde_json::to_string(&heard(Ok(Heard::Nothing("x".into())))).unwrap();
        assert_eq!(json, r#"{"kind":"nothing","advice":"x"}"#);
    }

    #[test]
    fn the_meter_is_not_flooded() {
        let mut throttle = Throttle::new();
        let start = Instant::now();
        assert!(throttle.due(start));
        assert!(!throttle.due(start + Duration::from_millis(10)));
        assert!(throttle.due(start + Duration::from_millis(60)));
    }
}
