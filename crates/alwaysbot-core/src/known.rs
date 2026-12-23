//! "What do you know about me": everything AlwaysBot keeps about the user
//! in one list, each item with where it came from, to change or delete.
//!
//! The items are the remembered facts, the journal (lessons, open items,
//! topics and what it learned), the standing "always" and "never" answers
//! for tools, and the location set in the settings. Deleting goes through
//! [`crate::forgetting`] for facts, so every copy goes (saved messages,
//! journal sentences, the notes mirror, the activity log); a journal entry
//! goes from the database and the notes journal alike. Changes and
//! deletions are written to the activity log, by number only, never by
//! their words.

use chrono::{DateTime, Datelike, Local, Utc};
use serde::Serialize;

use crate::activity::{self, AllowedBy, Entry, Kind as ActivityKind};
use crate::approval::Standing;
use crate::config::{Config, ConfigError};
use crate::forgetting::{self, Target};
use crate::journal::{self, Kind};
use crate::memory::{Learned, Memory, MemoryError, Role};
use crate::notes;
use crate::paths::Paths;

/// The longest text an item may be changed to.
const MAX_TEXT: usize = 300;
/// The longest quote of the message a fact came from.
const QUOTE: usize = 80;

#[derive(Debug, thiserror::Error)]
pub enum KnownError {
    #[error(transparent)]
    Memory(#[from] MemoryError),
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("could not change {what}: {source}")]
    Io {
        what: String,
        source: std::io::Error,
    },
    #[error("{0}")]
    Refused(String),
}

/// Which list an item is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    Fact,
    Lesson,
    Open,
    Done,
    Learned,
    Topic,
    Summary,
    Standing,
    Setting,
    Suggested,
    Tidied,
}

impl Group {
    /// The heading the list goes under.
    pub fn heading(self) -> &'static str {
        match self {
            Group::Fact => "Remembered facts",
            Group::Lesson => "Journal: lessons",
            Group::Open => "Journal: open items",
            Group::Done => "Journal: done",
            Group::Learned => "Journal: learned about you",
            Group::Topic => "Journal: topics",
            Group::Summary => "Journal: older summaries",
            Group::Standing => "Standing answers for tools",
            Group::Setting => "Set in settings",
            Group::Suggested => "Tidy-up suggestions",
            Group::Tidied => "Tidied away",
        }
    }

    /// The order of the lists.
    pub const ALL: [Group; 11] = [
        Group::Suggested,
        Group::Fact,
        Group::Learned,
        Group::Open,
        Group::Lesson,
        Group::Topic,
        Group::Done,
        Group::Summary,
        Group::Standing,
        Group::Setting,
        Group::Tidied,
    ];

    fn of(kind: Option<Kind>) -> Group {
        match kind {
            Some(Kind::Lesson) => Group::Lesson,
            Some(Kind::Open) => Group::Open,
            Some(Kind::Done) => Group::Done,
            Some(Kind::Learned) => Group::Learned,
            Some(Kind::Topic) => Group::Topic,
            None => Group::Summary,
        }
    }
}

/// One thing kept about the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Item {
    /// How to name it to [`edit`] and [`delete`]: `f12` (also just `12`)
    /// for a fact, `j7` for a journal entry, `a:<tool>` for a standing
    /// answer, `location`.
    pub id: String,
    pub group: Group,
    pub heading: &'static str,
    /// What is kept, as the bot sees it.
    pub text: String,
    /// Where it came from, in words: "from something you said out loud,
    /// 2026-12-10 14:02".
    pub source: String,
    /// Other places a copy is kept, such as a notes file.
    pub copies: Vec<String>,
    /// What an edit takes: free text, "always"/"never", or "none" for
    /// an item that cannot be changed (one a tidy-up took out).
    pub edit_hint: &'static str,
    /// For a fact: whether it goes with every message (pinned by you, or
    /// a core fact such as your name). `None` for anything else.
    pub pinned: Option<bool>,
    /// Where it came from in a word or two, such as "you typed", for a
    /// short line under it; `source` has the whole story.
    pub label: String,
    /// When it was kept, short, such as "Dec 12" (with the year when it
    /// is not this one); empty when unknown.
    pub date: String,
    /// The user's own words it came from, when still saved.
    pub quote: Option<String>,
    /// For a tidy-up suggestion: why, such as "says the same as “…”".
    pub reason: Option<String>,
}

