//! `alwaysbot hearing-bench`: how fast and how well the bot understands
//! speech, measured on recordings with known words. `record` makes a set
//! with the user's own voice and microphone; `run` measures it.

use std::io::Write;
use std::path::{Path, PathBuf};

use alwaysbot_audio::bench::{self, ItemResult, Summary};
use alwaysbot_audio::whisper::{WhisperOptions, WhisperTranscriber};
use alwaysbot_audio::{RecorderSettings, Transcriber};
use alwaysbot_core::Config;
use anyhow::{bail, Context, Result};

use crate::paths::Paths;

/// What `run` measures with.
pub struct RunOptions {
    pub dir: PathBuf,
    pub models: Vec<PathBuf>,
    pub untuned: bool,
    pub threads: Option<i32>,
    pub prompt: Option<String>,
    pub silence_seconds: Option<f32>,
    pub whole: bool,
    pub set: Vec<String>,
    pub loudness_only: bool,
    pub quick: Option<bool>,
    pub no_ahead: bool,
    pub quick_pause: Option<f32>,
    pub verbose: bool,
}

pub fn run(paths: &Paths, config: &Config, options: RunOptions) -> Result<()> {
    let items = bench::load_dir(&options.dir)
        .with_context(|| format!("could not read the recordings in {}", options.dir.display()))?;
    if items.is_empty() {
        bail!(
            "{} has no recordings (.wav with a .txt of what was said). Make some with \
             `alwaysbot hearing-bench record`.",
            options.dir.display()
        );
    }
    let voice = &config.voice;
    let settings = RecorderSettings {
        speech_level: voice.speech_level,
        silence_seconds: options.silence_seconds.unwrap_or(voice.silence_seconds),
        max_seconds: voice.max_listen_seconds,
        wait_seconds: voice.wait_seconds,
    };
    let models = if options.models.is_empty() {
        vec![paths.stt_model(config)]
    } else {
        options.models.clone()
    };
    let mut whisper = if options.untuned {
        WhisperOptions::untuned()
    } else {
        WhisperOptions::default()
    };
    whisper.threads = options.threads.or(whisper.threads);
    for setting in &options.set {
        let (name, value) = setting
            .split_once('=')
            .with_context(|| format!("{setting}: write it as name=on or name=off"))?;
        whisper
            .set(name.trim(), value.trim())
            .map_err(anyhow::Error::msg)?;
    }
    whisper.prompt = options
        .prompt
        .clone()
        .unwrap_or_else(|| alwaysbot_core::hearing::prompt(config));
    println!(
        "{} recordings in {}; pause before answering {:.2} s; {}",
        items.len(),
        options.dir.display(),
        settings.silence_seconds,
        if options.untuned {
            "untuned Whisper settings"
        } else {
            "tuned Whisper settings"
        }
    );
    println!("Whisper: {whisper:?}");
    if !whisper.prompt.is_empty() {
        println!("Words to expect: \"{}\"", whisper.prompt);
    }
    // Counted in every run, also with other words to expect or none.
    let expected = word_list(&alwaysbot_core::hearing::prompt(config));
    let mut rows = Vec::new();
    for model in &models {
        let loaded = std::time::Instant::now();
        let mut transcriber = load(model, &voice.language, &whisper)
            .with_context(|| format!("could not load {}", model.display()))?;
        let load_seconds = loaded.elapsed().as_secs_f32();
        let name = model_name(model);
        println!("\n{name} (loaded in {load_seconds:.1} s)");
        let results = bench::run(
            &items,
            settings,
            transcriber.as_mut(),
            bench::BenchMode {
                whole: options.whole,
                voice_detector: !options.loudness_only,
                ahead: !options.no_ahead,
                quick_finish: options.quick.unwrap_or(voice.quick_finish),
                quick_pause: options
                    .quick_pause
                    .unwrap_or(alwaysbot_audio::QUICK_PAUSE_SECONDS),
            },
            |result| {
                if options.verbose || result.errors > 0 {
                    print_item(result);
                } else {
                    print!(".");
                    let _ = std::io::stdout().flush();
                }
            },
        )?;
        println!();
        let summary = bench::summarize(&results);
        print_summary(&summary);
        let names = bench::expected_words(&results, &expected);
        if names.1 > 0 {
            println!(
                "  the bot's name and your own words: {} of {} heard right",
                names.0, names.1
            );
        }
        rows.push((name, summary, names));
    }
    if rows.len() > 1 {
        println!("\n{}", table(&rows));
    }
    Ok(())
}

