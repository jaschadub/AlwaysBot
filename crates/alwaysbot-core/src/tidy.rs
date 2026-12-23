//! Tidying memory while the user is away: remembered facts are checked
//! against the user's own words they came from, repeats go, facts a newer
//! one replaced go, and lessons that repeat each other go.
//!
//! The brain only proposes; this module decides. Facts the user set,
//! edited, pinned or chose to keep are never touched, a claim that a fact
//! is wrong counts only when the user's whole message it came from is
//! there to check, and a tidy-up that wants to take out too much changes
//! nothing at all. By default nothing goes on its own: what a tidy-up
//! finds waits as a suggestion until the user takes it out or keeps it
//! (`memory.tidy_ask`). Everything taken out is kept in the `tidied` table
//! for [`KEEP_DAYS`] days so it can be put back (`alwaysbot memory
//! restore`, the memory view), and forgetting clears those copies and
//! suggestions as well. Each step checks the fact again as it is now, so
//! a change the user made while the brain was thinking wins.

use chrono::{DateTime, Duration, Utc};

use crate::forgetting::Mention;
use crate::journal::{self, Kind};
use crate::memory::{
    Accepted, Fact, Learned, Memory, MemoryError, Role, StoredSummary, Tidied, REDACTED,
};
use crate::notes::{self, Vault};

/// How long tidied things can still be put back, and suggestions wait.
pub const KEEP_DAYS: i64 = 30;
/// The least time between two tidy-ups on their own.
pub const EVERY_HOURS: i64 = 20;
/// How many facts there must be before a tidy-up on its own is worth it.
pub const MIN_FACTS: usize = 4;
/// The most facts one tidy-up hands the brain. Each run reads the next
/// batch, so a small model's context (often 4,096 tokens with Ollama,
/// which cuts the start of a longer prompt without saying so) holds the
/// instructions and the whole list.
pub const MAX_FACTS: usize = 30;
/// The most lessons one tidy-up reads.
pub const MAX_LESSONS: usize = 12;
/// The most facts the brain may take out in one tidy-up.
pub const MOST_FACTS: usize = 5;
/// The most lessons the brain may take out in one tidy-up.
pub const MOST_LESSONS: usize = 3;
/// The longest quote of the user's own words shown with a fact.
const QUOTE_CHARS: usize = 160;
/// The longest quote of the bot's line before them.
const ASKED_CHARS: usize = 120;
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

/// The user's words a fact came from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Quote {
    /// The user's message, shortened to [`QUOTE_CHARS`].
    pub words: String,
    /// Whether it was cut short, so it may not hold what the fact says.
    pub cut: bool,
    /// The bot's line just before, which a short answer such as "yes"
    /// replies to.
    pub asked: Option<String>,
}

/// What the brain gets to read: facts and lessons, numbered.
#[derive(Debug, Clone, Default)]
pub struct Sheet {
    /// This run's batch of facts, oldest first; `F1` is the first.
    pub facts: Vec<Fact>,
    /// The user's own words each fact came from, where still saved.
    pub quotes: Vec<Option<Quote>>,
    /// Lessons, oldest first; `L1` is the first.
    pub lessons: Vec<StoredSummary>,
    /// Every fact, oldest first, for exact repeats, which need no brain.
    pub all: Vec<Fact>,
    /// The number of the last fact in the batch, where the next run's
    /// batch starts after; `None` when every fact fits in one.
    pub cursor: Option<i64>,
}

fn shorten(text: &str, chars: usize) -> (String, bool) {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= chars {
        (text, false)
    } else {
        let cut: String = text.chars().take(chars - 1).collect();
        (format!("{}…", cut.trim_end()), true)
    }
}

/// Whether the user set this fact themselves or chose to keep it, so no
/// tidy-up may touch it.
pub fn locked(fact: &Fact) -> bool {
    fact.edited.is_some()
        || fact.pinned == Some(true)
        || fact.kept
        || matches!(fact.learned, Some(Learned::Settings))
}