fn when(at: DateTime<Utc>) -> String {
    let at = at.with_timezone(&Local);
    format!("{} {}", at.format("%Y-%m-%d"), crate::hours::time(&at))
}

fn day(at: DateTime<Utc>) -> String {
    let at = at.with_timezone(&Local);
    if at.year() == Local::now().year() {
        at.format("%b %-d").to_string()
    } else {
        at.format("%b %-d, %Y").to_string()
    }
}

fn short(learned: Option<&Learned>) -> String {
    match learned {
        None => "from a conversation".to_string(),
        Some(Learned::Typed) => "you typed it".to_string(),
        Some(Learned::Spoken) => "you said it".to_string(),
        Some(Learned::Conversation) => "from a conversation".to_string(),
        Some(Learned::Journal) => "from the journal".to_string(),
        Some(Learned::File(name)) => format!("from {name}"),
        Some(Learned::Settings) => "you set it".to_string(),
    }
}

/// Two texts that are the same once case, spaces and end marks are gone.
fn same_text(a: &str, b: &str) -> bool {
    let norm = |t: &str| {
        t.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .trim_end_matches(['.', '!'])
            .to_lowercase()
    };
    norm(a) == norm(b)
}

fn quote(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= QUOTE {
        text
    } else {
        let cut: String = text.chars().take(QUOTE - 1).collect();
        format!("{}…", cut.trim_end())
    }
}

