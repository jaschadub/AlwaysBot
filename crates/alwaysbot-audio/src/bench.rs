//! A repeatable check of how fast and how well the bot understands speech:
//! a folder of recordings with what was said in each, run through the same
//! end-of-speech detection and speech recognition the voice loop uses.
//!
//! A test item is `<name>.wav` (mono, 16 kHz) with `<name>.txt`, the words
//! said. An optional `<name>.json` gives `speech_end`, the sample where
//! speech really ends; without it the end is found from the loudness.
//! `alwaysbot hearing-bench record` makes such a folder with the user's own
//! voice and microphone.

use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::vad::{rms, Recorder, RecorderSettings, RecorderStatus};
use crate::{AudioError, Transcriber, SAMPLE_RATE};

/// One recording to test with.
#[derive(Debug, Clone)]
pub struct BenchItem {
    pub name: String,
    pub samples: Vec<f32>,
    pub reference: String,
    /// The sample at which speech ends.
    pub speech_end: usize,
}

/// Reads every `.wav` with a `.txt` beside it in `dir`, sorted by name.
pub fn load_dir(dir: &Path) -> Result<Vec<BenchItem>, AudioError> {
    let mut wavs: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "wav"))
        .filter(|path| path.with_extension("txt").exists())
        .collect();
    wavs.sort();
    let mut items = Vec::new();
    for wav in wavs {
        let samples = read_wav(&wav)?;
        let reference = std::fs::read_to_string(wav.with_extension("txt"))?
            .trim()
            .to_string();
        let speech_end = std::fs::read_to_string(wav.with_extension("json"))
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|value| value.get("speech_end")?.as_u64())
            .map(|end| end as usize)
            .unwrap_or_else(|| speech_end_by_loudness(&samples));
        let name = wav
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        items.push(BenchItem {
            name,
            samples,
            reference,
            speech_end,
        });
    }
    Ok(items)
}

/// Reads a 16-bit WAV file as mono 16 kHz.
fn read_wav(path: &Path) -> Result<Vec<f32>, AudioError> {
    let (samples, rate) = crate::wav::read(std::fs::File::open(path)?)?;
    if rate == SAMPLE_RATE {
        return Ok(samples);
    }
    Ok(crate::Resampler::new(rate, 1, SAMPLE_RATE).process(&samples))
}

/// Where speech ends in a recording, judged afterwards with the whole of
/// it at hand: the end of the last 20 ms stretch within 30 dB of the
/// loudest one and well above the quietest tenth.
pub fn speech_end_by_loudness(samples: &[f32]) -> usize {
    const STEP: usize = SAMPLE_RATE as usize / 50;
    let levels: Vec<f32> = samples.chunks(STEP).map(rms).collect();
    if levels.is_empty() {
        return 0;
    }
    let peak = levels.iter().copied().fold(0.0f32, f32::max);
    let mut sorted = levels.clone();
    sorted.sort_by(f32::total_cmp);
    let floor = sorted[sorted.len() / 10];
    let bar = (peak / 31.6).max(floor * 3.0);
    levels
        .iter()
        .rposition(|&level| level >= bar)
        .map_or(0, |i| ((i + 1) * STEP).min(samples.len()))
}

/// What end-of-speech detection made of one recording.
#[derive(Debug, Clone, PartialEq)]
pub struct Endpoint {
    /// The audio handed to speech recognition.
    pub utterance: Vec<f32>,
    /// Seconds from the real end of speech to the decision that the user
    /// stopped; negative when it stopped them early.
    pub wait: f32,
    /// It decided the user stopped before they did.
    pub cut_short: bool,
    /// Nothing counted as speech.
    pub missed: bool,
    /// Text recognized ahead during a short pause that covers the whole
    /// utterance, with the seconds after the real end of speech at which
    /// it was ready, and how long recognizing took.
    pub ahead: Option<(String, f32, f32)>,
    /// The recording was ended early because the text recognized ahead
    /// read as a whole request.
    pub quick: bool,
}

