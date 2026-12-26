//! A second language: which of the two languages the user spoke, what the
//! brain is told about it, and the sample line a voice says in the
//! settings window. Pure logic; speech recognition and the voices are in
//! `alwaysbot-audio`.

use crate::config::VoiceConfig;

/// Languages offered by name, as Whisper's two-letter codes. Others work
/// too when written as a code in the configuration file.
pub const LANGUAGES: [(&str, &str); 24] = [
    ("en", "English"),
    ("de", "German"),
    ("es", "Spanish"),
    ("fr", "French"),
    ("it", "Italian"),
    ("pt", "Portuguese"),
    ("nl", "Dutch"),
    ("sv", "Swedish"),
    ("da", "Danish"),
    ("no", "Norwegian"),
    ("fi", "Finnish"),
    ("pl", "Polish"),
    ("cs", "Czech"),
    ("uk", "Ukrainian"),
    ("ru", "Russian"),
    ("tr", "Turkish"),
    ("el", "Greek"),
    ("he", "Hebrew"),
    ("ar", "Arabic"),
    ("hi", "Hindi"),
    ("zh", "Chinese"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("id", "Indonesian"),
];

/// The language's name in English, such as "German" for `de`.
pub fn name(code: &str) -> Option<&'static str> {
    LANGUAGES
        .iter()
        .find(|(known, _)| *known == code)
        .map(|(_, name)| *name)
}

/// Whether `code` looks like a language code: two or three lowercase
/// letters, as Whisper writes them (`en`, `de`, `haw`).
pub fn code_ok(code: &str) -> bool {
    (2..=3).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_lowercase())
}

/// The two languages the user speaks, when there is a second one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    pub first: String,
    pub second: String,
}

impl Pair {
    /// The pair the configuration names; `None` without a second language
    /// (or with the same one twice), when nothing changes.
    pub fn from_config(voice: &VoiceConfig) -> Option<Self> {
        let second = voice.second_language.trim();
        let first = voice.language.trim();
        (!second.is_empty() && second != first).then(|| Self {
            first: first.to_string(),
            second: second.to_string(),
        })
    }

    /// Which of the two was spoken, from how likely speech recognition
    /// finds each (`chance`, `None` for a language it does not know). The
    /// first language wins a tie and whenever the second is not clearly
    /// known, so nothing changes when detection fails.
    pub fn pick(&self, chance: impl Fn(&str) -> Option<f32>) -> &str {
        match (chance(&self.first), chance(&self.second)) {
            (Some(first), Some(second)) if second > first => &self.second,
            (None, Some(second)) if second > 0.0 => &self.second,
            _ => &self.first,
        }
    }
}

/// What goes to the brain for words the user said in `heard`: with a
/// second language set and the words in it, a short line asking for the
/// answer in that language follows them. Anything else goes as it is, so
/// a setup with one language sends exactly what was said.
pub fn for_brain(text: String, heard: Option<&str>, voice: &VoiceConfig) -> String {
    let Some(pair) = Pair::from_config(voice) else {
        return text;
    };
    match heard {
        Some(code) if code == pair.second => {
            let language = name(code).unwrap_or(code);
            format!("{text}{SAID_IN}{language}. Answer in {language}.)")
        }
        _ => text,
    }
}

/// What starts the line [`for_brain`] adds.
const SAID_IN: &str = "\n\n(I said this in ";

/// Whether `sent` is `text` with the line [`for_brain`] adds.
pub fn is_for_brain(sent: &str, text: &str) -> bool {
    sent.strip_prefix(text)
        .is_some_and(|rest| rest.starts_with(SAID_IN))
}

