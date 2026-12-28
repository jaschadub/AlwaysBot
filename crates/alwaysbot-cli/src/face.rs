//! The bot's face in the terminal: animated eyes that follow its mood, and a
//! chat panel that opens when you start typing.

use std::future::Future;
use std::io::IsTerminal;
use std::pin::Pin;
use std::time::{Duration, Instant};

use alwaysbot_brain::converse::{summarise_session, take_turn, TurnError};
use alwaysbot_brain::early::{Early, Heard, WithHeadStart};
use alwaysbot_brain::Brain;
use alwaysbot_brain::Gatekeeper;
use alwaysbot_brain::Origin;
use alwaysbot_core::approval::{self, Held, Said};
use alwaysbot_core::commands::{self, Command};
use alwaysbot_core::dnd;
use alwaysbot_core::face::{self, Pose};
use alwaysbot_core::pictures::in_words;
use alwaysbot_core::presence::{Activity, Presence, VoiceView, TICKS_PER_SECOND};
use alwaysbot_core::reply::ReplyEvent;
use alwaysbot_core::state::State;
use alwaysbot_core::{Config, Memory, Mood};
use anyhow::{bail, Context, Result};
use crossterm::event::{Event, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use futures_util::{Stream, StreamExt};
use ratatui::backend::Backend;
use ratatui::layout::{Alignment, Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::{Frame, Terminal};
use tokio::sync::mpsc::unbounded_channel;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
use uuid::Uuid;

use crate::ask::{self, Asker, Found, Settled};
use crate::term::clean;

use crate::paths::Paths;
use crate::remind::{Desk, Place};
use alwaysbot_audio::{VoiceInput, VoiceLink};

/// How often the face moves.
const TICK: Duration = Duration::from_millis(1000 / TICKS_PER_SECOND);
/// How often do-not-disturb is read again, so a change made elsewhere shows.
const DND_REFRESH_TICKS: u64 = 3 * TICKS_PER_SECOND;
/// Lines of the last reply shown under the face while the chat is closed.
const BUBBLE_LINES: usize = 4;
/// Room for the key hints, which wrap in a narrow window.
const HINT_LINES: u16 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Who {
    You,
    Bot,
    /// Something that happened, such as a remembered fact or a trick.
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    who: Who,
    text: String,
}

/// What the event loop should do after a key press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    Send(String),
    Cancel,
    /// Stop talking.
    Hush,
    /// Listen now, without the wake word.
    Talk,
    ToggleMute,
    ToggleDnd,
    /// An answer to the question about a tool call.
    Answer(Said),
    Quit,
}

/// Everything on screen. It knows nothing about the terminal or the brain, so
/// tests can drive it directly.
pub struct App {
    name: String,
    expanded: bool,
    input: String,
    transcript: Vec<Entry>,
    /// Whether the last transcript entry is a reply still coming in.
    streaming: bool,
    /// Lines scrolled up from the newest message.
    scroll_back: usize,
    /// Mood, mouth and drowsiness.
    presence: Presence,
    dnd: Option<String>,
    wake_phrase: String,
    /// Whether a tool call waits for the user's answer.
    asking: bool,
    /// The keys that answer that question.
    ask_keys: &'static str,
    /// The character's own moves; any other move is not claimed.
    moves: Vec<String>,
}

impl App {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            expanded: false,
            input: String::new(),
            transcript: Vec::new(),
            streaming: false,
            scroll_back: 0,
            presence: Presence::new(),
            dnd: None,
            wake_phrase: String::new(),
            asking: false,
            ask_keys: approval::KEYS_HINT,
            moves: Vec::new(),
        }
    }

    /// The character's own moves, the only ones the face claims.
    pub fn set_moves(&mut self, moves: &[String]) {
        self.moves = moves.to_vec();
    }

    /// Sets why do-not-disturb is active, or `None` when it is off.
    pub fn set_dnd(&mut self, reason: Option<String>) {
        self.presence.set_dnd(reason.is_some());
        self.dnd = reason;
    }

    /// Shows what the voice side is doing. `None` means the face is text only.
    pub fn set_voice(&mut self, voice: Option<VoiceView>, wake_phrase: &str) {
        if self.wake_phrase != wake_phrase {
            self.wake_phrase = wake_phrase.to_string();
        }
        self.presence.set_voice(voice);
    }

    fn voice(&self) -> Option<VoiceView> {
        self.presence.voice()
    }

    fn activity(&self) -> Activity {
        self.presence.activity()
    }

    /// Adds something the user said out loud and starts waiting for the reply.
    pub fn on_heard(&mut self, text: &str) {
        self.scroll_back = 0;
        self.streaming = false;
        self.transcript.push(Entry {
            who: Who::You,
            text: text.to_string(),
        });
        self.presence.asked();
    }

    fn note(&mut self, text: String) {
        self.streaming = false;
        self.transcript.push(Entry {
            who: Who::Note,
            text: clean(&text).into_owned(),
        });
    }

    /// Shows the question about a tool call; `y`, `a`, `n` and `N` answer
    /// it while the input line is empty.
    pub fn on_ask(&mut self, question: String, keys: &'static str) {
        self.note(question);
        self.ask_keys = keys;
        self.asking = true;
        self.expanded = true;
        self.scroll_back = 0;
        self.presence.touch();
    }

    /// The question was answered or is no longer needed.
    pub fn on_asked(&mut self) {
        self.asking = false;
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Action {
        self.presence.touch();
        let action = self.key_action(key);
        self.presence.set_composing(!self.input.is_empty());
        action
    }

    fn key_action(&mut self, key: KeyEvent) -> Action {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c' | 'q') if ctrl => return Action::Quit,
            KeyCode::Char('d') if ctrl => return Action::ToggleDnd,
            KeyCode::Char('l') if ctrl => return Action::Talk,
            KeyCode::Char('o') if ctrl => return Action::ToggleMute,
            KeyCode::Char(c @ ('y' | 'a' | 'n' | 'N'))
                if self.asking && self.input.is_empty() && !ctrl =>
            {
                if let Some(said) = approval::typed_said(&c.to_string()) {
                    return Action::Answer(said);
                }
            }
            KeyCode::Tab => {
                if !self.complete_command() {
                    self.expanded = !self.expanded;
                }
            }
            KeyCode::Esc => {
                if self.activity() == Activity::Thinking {
                    return Action::Cancel;
                }
                let voice_busy = self.voice().is_some_and(|v| {
                    v.speaking || matches!(v.state, State::Listening | State::Speaking)
                });
                if voice_busy {
                    return Action::Hush;
                }
                self.expanded = false;
            }
            KeyCode::Enter => return self.submit(),
            KeyCode::Backspace => {
                self.input.pop();
            }
            KeyCode::PageUp => self.scroll_back = self.scroll_back.saturating_add(5),
            KeyCode::PageDown => self.scroll_back = self.scroll_back.saturating_sub(5),
            KeyCode::Char(c) if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) => {
                self.input.push(c);
                self.expanded = true;
            }
            _ => {}
        }
        Action::None
    }

    /// Fills in the chat command that the typed "/" word starts, when the
    /// chat is open and one does. Says whether it did.
    fn complete_command(&mut self) -> bool {
        if !self.expanded {
            return false;
        }
        let Some(first) = commands::suggest(&self.input).first().copied() else {
            return false;
        };
        self.input = first.name.to_string();
        if !first.takes.is_empty() {
            self.input.push(' ');
        }
        true
    }

    fn submit(&mut self) -> Action {
        let text = self.input.trim().to_string();
        if text.is_empty() {
            self.expanded = true;
            return Action::None;
        }
        let command = commands::parse(&text);
        if command == Some(Command::Quit) || text == "/q" {
            return Action::Quit;
        }
        if command == Some(Command::Stop) {
            // As Esc, but it never closes the chat.
            self.input.clear();
            if self.activity() == Activity::Thinking {
                return Action::Cancel;
            }
            if self.voice().is_some_and(|v| v.speaking) {
                return Action::Hush;
            }
            self.note("there is nothing to stop".to_string());
            return Action::None;
        }
        if self.activity() != Activity::Idle {
            // One reply at a time; the text stays in the box until then.
            return Action::None;
        }
        self.input.clear();
        self.expanded = true;
        self.scroll_back = 0;
        self.streaming = false;
        if commands::parse(&text) == Some(Command::Clear) {
            // The bot forgets the conversation; the panel lets it go too.
            self.transcript.clear();
        }
        self.transcript.push(Entry {
            who: Who::You,
            text: text.clone(),
        });
        self.presence.asked();
        Action::Send(text)
    }

    /// Shows one piece of the reply as it arrives.
    pub fn on_reply(&mut self, event: &ReplyEvent) {
        self.presence.on_reply(event);
        match event {
            ReplyEvent::Mood(_) => {}
            ReplyEvent::Sentence(sentence) => match self.transcript.last_mut() {
                Some(last) if self.streaming => {
                    last.text.push(' ');
                    last.text.push_str(&clean(sentence));
                }
                _ => {
                    self.streaming = true;
                    self.transcript.push(Entry {
                        who: Who::Bot,
                        text: clean(sentence).into_owned(),
                    });
                }
            },
            ReplyEvent::Remember(fact) => self.note(format!("remembered: {fact}")),
            // What was really forgotten comes as a note once it is done.
            ReplyEvent::Forget(_) => {}
            ReplyEvent::Note(text) => self.note(text.clone()),
            // Sources and links: shown under the answer, never spoken.
            ReplyEvent::Shown(line) => {
                self.streaming = false;
                self.transcript.push(Entry {
                    who: Who::Bot,
                    text: clean(&in_words(line)).into_owned(),
                });
            }
            ReplyEvent::Trick(trick) => self.note(format!("{} does a {trick}", self.name)),
            ReplyEvent::Card(card) => self.note(card.line()),
            // Set, and put in words, before it gets here.
            ReplyEvent::Remind { .. } => {}
            ReplyEvent::Sheet(title) => {
                self.streaming = false;
                self.note(format!("Info Sheet: {title}"));
                self.transcript.push(Entry {
                    who: Who::Bot,
                    text: String::new(),
                });
            }
            ReplyEvent::SheetText(text) => {
                // The sheet is the last thing in a reply: it goes into the
                // entry its title opened.
                if let Some(last) = self.transcript.last_mut() {
                    last.text.push_str(&clean(text));
                }
            }
            // Only a move the character has is claimed.
            ReplyEvent::Move(what) if self.moves.contains(what) => {
                // The face has no limbs for it, so it joins in with a trick.
                self.presence
                    .on_reply(&ReplyEvent::Trick(alwaysbot_core::Trick::Wiggle));
                self.note(format!("{} does a {what}", self.name))
            }
            ReplyEvent::Move(_) => {}
        }
    }

    /// The reply is complete, or it failed with `error`.
    pub fn on_turn_done(&mut self, error: Option<String>) {
        self.presence.finished(error.is_none());
        self.streaming = false;
        if let Some(error) = error {
            self.note(format!("{} could not answer: {error}", self.name));
        }
    }

    /// Says where the reply came from when that was not this computer, or
    /// when a stand-in answered.
    pub fn on_answered_by(&mut self, origin: Option<&Origin>) {
        if let Some(origin) = origin.filter(|o| o.worth_saying()) {
            self.note(format!("answered by {}", origin.label()));
        }
    }

    pub fn on_cancelled(&mut self) {
        self.presence.cancelled();
        self.note("stopped".to_string());
    }

    /// The user cut the reply short to say something else.
    pub fn on_interrupted(&mut self) {
        self.presence.cancelled();
        self.note("interrupted".to_string());
    }

    pub fn on_tick(&mut self) {
        self.presence.tick();
    }

    #[cfg(test)]
    fn mood(&self) -> Mood {
        self.presence.mood()
    }

    fn pose(&self) -> Pose {
        self.presence.pose()
    }

    fn caption(&self) -> Line<'static> {
        let doing = self.presence.caption();
        let mut spans = vec![Span::styled(
            self.name.clone(),
            Style::new().add_modifier(Modifier::BOLD),
        )];
        if !doing.is_empty() {
            spans.push(Span::styled(
                format!(" · {doing}"),
                Style::new().fg(Color::DarkGray),
            ));
        }
        if self.voice().is_some_and(|v| v.muted) {
            spans.push(Span::styled(" · mic off", Style::new().fg(Color::Yellow)));
        }
        if let Some(reason) = &self.dnd {
            spans.push(Span::styled(
                format!(" · do not disturb ({reason})"),
                Style::new().fg(Color::Yellow),
            ));
        }
        Line::from(spans)
    }

    fn hint(&self) -> String {
        let mut parts = Vec::new();
        if self.asking {
            parts.push(format!("Allow it? {}", self.ask_keys));
        }
        if self.activity() == Activity::Thinking {
            parts.push("Esc stop".to_string());
        } else if self.expanded && !commands::suggest(&self.input).is_empty() {
            let names: Vec<&str> = commands::suggest(&self.input)
                .iter()
                .map(|info| info.name)
                .collect();
            parts.push(format!("{} · Tab complete", names.join(" ")));
        } else if self.expanded {
            parts.push("Enter send · Tab hide chat · PgUp/PgDn scroll".to_string());
        } else if self.voice().is_some_and(|v| !v.muted)
            && self.dnd.is_none()
            && !self.wake_phrase.is_empty()
        {
            parts.push(format!(
                "Say \"{}\" or type · Tab open chat",
                self.wake_phrase
            ));
        } else {
            parts.push("Type to chat · Tab open chat".to_string());
        }
        if let Some(voice) = self.voice() {
            parts.push("Ctrl+L talk now".to_string());
            parts.push(
                if voice.muted {
                    "Ctrl+O mic on"
                } else {
                    "Ctrl+O mic off"
                }
                .to_string(),
            );
        }
        parts.push("Ctrl+D do not disturb · Ctrl+C quit".to_string());
        parts.join(" · ")
    }

    fn transcript_lines(&self, width: usize) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        for entry in &self.transcript {
            let (label, label_style, text_style) = match entry.who {
                Who::You => (
                    "you",
                    Style::new().fg(Color::Green).add_modifier(Modifier::BOLD),
                    Style::new(),
                ),
                Who::Bot => (
                    self.name.as_str(),
                    Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
                    Style::new(),
                ),
                Who::Note => {
                    let style = Style::new()
                        .fg(Color::DarkGray)
                        .add_modifier(Modifier::ITALIC);
                    for row in wrap(&format!("({})", entry.text), width.saturating_sub(2)) {
                        lines.push(Line::styled(format!("  {row}"), style));
                    }
                    continue;
                }
            };
            let prefix = format!("{label}: ");
            let rows = wrap(&format!("{prefix}{}", entry.text), width);
            for (i, row) in rows.into_iter().enumerate() {
                match row.strip_prefix(&prefix) {
                    Some(rest) if i == 0 => lines.push(Line::from(vec![
                        Span::styled(prefix.clone(), label_style),
                        Span::styled(rest.to_string(), text_style),
                    ])),
                    _ => lines.push(Line::styled(row, text_style)),
                }
            }
        }
        lines
    }

    fn draw_face(&self, frame: &mut Frame, area: Rect) {
        let pose = self.pose();
        let color = mood_colour(pose.mood);
        let lines: Vec<Line> = face::render(&pose)
            .into_iter()
            .map(|row| Line::styled(row, Style::new().fg(color)))
            .collect();
        frame.render_widget(Paragraph::new(lines).alignment(Alignment::Center), area);
    }

    fn draw_input(&self, frame: &mut Frame, area: Rect) {
        let block = Block::new()
            .borders(Borders::ALL)
            .border_style(Style::new().fg(Color::DarkGray));
        let inner = block.inner(area);
        let room = usize::from(inner.width).saturating_sub(3);
        let shown = tail(&self.input, room);
        let cursor_x = inner.x + 2 + shown.width() as u16;
        frame.render_widget(Paragraph::new(format!("> {shown}")).block(block), area);
        frame.set_cursor_position(Position::new(cursor_x, inner.y));
    }

    pub fn draw(&self, frame: &mut Frame) {
        let area = frame.area();
        let face_height = face::HEIGHT as u16;
        let hint = Paragraph::new(self.hint())
            .style(Style::new().fg(Color::DarkGray))
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true });

        if !self.expanded {
            let [_, face_area, caption, bubble, _, hint_area] = Layout::vertical([
                Constraint::Fill(1),
                Constraint::Length(face_height),
                Constraint::Length(1),
                Constraint::Length(BUBBLE_LINES as u16 + 1),
                Constraint::Fill(1),
                Constraint::Length(HINT_LINES),
            ])
            .areas(area);
            self.draw_face(frame, face_area);
            frame.render_widget(
                Paragraph::new(self.caption()).alignment(Alignment::Center),
                caption,
            );
            // The newest reply, so the closed face still answers.
            let last = self.transcript.iter().rev().find(|e| e.who == Who::Bot);
            if let Some(last) = last {
                let width = usize::from(bubble.width).saturating_sub(8).clamp(1, 70);
                let rows = wrap(&last.text, width);
                let skip = rows.len().saturating_sub(BUBBLE_LINES);
                let mut lines = vec![Line::default()];
                lines.extend(rows.into_iter().skip(skip).map(Line::from));
                frame.render_widget(Paragraph::new(lines).alignment(Alignment::Center), bubble);
            }
            frame.render_widget(hint, hint_area);
            return;
        }

        // A short window keeps the chat and drops the face.
        let face_rows = if area.height >= face_height + 9 + HINT_LINES {
            face_height
        } else {
            0
        };
        let [face_area, caption, chat, input, hint_area] = Layout::vertical([
            Constraint::Length(face_rows),
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(3),
            Constraint::Length(HINT_LINES),
        ])
        .areas(area);
        if face_rows > 0 {
            self.draw_face(frame, face_area);
        }
        frame.render_widget(
            Paragraph::new(self.caption()).alignment(Alignment::Center),
            caption,
        );

        let block = Block::new()
            .borders(Borders::TOP)
            .border_style(Style::new().fg(Color::DarkGray));
        let inner = block.inner(chat);
        let lines = self.transcript_lines(usize::from(inner.width).saturating_sub(2).max(1));
        let visible = usize::from(inner.height);
        let hidden = lines.len().saturating_sub(visible);
        let first = hidden.saturating_sub(self.scroll_back.min(hidden));
        let shown: Vec<Line> = lines.into_iter().skip(first).take(visible).collect();
        frame.render_widget(block, chat);
        let padded = Rect {
            x: inner.x + 1,
            width: inner.width.saturating_sub(2),
            ..inner
        };
        frame.render_widget(Paragraph::new(shown), padded);

        self.draw_input(frame, input);
        frame.render_widget(hint, hint_area);
    }
}

