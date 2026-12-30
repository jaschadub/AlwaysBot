//! Streaming parser for brain replies.
//!
//! A brain streams plain text that may contain two kinds of tags:
//!
//! * `[happy]` (any [`Mood`] name) sets the face's expression.
//! * `[remember: likes green tea]` asks to store a fact in memory.
//! * `[forget: green tea]` asks to drop matching facts from memory.
//! * `[remind: 14:00 | take a walk]` asks the app to set a reminder.
//! * `[card: rain | 12° | Rain until four]` is a short answer to hold up
//!   (see [`Card`]).
//! * `[sheet: Backup plan]` starts the Info Sheet: everything after it is a
//!   long answer in Markdown, shown in its own window and never spoken.
//! * `[sources]` starts what is shown but never said, such as the links a
//!   searched answer came from. A line that starts with "Sources:" does
//!   the same, and so does a list item with a web address, for models that
//!   forget the tag ([`ReplyEvent::Shown`]).
//! * `[picture: https://… | The cover]` shows a picture in the chat, as does
//!   Markdown's `![The cover](https://…)` (see [`crate::pictures`]).
//! * `[trick: spin]` (any [`Trick`] name) makes the bot perform a trick;
//!   any other move name, such as `[trick: kick]`, asks the pet for one of
//!   its character's own moves ([`ReplyEvent::Move`]).
//!
//! The parser strips the tags and cuts the remaining text into sentences, so
//! speech can start before the whole reply has arrived. A fenced code block
//! (a line starting with three backticks or tildes, up to the closing one)
//! is kept whole, line breaks included, and shown but never spoken.

use crate::card::Card;
use crate::mood::{Mood, Trick};
use crate::{links, pictures};

/// Longest tag body the parser waits for before treating `[` as plain text.
const MAX_TAG_LEN: usize = 256;
/// The same for a picture's tag, whose address can be long.
const MAX_PICTURE_TAG: usize = pictures::MAX_SOURCE + 256;
/// The Info Sheet's title is cut to this many characters.
pub const MAX_SHEET_TITLE: usize = 80;
/// The Info Sheet holds at most this many characters; the rest is dropped.
pub const MAX_SHEET_CHARS: usize = 40_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplyEvent {
    /// The brain chose an expression.
    Mood(Mood),
    /// A complete sentence, ready to be spoken or shown.
    Sentence(String),
    /// A line of the reply that is shown with it but never spoken, such as
    /// a source or a link.
    Shown(String),
    /// A fact the brain wants to keep across sessions.
    Remember(String),
    /// Words describing a fact the user wants forgotten.
    Forget(String),
    /// A trick for the bot to perform.
    Trick(Trick),
    /// A short answer for the pet to hold up.
    Card(Card),
    /// The model asks AlwaysBot to set a reminder: when (as the model
    /// wrote it) and what for. The app reads and checks the time (see
    /// [`crate::reminders::from_model`]).
    Remind { when: String, what: String },
    /// The Info Sheet starts, with this title. What follows is
    /// [`ReplyEvent::SheetText`].
    Sheet(String),
    /// The next piece of the Info Sheet's Markdown, as it streams in.
    SheetText(String),
    /// One of the character's own moves, such as "kick" (see
    /// [`crate::moves`]). Only the pet can do it; a character without such a
    /// move ignores it.
    Move(String),
    /// What AlwaysBot itself did with the reply, such as what forgetting
    /// actually removed. Shown in the chat, never spoken. Brains cannot
    /// produce it; only `take_turn` adds it, after the reply was stored.
    Note(String),
}

#[derive(Debug, Default)]
pub struct ReplyParser {
    /// Unprocessed input, only ever non-empty when it starts an unclosed tag.
    pending: String,
    /// Text of the sentence being assembled.
    sentence: String,
    /// `[sheet: …]` opens the Info Sheet. Without it the tag is dropped and
    /// the long answer is read as ordinary sentences.
    sheets: bool,
    /// Characters written to the Info Sheet so far; `None` before it opens.
    on_sheet: Option<usize>,
    /// The sheet was opened before the reply began, and tags such as a
    /// mood at its very start are still being taken off.
    leading: bool,
    /// The sheet was opened before the reply began, and the brain may
    /// still write a `[sheet: …]` tag of its own, which is taken out.
    stray: bool,
    /// The title of a sheet that was opened before the reply began: all of
    /// the reply goes on it.
    whole: Option<String>,
    /// The sheet's current line so far. An agent can answer in several
    /// messages, and the tags that begin the next one stand at the start
    /// of a line.
    sheet_line: String,
    /// Inside a fenced code block on the sheet, where nothing is a tag.
    sheet_code: bool,
    /// The rest of the reply is shown, not spoken (after `[sources]` or a
    /// "Sources:" line).
    quiet: bool,
    /// Note excerpts the reply cited (`[cite: N1]`), in order.
    cited: Vec<String>,
    /// Facts and things to forget already asked for in this reply, so a
    /// tag the brain repeats is passed on once.
    asked: Vec<(bool, String)>,
    /// A fenced code block being read, from its opening fence on, line
    /// breaks kept. It is shown whole and never spoken.
    code: Option<String>,
    /// Text on the current line was already passed on as a sentence, so
    /// a fence that starts now is not at the start of its line.
    mid_line: bool,
    /// Web addresses the reply has shown so far, so that a source does not
    /// repeat one.
    linked: Vec<String>,
}

/// Tag names that take a value after a colon, such as `[remember: …]`.
const VALUE_TAGS: [&str; 12] = [
    "remember", "forget", "remind", "reminder", "card", "sheet", "trick", "cite", "sources",
    "source", "picture", "image",
];
/// Tags without a value besides the moods.
const BARE_TAGS: [&str; 3] = ["sources", "source", "links"];

/// How long the tag that starts with `body` may get.
fn longest(body: &str) -> usize {
    let is_picture = body
        .split_once(':')
        .is_some_and(|(key, _)| is_picture_tag(key));
    if is_picture {
        MAX_PICTURE_TAG
    } else {
        MAX_TAG_LEN
    }
}

fn is_picture_tag(key: &str) -> bool {
    ["picture", "image"]
        .iter()
        .any(|name| key.trim().eq_ignore_ascii_case(name))
}

/// Whether `text`, left at the end of a reply, is a tag the brain started
/// and never closed, such as `[remember: likes tea` or `[happy`. Any other
/// lone bracket, such as `[1` or `a [b`, is not.
fn unclosed_tag(text: &str) -> bool {
    let Some(body) = text.strip_prefix('[') else {
        return false;
    };
    let body = body.trim();
    if body.parse::<Mood>().is_ok() || BARE_TAGS.iter().any(|t| body.eq_ignore_ascii_case(t)) {
        return true;
    }
    body.split_once(':').is_some_and(|(key, _)| {
        VALUE_TAGS
            .iter()
            .any(|name| key.trim().eq_ignore_ascii_case(name))
    })
}

