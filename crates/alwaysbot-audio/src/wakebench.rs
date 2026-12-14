//! `alwaysbot wake bench`: the wake word measured on recordings, the way
//! AlwaysBot used rustpotter 3.0.2 ("classic") against rustpotter-ng as it
//! uses it now, on the same audio.
//!
//! A test set is a folder with:
//!
//! * `wake/*.wav`: takes of the wake phrase, to teach it from;
//! * `positives/*.wav`: the wake phrase said in the room, alone or followed
//!   by a request (its words, if any, in a `.txt` beside it);
//! * `negatives/*.wav`: room sound with no wake phrase in it: quiet, people
//!   talking, a television. Files whose name starts with `quiet` count as
//!   a quiet room for the CPU figures;
//! * `phrase.txt` (optional): the wake phrase on the first line and the
//!   bot's name on the second, when they differ from the configuration.
//!
//! All audio is mono 16-bit WAV at 16 kHz.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use alwaysbot_core::config::VoiceConfig;
use alwaysbot_core::state::Effect;

use crate::wake::{self, RustpotterWake, WakeMode};
use crate::{AudioError, CoreOutput, Transcriber, VoiceCore, WakeDetector, WakeHeard, SAMPLE_RATE};

/// How long the chime kept the start of a recording out before
/// rustpotter-ng, as the desktop face did.
const OLD_CHIME_GUARD_SECONDS: f32 = 0.35;

pub struct Positive {
    pub name: String,
    pub audio: Vec<f32>,
    /// The request said after the wake phrase, if any.
    pub request: Option<String>,
}

pub struct Negative {
    pub name: String,
    pub audio: Vec<f32>,
    pub quiet: bool,
}

pub struct BenchSet {
    pub takes: Vec<Vec<f32>>,
    pub positives: Vec<Positive>,
    pub negatives: Vec<Negative>,
    /// From `phrase.txt`, when there is one.
    pub phrase: Option<(String, String)>,
}

fn read_wav(path: &Path) -> Result<Vec<f32>, AudioError> {
    let file = std::fs::File::open(path)?;
    let (samples, rate) = crate::wav::read(std::io::BufReader::new(file))?;
    if rate != SAMPLE_RATE {
        return Err(AudioError::Missing(format!(
            "{} is {rate} Hz; the bench needs 16 kHz recordings",
            path.display()
        )));
    }
    Ok(samples)
}

fn wavs(dir: &Path) -> Result<Vec<PathBuf>, AudioError> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "wav"))
        .collect();
    found.sort();
    Ok(found)
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Reads a test set (see the module documentation).
pub fn load_set(dir: &Path) -> Result<BenchSet, AudioError> {
    let takes = wavs(&dir.join("wake"))?
        .iter()
        .map(|p| read_wav(p))
        .collect::<Result<Vec<_>, _>>()?;
    let mut positives = Vec::new();
    for path in wavs(&dir.join("positives"))? {
        let request = std::fs::read_to_string(path.with_extension("txt"))
            .ok()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        positives.push(Positive {
            name: stem(&path),
            audio: read_wav(&path)?,
            request,
        });
    }
    let mut negatives = Vec::new();
    for path in wavs(&dir.join("negatives"))? {
        let name = stem(&path);
        negatives.push(Negative {
            quiet: name.starts_with("quiet"),
            audio: read_wav(&path)?,
            name,
        });
    }
    let phrase = std::fs::read_to_string(dir.join("phrase.txt"))
        .ok()
        .and_then(|text| {
            let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
            Some((lines.next()?.to_string(), lines.next()?.to_string()))
        });
    Ok(BenchSet {
        takes,
        positives,
        negatives,
        phrase,
    })
}

/// One side of the comparison.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Side {
    /// rustpotter as AlwaysBot used it: three takes, a fixed threshold,
    /// compared on every frame, no check, the chime cutting the start.
    Classic,
    /// rustpotter-ng as AlwaysBot uses it now: five takes, the threshold
    /// picked from them, the voice gate, the speech recognition check, and
    /// the words after the wake phrase kept.
    Ng,
}

