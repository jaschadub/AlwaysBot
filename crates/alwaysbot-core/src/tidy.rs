//! Tidying memory while the user is away: remembered facts are checked
//! against the user's own words they came from, repeats go, facts a newer
//! one replaced go, and lessons that repeat each other go.
//!
//! The brain only proposes; this module decides. Facts the user set, edited
//! or pinned are never touched, a claim that a fact is wrong counts only
//! when the user's words it came from are there to check, and a tidy-up
//! that wants to take out too much changes nothing at all. Everything taken
//! out is kept in the `tidied` table for [`KEEP_DAYS`] days so it can be
//! put back (`alwaysbot memory restore`, the memory view), and forgetting
//! clears those copies as well.

use chrono::{DateTime, Duration, Utc};

use crate::forgetting::Mention;
use crate::journal::{self, Kind};
use crate::memory::{Fact, Learned, Memory, MemoryError, Role, StoredSummary, REDACTED};
use crate::notes::{self, Vault};

/// How long tidied things can still be put back.
pub const KEEP_DAYS: i64 = 30;
/// The least time between two tidy-ups on their own.
pub const EVERY_HOURS: i64 = 20;
/// How many facts there must be before a tidy-up on its own is worth it.
pub const MIN_FACTS: usize = 4;
/// The most facts one tidy-up reads, newest first, so a small model's
/// context is not overrun.
pub const MAX_FACTS: usize = 80;
/// The most lessons one tidy-up reads.
pub const MAX_LESSONS: usize = 20;
/// The longest quote of the user's own words shown with a fact.
const QUOTE_CHARS: usize = 160;
/// How the copy of a lesson is marked in the `tidied` table.
pub const LESSON: &str = "lesson";

/// What a tidy-up proposes for one fact or lesson.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Proposal {
    /// Fact `drop` says the same as fact `keep`.
    Same { keep: usize, drop: usize },
    /// The user's own words do not back fact `n` up.
    Wrong(usize),
    /// Newer fact `by` replaces fact `old`.
    Replaced { old: usize, by: usize },
    /// Lesson `n` repeats another or no longer helps.
    DropLesson(usize),
}

/// What the brain gets to read: facts and lessons, numbered.
#[derive(Debug, Clone, Default)]
pub struct Sheet {
    /// Facts, oldest first; `F1` is the first.
    pub facts: Vec<Fact>,
    /// The user's own words each fact came from, where still saved.
    pub quotes: Vec<Option<String>>,
    /// Lessons, oldest first; `L1` is the first.
    pub lessons: Vec<StoredSummary>,
}

fn shorten(text: &str, chars: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= chars {
        text
    } else {
        let cut: String = text.chars().take(chars - 1).collect();
        format!("{}…", cut.trim_end())
    }
}

/// Whether the user set this fact themselves, so no tidy-up may touch it.
pub fn locked(fact: &Fact) -> bool {
    fact.edited.is_some()
        || fact.pinned == Some(true)
        || matches!(fact.learned, Some(Learned::Settings))
}

impl Sheet {
    /// Reads what a tidy-up looks at from `memory`.
    pub fn read(memory: &Memory) -> Result<Sheet, MemoryError> {
        let facts = memory.facts(MAX_FACTS)?;
        let mut quotes = Vec::new();
        for fact in &facts {
            let quote = match fact.source {
                Some(id) => memory
                    .turn(id)?
                    .filter(|t| t.role == Role::User && t.text != REDACTED)
                    .map(|t| shorten(&t.text, QUOTE_CHARS)),
                None => None,
            };
            quotes.push(quote);
        }
        let mut lessons: Vec<StoredSummary> = memory
            .latest_summaries(journal::LOOKBACK)?
            .into_iter()
            .filter(|e| matches!(journal::split(&e.text), Some((Kind::Lesson, _))))
            .take(MAX_LESSONS)
            .collect();
        lessons.reverse();
        Ok(Sheet {
            facts,
            quotes,
            lessons,
        })
    }

    /// Whether there is anything to look at.
    pub fn is_empty(&self) -> bool {
        self.facts.len() < 2 && self.lessons.len() < 2
    }