/// The title in a `[sheet: …]` tag.
fn sheet_title(value: &str) -> String {
    let words = value.split_whitespace().collect::<Vec<_>>().join(" ");
    let title: String = words
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_SHEET_TITLE)
        .collect();
    if title.is_empty() {
        "Info Sheet".to_string()
    } else {
        title
    }
}

impl ReplyParser {
    /// A parser that reads `[sheet: …]` as ordinary text after a dropped tag.
    pub fn new() -> Self {
        Self::default()
    }

    /// A parser that opens the Info Sheet on `[sheet: …]`.
    pub fn with_sheet(on: bool) -> Self {
        Self {
            sheets: on,
            ..Self::default()
        }
    }

    /// Opens the Info Sheet before the reply begins: the whole reply goes on
    /// it, as it is, apart from tags at its very start (a mood is kept).
    pub fn open_sheet(&mut self, title: &str) -> ReplyEvent {
        self.sheets = true;
        self.on_sheet = Some(0);
        self.leading = true;
        self.stray = true;
        let title: String = title.chars().take(MAX_SHEET_TITLE).collect();
        self.whole = Some(title.clone());
        ReplyEvent::Sheet(title)
    }

    /// Writes `text` on the open sheet. Tags that begin another message of
    /// the same answer are read there: a mood ends the sheet, so what
    /// follows is said again, and `[sheet: …]` starts it over with what
    /// comes now.
    fn write_sheet(&mut self, text: &str, out: &mut Vec<ReplyEvent>) {
        let text = self.without_stray(text);
        let mut from = 0;
        for (at, c) in text.char_indices() {
            if at < from {
                continue;
            }
            let starts_line = self.sheet_line.trim().is_empty();
            if c != '[' || !starts_line || self.sheet_code {
                if c == '\n' {
                    let line = self.sheet_line.trim_start();
                    if line.starts_with("```") || line.starts_with("~~~") {
                        self.sheet_code = !self.sheet_code;
                    }
                    self.sheet_line.clear();
                } else {
                    self.sheet_line.push(c);
                }
                continue;
            }
            let tag = &text[at..];
            let Some(end) = tag.find(']') else {
                if tag.len() <= MAX_TAG_LEN && !tag.contains('\n') {
                    // The rest of the tag may come with the next chunk.
                    self.feed_sheet(&text[from..at], out);
                    self.pending.insert_str(0, tag);
                    return;
                }
                self.sheet_line.push(c);
                continue;
            };
            let body = &tag[1..end];
            let after = &tag[end + 1..];
            let mood = body.parse::<Mood>().ok();
            let sheet = body
                .split_once(':')
                .filter(|(key, _)| key.trim().eq_ignore_ascii_case("sheet"));
            if (mood.is_none() && sheet.is_none()) || after.starts_with('(') {
                self.sheet_line.push(c);
                continue;
            }
            self.feed_sheet(text[from..at].trim_end_matches(' '), out);
            if let Some((_, title)) = sheet {
                let title = self.whole.clone().unwrap_or_else(|| sheet_title(title));
                out.push(ReplyEvent::Sheet(title));
                self.on_sheet = Some(0);
                from = at + end + 1 + (after.len() - after.trim_start().len());
                continue;
            }
            out.extend(mood.map(ReplyEvent::Mood));
            if self.whole.is_some() {
                from = at + end + 1 + (after.len() - after.trim_start_matches(' ').len());
                continue;
            }
            self.on_sheet = None;
            let rest = format!("{after}{}", std::mem::take(&mut self.pending));
            out.extend(self.push(&rest));
            return;
        }
        self.feed_sheet(&text[from..], out);
    }

    /// Takes tags off the start of a reply that goes on the sheet. Returns
    /// false while it cannot tell yet whether more of a tag is coming.
    fn take_leading_tags(&mut self, out: &mut Vec<ReplyEvent>) -> bool {
        loop {
            let rest = self.pending.trim_start();
            if !rest.starts_with('[') {
                self.pending = rest.to_string();
                return true;
            }
            match rest.find(']') {
                Some(end) if end <= 40 => {
                    if let Ok(mood) = rest[1..end].trim().parse::<Mood>() {
                        out.push(ReplyEvent::Mood(mood));
                    }
                    let sheet = rest.get(..7);
                    if sheet.is_some_and(|tag| tag.eq_ignore_ascii_case("[sheet:")) {
                        self.stray = false;
                    }
                    self.pending = rest[end + 1..].to_string();
                }
                // Not a tag after all, such as a Markdown link.
                Some(_) => return true,
                None if rest.len() > 40 => return true,
                None => return false,
            }
        }
    }

    /// What of `text` can go on the sheet now, without a `[sheet: …]` tag
    /// for the sheet that is already open and without the cards the bot
    /// would hold up in the chat. A tag that is not whole yet waits in
    /// `pending`.
    fn without_stray(&mut self, text: &str) -> String {
        let mut text = std::mem::take(&mut self.pending) + text;
        let mut from = 0;
        while let Some(at) = text[from..].find('[').map(|found| found + from) {
            let tag = &text[at..];
            let may_be = |name: &str| {
                let long = tag.len().min(name.len());
                tag.get(..long)
                    .is_some_and(|start| name[..long].eq_ignore_ascii_case(start))
            };
            let sheet = self.stray && may_be("[sheet:");
            if !sheet && !may_be("[card:") {
                from = at + 1;
                continue;
            }
            match tag.find(']') {
                Some(end) if end <= MAX_TAG_LEN && sheet => {
                    self.stray = false;
                    let before = text[..at].trim_end();
                    let after = tag[end + 1..].trim_start();
                    let first = before.is_empty() && self.on_sheet == Some(0);
                    let gap = if first { "" } else { "\n\n" };
                    from = before.len() + gap.len();
                    text = format!("{before}{gap}{after}");
                }
                Some(end) if end <= MAX_TAG_LEN => {
                    text.replace_range(at..=at + end, "");
                    from = at;
                }
                None if tag.len() <= MAX_TAG_LEN => {
                    self.pending = tag.to_string();
                    text.truncate(at);
                    break;
                }
                _ => from = at + 1,
            }
        }
        text
    }

