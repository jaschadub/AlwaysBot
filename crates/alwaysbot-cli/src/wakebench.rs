//! `alwaysbot wake bench`: the wake word as AlwaysBot used rustpotter 3.0.2
//! against rustpotter-ng as it uses it now, on the same recordings.
//! `alwaysbot wake record` makes a set with the user's own voice, room and
//! microphone.

use std::fmt::Write as _;
use std::io::Write;
use std::path::Path;

use alwaysbot_audio::wakebench::{self, core_percent, BenchContext, Side, SideResult};
use alwaysbot_audio::whisper::{WhisperOptions, WhisperTranscriber};
use alwaysbot_core::Config;
use anyhow::{bail, Context, Result};

use crate::paths::Paths;

pub fn run(
    paths: &Paths,
    config: &Config,
    dir: &Path,
    report: Option<&Path>,
    verbose: bool,
) -> Result<()> {
    let set = wakebench::load_set(dir)
        .with_context(|| format!("could not read the test set in {}", dir.display()))?;
    if set.takes.len() < 5 || set.positives.is_empty() || set.negatives.is_empty() {
        bail!(
            "{} needs at least 5 takes in wake/, and recordings in positives/ and negatives/. \
             Make them with `alwaysbot wake record {}`.",
            dir.display(),
            dir.display()
        );
    }
    let (phrase, name) = set
        .phrase
        .clone()
        .unwrap_or_else(|| (config.bot.wake_phrase(), config.bot.name.clone()));
    let model = paths.stt_model(config);
    let options = WhisperOptions {
        prompt: name.clone(),
        ..WhisperOptions::default()
    };
    let mut transcriber = WhisperTranscriber::load_with(&model, &config.voice.language, options)
        .with_context(|| {
            format!(
                "speech recognition could not start with {}",
                model.display()
            )
        })?;
    let negative_minutes = set
        .negatives
        .iter()
        .map(|n| n.audio.len() as f32 / 16_000.0 / 60.0)
        .sum::<f32>();
    println!(
        "Wake phrase \"{phrase}\": {} takes, {} positives, {:.1} minutes without it. Speech \
         recognition: {}.",
        set.takes.len(),
        set.positives.len(),
        negative_minutes,
        model.file_name().unwrap_or_default().to_string_lossy()
    );
    let scratch = std::env::temp_dir().join(format!("alwaysbot-wake-bench-{}", std::process::id()));
    std::fs::create_dir_all(&scratch)?;
    let mut results = Vec::new();
    for side in [Side::Classic, Side::Ng] {
        println!("Running {}...", side.label());
        let mut context = BenchContext {
            dir: &scratch,
            phrase: phrase.clone(),
            name: name.clone(),
            transcriber: &mut transcriber,
            voice: config.voice.clone(),
            classic_threshold: 0.5,
        };
        results.push((side, wakebench::run_side(&set, side, &mut context)?));
    }
    let _ = std::fs::remove_dir_all(&scratch);
    let text = table(
        &results,
        &phrase,
        &model,
        negative_minutes,
        set.positives.len(),
    );
    println!("\n{text}");
    if verbose {
        for (side, result) in &results {
            println!("\n{}: false wakes", side.label());
            for (file, at, heard) in &result.false_wake_log {
                println!("  {file} at {at:.1} s, check heard {heard:?}");
            }
            println!("{}: recordings with the wake phrase", side.label());
            for (file, wakes, request) in &result.positive_log {
                println!("  {file}: wakes {wakes:?}, request {request:.1} s");
            }
            println!("{}: requests", side.label());
            for (file, request, heard) in &result.heard {
                println!("  {file}: said {request:?}, heard {heard:?}");
            }
        }
    }
    if let Some(report) = report {
        std::fs::write(report, &text)
            .with_context(|| format!("could not write {}", report.display()))?;
        println!("Saved to {}", report.display());
    }
    Ok(())
}

/// The comparison as a Markdown table.
fn table(
    results: &[(Side, SideResult)],
    phrase: &str,
    model: &Path,
    negative_minutes: f32,
    positives: usize,
) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Wake phrase \"{phrase}\", {positives} recordings with it, {negative_minutes:.0} \
         minutes without it.\n"
    );
    let _ = write!(out, "| |");
    for (side, _) in results {
        let _ = write!(out, " {} |", side.label());
    }
    let _ = write!(out, "\n|---|");
    for _ in results {
        let _ = write!(out, "---|");
    }
    out.push('\n');
    let mut row = |label: &str, value: &dyn Fn(&SideResult) -> String| {
        let _ = write!(out, "| {label} |");
        for (_, result) in results {
            let _ = write!(out, " {} |", value(result));
        }
        out.push('\n');
    };
    row("Takes taught", &|r| r.takes.to_string());
    row("Threshold", &|r| format!("{:.2}", r.threshold));
    row("Woke when called", &|r| {
        format!(
            "{} of {} ({:.0}%)",
            r.woke,
            r.positives,
            pct(r.woke, r.positives)
        )
    });
    row("False wakes per hour", &|r| {
        format!("{:.1}", r.false_wakes_per_hour())
    });
    row("Detector wakes per hour, before the check", &|r| {
        format!("{:.1}", r.detector_wakes_per_hour())
    });
    row("First word of the request kept", &|r| {
        format!(
            "{} of {} ({:.0}%)",
            r.first_word_kept,
            r.requests,
            pct(r.first_word_kept, r.requests)
        )
    });
    row("Detector CPU, quiet room (% of one core)", &|r| {
        format!("{:.2}", core_percent(r.quiet_cpu, r.quiet_seconds))
    });
    row("Detector CPU, people talking (% of one core)", &|r| {
        format!("{:.2}", core_percent(r.talk_cpu, r.talk_seconds))
    });
    row("Audio compared with the wake word", &|r| {
        format!("{:.0}%", r.compared * 100.0)
    });
    row("Checks with speech recognition", &|r| {
        if r.checks == 0 {
            "none".to_string()
        } else {
            format!(
                "{}, {:.2} s each",
                r.checks,
                r.check_time.as_secs_f32() / r.checks as f32
            )
        }
    });
    let _ = writeln!(
        out,
        "\nSpeech recognition (the check and the requests): {}. CPU is the wake word \
         detector's own time on this machine; the voice detector that gates rustpotter-ng is \
         included.",
        model.file_name().unwrap_or_default().to_string_lossy()
    );
    out
}