    /// The list the brain reads.
    pub fn listing(&self) -> String {
        let mut out = String::new();
        if !self.facts.is_empty() {
            out.push_str("Facts:\n");
            for (i, (fact, quote)) in self.facts.iter().zip(&self.quotes).enumerate() {
                out.push_str(&format!("F{}: {}", i + 1, fact.text));
                if locked(fact) {
                    out.push_str("  (set by the user; keep)");
                } else if let Some(quote) = quote {
                    out.push_str(&format!("  (the user's words: \"{quote}\")"));
                } else if matches!(fact.learned, Some(Learned::Journal)) {
                    out.push_str("  (guessed by the journal after a conversation)");
                }
                out.push('\n');
            }
        }
        if !self.lessons.is_empty() {
            out.push_str("Lessons:\n");
            for (i, lesson) in self.lessons.iter().enumerate() {
                let text = journal::split(&lesson.text).map_or(lesson.text.as_str(), |(_, t)| t);
                out.push_str(&format!("L{}: {text}\n", i + 1));
            }
        }
        out
    }
}

/// Instructions for the brain that tidies.
pub fn tidy_prompt(name: &str) -> String {
    format!(
        "You tidy the memory of {name}, a desktop companion. You get its list of facts \
         about the user and the lessons it wrote for itself. Point out only clear problems, \
         one per line, in exactly one of these forms:\n\
         Same: F2 = F7   (F7 says the same thing as F2, so F7 can go)\n\
         Wrong: F5   (the user's words shown with F5 do not say that; use it only when the \
         words are shown)\n\
         Replaced: F4 by F9   (F9 is newer and changes what F4 says, such as a new city)\n\
         Lesson: L3   (L3 repeats another lesson or is too vague to help)\n\
         Never point at a fact marked \"keep\". When in doubt, leave it. If nothing needs \
         changing, answer only: Nothing"
    )
}

fn number(text: &str, prefix: char) -> Option<usize> {
    let text = text
        .trim()
        .trim_matches(|c: char| c == '.' || c == ',' || c == ')');
    let rest = text
        .strip_prefix(prefix)
        .or_else(|| text.strip_prefix(prefix.to_ascii_lowercase()))?;
    rest.trim().parse::<usize>().ok().filter(|n| *n > 0)
}

/// Reads the brain's answer. Lines in any other form are skipped.
pub fn parse(reply: &str) -> Vec<Proposal> {
    let mut found = Vec::new();
    for line in reply.lines() {
        let line = line
            .trim()
            .trim_start_matches(['-', '*', '•', '#', ' '])
            .trim();
        let Some((label, rest)) = line.split_once(':') else {
            continue;
        };
        // Anything after the parts it needs, such as a reason, is dropped.
        let rest = rest.split(['(', ';']).next().unwrap_or("").trim();
        let proposal = match label.trim().trim_matches('*').to_lowercase().as_str() {
            "same" => rest.split_once('=').and_then(|(a, b)| {
                let keep = number(a, 'F')?;
                let drop = number(b.split_whitespace().next()?, 'F')?;
                (keep != drop).then_some(Proposal::Same { keep, drop })
            }),
            "wrong" => {
                number(rest.split_whitespace().next().unwrap_or(""), 'F').map(Proposal::Wrong)
            }
            "replaced" => {
                let lower = rest.to_lowercase();
                lower.split_once(" by ").and_then(|(a, b)| {
                    let old = number(a, 'F')?;
                    let by = number(b.split_whitespace().next()?, 'F')?;
                    (old != by).then_some(Proposal::Replaced { old, by })
                })
            }
            "lesson" => {
                number(rest.split_whitespace().next().unwrap_or(""), 'L').map(Proposal::DropLesson)
            }
            _ => None,
        };
        if let Some(p) = proposal {
            if !found.contains(&p) {
                found.push(p);
            }
        }
    }
    found
}

/// One thing a tidy-up takes out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removal {
    Fact {
        fact: Fact,
        reason: String,
    },
    Lesson {
        entry: StoredSummary,
        reason: String,
    },
}

impl Removal {
    /// The words that were taken out.
    pub fn text(&self) -> &str {
        match self {
            Removal::Fact { fact, .. } => &fact.text,
            Removal::Lesson { entry, .. } => &entry.text,
        }
    }

    pub fn reason(&self) -> &str {
        match self {
            Removal::Fact { reason, .. } | Removal::Lesson { reason, .. } => reason,
        }
    }
}

/// What a tidy-up decided.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub removals: Vec<Removal>,
    /// Proposals that were turned down, with why, for `--dry-run`.
    pub refused: Vec<String>,
    /// Set when the brain wanted to take out so much that nothing is done.
    pub too_much: bool,
}