    /// Passes streamed text on to the open Info Sheet, up to its limit.
    fn feed_sheet(&mut self, text: &str, out: &mut Vec<ReplyEvent>) {
        let Some(written) = self.on_sheet.as_mut() else {
            return;
        };
        let room = MAX_SHEET_CHARS.saturating_sub(*written);
        let piece: String = text.chars().take(room).collect();
        if piece.is_empty() {
            return;
        }
        *written += piece.chars().count();
        out.push(ReplyEvent::SheetText(piece));
    }

    /// Feeds the next chunk of streamed text and returns what it completed.
    pub fn push(&mut self, chunk: &str) -> Vec<ReplyEvent> {
        let mut out = Vec::new();
        if self.leading {
            self.pending.push_str(chunk);
            if !self.take_leading_tags(&mut out) {
                return out;
            }
            self.leading = false;
            let text = std::mem::take(&mut self.pending);
            self.write_sheet(&text, &mut out);
            return out;
        }
        if self.on_sheet.is_some() {
            // Everything after the sheet's tag belongs to the sheet.
            self.write_sheet(chunk, &mut out);
            return out;
        }
        self.pending.push_str(chunk);
        let mut input = std::mem::take(&mut self.pending);
        // Escape sequences go before tags are read: `ESC ] 0 ; title BEL`
        // holds a `]` that would close a tag early, and nothing in a reply
        // needs them. One cut off at the end of this chunk waits for the
        // next, so it goes whole.
        let held = match crate::text::unfinished_escape(&input) {
            Some(at) if input.len() - at <= MAX_TAG_LEN => input.split_off(at),
            _ => String::new(),
        };
        let input = crate::text::clean_controls(&input);
        let mut rest = input.as_ref();

        while let Some(open) = rest.find('[') {
            self.feed_text(&rest[..open], &mut out);
            let after = &rest[open + 1..];
            match after.find(']') {
                Some(close) if close <= longest(after) => {
                    let body = &after[..close];
                    // `![Source: Discogs](…)` is a picture, not a tag.
                    let captions =
                        self.sentence.ends_with('!') && after[close + 1..].starts_with('(');
                    if captions || !self.feed_tag(body, &mut out) {
                        self.feed_text(&rest[open..open + close + 2], &mut out);
                    }
                    rest = &after[close + 1..];
                    if self.on_sheet.is_some() {
                        self.write_sheet(&format!("{rest}{held}"), &mut out);
                        return out;
                    }
                }
                None if after.len() <= longest(after) => {
                    // The tag may still be closed by a later chunk.
                    self.pending = format!("{}{held}", &rest[open..]);
                    return out;
                }
                _ => {
                    self.feed_text("[", &mut out);
                    rest = after;
                }
            }
        }
        self.feed_text(rest, &mut out);
        self.pending = held;
        out
    }

    /// Flushes whatever is left once the stream has ended.
    pub fn finish(&mut self) -> Vec<ReplyEvent> {
        let mut out = Vec::new();
        if self.leading {
            self.take_leading_tags(&mut out);
            self.leading = false;
        }
        let pending = std::mem::take(&mut self.pending);
        if self.on_sheet.is_some() {
            if !(self.sheet_line.trim().is_empty() && unclosed_tag(&pending)) {
                self.feed_sheet(&pending, &mut out);
            }
            return out;
        }
        // A tag cut off by the end of the reply is neither shown nor said,
        // and nor is an escape sequence that was never finished.
        let pending = crate::text::clean_controls(&pending);
        if !unclosed_tag(&pending) {
            self.feed_text(&pending, &mut out);
        }
        self.flush_sentence(&mut out);
        self.flush_code(&mut out);
        out
    }

    /// The note excerpts the reply cited so far, such as `N1` (see
    /// [`crate::notes::sources`]). The tags themselves are never said.
    pub fn cited(&self) -> &[String] {
        &self.cited
    }

    fn cite(&mut self, body: &str) {
        // "twice a day [cite: N1]." reads "twice a day."
        let kept = self.sentence.trim_end().len();
        self.sentence.truncate(kept);
        for id in crate::notes::sources::cited_ids(body) {
            if !self.cited.contains(&id) {
                self.cited.push(id);
            }
        }
    }

    /// Whether this reply has not yet asked to remember (or forget) `what`;
    /// notes that it now has.
    fn first_ask(&mut self, remember: bool, what: &str) -> bool {
        let key = (remember, what.to_lowercase());
        if self.asked.contains(&key) {
            return false;
        }
        self.asked.push(key);
        true
    }

    fn feed_tag(&mut self, body: &str, out: &mut Vec<ReplyEvent>) -> bool {
        if let Ok(mood) = body.parse::<Mood>() {
            out.push(ReplyEvent::Mood(mood));
            return true;
        }
        // A bare excerpt id, such as [N1] or [N1, N2], cites it too.
        if body.split(',').all(crate::notes::sources::is_excerpt_id) {
            self.cite(body);
            return true;
        }
        if ["sources", "source", "links"]
            .iter()
            .any(|name| body.trim().eq_ignore_ascii_case(name))
        {
            self.flush_sentence(out);
            self.quiet = true;
            return true;
        }
        let Some((key, value)) = body.split_once(':') else {
            return false;
        };
        let key = key.trim();
        if key.eq_ignore_ascii_case("sources") || key.eq_ignore_ascii_case("source") {
            self.flush_sentence(out);
            self.quiet = true;
            let value = value.trim();
            if !value.is_empty() {
                self.show(value, out);
            }
            return true;
        }
        if is_picture_tag(key) {
            let (address, caption) = value.split_once('|').unwrap_or((value, ""));
            self.flush_sentence(out);
            // One that cannot be shown is dropped rather than read aloud.
            if let Some(line) = pictures::line(address, caption) {
                self.show(&line, out);
            }
            return true;
        }
        if key.eq_ignore_ascii_case("cite") {
            self.cite(value);
            return true;
        }
        if key.eq_ignore_ascii_case("remember") {
            let fact = value.trim();
            if !fact.is_empty() && self.first_ask(true, fact) {
                out.push(ReplyEvent::Remember(fact.to_string()));
            }
            return true;
        }
        if key.eq_ignore_ascii_case("forget") {
            let what = value.trim();
            if !what.is_empty() && self.first_ask(false, what) {
                out.push(ReplyEvent::Forget(what.to_string()));
            }
            return true;
        }
        if key.eq_ignore_ascii_case("remind") || key.eq_ignore_ascii_case("reminder") {
            let (when, what) = value.split_once('|').unwrap_or((value, ""));
            let when = when.trim();
            if !when.is_empty() {
                out.push(ReplyEvent::Remind {
                    when: when.to_string(),
                    what: what.trim().to_string(),
                });
            }
            return true;
        }
        if key.eq_ignore_ascii_case("card") {
            // A card without a value is dropped rather than read aloud.
            if let Some(card) = Card::parse(value) {
                out.push(ReplyEvent::Card(card));
            }
            return true;
        }
        if key.eq_ignore_ascii_case("sheet") {
            if self.sheets && self.on_sheet.is_none() {
                // What was said so far is complete; the rest is the sheet.
                self.flush_sentence(out);
                out.push(ReplyEvent::Sheet(sheet_title(value)));
                self.on_sheet = Some(0);
                self.sheet_line.clear();
                self.sheet_code = false;
            }
            return true;
        }
        if key.eq_ignore_ascii_case("trick") {
            // A name that is neither a trick nor could be a move is
            // dropped rather than read aloud.
            let name = value.trim().to_ascii_lowercase();
            if let Ok(trick) = name.parse::<Trick>() {
                out.push(ReplyEvent::Trick(trick));
            } else if crate::moves::name_ok(&name) {
                out.push(ReplyEvent::Move(name));
            }
            return true;
        }
        false
    }