/// Everything kept about the user, in [`Group::ALL`] order.
pub fn gather(memory: &Memory, paths: &Paths, config: &Config) -> Result<Vec<Item>, KnownError> {
    let mut items = Vec::new();
    let writable: Vec<_> = config.memory.vaults.iter().filter(|v| v.write).collect();

    let facts = memory.facts(usize::MAX)?;
    for fact in &facts {
        let mut said = None;
        let mut source = match (&fact.learned, fact.source) {
            (None, None) => "before sources were kept".to_string(),
            (learned, source) => {
                let mut words = learned
                    .as_ref()
                    .map_or("from a conversation".to_string(), |l| l.words());
                if let Some(Some(turn)) = source.map(|id| memory.turn(id).ok().flatten()) {
                    if turn.role == Role::User && turn.text != crate::memory::REDACTED {
                        let q = quote(&turn.text);
                        words.push_str(&format!(": “{q}”"));
                        said = Some(q);
                    }
                }
                words
            }
        };
        source.push_str(&format!(", saved {}", when(fact.at)));
        if let Some(edited) = fact.edited {
            source.push_str(&format!(", changed by you {}", when(edited)));
        }
        let copies = writable
            .iter()
            .filter(|vault| notes::mirror_has_fact(vault, &fact.text))
            .map(|vault| notes::mirror_file(vault).display().to_string())
            .collect();
        let pinned = Some(crate::lookup::is_pinned(fact));
        let label = match (&fact.learned, fact.source) {
            (None, None) => "before sources were kept".to_string(),
            (learned, _) => short(learned.as_ref()),
        };
        items.push(Item {
            id: format!("f{}", fact.id),
            group: Group::Fact,
            heading: Group::Fact.heading(),
            text: fact.text.clone(),
            source,
            copies,
            edit_hint: "text",
            pinned,
            label,
            date: day(fact.edited.unwrap_or(fact.at)),
            quote: said,
            reason: None,
        });
    }

    let journal_copies: Vec<String> = writable
        .iter()
        .map(|vault| {
            vault
                .path
                .join(notes::BOT_FOLDER)
                .join("Journal")
                .display()
                .to_string()
        })
        .collect();
    for entry in memory.stored_summaries()? {
        let split = journal::split(&entry.text);
        let group = Group::of(split.map(|(kind, _)| kind));
        let source = if split.is_some() {
            format!(
                "written in the journal after a conversation, {}",
                when(entry.at)
            )
        } else {
            format!(
                "a summary of a conversation by an older version, {}",
                when(entry.at)
            )
        };
        let text = split.map_or(entry.text.clone(), |(_, text)| text.to_string());
        // A Learned line is also saved as a remembered fact; it is shown
        // once, as the fact, which deleting takes out of the journal too.
        if group == Group::Learned && facts.iter().any(|f| same_text(&f.text, &text)) {
            continue;
        }
        items.push(Item {
            id: format!("j{}", entry.id),
            group,
            heading: group.heading(),
            text,
            source,
            copies: journal_copies.clone(),
            edit_hint: "text",
            pinned: None,
            label: match split {
                // Kept, but no longer handed to the brain (`journal::recall`).
                Some((Kind::Lesson, text)) if journal::stale_lesson(text) => {
                    "journal, no longer used".to_string()
                }
                Some(_) => "journal".to_string(),
                None => "older summary".to_string(),
            },
            date: day(entry.at),
            quote: None,
            reason: None,
        });
    }

    let standing = Standing::load(&paths.standing_answers());
    for (tool, allow) in &standing.tools {
        let said = if *allow { "always" } else { "never" };
        let since = standing
            .since
            .get(tool)
            .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
            .map(|at| at.with_timezone(&Utc));
        let source = match since {
            Some(at) => format!("you said “{said}” when asked about {tool}, {}", when(at)),
            None => "before sources were kept".to_string(),
        };
        items.push(Item {
            id: format!("a:{tool}"),
            group: Group::Standing,
            heading: Group::Standing.heading(),
            text: if *allow {
                format!("{tool}: always runs without asking")
            } else {
                format!("{tool}: always turned down without asking")
            },
            source,
            copies: vec![paths.standing_answers().display().to_string()],
            edit_hint: "always-never",
            pinned: None,
            label: format!("you said “{said}”"),
            date: since.map(day).unwrap_or_default(),
            quote: None,
            reason: None,
        });
    }

    if !config.bot.location.trim().is_empty() {
        items.push(Item {
            id: "location".to_string(),
            group: Group::Setting,
            heading: Group::Setting.heading(),
            text: format!("Where you are: {}", config.bot.location),
            source: "set by you in the settings (“Where you are”); sent with every message"
                .to_string(),
            copies: vec![paths.config().display().to_string()],
            edit_hint: "text",
            pinned: None,
            label: "you set it in Settings".to_string(),
            date: String::new(),
            quote: None,
            reason: None,
        });
    }

    for row in memory.tidied()?.into_iter().filter(|r| r.proposed) {
        let text = journal::split(&row.fact.text)
            .map_or(row.fact.text.clone(), |(_, text)| text.to_string());
        let what = if row.lesson {
            "a note I wrote for myself"
        } else {
            "a fact about you"
        };
        // Rows saved before the wording changed say "it repeats ...".
        let reason = row
            .reason
            .strip_prefix("it ")
            .unwrap_or(&row.reason)
            .to_string();
        let reason = match reason.chars().next() {
            Some(first) => first.to_uppercase().chain(reason.chars().skip(1)).collect(),
            None => reason,
        };
        items.push(Item {
            id: format!("t{}", row.id),
            group: Group::Suggested,
            heading: Group::Suggested.heading(),
            text,
            source: format!(
                "{what}; the tidy-up says: {reason}. Keep it and it is not suggested again"
            ),
            copies: Vec::new(),
            edit_hint: "suggested",
            pinned: None,
            label: what.to_string(),
            date: DateTime::parse_from_rfc3339(&row.run)
                .map(|at| day(at.with_timezone(&Utc)))
                .unwrap_or_default(),
            quote: None,
            reason: Some(reason),
        });
    }

    for row in memory.tidied()?.into_iter().filter(|r| !r.proposed) {
        let what = if row.lesson { "a lesson" } else { "a fact" };
        let taken = DateTime::parse_from_rfc3339(&row.run)
            .map(|at| when(at.with_timezone(&Utc)))
            .unwrap_or_default();
        let text = journal::split(&row.fact.text)
            .map_or(row.fact.text.clone(), |(_, text)| text.to_string());
        items.push(Item {
            id: format!("t{}", row.id),
            group: Group::Tidied,
            heading: Group::Tidied.heading(),
            text,
            source: format!(
                "{what} a tidy-up took out {taken}: {}; kept {} days to put back",
                row.reason,
                crate::tidy::KEEP_DAYS
            ),
            copies: Vec::new(),
            edit_hint: "none",
            pinned: None,
            label: format!("{what}, taken out"),
            date: DateTime::parse_from_rfc3339(&row.run)
                .map(|at| day(at.with_timezone(&Utc)))
                .unwrap_or_default(),
            quote: None,
            reason: Some(row.reason.clone()),
        });
    }

    items.sort_by_key(|item| Group::ALL.iter().position(|g| *g == item.group));
    Ok(items)
}