/// A TinyASR model (`.tzf`) or, for anything else, a Whisper one.
fn load(model: &Path, language: &str, whisper: &WhisperOptions) -> Result<Box<dyn Transcriber>> {
    let name = model_name(model);
    if name.ends_with(".tzf.gz") {
        bail!("unpack it first: gunzip {}", model.display());
    }
    if name.ends_with(".tzf") {
        return load_tinyasr(model, language, whisper);
    }
    Ok(Box::new(WhisperTranscriber::load_with(
        model,
        language,
        whisper.clone(),
    )?))
}

#[cfg(feature = "tinyasr")]
fn load_tinyasr(
    model: &Path,
    language: &str,
    whisper: &WhisperOptions,
) -> Result<Box<dyn Transcriber>> {
    Ok(Box::new(
        alwaysbot_audio::tinyasr::TinyAsrTranscriber::load(
            model,
            language,
            whisper.threads,
            word_list(&whisper.prompt),
        )?,
    ))
}

#[cfg(not(feature = "tinyasr"))]
fn load_tinyasr(_: &Path, _: &str, _: &WhisperOptions) -> Result<Box<dyn Transcriber>> {
    bail!("this is a TinyASR model, and this alwaysbot was built without `--features tinyasr`")
}

/// The words in a prompt such as "Pixel, Hyprland."
fn word_list(prompt: &str) -> Vec<String> {
    prompt
        .trim()
        .trim_end_matches('.')
        .split(',')
        .map(|word| word.trim().to_string())
        .filter(|word| !word.is_empty())
        .collect()
}

fn model_name(model: &Path) -> String {
    model
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| model.display().to_string())
}

fn print_item(result: &ItemResult) {
    let mark = if result.errors == 0 { "ok " } else { "ERR" };
    println!(
        "  {mark} {:<24} {:>5.0} ms  wait {:>4.2} s  text {:>4.2} s{}{}  heard \"{}\"{}",
        result.name,
        result.recognize * 1000.0,
        result.wait,
        result.to_text,
        if result.quick { " QUICK" } else { "" },
        if result.cut_short { " CUT SHORT" } else { "" },
        result.heard,
        if result.errors > 0 {
            format!("  (said \"{}\")", result.reference)
        } else {
            String::new()
        }
    );
}

fn print_summary(summary: &Summary) {
    println!(
        "  words wrong {:.1}%, recordings fully right {:.0}%, cut short {}, finished quickly {}",
        summary.word_error_rate * 100.0,
        summary.exact * 100.0,
        summary.cut_short,
        summary.quick
    );
    println!(
        "  end of speech noticed after {:.2} s (median); recognition {:.0} ms median, {:.0} ms slowest tenth",
        summary.median_wait,
        summary.median_recognize * 1000.0,
        summary.p90_recognize * 1000.0
    );
    println!(
        "  from your last word to the text: {:.2} s median, {:.2} s slowest tenth",
        summary.median_to_text, summary.p90_to_text
    );
}

fn table(rows: &[(String, Summary, (usize, usize))]) -> String {
    let mut out = format!(
        "{:<32} {:>7} {:>6} {:>5} {:>7} {:>9} {:>9} {:>9}\n",
        "model", "wrong%", "right%", "cut", "names", "recog ms", "p90 ms", "to text"
    );
    for (name, s, (heard, said)) in rows {
        out.push_str(&format!(
            "{:<32} {:>7.1} {:>6.0} {:>5} {:>7} {:>9.0} {:>9.0} {:>8.2}s\n",
            name,
            s.word_error_rate * 100.0,
            s.exact * 100.0,
            s.cut_short,
            format!("{heard}/{said}"),
            s.median_recognize * 1000.0,
            s.p90_recognize * 1000.0,
            s.median_to_text
        ));
    }
    out
}

