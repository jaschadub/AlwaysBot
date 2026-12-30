//! Forgetting for real: a fact is taken out of every place AlwaysBot keeps
//! it, not only the facts table. That is the saved conversation it came
//! from and any other message that mentions it, the session summaries, and
//! the Markdown mirror in a note vault (`AlwaysBot/Memory.md` and the
//! journal). The report says exactly what was removed, so the bot's
//! confirmation can be true.
//!
//! "Mentions" is decided by keywords: the fact's words of three letters or
//! more, minus filler such as "user" or "likes", matched loosely enough that
//! "take" finds "takes". Short facts need every keyword, longer ones two
//! thirds of them. It errs on the side of removing a little too much.

use std::path::PathBuf;

use crate::journal;
use crate::memory::{Fact, Memory, MemoryError, REDACTED};
use crate::notes::{self, Vault};

/// What to forget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target<'a> {
    /// One fact by its number, as `alwaysbot memory show` lists it.
    Fact(i64),
    /// Whatever these words describe, as in `[forget: green tea]`: the
    /// facts they match, and messages and summaries that mention them even
    /// when no fact was saved.
    Described(&'a str),
}

/// What forgetting removed, or would remove when it was only a look.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Forgotten {
    /// The words that were asked for, for [`Target::Described`].
    pub asked: Option<String>,
    /// Facts deleted from the facts table.
    pub facts: Vec<Fact>,
    /// Saved messages whose words were replaced with a removal note.
    pub messages: usize,
    /// Those messages' words as they were, for a look before forgetting.
    pub message_texts: Vec<String>,
    /// Facts that are kept but came from one of those messages, which then
    /// shows the removal note as where they came from.
    pub sources_lost: Vec<Fact>,
    /// Session summaries rewritten or deleted.
    pub summaries: usize,
    /// Files in a note vault's `AlwaysBot` folder that changed, with how
    /// many lines each lost or had rewritten.
    pub files: Vec<(PathBuf, usize)>,
    /// Activity log entries whose words were taken out.
    pub activity: usize,
    /// Sheets taken off the canvas.
    pub sheets: usize,
    /// Copies kept by a tidy-up to put back, deleted for good.
    pub tidied: usize,
}

impl Forgotten {
    /// Whether nothing at all was found.
    pub fn is_empty(&self) -> bool {
        self.facts.is_empty()
            && self.messages == 0
            && self.summaries == 0
            && self.files.is_empty()
            && self.activity == 0
            && self.sheets == 0
            && self.tidied == 0
    }

    /// One plain line for the chat, such as "forgot “likes green tea”;
    /// also removed it from 2 saved messages and 1 summary".
    pub fn describe(&self) -> String {
        let asked = self.asked.as_deref().unwrap_or("that");
        if self.is_empty() {
            return format!("nothing saved matched “{asked}”, so there was nothing to forget");
        }
        let mut places = Vec::new();
        if self.messages > 0 {
            places.push(count(self.messages, "saved message", "saved messages"));
        }
        if self.summaries > 0 {
            places.push(count(self.summaries, "summary", "summaries"));
        }
        let lines: usize = self.files.iter().map(|(_, lines)| lines).sum();
        if lines > 0 {
            places.push(format!(
                "{} in your notes' AlwaysBot folder",
                count(lines, "line", "lines")
            ));
        }
        if self.activity > 0 {
            places.push(count(
                self.activity,
                "activity log entry",
                "activity log entries",
            ));
        }
        if self.sheets > 0 {
            places.push(count(
                self.sheets,
                "sheet on the canvas",
                "sheets on the canvas",
            ));
        }
        if self.tidied > 0 {
            places.push(count(
                self.tidied,
                "copy kept by a tidy-up",
                "copies kept by a tidy-up",
            ));
        }
        let places = join(&places);
        if self.facts.is_empty() {
            return format!("no saved fact matched “{asked}”; removed it from {places}");
        }
        let facts: Vec<String> = self.facts.iter().map(|f| format!("“{}”", f.text)).collect();
        let head = format!("forgot {}", join(&facts));
        if places.is_empty() {
            head
        } else {
            format!("{head}; also removed it from {places}")
        }
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

fn join(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Words that say nothing about what a fact is about.
pub(crate) const FILLER: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "these", "those", "from", "about", "user",
    "users", "they", "them", "their", "theirs", "she", "her", "hers", "him", "his", "you", "your",
    "yours", "has", "have", "had", "was", "were", "are", "is", "been", "being", "does", "did",
    "not", "but", "its", "who", "what", "when", "where", "which", "likes", "like", "loves", "love",
    "wants", "want", "prefers", "prefer", "called", "named", "name", "said", "says", "told",
    "remember", "forget", "please", "always", "every", "time", "very", "really", "just", "also",
    "some", "any", "all", "one", "can", "will", "would", "should", "into",
];

pub(crate) fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_lowercase)
        .collect()
}