/// What an id names.
enum Id<'a> {
    Fact(i64),
    Journal(i64),
    Standing(&'a str),
    Location,
    Tidied(i64),
}

fn parse_id(id: &str) -> Result<Id<'_>, KnownError> {
    let id = id.trim();
    let number = |text: &str| text.parse::<i64>().ok();
    let found = if let Some(n) = number(id) {
        Some(Id::Fact(n))
    } else if let Some(n) = id.strip_prefix('f').and_then(number) {
        Some(Id::Fact(n))
    } else if let Some(n) = id.strip_prefix('j').and_then(number) {
        Some(Id::Journal(n))
    } else if let Some(n) = id.strip_prefix('t').and_then(number) {
        Some(Id::Tidied(n))
    } else if let Some(tool) = id.strip_prefix("a:").filter(|t| !t.is_empty()) {
        Some(Id::Standing(tool))
    } else if id == "location" {
        Some(Id::Location)
    } else {
        None
    };
    found.ok_or_else(|| {
        KnownError::Refused(format!(
            "“{id}” names nothing; use a number from `alwaysbot memory show` (12, j7, \
             a:weather, location or t3)"
        ))
    })
}

/// New words for an item: one line, not empty, not too long.
fn checked(text: &str) -> Result<String, KnownError> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Err(KnownError::Refused(
            "the new text is empty; to remove it, delete it instead".to_string(),
        ));
    }
    if text.chars().count() > MAX_TEXT {
        return Err(KnownError::Refused(format!(
            "keep it under {MAX_TEXT} characters"
        )));
    }
    Ok(text)
}

fn logged(paths: &Paths, what: &str, id: &str) {
    activity::record(
        paths,
        Entry::new(ActivityKind::Memory, what)
            .target(id.to_string())
            .allowed_by(AllowedBy::YouAsked),
    );
}

fn io(what: &str) -> impl FnOnce(std::io::Error) -> KnownError + '_ {
    move |source| KnownError::Io {
        what: what.to_string(),
        source,
    }
}

/// Changes an item's words (for a standing answer: "always" or "never").
/// Copies in a writable notes folder change with it. Returns a line saying
/// what changed.
pub fn edit(
    memory: &Memory,
    paths: &Paths,
    config: &Config,
    id: &str,
    text: &str,
) -> Result<String, KnownError> {
    let writable = || config.memory.vaults.iter().filter(|v| v.write);
    match parse_id(id)? {
        Id::Fact(n) => {
            let text = checked(text)?;
            let fact = memory
                .fact(n)?
                .ok_or_else(|| KnownError::Refused(format!("there is no fact number {n}")))?;
            let taken = memory
                .facts(usize::MAX)?
                .iter()
                .any(|f| f.id != n && f.text.eq_ignore_ascii_case(&text));
            if taken {
                return Err(KnownError::Refused(format!(
                    "“{text}” is already remembered"
                )));
            }
            memory.edit_fact(n, &text)?;
            let today = Local::now().date_naive();
            for vault in writable() {
                if notes::remove_fact(vault, &fact.text).unwrap_or(false) {
                    notes::write_fact(vault, &text, today).map_err(io("the notes mirror"))?;
                }
            }
            logged(paths, "changed a remembered fact", &format!("fact {n}"));
            Ok(format!("fact {n} now reads “{text}”"))
        }
        Id::Journal(n) => {
            let text = checked(text)?;
            let entry = memory
                .stored_summaries()?
                .into_iter()
                .find(|e| e.id == n)
                .ok_or_else(|| KnownError::Refused(format!("there is no journal entry j{n}")))?;
            // The label stays: an edited lesson is still a lesson.
            let new = match journal::split(&entry.text) {
                Some((kind, _)) if journal::split(&text).is_none() => {
                    format!("{}: {text}", kind.label())
                }
                _ => text,
            };
            memory.replace_summary(n, Some(&new))?;
            let old = entry.text.clone();
            for vault in writable() {
                notes::rewrite_journal(vault, true, |line| {
                    (line == old).then(|| Some(new.clone()))
                })
                .map_err(io("the notes journal"))?;
            }
            logged(
                paths,
                "changed a journal entry",
                &format!("journal entry {n}"),
            );
            Ok(format!("journal entry j{n} now reads “{new}”"))
        }
        Id::Standing(tool) => {
            let allow = match text.trim().to_lowercase().as_str() {
                "always" | "yes" | "allow" => true,
                "never" | "no" | "deny" => false,
                _ => {
                    return Err(KnownError::Refused(
                        "a standing answer is “always” or “never”; delete it to be asked again"
                            .to_string(),
                    ))
                }
            };
            let path = paths.standing_answers();
            let mut standing = Standing::load(&path);
            if standing.get(tool).is_none() {
                return Err(KnownError::Refused(format!(
                    "there is no standing answer for {tool}"
                )));
            }
            standing.set(tool, allow);
            standing.save(&path).map_err(io("the standing answers"))?;
            logged(paths, "changed a standing answer", tool);
            Ok(format!(
                "{tool} is now {}",
                if allow {
                    "always allowed"
                } else {
                    "always turned down"
                }
            ))
        }
        Id::Tidied(n) => Err(KnownError::Refused(format!(
            "t{n} was tidied away; put it back first, then change it"
        ))),
        Id::Location => {
            let text = checked(text)?;
            set_location(paths, &text)?;
            logged(paths, "changed where you are", "location");
            Ok(format!("where you are is now “{text}”"))
        }
    }
}