/// Plays `samples` through a [`Recorder`] in 10 ms frames, as the
/// microphone delivers them, with room sound after the recording so the
/// pause can end it. With `quick`, what was said up to a short pause is
/// recognized there, as the desktop app does, and with `finish_early`
/// taken as the end when it reads as a whole request; the audio clock
/// waits for recognition as it would in real life.
pub fn endpoint(
    samples: &[f32],
    speech_end: usize,
    settings: RecorderSettings,
    voice_detector: bool,
    mut quick: Option<(&mut dyn Transcriber, f32)>,
    finish_early: bool,
) -> Result<Endpoint, AudioError> {
    const FRAME: usize = SAMPLE_RATE as usize / 100;
    let settings = RecorderSettings {
        // The test starts with speech already expected.
        wait_seconds: settings
            .wait_seconds
            .max(samples.len() as f32 / SAMPLE_RATE as f32),
        ..settings
    };
    let mut recorder = if voice_detector {
        Recorder::listening(settings)
    } else {
        Recorder::new(settings)
    };
    if let Some((_, pause)) = quick.as_ref() {
        recorder.set_quick_pause(*pause);
    }
    // Recordings end with room sound; after them comes more of its quietest.
    let tail_level = samples[speech_end.min(samples.len())..]
        .chunks(FRAME)
        .map(rms)
        .fold(f32::INFINITY, f32::min);
    let tail_level = if tail_level.is_finite() {
        tail_level
    } else {
        0.0
    };
    let pad: Vec<f32> = (0..FRAME)
        .map(|i| if i % 2 == 0 { tail_level } else { -tail_level })
        .collect();
    let seconds_after_end = |at: usize| (at as f32 - speech_end as f32) / SAMPLE_RATE as f32;
    // Recognition ahead: its mark, text, when it is ready (in samples) and
    // how long it took.
    let mut ahead: Option<(u64, String, usize, f32)> = None;
    let limit = samples.len() + 10 * SAMPLE_RATE as usize;
    let mut at = 0usize;
    while at < limit {
        let frame = if at < samples.len() {
            &samples[at..(at + FRAME).min(samples.len())]
        } else {
            &pad[..]
        };
        at += frame.len();
        let status = recorder.push(frame);
        if let (Some((transcriber, _)), Some((snapshot, mark))) =
            (quick.as_mut(), recorder.take_quick())
        {
            // One at a time, as in the app.
            let busy = ahead.as_ref().is_some_and(|(_, _, ready, _)| *ready > at);
            if !busy {
                let started = Instant::now();
                let text = transcriber.transcribe(&snapshot)?;
                let took = started.elapsed().as_secs_f32();
                let ready = at + (took * SAMPLE_RATE as f32) as usize;
                ahead = Some((mark, text, ready, took));
            }
        }
        if let Some((mark, text, ready, took)) = ahead.clone() {
            if mark != recorder.speech_frames() {
                // The user went on: the next pause recognizes again.
                if ready <= at {
                    ahead = None;
                }
            } else if finish_early
                && ready <= at
                && status == RecorderStatus::Recording
                && alwaysbot_core::unfinished::sounds_complete(&text)
            {
                let utterance = recorder.finish().unwrap_or_default();
                return Ok(Endpoint {
                    utterance,
                    wait: seconds_after_end(at),
                    cut_short: at + (SAMPLE_RATE as usize) / 5 < speech_end,
                    missed: false,
                    ahead: Some((text, seconds_after_end(ready), took)),
                    quick: true,
                });
            }
        }
        match status {
            RecorderStatus::Recording => {}
            RecorderStatus::Done(utterance) => {
                let ahead = ahead
                    .filter(|(mark, ..)| *mark == recorder.speech_frames())
                    .map(|(_, text, ready, took)| (text, seconds_after_end(ready), took));
                return Ok(Endpoint {
                    utterance,
                    wait: seconds_after_end(at),
                    // Ended more than a word's gap before the real end.
                    cut_short: at + (SAMPLE_RATE as usize) / 5 < speech_end,
                    missed: false,
                    ahead,
                    quick: false,
                });
            }
            RecorderStatus::Silence => break,
        }
    }
    Ok(match recorder.finish() {
        Some(utterance) => Endpoint {
            utterance,
            wait: seconds_after_end(at),
            cut_short: false,
            missed: false,
            ahead: None,
            quick: false,
        },
        None => Endpoint {
            utterance: Vec::new(),
            wait: 0.0,
            cut_short: false,
            missed: true,
            ahead: None,
            quick: false,
        },
    })
}

/// How one recording went.
#[derive(Debug, Clone)]
pub struct ItemResult {
    pub name: String,
    pub reference: String,
    pub heard: String,
    /// Word errors and words in the reference.
    pub errors: usize,
    pub words: usize,
    /// Seconds from the real end of speech to the decision it ended.
    pub wait: f32,
    pub cut_short: bool,
    /// Seconds speech recognition took.
    pub recognize: f32,
    /// Seconds from the real end of speech to the text being ready.
    pub to_text: f32,
    /// Ended early on a whole request recognized during a short pause.
    pub quick: bool,
    /// Seconds of audio recognized.
    pub audio: f32,
}

