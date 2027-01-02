//! Speech recognition with TinyASR, running locally. Only
//! `alwaysbot hearing-bench` uses it, to compare it with Whisper.

use std::path::Path;

use ::tinyasr::{Models, Transcription, DEFAULT_BEAM};

use crate::{AudioError, Transcriber};

/// The voice detector TinyASR needs, looked for beside the model.
pub const VAD_FILE: &str = "silero_vad.onnx";

pub struct TinyAsrTranscriber {
    models: Models,
    language: String,
    /// Words to expect, such as the bot's name.
    words: Vec<String>,
}

impl TinyAsrTranscriber {
    /// Loads an unpacked `.tzf` model. `language` is a code the model
    /// knows, such as "en"; `threads` as for Whisper, `None` for the same
    /// default.
    pub fn load(
        model: &Path,
        language: &str,
        threads: Option<i32>,
        words: Vec<String>,
    ) -> Result<Self, AudioError> {
        let vad = model.with_file_name(VAD_FILE);
        for file in [model, &vad] {
            if !file.exists() {
                return Err(AudioError::Missing(format!(
                    "{} does not exist; TinyASR needs its model and {VAD_FILE} in one \
                     folder, both unpacked (see docs/voice.md).",
                    file.display()
                )));
            }
        }
        let mut models = Models::load_file(model, &vad).map_err(|e| {
            AudioError::Transcribe(format!("could not load {}: {e}", model.display()))
        })?;
        let threads = threads.unwrap_or_else(crate::whisper::default_threads);
        models.set_threads(usize::try_from(threads).unwrap_or(1).max(1));
        let mut transcriber = Self {
            models,
            language: language.to_string(),
            words,
        };
        // Like Whisper, run once now: it starts the threads and finds out
        // whether the model knows the language.
        transcriber.transcribe(&vec![0.0; crate::SAMPLE_RATE as usize])?;
        Ok(transcriber)
    }
}

impl Transcriber for TinyAsrTranscriber {
    fn transcribe(&mut self, samples: &[f32]) -> Result<String, AudioError> {
        let mut pass = Transcription::new(&self.models, &self.language, DEFAULT_BEAM)
            .map_err(AudioError::Transcribe)?;
        let words: Vec<&str> = self.words.iter().map(String::as_str).collect();
        // 0: the library's own strength for expected words.
        pass.set_context_phrases(&words, 0.0);
        pass.push(&crate::vad::normalised(samples));
        pass.finish();
        let mut text = String::new();
        for word in pass.flatten() {
            if !word.join && !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&word.text);
        }
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_which_file_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let model = dir.path().join("en-ru-uk.tzf");
        let missing = |model: &Path| {
            TinyAsrTranscriber::load(model, "en", None, Vec::new())
                .err()
                .expect("nothing to load")
                .to_string()
        };
        assert!(missing(&model).contains("en-ru-uk.tzf"));
        std::fs::write(&model, b"not a model").unwrap();
        assert!(missing(&model).contains(VAD_FILE));
        std::fs::write(dir.path().join(VAD_FILE), b"not a model").unwrap();
        assert!(missing(&model).contains("could not load"));
    }
}
