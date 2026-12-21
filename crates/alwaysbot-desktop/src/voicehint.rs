//! A one-time word when voice is on but saying the bot's name cannot work
//! yet: no wake word has been taught, the one taught is for the bot's old
//! name, or the bot cannot hear at all. The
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
    pub key: String,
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
    let hint = for_voice(config, voice).or_else(|| match voice {
        Voice::On { hands_free: true } => {
            crate::voicesetup::wake_taught_as(paths, config).map(|old| renamed(config, &old))
        }
        _ => None,
    })?;
    (!shown(paths, &hint.key)).then_some(hint)
}

/// The hint for a wake word taught before the bot was renamed: it still
/// wakes to the old name. Remembered per new name, so a later rename says
/// it again.
pub fn renamed(config: &Config, old: &str) -> VoiceHint {
    let phrase = config.bot.wake_phrase();
    VoiceHint {
        key: format!("renamed-wake-word {phrase}"),
        text: format!(
            "My wake word is still \"{old}\" from before my new name. Teach me \"{phrase}\" \
             in Settings, Voice. Until then, \"{old}\" still wakes me."
        ),
    }
}

/// The hint for how voice stands, shown before or not.
pub fn for_voice(config: &Config, voice: Voice) -> Option<VoiceHint> {
    match voice {
        Voice::Off | Voice::Failed | Voice::On { hands_free: true } => None,
        Voice::On { hands_free: false } => Some(VoiceHint {
            key: "no-wake-word".to_string(),
            text: format!(
                "Saying \"{}\" won't wake me yet. Teach me the wake word in Settings, Voice. \
                 Until then, press the talk button.",
                config.bot.wake_phrase()
            ),
        }),
        Voice::CannotHear => Some(VoiceHint {
            key: "cannot-hear".to_string(),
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
        mark_shown(&paths, &hint.key);
        assert_eq!(wanted(&paths, &config(), voice), None);
        mark_shown(&paths, &hint.key);
        assert_eq!(
            fs::read_to_string(paths.hints_shown()).unwrap(),
            "no-wake-word\n"
        );
        // Another hint is still shown.
        assert!(wanted(&paths, &config(), Voice::CannotHear).is_some());
    }

    #[test]
    fn a_renamed_bot_says_its_wake_word_is_for_the_old_name() {
        let (_dir, paths) = paths();
        let mut config = Config::default();
        let takes: Vec<Vec<f32>> = (0..5)
            .map(|take| {
                (0..12_000)
                    .map(|i| (i as f32 * (0.05 + take as f32 * 0.002)).sin() * 0.3)
                    .collect()
            })
            .collect();
        alwaysbot_audio::wake::train(
            &config.bot.wake_phrase(),
            &takes,
            &paths.wake_model(&config),
        )
        .unwrap();
        let on = Voice::On { hands_free: true };
        assert_eq!(wanted(&paths, &config, on), None);

        config.bot.name = "Nova".to_string();
        let hint = wanted(&paths, &config, on).unwrap();
        assert!(hint.text.contains("\"hey buddy\""), "{}", hint.text);
        assert!(hint.text.contains("Teach me \"hey nova\""), "{}", hint.text);
        mark_shown(&paths, &hint.key);
        assert_eq!(wanted(&paths, &config, on), None);

        // Renamed again: said again, for the newest name.
        config.bot.name = "Pixel".to_string();
        assert!(wanted(&paths, &config, on)
            .unwrap()
            .text
            .contains("hey pixel"));
    }
}