fn set_location(paths: &Paths, place: &str) -> Result<(), KnownError> {
    let path = paths.config();
    let mut config = Config::load(&path)?;
    config.bot.location = place.to_string();
    config.save(&path)?;
    Ok(())
}

/// Deletes an item and every copy of it. Returns a line saying what went.
pub fn delete(
    memory: &Memory,
    paths: &Paths,
    config: &Config,
    id: &str,
) -> Result<String, KnownError> {
    match parse_id(id)? {
        Id::Fact(n) => {
            let report = forgetting::forget(memory, &config.memory.vaults, Target::Fact(n), true)?;
            if report.facts.is_empty() {
                return Err(KnownError::Refused(format!("there is no fact number {n}")));
            }
            logged(paths, "deleted a remembered fact", &format!("fact {n}"));
            Ok(report.describe())
        }
        Id::Journal(n) => {
            let entry = memory
                .stored_summaries()?
                .into_iter()
                .find(|e| e.id == n)
                .ok_or_else(|| KnownError::Refused(format!("there is no journal entry j{n}")))?;
            memory.replace_summary(n, None)?;
            let mut lines = 0;
            for vault in config.memory.vaults.iter().filter(|v| v.write) {
                let changed = notes::rewrite_journal(vault, true, |line| {
                    (line == entry.text).then_some(None)
                })
                .map_err(io("the notes journal"))?;
                lines += changed.iter().map(|(_, n)| n).sum::<usize>();
            }
            logged(
                paths,
                "deleted a journal entry",
                &format!("journal entry {n}"),
            );
            Ok(if lines > 0 {
                format!("deleted journal entry j{n}, and its line in your notes' AlwaysBot folder")
            } else {
                format!("deleted journal entry j{n}")
            })
        }
        Id::Standing(tool) => {
            let path = paths.standing_answers();
            let mut standing = Standing::load(&path);
            if !standing.forget(tool) {
                return Err(KnownError::Refused(format!(
                    "there is no standing answer for {tool}"
                )));
            }
            standing.save(&path).map_err(io("the standing answers"))?;
            logged(paths, "deleted a standing answer", tool);
            Ok(format!(
                "deleted the standing answer for {tool}; I will ask again"
            ))
        }
        Id::Tidied(n) => {
            if memory.drop_tidied(|row| row.id == n)? == 0 {
                return Err(KnownError::Refused(format!(
                    "there is nothing numbered t{n}"
                )));
            }
            logged(
                paths,
                "deleted a tidied copy for good",
                &format!("tidied {n}"),
            );
            Ok(format!("deleted t{n} for good"))
        }
        Id::Location => {
            set_location(paths, "")?;
            logged(paths, "deleted where you are", "location");
            Ok("deleted where you are; it is no longer sent with your messages".to_string())
        }
    }
}

