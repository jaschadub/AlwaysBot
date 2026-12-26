//! Persistent memory in a local SQLite file: the conversation log, facts the
//! bot was asked to remember, and short summaries of past sessions.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection};

use crate::text::clean_controls;

#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    // Not a `source`: the text of the SQLite error is already in the
    // message, and chained it would be said two more times.
    #[error("memory database error: {0}")]
    Sqlite(rusqlite::Error),
    /// The file is there but is not a memory database SQLite can read.
    #[error(
        "the memory file {path} is damaged or is not a memory database. Move it aside \
         (rename it, say to memory.db.damaged) and AlwaysBot starts a new one; then \
         `alwaysbot restore <file>` puts back a backup, if you have one"
    )]
    Damaged { path: String },
    #[error("could not create {path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
}

impl From<rusqlite::Error> for MemoryError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Sqlite(e)
    }
}

/// Whether SQLite found the file not to be a database it can read.
fn is_damaged(e: &MemoryError) -> bool {
    matches!(
        e,
        MemoryError::Sqlite(rusqlite::Error::SqliteFailure(failure, _))
            if matches!(
                failure.code,
                rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt
            )
    )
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
    /// The user's message the fact was learned from, while it is stored.
    /// Facts saved before sources were kept have none.
    pub source: Option<i64>,
    /// How the fact was learned; `None` for facts saved before that was
    /// kept.
    pub learned: Option<Learned>,
    /// When the user last changed its words, if ever.
    pub edited: Option<DateTime<Utc>>,
    /// Whether it goes with every message: `Some(true)` pinned by the
    /// user, `Some(false)` unpinned by them, `None` when nobody chose and
    /// [`crate::lookup::is_core`] decides.
    pub pinned: Option<bool>,
    /// Whether the user chose to keep it through a tidy-up (put it back,
    /// or turned down a suggestion to take it out), so no tidy-up
    /// suggests taking it out again.
    pub kept: bool,
}

/// How a fact came to be remembered, for "what I know about you".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Learned {
    /// From something the user typed in a chat.
    Typed,
    /// From something the user said out loud.
    Spoken,
    /// From a conversation, typed or spoken (front ends that do not say).
    Conversation,
    /// From the journal written after a conversation.
    Journal,
    /// From a file or text handed to the bot, by its name.
    File(String),
    /// Set by the user directly, such as in settings or on the command line.
    Settings,
}

impl Learned {
    /// How it is stored in the `facts.origin` column.
    pub fn code(&self) -> String {
        match self {
            Learned::Typed => "typed".to_string(),
            Learned::Spoken => "spoken".to_string(),
            Learned::Conversation => "conversation".to_string(),
            Learned::Journal => "journal".to_string(),
            Learned::File(name) => format!("file:{name}"),
            Learned::Settings => "settings".to_string(),
        }
    }

    /// Reads a stored code back; an unknown one counts as a conversation.
    pub fn from_code(code: &str) -> Learned {
        match code {
            "typed" => Learned::Typed,
            "spoken" => Learned::Spoken,
            "journal" => Learned::Journal,
            "settings" => Learned::Settings,
            _ => match code.strip_prefix("file:") {
                Some(name) => Learned::File(name.to_string()),
                None => Learned::Conversation,
            },
        }
    }

    /// In words, such as "from something you said out loud".
    pub fn words(&self) -> String {
        match self {
            Learned::Typed => "from something you typed".to_string(),
            Learned::Spoken => "from something you said out loud".to_string(),
            Learned::Conversation => "from a conversation".to_string(),
            Learned::Journal => "from the journal written after a conversation".to_string(),
            Learned::File(name) => format!("from {name}, which you handed me"),
            Learned::Settings => "set by you directly".to_string(),
        }
    }
}

/// A stored message with its number, for redacting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredTurn {
    pub id: i64,
    pub turn: Turn,
}

/// A stored journal entry (see [`crate::journal`]) with its number. Older
/// entries are plain session summaries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSummary {
    pub id: i64,
    pub text: String,
    pub at: DateTime<Utc>,
}

/// A fact a tidy-up took out, kept for a while so it can be put back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tidied {
    /// The copy's own number, for [`Memory::restore_tidied`].
    pub id: i64,
    /// The fact as it was, with its old number.
    pub fact: Fact,
    /// Whether it was a journal lesson rather than a fact.
    pub lesson: bool,
    /// Why it went, in a few words.
    pub reason: String,
    /// When the tidy-up ran (RFC 3339), which also names it.
    pub run: String,
    /// Whether this is only a suggestion: the fact or lesson is still
    /// remembered and goes only when the user says so.
    pub proposed: bool,
    /// Whether taking it out also took its line out of a notes vault's
    /// `Memory.md`, so putting it back writes the line again.
    pub mirrored: bool,
}

/// What became of a tidy-up suggestion the user accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Accepted {
    /// The fact or lesson was taken out (and can still be put back).
    Taken(Tidied),
    /// It had changed or gone since the suggestion, so it was left alone
    /// and the suggestion dropped.
    Changed,
}

pub struct Memory {
    db: Connection,
    /// The folder the database file is in, so records kept next to it
    /// (the activity log) can be found; `None` for a memory that lives
    /// only in this process, as in tests.
    folder: Option<PathBuf>,
    /// How facts from the conversation now running are learned: typed or
    /// spoken, as the front end says.
    learning: std::cell::RefCell<Learned>,
    /// The last message that `/retry` can answer again.
    asked: std::cell::RefCell<Option<Asked>>,
}

