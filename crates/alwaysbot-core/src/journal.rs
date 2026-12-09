//! The bot's journal: what it keeps from a finished conversation, and which
//! of it goes back to the brain later.
//!
//! After a conversation the brain is asked for a few labeled lines (see
//! [`writer_prompt`]), not a retelling. Each kept line is stored as one
//! journal entry, such as `Lesson: Say so when a tool is missing instead of
//! guessing.` Entries saved before the labels existed are plain summaries;
//! they keep working as "earlier conversations".
//!
//! What reaches a later prompt ([`recall`]) is small on purpose: the newest
//! few lessons, the open items that were not closed and are not too old, and
//! the last few topics. Learned facts go to the remembered facts, which every
//! prompt carries already.

use chrono::{DateTime, Duration, Local, NaiveDate, Utc};

use crate::memory::{Role, StoredSummary, Turn};
use crate::reply::{parse_all, spoken_text};

/// What a journal line is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A lasting fact about the user or a preference of theirs.
    Learned,
    /// Something not finished: a reminder, a promise, an open question.
    Open,
    /// An earlier open item that was finished or dropped.
    Done,
    /// Something that went wrong, and what to do next time.
    Lesson,
    /// A subject the user works on or wants to come back to.
    Topic,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::Learned,
        Kind::Open,
        Kind::Done,
        Kind::Lesson,
        Kind::Topic,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Learned => "Learned",
            Kind::Open => "Open",
            Kind::Done => "Done",
            Kind::Lesson => "Lesson",
            Kind::Topic => "Topic",
        }
    }

    /// How many lines of this kind one conversation may add.
    fn most_per_conversation(self) -> usize {
        match self {
            Kind::Done => 5,
            Kind::Topic => 2,
            Kind::Learned | Kind::Open | Kind::Lesson => 3,
        }
    }
}

/// One line of the journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    pub text: String,
}

impl Item {
    /// The line as it is stored and written to the notes folder.
    pub fn line(&self) -> String {
        format!("{}: {}", self.kind.label(), self.text)
    }
}

/// Splits a stored entry into its kind and text. `None` for a plain summary
/// written before the journal had labels.
pub fn split(entry: &str) -> Option<(Kind, &str)> {
    let (label, text) = entry.split_once(':')?;
    let label = label.trim().trim_matches('*').trim();
    let kind = Kind::ALL
        .into_iter()
        .find(|kind| kind.label().eq_ignore_ascii_case(label))?;
    Some((kind, text.trim().trim_start_matches('*').trim()))
}

/// The longest a journal line may be, in characters.
const LINE_CHARS: usize = 280;

/// Newest lessons shown with every request.
const LESSONS_IN_PROMPT: usize = 5;
/// Open items shown with every request.
const OPEN_IN_PROMPT: usize = 5;
/// An open item older than this is left out, done or not.
const OPEN_DAYS: i64 = 14;
/// Topics and older summaries shown with every request.
const RECENT_IN_PROMPT: usize = 3;
/// How many journal entries are read to build [`Recall`].
pub const LOOKBACK: usize = 200;

/// The longest part of the conversation the journal writer reads.
const TRANSCRIPT_CHARS: usize = 16_000;
/// The longest a single message is in that transcript.
const MESSAGE_CHARS: usize = 1_500;

fn clean(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    shorten(&text, LINE_CHARS)
}

fn shorten(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_string();
    }
    let cut: String = text.chars().take(most).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
    format!("{}…", cut.trim_end())
}

/// Compares lines without case, spacing or end punctuation.
fn same(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .trim_end_matches(['.', '!', '?'])
            .to_lowercase()
    };
    norm(a) == norm(b)
}

fn says_nothing(text: &str) -> bool {
    let text = text.trim().trim_end_matches(['.', '!']).to_lowercase();
    matches!(text.as_str(), "" | "nothing" | "none" | "n/a" | "-")
}

