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

/// Words of a line that only says there was nothing to keep, as small
/// models write when they feel every label needs a line.
const ABSENCE: &[&str] = &[
    "no personal fact",
    "no personal information",
    "no personal detail",
    "no new fact",
    "no fact",
    "no lasting fact",
    "no preference",
    "no new information",
    "nothing personal",
    "nothing new",
    "nothing to note",
    "nothing worth",
    "no lesson",
    "no open item",
    "no topic",
];

/// What a Learned line must not rest on: that nothing was said, what the
/// user asked about, or a guess. A question's subject is not a fact about
/// the person asking. (Kept to Learned lines: a lesson may well say "when
/// the user did not say a time, ask".)
const NOT_LEARNED: &[&str] = &[
    "nothing was",
    "nothing about",
    "nothing else",
    "not stated",
    "did not share",
    "did not state",
    "did not say",
    "didn't share",
    "didn't state",
    "didn't say",
    "not mentioned",
    "asked about",
    "asked who",
    "asked what",
    "asked when",
    "asked where",
    "asked why",
    "asked how",
    "asked whether",
    "asked if",
    "asked for the",
    "question",
    "seems",
    "seem to",
    "appears",
    "may be",
    "might be",
    "maybe",
    "probably",
    "likely",
    "perhaps",
    "possibly",
    "curious about",
    // The writer's own reasoning, saved by mistake: "..., but that is from
    // the environment, not something the user said, so I am not writing it".
    "not writing",
    "not write",
    "won't write",
    "not something the user",
    "from the environment",
    "i am not",
    "i'm not",
];

/// What a Lesson must not say: that the bot cannot see the clock (the
/// time and the date come with every message and are answered from the
/// clock), or that it has no access to something. Tools change, and such
/// a line goes on telling the brain it is blind after it no longer is.
const NOT_LESSON: &[&str] = &[
    "live clock",
    "see the clock",
    "see the time",
    "know the time",
    "know the current time",
    "check the time",
    "does not have access",
    "doesn't have access",
    "do not have access",
    "don't have access",
    "has no access",
    "have no access",
    "no access to",
];

/// What a Topic must not be: one that says nothing is to come of it.
const NOT_TOPIC: &[&str] = &["no follow-up", "not requested", "nothing more"];

/// The fewest words a Topic needs to be picked up again; "Checking
/// calendar events." is a quick check, not a subject.
const TOPIC_WORDS: usize = 5;

/// Whether a stored Lesson is one that must no longer steer the brain
/// (see [`NOT_LESSON`]).
pub fn stale_lesson(text: &str) -> bool {
    holds(text, NOT_LESSON)
}

fn holds(text: &str, phrases: &[&str]) -> bool {
    let text = format!(" {} ", text.to_lowercase().replace('’', "'"));
    phrases.iter().any(|phrase| {
        text.match_indices(phrase).any(|(at, _)| {
            // Whole words only, so "know" does not match "no"; a plural
            // ("no new facts") still counts.
            let before = text[..at].chars().next_back();
            let rest = &text[at + phrase.len()..];
            let rest = rest.strip_prefix('s').unwrap_or(rest);
            let after = rest.chars().next();
            !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
        })
    })
}

/// Whether a line keeps nothing: it says there was nothing, or, for a
/// Learned line, it guesses about the user from what they asked.
fn empty_line(kind: Kind, text: &str) -> bool {
    says_nothing(text)
        || holds(text, ABSENCE)
        || (kind == Kind::Learned && holds(text, NOT_LEARNED))
        || (kind == Kind::Lesson && stale_lesson(text))
        || (kind == Kind::Topic
            && (holds(text, NOT_TOPIC) || text.split_whitespace().count() < TOPIC_WORDS))
}

/// Words in a Learned line that claim a liking or an interest. A model
/// often turns one question ("what is the hot dog eating record?") into
/// "the user is interested in hot dog eating contests"; such a line is
/// kept only when the user said so themselves (see [`backed`]).
const LIKING_CLAIMS: &[&str] = &[
    "interested in",
    "interest in",
    "is into",
    "are into",
    "fan of",
    "enjoys",
    "enjoy",
    "loves",
    "likes",
    "passionate about",
    "fascinated by",
    "hobby",
    "hobbies",
    "keen on",
    "follows",
];

/// How a user says a liking or an interest of their own.
const LIKING_SAID: &[&str] = &[
    "i like",
    "i love",
    "i enjoy",
    "i'm into",
    "i am into",
    "i'm interested",
    "i am interested",
    "i'm a fan",
    "i am a fan",
    "i'm a big fan",
    "i am a big fan",
    "i'm passionate",
    "i'm fascinated",
    "i'm keen",
    "my hobby",
    "my hobbies",
    "my favorite",
    "my favourite",
    "i follow",
    "i'm obsessed",
    "i adore",
    "i really like",
    "i really love",
    "i really enjoy",
];

