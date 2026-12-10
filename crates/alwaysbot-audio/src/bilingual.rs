//! A second language's voice: replies to something said in the second
//! language (`voice.second_language`) are spoken with `voice.second_voice`,
//! a Piper voice, and everything else with the usual voice.

use alwaysbot_core::languages::Pair;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::Config;

use crate::speech::{Pcm, Synth};
use crate::AudioError;

/// Two voices, one for each language.
pub struct Bilingual {
    first: Box<dyn Synth>,
    second: Box<dyn Synth>,
    /// The second language's code, such as "de".
    code: String,
    /// The second voice speaks what follows.
    use_second: bool,
}

impl Bilingual {
    pub fn new(first: Box<dyn Synth>, second: Box<dyn Synth>, code: &str) -> Self {
        Self {
            first,
            second,
            code: code.to_string(),
            use_second: false,
        }
    }
}

impl Synth for Bilingual {
    fn synthesise(&mut self, text: &str) -> Result<Pcm, AudioError> {
        if self.use_second {
            self.second.synthesise(text)
        } else {
            self.first.synthesise(text)
        }
    }

    fn set_language(&mut self, language: Option<&str>) {
        self.use_second = language == Some(self.code.as_str());
    }
}

/// The Piper voice for the second language, when one is set: `None` without
/// a second language or voice, an error when the voice cannot be used.
pub fn second_synth(paths: &Paths, config: &Config) -> Option<Result<Box<dyn Synth>, AudioError>> {
    Pair::from_config(&config.voice)?;
    let voice = paths.second_voice_model(config)?;
    Some(
        crate::piper::PiperSynth::new(&config.voice.piper, &voice)
            .map(|synth| Box::new(synth) as Box<dyn Synth>)
            .map_err(|e| {
                AudioError::Missing(format!(
                    "The voice for the second language is missing at {} ({e}). Download a \
                     Piper voice for it (see https://docs.alwaysbot.org/voice/#a-second-language) or set voice.second_voice.",
                    voice.display()
                ))
            }),
    )
}

/// The usual voice, joined by the second language's voice when one is set
/// and can be used. A second voice that cannot be used leaves the usual
/// voice to speak both languages, and says why on the error output.
pub fn with_second_voice(paths: &Paths, config: &Config, first: Box<dyn Synth>) -> Box<dyn Synth> {
    let Some(pair) = Pair::from_config(&config.voice) else {
        return first;
    };
    match second_synth(paths, config) {
        None => first,
        Some(Ok(second)) => Box::new(Bilingual::new(first, second, &pair.second)),
        Some(Err(e)) => {
            eprintln!("{e}");
            first
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// Says everything as one sample: its own number.
    struct Numbered(i16, Arc<Mutex<Vec<String>>>);

    impl Synth for Numbered {
        fn synthesise(&mut self, text: &str) -> Result<Pcm, AudioError> {
            self.1.lock().unwrap().push(format!("{}: {text}", self.0));
            Ok(Pcm {
                samples: vec![self.0],
                sample_rate: 16_000,
            })
        }
    }

    #[test]
    fn the_voice_follows_the_language() {
        let said = Arc::new(Mutex::new(Vec::new()));
        let mut voices = Bilingual::new(
            Box::new(Numbered(1, said.clone())),
            Box::new(Numbered(2, said.clone())),
            "de",
        );
        voices.synthesise("Hello.").unwrap();
        voices.set_language(Some("de"));
        voices.synthesise("Hallo.").unwrap();
        voices.set_language(Some("en"));
        voices.synthesise("Hi.").unwrap();
        voices.set_language(Some("de"));
        voices.set_language(None);
        voices.synthesise("Typed.").unwrap();
        assert_eq!(
            *said.lock().unwrap(),
            ["1: Hello.", "2: Hallo.", "1: Hi.", "1: Typed."]
        );
    }

    #[test]
    fn without_a_usable_second_voice_the_usual_one_speaks() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        let mut config = Config::default();
        assert!(second_synth(&paths, &config).is_none());
        config.voice.second_language = "de".to_string();
        // A language without a voice of its own.
        assert!(second_synth(&paths, &config).is_none());
        config.voice.second_voice = Some("de_DE-thorsten-medium.onnx".into());
        let error = match second_synth(&paths, &config) {
            Some(Err(e)) => e.to_string(),
            _ => panic!("the voice file is missing"),
        };
        assert!(error.contains("de_DE-thorsten-medium.onnx"), "{error}");
        // The usual voice goes on speaking both.
        let said = Arc::new(Mutex::new(Vec::new()));
        let mut synth = with_second_voice(&paths, &config, Box::new(Numbered(1, said.clone())));
        synth.set_language(Some("de"));
        assert_eq!(synth.synthesise("Hallo.").unwrap().samples, [1]);
    }
}