/// Pins a fact so it goes with every message, or unpins it.
pub fn pin(memory: &Memory, paths: &Paths, id: &str, on: bool) -> Result<String, KnownError> {
    let Id::Fact(n) = parse_id(id)? else {
        return Err(KnownError::Refused(
            "only remembered facts can be pinned".to_string(),
        ));
    };
    let fact = memory
        .fact(n)?
        .ok_or_else(|| KnownError::Refused(format!("there is no fact number {n}")))?;
    memory.set_pinned(n, on)?;
    logged(
        paths,
        if on {
            "pinned a remembered fact"
        } else {
            "unpinned a remembered fact"
        },
        &format!("fact {n}"),
    );
    Ok(if on {
        format!("“{}” now goes with every message", fact.text)
    } else {
        format!(
            "“{}” is now looked up only when a message matches it",
            fact.text
        )
    })
}

fn tidied_number(id: &str) -> Result<i64, KnownError> {
    match parse_id(id)? {
        Id::Tidied(n) => Ok(n),
        _ => Err(KnownError::Refused(format!(
            "“{id}” is not from a tidy-up; use a t-number such as t3"
        ))),
    }
}

/// Puts back something a tidy-up took out (`t3`), or keeps a fact a
/// tidy-up suggested taking out. Either way no tidy-up suggests that fact
/// again.
pub fn restore(
    memory: &Memory,
    paths: &Paths,
    config: &Config,
    id: &str,
) -> Result<String, KnownError> {
    let n = tidied_number(id)?;
    let Some(row) = crate::tidy::restore(memory, &config.memory.vaults, n)? else {
        return Err(KnownError::Refused(format!(
            "there is nothing numbered t{n}"
        )));
    };
    if row.proposed {
        logged(
            paths,
            "kept something a tidy-up suggested taking out",
            &format!("tidied {n}"),
        );
        Ok(format!("kept “{}”", row.fact.text))
    } else {
        logged(
            paths,
            "put back something a tidy-up took out",
            &format!("tidied {n}"),
        );
        Ok(format!("put “{}” back", row.fact.text))
    }
}

/// Takes out what a tidy-up suggested (`t3`), the user having said yes.
/// It can still be put back for [`crate::tidy::KEEP_DAYS`] days.
pub fn accept(
    memory: &Memory,
    paths: &Paths,
    config: &Config,
    id: &str,
) -> Result<String, KnownError> {
    let n = tidied_number(id)?;
    match crate::tidy::accept(memory, &config.memory.vaults, n, Utc::now())? {
        None => Err(KnownError::Refused(format!(
            "there is no tidy-up suggestion numbered t{n}"
        ))),
        Some(crate::memory::Accepted::Changed) => Ok(format!(
            "left t{n} alone: it changed since the tidy-up looked at it"
        )),
        Some(crate::memory::Accepted::Taken(row)) => {
            logged(
                paths,
                "took out something a tidy-up suggested",
                &format!("tidied {n}"),
            );
            Ok(format!(
                "took out “{}”; it can be put back for {} days",
                row.fact.text,
                crate::tidy::KEEP_DAYS
            ))
        }
    }
}