/// Whether a Learned line rests on what the user said. A line that
/// claims a liking or an interest needs the user to have said one of
/// their own somewhere in `user_words` (their messages in the
/// conversation); asking about a thing is not liking it. The same goes
/// for a Topic ("the user is interested in the content of a.pdf"). Other
/// lines and other kinds always pass.
pub fn backed(item: &Item, user_words: &[&str]) -> bool {
    if !matches!(item.kind, Kind::Learned | Kind::Topic) || !holds(&item.text, LIKING_CLAIMS) {
        return true;
    }
    user_words.iter().any(|words| holds(words, LIKING_SAID))
}

/// Words a fact can carry without saying anything about what it is about.
/// Negations are not among them: "does not like tea" is news next to
/// "likes tea".
const FACT_FILLER: &[&str] = &[
    "the", "user", "users", "their", "they", "them", "his", "her", "and", "name", "named",
    "called", "are", "was", "were", "has", "have",
];

/// The words that matter in a fact, each once.
fn fact_words(text: &str) -> Vec<String> {
    let mut words = all_fact_words(text);
    words.sort();
    words.dedup();
    words
}

fn all_fact_words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('’', "'")
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .map(|word| word.trim_end_matches("'s").trim_matches('\'').to_string())
        .filter(|word| word.chars().count() >= 3 && !FACT_FILLER.contains(&word.as_str()))
        .collect()
}

/// Two words count as the same when equal, or one is the other plus a
/// short ending ("take" and "takes").
fn same_word(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    short == long || (short.len() >= 4 && long.starts_with(short) && long.len() - short.len() <= 3)
}

