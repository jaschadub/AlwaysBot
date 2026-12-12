//! Setting voice up from the settings window instead of a terminal:
//! downloading speech recognition and a Piper voice, and teaching the wake
//! word. The downloads are `alwaysbot_audio::fetch`; teaching the wake word
//! runs in the engine (`Command::WakeRecord`), on the same microphone
//! stream as the microphone test.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use alwaysbot_audio::fetch::{self, Part};
use alwaysbot_core::paths::Paths;
use alwaysbot_core::Config;
use serde::Serialize;

/// What the Voice tab offers to set up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VoiceSetup {
    /// Megabytes still to download for speech recognition; 0 when it is
    /// in place.
    pub hearing_mb: u64,
    /// Megabytes still to download for the Piper voice; 0 when it is in
    /// place.
    pub voice_mb: u64,
    /// Whether the `piper` program that speaks the voice is installed.
    pub piper_found: bool,
    /// How to install Piper on this system.
    pub piper_install: &'static str,
    /// What the user says to wake the bot.
    pub wake_phrase: String,
    /// Whether a wake word is saved.
    pub wake_saved: bool,
}

/// How to get the Piper program. It is not downloaded by the app: it is a
/// program with its own runtime, installed like any other.
#[cfg(not(target_os = "macos"))]
pub const PIPER_INSTALL: &str = "pipx install piper-tts";
/// On a Mac, pipx itself comes from Homebrew.
#[cfg(target_os = "macos")]
pub const PIPER_INSTALL: &str = "brew install pipx && pipx install piper-tts";

impl VoiceSetup {
    pub fn read(paths: &Paths, config: &Config) -> Self {
        Self {
            hearing_mb: fetch::megabytes(Part::Hearing.missing_bytes(paths, config)),
            voice_mb: fetch::megabytes(Part::Voice.missing_bytes(paths, config)),
            piper_found: alwaysbot_audio::program_found(&config.voice.piper),
            piper_install: PIPER_INSTALL,
            wake_phrase: config.bot.wake_phrase(),
            wake_saved: paths.wake_model(config).exists(),
        }
    }
}

/// One step of a download, for the `voice-download` event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub part: Part,
    pub done: u64,
    pub total: u64,
}

/// The download that runs now, so Stop can end it. One at a time.
#[derive(Default)]
pub struct Downloading(pub std::sync::Mutex<Option<Arc<AtomicBool>>>);

impl Downloading {
    /// Marks a download as started; `None` when one already runs.
    pub fn start(&self) -> Option<Arc<AtomicBool>> {
        let mut running = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if running.is_some() {
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        *running = Some(stop.clone());
        Some(stop)
    }

    pub fn stop(&self) {
        if let Some(stop) = self.0.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    pub fn finished(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_offers_only_what_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        let config = Config::default();
        let setup = VoiceSetup::read(&paths, &config);
        assert_eq!(setup.hearing_mb, 148);
        assert!(setup.voice_mb > 60);
        assert!(!setup.wake_saved);
        std::fs::create_dir_all(dir.path().join("models")).unwrap();
        std::fs::write(paths.stt_model(&config), b"x").unwrap();
        assert_eq!(VoiceSetup::read(&paths, &config).hearing_mb, 0);
    }

    #[test]
    fn one_download_at_a_time() {
        let downloading = Downloading::default();
        let stop = downloading.start().unwrap();
        assert!(downloading.start().is_none());
        downloading.stop();
        assert!(stop.load(std::sync::atomic::Ordering::SeqCst));
        downloading.finished();
        assert!(downloading.start().is_some());
    }
}