/// How the bench listens.
#[derive(Debug, Clone, Copy)]
pub struct BenchMode {
    /// Recognize each recording whole, skipping end-of-speech detection.
    pub whole: bool,
    /// Ask the voice detector, not only loudness.
    pub voice_detector: bool,
    /// Recognize during short pauses, so the text is ready sooner.
    pub ahead: bool,
    /// Also finish early when that text reads as a whole request.
    pub quick_finish: bool,
    /// The short pause for that, in seconds.
    pub quick_pause: f32,
}

/// Runs every item through end-of-speech detection and `transcriber`.
pub fn run(
    items: &[BenchItem],
    settings: RecorderSettings,
    transcriber: &mut dyn Transcriber,
    mode: BenchMode,
    mut progress: impl FnMut(&ItemResult),
) -> Result<Vec<ItemResult>, AudioError> {
    let mut results = Vec::new();
    for item in items {
        let found = if mode.whole {
            Endpoint {
                utterance: item.samples.clone(),
                wait: 0.0,
                cut_short: false,
                missed: false,
                ahead: None,
                quick: false,
            }
        } else {
            let quick: Option<(&mut dyn Transcriber, f32)> = if mode.ahead || mode.quick_finish {
                Some((&mut *transcriber, mode.quick_pause))
            } else {
                None
            };
            endpoint(
                &item.samples,
                item.speech_end,
                settings,
                mode.voice_detector,
                quick,
                mode.quick_finish,
            )?
        };
        let (heard, recognize, to_text) = match &found.ahead {
            Some((text, ready, took)) => (text.clone(), *took, found.wait.max(*ready).max(0.0)),
            None => {
                let started = Instant::now();
                let heard = if found.utterance.is_empty() {
                    String::new()
                } else {
                    transcriber.transcribe(&found.utterance)?
                };
                let took = started.elapsed().as_secs_f32();
                (heard, took, found.wait.max(0.0) + took)
            }
        };
        let (errors, words) = word_errors(&item.reference, &heard);
        let result = ItemResult {
            name: item.name.clone(),
            reference: item.reference.clone(),
            heard,
            errors,
            words,
            wait: found.wait,
            cut_short: found.cut_short,
            recognize,
            to_text,
            quick: found.quick,
            audio: found.utterance.len() as f32 / SAMPLE_RATE as f32,
        };
        progress(&result);
        results.push(result);
    }
    Ok(results)
}

/// Totals over a run.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub items: usize,
    /// Word error rate, 0 to 1 (and above for many inserted words).
    pub word_error_rate: f32,
    /// Share of items understood without a single word wrong.
    pub exact: f32,
    pub median_wait: f32,
    pub median_recognize: f32,
    pub p90_recognize: f32,
    pub median_to_text: f32,
    pub p90_to_text: f32,
    pub cut_short: usize,
    /// Recordings ended early on a whole request.
    pub quick: usize,
}

pub fn summarize(results: &[ItemResult]) -> Summary {
    let errors: usize = results.iter().map(|r| r.errors).sum();
    let words: usize = results.iter().map(|r| r.words).sum();
    let exact = results.iter().filter(|r| r.errors == 0).count();
    let pick = |f: &dyn Fn(&ItemResult) -> f32, q: f32| {
        let mut values: Vec<f32> = results.iter().map(f).collect();
        quantile(&mut values, q)
    };
    Summary {
        items: results.len(),
        word_error_rate: if words == 0 {
            0.0
        } else {
            errors as f32 / words as f32
        },
        exact: if results.is_empty() {
            0.0
        } else {
            exact as f32 / results.len() as f32
        },
        median_wait: pick(&|r| r.wait, 0.5),
        median_recognize: pick(&|r| r.recognize, 0.5),
        p90_recognize: pick(&|r| r.recognize, 0.9),
        median_to_text: pick(&|r| r.to_text, 0.5),
        p90_to_text: pick(&|r| r.to_text, 0.9),
        cut_short: results.iter().filter(|r| r.cut_short).count(),
        quick: results.iter().filter(|r| r.quick).count(),
    }
}

