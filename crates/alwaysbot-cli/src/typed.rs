//! The lines typed into `alwaysbot chat`. In a terminal a "/" word can be
//! completed with Tab, as in the other chats; from a pipe the lines are
//! read as they come.

use std::io::Write;

use alwaysbot_core::commands::{self, CommandInfo};
use crossterm::event::{Event, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::{cursor, queue, style, terminal};
use futures_util::{Stream, StreamExt};
use unicode_width::UnicodeWidthStr;

/// Where the chat's lines, and answers to its questions, come from.
pub trait Lines {
    /// The next line; `None` once there are no more. The future may be
    /// dropped before it is done without losing what was typed.
    async fn next_line(&mut self, prompt: &str) -> Option<String>;
}

/// Lines read from somewhere else than the keyboard, such as a pipe.
pub struct Piped<S>(pub S);

impl<S: Stream<Item = String> + Unpin> Lines for Piped<S> {
    async fn next_line(&mut self, prompt: &str) -> Option<String> {
        print!("{prompt}");
        let _ = std::io::stdout().flush();
        self.0.next().await
    }
}

impl<L: Lines> Lines for &mut L {
    async fn next_line(&mut self, prompt: &str) -> Option<String> {
        (**self).next_line(prompt).await
    }
}

/// The keyboard, a line at a time.
pub struct Keyboard {
    keys: EventStream,
    line: Line,
}

impl Keyboard {
    pub fn new() -> Self {
        Self {
            keys: EventStream::new(),
            line: Line::default(),
        }
    }
}

/// Keys arrive one by one while this lives. Replies are printed without
/// it, so their lines end the usual way.
struct Raw;

impl Raw {
    fn on() -> std::io::Result<Self> {
        terminal::enable_raw_mode().map(|()| Raw)
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

impl Lines for Keyboard {
    async fn next_line(&mut self, prompt: &str) -> Option<String> {
        let raw = Raw::on().ok()?;
        let mut out = std::io::stdout();
        let mut rows = draw(&mut out, prompt, &self.line.text, 0);
        let ended = loop {
            let key = match self.keys.next().await {
                Some(Ok(Event::Key(key))) if key.kind != KeyEventKind::Release => key,
                Some(Ok(Event::Resize(..))) => {
                    rows = draw(&mut out, prompt, &self.line.text, rows);
                    continue;
                }
                Some(Ok(_)) => continue,
                Some(Err(_)) | None => break None,
            };
            match self.line.key(key) {
                Typed::Nothing => {}
                Typed::Changed => rows = draw(&mut out, prompt, &self.line.text, rows),
                Typed::Choices(found) => {
                    let names: Vec<&str> = found.iter().map(|info| info.name).collect();
                    let _ = write!(out, "\r\n  {}\r\n", names.join("  "));
                    rows = draw(&mut out, prompt, &self.line.text, 0);
                }
                Typed::Line(line) => break Some(line),
                Typed::End => break None,
            }
        };
        drop(raw);
        println!();
        ended
    }
}

/// Draws the prompt and the line in place of the ones drawn before, which
/// went `rows` rows below their first. Returns how many these go.
fn draw(out: &mut impl Write, prompt: &str, line: &str, rows: u16) -> u16 {
    if rows > 0 {
        let _ = queue!(out, cursor::MoveUp(rows));
    }
    let _ = queue!(
        out,
        cursor::MoveToColumn(0),
        terminal::Clear(terminal::ClearType::FromCursorDown),
        style::Print(prompt),
        style::Print(line)
    );
    let _ = out.flush();
    let columns = match terminal::size() {
        // Some terminals say 0 when they do not know.
        Ok((columns, _)) if columns > 0 => columns,
        _ => 80,
    };
    rows_below(prompt.width() + line.width(), columns)
}

/// How many rows below its first a text this wide ends. One that fills a
/// row exactly leaves the cursor at that row's end.
fn rows_below(width: usize, columns: u16) -> u16 {
    u16::try_from(width.saturating_sub(1) / usize::from(columns)).unwrap_or(u16::MAX)
}

/// What a key did.
#[derive(Debug, PartialEq, Eq)]
enum Typed {
    Nothing,
    Changed,
    /// Tab found several commands: show them.
    Choices(Vec<&'static CommandInfo>),
    Line(String),
    End,
}

/// The line being typed.
#[derive(Debug, Default)]
struct Line {
    text: String,
}

impl Line {
    fn key(&mut self, key: KeyEvent) -> Typed {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Enter => Typed::Line(std::mem::take(&mut self.text)),
            // The end of a line typed ahead while a reply was printed.
            KeyCode::Char('j') if ctrl => Typed::Line(std::mem::take(&mut self.text)),
            // As in a shell: Ctrl+C lets the line go, and on an empty one
            // it leaves; Ctrl+D leaves from an empty one.
            KeyCode::Char('c' | 'd') if ctrl && self.text.is_empty() => Typed::End,
            KeyCode::Char('c' | 'u') if ctrl => {
                self.text.clear();
                Typed::Changed
            }
            KeyCode::Char('w') if ctrl => {
                let kept = self.text.trim_end();
                let start = kept.rfind(char::is_whitespace).map_or(0, |at| {
                    at + kept[at..].chars().next().map_or(0, char::len_utf8)
                });
                self.text.truncate(start);
                Typed::Changed
            }
            KeyCode::Backspace => match self.text.pop() {
                Some(_) => Typed::Changed,
                None => Typed::Nothing,
            },
            KeyCode::Tab => self.complete(),
            // Windows reports AltGr characters, such as @, with both.
            KeyCode::Char(c) if ctrl == alt && !c.is_control() => {
                self.text.push(c);
                Typed::Changed
            }
            _ => Typed::Nothing,
        }
    }

    /// Fills in the command the "/" word starts, as far as it is certain.
    fn complete(&mut self) -> Typed {
        let found = commands::suggest(&self.text);
        match found.as_slice() {
            [] => Typed::Nothing,
            [only] => {
                self.text = only.name.to_string();
                if !only.takes.is_empty() {
                    self.text.push(' ');
                }
                Typed::Changed
            }
            [first, rest @ ..] => {
                let mut shared = first.name;
                for info in rest {
                    let same = shared
                        .char_indices()
                        .zip(info.name.chars())
                        .find(|((_, a), b)| a != b)
                        .map_or(shared.len().min(info.name.len()), |((at, _), _)| at);
                    shared = &shared[..same];
                }
                // An alias can match what no name starts with.
                if shared.len() > self.text.len() && shared.starts_with(&self.text) {
                    self.text = shared.to_string();
                    return Typed::Changed;
                }
                Typed::Choices(found)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(line: &mut Line, code: KeyCode, modifiers: KeyModifiers) -> Typed {
        line.key(KeyEvent::new(code, modifiers))
    }

    fn typed(text: &str) -> Line {
        let mut line = Line::default();
        for c in text.chars() {
            assert_eq!(
                press(&mut line, KeyCode::Char(c), KeyModifiers::NONE),
                Typed::Changed
            );
        }
        line
    }

    #[test]
    fn tab_fills_in_a_command() {
        let tab = |text: &str| {
            let mut line = typed(text);
            let did = press(&mut line, KeyCode::Tab, KeyModifiers::NONE);
            (line.text, did)
        };
        assert_eq!(tab("/ver"), ("/version".to_string(), Typed::Changed));
        // A command that takes words leaves a space for them.
        assert_eq!(tab("/sea").0, "/search ");
        assert_eq!(tab("hello"), ("hello".to_string(), Typed::Nothing));
        assert_eq!(tab("/zzz").1, Typed::Nothing);
        // Several: as far as they agree, then the list.
        assert_eq!(tab("/rem").0, "/rem", "/remember or /reminders");
        assert_eq!(tab("/pri").0, "/private");
        let (text, did) = tab("/re");
        assert_eq!(text, "/re");
        let Typed::Choices(found) = did else {
            panic!("{did:?}")
        };
        assert!(found.iter().any(|info| info.name == "/retry"));
    }

    #[test]
    fn the_line_is_edited_as_in_a_shell() {
        let ctrl = KeyModifiers::CONTROL;
        let mut line = typed("one two");
        press(&mut line, KeyCode::Char('w'), ctrl);
        assert_eq!(line.text, "one ");
        press(&mut line, KeyCode::Backspace, KeyModifiers::NONE);
        assert_eq!(line.text, "one");
        assert_eq!(press(&mut line, KeyCode::Char('d'), ctrl), Typed::Nothing);
        assert_eq!(press(&mut line, KeyCode::Char('c'), ctrl), Typed::Changed);
        assert_eq!(line.text, "");
        assert_eq!(press(&mut line, KeyCode::Char('c'), ctrl), Typed::End);
        let mut line = typed("né");
        assert_eq!(
            press(&mut line, KeyCode::Enter, KeyModifiers::NONE),
            Typed::Line("né".to_string())
        );
        assert_eq!(line.text, "");
    }

    #[test]
    fn a_long_line_is_redrawn_from_its_first_row() {
        assert_eq!(rows_below(0, 80), 0);
        assert_eq!(rows_below(80, 80), 0);
        assert_eq!(rows_below(81, 80), 1);
        let mut out = Vec::new();
        draw(&mut out, "you: ", "hi", 2);
        let drawn = String::from_utf8(out).unwrap();
        assert!(drawn.starts_with("\u{1b}[2A") && drawn.ends_with("you: hi"));
    }
}