/// A message `/retry` can answer again. Kept only while the program runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub text: String,
    /// Whether it was answered, so it and its answer are in the log.
    pub answered: bool,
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
CREATE TABLE IF NOT EXISTS tidied (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    fact    INTEGER NOT NULL,
    text    TEXT NOT NULL,
    at      TEXT NOT NULL,
    source  INTEGER,
    origin  TEXT,
    reason  TEXT NOT NULL,
    run     TEXT NOT NULL,
    proposed INTEGER NOT NULL DEFAULT 0,
    mirrored INTEGER NOT NULL DEFAULT 0
);
CREATE TEMP TABLE IF NOT EXISTS private_turns (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    session TEXT NOT NULL,
    role    TEXT NOT NULL,
    text    TEXT NOT NULL,
    at      TEXT NOT NULL
);
";

/// The search index of the saved conversation. Private messages are never
/// in it: they live in a temporary table that has no index. The triggers
/// keep it in step, so a redacted, cleared or wiped message leaves it too.
const TURNS_FTS: &str = "
CREATE VIRTUAL TABLE turns_fts USING fts5(
    text, content='turns', content_rowid='id',
    tokenize='unicode61 remove_diacritics 2'
);
CREATE TRIGGER turns_ai AFTER INSERT ON turns BEGIN
    INSERT INTO turns_fts(rowid, text) VALUES (new.id, new.text);
END;
CREATE TRIGGER turns_ad AFTER DELETE ON turns BEGIN
    INSERT INTO turns_fts(turns_fts, rowid, text) VALUES ('delete', old.id, old.text);
END;
CREATE TRIGGER turns_au AFTER UPDATE ON turns BEGIN
    INSERT INTO turns_fts(turns_fts, rowid, text) VALUES ('delete', old.id, old.text);
    INSERT INTO turns_fts(rowid, text) VALUES (new.id, new.text);
END;
INSERT INTO turns_fts(turns_fts) VALUES ('rebuild');
";

/// Makes the search index overwrite what it deletes, so a forgotten
/// message's words do not linger inside the index until it is merged.
const TURNS_FTS_SECURE: &str =
    "INSERT INTO turns_fts(turns_fts, rank) VALUES ('secure-delete', 1);";

/// What a forgotten message is replaced with, so the conversation keeps its
/// shape and the brain sees that something was taken out.
pub const REDACTED: &str = "(removed: the user asked me to forget this)";

/// The `meta` key that holds when the conversation was last cleared.
const CLEARED_AT: &str = "cleared_at";
/// The `meta` key that is set while the conversation is private.
const PRIVATE: &str = "private";
/// How a tidied journal lesson is marked in `tidied.origin`.
const TIDIED_LESSON: &str = "lesson";
/// The `meta` key that holds when memory was last tidied.
const TIDIED_AT: &str = "tidied_at";
/// The `meta` key that holds what memory looked like after the last tidy.
const TIDY_MARK: &str = "tidy_mark";
/// The `meta` key that holds the fact number the last tidy-up read up to.
const TIDY_CURSOR: &str = "tidy_cursor";

fn parse_at(text: String) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(&text)
        .map(|at| at.with_timezone(&Utc))
        .unwrap_or_default()
}

/// Whether the conversation is private, read from the database at `path`
/// without changing it, for code that has no [`Memory`] open. A file that
/// does not exist is not private; one that cannot be read counts as
/// private, so nothing is recorded by mistake.
pub fn private_at(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    let flags =
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let Ok(db) = Connection::open_with_flags(path, flags) else {
        return true;
    };
    match db.query_row(
        "SELECT COUNT(*) FROM meta WHERE key = ?1",
        [PRIVATE],
        |row| row.get::<_, i64>(0),
    ) {
        Ok(count) => count > 0,
        // A file made before the meta table existed has nothing private.
        Err(rusqlite::Error::SqliteFailure(_, Some(message)))
            if message.contains("no such table") =>
        {
            false
        }
        Err(_) => true,
    }
}

impl Memory {
    pub fn open(path: &Path) -> Result<Self, MemoryError> {
        // Created owner-only before SQLite opens it, so its journal files
        // (which SQLite gives the database's mode) are private too.
        crate::private::prepare_database(path).map_err(|source| MemoryError::Io {
            path: path.display().to_string(),
            source,
        })?;
        let mut memory = Connection::open(path)
            .map_err(MemoryError::from)
            .and_then(Self::init)
            .map_err(|e| {
                if is_damaged(&e) {
                    MemoryError::Damaged {
                        path: path.display().to_string(),
                    }
                } else {
                    e
                }
            })?;
        memory.folder = path.parent().map(Path::to_path_buf);
        Ok(memory)
    }

    pub fn in_memory() -> Result<Self, MemoryError> {
        Self::init(Connection::open_in_memory()?)
    }