/// Two words count as the same when they are equal, or one is the other
/// plus a short ending ("take" and "takes", "coffee" and "coffees").
pub(crate) fn same_word(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    short == long || (short.len() >= 4 && long.starts_with(short) && long.len() - short.len() <= 3)
}

/// Decides whether a piece of text mentions something.
#[derive(Debug, Clone)]
pub struct Mention {
    keywords: Vec<String>,
}

impl Mention {
    pub fn new(text: &str) -> Self {
        let mut keywords: Vec<String> = words(text)
            .into_iter()
            .filter(|w| !FILLER.contains(&w.as_str()))
            .collect();
        keywords.sort();
        keywords.dedup();
        Self { keywords }
    }

    /// Its keywords.
    pub fn keywords(&self) -> &[String] {
        &self.keywords
    }

    /// Whether `text` shares any keyword with it.
    pub fn shares_with(&self, text: &str) -> bool {
        let found = words(text);
        self.keywords
            .iter()
            .any(|k| found.iter().any(|w| same_word(k, w)))
    }

    /// Whether `text` mentions it. Something without keywords matches
    /// nothing, so forgetting "the" removes nothing.
    pub fn in_text(&self, text: &str) -> bool {
        let n = self.keywords.len();
        if n == 0 {
            return false;
        }
        let need = if n <= 2 { n } else { (2 * n).div_ceil(3) };
        let found = words(text);
        let hits = self
            .keywords
            .iter()
            .filter(|k| found.iter().any(|w| same_word(k, w)))
            .count();
        hits >= need
    }
}

/// Takes out the sentences of `summary` that any of `mentions` finds.
/// `None` when nothing changes, `Some(None)` when no sentence is left.
/// A journal line keeps its label, such as `Lesson:`, in front of what is
/// left.
fn redact_summary(summary: &str, mentions: &[Mention]) -> Option<Option<String>> {
    if let Some((kind, text)) = journal::split(summary) {
        return redact_sentences(text, mentions)
            .map(|left| left.map(|left| format!("{}: {left}", kind.label())));
    }
    redact_sentences(summary, mentions)
}

fn redact_sentences(summary: &str, mentions: &[Mention]) -> Option<Option<String>> {
    let sentences = sentences(summary);
    let kept: Vec<&str> = sentences
        .iter()
        .copied()
        .filter(|s| !mentions.iter().any(|m| m.in_text(s)))
        .collect();
    if kept.len() == sentences.len() {
        None
    } else if kept.is_empty() {
        Some(None)
    } else {
        Some(Some(kept.join(" ")))
    }
}

fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let bytes: Vec<(usize, char)> = text.char_indices().collect();
    for (i, &(at, c)) in bytes.iter().enumerate() {
        let next_is_space = bytes.get(i + 1).is_none_or(|(_, n)| n.is_whitespace());
        if matches!(c, '.' | '!' | '?') && next_is_space {
            let end = at + c.len_utf8();
            let sentence = text[start..end].trim();
            if !sentence.is_empty() {
                out.push(sentence);
            }
            start = end;
        }
    }
    let rest = text[start..].trim();
    if !rest.is_empty() {
        out.push(rest);
    }
    out
}

