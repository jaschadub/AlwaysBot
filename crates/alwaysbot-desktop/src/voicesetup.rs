//! Setting voice up from the settings window instead of a terminal:
//! downloading speech recognition and a Piper voice, and teaching the wake
//! word. The downloads are `alwaysbot_audio::fetch`; teaching the wake word
//! runs in the engine (`Command::WakeRecord`), on the same microphone
//! stream as the microphone test.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use alwaysbot_audio::fetch::{self, Part};
use alwaysbot_audio::piper_app;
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
    /// Whether there is a `piper` program to speak the voice.
    pub piper_found: bool,
    /// Whether the voice download brings Piper along, because it is
    /// missing and there is one for this computer.
    pub piper_comes_along: bool,
    /// How to install Piper on this system.
    pub piper_install: &'static str,
    /// What speaks while Piper cannot, such as "the macOS system voice";
    /// `None` when nothing does.
    pub system_voice: Option<&'static str>,
    /// What the user says to wake the bot.
    pub wake_phrase: String,
    /// Whether a wake word is saved.
    pub wake_saved: bool,
    /// The phrase the saved wake word was taught as, when it is not the
    /// wake phrase any more because the bot was renamed (taught as "hey
    /// buddy", now "hey nova"). `None` when it fits or nothing is saved.
    pub wake_taught_as: Option<String>,
}

impl VoiceSetup {
    pub fn read(paths: &Paths, config: &Config) -> Self {
        Self {
            hearing_mb: fetch::megabytes(Part::Hearing.missing_bytes(paths, config)),
            voice_mb: fetch::megabytes(Part::Voice.missing_bytes(paths, config)),
            piper_found: piper_app::installed(paths, config),
            piper_comes_along: piper_app::can_set_up(paths, config),
            piper_install: alwaysbot_audio::piper_install(),
            system_voice: (config.voice.system_voice
                && config.voice.engine == alwaysbot_core::config::VoiceEngine::Auto)
                .then(alwaysbot_audio::SystemVoice::find)
                .flatten()
                .map(alwaysbot_audio::SystemVoice::name),
            wake_phrase: config.bot.wake_phrase(),
            wake_saved: paths.wake_model(config).exists(),
            wake_taught_as: wake_taught_as(paths, config),
        }
    }
}

/// The phrase the saved wake word was taught as, when it no longer fits
/// the bot's wake phrase.
pub fn wake_taught_as(paths: &Paths, config: &Config) -> Option<String> {
    let wake_phrase = config.bot.wake_phrase();
    alwaysbot_audio::wake::taught_phrase(&paths.wake_model(config))
        .filter(|taught| !alwaysbot_audio::wake::fits_phrase(taught, &wake_phrase))
}

/// Why a download is not started: a Piper voice is no use without the
/// `piper` program that speaks it, so where the download cannot bring it
/// along the voice is offered only once Piper is installed.
pub fn refusal(part: Part, paths: &Paths, config: &Config) -> Option<String> {
    let ready = piper_app::installed(paths, config) || piper_app::can_set_up(paths, config);
    (part == Part::Voice && !ready).then(|| {
        format!(
            "Install Piper first, the program that speaks this voice: `{}`. Then open the \
             settings again.",
            alwaysbot_audio::piper_install()
        )
    })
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
    fn renaming_the_bot_asks_for_the_wake_word_again() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        let mut config = Config::default();
        assert_eq!(VoiceSetup::read(&paths, &config).wake_taught_as, None);
        let takes: Vec<Vec<f32>> = (0..5)
            .map(|take| {
                (0..12_000)
                    .map(|i| (i as f32 * (0.05 + take as f32 * 0.002)).sin() * 0.3)
                    .collect()
            })
            .collect();
        let phrase = config.bot.wake_phrase();
        alwaysbot_audio::wake::train(&phrase, &takes, &paths.wake_model(&config)).unwrap();
        let setup = VoiceSetup::read(&paths, &config);
        assert!(setup.wake_saved);
        assert_eq!(setup.wake_taught_as, None);

        config.bot.name = "Nova".to_string();
        let setup = VoiceSetup::read(&paths, &config);
        assert_eq!(setup.wake_phrase, "hey nova");
        assert_eq!(setup.wake_taught_as.as_deref(), Some("hey buddy"));
    }

    #[test]
    fn a_piper_voice_is_offered_only_with_the_program_to_speak_it() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().join("home"),
        };
        let mut config = Config::default();
        config.voice.piper = dir.path().join("piper").display().to_string();
        let refused = refusal(Part::Voice, &paths, &config).unwrap();
        assert!(refused.contains("pipx install piper-tts"), "{refused}");
        assert_eq!(refusal(Part::Hearing, &paths, &config), None);
        // Windows finds `piper.exe` for `piper`.
        let file = if cfg!(windows) { "piper.exe" } else { "piper" };
        std::fs::write(dir.path().join(file), b"").unwrap();
        assert_eq!(refusal(Part::Voice, &paths, &config), None);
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
