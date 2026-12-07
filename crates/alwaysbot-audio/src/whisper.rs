//! Speech recognition with whisper.cpp, running locally.

use std::path::Path;

use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use crate::{AudioError, Transcriber};

pub struct WhisperTranscriber {
    context: WhisperContext,
    language: String,
    threads: i32,
}

impl WhisperTranscriber {
    /// Loads a ggml Whisper model. `language` is a two-letter code such as
    /// "en".
    pub fn load(model: &Path, language: &str) -> Result<Self, AudioError> {
        if !model.exists() {
            return Err(AudioError::Transcribe(format!(
                "the speech model {} does not exist",
                model.display()
            )));
        }
        // whisper.cpp logs to the terminal unless redirected.
        whisper_rs::install_logging_hooks();
        let path = model.to_str().ok_or_else(|| {
            AudioError::Transcribe(format!("{} is not a usable path", model.display()))
        })?;
        let context = WhisperContext::new_with_params(path, WhisperContextParameters::default())
            .map_err(|e| {
                AudioError::Transcribe(format!("could not load {}: {e}", model.display()))
            })?;
        let threads = std::thread::available_parallelism()
            .map_or(4, |n| n.get().min(8))
            .try_into()
            .unwrap_or(4);
        Ok(Self {
            context,
            language: language.to_string(),
            threads,
        })
    }
}

impl Transcriber for WhisperTranscriber {
    fn transcribe(&mut self, samples: &[f32]) -> Result<String, AudioError> {
        let failed = |e: whisper_rs::WhisperError| AudioError::Transcribe(e.to_string());
        let mut state = self.context.create_state().map_err(failed)?;

        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_language(Some(&self.language));
        params.set_n_threads(self.threads);
        params.set_no_context(true);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_suppress_blank(true);

        // A quiet microphone's speech is often taken for silence.
        let samples = crate::vad::normalised(samples);
        state.full(params, &samples).map_err(failed)?;
        let segments = state.full_n_segments().map_err(failed)?;
        let mut text = String::new();
        for segment in 0..segments {
            text.push_str(&state.full_get_segment_text_lossy(segment).map_err(failed)?);
        }
        Ok(clean(&text))
    }
}

/// Removes the markers Whisper emits for non-speech, such as `[BLANK_AUDIO]`
/// or `(wind blowing)`, and tidies the spacing.
fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for c in text.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_non_speech_markers() {
        assert_eq!(clean(" [BLANK_AUDIO] "), "");
        assert_eq!(
            clean(" Hello there. (keyboard clicking)  How are you?"),
            "Hello there. How are you?"
        );
        assert_eq!(clean("plain"), "plain");
    }

    #[test]
    fn a_missing_model_is_an_error() {
        assert!(WhisperTranscriber::load(Path::new("/no/such/model.bin"), "en").is_err());
    }
}