fn pct(part: usize, whole: usize) -> f32 {
    if whole == 0 {
        0.0
    } else {
        part as f32 * 100.0 / whole as f32
    }
}

/// Records a test set with the user's voice, room and microphone.
pub fn record(config: &Config, dir: &Path, minutes: f32) -> Result<()> {
    use alwaysbot_audio::devices::Microphone;
    use alwaysbot_audio::{Recorder, RecorderSettings, RecorderStatus};
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use std::time::Duration;

    let phrase = config.bot.wake_phrase();
    for sub in ["wake", "positives", "negatives"] {
        std::fs::create_dir_all(dir.join(sub))?;
    }
    std::fs::write(
        dir.join("phrase.txt"),
        format!("{phrase}\n{}\n", config.bot.name),
    )?;
    println!(
        "This records a wake word test set in {}.\n\
         Sit where you usually sit. Quit AlwaysBot's face first, so the microphone is free.\n\
         Press Enter before each recording; q and Enter stops.",
        dir.display()
    );
    let stdin = std::io::stdin();
    let ask = |prompt: &str| -> Result<bool> {
        print!("{prompt} > ");
        std::io::stdout().flush()?;
        let mut line = String::new();
        stdin.read_line(&mut line)?;
        Ok(line.trim() != "q")
    };
    let take = |seconds_max: f32| -> Result<Option<Vec<f32>>> {
        let (tx, rx) = channel();
        let microphone = Microphone::open(config.voice.input_device.as_deref(), tx, None)
            .context("could not open the microphone")?;
        let mut recorder = Recorder::new(RecorderSettings {
            speech_level: config.voice.speech_level,
            silence_seconds: 1.2,
            max_seconds: seconds_max,
            wait_seconds: 8.0,
        });
        let samples = loop {
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(frame) => match recorder.push(&frame) {
                    RecorderStatus::Recording => {}
                    RecorderStatus::Done(samples) => break Some(samples),
                    RecorderStatus::Silence => break None,
                },
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => bail!("the microphone stopped"),
            }
        };
        drop(microphone);
        Ok(samples)
    };
    let save = |path: std::path::PathBuf, samples: &[f32]| -> Result<()> {
        let file = std::fs::File::create(&path)?;
        alwaysbot_audio::wav::write(file, samples, alwaysbot_audio::SAMPLE_RATE)?;
        Ok(())
    };

    println!("\n1. Say \"{phrase}\" five times, the way you would to wake the bot.");
    let mut n = 0;
    while n < 5 {
        if !ask(&format!("  take {} of 5", n + 1))? {
            return Ok(());
        }
        match take(4.0)? {
            Some(samples) => {
                save(
                    dir.join("wake").join(format!("take{}.wav", n + 1)),
                    &samples,
                )?;
                n += 1;
            }
            None => println!("  Nothing heard; try again."),
        }
    }
    let requests = [
        "What is two plus two?",
        "What time is it?",
        "What's the weather tomorrow?",
        "Set a timer for ten minutes.",
        "Who wrote Hamlet?",
    ];
    println!(
        "\n2. Now wake it twenty times: half with the phrase alone, half followed straight away \
         by the question shown, without a pause, as you would talk to it."
    );
    for i in 0..20 {
        let request = (i % 2 == 1).then(|| requests[(i / 2) % requests.len()]);
        let line = match request {
            Some(request) => format!("  {}/20: \"{phrase}, {request}\"", i + 1),
            None => format!("  {}/20: \"{phrase}\"", i + 1),
        };
        if !ask(&line)? {
            break;
        }
        let Some(samples) = take(12.0)? else {
            println!("  Nothing heard; skipped.");
            continue;
        };
        let path = dir.join("positives").join(format!("you{:02}.wav", i + 1));
        save(path.clone(), &samples)?;
        if let Some(request) = request {
            std::fs::write(path.with_extension("txt"), format!("{request}\n"))?;
        }
    }
    println!(
        "\n3. Last, {minutes:.0} minutes of your room without the wake phrase: play a podcast \
         or the television, talk with someone, type, or just leave it quiet. Do not say \
         \"{phrase}\"."
    );
    if ask("  Enter to start")? {
        let (tx, rx) = channel();
        let microphone = Microphone::open(config.voice.input_device.as_deref(), tx, None)
            .context("could not open the microphone")?;
        let wanted = (minutes * 60.0 * 16_000.0) as usize;
        let mut room: Vec<f32> = Vec::with_capacity(wanted);
        while room.len() < wanted {
            match rx.recv_timeout(Duration::from_secs(2)) {
                Ok(frame) => room.extend(frame),
                Err(_) => bail!("the microphone stopped"),
            }
            if room.len() % (16_000 * 60) < 1600 {
                println!(
                    "  {:.0} of {minutes:.0} minutes",
                    room.len() as f32 / 960_000.0
                );
            }
        }
        drop(microphone);
        save(dir.join("negatives").join("room.wav"), &room)?;
    }
    println!(
        "\nDone. Compare the two with:\n  alwaysbot wake bench {}",
        dir.display()
    );
    Ok(())
}