/// The whole list as plain text, for `alwaysbot memory show`.
pub fn render(items: &[Item]) -> String {
    if items.is_empty() {
        return "Nothing is kept about you.\n".to_string();
    }
    let mut out = String::new();
    let mut heading = "";
    for item in items {
        if item.heading != heading {
            heading = item.heading;
            out.push_str(&format!("\n{heading}:\n"));
        }
        let pin = if item.pinned == Some(true) {
            "  [pinned]"
        } else {
            ""
        };
        out.push_str(&format!("  {:>6}  {}{pin}\n", item.id, item.text));
        out.push_str(&format!("          {}\n", item.source));
        for copy in &item.copies {
            out.push_str(&format!("          also in {copy}\n"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notes::Vault;

    struct Home {
        dir: tempfile::TempDir,
        paths: Paths,
        memory: Memory,
        config: Config,
    }

    fn home() -> Home {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().join("bot"),
        };
        let memory = Memory::open(&paths.memory()).unwrap();
        let mut config = Config::default();
        config.memory.vaults = vec![Vault {
            path: dir.path().join("notes"),
            write: true,
        }];
        Home {
            dir,
            paths,
            memory,
            config,
        }
    }

    #[test]
    fn a_learned_line_that_is_also_a_fact_is_listed_once() {
        let h = home();
        h.memory
            .remember_as("The user takes coffee black.", None, &Learned::Journal)
            .unwrap();
        h.memory
            .add_summary("s1", "Learned: The user takes coffee black.")
            .unwrap();
        h.memory
            .add_summary("s1", "Learned: The user has a cat.")
            .unwrap();
        let items = gather(&h.memory, &h.paths, &h.config).unwrap();
        let fact = items.iter().find(|i| i.group == Group::Fact).unwrap();
        assert_eq!(fact.label, "from the journal");
        assert!(!fact.date.is_empty());
        let learned: Vec<_> = items.iter().filter(|i| i.group == Group::Learned).collect();
        assert_eq!(learned.len(), 1);
        assert_eq!(learned[0].text, "The user has a cat.");
    }

    #[test]
    fn everything_kept_is_listed_with_its_source() {
        let h = home();
        let said = h
            .memory
            .add_turn("s1", Role::User, "I take my coffee black")
            .unwrap();
        h.memory.set_learning(Learned::Spoken);
        h.memory.remember_from("takes coffee black", said).unwrap();
        h.memory
            .remember_as("reads sci-fi", None, &Learned::File("books.txt".into()))
            .unwrap();
        h.memory.remember("old fact").unwrap();
        h.memory
            .add_summary("s0", "Lesson: Say when unsure.")
            .unwrap();
        h.memory.add_summary("s0", "We met.").unwrap();
        let mut standing = Standing::default();
        standing.set("weather", true);
        standing.tools.insert("set_light".into(), false);
        standing.save(&h.paths.standing_answers()).unwrap();
        let mut config = h.config.clone();
        config.bot.location = "Lisbon".into();

        let items = gather(&h.memory, &h.paths, &config).unwrap();
        let find = |id: &str| items.iter().find(|i| i.id == id).unwrap();
        let coffee = items
            .iter()
            .find(|i| i.text == "takes coffee black")
            .unwrap();
        assert!(
            coffee
                .source
                .starts_with("from something you said out loud: “I take my coffee black”"),
            "{}",
            coffee.source
        );
        let scifi = items.iter().find(|i| i.text == "reads sci-fi").unwrap();
        assert!(scifi.source.contains("books.txt"));
        let old = items.iter().find(|i| i.text == "old fact").unwrap();
        assert!(old.source.starts_with("before sources were kept"));
        let lesson = items.iter().find(|i| i.group == Group::Lesson).unwrap();
        assert_eq!(lesson.text, "Say when unsure.");
        assert!(items
            .iter()
            .any(|i| i.group == Group::Summary && i.text == "We met."));
        assert!(find("a:weather").source.contains("you said “always”"));
        assert_eq!(find("a:set_light").source, "before sources were kept");
        assert!(find("location").text.contains("Lisbon"));
        // Facts come first.
        assert_eq!(items[0].group, Group::Fact);
        assert!(render(&items).contains("Remembered facts:"));
    }

    #[test]
    fn edits_change_every_copy_and_are_logged_without_their_words() {
        let h = home();
        h.memory.remember("has a cat").unwrap();
        h.memory.remember("likes tea").unwrap();
        let vault = &h.config.memory.vaults[0];
        let today = Local::now().date_naive();
        notes::write_fact(vault, "has a cat", today).unwrap();
        h.memory.add_summary("s0", "Lesson: Ask first.").unwrap();
        notes::write_summary(vault, "Lesson: Ask first.", today).unwrap();
        let fact = h.memory.facts(5).unwrap()[0].id;
        let entry = h.memory.stored_summaries().unwrap()[0].id;

        edit(
            &h.memory,
            &h.paths,
            &h.config,
            &fact.to_string(),
            "has two cats",
        )
        .unwrap();
        assert_eq!(h.memory.fact(fact).unwrap().unwrap().text, "has two cats");
        assert!(notes::mirror_has_fact(vault, "has two cats"));
        assert!(!notes::mirror_has_fact(vault, "has a cat"));
        assert!(edit(
            &h.memory,
            &h.paths,
            &h.config,
            &format!("f{fact}"),
            "Likes Tea"
        )
        .is_err());
        assert!(edit(&h.memory, &h.paths, &h.config, "f999", "x").is_err());
        assert!(edit(&h.memory, &h.paths, &h.config, "f1", "  ").is_err());

        edit(
            &h.memory,
            &h.paths,
            &h.config,
            &format!("j{entry}"),
            "Check twice.",
        )
        .unwrap();
        assert_eq!(h.memory.summaries(5).unwrap(), ["Lesson: Check twice."]);
        let journal = std::fs::read_to_string(
            vault
                .path
                .join("AlwaysBot/Journal")
                .join(format!("{today}.md")),
        )
        .unwrap();
        assert!(journal.contains("- Lesson: Check twice."), "{journal}");

        let log = activity::recent(&h.paths, 10);
        assert_eq!(log.len(), 2);
        assert!(log.iter().all(|r| r.entry.kind == ActivityKind::Memory));
        assert!(!log
            .iter()
            .any(|r| r.line().contains("cats") || r.line().contains("twice")));
        drop(h.dir);
    }

    #[test]
    fn deleting_removes_every_copy() {
        let h = home();
        let said = h
            .memory
            .add_turn("s1", Role::User, "my dog is called Rex")
            .unwrap();
        h.memory.add_turn("s1", Role::Bot, "Hi Rex!").unwrap();
        h.memory.remember_from("dog is called Rex", said).unwrap();
        let vault = &h.config.memory.vaults[0];
        let today = Local::now().date_naive();
        notes::write_fact(vault, "dog is called Rex", today).unwrap();
        h.memory
            .add_summary("s0", "Topic: Training Rex the dog.")
            .unwrap();
        notes::write_summary(vault, "Topic: Training Rex the dog.", today).unwrap();
        activity::record(
            &h.paths,
            Entry::new(ActivityKind::Reminder, "set a reminder").target("walk Rex the dog"),
        );
        let mut standing = Standing::default();
        standing.set("weather", true);
        standing.save(&h.paths.standing_answers()).unwrap();

        let fact = h.memory.facts(5).unwrap()[0].id;
        let said = delete(&h.memory, &h.paths, &h.config, &fact.to_string()).unwrap();
        assert!(said.starts_with("forgot"), "{said}");
        assert!(h.memory.facts(5).unwrap().is_empty());
        assert!(!notes::mirror_has_fact(vault, "dog is called Rex"));
        assert!(h
            .memory
            .stored_turns()
            .unwrap()
            .iter()
            .all(|t| !t.turn.text.contains("Rex")));
        // The journal sentence and the reminder's words in the log went too.
        assert!(h.memory.summaries(5).unwrap().is_empty());
        assert!(!activity::read_in(&h.paths.home)
            .iter()
            .any(|r| r.line().contains("Rex")));

        h.memory.add_summary("s0", "Open: Call the vet.").unwrap();
        notes::write_summary(vault, "Open: Call the vet.", today).unwrap();
        let entry = h.memory.stored_summaries().unwrap()[0].id;
        delete(&h.memory, &h.paths, &h.config, &format!("j{entry}")).unwrap();
        assert!(h.memory.stored_summaries().unwrap().is_empty());
        let journal = std::fs::read_to_string(
            vault
                .path
                .join("AlwaysBot/Journal")
                .join(format!("{today}.md")),
        )
        .unwrap();
        assert!(!journal.contains("vet"), "{journal}");

        delete(&h.memory, &h.paths, &h.config, "a:weather").unwrap();
        assert_eq!(
            Standing::load(&h.paths.standing_answers()).get("weather"),
            None
        );
        assert!(delete(&h.memory, &h.paths, &h.config, "a:weather").is_err());
        assert!(delete(&h.memory, &h.paths, &h.config, "nonsense").is_err());
    }

    #[test]
    fn location_can_be_changed_and_deleted() {
        let h = home();
        let mut config = h.config.clone();
        config.bot.location = "Lisbon".into();
        config.save(&h.paths.config()).unwrap();
        edit(&h.memory, &h.paths, &config, "location", "Porto").unwrap();
        assert_eq!(
            Config::load(&h.paths.config()).unwrap().bot.location,
            "Porto"
        );
        delete(&h.memory, &h.paths, &config, "location").unwrap();
        assert_eq!(Config::load(&h.paths.config()).unwrap().bot.location, "");
    }

    #[test]
    fn standing_answers_switch_between_always_and_never() {
        let h = home();
        let mut standing = Standing::default();
        standing.set("weather", true);
        standing.save(&h.paths.standing_answers()).unwrap();
        edit(&h.memory, &h.paths, &h.config, "a:weather", "never").unwrap();
        assert_eq!(
            Standing::load(&h.paths.standing_answers()).get("weather"),
            Some(false)
        );
        assert!(edit(&h.memory, &h.paths, &h.config, "a:weather", "maybe").is_err());
    }
}
