//! A one-time word when voice is on but saying the bot's name cannot work
//! yet: no wake word has been taught, or the bot cannot hear at all. The
//! microphone stays closed until the talk button is pressed in both cases,
//! so without this the bot just stays silent when called by name.
//!
//! Each hint is shown once, in the face or pet bubble and the chat, and
//! remembered in [`Paths::hints_shown`] so it never comes back. It is
//! shown, not spoken. The Settings Voice tab and `alwaysbot doctor` keep
//! saying what is missing for as long as it is.

use std::fs;
use std::io::Write;

use alwaysbot_core::paths::Paths;
use alwaysbot_core::Config;

/// One hint and the name it is remembered by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceHint {
    pub key: &'static str,
    pub text: String,
}

/// How voice stands as the engine starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Voice {
    /// The app runs without voice on purpose (text-only chat, or started
    /// without it).
    Off,
    /// Voice is wanted but nothing can hear: no speech recognition model.
    CannotHear,
    /// Voice could not start for another reason, which the chat already
    /// says.
    Failed,
    /// Voice runs; `hands_free` when a wake word is in place.
    On { hands_free: bool },
}

/// The hint for how voice stands, unless it was shown before.
pub fn wanted(paths: &Paths, config: &Config, voice: Voice) -> Option<VoiceHint> {
    let hint = for_voice(config, voice)?;
    (!shown(paths, hint.key)).then_some(hint)
}

/// The hint for how voice stands, shown before or not.
pub fn for_voice(config: &Config, voice: Voice) -> Option<VoiceHint> {
    match voice {
        Voice::Off | Voice::Failed | Voice::On { hands_free: true } => None,
        Voice::On { hands_free: false } => Some(VoiceHint {
            key: "no-wake-word",
            text: format!(
                "Saying \"{}\" won't wake me yet. Teach me the wake word in Settings, Voice. \
                 Until then, press the talk button.",
                config.bot.wake_phrase()
            ),
        }),
        Voice::CannotHear => Some(VoiceHint {
            key: "cannot-hear",
            text: "I can't hear you yet. Set up speech recognition in Settings, Voice. \
                   Until then, type to me."
                .to_string(),
        }),
    }
}

/// Whether the hint with this name was shown before.
pub fn shown(paths: &Paths, key: &str) -> bool {
    fs::read_to_string(paths.hints_shown())
        .map(|text| text.lines().any(|line| line.trim() == key))
        .unwrap_or(false)
}

/// Remembers that the hint with this name was shown. A failure only means
/// it may be shown once more.
pub fn mark_shown(paths: &Paths, key: &str) {
    if shown(paths, key) {
        return;
    }
    let file = paths.hints_shown();
    if let Some(dir) = file.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let written = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)
        .and_then(|mut f| writeln!(f, "{key}"));
    if let Err(e) = written {
        eprintln!("could not remember a shown hint in {}: {e}", file.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        (dir, paths)
    }

    fn config() -> Config {
        let mut config = Config::default();
        config.bot.name = "Nova".to_string();
        config
    }

    #[test]
    fn no_wake_word_says_what_to_do() {
        let hint = for_voice(&config(), Voice::On { hands_free: false }).unwrap();
        assert!(hint.text.contains(&config().bot.wake_phrase()));
        assert!(hint.text.contains("Settings, Voice"));
        assert!(hint.text.contains("talk button"));
    }

    #[test]
    fn nothing_to_say_when_it_works_or_is_off() {
        for voice in [Voice::Off, Voice::Failed, Voice::On { hands_free: true }] {
            assert_eq!(for_voice(&config(), voice), None, "{voice:?}");
        }
        assert!(for_voice(&config(), Voice::CannotHear).is_some());
    }

    #[test]
    fn each_hint_is_shown_once() {
        let (_dir, paths) = paths();
        let voice = Voice::On { hands_free: false };
        let hint = wanted(&paths, &config(), voice).unwrap();
        mark_shown(&paths, hint.key);
        assert_eq!(wanted(&paths, &config(), voice), None);
        mark_shown(&paths, hint.key);
        assert_eq!(
            fs::read_to_string(paths.hints_shown()).unwrap(),
            "no-wake-word\n"
        );
        // Another hint is still shown.
        assert!(wanted(&paths, &config(), Voice::CannotHear).is_some());
    }
}
