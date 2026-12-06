//! Persistent memory in a local SQLite file: the conversation log, facts the
//! bot was asked to remember, and short summaries of past sessions.

use std::path::Path;

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection};

#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error("memory database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("could not create {path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Bot,
}

impl Role {
    fn as_str(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Bot => "bot",
        }
    }

    fn from_db(text: &str) -> Self {
        if text == "user" {
            Role::User
        } else {
            Role::Bot
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    pub role: Role,
    pub text: String,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    pub id: i64,
    pub text: String,
    pub at: DateTime<Utc>,
}

pub struct Memory {
    db: Connection,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS turns (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    session TEXT NOT NULL,
    role    TEXT NOT NULL,
    text    TEXT NOT NULL,
    at      TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS turns_session ON turns(session);
CREATE TABLE IF NOT EXISTS facts (
    id   INTEGER PRIMARY KEY AUTOINCREMENT,
    text TEXT NOT NULL UNIQUE COLLATE NOCASE,
    at   TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS summaries (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    session TEXT NOT NULL,
    text    TEXT NOT NULL,
    at      TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
";

/// The `meta` key that holds when the conversation was last cleared.
const CLEARED_AT: &str = "cleared_at";

fn parse_at(text: String) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(&text)
        .map(|at| at.with_timezone(&Utc))
        .unwrap_or_default()
}

impl Memory {
    pub fn open(path: &Path) -> Result<Self, MemoryError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| MemoryError::Io {
                path: parent.display().to_string(),
                source,
            })?;
        }
        Self::init(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self, MemoryError> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(db: Connection) -> Result<Self, MemoryError> {
        db.execute_batch(SCHEMA)?;
        Ok(Self { db })
    }

    pub fn add_turn(&self, session: &str, role: Role, text: &str) -> Result<(), MemoryError> {
        self.db.execute(
            "INSERT INTO turns (session, role, text, at) VALUES (?1, ?2, ?3, ?4)",
            params![session, role.as_str(), text, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    /// The last `exchanges` user/bot exchanges across all sessions, oldest
    /// first, so a restarted bot still knows what was just said.
    pub fn recent_turns(&self, exchanges: usize) -> Result<Vec<Turn>, MemoryError> {
        let limit = i64::try_from(exchanges.saturating_mul(2)).unwrap_or(i64::MAX);
        let mut stmt = self
            .db
            .prepare("SELECT role, text, at FROM turns ORDER BY id DESC LIMIT ?1")?;
        let mut turns = stmt
            .query_map([limit], |row| {
                Ok(Turn {
                    role: Role::from_db(&row.get::<_, String>(0)?),
                    text: row.get(1)?,
                    at: parse_at(row.get(2)?),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        turns.reverse();
        Ok(turns)
    }

    /// Stores a fact. Returns `false` when it was already known.
    pub fn remember(&self, fact: &str) -> Result<bool, MemoryError> {
        let fact = fact.trim();
        if fact.is_empty() {
            return Ok(false);
        }
        let added = self.db.execute(
            "INSERT OR IGNORE INTO facts (text, at) VALUES (?1, ?2)",
            params![fact, Utc::now().to_rfc3339()],
        )?;
        Ok(added > 0)
    }

    /// The most recent `limit` facts, oldest first.
    pub fn facts(&self, limit: usize) -> Result<Vec<Fact>, MemoryError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = self
            .db
            .prepare("SELECT id, text, at FROM facts ORDER BY id DESC LIMIT ?1")?;
        let mut facts = stmt
            .query_map([limit], |row| {
                Ok(Fact {
                    id: row.get(0)?,
                    text: row.get(1)?,
                    at: parse_at(row.get(2)?),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        facts.reverse();
        Ok(facts)
    }

    /// Deletes one fact. Returns `false` when no fact has that id.
    pub fn forget(&self, id: i64) -> Result<bool, MemoryError> {
        Ok(self.db.execute("DELETE FROM facts WHERE id = ?1", [id])? > 0)
    }

    /// Deletes the facts that `what` describes and returns them. A fact
    /// matches when it contains `what`, or contains every word of `what`
    /// that is at least three letters long.
    pub fn forget_matching(&self, what: &str) -> Result<Vec<Fact>, MemoryError> {
        let words = |text: &str| -> Vec<String> {
            text.split(|c: char| !c.is_alphanumeric())
                .filter(|w| w.chars().count() >= 3)
                .map(str::to_lowercase)
                .collect()
        };
        let phrase = what.trim().to_lowercase();
        let wanted = words(what);
        if phrase.is_empty() {
            return Ok(Vec::new());
        }

        let mut forgotten = Vec::new();
        for fact in self.facts(usize::MAX)? {
            let text = fact.text.to_lowercase();
            let fact_words = words(&fact.text);
            let all_words = !wanted.is_empty() && wanted.iter().all(|w| fact_words.contains(w));
            if text.contains(&phrase) || all_words {
                self.forget(fact.id)?;
                forgotten.push(fact);
            }
        }
        Ok(forgotten)
    }

    pub fn add_summary(&self, session: &str, text: &str) -> Result<(), MemoryError> {
        self.db.execute(
            "INSERT INTO summaries (session, text, at) VALUES (?1, ?2, ?3)",
            params![session, text, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    /// The most recent `limit` session summaries, oldest first.
    pub fn summaries(&self, limit: usize) -> Result<Vec<String>, MemoryError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = self
            .db
            .prepare("SELECT text FROM summaries ORDER BY id DESC LIMIT ?1")?;
        let mut summaries = stmt
            .query_map([limit], |row| row.get(0))?
            .collect::<Result<Vec<String>, _>>()?;
        summaries.reverse();
        Ok(summaries)
    }

    /// Deletes the whole conversation log, so the next turn starts fresh,
    /// and notes when that happened. Facts and session summaries stay.
    /// Returns how many messages were deleted.
    pub fn clear_conversation(&self) -> Result<usize, MemoryError> {
        let deleted = self.db.execute("DELETE FROM turns", [])?;
        self.db.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![CLEARED_AT, Utc::now().to_rfc3339()],
        )?;
        Ok(deleted)
    }

    /// When the conversation was last cleared, if ever.
    pub fn cleared_at(&self) -> Result<Option<DateTime<Utc>>, MemoryError> {
        let mut stmt = self.db.prepare("SELECT value FROM meta WHERE key = ?1")?;
        let mut rows = stmt.query([CLEARED_AT])?;
        Ok(match rows.next()? {
            Some(row) => Some(parse_at(row.get(0)?)),
            None => None,
        })
    }

    /// Erases everything the bot remembers.
    pub fn wipe(&self) -> Result<(), MemoryError> {
        self.db.execute_batch(
            "DELETE FROM turns; DELETE FROM facts; DELETE FROM summaries; DELETE FROM meta;",
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_the_conversation_keeps_facts_and_summaries() {
        let memory = Memory::in_memory().unwrap();
        assert_eq!(memory.cleared_at().unwrap(), None);
        memory.add_turn("s1", Role::User, "hi").unwrap();
        memory.add_turn("s1", Role::Bot, "hello").unwrap();
        memory.remember("name is Sam").unwrap();
        memory.add_summary("s0", "We met.").unwrap();

        let before = Utc::now();
        assert_eq!(memory.clear_conversation().unwrap(), 2);
        assert!(memory.recent_turns(10).unwrap().is_empty());
        assert!(memory.cleared_at().unwrap().unwrap() >= before - chrono::Duration::seconds(1));
        assert_eq!(memory.facts(5).unwrap().len(), 1);
        assert_eq!(memory.summaries(5).unwrap(), ["We met."]);

        // Clearing again finds nothing and moves the time forward.
        assert_eq!(memory.clear_conversation().unwrap(), 0);
        memory.wipe().unwrap();
        assert_eq!(memory.cleared_at().unwrap(), None);
    }

    #[test]
    fn recent_turns_are_limited_and_in_order() {
        let memory = Memory::in_memory().unwrap();
        for i in 0..5 {
            memory.add_turn("s1", Role::User, &format!("q{i}")).unwrap();
            memory.add_turn("s1", Role::Bot, &format!("a{i}")).unwrap();
        }
        let turns = memory.recent_turns(2).unwrap();
        let texts: Vec<_> = turns.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(texts, ["q3", "a3", "q4", "a4"]);
        assert_eq!(turns[0].role, Role::User);
        assert_eq!(turns[1].role, Role::Bot);
    }

    #[test]
    fn facts_are_deduplicated_and_can_be_forgotten() {
        let memory = Memory::in_memory().unwrap();
        assert!(memory.remember("likes green tea").unwrap());
        assert!(!memory.remember("Likes Green Tea ").unwrap());
        assert!(!memory.remember("   ").unwrap());
        assert!(memory.remember("has a dog called Rex").unwrap());

        let facts = memory.facts(10).unwrap();
        assert_eq!(facts.len(), 2);
        assert_eq!(facts[0].text, "likes green tea");

        assert!(memory.forget(facts[0].id).unwrap());
        assert!(!memory.forget(facts[0].id).unwrap());
        assert_eq!(memory.facts(10).unwrap().len(), 1);
    }

    #[test]
    fn forgets_facts_by_description() {
        let memory = Memory::in_memory().unwrap();
        memory.remember("the user likes green tea").unwrap();
        memory.remember("the user's dog is called Rex").unwrap();
        memory.remember("the user works as a tea taster").unwrap();

        // Every word must match, so "tea" alone would hit two facts but
        // "green tea" only one.
        let gone = memory.forget_matching("Green tea").unwrap();
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].text, "the user likes green tea");

        // Word order and extra words in the fact do not matter.
        assert_eq!(memory.forget_matching("dog Rex").unwrap().len(), 1);
        assert!(memory.forget_matching("cat").unwrap().is_empty());
        assert!(memory.forget_matching("  ").unwrap().is_empty());
        assert_eq!(memory.facts(10).unwrap().len(), 1);
    }

    #[test]
    fn survives_reopening_and_wipes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data").join("memory.db");
        {
            let memory = Memory::open(&path).unwrap();
            memory.add_turn("s1", Role::User, "hello").unwrap();
            memory.remember("name is Sam").unwrap();
            memory.add_summary("s1", "Said hello.").unwrap();
        }
        let memory = Memory::open(&path).unwrap();
        assert_eq!(memory.recent_turns(5).unwrap().len(), 1);
        assert_eq!(memory.facts(5).unwrap().len(), 1);
        assert_eq!(memory.summaries(5).unwrap(), ["Said hello."]);

        memory.wipe().unwrap();
        assert!(memory.recent_turns(5).unwrap().is_empty());
        assert!(memory.facts(5).unwrap().is_empty());
        assert!(memory.summaries(5).unwrap().is_empty());
    }
}
