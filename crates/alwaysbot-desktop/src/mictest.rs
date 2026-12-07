//! The settings window's microphone test: a live level meter, then what the
//! bot understood. The work is `alwaysbot_audio::miccheck`; this only runs
//! it off the window's thread and turns what it finds into events.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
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
}

/// How a test ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    /// What the bot understood.
    Heard { text: String },
    /// Nothing was said; the text says what to check.
    Nothing { advice: String },
    /// The test could not run.
    Failed { error: String },
}

impl Outcome {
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

/// The test that runs, if any, so a second one is refused and Stop can end
/// it.
#[derive(Default)]
pub struct Running(pub Mutex<Option<Arc<AtomicBool>>>);

impl Running {
    /// Claims the microphone test. `None` when one already runs.
    pub fn start(&self) -> Option<Arc<AtomicBool>> {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        *slot = Some(Arc::clone(&stop));
        Some(stop)
    }

    pub fn stop(&self) {
        if let Some(stop) = self.0.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            stop.store(true, Ordering::SeqCst);
        }
    }

    pub fn finished(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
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

    #[test]
    fn only_one_test_runs_at_a_time() {
        let running = Running::default();
        let stop = running.start().unwrap();
        assert!(running.start().is_none());
        running.stop();
        assert!(stop.load(Ordering::SeqCst));
        running.finished();
        assert!(running.start().is_some());
    }
}