fn mood_colour(mood: Mood) -> Color {
    match mood {
        Mood::Neutral | Mood::Listening => Color::Cyan,
        Mood::Thinking | Mood::Confused => Color::LightBlue,
        Mood::Happy => Color::Yellow,
        Mood::Excited | Mood::Surprised => Color::Magenta,
        Mood::Sad => Color::Blue,
        Mood::Angry => Color::Red,
        Mood::Sleepy | Mood::Asleep => Color::DarkGray,
    }
}

/// Breaks `text` into rows no wider than `width` columns, at spaces where it
/// can. Line breaks in the text are kept.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut rows = Vec::new();
    for paragraph in text.lines() {
        let mut row = String::new();
        for word in paragraph.split(' ') {
            let gap = usize::from(!row.is_empty());
            if row.width() + gap + word.width() <= width {
                if gap == 1 {
                    row.push(' ');
                }
                row.push_str(word);
                continue;
            }
            if !row.is_empty() {
                rows.push(std::mem::take(&mut row));
            }
            // A word longer than a row is cut into pieces.
            for ch in word.chars() {
                if row.width() + ch.width().unwrap_or(0) > width {
                    rows.push(std::mem::take(&mut row));
                }
                row.push(ch);
            }
        }
        rows.push(row);
    }
    if rows.is_empty() {
        rows.push(String::new());
    }
    rows
}