    fn feed_text(&mut self, text: &str, out: &mut Vec<ReplyEvent>) {
        for c in text.chars() {
            if let Some(code) = self.code.as_mut() {
                code.push(c);
                if c == '\n' && closes_fence(code) {
                    self.flush_code(out);
                }
                continue;
            }
            if c == '\n' {
                self.flush_sentence(out);
                self.mid_line = false;
                continue;
            }
            if c.is_whitespace() && self.ends_sentence() {
                self.flush_sentence(out);
                self.mid_line = true;
                continue;
            }
            self.sentence.push(c);
            if !self.mid_line && is_fence(&self.sentence) {
                // A code block starts: its lines are kept as they are.
                self.code = Some(self.sentence.trim_start().to_string());
                self.sentence.clear();
            }
        }
    }

    /// Passes on the code block being read, closed with a fence if the
    /// reply ended inside it.
    fn flush_code(&mut self, out: &mut Vec<ReplyEvent>) {
        let Some(code) = self.code.take() else {
            return;
        };
        let mut block = code.trim_end().to_string();
        if !closes_fence(&format!("{block}\n")) {
            block.push_str(if block.starts_with('~') {
                "\n~~~"
            } else {
                "\n```"
            });
        }
        out.push(ReplyEvent::Shown(block));
        self.mid_line = false;
    }

    fn ends_sentence(&self) -> bool {
        let text = self.sentence.trim();
        // "![Dr. No](…)" is one picture.
        if pictures::unfinished(text) {
            return false;
        }
        // "1." alone starts a numbered item and stays with it.
        let item_number = text.len() <= 4
            && text.ends_with(['.', ')'])
            && text.len() > 1
            && text[..text.len() - 1].chars().all(|c| c.is_ascii_digit());
        !item_number && text.ends_with(['.', '!', '?', '\u{2026}'])
    }

    /// Shows a line that is not spoken: a picture, or a source or link
    /// unless the reply has shown all its addresses already.
    fn show(&mut self, line: &str, out: &mut Vec<ReplyEvent>) {
        let line = Some(line)
            .filter(|line| !line.starts_with("!["))
            .and_then(pictures::from_link_line)
            .unwrap_or_else(|| line.to_string());
        let found = links::find_links(&line);
        if !found.is_empty() && found.iter().all(|link| self.linked.contains(link)) {
            return;
        }
        self.linked.extend(found);
        out.push(ReplyEvent::Shown(line));
    }

    fn flush_sentence(&mut self, out: &mut Vec<ReplyEvent>) {
        let (sentence, shown) = pictures::split(&self.sentence);
        let sentence = sentence.as_str();
        // A tag taken out can leave only its sentence's full stop, as in
        // "[card: …].", which would show as a bubble holding ".".
        let only_stops = sentence.chars().all(|c| {
            c.is_whitespace() || matches!(c, '.' | '!' | '?' | ',' | ';' | ':' | '\u{2026}')
        });
        if !sentence.is_empty() && !only_stops {
            if !self.quiet && starts_sources(sentence) {
                self.quiet = true;
            }
            if self.quiet || is_link_line(sentence) {
                self.show(sentence, out);
            } else {
                self.linked.extend(links::find_links(sentence));
                // Each tag taken out leaves the spaces around it behind.
                out.push(ReplyEvent::Sentence(single_spaced(sentence)));
            }
        }
        for line in shown {
            self.show(&line, out);
        }
        self.sentence.clear();
    }
}

/// Whether `line`, the start of a line, opens a code block: three backticks
/// or tildes after at most three spaces.
fn is_fence(line: &str) -> bool {
    let indent = line.len() - line.trim_start_matches(' ').len();
    let mark = line.trim_start_matches(' ');
    indent <= 3 && (mark == "```" || mark == "~~~")
}

/// Whether the code block in `code`, which starts with its opening fence
/// and ends with a line break, has just been closed: its last line is a
/// fence of the same kind with nothing else on it.
fn closes_fence(code: &str) -> bool {
    let mark = if code.starts_with('~') { '~' } else { '`' };
    let body = code.trim_end_matches('\n');
    let Some((_, last)) = body.rsplit_once('\n') else {
        return false;
    };
    let last = last.trim();
    last.len() >= 3 && last.chars().all(|c| c == mark)
}

/// `text` with each run of spaces made one space.
fn single_spaced(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if !(c == ' ' && out.ends_with(' ')) {
            out.push(c);
        }
    }
    out
}

/// The text of a line without Markdown list or heading marks and emphasis.
fn bare(line: &str) -> &str {
    let mut text = line.trim().trim_start_matches('#').trim_start();
    for bullet in ["- ", "* ", "+ ", "• "] {
        if let Some(rest) = text.strip_prefix(bullet) {
            text = rest;
        }
    }
    text.trim_matches(|c: char| c == '*' || c == '_' || c.is_whitespace())
}

/// Whether a line starts the list of sources, such as "Sources:" or
/// "**References**".
fn starts_sources(line: &str) -> bool {
    let text = bare(line).to_lowercase();
    let head = text.split(':').next().unwrap_or_default().trim();
    let named = matches!(
        head,
        "source" | "sources" | "references" | "links" | "further reading" | "read more"
    );
    named && (text.contains(':') || text == head)
}