/// A short line for trying a voice: who the bot is, in the voice's
/// language when it is one of the few written out here, else in English.
pub fn sample_line(code: &str, bot_name: &str) -> String {
    let name = bot_name.trim();
    let name = if name.is_empty() { "your bot" } else { name };
    match code {
        "de" => format!("Hallo, ich bin {name}. So klinge ich."),
        "es" => format!("Hola, soy {name}. Así sueno."),
        "fr" => format!("Bonjour, je suis {name}. Voici ma voix."),
        "it" => format!("Ciao, sono {name}. Questa è la mia voce."),
        "pt" => format!("Olá, eu sou {name}. É assim que eu falo."),
        "nl" => format!("Hallo, ik ben {name}. Zo klink ik."),
        "pl" => format!("Cześć, jestem {name}. Tak brzmi mój głos."),
        _ => format!("Hi, I'm {name}. This is how I sound."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(first: &str, second: &str) -> VoiceConfig {
        VoiceConfig {
            language: first.to_string(),
            second_language: second.to_string(),
            ..VoiceConfig::default()
        }
    }

    #[test]
    fn a_pair_needs_a_second_language_that_differs() {
        assert_eq!(Pair::from_config(&voice("en", "")), None);
        assert_eq!(Pair::from_config(&voice("en", "en")), None);
        assert_eq!(
            Pair::from_config(&voice("en", " de ")),
            Some(Pair {
                first: "en".to_string(),
                second: "de".to_string()
            })
        );
    }

    #[test]
    fn the_likelier_of_the_two_is_picked_and_the_first_wins_otherwise() {
        let pair = Pair::from_config(&voice("en", "de")).unwrap();
        let chances = |en: Option<f32>, de: Option<f32>| {
            move |code: &str| match code {
                "en" => en,
                "de" => de,
                _ => Some(0.9),
            }
        };
        assert_eq!(pair.pick(chances(Some(0.2), Some(0.7))), "de");
        assert_eq!(pair.pick(chances(Some(0.7), Some(0.2))), "en");
        // A tie, or nothing known: the first language.
        assert_eq!(pair.pick(chances(Some(0.4), Some(0.4))), "en");
        assert_eq!(pair.pick(chances(None, None)), "en");
        assert_eq!(pair.pick(chances(Some(0.1), None)), "en");
        assert_eq!(pair.pick(chances(None, Some(0.3))), "de");
        // A third language being likelier changes nothing: only the two
        // count.
        assert_eq!(pair.pick(chances(Some(0.05), Some(0.01))), "en");
    }

    #[test]
    fn the_brain_is_told_only_about_the_second_language() {
        let two = voice("en", "de");
        assert_eq!(
            for_brain("Wie spät ist es?".to_string(), Some("de"), &two),
            "Wie spät ist es?\n\n(I said this in German. Answer in German.)"
        );
        assert_eq!(
            for_brain("What time is it?".to_string(), Some("en"), &two),
            "What time is it?"
        );
        assert_eq!(for_brain("Hi".to_string(), None, &two), "Hi");
        // One language: never.
        assert_eq!(
            for_brain("Hi".to_string(), Some("de"), &voice("en", "")),
            "Hi"
        );
        // A code without a name here is named by its code.
        assert!(
            for_brain("Aloha".to_string(), Some("haw"), &voice("en", "haw"))
                .ends_with("(I said this in haw. Answer in haw.)")
        );
    }

    #[test]
    fn codes_are_two_or_three_lowercase_letters() {
        for good in ["en", "de", "haw"] {
            assert!(code_ok(good), "{good}");
        }
        for bad in ["", "e", "EN", "de-DE", "deut", "d1", "../"] {
            assert!(!code_ok(bad), "{bad}");
        }
        assert_eq!(name("de"), Some("German"));
        assert_eq!(name("xx"), None);
    }

    #[test]
    fn the_sample_line_names_the_bot_in_its_language() {
        assert_eq!(
            sample_line("en", "Pixel"),
            "Hi, I'm Pixel. This is how I sound."
        );
        assert_eq!(
            sample_line("de", "Pixel"),
            "Hallo, ich bin Pixel. So klinge ich."
        );
        assert_eq!(
            sample_line("ja", " "),
            "Hi, I'm your bot. This is how I sound."
        );
    }

    #[test]
    fn the_second_language_is_read_from_the_file_and_left_out_when_unset() {
        use crate::config::Config;
        use crate::paths::Paths;
        use std::path::PathBuf;

        let config: Config = toml::from_str(
            "[voice]\nlanguage = \"en\"\nsecond_language = \"de\"\n\
             second_voice = \"de_DE-thorsten-medium.onnx\"\n",
        )
        .unwrap();
        assert_eq!(config.voice.second_language, "de");
        let paths = Paths {
            home: PathBuf::from("/home/u/.config/alwaysbot"),
        };
        assert_eq!(
            paths.second_voice_model(&config),
            Some(PathBuf::from(
                "/home/u/.config/alwaysbot/models/de_DE-thorsten-medium.onnx"
            ))
        );
        let mut absolute = config.clone();
        absolute.voice.second_voice = Some(PathBuf::from("/voices/de.onnx"));
        assert_eq!(
            paths.second_voice_model(&absolute),
            Some(PathBuf::from("/voices/de.onnx"))
        );

        // An older file: no second language, nothing changes.
        let old: Config = toml::from_str("[voice]\nlanguage = \"en\"\n").unwrap();
        assert_eq!(old.voice.second_language, "");
        assert_eq!(paths.second_voice_model(&old), None);
        assert_eq!(Pair::from_config(&old.voice), None);
        let saved = toml::to_string(&old).unwrap();
        assert!(!saved.contains("second_"), "{saved}");
        let back: Config = toml::from_str(&toml::to_string(&config).unwrap()).unwrap();
        assert_eq!(back.voice, config.voice);
    }

    #[test]
    fn a_second_language_that_is_not_a_code_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "[voice]\nsecond_language = \"German\"\n").unwrap();
        let error = crate::config::Config::load(&path).unwrap_err().to_string();
        assert!(error.contains("second_language"), "{error}");
        std::fs::write(&path, "[voice]\nsecond_language = \"de\"\n").unwrap();
        assert!(crate::config::Config::load(&path).is_ok());
    }
}