/// How often the words to expect (the bot's name, `voice.words`) were said
/// and how often they were heard right: (heard, said).
pub fn expected_words(results: &[ItemResult], words: &[String]) -> (usize, usize) {
    let count = |text: &[String], word: &[String]| {
        if word.is_empty() {
            0
        } else {
            text.windows(word.len()).filter(|w| *w == word).count()
        }
    };
    let words: Vec<Vec<String>> = words.iter().map(|w| normalize(w)).collect();
    let (mut heard, mut said) = (0, 0);
    for result in results {
        let (reference, text) = (normalize(&result.reference), normalize(&result.heard));
        for word in &words {
            let times = count(&reference, word);
            said += times;
            heard += count(&text, word).min(times);
        }
    }
    (heard, said)
}

fn quantile(values: &mut [f32], q: f32) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f32::total_cmp);
    let at = ((values.len() - 1) as f32 * q).round() as usize;
    values[at]
}

/// Word errors (substituted, missing and extra words) between what was
/// said and what was heard, after [`normalize`], and the number of words
/// said.
pub fn word_errors(reference: &str, heard: &str) -> (usize, usize) {
    let said = normalize(reference);
    let heard = normalize(heard);
    let mut row: Vec<usize> = (0..=heard.len()).collect();
    for (i, word) in said.iter().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for (j, other) in heard.iter().enumerate() {
            let replace = previous + usize::from(word != other);
            previous = row[j + 1];
            row[j + 1] = replace.min(row[j] + 1).min(row[j + 1] + 1);
        }
    }
    (row[heard.len()], said.len())
}

/// Lowercase words without punctuation, with numbers written out, so "6:30"
/// and "six thirty" or "15%" and "fifteen percent" count as the same.
pub fn normalize(text: &str) -> Vec<String> {
    let text = text
        .to_lowercase()
        .replace(['-', '/', '—', '–'], " ")
        .replace('&', " and ")
        .replace('%', " percent ");
    let mut words = Vec::new();
    for raw in text.split_whitespace() {
        let dollars = raw.starts_with('$');
        let token: String = raw
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == ':' || *c == '.')
            .collect();
        let token = token.trim_matches(|c| c == '.' || c == ':');
        if token.is_empty() {
            continue;
        }
        // Whisper also writes half past three as "3.30".
        let time = token.split_once(':').or_else(|| {
            token
                .split_once('.')
                .filter(|(_, minutes)| minutes.len() == 2)
        });
        if let Some((hours, minutes)) = time {
            if let (Ok(h @ 0..=24), Ok(m @ 0..=59)) = (hours.parse::<u32>(), minutes.parse::<u32>())
            {
                words.extend(number_words(h, false));
                if m > 0 {
                    if m < 10 {
                        words.push("oh".to_string());
                    }
                    words.extend(number_words(m, false));
                }
                continue;
            }
        }
        let plain: String = token.chars().filter(|c| c.is_alphanumeric()).collect();
        let digits = plain.trim_end_matches(|c: char| c.is_alphabetic());
        match digits.parse::<u32>() {
            Ok(n)
                if !digits.is_empty()
                    && plain.chars().next().is_some_and(|c| c.is_ascii_digit()) =>
            {
                words.extend(number_words(n, digits.len() == 4));
                let suffix = &plain[digits.len()..];
                if !matches!(suffix, "" | "st" | "nd" | "rd" | "th" | "s") {
                    words.push(suffix.to_string());
                }
                if dollars {
                    words.push("dollars".to_string());
                }
            }
            _ => {
                if plain == "and" && words.last().is_some_and(|w| w == "hundred") {
                    continue;
                }
                if plain == "okay" || plain == "ok" {
                    words.push("okay".to_string());
                    continue;
                }
                words.push(plain);
            }
        }
    }
    words
}