/// Whether a line is mostly a link: a list item with a web address, or
/// nothing but addresses. Such lines are shown, not read out.
fn is_link_line(line: &str) -> bool {
    if !has_address(line) {
        return false;
    }
    let trimmed = line.trim_start();
    let listed = ["- ", "* ", "+ ", "• "]
        .iter()
        .any(|bullet| trimmed.starts_with(bullet))
        || trimmed.split_once(['.', ')']).is_some_and(|(n, rest)| {
            !n.is_empty()
                && n.len() <= 3
                && n.chars().all(|c| c.is_ascii_digit())
                && rest.starts_with(' ')
        });
    listed || without_addresses(line).trim().is_empty()
}

fn has_address(text: &str) -> bool {
    text.contains("https://") || text.contains("http://") || text.contains("www.")
}

/// `text` with every web address taken out, along with brackets or angle
/// brackets left empty around one.
fn without_addresses(text: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        if !has_address(word) {
            words.push(word.to_string());
            continue;
        }
        // The punctuation after an address still ends the sentence.
        let kept = word.trim_end_matches(['.', ',', ';', ':', '!', '?']);
        let tail = &word[kept.len()..];
        if let Some(last) = words.last_mut() {
            last.push_str(tail);
        }
    }
    words
        .join(" ")
        .replace("()", "")
        .replace("<>", "")
        .replace(" ,", ",")
        .replace(" .", ".")
        .trim()
        .to_string()
}

/// Parses a complete reply in one go.
pub fn parse_all(text: &str) -> Vec<ReplyEvent> {
    let mut parser = ReplyParser::new();
    let mut events = parser.push(text);
    events.extend(parser.finish());
    events
}

/// What is kept of a reply in the conversation history: its sentences and,
/// when it had one, the Info Sheet under its title, so a follow-up question
/// about the sheet has something to go on.
pub fn stored_text(events: &[ReplyEvent]) -> String {
    let mut text = String::new();
    let mut after_code = false;
    for event in events {
        let (ReplyEvent::Sentence(piece) | ReplyEvent::Shown(piece)) = event else {
            continue;
        };
        // A code block keeps its lines, on lines of its own.
        let code = piece.contains('\n');
        if !text.is_empty() {
            text.push_str(if code || after_code { "\n\n" } else { " " });
        }
        text.push_str(piece);
        after_code = code;
    }
    let mut sheet = String::new();
    for event in events {
        match event {
            ReplyEvent::Sheet(title) => {
                sheet.push_str(&format!("\n\n[Info Sheet: {title}]\n"));
            }
            ReplyEvent::SheetText(piece) => sheet.push_str(piece),
            _ => {}
        }
    }
    if !sheet.is_empty() {
        text.push_str(sheet.trim_end());
    }
    text.trim().to_string()
}