/// Reads the journal writer's reply. `open` is the numbered list of open
/// items it was shown, so `Done: 2` closes the second. Lines without a
/// label are dropped: a retelling is not what the journal is for.
pub fn parse(reply: &str, open: &[String]) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    for line in reply.lines() {
        // A mood tag or other tag the brain added out of habit goes.
        let line = spoken_text(&parse_all(line));
        let line = line
            .trim()
            .trim_start_matches(['-', '*', '•', '#', ' '])
            .trim();
        let Some((kind, text)) = split(line) else {
            continue;
        };
        if says_nothing(text) {
            continue;
        }
        let text = if kind == Kind::Done {
            let number = text
                .trim_start_matches('#')
                .trim_end_matches(['.', ')'])
                .trim();
            let found = match number.parse::<usize>() {
                Ok(n) => n.checked_sub(1).and_then(|i| open.get(i)),
                Err(_) => open.iter().find(|item| same(item, text)),
            };
            // Done closes an open item, or it means nothing.
            match found {
                Some(item) => item.clone(),
                None => continue,
            }
        } else {
            clean(text)
        };
        let taken = items.iter().filter(|item| item.kind == kind).count();
        let repeated = items
            .iter()
            .any(|item| item.kind == kind && same(&item.text, &text));
        if taken < kind.most_per_conversation() && !repeated {
            items.push(Item { kind, text });
        }
    }
    items
}

/// What the journal gives a later request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recall {
    /// Newest first.
    pub lessons: Vec<String>,
    /// Open items with the day they were noted, oldest first.
    pub open: Vec<(String, NaiveDate)>,
    /// Topics and plain summaries of earlier conversations, oldest first.
    pub recent: Vec<String>,
}

impl Recall {
    pub fn is_empty(&self) -> bool {
        self.lessons.is_empty() && self.open.is_empty() && self.recent.is_empty()
    }

    /// The open items' texts, in the order they are numbered for the writer.
    pub fn open_texts(&self) -> Vec<String> {
        self.open.iter().map(|(text, _)| text.clone()).collect()
    }
}

/// Picks what goes back to the brain from `entries`, newest first (see
/// [`crate::memory::Memory::latest_summaries`]).
pub fn recall(entries: &[StoredSummary], now: DateTime<Utc>) -> Recall {
    let mut recall = Recall::default();
    let mut done: Vec<&str> = Vec::new();
    for entry in entries {
        match split(&entry.text) {
            Some((Kind::Lesson, text)) => {
                if recall.lessons.len() < LESSONS_IN_PROMPT
                    && !recall.lessons.iter().any(|l| same(l, text))
                {
                    recall.lessons.push(text.to_string());
                }
            }
            Some((Kind::Done, text)) => done.push(text),
            Some((Kind::Open, text)) => {
                // Newest first, so a Done seen already came later.
                let closed = done.iter().any(|d| same(d, text));
                let fresh = now - entry.at <= Duration::days(OPEN_DAYS);
                let shown = recall.open.iter().any(|(o, _)| same(o, text));
                if !closed && fresh && !shown && recall.open.len() < OPEN_IN_PROMPT {
                    let day = entry.at.with_timezone(&Local).date_naive();
                    recall.open.push((text.to_string(), day));
                }
            }
            Some((Kind::Topic, text)) => {
                if recall.recent.len() < RECENT_IN_PROMPT {
                    recall.recent.push(text.to_string());
                }
            }
            Some((Kind::Learned, _)) => {}
            None => {
                if recall.recent.len() < RECENT_IN_PROMPT {
                    recall.recent.push(entry.text.clone());
                }
            }
        }
    }
    recall.open.reverse();
    recall.recent.reverse();
    recall
}

/// The journal's part of the system prompt, or nothing when it is empty.
pub fn prompt_section(recall: &Recall) -> String {
    if recall.is_empty() {
        return String::new();
    }
    let mut out =
        String::from("\n\nFrom your journal of earlier conversations (\"I\" there means you):");
    if !recall.lessons.is_empty() {
        out.push_str("\nLessons you learned; let them guide what you do now:");
        for lesson in &recall.lessons {
            out.push_str("\n- ");
            out.push_str(lesson);
        }
    }
    if !recall.open.is_empty() {
        out.push_str(
            "\nStill open, with the day it was noted. It may be done already, so ask \
             before acting on it, and bring it up only when it fits:",
        );
        for (text, day) in &recall.open {
            out.push_str(&format!("\n- ({}) {text}", day.format("%b %-d")));
        }
    }
    if !recall.recent.is_empty() {
        out.push_str("\nRecent conversations, oldest first:");
        for text in &recall.recent {
            out.push_str("\n- ");
            out.push_str(text);
        }
    }
    out
}