/// A number in words; four-digit numbers between 1100 and 2099 that are
/// not round thousands are read as years ("nineteen eighty six").
fn number_words(n: u32, four_digits: bool) -> Vec<String> {
    const ONES: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 10] = [
        "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    fn below_hundred(n: u32, out: &mut Vec<String>) {
        if n < 20 {
            out.push(ONES[n as usize].to_string());
        } else {
            out.push(TENS[(n / 10) as usize].to_string());
            if !n.is_multiple_of(10) {
                out.push(ONES[(n % 10) as usize].to_string());
            }
        }
    }
    fn below_thousand(n: u32, out: &mut Vec<String>) {
        if n >= 100 {
            out.push(ONES[(n / 100) as usize].to_string());
            out.push("hundred".to_string());
            if !n.is_multiple_of(100) {
                below_hundred(n % 100, out);
            }
        } else {
            below_hundred(n, out);
        }
    }
    let mut out = Vec::new();
    if four_digits && (1100..2100).contains(&n) && !n.is_multiple_of(1000) && n / 100 != 20 {
        below_hundred(n / 100, &mut out);
        match n % 100 {
            0 => out.push("hundred".to_string()),
            m if m < 10 => {
                out.push("oh".to_string());
                below_hundred(m, &mut out);
            }
            m => below_hundred(m, &mut out),
        }
        return out;
    }
    if n >= 1_000_000 {
        return vec![n.to_string()];
    }
    if n >= 1000 {
        below_thousand(n / 1000, &mut out);
        out.push("thousand".to_string());
        if !n.is_multiple_of(1000) {
            below_thousand(n % 1000, &mut out);
        }
    } else {
        below_thousand(n, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_punctuation_do_not_count_as_errors() {
        assert_eq!(
            word_errors("Set a reminder at 6:30.", "set a reminder at six thirty"),
            (0, 6)
        );
        assert_eq!(
            word_errors(
                "What's fifteen percent of eighty four dollars?",
                "What's 15% of $84?"
            ),
            (0, 7)
        );
        assert_eq!(
            word_errors("Who won in 1986?", "who won in nineteen eighty-six"),
            (0, 6)
        );
        assert_eq!(word_errors("Call at 3:30.", "Call at 3.30."), (0, 4));
        assert_eq!(word_errors("for 2 hours", "for two hours"), (0, 3));
        assert_eq!(word_errors("Do-not-disturb", "do not disturb"), (0, 3));
    }

    #[test]
    fn counts_substituted_missing_and_extra_words() {
        assert_eq!(
            word_errors("turn the light on", "turn the lights on"),
            (1, 4)
        );
        assert_eq!(word_errors("turn the light on", "turn light on"), (1, 4));
        assert_eq!(
            word_errors("turn the light on", "turn the light on now"),
            (1, 4)
        );
        assert_eq!(word_errors("hello", ""), (1, 1));
        assert_eq!(word_errors("", ""), (0, 0));
    }

    #[test]
    fn counts_expected_words_heard_right() {
        let result = |reference: &str, heard: &str| ItemResult {
            name: String::new(),
            reference: reference.to_string(),
            heard: heard.to_string(),
            errors: 0,
            words: 0,
            wait: 0.0,
            cut_short: false,
            recognize: 0.0,
            to_text: 0.0,
            quick: false,
            audio: 0.0,
        };
        let results = [
            result("Pixel, stop.", "pixel stop"),
            result(
                "Pixel, open Home Assistant.",
                "Pickle, open Home Assistant.",
            ),
            // Heard but not said does not count.
            result("Yes, go ahead.", "Yes, Pixel, go ahead."),
        ];
        let words = ["Pixel".to_string(), "Home Assistant".to_string()];
        assert_eq!(expected_words(&results, &words), (2, 3));
        assert_eq!(expected_words(&results, &[String::new()]), (0, 0));
    }

    fn level(value: f32, seconds: f32) -> Vec<f32> {
        let n = (seconds * SAMPLE_RATE as f32) as usize;
        (0..n)
            .map(|i| if i % 2 == 0 { value } else { -value })
            .collect()
    }

    fn settings() -> RecorderSettings {
        RecorderSettings {
            speech_level: 0.02,
            silence_seconds: 0.8,
            max_seconds: 12.0,
            wait_seconds: 5.0,
        }
    }

    #[test]
    fn finds_where_speech_ends_from_loudness() {
        let mut samples = level(0.001, 0.5);
        samples.extend(level(0.1, 1.0));
        let end = samples.len();
        samples.extend(level(0.001, 1.0));
        let found = speech_end_by_loudness(&samples);
        assert!(found.abs_diff(end) <= 320, "{found} vs {end}");
    }

    #[test]
    fn the_pause_is_measured_from_the_real_end_of_speech() {
        let mut samples = level(0.001, 0.5);
        samples.extend(level(0.1, 1.0));
        let end = samples.len();
        samples.extend(level(0.001, 2.0));
        let found = endpoint(&samples, end, settings(), false, None, false).unwrap();
        assert!(!found.missed && !found.cut_short);
        assert!((found.wait - 0.8).abs() < 0.05, "{}", found.wait);
        // The pause may also run past the end of the recording.
        let found = endpoint(&samples[..end + 1600], end, settings(), false, None, false).unwrap();
        assert!((found.wait - 0.8).abs() < 0.05, "{}", found.wait);
    }

    #[test]
    fn silence_is_missed_not_cut() {
        let found = endpoint(&level(0.0005, 1.0), 0, settings(), false, None, false).unwrap();
        assert!(found.missed);
    }
}