/// Whether a Learned line adds nothing to the facts already `known`: it
/// says a thing is itself ("Sam's name is Sam"), or every word that
/// matters in it is already in one known fact ("Sam's name is Sam" next
/// to "the user's name is Sam"). Facts are capped and sent with every
/// request, so repeats would crowd out real ones.
pub fn repeats(fact: &str, known: &[String]) -> bool {
    let words = fact_words(fact);
    let said_twice = all_fact_words(fact).len() > words.len();
    if words.is_empty() || (words.len() == 1 && said_twice) {
        // Nothing, or one word said of itself: "Sam's name is Sam".
        return true;
    }
    known.iter().any(|existing| {
        let have = fact_words(existing);
        words
            .iter()
            .all(|word| have.iter().any(|known| same_word(word, known)))
    })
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
        if empty_line(kind, text) {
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
                    && !stale_lesson(text)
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
         Learned: a lasting fact the user told {name} about themselves, such as \
         their name, their family, their work or a preference (\"I take my coffee \
         black\"). What the user asked about is not a fact about them: never guess \
         their interests, plans or situation from a question. If they said nothing \
         about themselves, write no Learned line at all.\n\
         Open: something not finished: a reminder or timer that was asked for, \
         something {name} promised to do or look into, a question left unanswered. \
         Write dates and times in full, like 2026-03-14 at 3 PM, never \"today\" or \
         \"tomorrow\".\n\
         Done: the number of an item in the open list below that this conversation \
         finished, answered or canceled.\n\
         Lesson: something that went wrong and what to do next time, written as \
         advice: a reminder that did not come, a wrong or made-up answer, a guess \
         given as fact, a tool that was missing or not used, something the user \
         corrected or was unhappy about. For example: \"Lesson: When no tool of \
         mine can look up train times, say so plainly instead of guessing.\" Never \
         write a lesson about not knowing the time or the date: {name} is always \
         given both. Never write as a lesson what {name} has no access to either: \
         its tools change.\n\
         Topic: a subject or project the user is working on or wants to come back \
         to, with enough detail to pick it up again. A single lookup or check, such \
         as a recipe search or the next calendar event, is not a topic.\n\n\
         Leave out greetings, small talk and quick questions that were answered and \
         need nothing more, such as asking the time or what a word means. Do not \
         retell the conversation. Use short plain sentences; call the user \"the \
         user\" and {name} \"I\". Most conversations need one or two lines. Leave \
         a label out when there is nothing for it; never write a line to say that \
         nothing was learned or stated. If nothing is worth keeping, write only: \
         Nothing\n\n\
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
    fn a_question_is_not_a_fact_about_the_user() {
        let reply = "Learned: The user is in election-related questions but no personal \
                     fact was stated.\n\
                     Learned: The user asked who won the cup final.\n\
                     Learned: The user seems to like football.\n\
                     Learned: No new facts about the user.\n\
                     Topic: Nothing new was discussed.\n\
                     Learned: The user did not share anything about themselves.\n\
                     Lesson: When the user did not say a time, ask for one.\n\
                     Lesson: No lesson from this conversation.\n\
                     Lesson: For current office holders I answered from memory; say the \
                     answer may be out of date.";
        let items = parse(reply, &[]);
        assert_eq!(items.len(), 2, "{items:?}");
        assert!(items.iter().all(|item| item.kind == Kind::Lesson));
    }

    #[test]
    fn repeated_and_self_evident_facts_are_caught() {
        let known = vec!["the user's name is Sam".to_string()];
        assert!(repeats("Sam's name is Sam.", &known));
        assert!(repeats("Sam's name is Sam.", &[]));
        assert!(repeats("The user is called Sam", &known));
        assert!(!repeats("the user's dog is called Rex", &known));
        assert!(!repeats("the user is vegetarian", &known));
        let tea = vec!["the user likes tea".to_string()];
        assert!(!repeats("the user does not like tea", &tea));
        assert!(!repeats("the user likes green tea", &tea));
        assert!(repeats(
            "likes tea",
            &["the user likes green tea".to_string()]
        ));
    }

    #[test]
    fn facts_the_user_stated_are_kept() {
        for fact in [
            "The user's name is Sam.",
            "The user takes their coffee black.",
            "The user asked me to call them Sam.",
            "The user knows Rust well.",
            "The user works night shifts and sleeps until noon.",
        ] {
            let items = parse(&format!("Learned: {fact}"), &[]);
            assert_eq!(items.len(), 1, "{fact}");
        }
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
            .map(|i| format!("Topic: the long running subject number {i}"))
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
        assert!(prompt.contains("If nothing is worth keeping, write only:"));
        assert!(prompt.contains("What the user asked about is not a fact about them"));
        assert!(prompt.contains("never write a line to say that nothing was learned"));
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

    #[test]
    fn an_interest_needs_the_users_own_words() {
        let hot_dogs = Item {
            kind: Kind::Learned,
            text: "The user is interested in hot dog eating contests and the Guinness record."
                .to_string(),
        };
        let asked = [
            "What is the Guinness record for eating hot dogs?",
            "wow, ok",
        ];
        assert!(!backed(&hot_dogs, &asked));
        let said = ["I love watching hot dog eating contests, what's the record?"];
        assert!(backed(&hot_dogs, &said));
        let curly = ["I’m into competitive eating"];
        assert!(backed(&hot_dogs, &curly));
        let name = Item {
            kind: Kind::Learned,
            text: "The user's name is Sam.".to_string(),
        };
        assert!(backed(&name, &asked));
        let topic = Item {
            kind: Kind::Open,
            text: "The user enjoys planning a trip to Lisbon.".to_string(),
        };
        assert!(backed(&topic, &asked));
    }

    #[test]
    fn the_writers_own_reasoning_is_not_learned() {
        let reply = "Learned: The user is a Linux user named Jascha whose files live in \
                     /home/jascha/AlwaysBot, but that is from the environment, not something \
                     the user said about themselves, so I am not writing it.\n\
                     Learned: The user's name is Jascha.";
        let items = parse(reply, &[]);
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].text, "The user's name is Jascha.");
    }

    #[test]
    fn lessons_about_being_blind_are_dropped_and_not_recalled() {
        let reply = "Lesson: When a question asks what time it is, say plainly that I cannot \
                     see the live clock.\n\
                     Lesson: Buddy does not have access to the user's calendar to check events.\n\
                     Lesson: When the user asks for a list, show the list.";
        let items = parse(reply, &[]);
        assert_eq!(items.len(), 1, "{items:?}");
        let now = Utc::now();
        let entries = vec![
            StoredSummary {
                id: 2,
                text: "Lesson: I must state I cannot see the live clock.".to_string(),
                at: now,
            },
            StoredSummary {
                id: 1,
                text: "Lesson: When the user asks for a list, show the list.".to_string(),
                at: now,
            },
        ];
        assert_eq!(
            recall(&entries, now).lessons,
            vec!["When the user asks for a list, show the list.".to_string()]
        );
    }

    #[test]
    fn quick_checks_are_not_topics() {
        let reply = "Topic: Checking calendar events.\n\
                     Topic: The user has a weather station manual that Buddy summarized \
                     earlier; no follow-up was requested.\n\
                     Topic: Post-quantum encryption and searching notes for pass phrases";
        let items = parse(reply, &[]);
        assert_eq!(items.len(), 1, "{items:?}");
        let pdf = Item {
            kind: Kind::Topic,
            text: "The user is interested in the content of draft.pdf.".to_string(),
        };
        assert!(!backed(&pdf, &["summarize draft.pdf"]));
    }
}
