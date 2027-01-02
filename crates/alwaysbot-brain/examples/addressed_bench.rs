//! Runs lines heard without the wake word through the check that decides
//! whether they were said to the bot, and counts what it gets right.
//!
//! ```sh
//! cargo run --release -p alwaysbot-brain --example addressed_bench -- \
//!     crates/alwaysbot-brain/examples/addressed/test.jsonl [model] [base url]
//! ```
//!
//! With `--features laya`, a folder in place of the model's name runs the
//! tuned Laya model in it (docs/voice.md).
//!
//! Each line of the file is `{"reply": "..." or null, "heard": "...",
//! "for_bot": true or false}`. Without a model only the rules decide.

use alwaysbot_brain::addressed::{check, Checker};
use alwaysbot_core::config::Config;

#[derive(serde::Deserialize)]
struct Line {
    reply: Option<String>,
    heard: String,
    for_bot: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let file = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("give a .jsonl file"))?;
    let mut config = Config::default();
    let model = args.next().unwrap_or_default();
    if std::path::Path::new(&model).is_dir() {
        config.voice.overheard_model = model;
        config.brain.direct.model = String::new();
    } else {
        config.brain.direct.model = model;
    }
    if let Some(url) = args.next() {
        config.brain.direct.base_url = url;
    }
    let checker = Checker::for_setup(&config, std::path::Path::new(""));
    if let Some(checker) = &checker {
        checker.warm().await.map_err(anyhow::Error::msg)?;
    }
    let (mut lines, mut right, mut missed, mut wrongly) = (0, 0, 0, 0);
    let mut times = Vec::new();
    for line in std::fs::read_to_string(file)?.lines() {
        let line: Line = serde_json::from_str(line)?;
        let found = check(checker.as_ref(), "Nova", line.reply.as_deref(), &line.heard).await;
        let by = if found.by_model { "model" } else { "rules" };
        if found.by_model {
            times.push(found.seconds);
        }
        lines += 1;
        match (line.for_bot, found.verdict.for_me()) {
            (true, false) => {
                missed += 1;
                println!("missed ({by}): {}", line.heard);
            }
            (false, true) => {
                wrongly += 1;
                println!("answered anyway ({by}): {}", line.heard);
            }
            _ => right += 1,
        }
    }
    println!("{right} of {lines} right, {missed} missed, {wrongly} answered though not for it");
    times.sort_by(f32::total_cmp);
    if let Some(median) = times.get(times.len() / 2) {
        println!(
            "{} checked by the model, {median:.2} s each (median)",
            times.len()
        );
    }
    Ok(())
}