/// The end of `text` that fits in `width` columns.
fn tail(text: &str, width: usize) -> &str {
    let mut used = 0;
    let mut start = text.len();
    for (i, ch) in text.char_indices().rev() {
        used += ch.width().unwrap_or(0);
        if used > width {
            break;
        }
        start = i;
    }
    &text[start..]
}

/// Why do-not-disturb is active right now, in a few words.
fn dnd_reason(paths: &Paths, config: &Config) -> Option<String> {
    dnd::reason_now(&paths.dnd(), &config.dnd.quiet_hours).map(|reason| reason.short())
}

/// Flips the manual do-not-disturb switch that the command line also uses.
fn toggle_dnd(paths: &Paths) -> std::io::Result<()> {
    dnd::toggle(&paths.dnd())
}

type Turn<'a> = Pin<Box<dyn Future<Output = Result<Option<Origin>, TurnError>> + 'a>>;
type Hearing = tokio::task::JoinHandle<Result<String, alwaysbot_audio::AudioError>>;
type Pending<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// Waits for a pending request, or forever when there is none.
async fn settled<T>(slot: &mut Option<Pending<'_, T>>) -> T {
    match slot {
        Some(future) => future.as_mut().await,
        None => std::future::pending().await,
    }
}

/// Shows what was decided about a tool call and passes it to the runtime.
fn settle<'a>(
    app: &mut App,
    gate: Option<&'a dyn Gatekeeper>,
    settled: Settled,
) -> Option<Pending<'a, String>> {
    for note in &settled.notes {
        app.note(note.clone());
    }
    let gate = gate?;
    Some(Box::pin(async move { ask::decide(gate, &settled).await }))
}

/// Lets an open question go when the reply it belongs to is stopped: the
/// call is turned down.
fn let_go<'a>(
    app: &mut App,
    asker: &mut Asker,
    gate: Option<&'a dyn Gatekeeper>,
) -> Option<Pending<'a, String>> {
    let held: Held = asker.drop_question()?;
    app.on_asked();
    settle(
        app,
        gate,
        Settled {
            id: held.id,
            allow: false,
            notes: Vec::new(),
        },
    )
}

/// Waits for the running reply, or forever when there is none.
async fn finished(turn: &mut Option<Turn<'_>>) -> Result<Option<Origin>, TurnError> {
    match turn {
        Some(turn) => turn.as_mut().await,
        None => std::future::pending().await,
    }
}

/// Waits for the next thing the voice side has to handle, or forever when
/// the face is text only.
async fn voice_input(voice: &mut Option<VoiceLink>) -> VoiceInput {
    if let Some(link) = voice {
        if let Some(input) = link.next().await {
            return input;
        }
    }
    std::future::pending().await
}

/// Waits for speech recognition to finish, or forever when nothing was said.
async fn understood(hearing: &mut Option<Hearing>) -> Result<String, String> {
    match hearing {
        Some(hearing) => match hearing.await {
            Ok(Ok(text)) => Ok(text),
            Ok(Err(e)) => Err(e.to_string()),
            Err(e) => Err(e.to_string()),
        },
        None => std::future::pending().await,
    }
}

/// Shows a piece of the reply and, with a voice, says it.
fn deliver(app: &mut App, voice: &mut Option<VoiceLink>, event: &ReplyEvent) {
    app.on_reply(event);
    if let (Some(link), ReplyEvent::Sentence(sentence)) = (voice, event) {
        if let Some(words) = alwaysbot_core::reply::speakable(sentence) {
            link.say(&words);
        }
    }
}

const NO_VOICE: &str = "voice is not set up; `alwaysbot doctor` says what is missing";

/// Runs until the user quits. Returns how many exchanges took place.
#[allow(clippy::too_many_arguments)]
async fn event_loop<B>(
    terminal: &mut Terminal<B>,
    mut keys: impl Stream<Item = std::io::Result<Event>> + Unpin,
    paths: &Paths,
    config: &Config,
    brain: &dyn Brain,
    memory: &Memory,
    session: &str,
    mut voice: Option<VoiceLink>,
    gate: Option<&dyn Gatekeeper>,
    asker: Asker,
) -> Result<(usize, Config)>
where
    B: Backend,
    B::Error: Send + Sync + 'static,
{
    let mut app = App::new(&config.bot.name);
    let mut exchanges = 0;
    let mut next = stretch(
        terminal,
        &mut keys,
        &mut app,
        &mut exchanges,
        paths,
        config,
        brain,
        memory,
        session,
        &mut voice,
        gate,
        asker,
    )
    .await?;
    let mut config = config.clone();
    while next == Next::StartOver {
        config = crate::started_over(paths, &config);
        app.name.clone_from(&config.bot.name);
        let brain = alwaysbot_brain::build(&config.brain);
        let gate = alwaysbot_brain::gatekeeper(&config.brain);
        next = stretch(
            terminal,
            &mut keys,
            &mut app,
            &mut exchanges,
            paths,
            &config,
            brain.as_ref(),
            memory,
            session,
            &mut voice,
            gate.as_deref(),
            Asker::new(ask::Rules::new(paths, &config)),
        )
        .await?;
    }
    Ok((exchanges, config))
}