impl Side {
    pub fn label(self) -> &'static str {
        match self {
            Side::Classic => "rustpotter (as before)",
            Side::Ng => "rustpotter-ng",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SideResult {
    pub threshold: f32,
    pub takes: usize,
    /// Positives where the bot woke (after the check, if any).
    pub woke: usize,
    pub positives: usize,
    /// Wakes in the negatives, before and after the check.
    pub detector_wakes: usize,
    pub false_wakes: usize,
    pub negative_seconds: f32,
    /// Time spent in the wake word detector, per kind of room.
    pub quiet_cpu: Duration,
    pub quiet_seconds: f32,
    pub talk_cpu: Duration,
    pub talk_seconds: f32,
    /// Share of frames compared with the wake word.
    pub compared: f32,
    /// Speech recognition time spent on checks.
    pub check_time: Duration,
    pub checks: usize,
    /// Requests whose first word made it into what was recognized.
    pub first_word_kept: usize,
    pub requests: usize,
    /// What was recognized for each request, for `--verbose`.
    pub heard: Vec<(String, String, String)>,
    /// The false wakes, for `--verbose`: file, second, what the check heard.
    pub false_wake_log: Vec<(String, f32, String)>,
    /// Each positive, for `--verbose`: file, its wakes (second, what the
    /// check heard, woke) and the request's length in seconds.
    pub positive_log: Vec<(String, Vec<WakeEvent>, f32)>,
}

/// A wake during a recording: the second it came, what the check heard and
/// whether the bot woke.
pub type WakeEvent = (f32, String, bool);

impl SideResult {
    pub fn false_wakes_per_hour(&self) -> f32 {
        per_hour(self.false_wakes, self.negative_seconds)
    }

    pub fn detector_wakes_per_hour(&self) -> f32 {
        per_hour(self.detector_wakes, self.negative_seconds)
    }
}

fn per_hour(count: usize, seconds: f32) -> f32 {
    if seconds <= 0.0 {
        0.0
    } else {
        count as f32 * 3600.0 / seconds
    }
}

/// Share of one processor core, in percent.
pub fn core_percent(cpu: Duration, audio_seconds: f32) -> f32 {
    if audio_seconds <= 0.0 {
        0.0
    } else {
        cpu.as_secs_f32() / audio_seconds * 100.0
    }
}

/// Hides what the detector heard, so the core wakes the old way: no audio
/// from after the wake word.
struct Forgetful(RustpotterWake);

impl WakeDetector for Forgetful {
    fn process(&mut self, samples: &[f32]) -> bool {
        self.0.process(samples)
    }
}

/// Times the detector it wraps.
struct Timed<W> {
    inner: W,
    spent: std::sync::Arc<std::sync::Mutex<Duration>>,
}

impl<W: WakeDetector> WakeDetector for Timed<W> {
    fn process(&mut self, samples: &[f32]) -> bool {
        let start = Instant::now();
        let heard = self.inner.process(samples);
        *self.spent.lock().unwrap_or_else(|e| e.into_inner()) += start.elapsed();
        heard
    }

    fn take_heard(&mut self) -> Option<WakeHeard> {
        self.inner.take_heard()
    }
}

/// What a run needs besides the set.
pub struct BenchContext<'a> {
    pub dir: &'a Path,
    pub phrase: String,
    pub name: String,
    /// Speech recognition, for the check and for the requests.
    pub transcriber: &'a mut dyn Transcriber,
    pub voice: VoiceConfig,
    pub classic_threshold: f32,
}

const FRAME: usize = 1600;

/// Runs one side over the whole set.
pub fn run_side(
    set: &BenchSet,
    side: Side,
    context: &mut BenchContext,
) -> Result<SideResult, AudioError> {
    let (takes, mode, check) = match side {
        Side::Classic => (3.min(set.takes.len()), WakeMode::Classic, false),
        Side::Ng => (set.takes.len(), WakeMode::Gated, true),
    };
    let model = context.dir.join(format!("wake-{}.rpw", side_file(side)));
    let calibration = wake::train_with(
        &context.phrase,
        &set.takes[..takes],
        &model,
        side == Side::Ng,
    )?;
    let threshold = match side {
        Side::Classic => context.classic_threshold,
        Side::Ng => calibration.threshold,
    };
    let mut result = SideResult {
        threshold,
        takes,
        positives: set.positives.len(),
        ..SideResult::default()
    };

    let spent = std::sync::Arc::new(std::sync::Mutex::new(Duration::ZERO));
    let make_core = |voice: &VoiceConfig| -> Result<VoiceCore, AudioError> {
        let detector = RustpotterWake::load_with(&model, threshold, mode)?;
        let wake: Box<dyn WakeDetector> = match side {
            Side::Classic => Box::new(Timed {
                inner: Forgetful(detector),
                spent: spent.clone(),
            }),
            Side::Ng => Box::new(Timed {
                inner: detector,
                spent: spent.clone(),
            }),
        };
        let mut core = VoiceCore::new(wake, voice.clone(), false);
        core.set_voice_detector(true);
        core.set_wake_check(check);
        Ok(core)
    };

    // Negatives: every wake is a false one.
    for negative in &set.negatives {
        *spent.lock().unwrap_or_else(|e| e.into_inner()) = Duration::ZERO;
        let seconds = negative.audio.len() as f32 / SAMPLE_RATE as f32;
        let wakes = run_stream(
            make_core(&context.voice)?,
            &negative.audio,
            side,
            context,
            &mut result,
        );
        let cpu = *spent.lock().unwrap_or_else(|e| e.into_inner());
        if negative.quiet {
            result.quiet_cpu += cpu;
            result.quiet_seconds += seconds;
        } else {
            result.talk_cpu += cpu;
            result.talk_seconds += seconds;
        }
        result.negative_seconds += seconds;
        for (at, text, woke) in wakes.events {
            result.detector_wakes += 1;
            if woke {
                result.false_wakes += 1;
            }
            result.false_wake_log.push((
                negative.name.clone(),
                at,
                format!("{text:?} woke: {woke}"),
            ));
        }
    }

    // Positives: did it wake, and did the request keep its first word?
    for positive in &set.positives {
        let mut audio = positive.audio.clone();
        audio.extend(std::iter::repeat_n(0.0, SAMPLE_RATE as usize * 2));
        let run = run_stream(
            make_core(&context.voice)?,
            &audio,
            side,
            context,
            &mut result,
        );
        if run.events.iter().any(|(_, _, woke)| *woke) {
            result.woke += 1;
        }
        result.positive_log.push((
            positive.name.clone(),
            run.events.clone(),
            run.utterance
                .as_ref()
                .map_or(0.0, |u| u.len() as f32 / SAMPLE_RATE as f32),
        ));
        if let Some(request) = &positive.request {
            result.requests += 1;
            let heard = run
                .utterance
                .as_deref()
                .map_or(Ok(String::new()), |u| context.transcriber.transcribe(u))?;
            if first_word_kept(request, &heard) {
                result.first_word_kept += 1;
            }
            result
                .heard
                .push((positive.name.clone(), request.clone(), heard));
        }
    }
    result.compared = compared_share(&model, threshold, mode, set)?;
    let _ = std::fs::remove_file(&model);
    Ok(result)
}

fn side_file(side: Side) -> &'static str {
    match side {
        Side::Classic => "classic",
        Side::Ng => "ng",
    }
}