/// Instructions for the brain that writes a journal entry. `today` names
/// the day and time, `earlier` is what the journal already holds.
pub fn writer_prompt(name: &str, today: &str, earlier: &Recall) -> String {
    let mut prompt = format!(
        "You keep the journal of {name}, a desktop companion. You are given a \
         conversation {name} just had with the user. Write down only what will help \
         {name} in later conversations, one item per line, each line starting with \
         one of these labels:\n\
         Learned: a lasting fact about the user, or a preference they stated.\n\
         Open: something not finished: a reminder or timer that was asked for, \
         something {name} promised to do or look into, a question left unanswered. \
         Write dates and times in full, like 2026-03-14 at 3 PM, never \"today\" or \
         \"tomorrow\".\n\
         Done: the number of an item in the open list below that this conversation \
         finished, answered or canceled.\n\
         Lesson: something that went wrong and what to do next time, written as \
         advice: a reminder that did not come, a wrong or made-up answer, a guess \
         given as fact, a tool that was missing or not used, something the user \
         corrected or was unhappy about. For example: \"Lesson: When nothing I have \
         can check it live, say so plainly instead of guessing.\"\n\
         Topic: a subject or project the user is working on or wants to come back \
         to, with enough detail to pick it up again.\n\n\
         Leave out greetings, small talk and quick questions that were answered and \
         need nothing more, such as asking the time or what a word means. Do not \
         retell the conversation. Use short plain sentences; call the user \"the \
         user\" and {name} \"I\". Most conversations need one or two lines. If \
         nothing is worth keeping, write only: Nothing\n\n\
         It is now {today}."
    );
    if !earlier.lessons.is_empty() {
        prompt.push_str("\n\nLessons already in the journal; do not write them again:");
        for lesson in &earlier.lessons {
            prompt.push_str("\n- ");
            prompt.push_str(lesson);
        }
    }
    if !earlier.open.is_empty() {
        prompt.push_str("\n\nOpen list:");
        for (i, (text, day)) in earlier.open.iter().enumerate() {
            prompt.push_str(&format!("\n{}. ({day}) {text}", i + 1));
        }
    }
    prompt
}

