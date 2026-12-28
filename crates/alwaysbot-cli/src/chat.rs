//! Text chat in the terminal: the same turn logic the voice loop will use,
//! with the keyboard as microphone and the screen as speaker.

use std::io::Write;

use alwaysbot_brain::converse::{summarise_session, take_turn};
use alwaysbot_brain::{Brain, Gatekeeper};
use alwaysbot_core::commands::{self, Command};
use alwaysbot_core::pictures::in_words;
use alwaysbot_core::reply::ReplyEvent;
use alwaysbot_core::{Config, Memory};
use anyhow::Result;
use futures_util::{Stream, StreamExt};
use tokio::io::{AsyncBufReadExt, BufReader};
use uuid::Uuid;

use crate::ask::{self, Asker};
use crate::paths::Paths;
use crate::remind::{Desk, Place};
use crate::term::clean;
use crate::typed::{Keyboard, Lines, Piped};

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
    lines_of(BufReader::new(tokio::io::stdin()))
}

/// The lines of `reader`. The stream is fused: once the input has ended,
/// it keeps answering "no more lines", because a question that met the
/// end and the chat's own loop both read it.
fn lines_of<R>(reader: R) -> impl Stream<Item = String> + Unpin
where
    R: tokio::io::AsyncBufRead + Unpin,
{
    Box::pin(futures_util::stream::unfold(
        reader.lines(),
        |mut lines| async move {
            match lines.next_line().await {
                Ok(Some(line)) => Some((line, lines)),
                _ => None,
            }
        },
    ))
    .fuse()
}

/// Everything remembered about the user, as `alwaysbot memory show` lists it.
fn known_list(paths: &Paths, memory: &Memory, config: &Config) -> Result<String> {
    let mut list = alwaysbot_core::saved::overview(
        memory,
        &config.memory,
        &paths.memory().display().to_string(),
    )?;
    list.push_str(&crate::trust::the_rest(memory, paths, config)?);
    Ok(list)
}

/// Prints a reply in the terminal as it streams in, and what came with it
/// once it is done. Write errors are ignored: there is nowhere to report
/// them.
struct Printer<'a> {
    name: &'a str,
    /// The character's own moves; any other move is not claimed.
    moves: &'a [String],
    /// The bot's name has been printed for the words on this line.
    started: bool,
    /// The cursor is not at the start of a line.
    mid_line: bool,
}

impl<'a> Printer<'a> {
    fn new(name: &'a str, moves: &'a [String]) -> Self {
        Self {
            name,
            moves,
            started: false,
            mid_line: false,
        }
    }

    /// Prints a piece of the reply as it arrives.
    fn stream(&mut self, out: &mut impl Write, event: &ReplyEvent) {
        let name = self.name;
        match event {
            // The mood is a face's to show; the terminal has none.
            ReplyEvent::Mood(_) => {}
            ReplyEvent::Sentence(sentence) => {
                if !self.started {
                    let _ = write!(out, "{name}: ");
                    self.started = true;
                }
                // A list item goes on a line of its own.
                if list_item(sentence) {
                    let _ = write!(out, "\n  {} ", clean(sentence));
                } else {
                    let _ = write!(out, "{} ", clean(sentence));
                }
                self.mid_line = true;
            }
            // Sources, links and code: printed on lines of their own.
            ReplyEvent::Shown(line) => {
                let _ = write!(out, "\n  {}", clean(&in_words(line)).replace('\n', "\n  "));
                self.started = true;
                self.mid_line = true;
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
                let _ = writeln!(out, "\n  [Info Sheet: {}]", clean(title));
                self.started = false;
                self.mid_line = false;
            }
            ReplyEvent::SheetText(text) => {
                let text = clean(text);
                if !text.is_empty() {
                    let _ = write!(out, "{text}");
                    self.mid_line = !text.ends_with('\n');
                }
            }
        }
        let _ = out.flush();
    }

    /// A question or note in the middle of a reply gets its own line, and
    /// the reply starts afresh after it.
    fn interrupt(&mut self, out: &mut impl Write, line: &str) {
        if std::mem::take(&mut self.mid_line) {
            let _ = writeln!(out);
        }
        self.started = false;
        let _ = writeln!(out, "  ({line})");
        let _ = out.flush();
    }

