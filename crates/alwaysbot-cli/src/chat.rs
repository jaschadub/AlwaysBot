//! Text chat in the terminal: the same turn logic the voice loop will use,
//! with the keyboard as microphone and the screen as speaker.

use std::io::Write;
use std::path::Path;

use alwaysbot_brain::converse::{summarise_session, take_turn};
use alwaysbot_brain::{Brain, Gatekeeper};
use alwaysbot_core::reply::ReplyEvent;
use alwaysbot_core::{Config, Memory};
use anyhow::Result;
use futures_util::{Stream, StreamExt};
use tokio::io::{AsyncBufReadExt, BufReader};
use uuid::Uuid;

use crate::ask::{self, Asker};
use crate::paths::Paths;
use crate::term::clean;

/// Who answers tool calls that ask first while a reply is on its way.
pub struct Asking<'a, S> {
    pub gate: Option<&'a dyn Gatekeeper>,
    pub asker: Asker,
    /// Typed lines; the same input the chat reads.
    pub answers: S,
}

/// The typed lines of standard input, as a stream that a question can read
/// from in the middle of a reply without losing a line.
fn stdin_lines() -> impl Stream<Item = String> + Unpin {
    Box::pin(futures_util::stream::unfold(
        BufReader::new(tokio::io::stdin()).lines(),
        |mut lines| async move {
            match lines.next_line().await {
                Ok(Some(line)) => Some((line, lines)),
                _ => None,
            }
        },
    ))
}

/// Sends one message and prints the reply as it streams in.
async fn say(
    brain: &dyn Brain,
    memory: &Memory,
    config: &Config,
    session: &str,
    text: &str,
    asking: &mut Asking<'_, impl Stream<Item = String> + Unpin>,
) -> Result<()> {
    let name = &config.bot.name;
    if let Some(line) = crate::remind::answer_here(text) {
        println!("{name}: {line}");
        return Ok(());
    }
    let started = std::cell::Cell::new(false);
    let mut mood = None;
    let turn = take_turn(brain, memory, config, session, text, |event| match event {
        ReplyEvent::Mood(m) => mood = Some(*m),
        ReplyEvent::Sentence(sentence) => {
            if !started.get() {
                match mood {
                    Some(mood) => print!("{name} ({mood}): "),
                    None => print!("{name}: "),
                }
                started.set(true);
            }
            print!("{} ", clean(sentence));
            let _ = std::io::stdout().flush();
        }
        // Sources and links: printed on lines of their own.
        ReplyEvent::Shown(line) => {
            println!();
            print!("  {}", clean(line));
            let _ = std::io::stdout().flush();
            started.set(true);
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
            started.set(false);
        }
        ReplyEvent::SheetText(text) => {
            print!("{}", clean(text));
            let _ = std::io::stdout().flush();
        }
    });
    let outcome = ask::while_running(
        turn,
        asking.gate,
        &mut asking.asker,
        &mut asking.answers,
        |line| {
            // A question or note in the middle of a reply gets its own line,
            // and the reply starts afresh after it.
            if started.replace(false) {
                println!();
            }
            println!("  ({line})");
            let _ = std::io::stdout().flush();
        },
    )
    .await?;
    if started.get() {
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
    if let Some(origin) = outcome.origin.filter(|o| o.worth_saying()) {
        println!("  (answered by {})", origin.label());
    }
    Ok(())
}

/// Answers a single message and exits.
/// Tool calls that ask first are put to the user when the input is a
/// terminal; otherwise nobody can answer, and they are turned down.
pub async fn once(
    paths: &Paths,
    brain: &dyn Brain,
    memory: &Memory,
    config: &Config,
    text: &str,
) -> Result<()> {
    let session = Uuid::new_v4().to_string();
    let gate = alwaysbot_brain::gatekeeper(&config.brain);
    let answers: std::pin::Pin<Box<dyn Stream<Item = String>>> =
        if std::io::IsTerminal::is_terminal(&std::io::stdin()) {
            Box::pin(stdin_lines())
        } else {
            Box::pin(futures_util::stream::empty())
        };
    let mut asking = Asking {
        gate: gate.as_deref(),
        asker: Asker::new(ask::Rules::new(paths, config)),
        answers,
    };
    say(brain, memory, config, &session, text, &mut asking).await
}

/// An interactive chat until the user types `/quit` or closes the input.
/// `config_file` is read before each message, so note folders connected
/// meanwhile are used.
pub async fn interactive(
    paths: &Paths,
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

    let gate = alwaysbot_brain::gatekeeper(&config.brain);
    let mut asking = Asking {
        gate: gate.as_deref(),
        asker: Asker::new(ask::Rules::new(paths, config)),
        answers: stdin_lines(),
    };
    let mut exchanges = 0;
    loop {
        print!("you: ");
        std::io::stdout().flush()?;
        let Some(line) = asking.answers.next().await else {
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
        match say(brain.get(), memory, &current, &session, text, &mut asking).await {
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