    /// The folder the database file is in; `None` for [`Memory::in_memory`].
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    fn init(db: Connection) -> Result<Self, MemoryError> {
        // Deleted words are overwritten in the file, not just unlinked, so
        // forgetting and tidying leave nothing to dig out.
        db.execute_batch("PRAGMA secure_delete = ON;")?;
        db.execute_batch(SCHEMA)?;
        // The conversation's search index, built from what is saved the
        // first time a file opens with this version.
        let has_index = db
            .prepare("SELECT 1 FROM sqlite_master WHERE name = 'turns_fts'")?
            .exists([])?;
        if !has_index {
            db.execute_batch(&format!("BEGIN; {TURNS_FTS} COMMIT;"))?;
        }
        db.execute_batch(TURNS_FTS_SECURE)?;
        // Tidy-up copies from before suggestions get the column now.
        for column in ["proposed", "mirrored"] {
            let has = db
                .prepare("SELECT 1 FROM pragma_table_info('tidied') WHERE name = ?1")?
                .exists([column])?;
            if !has {
                db.execute_batch(&format!(
                    "ALTER TABLE tidied ADD COLUMN {column} INTEGER NOT NULL DEFAULT 0"
                ))?;
            }
        }
        // Files from before facts kept their source get the column now.
        let has_source = db
            .prepare("SELECT 1 FROM pragma_table_info('facts') WHERE name = 'source'")?
            .exists([])?;
        if !has_source {
            db.execute_batch("ALTER TABLE facts ADD COLUMN source INTEGER")?;
        }
        // And where they came from, and when they were last changed.
        for (column, kind) in [
            ("origin", "TEXT"),
            ("edited", "TEXT"),
            ("pinned", "INTEGER"),
            ("kept", "INTEGER"),
        ] {
            let has = db
                .prepare("SELECT 1 FROM pragma_table_info('facts') WHERE name = ?1")?
                .exists([column])?;
            if !has {
                db.execute_batch(&format!("ALTER TABLE facts ADD COLUMN {column} {kind}"))?;
            }
        }
        Ok(Self {
            db,
            folder: None,
            learning: std::cell::RefCell::new(Learned::Conversation),
            asked: std::cell::RefCell::new(None),
        })
    }

    /// Stores one message and returns its number. While the conversation is
    /// private it is kept only in this process's memory and never written
    /// to the file; the number is then `None`.
    pub fn add_turn(
        &self,
        session: &str,
        role: Role,
        text: &str,
    ) -> Result<Option<i64>, MemoryError> {
        let table = if self.private()? {
            "private_turns"
        } else {
            "turns"
        };
        let text = clean_controls(text);
        self.db.execute(
            &format!("INSERT INTO {table} (session, role, text, at) VALUES (?1, ?2, ?3, ?4)"),
            params![session, role.as_str(), &*text, Utc::now().to_rfc3339()],
        )?;
        Ok((table == "turns").then(|| self.db.last_insert_rowid()))
    }

    /// Keeps the message now being answered for `/retry`, or drops the
    /// last one (`None`) when this message cannot be sent again as it is.
    pub fn set_asked(&self, asked: Option<Asked>) {
        *self.asked.borrow_mut() = asked;
    }

    /// The message `/retry` answers again, if there is one.
    pub fn asked(&self) -> Option<Asked> {
        self.asked.borrow().clone()
    }

    /// Whether `turns` end with `question` and an answer to it.
    pub fn ends_with_exchange(turns: &[Turn], question: &str) -> bool {
        matches!(turns, [.., user, bot] if user.role == Role::User
            && bot.role == Role::Bot
            && user.text == clean_controls(question))
    }

    /// Takes the newest exchange out of the log when it is `question` and
    /// its answer, to put a new answer in its place. Returns whether it was.
    pub fn drop_last_exchange(&self, question: &str) -> Result<bool, MemoryError> {
        if !Self::ends_with_exchange(&self.recent_turns(1)?, question) {
            return Ok(false);
        }
        let table = if self.private()? {
            "private_turns"
        } else {
            "turns"
        };
        Ok(self.db.execute(
            &format!(
                "DELETE FROM {table} WHERE id IN \
                 (SELECT id FROM {table} ORDER BY id DESC LIMIT 2)"
            ),
            [],
        )? > 0)
    }