    /// Prints a reply made here rather than by the brain.
    fn whole(&mut self, out: &mut impl Write, events: &[ReplyEvent]) {
        for event in events {
            self.stream(out, event);
        }
        self.finish(out, events);
    }

    /// Ends the reply's last line, then prints what came with the reply.
    fn finish(&mut self, out: &mut impl Write, events: &[ReplyEvent]) {
        let name = self.name;
        if std::mem::take(&mut self.mid_line) {
            let _ = writeln!(out);
        }
        for event in events {
            let _ = match event {
                ReplyEvent::Remember(fact) => writeln!(out, "  (remembered: {})", clean(fact)),
                // What was really forgotten comes as a note once it is done.
                ReplyEvent::Forget(_) => Ok(()),
                ReplyEvent::Note(text) => writeln!(out, "  ({})", clean(text)),
                ReplyEvent::Trick(trick) => writeln!(out, "  *{name} does a {trick}*"),
                ReplyEvent::Card(card) => writeln!(out, "  [{}]", clean(&card.line())),
                // Only a move the character has is claimed; the pet ignores
                // any other.
                ReplyEvent::Move(what) if self.moves.contains(what) => {
                    writeln!(out, "  *{name} does a {} (in pet mode)*", clean(what))
                }
                ReplyEvent::Move(_)
                | ReplyEvent::Mood(_)
                | ReplyEvent::Sentence(_)
                | ReplyEvent::Shown(_)
                // Set, and put in words, before it gets here (`say`).
                | ReplyEvent::Remind { .. }
                | ReplyEvent::Sheet(_)
                | ReplyEvent::SheetText(_) => Ok(()),
            };
        }
        let _ = out.flush();
    }
}

/// Sends one message and prints the reply as it streams in.
async fn say(
    brain: &dyn Brain,
    memory: &Memory,
    config: &Config,
    session: &str,
    text: &str,
    asking: &mut Asking<'_, impl Lines>,
    desk: &mut Desk,
) -> Result<()> {
    let name = &config.bot.name;
    let meant = crate::chores::meant(text);
    let words = meant.as_deref().unwrap_or(text);
    // Watches come first: "remind me before my meetings" is one.
    let watched = crate::watch::answer_here(words);
    if watched.is_none() {
        if let Some(events) = desk.answer(words) {
            Printer::new(name, &config.bot.moves).whole(&mut std::io::stdout().lock(), &events);
            return Ok(());
        }
    }
    if let Some(line) = watched.or_else(|| crate::chores::answer_here(words, memory)) {
        println!("{name}: {line}");
        return Ok(());
    }
    if let Some(line) = crate::home::answer_here(words, name).await {
        println!("{name}: {line}");
        return Ok(());
    }
    let printer = std::cell::RefCell::new(Printer::new(name, &config.bot.moves));
    let turn = take_turn(brain, memory, config, session, text, |event| {
        printer
            .borrow_mut()
            .stream(&mut std::io::stdout().lock(), event)
    });
    let outcome = ask::while_running(
        turn,
        asking.gate,
        &mut asking.asker,
        &mut asking.answers,
        |line| {
            printer
                .borrow_mut()
                .interrupt(&mut std::io::stdout().lock(), line)
        },
    )
    .await?;
    let events: Vec<ReplyEvent> = outcome
        .events
        .into_iter()
        .flat_map(|event| match event {
            ReplyEvent::Remind { .. } => desk
                .brain_asked(event)
                .into_iter()
                .map(|event| match event {
                    // Why it was not set comes after the reply, as a note.
                    ReplyEvent::Sentence(text) => ReplyEvent::Note(text),
                    other => other,
                })
                .collect(),
            other => vec![other],
        })
        .collect();
    printer
        .borrow_mut()
        .finish(&mut std::io::stdout().lock(), &events);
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
        answers: Piped(answers),
    };
    let mut desk = Desk::new(paths, Place::Once);
    say(
        brain,
        memory,
        config,
        &session,
        text,
        &mut asking,
        &mut desk,
    )
    .await
}

