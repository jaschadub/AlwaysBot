//! The settings window's voice preview: a short line in the voice picked
//! in the window, made with the window's choices and never saved. The
//! engine plays it through the bot's own speakers (`Command::PreviewVoice`)
//! and says whether it could.

use alwaysbot_audio::{Pcm, Synth};
use alwaysbot_core::languages;
use alwaysbot_core::mic::MicSwitch;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::Config;

use crate::settings::Settings;

/// Which voice to try: the usual one, or the second language's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Usual,
    Second,
}

/// What would stop the preview before anything is made: the window's
/// choices that keep the bot silent.
pub fn refusal(paths: &Paths, settings: &Settings, which: Which) -> Option<String> {
    if settings.text_only {
        return Some("Text-only chat is on, so nothing is said out loud.".to_string());
    }
    if MicSwitch::load(&paths.mic()).muted {
        return Some("The bot is muted. Unmute it to hear the voice.".to_string());
    }
    if which == Which::Second {
        if settings.second_language.trim().is_empty() {
            return Some("Pick a second language first.".to_string());
        }
        if settings.second_voice.trim().is_empty() {
            return Some(
                "The usual voice says the second language too. Pick a voice for it to hear one."
                    .to_string(),
            );
        }
    }
    None
}

/// The configuration the window shows, as it would be saved, and the line
/// to say. Nothing is written.
pub fn planned(
    current: &Config,
    settings: &Settings,
    which: Which,
) -> Result<(Config, String), String> {
    let mut config = current.clone();
    settings.apply(&mut config)?;
    let language = match which {
        Which::Usual => config.voice.language.clone(),
        Which::Second => config.voice.second_language.clone(),
    };
    let line = languages::sample_line(&language, &config.bot.name);
    Ok((config, line))
}

/// Says `line` with the chosen voice, off the window's thread. The error
/// says what is missing.
pub fn make(paths: &Paths, config: &Config, which: Which, line: &str) -> Result<Pcm, String> {
    let mut synth: Box<dyn Synth> = match which {
        Which::Usual => alwaysbot_audio::open_synth(paths, config).map_err(|e| e.to_string())?,
        Which::Second => match alwaysbot_audio::bilingual::second_synth(paths, config) {
            Some(synth) => synth.map_err(|e| e.to_string())?,
            None => return Err("Pick a second language and a voice for it first.".to_string()),
        },
    };
    synth
        .synthesise(line)
        .map_err(|e| format!("The voice could not speak: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> (tempfile::TempDir, Paths) {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        (home, paths)
    }

    #[test]
    fn silence_in_the_window_or_a_mute_is_said_before_anything_is_made() {
        let (_home, paths) = paths();
        let config = Config::default();
        let mut settings = Settings::from_config(&config);
        assert_eq!(refusal(&paths, &settings, Which::Usual), None);
        settings.text_only = true;
        assert!(refusal(&paths, &settings, Which::Usual)
            .unwrap()
            .contains("Text-only"));
        settings.text_only = false;
        MicSwitch { muted: true }.save(&paths.mic()).unwrap();
        assert!(refusal(&paths, &settings, Which::Usual)
            .unwrap()
            .contains("muted"));
        MicSwitch { muted: false }.save(&paths.mic()).unwrap();
        assert!(refusal(&paths, &settings, Which::Second)
            .unwrap()
            .contains("second language"));
        settings.second_language = "de".to_string();
        assert!(refusal(&paths, &settings, Which::Second)
            .unwrap()
            .contains("voice for it"));
        settings.second_voice = "de_DE-thorsten-medium.onnx".to_string();
        assert_eq!(refusal(&paths, &settings, Which::Second), None);
    }

    #[test]
    fn the_preview_uses_the_window_and_saves_nothing() {
        let (_home, paths) = paths();
        let config = Config::default();
        let mut settings = Settings::from_config(&config);
        settings.name = "Pixel".to_string();
        settings.second_language = "de".to_string();
        let (planned_config, line) = planned(&config, &settings, Which::Usual).unwrap();
        assert_eq!(line, "Hi, I'm Pixel. This is how I sound.");
        assert_eq!(planned_config.voice.second_language, "de");
        let (_, line) = planned(&config, &settings, Which::Second).unwrap();
        assert_eq!(line, "Hallo, ich bin Pixel. So klinge ich.");
        assert!(!paths.config().exists());
        // A bad value is reported as saving would.
        settings.personality = String::new();
        assert!(planned(&config, &settings, Which::Usual).is_err());
        // The second voice's file is missing: the error says where.
        settings.personality = "Kind.".to_string();
        settings.second_voice = "de_DE-thorsten-medium.onnx".to_string();
        let (planned_config, line) = planned(&config, &settings, Which::Second).unwrap();
        let error = make(&paths, &planned_config, Which::Second, &line).unwrap_err();
        assert!(error.contains("de_DE-thorsten-medium.onnx"), "{error}");
    }
}