/// The conversation as plain text for the journal writer: the newest part
/// when it is long.
pub fn transcript(name: &str, turns: &[Turn]) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut size = 0;
    for turn in turns.iter().rev() {
        let who = match turn.role {
            Role::User => "User",
            Role::Bot => name,
        };
        let line = format!("{who}: {}", shorten(turn.text.trim(), MESSAGE_CHARS));
        size += line.len() + 1;
        if size > TRANSCRIPT_CHARS && !lines.is_empty() {
            break;
        }
        lines.push(line);
    }
    lines.reverse();
    format!(
        "The conversation:\n\n{}\n\nWrite the journal lines now.",
        lines.join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: i64, text: &str, days_ago: i64) -> StoredSummary {
        StoredSummary {
            id,
            text: text.to_string(),
            at: Utc::now() - Duration::days(days_ago),
        }
    }

    #[test]
    fn reads_labeled_lines_and_drops_the_rest() {
        let reply = "[neutral] Here is the journal:\n\
                     - Lesson: Say so when I cannot check something live instead of guessing.\n\
                     **Topic:** The user is reading the docs of a networking library.\n\
                     Open: Remind the user to water the plants on 2026-03-14 at 6 PM.\n\
                     The user asked the time.\n\
                     Learned: none";
        let items = parse(reply, &[]);
        assert_eq!(
            items,
            [
                Item {
                    kind: Kind::Lesson,
                    text: "Say so when I cannot check something live instead of guessing.".into()
                },
                Item {
                    kind: Kind::Topic,
                    text: "The user is reading the docs of a networking library.".into()
                },
                Item {
                    kind: Kind::Open,
                    text: "Remind the user to water the plants on 2026-03-14 at 6 PM.".into()
                },
            ]
        );
        assert_eq!(
            items[0].line(),
            "Lesson: Say so when I cannot check something live instead of guessing."
        );
    }

    #[test]
    fn nothing_worth_keeping_keeps_nothing() {
        assert!(parse("Nothing", &[]).is_empty());
        assert!(parse("[neutral] Nothing.", &[]).is_empty());
        assert!(parse("We said hello and talked about the time.", &[]).is_empty());
    }

    #[test]
    fn done_closes_an_open_item_by_number_or_text() {
        let open = vec!["Send the user the packing list.".to_string()];
        assert_eq!(
            parse("Done: 1", &open),
            [Item {
                kind: Kind::Done,
                text: open[0].clone()
            }]
        );
        assert_eq!(
            parse("Done: send the user the packing list", &open).len(),
            1
        );
        assert!(parse("Done: 2\nDone: something else", &open).is_empty());
    }

    #[test]
    fn one_conversation_adds_only_a_few_lines() {
        let reply = (0..10)
            .map(|i| format!("Topic: subject {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(parse(&reply, &[]).len(), 2);
        assert_eq!(parse("Lesson: Ask first.\nLesson: ask first", &[]).len(), 1);
        let long = format!("Topic: {}", "word ".repeat(200));
        assert!(parse(&long, &[])[0].text.chars().count() <= LINE_CHARS + 1);
    }

    #[test]
    fn recall_keeps_lessons_open_items_and_recent_topics() {
        // Newest first, as the memory gives them.
        let entries = [
            entry(9, "Done: Send the user the packing list.", 0),
            entry(8, "Topic: The user is planning a trip.", 0),
            entry(7, "Lesson: Ask first.", 1),
            entry(6, "Open: Send the user the packing list.", 1),
            entry(5, "Open: Find the user a bread recipe.", 2),
            entry(4, "Learned: The user bakes on weekends.", 2),
            entry(3, "Open: Look up the old thing.", 30),
            entry(2, "lesson: ask first", 40),
            entry(1, "We said hello and talked about tea.", 50),
        ];
        let recall = recall(&entries, Utc::now());
        assert_eq!(recall.lessons, ["Ask first."]);
        assert_eq!(recall.open_texts(), ["Find the user a bread recipe."]);
        assert_eq!(
            recall.recent,
            [
                "We said hello and talked about tea.",
                "The user is planning a trip."
            ]
        );
    }

    #[test]
    fn old_plain_summaries_still_count_as_recent_conversations() {
        let entries = [entry(2, "We talked about tea.", 0), entry(1, "We met.", 3)];
        let recall = recall(&entries, Utc::now());
        assert_eq!(recall.recent, ["We met.", "We talked about tea."]);
        let section = prompt_section(&recall);
        assert!(section
            .contains("Recent conversations, oldest first:\n- We met.\n- We talked about tea."));
        assert!(prompt_section(&Recall::default()).is_empty());
    }

    #[test]
    fn the_prompt_section_says_how_to_use_each_part() {
        let entries = [
            entry(2, "Lesson: Ask first.", 0),
            entry(1, "Open: Find the user a bread recipe.", 0),
        ];
        let section = prompt_section(&recall(&entries, Utc::now()));
        assert!(section.contains("\"I\" there means you"));
        assert!(section.contains("let them guide what you do now:\n- Ask first."));
        assert!(section.contains(") Find the user a bread recipe."));
    }

    #[test]
    fn the_writer_sees_what_is_already_kept_and_a_numbered_open_list() {
        let entries = [
            entry(2, "Lesson: Ask first.", 0),
            entry(1, "Open: Find the user a bread recipe.", 0),
        ];
        let prompt = writer_prompt("Pixel", "Monday 9 March", &recall(&entries, Utc::now()));
        assert!(prompt.contains("journal of Pixel"));
        assert!(prompt.contains("do not write them again:\n- Ask first."));
        assert!(prompt.contains("Open list:\n1. ("));
        assert!(prompt.contains("If nothing is worth keeping, write only: Nothing"));
    }

    #[test]
    fn the_transcript_names_both_sides_and_keeps_the_end() {
        let turn = |role, text: &str| Turn {
            role,
            text: text.to_string(),
            at: Utc::now(),
        };
        let text = transcript(
            "Pixel",
            &[turn(Role::User, "hi"), turn(Role::Bot, "hello there")],
        );
        assert!(text.contains("User: hi\nPixel: hello there"));
        let many: Vec<Turn> = (0..100)
            .map(|i| turn(Role::User, &format!("{i} {}", "x".repeat(1000))))
            .collect();
        let text = transcript("Pixel", &many);
        assert!(text.contains("User: 99 "));
        assert!(!text.contains("User: 0 "));
    }
}