    /// Only accept a follow-up to the very last reply, in this session.
    pub fn just_asked(&self, session: &str, question: &str) -> Result<bool, MemoryError> {
        if self.private()? {
            return Ok(false);
        }
        Ok(self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM turns WHERE id = (SELECT max(id) FROM turns)
             AND session = ?1 AND role = 'bot' AND text = ?2
             AND datetime(at) BETWEEN datetime('now','-5 minutes') AND datetime('now'))",
            params![session, question],
            |row| row.get(0),
        )?)
    }

    fn query_turns(&self, sql: &str, limit: i64) -> Result<Vec<StoredTurn>, MemoryError> {
        let mut stmt = self.db.prepare(sql)?;
        let turns = stmt
            .query_map([limit], |row| {
                Ok(StoredTurn {
                    id: row.get(0)?,
                    turn: Turn {
                        role: Role::from_db(&row.get::<_, String>(1)?),
                        text: row.get(2)?,
                        at: parse_at(row.get(3)?),
                    },
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(turns)
    }

    /// The last `exchanges` user/bot exchanges across all sessions, oldest
    /// first, so a restarted bot still knows what was just said. A private
    /// conversation's messages come last; they are always the newest.
    pub fn recent_turns(&self, exchanges: usize) -> Result<Vec<Turn>, MemoryError> {
        let wanted = exchanges.saturating_mul(2);
        let limit = i64::try_from(wanted).unwrap_or(i64::MAX);
        let newest_first = |table: &str| {
            format!("SELECT id, role, text, at FROM {table} ORDER BY id DESC LIMIT ?1")
        };
        let mut turns = self.query_turns(&newest_first("private_turns"), limit)?;
        if turns.len() < wanted {
            turns.extend(self.query_turns(&newest_first("turns"), limit)?);
        }
        turns.truncate(wanted);
        turns.reverse();
        Ok(turns.into_iter().map(|stored| stored.turn).collect())
    }

    /// Every message saved in the file, oldest first.
    pub fn stored_turns(&self) -> Result<Vec<StoredTurn>, MemoryError> {
        self.query_turns(
            "SELECT id, role, text, at FROM turns WHERE ?1 ORDER BY id",
            1,
        )
    }

    /// One saved message, if it is still there.
    pub fn turn(&self, id: i64) -> Result<Option<Turn>, MemoryError> {
        Ok(self
            .query_turns("SELECT id, role, text, at FROM turns WHERE id = ?1", id)?
            .into_iter()
            .next()
            .map(|stored| stored.turn))
    }

    /// Replaces a saved message's words with [`REDACTED`].
    pub fn redact_turn(&self, id: i64) -> Result<bool, MemoryError> {
        Ok(self.db.execute(
            "UPDATE turns SET text = ?1 WHERE id = ?2 AND text != ?1",
            params![REDACTED, id],
        )? > 0)
    }

    /// How many messages are saved in the file.
    pub fn turn_count(&self) -> Result<usize, MemoryError> {
        let count: i64 = self
            .db
            .query_row("SELECT COUNT(*) FROM turns", [], |row| row.get(0))?;
        Ok(usize::try_from(count).unwrap_or(0))
    }

    /// Stores a fact. Returns `false` when it was already known, or when the
    /// conversation is private and nothing may be saved.
    pub fn remember(&self, fact: &str) -> Result<bool, MemoryError> {
        self.insert_fact(fact, None, None)
    }

    /// Stores a fact learned from the saved message `source` in the
    /// conversation now running (see [`Memory::set_learning`]).
    pub fn remember_from(&self, fact: &str, source: Option<i64>) -> Result<bool, MemoryError> {
        let learned = self.learning.borrow().clone();
        self.remember_as(fact, source, &learned)
    }

    /// Stores a fact with where it came from.
    pub fn remember_as(
        &self,
        fact: &str,
        source: Option<i64>,
        learned: &Learned,
    ) -> Result<bool, MemoryError> {
        self.insert_fact(fact, source, Some(learned))
    }

    fn insert_fact(
        &self,
        fact: &str,
        source: Option<i64>,
        learned: Option<&Learned>,
    ) -> Result<bool, MemoryError> {
        let fact = clean_controls(fact);
        let fact = fact.trim();
        if fact.is_empty() || self.private()? {
            return Ok(false);
        }
        let added = self.db.execute(
            "INSERT OR IGNORE INTO facts (text, at, source, origin) VALUES (?1, ?2, ?3, ?4)",
            params![
                fact,
                Utc::now().to_rfc3339(),
                source,
                learned.map(Learned::code)
            ],
        )?;
        Ok(added > 0)
    }

    /// Says how facts from the conversation now running are learned, typed
    /// or spoken. Front ends that know set it before each turn.
    pub fn set_learning(&self, learned: Learned) {
        *self.learning.borrow_mut() = learned;
    }

    /// Changes a fact's words. Returns `false` when there is no such fact.
    /// Words another fact already has are refused by the database.
    pub fn edit_fact(&self, id: i64, text: &str) -> Result<bool, MemoryError> {
        Ok(self.db.execute(
            "UPDATE facts SET text = ?1, edited = ?2 WHERE id = ?3",
            params![clean_controls(text).trim(), Utc::now().to_rfc3339(), id],
        )? > 0)
    }

    fn query_facts(&self, sql: &str, value: i64) -> Result<Vec<Fact>, MemoryError> {
        let mut stmt = self.db.prepare(sql)?;
        let facts = stmt
            .query_map([value], |row| {
                Ok(Fact {
                    id: row.get(0)?,
                    // Facts saved before they were cleaned on the way in
                    // are cleaned on the way out, before they reach a
                    // prompt or a screen.
                    text: clean_controls(&row.get::<_, String>(1)?).into_owned(),
                    at: parse_at(row.get(2)?),
                    source: row.get(3)?,
                    learned: row
                        .get::<_, Option<String>>(4)?
                        .map(|code| Learned::from_code(&code)),
                    edited: row.get::<_, Option<String>>(5)?.map(parse_at),
                    pinned: row.get::<_, Option<i64>>(6)?.map(|p| p != 0),
                    kept: row.get::<_, Option<i64>>(7)?.unwrap_or(0) != 0,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(facts)
    }

    /// The most recent `limit` facts, oldest first.
    pub fn facts(&self, limit: usize) -> Result<Vec<Fact>, MemoryError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut facts = self.query_facts(
            "SELECT id, text, at, source, origin, edited, pinned, kept FROM facts ORDER BY id DESC LIMIT ?1",
            limit,
        )?;
        facts.reverse();
        Ok(facts)
    }

    /// One fact, if there is one with that number.
    pub fn fact(&self, id: i64) -> Result<Option<Fact>, MemoryError> {
        Ok(self
            .query_facts(
                "SELECT id, text, at, source, origin, edited, pinned, kept FROM facts WHERE id = ?1",
                id,
            )?
            .into_iter()
            .next())
    }

    /// Pins a fact so it goes with every message, or unpins it. Returns
    /// `false` when there is no such fact.
    pub fn set_pinned(&self, id: i64, pinned: bool) -> Result<bool, MemoryError> {
        Ok(self.db.execute(
            "UPDATE facts SET pinned = ?1 WHERE id = ?2",
            params![i64::from(pinned), id],
        )? > 0)
    }

    /// Saved messages that match `words` (any of them, as word beginnings),
    /// best match first, leaving out messages numbered `before` or later
    /// (those the brain sees anyway) and removed ones. At most `limit`.
    pub fn search_turns(
        &self,
        words: &[String],
        before: Option<i64>,
        limit: usize,
    ) -> Result<Vec<StoredTurn>, MemoryError> {
        let terms: Vec<String> = words
            .iter()
            .map(|w| {
                w.chars()
                    .filter(|c| c.is_alphanumeric())
                    .collect::<String>()
            })
            .filter(|w| !w.is_empty())
            .map(|w| format!("\"{w}\"*"))
            .collect();
        if terms.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let query = terms.join(" OR ");
        let mut stmt = self.db.prepare(
            "SELECT t.id, t.role, t.text, t.at FROM turns_fts f JOIN turns t ON t.id = f.rowid \
             WHERE turns_fts MATCH ?1 AND t.id < ?2 AND t.text != ?3 \
             ORDER BY bm25(turns_fts) LIMIT ?4",
        )?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let turns = stmt
            .query_map(
                params![query, before.unwrap_or(i64::MAX), REDACTED, limit],
                |row| {
                    Ok(StoredTurn {
                        id: row.get(0)?,
                        turn: Turn {
                            role: Role::from_db(&row.get::<_, String>(1)?),
                            text: row.get(2)?,
                            at: parse_at(row.get(3)?),
                        },
                    })
                },
            )?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(turns)
    }

    /// The number of the oldest of the newest `messages` saved messages, so
    /// a search can leave out what the recent history already holds.
    pub fn newest_turn_ids(&self, messages: usize) -> Result<Option<i64>, MemoryError> {
        let limit = i64::try_from(messages).unwrap_or(i64::MAX);
        Ok(self.db.query_row(
            "SELECT MIN(id) FROM (SELECT id FROM turns ORDER BY id DESC LIMIT ?1)",
            [limit],
            |row| row.get(0),
        )?)
    }

    fn insert_tidied(
        &self,
        fact: &Fact,
        origin: Option<&str>,
        reason: &str,
        run: &str,
        proposed: bool,
    ) -> Result<i64, MemoryError> {
        self.db.execute(
            "INSERT INTO tidied (fact, text, at, source, origin, reason, run, proposed) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                fact.id,
                fact.text,
                fact.at.to_rfc3339(),
                fact.source,
                origin,
                reason,
                run,
                i64::from(proposed)
            ],
        )?;
        Ok(self.db.last_insert_rowid())
    }

    /// Takes a fact out for a tidy-up, keeping a copy that
    /// [`Memory::restore_tidied`] can put back. `reason` says why in a few
    /// words; `run` names the tidy-up.
    /// Gives the copy's number.
    pub fn tidy_away(&self, fact: &Fact, reason: &str, run: &str) -> Result<i64, MemoryError> {
        let origin = fact.learned.as_ref().map(Learned::code);
        let row = self.insert_tidied(fact, origin.as_deref(), reason, run, false)?;
        self.forget(fact.id)?;
        Ok(row)
    }

    /// Notes that taking out tidied copy `id` also took a `Memory.md`
    /// line out.
    pub fn set_tidied_mirrored(&self, id: i64) -> Result<(), MemoryError> {
        self.db
            .execute("UPDATE tidied SET mirrored = 1 WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Takes a journal lesson out for a tidy-up, like [`Memory::tidy_away`];
    /// `lesson` holds the journal entry's number, words and time.
    pub fn tidy_away_lesson(
        &self,
        lesson: &Fact,
        reason: &str,
        run: &str,
    ) -> Result<(), MemoryError> {
        self.insert_tidied(lesson, Some(TIDIED_LESSON), reason, run, false)?;
        self.replace_summary(lesson.id, None)
    }

    /// Saves a tidy-up's suggestion to take out a fact (or, with `lesson`,
    /// a journal lesson) without taking it out: the user decides. A fact
    /// that already has a suggestion waiting gets no second one.
    pub fn propose_tidy(
        &self,
        fact: &Fact,
        lesson: bool,
        reason: &str,
        run: &str,
    ) -> Result<bool, MemoryError> {
        let origin = if lesson {
            Some(TIDIED_LESSON.to_string())
        } else {
            fact.learned.as_ref().map(|l| l.code().to_string())
        };
        let waiting = self
            .tidied()?
            .into_iter()
            .any(|t| t.proposed && t.fact.id == fact.id && t.lesson == lesson);
        if waiting {
            return Ok(false);
        }
        self.insert_tidied(fact, origin.as_deref(), reason, run, true)?;
        Ok(true)
    }

    /// The facts tidy-ups took out that can still be put back, and the
    /// suggestions waiting for the user, newest first.
    pub fn tidied(&self) -> Result<Vec<Tidied>, MemoryError> {
        let mut stmt = self.db.prepare(
            "SELECT id, fact, text, at, source, origin, reason, run, proposed, mirrored \
             FROM tidied ORDER BY id DESC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok(Tidied {
                    id: row.get(0)?,
                    fact: Fact {
                        id: row.get(1)?,
                        text: row.get(2)?,
                        at: parse_at(row.get(3)?),
                        source: row.get(4)?,
                        learned: row
                            .get::<_, Option<String>>(5)?
                            .filter(|code| code != TIDIED_LESSON)
                            .map(|code| Learned::from_code(&code)),
                        edited: None,
                        pinned: None,
                        kept: false,
                    },
                    lesson: row.get::<_, Option<String>>(5)?.as_deref() == Some(TIDIED_LESSON),
                    reason: row.get(6)?,
                    run: row.get(7)?,
                    proposed: row.get::<_, i64>(8)? != 0,
                    mirrored: row.get::<_, i64>(9)? != 0,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Marks a fact as one the user chose to keep through a tidy-up.
    pub fn set_kept(&self, id: i64) -> Result<bool, MemoryError> {
        Ok(self
            .db
            .execute("UPDATE facts SET kept = 1 WHERE id = ?1", [id])?
            > 0)
    }

    /// Puts a tidied fact back, or turns down a suggestion to take one
    /// out; either way the fact is marked kept so no tidy-up suggests it
    /// again. Gives the row it acted on, or `None` when there is no such
    /// row. A fact whose words are remembered again meanwhile just drops
    /// the copy.
    pub fn restore_tidied(&self, id: i64) -> Result<Option<Tidied>, MemoryError> {
        let Some(row) = self.tidied()?.into_iter().find(|t| t.id == id) else {
            return Ok(None);
        };
        if row.proposed {
            if !row.lesson {
                self.set_kept(row.fact.id)?;
            }
        } else if row.lesson {
            self.db.execute(
                "INSERT INTO summaries (session, text, at) VALUES ('restored', ?1, ?2)",
                params![row.fact.text, row.fact.at.to_rfc3339()],
            )?;
        } else {
            self.db.execute(
                "INSERT OR IGNORE INTO facts (text, at, source, origin, kept) \
                 VALUES (?1, ?2, ?3, ?4, 1)",
                params![
                    row.fact.text,
                    row.fact.at.to_rfc3339(),
                    row.fact.source,
                    row.fact.learned.as_ref().map(Learned::code)
                ],
            )?;
            self.db.execute(
                "UPDATE facts SET kept = 1 WHERE text = ?1",
                [&row.fact.text],
            )?;
        }
        self.db.execute("DELETE FROM tidied WHERE id = ?1", [id])?;
        Ok(Some(row))
    }

    /// Turns a waiting suggestion into a tidied copy: the fact or lesson
    /// is taken out now. `still_ok` checks the fact as it is now (it may
    /// have been changed, pinned or forgotten since the suggestion); when
    /// it says no, or the words changed, nothing is taken out and the
    /// suggestion goes.
    pub fn accept_tidied(
        &self,
        id: i64,
        run: &str,
        still_ok: impl Fn(&Fact) -> bool,
    ) -> Result<Option<Accepted>, MemoryError> {
        let Some(row) = self
            .tidied()?
            .into_iter()
            .find(|t| t.id == id && t.proposed)
        else {
            return Ok(None);
        };
        let unchanged = if row.lesson {
            self.stored_summaries()?
                .iter()
                .any(|e| e.id == row.fact.id && e.text == row.fact.text)
        } else {
            self.fact(row.fact.id)?
                .is_some_and(|f| f.text == row.fact.text && still_ok(&f))
        };
        if !unchanged {
            self.db.execute("DELETE FROM tidied WHERE id = ?1", [id])?;
            return Ok(Some(Accepted::Changed));
        }
        self.db.execute(
            "UPDATE tidied SET proposed = 0, run = ?1 WHERE id = ?2",
            params![run, id],
        )?;
        if row.lesson {
            self.replace_summary(row.fact.id, None)?;
        } else {
            self.forget(row.fact.id)?;
        }
        Ok(Some(Accepted::Taken(Tidied {
            proposed: false,
            run: run.to_string(),
            ..row
        })))
    }

    /// Deletes tidied copies for good: those `gone` picks.
    pub fn drop_tidied(&self, gone: impl Fn(&Tidied) -> bool) -> Result<usize, MemoryError> {
        let mut dropped = 0;
        for row in self.tidied()? {
            if gone(&row) {
                dropped += self
                    .db
                    .execute("DELETE FROM tidied WHERE id = ?1", [row.id])?;
            }
        }
        Ok(dropped)
    }

    /// The fact number the last tidy-up read up to, so the next one reads
    /// the next batch.
    pub fn tidy_cursor(&self) -> Result<i64, MemoryError> {
        Ok(self
            .meta(TIDY_CURSOR)?
            .and_then(|v| v.parse().ok())
            .unwrap_or(0))
    }

    /// Notes where the last tidy-up read up to.
    pub fn set_tidy_cursor(&self, id: i64) -> Result<(), MemoryError> {
        self.set_meta(TIDY_CURSOR, &id.to_string())
    }

    /// When memory was last tidied, if ever.
    pub fn tidied_at(&self) -> Result<Option<DateTime<Utc>>, MemoryError> {
        Ok(self.meta(TIDIED_AT)?.map(parse_at))
    }

    /// A short mark of what the facts and journal hold, so a tidy-up can
    /// tell whether anything changed since the last one.
    pub fn tidy_mark(&self) -> Result<String, MemoryError> {
        let (facts, newest): (i64, Option<i64>) =
            self.db
                .query_row("SELECT COUNT(*), MAX(id) FROM facts", [], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })?;
        let journal: Option<i64> =
            self.db
                .query_row("SELECT MAX(id) FROM summaries", [], |row| row.get(0))?;
        Ok(format!(
            "{facts}:{}:{}",
            newest.unwrap_or(0),
            journal.unwrap_or(0)
        ))
    }

    /// The mark left by the last tidy-up.
    pub fn last_tidy_mark(&self) -> Result<Option<String>, MemoryError> {
        self.meta(TIDY_MARK)
    }

    /// Notes that memory was tidied now.
    pub fn mark_tidied(&self) -> Result<(), MemoryError> {
        self.set_meta(TIDIED_AT, &Utc::now().to_rfc3339())?;
        let mark = self.tidy_mark()?;
        self.set_meta(TIDY_MARK, &mark)
    }

    /// Deletes one fact row. Returns `false` when no fact has that id. This
    /// leaves other copies alone; [`crate::forgetting`] removes those too.
    pub fn forget(&self, id: i64) -> Result<bool, MemoryError> {
        Ok(self.db.execute("DELETE FROM facts WHERE id = ?1", [id])? > 0)
    }

    /// Deletes the facts that `what` describes and returns them. A fact
    /// matches when it contains `what`, or contains every word of `what`
    /// that is at least three letters long.
    pub fn forget_matching(&self, what: &str) -> Result<Vec<Fact>, MemoryError> {
        let found = self.matching_facts(what)?;
        for fact in &found {
            self.forget(fact.id)?;
        }
        Ok(found)
    }

    /// The facts that `what` describes, as [`Memory::forget_matching`]
    /// decides, without deleting them.
    pub fn matching_facts(&self, what: &str) -> Result<Vec<Fact>, MemoryError> {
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
                forgotten.push(fact);
            }
        }
        Ok(forgotten)
    }

    /// Saves a session summary, unless the conversation is private.
    pub fn add_summary(&self, session: &str, text: &str) -> Result<(), MemoryError> {
        if self.private()? {
            return Ok(());
        }
        self.db.execute(
            "INSERT INTO summaries (session, text, at) VALUES (?1, ?2, ?3)",
            params![session, &*clean_controls(text), Utc::now().to_rfc3339()],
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

    /// Every session summary, oldest first, with its number.
    pub fn stored_summaries(&self) -> Result<Vec<StoredSummary>, MemoryError> {
        self.query_summaries("SELECT id, text, at FROM summaries WHERE ?1 ORDER BY id", 1)
    }

    /// The newest `limit` journal entries, newest first.
    pub fn latest_summaries(&self, limit: usize) -> Result<Vec<StoredSummary>, MemoryError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        self.query_summaries(
            "SELECT id, text, at FROM summaries ORDER BY id DESC LIMIT ?1",
            limit,
        )
    }

    fn query_summaries(&self, sql: &str, value: i64) -> Result<Vec<StoredSummary>, MemoryError> {
        let mut stmt = self.db.prepare(sql)?;
        let summaries = stmt
            .query_map([value], |row| {
                Ok(StoredSummary {
                    id: row.get(0)?,
                    text: row.get(1)?,
                    at: parse_at(row.get(2)?),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(summaries)
    }

    /// Rewrites a summary, or deletes it when `text` is `None`.
    pub fn replace_summary(&self, id: i64, text: Option<&str>) -> Result<(), MemoryError> {
        match text {
            Some(text) => self.db.execute(
                "UPDATE summaries SET text = ?1 WHERE id = ?2",
                params![&*clean_controls(text), id],
            )?,
            None => self
                .db
                .execute("DELETE FROM summaries WHERE id = ?1", [id])?,
        };
        Ok(())
    }

    /// Whether the conversation is private: nothing new is saved.
    pub fn private(&self) -> Result<bool, MemoryError> {
        Ok(self.meta(PRIVATE)?.is_some())
    }

    /// Turns the private conversation on or off. It stays on across
    /// restarts until turned off. Turning it off drops what was said while
    /// it was on. Returns whether anything changed.
    pub fn set_private(&self, on: bool) -> Result<bool, MemoryError> {
        if self.private()? == on {
            return Ok(false);
        }
        self.set_asked(None);
        if on {
            self.set_meta(PRIVATE, &Utc::now().to_rfc3339())?;
        } else {
            self.db
                .execute("DELETE FROM meta WHERE key = ?1", [PRIVATE])?;
            self.db.execute("DELETE FROM private_turns", [])?;
        }
        Ok(true)
    }

    fn meta(&self, key: &str) -> Result<Option<String>, MemoryError> {
        let mut stmt = self.db.prepare("SELECT value FROM meta WHERE key = ?1")?;
        let mut rows = stmt.query([key])?;
        Ok(match rows.next()? {
            Some(row) => Some(row.get(0)?),
            None => None,
        })
    }

    fn set_meta(&self, key: &str, value: &str) -> Result<(), MemoryError> {
        self.db.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Deletes the whole conversation log, so the next turn starts fresh,
    /// and notes when that happened. Facts and session summaries stay.
    /// Returns how many messages were deleted.
    pub fn clear_conversation(&self) -> Result<usize, MemoryError> {
        self.set_asked(None);
        let deleted = self.db.execute("DELETE FROM turns", [])?
            + self.db.execute("DELETE FROM private_turns", [])?;
        self.set_meta(CLEARED_AT, &Utc::now().to_rfc3339())?;
        Ok(deleted)
    }

    /// When the conversation was last cleared, if ever.
    pub fn cleared_at(&self) -> Result<Option<DateTime<Utc>>, MemoryError> {
        Ok(self.meta(CLEARED_AT)?.map(parse_at))
    }

    /// Erases everything the bot remembers.
    pub fn wipe(&self) -> Result<(), MemoryError> {
        self.set_asked(None);
        self.db.execute_batch(
            "DELETE FROM turns; DELETE FROM private_turns; DELETE FROM facts; \
             DELETE FROM summaries; DELETE FROM tidied; DELETE FROM meta;",
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forgotten_words_leave_the_search_index_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("memory.db");
        let memory = Memory::open(&path).unwrap();
        memory
            .add_turn("s", Role::User, "my secret word is zanzibarquux")
            .unwrap();
        for i in 0..50 {
            memory
                .add_turn("s", Role::User, &format!("filler {i}"))
                .unwrap();
        }
        crate::forgetting::forget(
            &memory,
            &[],
            crate::forgetting::Target::Described("zanzibarquux"),
            true,
        )
        .unwrap();
        drop(memory);
        let mut bytes = std::fs::read(&path).unwrap();
        if let Ok(wal) = std::fs::read(dir.path().join("memory.db-wal")) {
            bytes.extend(wal);
        }
        assert!(!bytes.windows(12).any(|w| w == b"zanzibarquux"));
    }

    #[test]
    fn a_damaged_memory_file_is_named_once_with_what_to_do() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("memory.db");
        std::fs::write(
            &path,
            "this is not a database, just some words in a file\n".repeat(200),
        )
        .unwrap();
        let Err(error) = Memory::open(&path) else {
            panic!("a damaged file does not open");
        };
        assert!(matches!(error, MemoryError::Damaged { .. }), "{error:?}");
        assert!(std::error::Error::source(&error).is_none());
        let text = error.to_string();
        assert_eq!(text.matches("not a").count(), 1, "{text}");
        assert!(text.contains("Move it aside"), "{text}");
    }

    #[test]
    fn control_characters_are_not_saved() {
        let memory = Memory::in_memory().unwrap();
        let evil = "evil \x1b[31mRED\x1b[0m \x1b]0;t\x07 fact\u{202E}";
        let source = memory.add_turn("s", Role::User, evil).unwrap();
        assert!(memory.remember_from(evil, source).unwrap());
        assert_eq!(memory.facts(1).unwrap()[0].text, "evil RED  fact");
        assert_eq!(
            memory.turn(source.unwrap()).unwrap().unwrap().text,
            "evil RED  fact"
        );
        let id = memory.facts(1).unwrap()[0].id;
        memory.edit_fact(id, "new \x1b[2J words").unwrap();
        assert_eq!(memory.fact(id).unwrap().unwrap().text, "new  words");
        memory.add_summary("s", "Learned: \x1b]0;t\x07ok").unwrap();
        assert_eq!(
            memory.summaries(1).unwrap(),
            vec!["Learned: ok".to_string()]
        );

        // A fact saved raw by an older version is read back clean.
        memory
            .db
            .execute(
                "INSERT INTO facts (text, at) VALUES (?1, ?2)",
                params!["old \x1b]0;t\x07fact", Utc::now().to_rfc3339()],
            )
            .unwrap();
        assert_eq!(memory.facts(1).unwrap()[0].text, "old fact");
    }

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
    fn facts_keep_where_they_came_from_and_old_files_still_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("memory.db");
        {
            // A file from before sources were kept: no source, origin or
            // edited columns.
            let db = Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE facts (id INTEGER PRIMARY KEY AUTOINCREMENT, \
                 text TEXT NOT NULL UNIQUE COLLATE NOCASE, at TEXT NOT NULL); \
                 INSERT INTO facts (text, at) VALUES ('likes tea', '2025-01-01T00:00:00Z');",
            )
            .unwrap();
        }
        let memory = Memory::open(&path).unwrap();
        let old = &memory.facts(5).unwrap()[0];
        assert_eq!(old.learned, None);
        assert_eq!(old.edited, None);

        memory.set_learning(Learned::Spoken);
        memory.remember_from("has a dog", None).unwrap();
        memory
            .remember_as("reads sci-fi", None, &Learned::File("books.txt".into()))
            .unwrap();
        let facts = memory.facts(5).unwrap();
        assert_eq!(facts[1].learned, Some(Learned::Spoken));
        assert_eq!(facts[2].learned, Some(Learned::File("books.txt".into())));
        assert!(facts[2]
            .learned
            .as_ref()
            .unwrap()
            .words()
            .contains("books.txt"));

        assert!(memory.edit_fact(facts[1].id, "has two dogs").unwrap());
        let edited = memory.fact(facts[1].id).unwrap().unwrap();
        assert_eq!(edited.text, "has two dogs");
        assert!(edited.edited.is_some());
        assert!(memory.edit_fact(facts[1].id, "likes tea").is_err());
        assert!(!memory.edit_fact(999, "x").unwrap());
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