/// An interactive chat until the user types `/quit` or closes the input.
/// The configuration is read again before each message, so note folders
/// connected meanwhile are used.
pub async fn interactive(paths: &Paths, memory: &Memory, config: Config) -> Result<()> {
    use std::io::IsTerminal;
    if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        chat(paths, memory, config, Keyboard::new()).await
    } else {
        chat(paths, memory, config, Piped(stdin_lines())).await
    }
}

/// Why a stretch of the chat ended.
enum Next {
    Quit,
    /// `/brain`, `/name` or `/character` changed the settings: go on with
    /// them.
    StartOver,
}

async fn chat(
    paths: &Paths,
    memory: &Memory,
    mut config: Config,
    mut typed: impl Lines,
) -> Result<()> {
    let session = Uuid::new_v4().to_string();
    let mut exchanges = 0;
    let mut desk = Desk::new(paths, Place::Chat);
    let mut brain = alwaysbot_brain::build(&config.brain);
    println!(
        "Chatting with {} through the {} brain, which runs {}. Type /quit to leave.",
        config.bot.name,
        brain.name(),
        brain.reach().place()
    );
    while let Next::StartOver = stretch(
        paths,
        brain.as_ref(),
        memory,
        &config,
        &session,
        &mut exchanges,
        &mut typed,
        &mut desk,
    )
    .await?
    {
        config = crate::started_over(paths, &config);
        brain = alwaysbot_brain::build(&config.brain);
    }

    if let Some(note) = desk.left_waiting() {
        println!("{note}");
    }
    let current = config.with_live_changes(&paths.config());
    if exchanges > 0 {
        // A slow local model can take a while; say why the chat has not
        // ended yet, and let Ctrl+C skip it.
        println!("Saving a short summary of this chat… (Ctrl+C skips it)");
    }
    tokio::select! {
        summary = summarise_session(brain.as_ref(), memory, &current, &session, exchanges) => {
            if let Err(e) = summary {
                eprintln!("The session summary could not be saved: {e}");
            }
        }
        _ = tokio::signal::ctrl_c() => println!("Skipped the summary."),
    }
    Ok(())
}

/// The terminal's bell.
const BELL: char = '\u{7}';

/// Waits until reminders ring here.
async fn due(desk: &mut Desk) -> Vec<Vec<ReplyEvent>> {
    let mut seconds = tokio::time::interval(std::time::Duration::from_secs(1));
    loop {
        seconds.tick().await;
        let rung = desk.ring();
        if !rung.is_empty() {
            return rung;
        }
    }
}

/// Chats with one brain and name until the user leaves or changes them.
#[allow(clippy::too_many_arguments)]
async fn stretch(
    paths: &Paths,
    brain: &dyn Brain,
    memory: &Memory,
    config: &Config,
    session: &str,
    exchanges: &mut usize,
    typed: &mut impl Lines,
    desk: &mut Desk,
) -> Result<Next> {
    let name = &config.bot.name;
    let gate = alwaysbot_brain::gatekeeper(&config.brain);
    let mut asking = Asking {
        gate: gate.as_deref(),
        asker: Asker::new(ask::Rules::new(paths, config)),
        answers: typed,
    };
    loop {
        let line = loop {
            // The line being typed is kept while a reminder is printed.
            let rung = tokio::select! {
                line = asking.answers.next_line("you: ") => break line,
                rung = due(desk) => rung,
            };
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out);
            if alwaysbot_core::dnd::reason_now(&paths.dnd(), &config.dnd.quiet_hours).is_none() {
                let _ = write!(out, "{BELL}");
            }
            for events in &rung {
                Printer::new(name, &config.bot.moves).whole(&mut out, events);
            }
        };
        let Some(line) = line else {
            println!();
            return Ok(Next::Quit);
        };
        let text = line.trim();
        if text.is_empty() {
            continue;
        }
        let command = commands::parse(text);
        if command == Some(Command::Quit) || text == "/q" {
            return Ok(Next::Quit);
        }
        if command == Some(Command::Known) {
            // The terminal shows the list itself, as `memory show` does.
            match known_list(paths, memory, config) {
                Ok(list) => print!("{}", clean(&list)),
                Err(e) => eprintln!("could not read what is remembered: {e}"),
            }
            continue;
        }
        let change = match command.as_ref() {
            Some(command) => alwaysbot_brain::switching::change(paths, command).await,
            None => None,
        };
        if let Some(change) = change {
            let mut printer = Printer::new(name, &config.bot.moves);
            let mut out = std::io::stdout().lock();
            for event in &change.events {
                printer.stream(&mut out, event);
            }
            printer.finish(&mut out, &change.events);
            if change.changed {
                return Ok(Next::StartOver);
            }
            continue;
        }
        let current = config.with_live_changes(&paths.config());
        let brain = alwaysbot_brain::for_turn(brain, &config.brain, &current.brain);
        match say(
            brain.get(),
            memory,
            &current,
            session,
            text,
            &mut asking,
            desk,
        )
        .await
        {
            Ok(()) => *exchanges += 1,
            // One failed reply should not end the chat.
            Err(e) => eprintln!("{name} could not answer: {e}"),
        }
        if matches!(command, Some(Command::Character(Some(_)))) {
            // Another character has other moves.
            return Ok(Next::StartOver);
        }
    }
}