/// Forgets `target` everywhere, or with `apply` unset only finds out what
/// would go. Vaults count only when the bot may write to them, because
/// those are the only ones it mirrors into. A vault file that cannot be
/// changed is left out of the report rather than claimed.
pub fn forget(
    memory: &Memory,
    vaults: &[Vault],
    target: Target<'_>,
    apply: bool,
) -> Result<Forgotten, MemoryError> {
    if apply {
        // What /retry would send again may be the very thing to forget.
        memory.set_asked(None);
    }
    let mut report = Forgotten::default();
    let mut mentions = Vec::new();
    match target {
        Target::Fact(id) => {
            report.facts.extend(memory.fact(id)?);
        }
        Target::Described(what) => {
            report.asked = Some(what.trim().to_string());
            report.facts = memory.matching_facts(what)?;
            mentions.push(Mention::new(what));
        }
    }
    mentions.extend(report.facts.iter().map(|fact| Mention::new(&fact.text)));
    if report.facts.is_empty() && matches!(target, Target::Fact(_)) {
        return Ok(report);
    }

    let sources: Vec<i64> = report.facts.iter().filter_map(|f| f.source).collect();
    let forgotten: Vec<i64> = report.facts.iter().map(|f| f.id).collect();
    let kept: Vec<Fact> = memory
        .facts(usize::MAX)?
        .into_iter()
        .filter(|fact| !forgotten.contains(&fact.id))
        .collect();
    let turns = memory.stored_turns()?;
    for (i, stored) in turns.iter().enumerate() {
        if stored.turn.text == REDACTED {
            continue;
        }
        // The bot's answer to the message a fact came from goes with it.
        let answers_source = i > 0 && sources.contains(&turns[i - 1].id);
        let hit = sources.contains(&stored.id)
            || answers_source
            || mentions.iter().any(|m| m.in_text(&stored.turn.text));
        if hit {
            if apply {
                memory.redact_turn(stored.id)?;
            }
            report.messages += 1;
            report.message_texts.push(stored.turn.text.clone());
            report.sources_lost.extend(
                kept.iter()
                    .filter(|fact| fact.source == Some(stored.id))
                    .cloned(),
            );
        }
    }

    for summary in memory.stored_summaries()? {
        if let Some(rewritten) = redact_summary(&summary.text, &mentions) {
            if apply {
                memory.replace_summary(summary.id, rewritten.as_deref())?;
            }
            report.summaries += 1;
        }
    }

    for vault in vaults.iter().filter(|vault| vault.write) {
        let mut lines = 0;
        for fact in &report.facts {
            if notes::mirror_has_fact(vault, &fact.text) {
                let removed = !apply || notes::remove_fact(vault, &fact.text).unwrap_or(false);
                if removed {
                    lines += 1;
                }
            }
        }
        if lines > 0 {
            report.files.push((notes::mirror_file(vault), lines));
        }
        let journal = notes::rewrite_journal(vault, apply, |line| redact_summary(line, &mentions));
        report.files.extend(journal.unwrap_or_default());
    }

    if let Some(folder) = memory.folder() {
        let mentioned = |text: &str| mentions.iter().any(|m| m.in_text(text));
        report.activity = crate::activity::redact_in(folder, apply, mentioned).unwrap_or(0);
        if apply {
            crate::canvas::since::wipe_in(folder);
        }
        report.sheets = crate::canvas::board::redact_in(folder, apply, mentioned).unwrap_or(0)
            + crate::canvas::item::redact_in(folder, apply, mentioned)
            + crate::canvas::item::own::redact_in(folder, apply, mentioned);
    }

    // Copies a tidy-up kept to put back go too.
    for row in memory.tidied()? {
        let hit = report
            .facts
            .iter()
            .any(|f| f.text.eq_ignore_ascii_case(&row.fact.text))
            || mentions.iter().any(|m| m.in_text(&row.fact.text));
        if hit {
            if apply {
                memory.drop_tidied(|r| r.id == row.id)?;
            }
            report.tidied += 1;
        }
    }

    if apply {
        for fact in &report.facts {
            memory.forget(fact.id)?;
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forgetting_also_clears_what_a_tidy_up_kept() {
        let memory = Memory::in_memory().unwrap();
        memory.remember("likes green tea").unwrap();
        memory.remember("has a cat").unwrap();
        let tea = memory.facts(10).unwrap().remove(0);
        memory
            .tidy_away(&tea, "test", "2026-12-11T00:00:00Z")
            .unwrap();
        let report = forget(&memory, &[], Target::Described("green tea"), true).unwrap();
        assert_eq!(report.tidied, 1);
        assert!(memory.tidied().unwrap().is_empty());
        assert!(report.describe().contains("tidy-up"));
    }
    use crate::memory::Role;
    use chrono::NaiveDate;
    use std::fs;

    fn said(memory: &Memory, user: &str, bot: &str) -> Option<i64> {
        let id = memory.add_turn("s1", Role::User, user).unwrap();
        memory.add_turn("s1", Role::Bot, bot).unwrap();
        id
    }

    fn texts(memory: &Memory) -> Vec<String> {
        memory
            .stored_turns()
            .unwrap()
            .into_iter()
            .map(|t| t.turn.text)
            .collect()
    }

    #[test]
    fn mentions_are_found_by_keywords() {
        let coffee = Mention::new("the user takes their coffee black");
        assert!(coffee.in_text("I take my coffee black"));
        assert!(coffee.in_text("Black coffee, got it."));
        assert!(!coffee.in_text("I like coffee"), "two of three keywords");
        assert!(!coffee.in_text("What's the weather?"));

        let dog = Mention::new("the user's dog is called Rex");
        assert!(dog.in_text("My dog's name is Rex."));
        assert!(!dog.in_text("I want a dog"));

        assert!(!Mention::new("the user").in_text("the user"));
    }

    #[test]
    fn summaries_lose_only_the_sentences_that_mention_it() {
        let coffee = [Mention::new("coffee black")];
        assert_eq!(
            redact_summary(
                "We talked about the weather. They take coffee black.",
                &coffee
            ),
            Some(Some("We talked about the weather.".to_string()))
        );
        assert_eq!(redact_summary("Black coffee only!", &coffee), Some(None));
        assert_eq!(redact_summary("We talked about tea.", &coffee), None);
        assert_eq!(
            redact_summary("Topic: Brewing. The user takes coffee black.", &coffee),
            Some(Some("Topic: Brewing.".to_string()))
        );
        assert_eq!(
            redact_summary("Learned: The user takes coffee black.", &coffee),
            Some(None)
        );
    }

    #[test]
    fn forgetting_a_fact_reaches_every_copy() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault {
            path: dir.path().to_path_buf(),
            write: true,
        };
        let memory = Memory::in_memory().unwrap();
        said(&memory, "hello", "hi there");
        let source = said(&memory, "I take my coffee black", "Noted!");
        said(&memory, "what's the weather", "Sunny.");
        said(
            &memory,
            "make me a coffee",
            "Black coffee coming up, as always.",
        );
        let fact = "the user takes their coffee black";
        assert!(memory.remember_from(fact, source).unwrap());
        memory.remember("the user's dog is called Rex").unwrap();
        memory
            .add_summary("s0", "We said hello. The user takes coffee black.")
            .unwrap();
        memory
            .add_summary("s0", "They drink black coffee.")
            .unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 12, 6).unwrap();
        notes::write_fact(&vault, fact, day).unwrap();
        notes::write_fact(&vault, "the user's dog is called Rex", day).unwrap();
        notes::write_summary(&vault, "We said hello. The user takes coffee black.", day).unwrap();
        notes::write_summary(&vault, "We talked about Rex.", day).unwrap();

        let id = memory.facts(10).unwrap()[0].id;
        let look = forget(
            &memory,
            std::slice::from_ref(&vault),
            Target::Fact(id),
            false,
        )
        .unwrap();
        assert_eq!(look.facts.len(), 1);
        assert_eq!(
            look.messages, 3,
            "the exchange it came from and a later answer"
        );
        assert_eq!(look.summaries, 2);
        assert_eq!(look.files.len(), 2);
        // Looking changed nothing.
        assert_eq!(memory.facts(10).unwrap().len(), 2);
        assert!(notes::mirror_has_fact(&vault, fact));

        let done = forget(
            &memory,
            std::slice::from_ref(&vault),
            Target::Fact(id),
            true,
        )
        .unwrap();
        assert_eq!(done, look);
        assert_eq!(memory.facts(10).unwrap().len(), 1);
        assert_eq!(
            texts(&memory),
            [
                "hello",
                "hi there",
                REDACTED,
                REDACTED,
                "what's the weather",
                "Sunny.",
                "make me a coffee",
                REDACTED
            ]
        );
        assert_eq!(memory.summaries(5).unwrap(), ["We said hello."]);
        assert!(!notes::mirror_has_fact(&vault, fact));
        assert!(notes::mirror_has_fact(
            &vault,
            "the user's dog is called Rex"
        ));
        let journal =
            fs::read_to_string(dir.path().join("AlwaysBot/Journal/2026-12-06.md")).unwrap();
        assert!(!journal.to_lowercase().contains("coffee"), "{journal}");
        assert!(journal.contains("We talked about Rex."));
        assert_eq!(
            done.describe(),
            "forgot “the user takes their coffee black”; also removed it from \
             3 saved messages, 2 summaries and 2 lines in your notes' AlwaysBot folder"
        );

        // Once gone, there is nothing left to find.
        assert!(forget(&memory, &[vault], Target::Fact(id), true)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn a_look_lists_the_messages_and_kept_facts_that_lose_their_source() {
        let memory = Memory::in_memory().unwrap();
        let source = said(
            &memory,
            "My name is Sam and my favorite color is green.",
            "Nice to meet you, Sam!",
        );
        assert!(memory
            .remember_from("the user's name is Sam", source)
            .unwrap());
        memory.remember("Sam's name is Sam.").unwrap();
        let repeat = memory
            .facts(10)
            .unwrap()
            .into_iter()
            .find(|fact| fact.text == "Sam's name is Sam.")
            .unwrap();
        let look = forget(&memory, &[], Target::Fact(repeat.id), false).unwrap();
        assert!(look
            .message_texts
            .iter()
            .any(|text| text.contains("favorite color")));
        let lost: Vec<_> = look.sources_lost.iter().map(|f| f.text.as_str()).collect();
        assert_eq!(lost, ["the user's name is Sam"]);
    }

    #[test]
    fn described_forgetting_also_covers_things_never_saved_as_facts() {
        let memory = Memory::in_memory().unwrap();
        said(&memory, "my ex is called Jordan", "Sorry to hear it ended.");
        said(&memory, "what time is it", "Noon.");
        let report = forget(&memory, &[], Target::Described("Jordan"), true).unwrap();
        assert!(report.facts.is_empty());
        assert_eq!(report.messages, 1);
        assert_eq!(
            report.describe(),
            "no saved fact matched “Jordan”; removed it from 1 saved message"
        );
        let nothing = forget(&memory, &[], Target::Described("sourdough"), true).unwrap();
        assert_eq!(
            nothing.describe(),
            "nothing saved matched “sourdough”, so there was nothing to forget"
        );
    }

    #[test]
    fn read_only_vaults_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let writable = Vault {
            path: dir.path().to_path_buf(),
            write: true,
        };
        let day = NaiveDate::from_ymd_opt(2026, 12, 6).unwrap();
        notes::write_fact(&writable, "likes green tea", day).unwrap();
        let read_only = Vault {
            write: false,
            ..writable
        };
        let memory = Memory::in_memory().unwrap();
        memory.remember("likes green tea").unwrap();
        let report = forget(
            &memory,
            std::slice::from_ref(&read_only),
            Target::Described("green tea"),
            true,
        )
        .unwrap();
        assert_eq!(report.facts.len(), 1);
        assert!(report.files.is_empty());
        assert!(notes::mirror_has_fact(&read_only, "likes green tea"));
    }
}