/// Why a stretch of the chat ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    Quit,
    /// `/brain`, `/name` or `/character` changed the settings: go on with
    /// them.
    StartOver,
}

/// Runs with one brain and name until the user quits or changes them.
#[allow(clippy::too_many_arguments)]
async fn stretch<B>(
    terminal: &mut Terminal<B>,
    keys: &mut (impl Stream<Item = std::io::Result<Event>> + Unpin),
    app: &mut App,
    exchanges: &mut usize,
    paths: &Paths,
    config: &Config,
    brain: &dyn Brain,
    memory: &Memory,
    session: &str,
    voice: &mut Option<VoiceLink>,
    gate: Option<&dyn Gatekeeper>,
    mut asker: Asker,
) -> Result<Next>
where
    B: Backend,
    B::Error: Send + Sync + 'static,
{
    app.set_moves(&config.bot.moves);
    let wake_phrase = config.bot.wake_phrase();
    let dnd = dnd_reason(paths, config);
    if let Some(link) = voice.as_mut() {
        link.set_dnd(dnd.is_some());
    }
    app.set_dnd(dnd);

    // Reminders are set, listed and rung here.
    let desk = &std::cell::RefCell::new(Desk::new(paths, Place::TheBot));
    let (events_in, mut events) = unbounded_channel::<ReplyEvent>();
    let mut turn: Option<Turn<'_>> = None;
    // Whether the running reply answers something said out loud.
    let mut spoken_turn = false;
    let mut hearing: Option<Hearing> = None;
    let mut ticker = tokio::time::interval(TICK);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // `/character` was sent: another character has other moves.
    let mut start_over = false;
    // Tool calls that ask first: looking for them, and passing an answer on.
    let mut polling: Option<Pending<'_, Result<Vec<Held>, String>>> = None;
    let mut deciding: Option<Pending<'_, String>> = None;
    let mut next_poll = Instant::now();
    let mut gate_trouble_shown = false;

    // The answer begun while the user is still talking.
    let mut early = Early::default();
    let ask = |text: String, start| -> Turn<'_> {
        let sink = events_in.clone();
        Box::pin(async move {
            // Watches, reminders, notes and muting are done here, without
            // the brain. Watches come first: "remind me before my meetings"
            // is one.
            let meant = crate::chores::meant(&text);
            let words = meant.as_deref().unwrap_or(&text);
            let watched = crate::watch::answer_here(words);
            if watched.is_none() {
                let reminded = desk.borrow_mut().answer(words);
                if let Some(events) = reminded {
                    for event in events {
                        let _ = sink.send(event);
                    }
                    return Ok(None);
                }
            }
            if let Some(line) = watched.or_else(|| crate::chores::answer_here(words, memory)) {
                let _ = sink.send(ReplyEvent::Sentence(line));
                return Ok(None);
            }
            if let Some(line) = crate::home::answer_here(words, &config.bot.name).await {
                let _ = sink.send(ReplyEvent::Sentence(line));
                return Ok(None);
            }
            // A vault connected or a model chosen while the face runs
            // counts from now on.
            let live = config.with_live_changes(&paths.config());
            let brain = alwaysbot_brain::for_turn(brain, &config.brain, &live.brain);
            let brain = WithHeadStart::new(brain.get(), start);
            take_turn(&brain, memory, &live, session, &text, |event| {
                let _ = sink.send(event.clone());
            })
            .await
            .map(|outcome| outcome.origin)
        })
    };

    loop {
        if let Some(trouble) = voice.as_mut().and_then(VoiceLink::take_mic_trouble) {
            app.note(trouble);
        }
        // Without a wake word the hint offers the talk key instead.
        let phrase = match voice.as_ref() {
            Some(link) if link.hands_free() => wake_phrase.as_str(),
            _ => "",
        };
        app.set_voice(voice.as_ref().map(VoiceLink::view), phrase);
        terminal.draw(|frame| app.draw(frame))?;
        // The user spoke up or asked to talk while a reply was on its way:
        // that reply is dropped, whatever it was going to say.
        if voice.as_ref().is_some_and(VoiceLink::listening) && (turn.is_some() || hearing.is_some())
        {
            if let Some(hearing) = hearing.take() {
                hearing.abort();
            }
            if turn.take().is_some() {
                while events.try_recv().is_ok() {}
                app.on_interrupted();
                deciding = deciding.or(let_go(app, &mut asker, gate));
            }
            spoken_turn = false;
            continue;
        }

        tokio::select! {
            _ = ticker.tick() => {
                app.on_tick();
                if let Some(link) = voice.as_mut() {
                    link.tend_microphone();
                }
                let now = Instant::now();
                if let (Some(gate), true, None, None, false) =
                    (gate, turn.is_some(), polling.as_ref(), deciding.as_ref(), asker.asking())
                {
                    if now >= next_poll {
                        polling = Some(Box::pin(gate.held()));
                    }
                }
                if let Some(answer) = asker.expired(now) {
                    app.on_asked();
                    deciding = settle(app, gate, answer);
                }
                // Not in the middle of something else.
                let free = turn.is_none()
                    && hearing.is_none()
                    && voice.as_ref().is_none_or(|link| {
                        !link.listening() && !link.thinking() && !link.view().speaking
                    });
                if free && app.presence.ticks().is_multiple_of(TICKS_PER_SECOND) {
                    let rung = desk.borrow_mut().ring();
                    if !rung.is_empty() {
                        if app.dnd.is_none() && std::io::stdout().is_terminal() {
                            // The terminal's bell, for a face without a voice.
                            print!("\u{7}");
                        }
                        app.presence.touch();
                        for event in rung.iter().flatten() {
                            deliver(app, voice, event);
                        }
                        if let Some(link) = voice.as_mut() {
                            link.reply_done(true, false);
                        }
                        app.on_turn_done(None);
                    }
                }
                if app.presence.ticks().is_multiple_of(DND_REFRESH_TICKS) {
                    let dnd = dnd_reason(paths, config);
                    if let Some(link) = voice.as_mut() {
                        link.set_dnd(dnd.is_some());
                    }
                    app.set_dnd(dnd);
                }
            }
            Some(event) = events.recv() => {
                for event in desk.borrow_mut().brain_asked(event) {
                    deliver(app, voice, &event);
                }
            }
            found = settled(&mut polling) => {
                polling = None;
                let now = Instant::now();
                next_poll = now + asker.poll();
                match found {
                    Ok(held) => match asker.found(held, now) {
                        Some(Found::Ask(question)) => app.on_ask(question, asker.keys()),
                        Some(Found::Settle(answer)) => {
                            deciding = settle(app, gate, answer);
                        }
                        None => {}
                    },
                    Err(e) => {
                        if !gate_trouble_shown {
                            gate_trouble_shown = true;
                            app.note(format!("tools that ask first will be turned down: {e}"));
                        }
                        next_poll = now + 5 * asker.poll();
                    }
                }
            }
            note = settled(&mut deciding) => {
                deciding = None;
                app.note(note);
            }
            result = finished(&mut turn) => {
                turn = None;
                if asker.drop_question().is_some() {
                    // The reply came without the call; the question is moot.
                    app.on_asked();
                    app.note("the question is no longer needed".to_string());
                }
                // Show whatever the reply still had in flight first.
                while let Ok(event) = events.try_recv() {
                    for event in desk.borrow_mut().brain_asked(event) {
                        deliver(app, voice, &event);
                    }
                }
                if let Some(link) = voice.as_mut() {
                    link.reply_done(result.is_ok(), spoken_turn);
                }
                spoken_turn = false;
                match result {
                    Ok(origin) => {
                        *exchanges += 1;
                        app.on_turn_done(None);
                        app.on_answered_by(origin.as_ref());
                    }
                    Err(e) => app.on_turn_done(Some(e.to_string())),
                }
                if start_over {
                    return Ok(Next::StartOver);
                }
            }
            input = voice_input(voice) => {
                let Some(link) = voice.as_mut() else { continue };
                let utterance = link.feed(input);
                // Not on the frame that ends the recording: what was begun
                // waits for the recognized words.
                if config.voice.start_early && utterance.is_none() && hearing.is_none() {
                    let pause = link.pause();
                    early.hear(
                        brain,
                        memory,
                        || config.with_live_changes(&paths.config()).into_owned(),
                        Heard {
                            listening: turn.is_none() && link.listening() && link.asked(),
                            pausing: pause.on,
                            said: pause.said,
                            ..Default::default()
                        },
                    );
                }
                if let Some(samples) = utterance {
                    if turn.is_some() || hearing.is_some() {
                        // One reply at a time, however the question arrives.
                        link.not_understood();
                    } else {
                        hearing = Some(link.transcribe(samples));
                    }
                }
            }
            _ = early.work() => {}
            heard = understood(&mut hearing) => {
                hearing = None;
                let begun = early.take();
                let Some(link) = voice.as_mut() else { continue };
                match heard {
                    Ok(text) if !text.trim().is_empty() && turn.is_none() && link.thinking() => {
                        app.on_heard(text.trim());
                        turn = Some(ask(text.trim().to_string(), begun));
                        spoken_turn = true;
                    }
                    Ok(_) => link.not_understood(),
                    Err(e) => {
                        link.not_understood();
                        app.note(format!("could not understand that: {e}"));
                    }
                }
            }
            key = keys.next() => {
                let key = match key {
                    Some(Ok(Event::Key(key))) if key.kind == KeyEventKind::Press => key,
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return Err(e).context("could not read the keyboard"),
                    None => break,
                };
                // A key wakes the voice side too if it nodded off.
                if let Some(link) = voice.as_mut() {
                    link.nudge();
                }
                match app.handle_key(key) {
                    Action::None => {}
                    Action::Quit => break,
                    Action::Answer(said) => {
                        if let Some(answer) = asker.answer(said) {
                            app.on_asked();
                            deciding = settle(app, gate, answer);
                        }
                    }
                    Action::Cancel => {
                        turn = None;
                        deciding = deciding.or(let_go(app, &mut asker, gate));
                        while events.try_recv().is_ok() {}
                        if let Some(link) = voice.as_mut() {
                            link.reply_done(false, spoken_turn);
                        }
                        spoken_turn = false;
                        app.on_cancelled();
                    }
                    Action::Hush => {
                        if let Some(link) = voice.as_mut() {
                            link.hush();
                        }
                    }
                    Action::Talk => match voice.as_mut() {
                        Some(link) => link.push_to_talk(),
                        None => app.note(NO_VOICE.to_string()),
                    },
                    Action::ToggleMute => match voice.as_mut() {
                        Some(link) => {
                            link.toggle_mute();
                        }
                        None => app.note(NO_VOICE.to_string()),
                    },
                    Action::Send(text)
                        if voice.is_some() && commands::parse(&text) == Some(Command::Mute) =>
                    {
                        // Answered here, like Ctrl+O: the brain has no say
                        // over the microphone.
                        if let Some(link) = voice.as_mut() {
                            let muted = link.toggle_mute();
                            app.note(
                                if muted {
                                    "microphone off; /mute turns it back on"
                                } else {
                                    "microphone on"
                                }
                                .to_string(),
                            );
                        }
                        app.on_turn_done(None);
                    }
                    Action::ToggleDnd => {
                        if let Err(e) = toggle_dnd(paths) {
                            app.note(format!("do not disturb could not be changed: {e}"));
                        }
                        let dnd = dnd_reason(paths, config);
                        if let Some(link) = voice.as_mut() {
                            link.set_dnd(dnd.is_some());
                        }
                        app.set_dnd(dnd);
                    }
                    Action::Send(text) if commands::parse(&text) == Some(Command::TextOnly) => {
                        // Answered here: the brain has no say over the
                        // microphone.
                        let on = !Config::load(&paths.config())
                            .map(|c| c.voice.text_only)
                            .unwrap_or(config.voice.text_only);
                        match Config::save_text_only(&paths.config(), on) {
                            Ok(_) if on => {
                                if let Some(mut link) = voice.take() {
                                    // Dropping the link closes the microphone.
                                    link.hush();
                                }
                                hearing = None;
                                app.note(commands::text_only_note(true, false));
                            }
                            Ok(_) => app.note(
                                "text-only chat is off; the terminal face hears and speaks \
                                 again from its next start"
                                    .to_string(),
                            ),
                            Err(e) => app.note(format!("text-only chat could not be changed: {e}")),
                        }
                        app.on_turn_done(None);
                    }
                    Action::Send(text)
                        if matches!(
                            commands::parse(&text),
                            Some(Command::Brain(_) | Command::Name(_))
                        ) =>
                    {
                        let change = match commands::parse(&text) {
                            Some(command) => {
                                alwaysbot_brain::switching::change(paths, &command).await
                            }
                            None => None,
                        };
                        let Some(change) = change else { continue };
                        for event in &change.events {
                            deliver(app, voice, event);
                        }
                        if let Some(link) = voice.as_mut() {
                            link.reply_done(true, false);
                        }
                        app.on_turn_done(None);
                        if change.changed {
                            return Ok(Next::StartOver);
                        }
                    }
                    Action::Send(text) => {
                        start_over =
                            matches!(commands::parse(&text), Some(Command::Character(Some(_))));
                        if let Some(link) = voice.as_mut().filter(|link| link.listening()) {
                            // A typed message takes over from listening.
                            link.hush();
                        }
                        turn = Some(ask(text, None));
                    }
                }
            }
        }
    }
    if let (Some(held), Some(gate)) = (asker.drop_question(), gate) {
        // Closing down is no answer, and no answer is no.
        let _ = gate.decide(&held.id, false).await;
    }
    Ok(Next::Quit)
}