/// Sentences to read: requests of the kind the bot gets, some short, some
/// long, with names, numbers and a few hard words. `{name}` is the bot's.
const SENTENCES: &[&str] = &[
    "{name}, what's the weather like tomorrow?",
    "Set a reminder to call the dentist at 3:30.",
    "How many tablespoons are in a quarter cup?",
    "What time is it in Tokyo right now?",
    "Turn on do not disturb for the next two hours.",
    "Yes, go ahead.",
    "No, cancel that.",
    "{name}, stop.",
    "Remind me to water the tomatoes when I get home.",
    "Who won the World Series in 1986?",
    "Add milk, eggs and sourdough bread to my shopping list.",
    "Why does my second monitor keep flickering after the update?",
    "Translate good morning, how are you into Spanish.",
    "What's fifteen percent of eighty four dollars?",
    "Tell me a short joke about programmers.",
    "Summarize what we talked about yesterday.",
    "How far is it from Seattle to Vancouver by car?",
    "What is the capital of Australia?",
    "Schedule lunch with Priya next Thursday at noon.",
    "How do I convert Celsius to Fahrenheit?",
    "Can you explain what a hash table is, in one sentence?",
    "What's a good name for a gray cat with green eyes?",
    "Play something quiet while I work on the report.",
    "Is it going to rain this weekend?",
    "What was the last thing I asked you to remember?",
    "Read me my reminders for today.",
    "How long should I boil an egg for a soft yolk?",
    "Thanks, that's all for now.",
];

/// Records `count` sentences read aloud into `dir`: `NN.wav` and `NN.txt`.
pub fn record(paths: &Paths, config: &Config, dir: &Path, count: usize) -> Result<()> {
    use alwaysbot_audio::devices::Microphone;
    use alwaysbot_audio::{Recorder, RecorderStatus};
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use std::time::Duration;

    let _ = paths;
    std::fs::create_dir_all(dir).with_context(|| format!("could not make {}", dir.display()))?;
    let name = if config.bot.name.trim().is_empty() {
        "Pixel"
    } else {
        config.bot.name.trim()
    };
    let mut sentences: Vec<String> = SENTENCES
        .iter()
        .map(|s| s.replace("{name}", name))
        .collect();
    // The user's own words, each in a sentence, come first.
    let own: Vec<String> = config
        .voice
        .words
        .iter()
        .take(6)
        .map(|word| format!("Tell me something about {}.", word.trim()))
        .collect();
    sentences.splice(0..0, own);
    let first = next_free(dir);
    println!(
        "Read each sentence the way you would say it to the bot, from where you usually sit.\n\
         Press Enter, say it, then stay quiet until it says \"got it\". Type s and Enter to skip,\n\
         q and Enter to stop. Recordings go to {}.\n\
         If AlwaysBot's face is running it may hold the microphone; quit it first.",
        dir.display()
    );
    let stdin = std::io::stdin();
    let mut done = 0;
    for (i, sentence) in sentences
        .iter()
        .cycle()
        .skip(first % sentences.len())
        .enumerate()
    {
        if done >= count {
            break;
        }
        println!("\n[{}/{}]  \"{sentence}\"", done + 1, count);
        print!("  Enter to record > ");
        std::io::stdout().flush()?;
        let mut line = String::new();
        stdin.read_line(&mut line)?;
        match line.trim() {
            "q" => break,
            "s" => continue,
            _ => {}
        }
        let (tx, rx) = channel();
        let microphone = Microphone::open(config.voice.input_device.as_deref(), tx, None)
            .context("could not open the microphone")?;
        let mut recorder = Recorder::new(RecorderSettings {
            speech_level: config.voice.speech_level,
            // Generous, so the whole sentence and some room sound after it
            // are kept; the bench judges the pause itself.
            silence_seconds: 1.5,
            max_seconds: 20.0,
            wait_seconds: 8.0,
        });
        println!("  listening...");
        let samples = loop {
            let frame = match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(frame) => frame,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    bail!("the microphone stopped sending sound")
                }
            };
            match recorder.push(&frame) {
                RecorderStatus::Recording => {}
                RecorderStatus::Done(samples) => break Some(samples),
                RecorderStatus::Silence => break None,
            }
        };
        drop(microphone);
        let Some(samples) = samples else {
            println!("  Nothing heard; try again a little louder or closer.");
            continue;
        };
        let stem = dir.join(format!("{:03}", first + i));
        let file = std::fs::File::create(stem.with_extension("wav"))?;
        alwaysbot_audio::wav::write(file, &samples, alwaysbot_audio::SAMPLE_RATE)?;
        std::fs::write(stem.with_extension("txt"), format!("{sentence}\n"))?;
        println!("  got it ({:.1} s)", samples.len() as f32 / 16_000.0);
        done += 1;
    }
    println!(
        "\n{done} recordings saved. Measure with: alwaysbot hearing-bench run {}",
        dir.display()
    );
    Ok(())
}

/// The first number not used by a recording in `dir`.
fn next_free(dir: &Path) -> usize {
    (0..)
        .find(|n| !dir.join(format!("{n:03}.wav")).exists())
        .unwrap_or(0)
}