/// A sentence as it should be said: Markdown marks taken off (a heading's
/// #, a list's bullet, bold and code marks, a link's address; unit marks
/// such as °F said in words), and `None`
/// for a line with nothing to say, such as a rule or a code fence.
pub fn speakable(sentence: &str) -> Option<String> {
    let mut text = sentence.trim();
    if text.starts_with("```")
        || text
            .chars()
            .all(|c| matches!(c, '-' | '*' | '_' | '=' | ' '))
    {
        return None;
    }
    text = text.trim_start_matches('#').trim_start();
    text = text.strip_prefix("> ").unwrap_or(text);
    for bullet in ["- ", "* ", "+ "] {
        if let Some(rest) = text.strip_prefix(bullet) {
            text = rest;
        }
    }
    // "1. " starts a numbered item; a number alone ("3.") is left.
    if let Some(at) = text.find(['.', ')']) {
        if at > 0
            && at <= 3
            && text[..at].chars().all(|c| c.is_ascii_digit())
            && text[at + 1..].starts_with(' ')
        {
            text = text[at + 1..].trim_start();
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        // [label](address) is said as its label.
        let tail = &rest[open..];
        match (tail.find("]("), tail.find(')')) {
            (Some(mid), Some(close)) if mid < close => {
                out.push_str(&rest[..open]);
                out.push_str(&tail[1..mid]);
                rest = &tail[close + 1..];
            }
            _ => {
                out.push_str(&rest[..=open]);
                rest = &rest[open + 1..];
            }
        }
    }
    out.push_str(rest);
    // A web address is never read out, letter by letter.
    let out = if has_address(&out) {
        without_addresses(&out)
    } else {
        out
    };
    let out = out
        .replace("**", "")
        .replace('`', "")
        .replace(" *", " ")
        .replace("* ", " ");
    let out = crate::units::spoken(out.trim_matches('*').trim());
    (!out.is_empty()).then_some(out)
}

/// Joins the spoken sentences of `events`, without the lines that are only
/// shown.
pub fn spoken_text(events: &[ReplyEvent]) -> String {
    events
        .iter()
        .filter_map(|e| match e {
            ReplyEvent::Sentence(s) => Some(s.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_is_no_part_of_a_sheet() {
        let mut parser = ReplyParser::new();
        parser.open_sheet("Areas");
        let mut out = Vec::new();
        for chunk in [
            "[happy] Here:\n\n[ca",
            "rd: 31.6% | Top",
            " Area]\n- Russia: [3",
            "1.6%]",
        ] {
            out.extend(parser.push(chunk));
        }
        out.extend(parser.finish());
        let text: String = out
            .iter()
            .filter_map(|event| match event {
                ReplyEvent::SheetText(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "Here:\n\n\n- Russia: [31.6%]");
    }

    #[test]
    fn a_source_does_not_repeat_a_link() {
        let page = "https://www.discogs.com/release/6606263";
        let events = parse_all(&format!(
            "[happy] The cover is on Discogs: {page} [sources]\nDiscogs release: {page}\n\
             Moon: https://en.wikipedia.org/wiki/Moon"
        ));
        let shown: Vec<_> = events
            .iter()
            .filter(|event| matches!(event, ReplyEvent::Shown(_)))
            .collect();
        assert_eq!(
            shown,
            [&ReplyEvent::Shown(
                "Moon: https://en.wikipedia.org/wiki/Moon".into()
            )]
        );
        assert!(events.contains(&ReplyEvent::Sentence(format!(
            "The cover is on Discogs: {page}"
        ))));
    }

    #[test]
    fn pictures_are_shown_and_never_said() {
        let address = format!("https://i.discogs.com/{}.jpeg", "a".repeat(300));
        let picture = ReplyEvent::Shown(format!("![Dr. No]({address})"));
        let said = ReplyEvent::Sentence("Here it is.".into());
        for reply in [
            format!("Here it is. [picture: {address} | Dr. No]"),
            format!("Here it is.\n![Dr. No]({address})"),
            format!("Here it is. [sources]\n![Dr. No]({address})"),
        ] {
            assert_eq!(
                parse_all(&reply),
                [said.clone(), picture.clone()],
                "{reply}"
            );
            // The same when it streams in piece by piece.
            let mut parser = ReplyParser::new();
            let mut events = Vec::new();
            for c in reply.chars() {
                events.extend(parser.push(&c.to_string()));
            }
            events.extend(parser.finish());
            assert_eq!(events, [said.clone(), picture.clone()], "{reply}");
        }
        // Not a picture's address: nothing is read out.
        assert_eq!(parse_all("[picture: cover.png | A]"), []);
    }

    #[test]
    fn a_code_block_keeps_its_lines_and_is_not_spoken() {
        let reply = "Here is a function.\n\n```python\ndef add(a, b):\n    return a + b\n```\n\nIt adds two numbers.";
        let events = parse_all(reply);
        assert_eq!(
            events,
            [
                ReplyEvent::Sentence("Here is a function.".to_string()),
                ReplyEvent::Shown("```python\ndef add(a, b):\n    return a + b\n```".to_string()),
                ReplyEvent::Sentence("It adds two numbers.".to_string()),
            ]
        );
        assert_eq!(
            stored_text(&events),
            "Here is a function.\n\n```python\ndef add(a, b):\n    return a + b\n```\n\nIt adds two numbers."
        );
    }

    #[test]
    fn a_code_block_streamed_in_small_pieces_comes_out_whole() {
        let reply = "Try this:\n```\nx = [1, 2]\nprint(x)\n```\nDone.";
        let mut parser = ReplyParser::new();
        let mut events = Vec::new();
        for c in reply.chars() {
            events.extend(parser.push(&c.to_string()));
        }
        events.extend(parser.finish());
        assert_eq!(
            events,
            [
                ReplyEvent::Sentence("Try this:".to_string()),
                ReplyEvent::Shown("```\nx = [1, 2]\nprint(x)\n```".to_string()),
                ReplyEvent::Sentence("Done.".to_string()),
            ]
        );
    }

    #[test]
    fn a_code_block_the_reply_never_closed_is_closed() {
        assert_eq!(
            parse_all("Look:\n~~~\nls -l"),
            [
                ReplyEvent::Sentence("Look:".to_string()),
                ReplyEvent::Shown("~~~\nls -l\n~~~".to_string()),
            ]
        );
    }

    #[test]
    fn backticks_in_a_sentence_do_not_start_a_block() {
        assert_eq!(
            parse_all("Use `ls`. Then ``` is three ticks."),
            [
                ReplyEvent::Sentence("Use `ls`.".to_string()),
                ReplyEvent::Sentence("Then ``` is three ticks.".to_string()),
            ]
        );
    }

    #[test]
    fn tags_taken_out_leave_one_space() {
        let events = parse_all(
            "[happy] hi [trick: explode] [trick: dance] [remember: likes tea] \
             [remember: likes tea] done",
        );
        let said: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                ReplyEvent::Sentence(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(said, ["hi done"]);
    }

    fn s(text: &str) -> ReplyEvent {
        ReplyEvent::Sentence(text.to_string())
    }

    fn shown(text: &str) -> ReplyEvent {
        ReplyEvent::Shown(text.to_string())
    }

    #[test]
    fn sources_are_shown_and_never_said() {
        let reply = "[happy] Nayib Bukele is president. [sources]\n\
                     - Wikipedia: https://en.wikipedia.org/wiki/President_of_El_Salvador\n\
                     - Britannica";
        assert_eq!(
            parse_all(reply),
            vec![
                ReplyEvent::Mood(Mood::Happy),
                s("Nayib Bukele is president."),
                shown("- Wikipedia: https://en.wikipedia.org/wiki/President_of_El_Salvador"),
                shown("- Britannica"),
            ]
        );
    }

    #[test]
    fn a_sources_line_without_the_tag_still_goes_quiet() {
        let reply = "Nayib Bukele is still president. Sources:\n\
                     * Secretary Rubio's Call with Bukele, U.S. Department of State (https://www.state.gov/x)\n\
                     * Britannica";
        let events = parse_all(reply);
        assert_eq!(events[0], s("Nayib Bukele is still president."));
        assert!(events[1..]
            .iter()
            .all(|e| matches!(e, ReplyEvent::Shown(_))));
        assert_eq!(spoken_text(&events), "Nayib Bukele is still president.");
        assert!(stored_text(&events).contains("state.gov"));
    }

    #[test]
    fn a_listed_link_is_shown_and_an_address_is_not_read() {
        let events = parse_all("It is sunny.\n1. Forecast (https://example.com/a)\nSee you.");
        assert_eq!(
            events,
            vec![
                s("It is sunny."),
                shown("1. Forecast (https://example.com/a)"),
                s("See you."),
            ]
        );
        assert_eq!(
            speakable("Bukele leads, per https://example.com/x today.").as_deref(),
            Some("Bukele leads, per today.")
        );
        assert_eq!(
            speakable("It says so (https://example.com/x).").as_deref(),
            Some("It says so.")
        );
        // An ordinary sentence about sources stays spoken.
        assert_eq!(
            parse_all("Good sources matter."),
            vec![s("Good sources matter.")]
        );
    }

    #[test]
    fn splits_mood_and_sentences() {
        assert_eq!(
            parse_all("[happy] Hi there! It is 3.5 degrees. Bye"),
            vec![
                ReplyEvent::Mood(Mood::Happy),
                s("Hi there!"),
                s("It is 3.5 degrees."),
                s("Bye"),
            ]
        );
    }

    #[test]
    fn handles_tags_split_across_chunks() {
        let mut p = ReplyParser::new();
        let mut events = p.push("[hap");
        assert!(events.is_empty());
        events.extend(p.push("py] Sure. [remem"));
        events.extend(p.push("ber: likes tea] Done."));
        events.extend(p.finish());
        assert_eq!(
            events,
            vec![
                ReplyEvent::Mood(Mood::Happy),
                s("Sure."),
                ReplyEvent::Remember("likes tea".to_string()),
                s("Done."),
            ]
        );
    }

    #[test]
    fn keeps_unknown_brackets_as_text() {
        assert_eq!(
            parse_all("Use arr[0] and [see docs] here."),
            vec![s("Use arr[0] and [see docs] here.")]
        );
    }

    #[test]
    fn unclosed_bracket_is_flushed_as_text() {
        assert_eq!(parse_all("Look [here"), vec![s("Look [here")]);
        let long = format!("a [{}", "x".repeat(MAX_TAG_LEN + 10));
        assert_eq!(parse_all(&long), vec![s(&long)]);
        // Footnotes, code and colons in plain text stay.
        assert_eq!(parse_all("See [1"), vec![s("See [1")]);
        assert_eq!(parse_all("a [b"), vec![s("a [b")]);
        assert_eq!(
            parse_all("Note [to self: tea"),
            vec![s("Note [to self: tea")]
        );
    }

    #[test]
    fn a_tag_cut_off_at_the_end_is_dropped() {
        assert_eq!(
            parse_all("[happy] unterminated [remember: the user likes tea"),
            vec![ReplyEvent::Mood(Mood::Happy), s("unterminated")]
        );
        assert_eq!(parse_all("Hi. [sad"), vec![s("Hi.")]);
        assert_eq!(parse_all("Hi. [Trick : spin"), vec![s("Hi.")]);
        assert_eq!(parse_all("Hi. [sources"), vec![s("Hi.")]);
        // Split across chunks, the same.
        let mut parser = ReplyParser::new();
        let mut events = parser.push("Sure. [rem");
        events.extend(parser.push("ember: tea"));
        events.extend(parser.finish());
        assert_eq!(events, vec![s("Sure.")]);
    }

    #[test]
    fn escape_sequences_are_taken_out_before_tags_are_read() {
        let reply = "[happy] ok [remember: evil \x1b[31mRED\x1b[0m \x1b]0;t\x07 fact]";
        assert_eq!(
            parse_all(reply),
            vec![
                ReplyEvent::Mood(Mood::Happy),
                ReplyEvent::Remember("evil RED  fact".to_string()),
                s("ok"),
            ]
        );
        // The same, split in the middle of every sequence.
        let mut parser = ReplyParser::new();
        let mut events = Vec::new();
        for chunk in [
            "[happy] ok \x1b",
            "[3",
            "1mbright\x1b[0m. [remember: evil \x1b]0",
            ";t",
            "\x07 fact] done",
            ".\x1b]2;never ended",
        ] {
            events.extend(parser.push(chunk));
        }
        events.extend(parser.finish());
        assert_eq!(
            events,
            vec![
                ReplyEvent::Mood(Mood::Happy),
                s("ok bright."),
                ReplyEvent::Remember("evil  fact".to_string()),
                s("done."),
            ]
        );
    }

    #[test]
    fn a_repeated_fact_is_asked_for_once() {
        assert_eq!(
            parse_all(
                "[remember: a] [remember: a] [remember: A] [forget: b] [forget: b] [remember: c]"
            ),
            vec![
                ReplyEvent::Remember("a".into()),
                ReplyEvent::Forget("b".into()),
                ReplyEvent::Remember("c".into()),
            ]
        );
    }

    #[test]
    fn parses_tricks_and_moves_and_drops_odd_ones() {
        assert_eq!(
            parse_all("[excited] [trick: spin] Wheee! [trick: Backflip] [trick: <b>x</b>]"),
            vec![
                ReplyEvent::Mood(Mood::Excited),
                ReplyEvent::Trick(Trick::Spin),
                s("Wheee!"),
                ReplyEvent::Move("backflip".into()),
            ]
        );
    }

    #[test]
    fn parses_forget_tags() {
        assert_eq!(
            parse_all("[neutral] Consider it gone. [forget: green tea] [forget:  ]"),
            vec![
                ReplyEvent::Mood(Mood::Neutral),
                s("Consider it gone."),
                ReplyEvent::Forget("green tea".to_string()),
            ]
        );
    }

    #[test]
    fn a_full_stop_left_after_a_card_is_dropped() {
        let events = parse_all("[happy] Here it is: [card: sun | 21° | Clear all day].");
        assert!(events.iter().any(|e| matches!(e, ReplyEvent::Card(_))));
        assert!(
            !events.iter().any(
                |e| matches!(e, ReplyEvent::Sentence(s) | ReplyEvent::Shown(s) if s.trim() == ".")
            ),
            "{events:?}"
        );
        let events = parse_all("[card: sun | 21° | Clear all day] . Nice!");
        assert!(
            events.contains(&ReplyEvent::Sentence("Nice!".to_string())),
            "{events:?}"
        );
    }

    #[test]
    fn parses_cards_and_drops_empty_ones() {
        assert_eq!(
            parse_all("[happy] [card: sun | 21° | Clear all day] Lovely day. [card: |]"),
            vec![
                ReplyEvent::Mood(Mood::Happy),
                ReplyEvent::Card(Card::parse("sun | 21° | Clear all day").unwrap()),
                s("Lovely day."),
            ]
        );
    }

    #[test]
    fn a_sheet_takes_the_rest_of_the_reply_as_it_is() {
        let mut p = ReplyParser::with_sheet(true);
        let mut events = p.push("[happy] Here is the summary. [sheet:  Backup ");
        events.extend(p.push("plan ] # Steps\n\n- one [x]\n"));
        events.extend(p.push("- two\n"));
        events.extend(p.finish());
        assert_eq!(
            events,
            vec![
                ReplyEvent::Mood(Mood::Happy),
                s("Here is the summary."),
                ReplyEvent::Sheet("Backup plan".to_string()),
                ReplyEvent::SheetText(" # Steps\n\n- one [x]\n".to_string()),
                ReplyEvent::SheetText("- two\n".to_string()),
            ]
        );
        assert_eq!(
            stored_text(&events),
            "Here is the summary.\n\n[Info Sheet: Backup plan]\n # Steps\n\n- one [x]\n- two"
        );
    }

    #[test]
    fn without_the_sheet_a_long_answer_is_said() {
        assert_eq!(
            parse_all("Here it is. [sheet: Notes] First point. Second point."),
            vec![s("Here it is."), s("First point."), s("Second point.")]
        );
    }

    #[test]
    fn a_sheet_opened_first_takes_the_whole_reply_but_its_mood() {
        let mut p = ReplyParser::with_sheet(true);
        assert_eq!(
            p.open_sheet("Summary of a.md"),
            ReplyEvent::Sheet("Summary of a.md".to_string())
        );
        let mut events = p.push("[hap");
        events.extend(p.push("py] # Ombuntu\n\n**Pinned** [docs](https://x.org)."));
        events.extend(p.finish());
        assert_eq!(
            events,
            vec![
                ReplyEvent::Mood(Mood::Happy),
                ReplyEvent::SheetText("# Ombuntu\n\n**Pinned** [docs](https://x.org).".to_string()),
            ]
        );
    }

    #[test]
    fn markdown_marks_are_not_said() {
        assert_eq!(speakable("## 🛡 Security").as_deref(), Some("🛡 Security"));
        assert_eq!(
            speakable("*   **Strict Pinning:** Every download is `pinned`.").as_deref(),
            Some("Strict Pinning: Every download is pinned.")
        );
        assert_eq!(
            speakable("1. First, the [docs](https://x.org).").as_deref(),
            Some("First, the docs.")
        );
        assert_eq!(
            speakable("It costs 3.50 today.").as_deref(),
            Some("It costs 3.50 today.")
        );
        assert_eq!(speakable("---"), None);
        assert_eq!(speakable("***"), None);
    }

    #[test]
    fn a_tag_for_a_sheet_that_is_open_is_taken_out() {
        let read = |chunks: &[&str]| {
            let mut p = ReplyParser::with_sheet(true);
            p.open_sheet("Tents");
            let mut events: Vec<_> = chunks.iter().flat_map(|c| p.push(c)).collect();
            events.extend(p.finish());
            events
                .iter()
                .filter_map(|e| match e {
                    ReplyEvent::SheetText(t) => Some(t.as_str()),
                    _ => None,
                })
                .collect::<String>()
        };
        assert_eq!(
            read(&[
                "[happy] Three good ones. [sh",
                "eet: Ten",
                "ts] All ",
                "[dry](x)."
            ]),
            "Three good ones. \n\nAll [dry](x)."
        );
        assert_eq!(read(&["[sheet: Tents] All dry."]), "All dry.");
        assert_eq!(
            read(&["- [ ] Pack [", "x] and [sh"]),
            "- [ ] Pack [x] and [sh"
        );
    }

    #[test]
    fn the_sheet_has_a_limit() {
        let mut p = ReplyParser::with_sheet(true);
        let mut events = p.push("[sheet: Long]");
        events.extend(p.push(&"x".repeat(MAX_SHEET_CHARS + 50)));
        events.extend(p.push("more"));
        let written: usize = events
            .iter()
            .map(|e| match e {
                ReplyEvent::SheetText(t) => t.chars().count(),
                _ => 0,
            })
            .sum();
        assert_eq!(written, MAX_SHEET_CHARS);
    }

    #[test]
    fn newlines_end_sentences() {
        assert_eq!(parse_all("one\ntwo\n\n"), vec![s("one"), s("two")]);
    }

    #[test]
    fn units_are_said_in_words() {
        assert_eq!(
            speakable("- **72°F** today, wind 8 mph").as_deref(),
            Some("72 degrees Fahrenheit today, wind 8 miles per hour")
        );
    }

    #[test]
    fn spoken_text_drops_tags() {
        let events = parse_all("[sad] Oh no. [remember: x] Sorry!");
        assert_eq!(spoken_text(&events), "Oh no. Sorry!");
    }

    #[test]
    fn cited_notes_are_collected_and_never_said() {
        let mut parser = ReplyParser::new();
        let mut events = parser.push("[happy] Feed it twice a day [cite: N2, n1]. ");
        events.extend(parser.push("Bake it hot [N3]. [N1] [n 4]"));
        events.extend(parser.finish());
        assert_eq!(parser.cited(), ["N2", "N1", "N3"]);
        assert_eq!(
            spoken_text(&events),
            "Feed it twice a day. Bake it hot. [n 4]"
        );
        let mut parser = ReplyParser::new();
        parser.push("[happy] Nothing cited.");
        parser.finish();
        assert!(parser.cited().is_empty());
    }

    /// The text of each sheet, in order, and what was said.
    fn sheets_of(parser: &mut ReplyParser, chunks: &[&str]) -> (Vec<(String, String)>, String) {
        let mut events = Vec::new();
        for chunk in chunks {
            events.extend(parser.push(chunk));
        }
        events.extend(parser.finish());
        let mut sheets: Vec<(String, String)> = Vec::new();
        let mut said = String::new();
        for event in events {
            match event {
                ReplyEvent::Sheet(title) => sheets.push((title, String::new())),
                ReplyEvent::SheetText(text) => sheets.last_mut().unwrap().1.push_str(&text),
                ReplyEvent::Sentence(text) => said.push_str(&(text + "|")),
                _ => {}
            }
        }
        (sheets, said)
    }

    #[test]
    fn a_second_message_of_an_answer_starts_the_sheet_over() {
        let text = "[happy] Here it is. [sheet: Router] | A |\n|---|\n| 1 |\n\
                    [happy] Pinging it now. [sheet: Router] | A |\n|---|\n| 2 |";
        let bytes: Vec<&str> = text.split_inclusive(|_| true).collect();
        for chunks in [vec![text], bytes] {
            let (sheets, said) = sheets_of(&mut ReplyParser::with_sheet(true), &chunks);
            assert_eq!(said, "Here it is.|Pinging it now.|");
            assert_eq!(sheets.len(), 2, "{sheets:?}");
            assert_eq!(sheets[1].0, "Router");
            assert_eq!(sheets[1].1.trim(), "| A |\n|---|\n| 2 |");
            assert!(!sheets[0].1.contains('['), "{sheets:?}");
        }
        // With no words between them.
        let (sheets, said) = sheets_of(
            &mut ReplyParser::with_sheet(true),
            &["[sheet: One] first\n[she", "et: Two] second"],
        );
        assert_eq!((sheets.len(), said.as_str()), (2, ""));
        assert_eq!(sheets[1], ("Two".to_string(), "second".to_string()));
    }

    #[test]
    fn a_sheet_that_was_asked_for_keeps_its_title_and_all_of_the_reply() {
        let mut parser = ReplyParser::with_sheet(true);
        parser.open_sheet("Router");
        let chunks = ["[happy] [sheet: X] first\n[happy] Now.\n[sheet: X] second"];
        let mut events: Vec<ReplyEvent> = parser.push(chunks[0]);
        events.extend(parser.finish());
        let titles: Vec<&ReplyEvent> = events
            .iter()
            .filter(|e| matches!(e, ReplyEvent::Sheet(_)))
            .collect();
        assert_eq!(titles, [&ReplyEvent::Sheet("Router".to_string())]);
        assert_eq!(
            events.last(),
            Some(&ReplyEvent::SheetText("second".to_string()))
        );
        let raw = |e: &ReplyEvent| matches!(e, ReplyEvent::SheetText(t) if t.contains('['));
        assert!(!events.iter().any(raw), "{events:?}");
    }

    #[test]
    fn what_only_looks_like_a_tag_stays_on_the_sheet() {
        let text = "[sheet: Notes] [happy](https://example.com)\n```toml\n[happy]\na = 1\n```\n\
                    - [x] done\nwrite [sheet: Title] there";
        let (sheets, said) = sheets_of(&mut ReplyParser::with_sheet(true), &[text]);
        assert_eq!(said, "");
        assert_eq!(sheets.len(), 1);
        assert_eq!(format!("[sheet: Notes] {}", sheets[0].1.trim()), text);
    }
}