/// Whether the face should hear and speak.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceMode {
    /// Use voice when everything it needs is in place.
    Auto,
    /// Voice is required; fail with advice when something is missing.
    On,
    Off,
}

fn open_voice(paths: &Paths, config: &Config, mode: VoiceMode) -> Result<Option<VoiceLink>> {
    match mode {
        VoiceMode::Off => Ok(None),
        VoiceMode::Auto if !VoiceLink::ready(paths, config) => Ok(None),
        VoiceMode::Auto => {
            println!("Getting the voice ready...");
            match VoiceLink::open(paths, config) {
                Ok(link) => Ok(Some(told_about(link))),
                Err(e) => {
                    eprintln!("Voice is off for now: {e:#}");
                    std::thread::sleep(Duration::from_secs(2));
                    Ok(None)
                }
            }
        }
        VoiceMode::On => {
            println!("Getting the voice ready...");
            Ok(Some(told_about(VoiceLink::open(paths, config)?)))
        }
    }
}

/// Prints what the user should know about how voice came up, and leaves it
/// on screen long enough to read before the face takes the terminal over.
fn told_about(link: VoiceLink) -> VoiceLink {
    for note in link.notes() {
        eprintln!("{note}");
    }
    if !link.notes().is_empty() {
        std::thread::sleep(Duration::from_secs(4));
    }
    link
}