/// Picks this run's batch from `all` (oldest first): up to `size` facts
/// after fact number `cursor`, going round to the start when the end is
/// reached. The batch comes back oldest first, with the number of the
/// last fact read, where the next batch starts after.
pub fn batch(all: &[Fact], cursor: i64, size: usize) -> (Vec<Fact>, Option<i64>) {
    if all.len() <= size {
        return (all.to_vec(), None);
    }
    let start = all.iter().position(|f| f.id > cursor).unwrap_or(0);
    let mut picked: Vec<Fact> = all.iter().cycle().skip(start).take(size).cloned().collect();
    let end = picked.last().map(|f| f.id);
    picked.sort_by_key(|f| f.id);
    (picked, end)
}

impl Sheet {
    /// Reads what a tidy-up looks at from `memory`.
    pub fn read(memory: &Memory) -> Result<Sheet, MemoryError> {
        let all = memory.facts(usize::MAX)?;
        let waiting: Vec<Tidied> = memory
            .tidied()?
            .into_iter()
            .filter(|t| t.proposed)
            .collect();
        // Facts that already wait on the user are not handed over again.
        let open: Vec<Fact> = all
            .iter()
            .filter(|f| !waiting.iter().any(|t| !t.lesson && t.fact.id == f.id))
            .cloned()
            .collect();
        let (facts, cursor) = batch(&open, memory.tidy_cursor()?, MAX_FACTS);
        let mut quotes = Vec::new();
        for fact in &facts {
            let quote = match fact.source {
                Some(id) => match memory
                    .turn(id)?
                    .filter(|t| t.role == Role::User && t.text != REDACTED)
                {
                    Some(turn) => {
                        let (words, cut) = shorten(&turn.text, QUOTE_CHARS);
                        let asked = memory
                            .turn(id - 1)?
                            .filter(|t| t.role == Role::Bot && t.text != REDACTED)
                            .map(|t| shorten(&t.text, ASKED_CHARS).0);
                        Some(Quote { words, cut, asked })
                    }
                    None => None,
                },
                None => None,
            };
            quotes.push(quote);
        }
        let mut lessons: Vec<StoredSummary> = memory
            .latest_summaries(journal::LOOKBACK)?
            .into_iter()
            .filter(|e| matches!(journal::split(&e.text), Some((Kind::Lesson, _))))
            .filter(|e| !waiting.iter().any(|t| t.lesson && t.fact.id == e.id))
            .take(MAX_LESSONS)
            .collect();
        lessons.reverse();
        Ok(Sheet {
            facts,
            quotes,
            lessons,
            all,
            cursor,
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
                    if let Some(asked) = &quote.asked {
                        out.push_str(&format!("  (you had said: \"{asked}\";"));
                        out.push_str(&format!(" the user answered: \"{}\")", quote.words));
                    } else {
                        out.push_str(&format!("  (the user's words: \"{}\")", quote.words));
                    }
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
         Wrong: F5   (the words shown with F5, read together with what you had said \
         before them, do not say that; use it only when the words are shown)\n\
         Replaced: F4 by F9   (F9 is newer and changes the very thing F4 says, such as \
         a new city for the old one; facts about different things in the same area, \
         such as miles for distance and Fahrenheit for temperature, are not replaced)\n\
         Lesson: L3   (L3 repeats another lesson or is too vague to help)\n\
         Never point at a fact marked \"keep\". Point out at most five facts and three \
         lessons. When in doubt, leave it. If nothing needs changing, answer only: Nothing"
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

/// The most a single tidy-up may take out of `n` things, never more than
/// `cap`.
pub fn most_removals(n: usize, cap: usize) -> usize {
    (n / 4).max(2).min(cap)
}

fn normalized(text: &str) -> String {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether two facts are about the same thing: they share a keyword.
/// Enough for "replaced by" ("lives in Lisbon", "lives in Porto now").
fn related(a: &str, b: &str) -> bool {
    Mention::new(a).shares_with(b)
}

/// Whether fact `drop` says nothing that fact `keep` does not: every
/// keyword of `drop` is in `keep`. So "plays chess" is not covered by
/// "plays guitar", and "has a cat named Miso" is not covered by "has a
/// cat" (the name would be lost), while "likes green tea" is covered by
/// "enjoys green tea".
pub fn covers(keep: &str, drop: &str) -> bool {
    let words = Mention::new(drop);
    !words.keywords().is_empty()
        && words
            .keywords()
            .iter()
            .all(|k| Mention::new(k).shares_with(keep))
}

/// Decides what goes. Exact repeats (the same words but for case and
/// punctuation) go without the brain; the brain's proposals pass only the
/// checks in the module comment.
pub fn plan(sheet: &Sheet, proposals: &[Proposal]) -> Plan {
    let mut plan = Plan::default();
    let fact = |n: usize| sheet.facts.get(n.wrapping_sub(1));
    // Fact numbers (ids) already going.
    let mut gone: Vec<i64> = Vec::new();

    // Exact repeats across every fact: the older one stays.
    let all = if sheet.all.is_empty() {
        &sheet.facts
    } else {
        &sheet.all
    };
    for (i, a) in all.iter().enumerate() {
        if gone.contains(&a.id) {
            continue;
        }
        for b in all.iter().skip(i + 1) {
            if !gone.contains(&b.id) && !locked(b) && normalized(&a.text) == normalized(&b.text) {
                gone.push(b.id);
                plan.removals.push(Removal::Fact {
                    fact: b.clone(),
                    reason: format!("the same as “{}”", a.text),
                });
            }
        }
    }

    let (mut facts_from_brain, mut lessons_from_brain) = (0, 0);
    for proposal in proposals {
        // The fact to take out, the fact that must stay for it to go
        // (taking out both of two alike facts would lose what they say),
        // and why.
        let (target, stays, reason) = match *proposal {
            Proposal::Same { keep, drop } => match (fact(keep), fact(drop)) {
                (Some(k), Some(d)) if covers(&k.text, &d.text) => {
                    (drop, Some(k.id), format!("says the same as “{}”", k.text))
                }
                _ => {
                    plan.refused.push(format!(
                        "{proposal:?}: it says something the other does not"
                    ));
                    continue;
                }
            },
            Proposal::Wrong(n) => match (fact(n), sheet.quotes.get(n.wrapping_sub(1))) {
                (Some(_), Some(Some(quote))) if !quote.cut => (
                    n,
                    None,
                    format!("your words were “{}”, which do not say that", quote.words),
                ),
                (Some(_), Some(Some(_))) => {
                    plan.refused.push(format!(
                        "{proposal:?}: the user's message was too long to show whole"
                    ));
                    continue;
                }
                _ => {
                    plan.refused.push(format!(
                        "{proposal:?}: no words of the user's to check it by"
                    ));
                    continue;
                }
            },
            Proposal::Replaced { old, by } => match (fact(old), fact(by)) {
                (Some(o), Some(b)) if by > old && related(&o.text, &b.text) => (
                    old,
                    Some(b.id),
                    format!("replaced by the newer “{}”", b.text),
                ),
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
                lessons_from_brain += 1;
                plan.removals.push(Removal::Lesson {
                    entry: entry.clone(),
                    reason: "repeats another note or is too vague to help".to_string(),
                });
                continue;
            }
        };
        let Some(f) = sheet.facts.get(target - 1) else {
            continue;
        };
        if locked(f) {
            plan.refused.push(format!("{proposal:?}: set by the user"));
            continue;
        }
        if gone.contains(&f.id) {
            continue;
        }
        if stays.is_some_and(|id| gone.contains(&id)) {
            plan.refused.push(format!(
                "{proposal:?}: the fact it points to is going too, so neither would stay"
            ));
            continue;
        }
        gone.push(f.id);
        facts_from_brain += 1;
        plan.removals.push(Removal::Fact {
            fact: f.clone(),
            reason,
        });
    }

    if facts_from_brain > most_removals(sheet.facts.len(), MOST_FACTS)
        || lessons_from_brain > most_removals(sheet.lessons.len(), MOST_LESSONS)
    {
        plan.too_much = true;
        plan.removals.clear();
    }
    plan
}

/// Whether a fact may still go as planned: it is still remembered with
/// the same words and the user has not locked it since.
fn still_there(memory: &Memory, fact: &Fact) -> Result<bool, MemoryError> {
    Ok(memory
        .fact(fact.id)?
        .is_some_and(|now| now.text == fact.text && !locked(&now)))
}

fn lesson_still_there(memory: &Memory, entry: &StoredSummary) -> Result<bool, MemoryError> {
    Ok(memory
        .stored_summaries()?
        .iter()
        .any(|e| e.id == entry.id && e.text == entry.text))
}

fn lesson_copy(entry: &StoredSummary) -> Fact {
    Fact {
        id: entry.id,
        text: entry.text.clone(),
        at: entry.at,
        source: None,
        learned: None,
        edited: None,
        pinned: None,
        kept: false,
    }
}

/// Takes a fact's line out of the writable vaults' `Memory.md`; whether
/// any was there.
fn unmirror(vaults: &[Vault], text: &str) -> bool {
    let mut any = false;
    for vault in vaults.iter().filter(|v| v.write) {
        any |= notes::remove_fact(vault, text).unwrap_or(false);
    }
    any
}

/// Carries out `plan`: each fact or lesson goes to the `tidied` table, and
/// a fact also leaves the `Memory.md` mirror in writable vaults. `run`
/// names this tidy-up. Anything the user changed, pinned, kept or forgot
/// since the plan was made is left alone. Gives how many went.
pub fn apply(
    memory: &Memory,
    vaults: &[Vault],
    plan: &Plan,
    run: &str,
) -> Result<usize, MemoryError> {
    let mut taken = 0;
    for removal in &plan.removals {
        match removal {
            Removal::Fact { fact, reason } => {
                if !still_there(memory, fact)? {
                    continue;
                }
                let row = memory.tidy_away(fact, reason, run)?;
                if unmirror(vaults, &fact.text) {
                    memory.set_tidied_mirrored(row)?;
                }
            }
            Removal::Lesson { entry, reason } => {
                if !lesson_still_there(memory, entry)? {
                    continue;
                }
                memory.tidy_away_lesson(&lesson_copy(entry), reason, run)?;
            }
        }
        taken += 1;
    }
    Ok(taken)
}

/// Saves `plan` as suggestions for the user instead of carrying it out.
/// Gives how many new suggestions there are.
pub fn propose(memory: &Memory, plan: &Plan, run: &str) -> Result<usize, MemoryError> {
    let mut added = 0;
    for removal in &plan.removals {
        let saved = match removal {
            Removal::Fact { fact, reason } => {
                still_there(memory, fact)? && memory.propose_tidy(fact, false, reason, run)?
            }
            Removal::Lesson { entry, reason } => {
                lesson_still_there(memory, entry)?
                    && memory.propose_tidy(&lesson_copy(entry), true, reason, run)?
            }
        };
        if saved {
            added += 1;
        }
    }
    Ok(added)
}

/// Takes out what suggestion `id` points to, the user having said yes,
/// unless it changed since. `None` when there is no such suggestion.
pub fn accept(
    memory: &Memory,
    vaults: &[Vault],
    id: i64,
    now: DateTime<Utc>,
) -> Result<Option<Accepted>, MemoryError> {
    let done = memory.accept_tidied(id, &now.to_rfc3339(), |f| !locked(f))?;
    if let Some(Accepted::Taken(row)) = &done {
        if !row.lesson && unmirror(vaults, &row.fact.text) {
            memory.set_tidied_mirrored(row.id)?;
        }
    }
    Ok(done)
}

/// Puts back tidied copy (or turns down suggestion) `id`, writing its
/// `Memory.md` line again where taking it out removed one.
pub fn restore(memory: &Memory, vaults: &[Vault], id: i64) -> Result<Option<Tidied>, MemoryError> {
    let row = memory.restore_tidied(id)?;
    if let Some(row) = &row {
        if row.mirrored && !row.proposed && !row.lesson {
            let today = chrono::Local::now().date_naive();
            for vault in vaults.iter().filter(|v| v.write) {
                if !notes::mirror_has_fact(vault, &row.fact.text) {
                    let _ = notes::write_fact(vault, &row.fact.text, today);
                }
            }
        }
    }
    Ok(row)
}

/// The suggestions waiting for the user.
pub fn waiting(memory: &Memory) -> Result<Vec<Tidied>, MemoryError> {
    Ok(memory
        .tidied()?
        .into_iter()
        .filter(|t| t.proposed)
        .collect())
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

/// Notes that a tidy-up ran, and where its batch ended.
pub fn finished(memory: &Memory, sheet: &Sheet) -> Result<(), MemoryError> {
    if let Some(cursor) = sheet.cursor {
        memory.set_tidy_cursor(cursor)?;
    }
    memory.mark_tidied()
}

/// Drops tidied copies and suggestions older than [`KEEP_DAYS`].
pub fn expire(memory: &Memory, now: DateTime<Utc>) -> Result<usize, MemoryError> {
    memory.drop_tidied(|row| {
        DateTime::parse_from_rfc3339(&row.run)
            .map(|at| now - at.with_timezone(&Utc) > Duration::days(KEEP_DAYS))
            .unwrap_or(true)
    })
}

fn counted(plan: &Plan) -> String {
    let facts = plan
        .removals
        .iter()
        .filter(|r| matches!(r, Removal::Fact { .. }))
        .count();
    let lessons = plan.removals.len() - facts;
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
    parts.join(" and ")
}

/// One line for the chat or the command line, such as "tidied my memory:
/// took out 2 facts and 1 lesson".
pub fn describe(plan: &Plan) -> String {
    if plan.too_much {
        return "tidy-up skipped: the model wanted to take out too much, so nothing changed"
            .to_string();
    }
    if plan.removals.is_empty() {
        return "tidied my memory: nothing needed changing".to_string();
    }
    format!(
        "tidied my memory: took out {}; /known lists them to put back",
        counted(plan)
    )
}

/// The line for a tidy-up that only suggested. One suggestion is named
/// with its words and reason, so the user can tell what it means without
/// opening anything; several are counted. The chat shows notes in
/// parentheses, so this line has none of its own.
pub fn describe_suggested(plan: &Plan) -> String {
    if plan.too_much || plan.removals.is_empty() {
        return describe(plan);
    }
    if let [one] = plan.removals.as_slice() {
        let (what, text) = match one {
            Removal::Fact { fact, .. } => ("this fact about you", fact.text.clone()),
            Removal::Lesson { entry, .. } => (
                "this note I wrote for myself",
                journal::split(&entry.text)
                    .map_or(entry.text.clone(), |(_, text)| text.to_string()),
            ),
        };
        let (text, _) = shorten(&text, QUOTE_CHARS);
        return format!(
            "memory tidy-up: I could drop {what}, “{text}”: {}. Nothing goes \
             unless you say so; type /known to drop it or keep it",
            one.reason()
        );
    }
    format!(
        "memory tidy-up: I could drop {}. Nothing goes unless you say so; type \
         /known to see each one and drop it or keep it",
        counted(plan)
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
            kept: false,
        }
    }

    fn quote(words: &str) -> Option<Quote> {
        Some(Quote {
            words: words.to_string(),
            cut: false,
            asked: None,
        })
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
            all: Vec::new(),
            cursor: None,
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
        s.quotes[0] = quote("what's the weather in Lisbon?");
        let taken = plan(&s, &[Proposal::Wrong(1)]);
        assert_eq!(taken.removals.len(), 1);
        assert!(taken.removals[0].reason().contains("weather in Lisbon"));
        // A message cut short may hold the words further on.
        s.quotes[0].as_mut().unwrap().cut = true;
        assert!(plan(&s, &[Proposal::Wrong(1)]).removals.is_empty());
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
        let mut s = sheet(&["likes tea a lot", "likes tea", "x", "y", "z", "w", "v", "u"]);
        let same = [Proposal::Same { keep: 1, drop: 2 }];
        s.facts[1].edited = Some(Utc::now());
        assert!(plan(&s, &same).removals.is_empty());
        s.facts[1].edited = None;
        s.facts[1].pinned = Some(true);
        assert!(plan(&s, &same).removals.is_empty());
        s.facts[1].pinned = None;
        s.facts[1].kept = true;
        assert!(
            plan(&s, &same).removals.is_empty(),
            "kept through a tidy-up"
        );
        s.facts[1].kept = false;
        assert_eq!(plan(&s, &same).removals.len(), 1);
        assert!(s.listing().contains("F1: likes tea a lot"));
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
    fn a_single_suggestion_is_named_without_parentheses() {
        let memory = Memory::in_memory().unwrap();
        memory.add_summary("s1", "Lesson: Ask first.").unwrap();
        memory.add_summary("s1", "Lesson: ask first").unwrap();
        let s = Sheet::read(&memory).unwrap();
        let line = describe_suggested(&plan(&s, &[Proposal::DropLesson(2)]));
        assert!(line.contains("note I wrote for myself"), "{line}");
        assert!(line.contains("“ask first”"), "{line}");
        assert!(line.contains("/known"), "{line}");
        assert!(!line.contains('(') && !line.contains("Lesson:"), "{line}");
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
            assert!(memory.restore_tidied(row.id).unwrap().is_some());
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

    #[test]
    fn two_facts_pointing_at_each_other_keep_one() {
        let s = sheet(&[
            "works at Acme as a nurse",
            "works at Acme as nurse",
            "a",
            "b",
            "c",
            "d",
            "e",
            "g",
        ]);
        let p = plan(
            &s,
            &[
                Proposal::Same { keep: 1, drop: 2 },
                Proposal::Same { keep: 2, drop: 1 },
            ],
        );
        assert_eq!(p.removals.len(), 1);
        assert_eq!(p.removals[0].text(), "works at Acme as nurse");
        let p = plan(
            &s,
            &[
                Proposal::Replaced { old: 1, by: 2 },
                Proposal::Same { keep: 1, drop: 2 },
            ],
        );
        assert_eq!(p.removals.len(), 1, "the newer one stays");
    }

    #[test]
    fn one_shared_word_is_not_the_same_thing() {
        assert!(!covers("plays guitar", "plays chess"));
        assert!(!covers("works at Acme", "works from home on Fridays"));
        assert!(covers("enjoys green tea", "likes green tea"));
        assert!(covers("has a cat called Miso", "has a cat named Miso"));
        assert!(
            !covers("has a cat", "has a cat named Miso"),
            "the name would go"
        );
        let s = sheet(&["plays guitar", "plays chess", "a", "b", "c", "d", "e", "g"]);
        assert!(plan(&s, &[Proposal::Same { keep: 1, drop: 2 }])
            .removals
            .is_empty());
    }

    #[test]
    fn limits_count_facts_and_lessons_apart() {
        assert_eq!(most_removals(30, MOST_FACTS), MOST_FACTS);
        assert_eq!(most_removals(4, MOST_FACTS), 2);
        assert_eq!(most_removals(12, MOST_LESSONS), MOST_LESSONS);
        let mut s = sheet(&["x"; 0]);
        s.lessons = (1..=12)
            .map(|i| StoredSummary {
                id: i,
                text: format!("Lesson: number {i}"),
                at: Utc::now(),
            })
            .collect();
        let four: Vec<Proposal> = (1..=4).map(Proposal::DropLesson).collect();
        assert!(plan(&s, &four).too_much);
        assert!(!plan(&s, &four[..3]).too_much);
    }

    #[test]
    fn what_the_user_did_while_the_brain_thought_wins() {
        let memory = Memory::in_memory().unwrap();
        for t in ["plays guitar", "Plays guitar.", "has a cat", "Has a cat!"] {
            memory.remember(t).unwrap();
        }
        let sheet = Sheet::read(&memory).unwrap();
        let p = plan(&sheet, &[]);
        assert_eq!(p.removals.len(), 2);
        // Meanwhile the user forgets one and pins the other.
        crate::forgetting::forget(
            &memory,
            &[],
            crate::forgetting::Target::Described("guitar"),
            true,
        )
        .unwrap();
        let cat = memory
            .facts(10)
            .unwrap()
            .into_iter()
            .find(|f| f.text == "Has a cat!")
            .unwrap();
        memory.set_pinned(cat.id, true).unwrap();
        assert_eq!(
            apply(&memory, &[], &p, &Utc::now().to_rfc3339()).unwrap(),
            0
        );
        assert!(
            memory.tidied().unwrap().is_empty(),
            "no copy of a forgotten fact"
        );
        assert!(memory
            .facts(10)
            .unwrap()
            .iter()
            .any(|f| f.text == "Has a cat!"));
    }

    #[test]
    fn suggestions_wait_for_the_user() {
        let memory = Memory::in_memory().unwrap();
        for t in ["likes tea", "Likes tea.", "has a dog", "Has a dog!"] {
            memory.remember(t).unwrap();
        }
        let sheet = Sheet::read(&memory).unwrap();
        let p = plan(&sheet, &[]);
        let run = Utc::now().to_rfc3339();
        assert_eq!(propose(&memory, &p, &run).unwrap(), 2);
        assert_eq!(
            propose(&memory, &p, &run).unwrap(),
            0,
            "no second suggestion"
        );
        assert_eq!(memory.facts(10).unwrap().len(), 4, "nothing gone yet");
        let rows = waiting(&memory).unwrap();
        // Take one out, keep the other.
        let tea = rows.iter().find(|r| r.fact.text == "Likes tea.").unwrap();
        let dog = rows.iter().find(|r| r.fact.text == "Has a dog!").unwrap();
        assert!(matches!(
            accept(&memory, &[], tea.id, Utc::now()).unwrap(),
            Some(Accepted::Taken(_))
        ));
        assert!(restore(&memory, &[], dog.id).unwrap().is_some());
        let facts = memory.facts(10).unwrap();
        assert_eq!(facts.len(), 3);
        assert!(facts.iter().find(|f| f.text == "Has a dog!").unwrap().kept);
        assert!(waiting(&memory).unwrap().is_empty());
        // The kept fact is never suggested again.
        let again = plan(&Sheet::read(&memory).unwrap(), &[]);
        assert!(again.removals.is_empty());
        // What was taken out can still be put back, and stays kept.
        let row = memory.tidied().unwrap().remove(0);
        restore(&memory, &[], row.id).unwrap();
        assert!(memory
            .facts(10)
            .unwrap()
            .iter()
            .any(|f| f.text == "Likes tea." && f.kept));
    }

    #[test]
    fn a_suggestion_for_a_changed_fact_is_dropped() {
        let memory = Memory::in_memory().unwrap();
        memory.remember("likes tea").unwrap();
        memory.remember("Likes tea!").unwrap();
        let p = plan(&Sheet::read(&memory).unwrap(), &[]);
        propose(&memory, &p, &Utc::now().to_rfc3339()).unwrap();
        let row = waiting(&memory).unwrap().remove(0);
        memory.set_pinned(row.fact.id, true).unwrap();
        assert_eq!(
            accept(&memory, &[], row.id, Utc::now()).unwrap(),
            Some(Accepted::Changed)
        );
        assert_eq!(memory.facts(10).unwrap().len(), 2);
        assert!(memory.tidied().unwrap().is_empty());
    }

    #[test]
    fn each_run_reads_the_next_batch() {
        let all: Vec<Fact> = (1..=70).map(|i| fact(i, &format!("fact {i}"))).collect();
        let (first, end) = batch(&all, 0, MAX_FACTS);
        assert_eq!(first.first().unwrap().id, 1);
        assert_eq!(end, Some(30));
        let (second, end) = batch(&all, 30, MAX_FACTS);
        assert_eq!(second.first().unwrap().id, 31);
        assert_eq!(end, Some(60));
        let (third, end2) = batch(&all, end.unwrap(), MAX_FACTS);
        // Goes round: 61..=70 then 1..=20, oldest first.
        assert_eq!(third.first().unwrap().id, 1);
        assert_eq!(third.last().unwrap().id, 70);
        assert_eq!(end2, Some(20));
        assert!(batch(&all[..10], 5, MAX_FACTS).1.is_none());
    }

    #[test]
    fn a_short_answer_comes_with_what_the_bot_asked() {
        let memory = Memory::in_memory().unwrap();
        memory
            .add_turn("s", Role::Bot, "Do you still live in Lisbon?")
            .unwrap();
        let yes = memory.add_turn("s", Role::User, "yes").unwrap();
        memory.remember_from("lives in Lisbon", yes).unwrap();
        memory.remember("has a cat").unwrap();
        let s = Sheet::read(&memory).unwrap();
        let listing = s.listing();
        assert!(
            listing.contains("Do you still live in Lisbon?"),
            "{listing}"
        );
        assert!(listing.contains("answered: \"yes\""), "{listing}");
    }

    #[test]
    fn the_list_fits_a_small_model() {
        let memory = Memory::in_memory().unwrap();
        for i in 0..200 {
            let said = memory
                .add_turn(
                    "s",
                    Role::User,
                    &"I told you a long story about my day. ".repeat(6),
                )
                .unwrap();
            memory
                .remember_from(&format!("fact number {i} about the user's week"), said)
                .unwrap();
        }
        let s = Sheet::read(&memory).unwrap();
        assert_eq!(s.facts.len(), MAX_FACTS);
        // About four characters a token: the instructions and the list
        // stay well under a 4,096-token window.
        let chars = tidy_prompt("Bot").len() + s.listing().len();
        assert!(chars / 4 < 3_000, "{chars} characters");
    }
}