/// Whether a sentence of a reply is an item of a Markdown list.
fn list_item(sentence: &str) -> bool {
    let text = sentence.trim_start();
    ["- ", "* ", "+ ", "• "].iter().any(|b| text.starts_with(b))
        || text.split_once(['.', ')']).is_some_and(|(n, rest)| {
            !n.is_empty()
                && n.len() <= 3
                && n.chars().all(|c| c.is_ascii_digit())
                && rest.starts_with(' ')
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alwaysbot_core::mood::Trick;
    use alwaysbot_core::reply::ReplyParser;

    /// What the terminal shows for a whole reply.
    fn printed(reply: &str, moves: &[String]) -> String {
        let mut parser = ReplyParser::with_sheet(true);
        let mut events = parser.push(reply);
        events.extend(parser.finish());
        let mut out = Vec::new();
        let mut printer = Printer::new("Buddy", moves);
        for event in &events {
            printer.stream(&mut out, event);
        }
        printer.finish(&mut out, &events);
        String::from_utf8(out).unwrap()
    }

    #[tokio::test]
    async fn ended_input_can_be_read_again() {
        // A question meets the end of the input, then the chat's loop
        // reads it again; that must not panic.
        let mut lines = lines_of(BufReader::new(&b"hello\n"[..]));
        assert_eq!(lines.next().await.as_deref(), Some("hello"));
        assert_eq!(lines.next().await, None);
        assert_eq!(lines.next().await, None);
    }

    #[test]
    fn a_reply_ending_in_a_sheet_ends_its_line() {
        let text = printed("[happy] Here. [sheet: Plan] # Plan\n- one\n- two", &[]);
        assert!(text.ends_with("- two\n"), "{text:?}");
        assert!(text.starts_with("Buddy: Here. \n"), "{text:?}");
        // A sheet that already ends its line gets no empty line after it.
        let text = printed("[sheet: Plan] one\n", &[]);
        assert!(
            text.ends_with("one\n") && !text.ends_with("\n\n"),
            "{text:?}"
        );
    }

    #[test]
    fn unknown_tricks_and_moves_are_not_claimed() {
        let text = printed(
            "[happy] Hi! [trick: xyzzy] [trick: backflip] [trick: wink]",
            &[],
        );
        assert_eq!(
            text,
            format!("Buddy: Hi! \n  *Buddy does a {}*\n", Trick::Wink)
        );
        let kick = ["kick".to_string()];
        let text = printed("Hi-yah! [trick: kick] [trick: xyzzy]", &kick);
        assert!(
            text.contains("*Buddy does a kick (in pet mode)*"),
            "{text:?}"
        );
        assert!(!text.contains("xyzzy"), "{text:?}");
    }

    #[test]
    fn a_repeated_fact_and_a_cut_off_tag_are_printed_as_they_should() {
        let text = printed("[remember: a] [remember: a] [remember: a] Ok.", &[]);
        assert_eq!(text.matches("(remembered: a)").count(), 1, "{text:?}");
        let text = printed("[happy] unterminated [remember: the user likes tea", &[]);
        assert_eq!(text, "Buddy: unterminated \n");
    }
}