/// Shows the face until the user quits, then saves a summary of the chat.
pub async fn run(paths: &Paths, config: Config, memory: &Memory, voice: VoiceMode) -> Result<()> {
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        bail!("the face needs a terminal; use `alwaysbot chat` for plain text");
    }
    let voice = open_voice(paths, &config, voice)?;
    let brain = alwaysbot_brain::build(&config.brain);
    let session = Uuid::new_v4().to_string();
    let gate = alwaysbot_brain::gatekeeper(&config.brain);
    let asker = Asker::new(ask::Rules::new(paths, &config));
    let mut terminal = ratatui::init();
    let keys = EventStream::new();
    let result = event_loop(
        &mut terminal,
        keys,
        paths,
        &config,
        brain.as_ref(),
        memory,
        &session,
        voice,
        gate.as_deref(),
        asker,
    )
    .await;
    ratatui::restore();
    let (exchanges, now) = result?;
    // Another brain may have taken over in the meantime.
    let brain = if now.brain == config.brain {
        brain
    } else {
        alwaysbot_brain::build(&now.brain)
    };
    let config = now;

    let config = config.with_live_changes(&paths.config());
    if let Err(e) = summarise_session(brain.as_ref(), memory, &config, &session, exchanges).await {
        eprintln!("The session summary could not be saved: {e}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use alwaysbot_brain::{BrainError, BrainRequest};
    use alwaysbot_core::presence::{ASLEEP_AFTER, MOOD_TICKS, SLEEPY_AFTER};
    use alwaysbot_core::Trick;
    use ratatui::backend::TestBackend;
    use tokio::sync::mpsc::UnboundedSender;

    /// A brain that streams a fixed reply in small pieces.
    struct Scripted(&'static [&'static str]);

    #[async_trait::async_trait]
    impl Brain for Scripted {
        fn name(&self) -> &str {
            "scripted"
        }

        async fn reply(
            &self,
            _request: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            for piece in self.0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
                let _ = sink.send((*piece).to_string());
            }
            Ok(self.0.concat())
        }
    }

    fn buffer_text(terminal: &Terminal<TestBackend>) -> String {
        let buffer = terminal.backend().buffer();
        let mut text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                text.push_str(buffer[(x, y)].symbol());
            }
            text.push('\n');
        }
        text
    }

    /// `/name` goes on under the new name in the same window, `/stop` with
    /// nothing running says so, and `/quit` leaves.
    #[tokio::test]
    async fn a_new_name_is_taken_without_restarting() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        let mut config = Config::default();
        config.bot.name = "Pixel".to_string();
        config.save(&paths.config()).unwrap();
        let memory = Memory::in_memory().unwrap();
        let mut terminal = Terminal::new(TestBackend::new(100, 40)).unwrap();
        let (press, mut pressed) = unbounded_channel::<std::io::Result<Event>>();
        let keys = futures_util::stream::poll_fn(move |cx| pressed.poll_recv(cx));
        let typing = async {
            for line in ["/name Biscuit", "/stop", "/quit"] {
                for c in line.chars().map(KeyCode::Char).chain([KeyCode::Enter]) {
                    press.send(Ok(Event::Key(key(c)))).unwrap();
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
        };
        let run = event_loop(
            &mut terminal,
            keys,
            &paths,
            &config,
            &Scripted(&["unused"]),
            &memory,
            "session",
            None,
            None,
            Asker::new(crate::ask::testing::rules(home.path(), true)),
        );
        let (ended, ()) =
            tokio::time::timeout(Duration::from_secs(10), async { tokio::join!(run, typing) })
                .await
                .expect("/quit ends the chat");
        let (exchanges, now) = ended.unwrap();
        assert_eq!(exchanges, 0);
        assert_eq!(now.bot.name, "Biscuit");
        assert_eq!(Config::load(&paths.config()).unwrap().bot.name, "Biscuit");
        let screen = buffer_text(&terminal);
        assert!(screen.contains("nothing to stop"), "{screen}");
    }

    /// The whole loop, from key presses to the stored conversation, with a
    /// scripted brain and an in-memory screen.
    #[tokio::test]
    async fn a_chat_runs_from_keys_to_memory() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        let mut config = Config::default();
        config.bot.name = "Pixel".to_string();
        let memory = Memory::in_memory().unwrap();
        let brain = Scripted(&[
            "[happy] Hello ",
            "there! I am glad ",
            "you stopped by. ",
            "[remember: likes terminals] ",
            "[trick: wiggle]",
        ]);
        let mut terminal = Terminal::new(TestBackend::new(80, 30)).unwrap();

        let (press, mut pressed) = unbounded_channel::<std::io::Result<Event>>();
        let keys = futures_util::stream::poll_fn(move |cx| pressed.poll_recv(cx));
        let typing = async {
            let send = |code| press.send(Ok(Event::Key(key(code)))).unwrap();
            for c in "hello".chars() {
                send(KeyCode::Char(c));
            }
            send(KeyCode::Enter);
            tokio::time::sleep(Duration::from_millis(400)).await;
            // An easter egg: answered without asking the brain.
            for c in "do a barrel roll".chars() {
                send(KeyCode::Char(c));
            }
            send(KeyCode::Enter);
            tokio::time::sleep(Duration::from_millis(300)).await;
            press.send(Ok(Event::Key(ctrl('d')))).unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            press.send(Ok(Event::Key(ctrl('c')))).unwrap();
        };
        let run = event_loop(
            &mut terminal,
            keys,
            &paths,
            &config,
            &brain,
            &memory,
            "session",
            None,
            None,
            Asker::new(crate::ask::testing::rules(home.path(), true)),
        );
        let (exchanges, ()) = tokio::join!(run, typing);
        assert_eq!(exchanges.unwrap().0, 2);

        let text = buffer_text(&terminal);
        assert!(text.contains("you: hello"), "{text}");
        assert!(
            text.contains("Pixel: Hello there! I am glad you stopped by."),
            "{text}"
        );
        assert!(text.contains("(remembered: likes terminals)"), "{text}");
        assert!(text.contains("(Pixel does a wiggle)"), "{text}");
        assert!(text.contains("you: do a barrel roll"), "{text}");
        assert!(
            text.contains("do not disturb (until you turn it off)"),
            "{text}"
        );

        assert_eq!(memory.recent_turns(10).unwrap().len(), 4);
        assert_eq!(memory.facts(10).unwrap().len(), 1);
        assert!(dnd::DndSwitch::load(&paths.dnd()).on);
    }

    #[tokio::test]
    async fn a_reminder_is_set_and_rung_in_the_face() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        let memory = Memory::in_memory().unwrap();
        // The brain hands one over too, with its tag.
        let brain = Scripted(&["Sure. [remind: in 30 minutes | drink water]"]);
        let mut terminal = Terminal::new(TestBackend::new(80, 30)).unwrap();
        let (press, mut pressed) = unbounded_channel::<std::io::Result<Event>>();
        let keys = futures_util::stream::poll_fn(move |cx| pressed.poll_recv(cx));
        let file = paths.reminders();
        let typing = async {
            for text in ["remind me in 20 minutes to stretch", "hello"] {
                for c in text.chars() {
                    press.send(Ok(Event::Key(key(KeyCode::Char(c))))).unwrap();
                }
                press.send(Ok(Event::Key(key(KeyCode::Enter)))).unwrap();
                tokio::time::sleep(Duration::from_millis(400)).await;
            }
            // Set somewhere else while the face runs, and due.
            alwaysbot_core::reminders::Reminders::default()
                .change(&file, |store| {
                    store.add(chrono::Local::now().timestamp(), "call Sam")
                })
                .unwrap()
                .unwrap();
            tokio::time::sleep(Duration::from_millis(2300)).await;
            press.send(Ok(Event::Key(ctrl('c')))).unwrap();
        };
        let config = Config::default();
        let run = event_loop(
            &mut terminal,
            keys,
            &paths,
            &config,
            &brain,
            &memory,
            "session",
            None,
            None,
            Asker::new(crate::ask::testing::rules(home.path(), true)),
        );
        let (ended, ()) = tokio::join!(run, typing);
        ended.unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("Okay, I'll remind you"), "{text}");
        assert!(text.contains("(reminder set"), "{text}");
        assert_eq!(text.matches("Reminder: call Sam.").count(), 1, "{text}");
        let waiting = alwaysbot_core::reminders::Reminders::load(&paths.reminders()).waiting;
        let texts: Vec<_> = waiting.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["stretch", "drink water"]);
    }

    /// A brain whose reply waits until its tool call was answered.
    struct Waiting(std::sync::Arc<crate::ask::testing::Queue>);

    #[async_trait::async_trait]
    impl Brain for Waiting {
        fn name(&self) -> &str {
            "waiting"
        }

        async fn reply(
            &self,
            _request: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            while !self.0.waiting.lock().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let _ = sink.send("The light is on.".to_string());
            Ok("The light is on.".to_string())
        }
    }

    /// A held tool call is asked about in the chat panel, `a` allows it and
    /// keeps the answer, and the reply goes on.
    #[tokio::test]
    async fn a_tool_call_is_asked_about_and_always_is_kept() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        let mut config = Config::default();
        config.bot.name = "Pixel".to_string();
        let memory = Memory::in_memory().unwrap();
        let queue = std::sync::Arc::new(crate::ask::testing::Queue::holding("set_light"));
        let brain = Waiting(std::sync::Arc::clone(&queue));
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        let rules = crate::ask::testing::rules(home.path(), true);
        let standing = rules.standing.clone();

        let (press, mut pressed) = unbounded_channel::<std::io::Result<Event>>();
        let keys = futures_util::stream::poll_fn(move |cx| pressed.poll_recv(cx));
        let shown = std::sync::Mutex::new(String::new());
        let typing = async {
            let send = |code| press.send(Ok(Event::Key(key(code)))).unwrap();
            for c in "light on".chars() {
                send(KeyCode::Char(c));
            }
            send(KeyCode::Enter);
            tokio::time::sleep(Duration::from_millis(700)).await;
            send(KeyCode::Char('a'));
            tokio::time::sleep(Duration::from_millis(600)).await;
            press.send(Ok(Event::Key(ctrl('c')))).unwrap();
        };
        let run = async {
            let result = event_loop(
                &mut terminal,
                keys,
                &paths,
                &config,
                &brain,
                &memory,
                "session",
                None,
                Some(&*queue as &dyn Gatekeeper),
                Asker::new(rules),
            )
            .await;
            *shown.lock().unwrap() = buffer_text(&terminal);
            result
        };
        let (exchanges, ()) = tokio::join!(run, typing);
        assert_eq!(exchanges.unwrap().0, 1);
        let text = shown.into_inner().unwrap();
        assert!(text.contains("Pixel wants to use set_light"), "{text}");
        assert!(text.contains("(allowed)"), "{text}");
        assert!(text.contains("Pixel: The light is on."), "{text}");
        assert_eq!(
            queue.decided.lock().unwrap().as_slice(),
            [("call-1".to_string(), true)]
        );
        assert_eq!(
            alwaysbot_core::approval::Standing::load(&standing).get("set_light"),
            Some(true)
        );
    }

    #[test]
    fn answer_keys_work_only_while_asking() {
        let mut app = App::new("Pixel");
        assert_eq!(app.handle_key(key(KeyCode::Char('y'))), Action::None);
        app.input.clear();
        app.on_ask(
            "Pixel wants to use set_light. Allow it?".to_string(),
            approval::KEYS_HINT,
        );
        assert!(app.hint().contains("N never"));
        assert_eq!(
            app.handle_key(key(KeyCode::Char('N'))),
            Action::Answer(Said::Never)
        );
        assert_eq!(
            app.handle_key(key(KeyCode::Char('y'))),
            Action::Answer(Said::Once)
        );
        app.on_asked();
        assert_eq!(app.handle_key(key(KeyCode::Char('a'))), Action::None);
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    fn type_text(app: &mut App, text: &str) {
        for c in text.chars() {
            assert_eq!(app.handle_key(key(KeyCode::Char(c))), Action::None);
        }
    }

    fn screen(app: &App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let mut text = String::new();
        for y in 0..height {
            for x in 0..width {
                text.push_str(buffer[(x, y)].symbol());
            }
            text.push('\n');
        }
        text
    }

    /// Hears the wake word in any frame that starts with 9.0.
    struct MarkerWake;

    impl alwaysbot_audio::WakeDetector for MarkerWake {
        fn process(&mut self, samples: &[f32]) -> bool {
            samples.first() == Some(&9.0)
        }
    }

    struct FixedTranscriber(&'static str);

    impl alwaysbot_audio::Transcriber for FixedTranscriber {
        fn transcribe(&mut self, _: &[f32]) -> Result<String, alwaysbot_audio::AudioError> {
            Ok(self.0.to_string())
        }
    }

    /// Writes down what it was asked to say.
    struct RecordingSynth(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

    impl alwaysbot_audio::Synth for RecordingSynth {
        fn synthesise(
            &mut self,
            text: &str,
        ) -> Result<alwaysbot_audio::Pcm, alwaysbot_audio::AudioError> {
            self.0.lock().unwrap().push(text.to_string());
            Ok(alwaysbot_audio::Pcm {
                samples: vec![0; 16],
                sample_rate: 16_000,
            })
        }
    }

    struct SilentPlayer;

    impl alwaysbot_audio::Player for SilentPlayer {
        fn play(
            &mut self,
            _: &alwaysbot_audio::Pcm,
            _: &std::sync::atomic::AtomicBool,
        ) -> Result<(), alwaysbot_audio::AudioError> {
            Ok(())
        }
    }

    /// Wake word, a spoken question, a spoken answer; then the microphone is
    /// switched off and a typed question gets a silent answer.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_spoken_question_is_answered_out_loud() {
        const FRAME: usize = 1600; // 0.1 s
        let home = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        let mut config = Config::default();
        config.bot.name = "Pixel".to_string();
        config.bot.follow_up = false;
        config.voice.silence_seconds = 0.2;
        let memory = Memory::in_memory().unwrap();
        let brain = Scripted(&["[happy] Hello there! ", "I am glad you stopped by."]);
        let said = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let (link, microphone) = VoiceLink::from_parts(
            Box::new(MarkerWake),
            Box::new(FixedTranscriber(" good morning ")),
            Box::new(RecordingSynth(std::sync::Arc::clone(&said))),
            Box::new(SilentPlayer),
            &config,
        );
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();

        let (press, mut pressed) = unbounded_channel::<std::io::Result<Event>>();
        let keys = futures_util::stream::poll_fn(move |cx| pressed.poll_recv(cx));
        let acting = async {
            let hear = |frame: Vec<f32>| microphone.send(VoiceInput::Frame(frame)).ok().unwrap();
            let mut wake = vec![0.0; FRAME];
            wake[0] = 9.0;
            hear(wake);
            // The chime: the microphone is ignored for a moment.
            for _ in 0..4 {
                hear(vec![0.0; FRAME]);
            }
            for _ in 0..5 {
                hear(vec![0.5; FRAME]);
            }
            for _ in 0..5 {
                hear(vec![0.0; FRAME]);
            }
            tokio::time::sleep(Duration::from_millis(1000)).await;

            press.send(Ok(Event::Key(ctrl('o')))).unwrap();
            for c in "and now quietly".chars() {
                press.send(Ok(Event::Key(key(KeyCode::Char(c))))).unwrap();
            }
            press.send(Ok(Event::Key(key(KeyCode::Enter)))).unwrap();
            tokio::time::sleep(Duration::from_millis(700)).await;
            press.send(Ok(Event::Key(ctrl('c')))).unwrap();
        };
        let run = event_loop(
            &mut terminal,
            keys,
            &paths,
            &config,
            &brain,
            &memory,
            "session",
            Some(link),
            None,
            Asker::new(crate::ask::testing::rules(home.path(), true)),
        );
        let (exchanges, ()) = tokio::join!(run, acting);
        assert_eq!(exchanges.unwrap().0, 2);

        let text = buffer_text(&terminal);
        assert!(text.contains("you: good morning"), "{text}");
        assert!(text.contains("you: and now quietly"), "{text}");
        assert!(text.contains("mic off"), "{text}");
        assert!(text.contains("Ctrl+O mic on"), "{text}");
        // Only the first answer was spoken; the second came after the mute.
        assert_eq!(
            *said.lock().unwrap(),
            ["Hello there!", "I am glad you stopped by."]
        );
        assert_eq!(memory.recent_turns(10).unwrap().len(), 4);
    }

    fn view(state: State) -> VoiceView {
        VoiceView {
            state,
            muted: false,
            speaks: true,
            speaking: false,
        }
    }

    #[test]
    fn the_face_follows_the_voice() {
        let mut app = App::new("Pixel");
        app.set_voice(Some(view(State::Idle)), "hey pixel");
        let text = screen(&app, 100, 24);
        assert!(text.contains("Say \"hey pixel\" or type"), "{text}");
        assert!(text.contains("Ctrl+L talk now"), "{text}");

        app.set_voice(Some(view(State::Listening)), "hey pixel");
        assert_eq!(app.mood(), Mood::Listening);
        assert_eq!(app.handle_key(key(KeyCode::Esc)), Action::Hush);

        app.set_voice(Some(view(State::Thinking)), "hey pixel");
        assert_eq!(app.mood(), Mood::Thinking);

        app.set_voice(Some(view(State::Sleeping)), "hey pixel");
        assert_eq!(app.mood(), Mood::Asleep);

        let speaking = VoiceView {
            speaking: true,
            ..view(State::Speaking)
        };
        app.set_voice(Some(speaking), "hey pixel");
        assert!(app.pose().talking);
        assert_eq!(app.handle_key(key(KeyCode::Esc)), Action::Hush);
    }

    #[test]
    fn without_a_wake_word_the_hint_offers_the_talk_key() {
        let mut app = App::new("Pixel");
        app.set_voice(Some(view(State::Idle)), "");
        let text = screen(&app, 100, 24);
        assert!(!text.contains("Say \""), "{text}");
        assert!(text.contains("Ctrl+L talk now"), "{text}");
    }

    #[test]
    fn voice_keys_work_without_a_voice_too() {
        let mut app = App::new("Pixel");
        assert_eq!(app.handle_key(ctrl('l')), Action::Talk);
        assert_eq!(app.handle_key(ctrl('o')), Action::ToggleMute);
        assert!(!screen(&app, 100, 24).contains("Ctrl+L"));
    }

    #[test]
    fn starts_as_a_face_with_a_name() {
        let app = App::new("Pixel");
        let text = screen(&app, 80, 24);
        assert!(text.contains("▄███▄     ▄███▄"), "{text}");
        assert!(text.contains("Pixel"), "{text}");
        assert!(!text.contains("neutral"), "{text}");
        assert!(text.contains("Type to chat"), "{text}");
        assert!(!text.contains("> "), "{text}");
    }

    #[test]
    fn typing_opens_the_chat() {
        let mut app = App::new("Pixel");
        type_text(&mut app, "hello");
        assert!(app.expanded);
        assert_eq!(app.mood(), Mood::Listening);
        let text = screen(&app, 80, 24);
        assert!(text.contains("> hello"), "{text}");
    }

    #[test]
    fn tab_and_escape_open_and_close_the_chat() {
        let mut app = App::new("Pixel");
        app.handle_key(key(KeyCode::Tab));
        assert!(app.expanded);
        app.handle_key(key(KeyCode::Esc));
        assert!(!app.expanded);
    }

    #[test]
    fn only_the_characters_own_moves_are_claimed() {
        let mut app = App::new("Pixel");
        app.on_reply(&ReplyEvent::Move("xyzzy".to_string()));
        assert!(app.transcript.is_empty());
        app.set_moves(&["kick".to_string()]);
        app.on_reply(&ReplyEvent::Move("kick".to_string()));
        app.on_reply(&ReplyEvent::Move("xyzzy".to_string()));
        assert_eq!(app.transcript.len(), 1);
        assert!(app.transcript[0].text.contains("does a kick"));
    }

    #[test]
    fn a_reply_streams_into_the_chat() {
        let mut app = App::new("Pixel");
        type_text(&mut app, "hi there");
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            Action::Send("hi there".to_string())
        );
        assert_eq!(app.mood(), Mood::Thinking);
        assert!(app.input.is_empty());

        app.on_reply(&ReplyEvent::Mood(Mood::Happy));
        app.on_reply(&ReplyEvent::Sentence("Hello!".to_string()));
        app.on_reply(&ReplyEvent::Sentence("Nice to see you.".to_string()));
        app.on_reply(&ReplyEvent::Remember("likes tea".to_string()));
        app.on_reply(&ReplyEvent::Trick(Trick::Spin));
        app.on_turn_done(None);

        assert_eq!(app.mood(), Mood::Happy);
        assert!(app.pose().talking);
        assert!(app.pose().trick.is_some());
        let text = screen(&app, 80, 30);
        assert!(text.contains("you: hi there"), "{text}");
        assert!(text.contains("Pixel: Hello! Nice to see you."), "{text}");
        assert!(text.contains("(remembered: likes tea)"), "{text}");
        assert!(text.contains("(Pixel does a spin)"), "{text}");
    }

    #[test]
    fn tab_completes_a_slash_command() {
        let mut app = App::new("Pixel");
        type_text(&mut app, "/pri");
        assert!(
            app.hint().contains("/private · Tab complete"),
            "{}",
            app.hint()
        );
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.input, "/private");
        assert!(app.expanded, "Tab completed instead of closing the chat");
        type_text(&mut app, " now");
        app.handle_key(key(KeyCode::Tab));
        assert!(
            !app.expanded,
            "no command to complete, so Tab closes the chat"
        );
        // A command that takes words gets a space after it.
        app.input.clear();
        app.expanded = true;
        type_text(&mut app, "/dn");
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.input, "/dnd ");
    }

    #[test]
    fn slash_clear_empties_the_chat_panel() {
        let mut app = App::new("Pixel");
        type_text(&mut app, "hi there");
        app.handle_key(key(KeyCode::Enter));
        app.on_reply(&ReplyEvent::Sentence("Hello!".to_string()));
        app.on_turn_done(None);
        type_text(&mut app, "/clear");
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            Action::Send("/clear".to_string())
        );
        let text = screen(&app, 80, 30);
        assert!(!text.contains("hi there"), "{text}");
        assert!(text.contains("you: /clear"), "{text}");
    }

    #[test]
    fn the_closed_face_shows_the_last_reply() {
        let mut app = App::new("Pixel");
        app.on_reply(&ReplyEvent::Sentence("Still here.".to_string()));
        app.on_turn_done(None);
        let text = screen(&app, 80, 24);
        assert!(text.contains("Still here."), "{text}");
    }

    #[test]
    fn only_one_reply_at_a_time() {
        let mut app = App::new("Pixel");
        type_text(&mut app, "one");
        assert!(matches!(
            app.handle_key(key(KeyCode::Enter)),
            Action::Send(_)
        ));
        type_text(&mut app, "two");
        assert_eq!(app.handle_key(key(KeyCode::Enter)), Action::None);
        assert_eq!(app.input, "two");
        assert_eq!(app.handle_key(key(KeyCode::Esc)), Action::Cancel);
    }

    #[test]
    fn a_failed_reply_is_shown_and_makes_the_bot_sad() {
        let mut app = App::new("Pixel");
        type_text(&mut app, "hi");
        app.handle_key(key(KeyCode::Enter));
        app.on_turn_done(Some("the brain is not running".to_string()));
        assert_eq!(app.mood(), Mood::Sad);
        let text = screen(&app, 80, 30);
        assert!(
            text.contains("Pixel could not answer: the brain is not running"),
            "{text}"
        );
    }

    #[test]
    fn moods_fade_and_tricks_end() {
        let mut app = App::new("Pixel");
        app.on_reply(&ReplyEvent::Mood(Mood::Angry));
        app.on_reply(&ReplyEvent::Trick(Trick::Wink));
        app.on_turn_done(None);
        assert_eq!(app.mood(), Mood::Angry);
        for _ in 0..MOOD_TICKS {
            app.on_tick();
        }
        assert_eq!(app.mood(), Mood::Neutral);
        assert_eq!(app.pose().trick, None);
    }

    #[test]
    fn nods_off_when_left_alone_and_startles_awake() {
        let mut app = App::new("Pixel");
        for _ in 0..SLEEPY_AFTER {
            app.on_tick();
        }
        assert_eq!(app.mood(), Mood::Sleepy);
        for _ in SLEEPY_AFTER..ASLEEP_AFTER {
            app.on_tick();
        }
        assert_eq!(app.mood(), Mood::Asleep);
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.mood(), Mood::Surprised);
    }

    #[test]
    fn do_not_disturb_shows_and_sleeps() {
        let mut app = App::new("Pixel");
        assert_eq!(app.handle_key(ctrl('d')), Action::ToggleDnd);
        app.set_dnd(Some("until you turn it off".to_string()));
        assert_eq!(app.mood(), Mood::Asleep);
        let text = screen(&app, 80, 24);
        assert!(
            text.contains("do not disturb (until you turn it off)"),
            "{text}"
        );
    }

    #[test]
    fn quits_on_ctrl_c_and_slash_quit() {
        let mut app = App::new("Pixel");
        assert_eq!(app.handle_key(ctrl('c')), Action::Quit);
        type_text(&mut app, "/quit");
        assert_eq!(app.handle_key(key(KeyCode::Enter)), Action::Quit);
    }

    #[test]
    fn a_small_window_keeps_the_chat() {
        let mut app = App::new("Pixel");
        type_text(&mut app, "hi");
        let text = screen(&app, 40, 10);
        assert!(text.contains("> hi"), "{text}");
        assert!(!text.contains("▄▀▀▀▄"), "{text}");
    }

    #[test]
    fn wraps_at_spaces_and_cuts_long_words() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("abcdefgh", 3), ["abc", "def", "gh"]);
        assert_eq!(wrap("a\nb", 10), ["a", "b"]);
        assert_eq!(wrap("", 10), [""]);
    }

    #[test]
    fn long_input_shows_its_end() {
        assert_eq!(tail("hello world", 5), "world");
        assert_eq!(tail("hi", 5), "hi");
        assert_eq!(tail("héllo", 3), "llo");
    }
}
