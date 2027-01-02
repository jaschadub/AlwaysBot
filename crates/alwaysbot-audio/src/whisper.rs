//! Speech recognition with whisper.cpp, running locally.

use std::path::Path;

use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState,
};

use crate::{AudioError, Transcriber, SAMPLE_RATE};

/// How Whisper decodes. The defaults are the fast settings measured with
/// `alwaysbot hearing-bench`; each switch exists so the bench can show what
/// it costs or gains.
#[derive(Debug, Clone, PartialEq)]
pub struct WhisperOptions {
    /// Processor threads; `None` picks from the processor count.
    pub threads: Option<i32>,
    /// Look only at as much audio as was recorded, instead of the 30
    /// seconds Whisper always reads. Much faster for short requests.
    pub fit_audio: bool,
    /// Words to expect, such as the bot's name: Whisper spells them the
    /// way they are written here.
    pub prompt: String,
    /// Skip timestamps and keep one segment. Measured: barely faster and
    /// clearly less accurate, so off.
    pub fast_decode: bool,
    /// Decode again at higher temperatures when the first try looks
    /// unsure or repeats itself. A little slower, a little more accurate.
    pub fallback: bool,
    /// Run on the graphics card when the build has a GPU backend.
    pub gpu: bool,
}

impl Default for WhisperOptions {
    fn default() -> Self {
        Self {
            threads: None,
            fit_audio: true,
            prompt: String::new(),
            fast_decode: false,
            fallback: true,
            gpu: true,
        }
    }
}

impl WhisperOptions {
    /// Changes one setting by name, for trying settings out:
    /// `fit_audio`, `fast_decode`, `fallback` or `gpu` with `on` or `off`.
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), String> {
        let on = match value {
            "on" | "true" | "yes" | "1" => true,
            "off" | "false" | "no" | "0" => false,
            _ => return Err(format!("{value} is not on or off")),
        };
        match name {
            "fit_audio" => self.fit_audio = on,
            "fast_decode" => self.fast_decode = on,
            "fallback" => self.fallback = on,
            "gpu" => self.gpu = on,
            _ => return Err(format!("there is no Whisper setting called {name}")),
        }
        Ok(())
    }

    /// The settings before they were tuned: Whisper's defaults.
    pub fn untuned() -> Self {
        Self {
            fit_audio: false,
            ..Self::default()
        }
    }
}

pub struct WhisperTranscriber {
    context: WhisperContext,
    /// Reused between requests: making one allocates the model's buffers.
    state: Option<WhisperState>,
    language: String,
    /// The second language the user speaks; the two are told apart for
    /// each utterance. Only with a model that knows more than English.
    second_language: Option<String>,
    /// The language the last utterance was recognized in, with a second
    /// language set.
    heard: Option<String>,
    /// Mean log probability of the last transcript's words.
    sureness: Option<f32>,
    threads: i32,
    options: WhisperOptions,
}

/// Default thread count: every processor, at most eight; more rarely helps.
pub(crate) fn default_threads() -> i32 {
    std::thread::available_parallelism()
        .map_or(4, |n| n.get().min(8))
        .try_into()
        .unwrap_or(4)
}

/// Encoder frames per second of audio (1500 for Whisper's 30 seconds).
const ENCODER_FRAMES_PER_SECOND: f32 = 50.0;

/// The encoder window for `samples`: their length plus a margin, rounded
/// up to whole seconds. With only three seconds of context, base.en can
/// drop the end of a short request or repeat it. Keep at least five
/// seconds even for a wake phrase. 0 means the full 30 seconds.
pub fn audio_context(samples: usize) -> i32 {
    let seconds = samples as f32 / SAMPLE_RATE as f32;
    let fitted = ((seconds + 1.0).ceil().max(5.0) * ENCODER_FRAMES_PER_SECOND) as i32;
    if fitted >= 1500 {
        0
    } else {
        fitted
    }
}

impl WhisperTranscriber {
    /// Loads a ggml Whisper model. `language` is a two-letter code such as
    /// "en".
    pub fn load(model: &Path, language: &str) -> Result<Self, AudioError> {
        Self::load_with(model, language, WhisperOptions::default())
    }

    pub fn load_with(
        model: &Path,
        language: &str,
        options: WhisperOptions,
    ) -> Result<Self, AudioError> {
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
        let mut params = WhisperContextParameters::default();
        params.use_gpu(options.gpu);
        let context = WhisperContext::new_with_params(path, params).map_err(|e| {
            AudioError::Transcribe(format!("could not load {}: {e}", model.display()))
        })?;
        let threads = options.threads.unwrap_or_else(default_threads);
        let started = std::time::Instant::now();
        let mut transcriber = Self {
            context,
            state: None,
            language: language.to_string(),
            second_language: None,
            heard: None,
            sureness: None,
            threads,
            options,
        };
        // The first run is slow while memory is set up and paged in; do it
        // now, not while the user waits for an answer.
        let _ = transcriber.transcribe(&vec![0.0; SAMPLE_RATE as usize]);
        if alwaysbot_core::timing::enabled() {
            eprintln!(
                "[timing] speech recognition: {} with {threads} threads, ready in {} ms",
                model.file_name().unwrap_or_default().to_string_lossy(),
                started.elapsed().as_millis()
            );
        }
        Ok(transcriber)
    }