/// The share of frames compared, over the negatives.
fn compared_share(
    model: &Path,
    threshold: f32,
    mode: WakeMode,
    set: &BenchSet,
) -> Result<f32, AudioError> {
    let mut detector = RustpotterWake::load_with(model, threshold, mode)?;
    for negative in &set.negatives {
        for chunk in negative.audio.chunks(FRAME) {
            detector.process(chunk);
        }
    }
    Ok(detector.compared_share())
}

struct StreamRun {
    /// Each wake: second, what the check heard, whether the bot woke.
    events: Vec<WakeEvent>,
    /// The first request recorded after a wake.
    utterance: Option<Vec<f32>>,
}

/// Feeds a stream through the voice core as the desktop face does,
/// answering wake word checks with speech recognition. After a wake the
/// recording runs to its end, then the bot goes back to listening.
fn run_stream(
    mut core: VoiceCore,
    audio: &[f32],
    side: Side,
    context: &mut BenchContext,
    result: &mut SideResult,
) -> StreamRun {
    let mut run = StreamRun {
        events: Vec::new(),
        utterance: None,
    };
    let mut guard = 0usize;
    let mut fed = 0usize;
    let mut chunks = audio.chunks(FRAME);
    let mut queue: std::collections::VecDeque<CoreOutput> = Default::default();
    loop {
        if queue.is_empty() {
            let Some(chunk) = chunks.next() else { break };
            fed += chunk.len();
            if guard > 0 {
                guard = guard.saturating_sub(chunk.len());
                continue;
            }
            queue.extend(core.feed(chunk));
            continue;
        }
        let Some(output) = queue.pop_front() else {
            continue;
        };
        let at = fed as f32 / SAMPLE_RATE as f32;
        match output {
            CoreOutput::CheckWake(word, id) => {
                let start = Instant::now();
                let text = context
                    .transcriber
                    .transcribe(&crate::wakecheck::prepare(&word))
                    .unwrap_or_default();
                result.check_time += start.elapsed();
                result.checks += 1;
                let heard =
                    crate::wakecheck::hears_wake_word(&text, &context.phrase, &context.name);
                run.events.push((at, text, heard));
                queue.extend(core.wake_checked(id, heard));
            }
            CoreOutput::Effect(Effect::Chime) => {
                if side == Side::Classic {
                    run.events.push((at, String::new(), true));
                    guard = (OLD_CHIME_GUARD_SECONDS * SAMPLE_RATE as f32) as usize;
                } else if !core.speech_started()
                    && context.voice.echo_cancel
                    && crate::echo::echo_canceller().is_none()
                {
                    // As the app does: only where the microphone may hear
                    // the chime, with no echo canceller to take it out.
                    guard = (crate::link::CHIME_GUARD_SECONDS * SAMPLE_RATE as f32) as usize;
                }
            }
            CoreOutput::Utterance(samples) => {
                if run.utterance.is_none() {
                    run.utterance = Some(samples);
                }
                // Back to listening for the wake word, as after an answer.
                core.event(alwaysbot_core::state::Event::Cancel);
            }
            CoreOutput::Effect(Effect::StopCapture) => {
                if core.machine().state() != alwaysbot_core::state::State::Idle {
                    core.event(alwaysbot_core::state::Event::Cancel);
                }
            }
            CoreOutput::Effect(_) | CoreOutput::Paused(..) => {}
        }
    }
    run
}

/// Whether the request's first word is among the first words recognized
/// (after the wake phrase, if the recording caught its tail).
pub fn first_word_kept(request: &str, heard: &str) -> bool {
    let words = |t: &str| -> Vec<String> {
        t.to_lowercase()
            .split(|c: char| !c.is_alphanumeric() && c != '\'')
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect()
    };
    let Some(first) = words(request).into_iter().next() else {
        return true;
    };
    words(heard).iter().take(4).any(|w| *w == first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_word_counts_when_it_starts_what_was_heard() {
        assert!(first_word_kept("What is two plus two?", "What is 2 + 2?"));
        assert!(first_word_kept(
            "What is two plus two?",
            "Nova, what is 2 + 2?"
        ));
        assert!(!first_word_kept("What is two plus two?", "is 2 + 2?"));
        assert!(!first_word_kept("what time is it", ""));
    }

    #[test]
    fn rates_are_per_hour() {
        assert_eq!(per_hour(2, 1800.0), 4.0);
        assert_eq!(per_hour(1, 0.0), 0.0);
        assert!((core_percent(Duration::from_secs(1), 100.0) - 1.0).abs() < 1e-6);
    }
}
