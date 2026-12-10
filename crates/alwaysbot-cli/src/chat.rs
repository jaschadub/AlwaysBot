//! Text chat in the terminal: the same turn logic the voice loop will use,
//! with the keyboard as microphone and the screen as speaker.

use std::io::Write;
use std::path::Path;

use alwaysbot_brain::converse::{summarise_session, take_turn};
use alwaysbot_brain::Brain;
use alwaysbot_core::reply::ReplyEvent;
use alwaysbot_core::{Config, Memory};
use anyhow::Result;
use tokio::io::{AsyncBufReadExt, BufReader};
use uuid::Uuid;

use crate::term::clean;

/// Sends one message and prints the reply as it streams in.
async fn say(
    brain: &dyn Brain,
    memory: &Memory,
    config: &Config,
    session: &str,
    text: &str,
) -> Result<()> {
    let name = &config.bot.name;
    if let Some(line) = crate::remind::answer_here(text) {
        println!("{name}: {line}");
        return Ok(());
    }
    let mut started = false;
    let mut mood = None;
    let outcome = take_turn(brain, memory, config, session, text, |event| match event {
        ReplyEvent::Mood(m) => mood = Some(*m),
        ReplyEvent::Sentence(sentence) => {
            if !started {
                match mood {
                    Some(mood) => print!("{name} ({mood}): "),
                    None => print!("{name}: "),
                }
                started = true;
            }
            print!("{} ", clean(sentence));
            let _ = std::io::stdout().flush();
        }
        // Sources and links: printed on lines of their own.
        ReplyEvent::Shown(line) => {
            println!();
            print!("  {}", clean(line));
            let _ = std::io::stdout().flush();
            started = true;
        }
        ReplyEvent::Remember(_)
        | ReplyEvent::Forget(_)
        | ReplyEvent::Trick(_)
        | ReplyEvent::Card(_)
        | ReplyEvent::Remind { .. }
        | ReplyEvent::Move(_)
        | ReplyEvent::Note(_) => {}
        // The terminal has no sheet window: the sheet is printed as it is.
        ReplyEvent::Sheet(title) => {
            println!("\n  [Info Sheet: {}]", clean(title));
            started = false;
        }
        ReplyEvent::SheetText(text) => {
            print!("{}", clean(text));
            let _ = std::io::stdout().flush();
        }
    })
    .await?;
    if started {
        println!();
    }
    for event in &outcome.events {
        match event {
            ReplyEvent::Remember(fact) => println!("  (remembered: {})", clean(fact)),
            // What was really forgotten comes as a note once it is done.
            ReplyEvent::Forget(_) => {}
            ReplyEvent::Note(text) => println!("  ({})", clean(text)),
            ReplyEvent::Trick(trick) => println!("  *{name} does a {trick}*"),
            ReplyEvent::Card(card) => println!("  [{}]", clean(&card.line())),
            ReplyEvent::Remind { when, what } => {
                println!(
                    "  (reminders ring only in the desktop app; not set: {} {})",
                    clean(when),
                    clean(what)
                )
            }
            ReplyEvent::Move(what) => println!("  *{name} does a {} (in pet mode)*", clean(what)),
            ReplyEvent::Mood(_)
            | ReplyEvent::Sentence(_)
            | ReplyEvent::Shown(_)
            | ReplyEvent::Sheet(_)
            | ReplyEvent::SheetText(_) => {}
        }
    }
    if let Some(origin) = outcome.origin.filter(|o| o.left_this_computer()) {
        println!("  (answered by {})", origin.label());
    }
    Ok(())
}

/// Answers a single message and exits.
pub async fn once(brain: &dyn Brain, memory: &Memory, config: &Config, text: &str) -> Result<()> {
    let session = Uuid::new_v4().to_string();
    say(brain, memory, config, &session, text).await
}

/// An interactive chat until the user types `/quit` or closes the input.
/// `config_file` is read before each message, so note folders connected
/// meanwhile are used.
pub async fn interactive(
    brain: &dyn Brain,
    memory: &Memory,
    config: &Config,
    config_file: &Path,
) -> Result<()> {
    let session = Uuid::new_v4().to_string();
    let name = &config.bot.name;
    println!(
        "Chatting with {name} through the {} brain, which runs {}. Type /quit to leave.",
        brain.name(),
        brain.reach().place()
    );

    let mut exchanges = 0;
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    loop {
        print!("you: ");
        std::io::stdout().flush()?;
        let Some(line) = lines.next_line().await? else {
            println!();
            break;
        };
        let text = line.trim();
        if text.is_empty() {
            continue;
        }
        if matches!(text, "/quit" | "/exit" | "/q") {
            break;
        }
        let current = config.with_live_changes(config_file);
        let brain = alwaysbot_brain::for_turn(brain, &config.brain, &current.brain);
        match say(brain.get(), memory, &current, &session, text).await {
            Ok(()) => exchanges += 1,
            // One failed reply should not end the chat.
            Err(e) => eprintln!("{name} could not answer: {e}"),
        }
    }

    let current = config.with_live_changes(config_file);
    if let Err(e) = summarise_session(brain, memory, &current, &session, exchanges).await {
        eprintln!("The session summary could not be saved: {e}");
    }
    Ok(())
}