    /// The configured model with the tuned settings and the words to
    /// expect from the configuration (the bot's name and `voice.words`).
    pub fn for_config(
        paths: &alwaysbot_core::paths::Paths,
        config: &alwaysbot_core::Config,
    ) -> Result<Self, AudioError> {
        let options = WhisperOptions {
            prompt: alwaysbot_core::hearing::prompt(config),
            ..WhisperOptions::default()
        };
        let mut transcriber =
            Self::load_with(&paths.stt_model(config), &config.voice.language, options)?;
        if let Some(pair) = alwaysbot_core::languages::Pair::from_config(&config.voice) {
            if transcriber.context.is_multilingual() {
                transcriber.second_language = Some(pair.second);
            } else {
                eprintln!(
                    "The speech model {} knows only English, so voice.second_language is \
                     ignored. Use a model without .en in its name (see https://docs.alwaysbot.org/voice/#which-model).",
                    paths.stt_model(config).display()
                );
            }
        }
        Ok(transcriber)
    }

    /// Which of the two languages `samples` are in: Whisper's language
    /// detection, with only the two languages counted. The first language
    /// when detection fails.
    fn detect(&mut self, samples: &[f32], second: &str) -> String {
        let pair = alwaysbot_core::languages::Pair {
            first: self.language.clone(),
            second: second.to_string(),
        };
        let threads = usize::try_from(self.threads).unwrap_or(1).max(1);
        let Some(state) = self.state.as_mut() else {
            return pair.first;
        };
        let chances = match state
            .pcm_to_mel(samples, threads)
            .and_then(|()| state.lang_detect(0, threads))
        {
            Ok((_, chances)) => chances,
            Err(_) => return pair.first,
        };
        let chance = |code: &str| {
            let id = whisper_rs::get_lang_id(code)?;
            chances.get(usize::try_from(id).ok()?).copied()
        };
        pair.pick(chance).to_string()
    }

    /// Changes the words to expect, for example after the bot was renamed.
    pub fn set_prompt(&mut self, prompt: &str) {
        self.options.prompt = prompt.to_string();
    }

    pub fn options(&self) -> &WhisperOptions {
        &self.options
    }
}

impl Transcriber for WhisperTranscriber {
    fn transcribe(&mut self, samples: &[f32]) -> Result<String, AudioError> {
        let failed = |e: whisper_rs::WhisperError| AudioError::Transcribe(e.to_string());
        if self.state.is_none() {
            self.state = Some(self.context.create_state().map_err(failed)?);
        }

        // A quiet microphone's speech is often taken for silence.
        let mut samples = crate::vad::normalised(samples);
        if self.options.fit_audio {
            // whisper.cpp wants at least a second.
            let at_least = SAMPLE_RATE as usize + SAMPLE_RATE as usize / 10;
            if samples.len() < at_least {
                samples.resize(at_least, 0.0);
            }
        }
        let language = match self.second_language.clone() {
            Some(second) => {
                let language = self.detect(&samples, &second);
                self.heard = Some(language.clone());
                language
            }
            None => self.language.clone(),
        };
        let Some(state) = self.state.as_mut() else {
            unreachable!("made above")
        };

        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_language(Some(&language));
        params.set_n_threads(self.threads);
        params.set_no_context(true);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_suppress_blank(true);
        if !self.options.prompt.trim().is_empty() {
            params.set_initial_prompt(self.options.prompt.trim());
        }
        if self.options.fast_decode {
            params.set_no_timestamps(true);
            params.set_single_segment(true);
        }
        if !self.options.fallback {
            params.set_temperature_inc(0.0);
        }

        if self.options.fit_audio {
            params.set_audio_ctx(audio_context(samples.len()));
        }
        state.full(params, &samples).map_err(failed)?;
        let segments = state.full_n_segments().map_err(failed)?;
        let mut text = String::new();
        // How sure Whisper was of the words: the mean log probability of
        // the text tokens (special tokens such as timestamps left out).
        let first_special = self.context.token_eot();
        let (mut sum, mut count) = (0.0f32, 0u32);
        for segment in 0..segments {
            text.push_str(&state.full_get_segment_text_lossy(segment).map_err(failed)?);
            for token in 0..state.full_n_tokens(segment).map_err(failed)? {
                let data = state.full_get_token_data(segment, token).map_err(failed)?;
                if data.id < first_special {
                    sum += data.plog;
                    count += 1;
                }
            }
        }
        let text = clean(&text);
        self.sureness = (count > 0).then_some(sum / count as f32);
        Ok(text)
    }

    fn heard_language(&self) -> Option<String> {
        self.heard.clone()
    }

    fn sureness(&self) -> Option<f32> {
        self.sureness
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

    #[test]
    fn the_encoder_window_fits_the_recording() {
        let second = SAMPLE_RATE as usize;
        // The wake word and short questions get five seconds.
        assert_eq!(audio_context(second / 2), 250);
        assert_eq!(audio_context(2 * second), 250);
        assert_eq!(audio_context(4 * second), 250);
        // Longer ones their length plus a second, in whole seconds.
        assert_eq!(audio_context(4 * second + 100), 300);
        // Near 30 seconds, the full window.
        assert_eq!(audio_context(29 * second), 0);
    }
}
