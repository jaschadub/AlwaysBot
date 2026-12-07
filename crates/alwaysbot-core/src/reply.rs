//! Streaming parser for brain replies.
//!
//! A brain streams plain text that may contain two kinds of tags:
//!
//! * `[happy]` (any [`Mood`] name) sets the face's expression.
//! * `[remember: likes green tea]` asks to store a fact in memory.
//! * `[forget: green tea]` asks to drop matching facts from memory.
//! * `[trick: spin]` (any [`Trick`] name) makes the bot perform a trick.
//! * `[card: rain | 12° | Rain until four]` is a short answer to hold up
//!   (see [`Card`]).
//!
//! The parser strips the tags and cuts the remaining text into sentences, so
//! speech can start before the whole reply has arrived.

use crate::card::Card;
use crate::mood::{Mood, Trick};

/// Longest tag body the parser waits for before treating `[` as plain text.
const MAX_TAG_LEN: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplyEvent {
    /// The brain chose an expression.
    Mood(Mood),
    /// A complete sentence, ready to be spoken or shown.
    Sentence(String),
    /// A fact the brain wants to keep across sessions.
    Remember(String),
    /// Words describing a fact the user wants forgotten.
    Forget(String),
    /// A trick for the bot to perform.
    Trick(Trick),
    /// A short answer for the pet to hold up.
    Card(Card),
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
}

impl ReplyParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds the next chunk of streamed text and returns what it completed.
    pub fn push(&mut self, chunk: &str) -> Vec<ReplyEvent> {
        let mut out = Vec::new();
        self.pending.push_str(chunk);
        let input = std::mem::take(&mut self.pending);
        let mut rest = input.as_str();

        while let Some(open) = rest.find('[') {
            self.feed_text(&rest[..open], &mut out);
            let after = &rest[open + 1..];
            match after.find(']') {
                Some(close) if close <= MAX_TAG_LEN => {
                    let body = &after[..close];
                    if !self.feed_tag(body, &mut out) {
                        self.feed_text(&rest[open..open + close + 2], &mut out);
                    }
                    rest = &after[close + 1..];
                }
                None if after.len() <= MAX_TAG_LEN => {
                    // The tag may still be closed by a later chunk.
                    self.pending = rest[open..].to_string();
                    return out;
                }
                _ => {
                    self.feed_text("[", &mut out);
                    rest = after;
                }
            }
        }
        self.feed_text(rest, &mut out);
        out
    }

    /// Flushes whatever is left once the stream has ended.
    pub fn finish(&mut self) -> Vec<ReplyEvent> {
        let mut out = Vec::new();
        let pending = std::mem::take(&mut self.pending);
        self.feed_text(&pending, &mut out);
        self.flush_sentence(&mut out);
        out
    }

    fn feed_tag(&mut self, body: &str, out: &mut Vec<ReplyEvent>) -> bool {
        if let Ok(mood) = body.parse::<Mood>() {
            out.push(ReplyEvent::Mood(mood));
            return true;
        }
        let Some((key, value)) = body.split_once(':') else {
            return false;
        };
        let key = key.trim();
        if key.eq_ignore_ascii_case("remember") {
            let fact = value.trim();
            if !fact.is_empty() {
                out.push(ReplyEvent::Remember(fact.to_string()));
            }
            return true;
        }
        if key.eq_ignore_ascii_case("forget") {
            let what = value.trim();
            if !what.is_empty() {
                out.push(ReplyEvent::Forget(what.to_string()));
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
        if key.eq_ignore_ascii_case("trick") {
            // An unknown trick is dropped rather than read aloud.
            if let Ok(trick) = value.parse::<Trick>() {
                out.push(ReplyEvent::Trick(trick));
            }
            return true;
        }
        false
    }

    fn feed_text(&mut self, text: &str, out: &mut Vec<ReplyEvent>) {
        for c in text.chars() {
            if c == '\n' {
                self.flush_sentence(out);
                continue;
            }
            if c.is_whitespace() && self.ends_sentence() {
                self.flush_sentence(out);
                continue;
            }
            self.sentence.push(c);
        }
    }

    fn ends_sentence(&self) -> bool {
        self.sentence
            .trim_end()
            .ends_with(['.', '!', '?', '\u{2026}'])
    }

    fn flush_sentence(&mut self, out: &mut Vec<ReplyEvent>) {
        let sentence = self.sentence.trim();
        if !sentence.is_empty() {
            out.push(ReplyEvent::Sentence(sentence.to_string()));
        }
        self.sentence.clear();
    }
}

/// Parses a complete reply in one go.
pub fn parse_all(text: &str) -> Vec<ReplyEvent> {
    let mut parser = ReplyParser::new();
    let mut events = parser.push(text);
    events.extend(parser.finish());
    events
}

/// Joins the sentences of `events` back into display text.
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

    fn s(text: &str) -> ReplyEvent {
        ReplyEvent::Sentence(text.to_string())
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
    }

    #[test]
    fn parses_tricks_and_drops_unknown_ones() {
        assert_eq!(
            parse_all("[excited] [trick: spin] Wheee! [trick: backflip]"),
            vec![
                ReplyEvent::Mood(Mood::Excited),
                ReplyEvent::Trick(Trick::Spin),
                s("Wheee!"),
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
    fn newlines_end_sentences() {
        assert_eq!(parse_all("one\ntwo\n\n"), vec![s("one"), s("two")]);
    }

    #[test]
    fn spoken_text_drops_tags() {
        let events = parse_all("[sad] Oh no. [remember: x] Sorry!");
        assert_eq!(spoken_text(&events), "Oh no. Sorry!");
    }
}