/// The most a single tidy-up may take out of `n` things.
pub fn most_removals(n: usize) -> usize {
    (n / 4).max(2)
}

fn normalized(text: &str) -> String {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether two facts are about the same thing: they share keywords.
fn related(a: &str, b: &str) -> bool {
    Mention::new(a).shares_with(b)
}

/// Decides what goes. Exact repeats (the same words but for case and
/// punctuation) go without the brain; the brain's proposals pass only the
/// checks in the module comment.
pub fn plan(sheet: &Sheet, proposals: &[Proposal]) -> Plan {
    let mut plan = Plan::default();
    let mut gone: Vec<usize> = Vec::new();
    let fact = |n: usize| sheet.facts.get(n.wrapping_sub(1));

    // Exact repeats: the older one stays.
    for (i, a) in sheet.facts.iter().enumerate() {
        if gone.contains(&i) {
            continue;
        }
        for (j, b) in sheet.facts.iter().enumerate().skip(i + 1) {
            if !gone.contains(&j) && !locked(b) && normalized(&a.text) == normalized(&b.text) {
                gone.push(j);
                plan.removals.push(Removal::Fact {
                    fact: b.clone(),
                    reason: format!("the same as “{}”", a.text),
                });
            }
        }
    }

    let mut from_brain = 0;
    for proposal in proposals {
        let (target, reason) = match *proposal {
            Proposal::Same { keep, drop } => match (fact(keep), fact(drop)) {
                (Some(k), Some(d)) if related(&k.text, &d.text) => {
                    (drop, format!("says the same as “{}”", k.text))
                }
                _ => {
                    plan.refused
                        .push(format!("{proposal:?}: not about the same thing"));
                    continue;
                }
            },
            Proposal::Wrong(n) => match (fact(n), sheet.quotes.get(n.wrapping_sub(1))) {
                (Some(_), Some(Some(quote))) => (
                    n,
                    format!("your words were “{quote}”, which do not say that"),
                ),
                _ => {
                    plan.refused.push(format!(
                        "{proposal:?}: no words of the user's to check it by"
                    ));
                    continue;
                }
            },
            Proposal::Replaced { old, by } => match (fact(old), fact(by)) {
                (Some(o), Some(b)) if by > old && related(&o.text, &b.text) => {
                    (old, format!("replaced by the newer “{}”", b.text))
                }
                _ => {
                    plan.refused.push(format!(
                        "{proposal:?}: not a newer fact about the same thing"
                    ));
                    continue;
                }
            },
            Proposal::DropLesson(n) => {
                let Some(entry) = sheet.lessons.get(n.wrapping_sub(1)) else {
                    plan.refused.push(format!("{proposal:?}: no such lesson"));
                    continue;
                };
                if plan
                    .removals
                    .iter()
                    .any(|r| matches!(r, Removal::Lesson { entry: e, .. } if e.id == entry.id))
                {
                    continue;
                }
                from_brain += 1;
                plan.removals.push(Removal::Lesson {
                    entry: entry.clone(),
                    reason: "repeated another lesson or was too vague".to_string(),
                });
                continue;
            }
        };
        let i = target - 1;
        let Some(f) = sheet.facts.get(i) else {
            continue;
        };
        if locked(f) {
            plan.refused.push(format!("{proposal:?}: set by the user"));
            continue;
        }
        if gone.contains(&i) {
            continue;
        }
        gone.push(i);
        from_brain += 1;
        plan.removals.push(Removal::Fact {
            fact: f.clone(),
            reason,
        });
    }

    let n = sheet.facts.len() + sheet.lessons.len();
    if from_brain > most_removals(n) {
        plan.too_much = true;
        plan.removals.clear();
    }
    plan
}

/// Carries out `plan`: each fact or lesson goes to the `tidied` table, and
/// a fact also leaves the `Memory.md` mirror in writable vaults. `run`
/// names this tidy-up.
pub fn apply(memory: &Memory, vaults: &[Vault], plan: &Plan, run: &str) -> Result<(), MemoryError> {
    for removal in &plan.removals {
        match removal {
            Removal::Fact { fact, reason } => {
                memory.tidy_away(fact, reason, run)?;
                for vault in vaults.iter().filter(|v| v.write) {
                    let _ = notes::remove_fact(vault, &fact.text);
                }
            }
            Removal::Lesson { entry, reason } => {
                let copy = Fact {
                    id: entry.id,
                    text: entry.text.clone(),
                    at: entry.at,
                    source: None,
                    learned: None,
                    edited: None,
                    pinned: None,
                };
                memory.tidy_away_lesson(&copy, reason, run)?;
            }
        }
    }
    Ok(())
}

/// Whether a tidy-up on its own is due: there are enough facts, the last
/// one was long enough ago and memory changed since.
pub fn due(memory: &Memory, now: DateTime<Utc>) -> Result<bool, MemoryError> {
    if memory.private()? || memory.facts(MIN_FACTS)?.len() < MIN_FACTS {
        return Ok(false);
    }
    if let Some(at) = memory.tidied_at()? {
        if now - at < Duration::hours(EVERY_HOURS) {
            return Ok(false);
        }
    }
    Ok(memory.last_tidy_mark()? != Some(memory.tidy_mark()?))
}

/// Drops tidied copies older than [`KEEP_DAYS`].
pub fn expire(memory: &Memory, now: DateTime<Utc>) -> Result<usize, MemoryError> {
    memory.drop_tidied(|row| {
        DateTime::parse_from_rfc3339(&row.run)
            .map(|at| now - at.with_timezone(&Utc) > Duration::days(KEEP_DAYS))
            .unwrap_or(true)
    })
}

/// One line for the chat or the command line, such as "tidied my memory:
/// took out 2 facts and 1 lesson".
pub fn describe(plan: &Plan) -> String {
    if plan.too_much {
        return "tidy-up skipped: the model wanted to take out too much, so nothing changed"
            .to_string();
    }
    let facts = plan
        .removals
        .iter()
        .filter(|r| matches!(r, Removal::Fact { .. }))
        .count();
    let lessons = plan.removals.len() - facts;
    if facts + lessons == 0 {
        return "tidied my memory: nothing needed changing".to_string();
    }
    let mut parts = Vec::new();
    if facts > 0 {
        parts.push(format!("{facts} fact{}", if facts == 1 { "" } else { "s" }));
    }
    if lessons > 0 {
        parts.push(format!(
            "{lessons} lesson{}",
            if lessons == 1 { "" } else { "s" }
        ));
    }
    format!(
        "tidied my memory: took out {}; /known lists them to put back",
        parts.join(" and ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fact(id: i64, text: &str) -> Fact {
        Fact {
            id,
            text: text.to_string(),
            at: Utc::now(),
            source: None,
            learned: Some(Learned::Conversation),
            edited: None,
            pinned: None,
        }
    }

    fn sheet(facts: &[&str]) -> Sheet {
        Sheet {
            facts: facts
                .iter()
                .enumerate()
                .map(|(i, t)| fact(i as i64 + 1, t))
                .collect(),
            quotes: vec![None; facts.len()],
            lessons: Vec::new(),
        }
    }

    #[test]
    fn reads_the_four_forms_and_skips_the_rest() {
        let reply = "Here you go:\n- Same: F2 = F7 (both about tea)\nWrong: F5.\n\
                     Replaced: F4 by F9\nLesson: L3\nPin: F1\nNothing";
        assert_eq!(
            parse(reply),
            [
                Proposal::Same { keep: 2, drop: 7 },
                Proposal::Wrong(5),
                Proposal::Replaced { old: 4, by: 9 },
                Proposal::DropLesson(3),
            ]
        );
        assert!(parse("Nothing").is_empty());
        assert!(parse("Same: F2 = F2").is_empty());
    }

    #[test]
    fn exact_repeats_go_without_the_brain() {
        let s = sheet(&["Likes green tea", "has a cat", "likes green tea."]);
        let plan = plan(&s, &[]);
        assert_eq!(plan.removals.len(), 1);
        assert_eq!(plan.removals[0].text(), "likes green tea.");
    }

    #[test]
    fn a_wrong_claim_needs_the_users_words() {
        let mut s = sheet(&["lives in Lisbon", "has a cat", "a", "b", "c", "d", "e", "f"]);
        let refused = plan(&s, &[Proposal::Wrong(1)]);
        assert!(refused.removals.is_empty());
        s.quotes[0] = Some("what's the weather in Lisbon?".to_string());
        let taken = plan(&s, &[Proposal::Wrong(1)]);
        assert_eq!(taken.removals.len(), 1);
        assert!(taken.removals[0].reason().contains("weather in Lisbon"));
    }

    #[test]
    fn replaced_needs_a_newer_fact_about_the_same_thing() {
        let s = sheet(&[
            "lives in Lisbon",
            "has a cat",
            "lives in Porto now",
            "x",
            "y",
            "z",
            "w",
            "v",
        ]);
        assert_eq!(
            plan(&s, &[Proposal::Replaced { old: 1, by: 3 }])
                .removals
                .len(),
            1
        );
        assert!(plan(&s, &[Proposal::Replaced { old: 3, by: 1 }])
            .removals
            .is_empty());
        assert!(plan(&s, &[Proposal::Replaced { old: 1, by: 2 }])
            .removals
            .is_empty());
    }

    #[test]
    fn facts_the_user_set_are_never_touched() {
        let mut s = sheet(&["likes tea", "likes tea a lot", "x", "y", "z", "w", "v", "u"]);
        s.facts[1].edited = Some(Utc::now());
        assert!(plan(&s, &[Proposal::Same { keep: 1, drop: 2 }])
            .removals
            .is_empty());
        s.facts[1].edited = None;
        s.facts[1].pinned = Some(true);
        assert!(plan(&s, &[Proposal::Same { keep: 1, drop: 2 }])
            .removals
            .is_empty());
        s.facts[1].pinned = None;
        assert_eq!(
            plan(&s, &[Proposal::Same { keep: 1, drop: 2 }])
                .removals
                .len(),
            1
        );
        assert!(s.listing().contains("F2: likes tea a lot"));
    }

    #[test]
    fn a_tidy_up_that_wants_too_much_changes_nothing() {
        let s = sheet(&["tea a", "tea b", "tea c", "tea d"]);
        let wild = [
            Proposal::Same { keep: 1, drop: 2 },
            Proposal::Same { keep: 1, drop: 3 },
            Proposal::Same { keep: 1, drop: 4 },
        ];
        let p = plan(&s, &wild);
        assert!(p.too_much);
        assert!(p.removals.is_empty());
        assert!(describe(&p).contains("nothing changed"));
    }

    #[test]
    fn tidied_facts_and_lessons_can_be_put_back() {
        let memory = Memory::in_memory().unwrap();
        memory.remember("likes green tea").unwrap();
        memory.remember("Likes green tea!").unwrap();
        memory.add_summary("s1", "Lesson: Ask first.").unwrap();
        memory.add_summary("s1", "Lesson: ask first").unwrap();
        let mut s = Sheet::read(&memory).unwrap();
        assert_eq!(s.lessons.len(), 2);
        let p = plan(&s, &[Proposal::DropLesson(2)]);
        apply(&memory, &[], &p, &Utc::now().to_rfc3339()).unwrap();
        assert_eq!(memory.facts(10).unwrap().len(), 1);
        assert_eq!(memory.stored_summaries().unwrap().len(), 1);
        let tidied = memory.tidied().unwrap();
        assert_eq!(tidied.len(), 2);
        for row in tidied {
            assert!(memory.restore_tidied(row.id).unwrap());
        }
        assert_eq!(memory.facts(10).unwrap().len(), 2);
        assert_eq!(memory.stored_summaries().unwrap().len(), 2);
        s = Sheet::read(&memory).unwrap();
        assert_eq!(s.facts.len(), 2);
    }

    #[test]
    fn due_once_a_day_and_only_after_a_change() {
        let memory = Memory::in_memory().unwrap();
        for f in ["a cat", "a dog", "tea", "rain"] {
            memory.remember(f).unwrap();
        }
        let now = Utc::now();
        assert!(due(&memory, now).unwrap());
        memory.mark_tidied().unwrap();
        assert!(!due(&memory, now).unwrap());
        let tomorrow = now + Duration::hours(EVERY_HOURS + 1);
        assert!(!due(&memory, tomorrow).unwrap(), "nothing changed");
        memory.remember("snow").unwrap();
        assert!(due(&memory, tomorrow).unwrap());
        memory.set_private(true).unwrap();
        assert!(!due(&memory, tomorrow).unwrap());
    }

    #[test]
    fn old_copies_expire() {
        let memory = Memory::in_memory().unwrap();
        memory.remember("likes tea").unwrap();
        let f = memory.facts(1).unwrap().remove(0);
        let long_ago = (Utc::now() - Duration::days(KEEP_DAYS + 1)).to_rfc3339();
        memory.tidy_away(&f, "test", &long_ago).unwrap();
        assert_eq!(expire(&memory, Utc::now()).unwrap(), 1);
        assert!(memory.tidied().unwrap().is_empty());
    }
}
