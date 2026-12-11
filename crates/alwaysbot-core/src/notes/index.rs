//! The search index of the note vaults: a SQLite file with a full-text
//! (FTS5) table in AlwaysBot's own folder, never in a vault.
//!
//! Each note is kept with the time it last changed and its size; before a
//! search only notes whose time or size differ are read again, new ones
//! are added and notes that are gone are dropped. Which files count as
//! notes is decided by the same walk as a search without the index
//! (`note_files`), so both see the same notes.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};

use super::{strip_front_matter, title_of, NoteFile};

/// Bumped when the tables change; an index of another version is rebuilt.
const VERSION: i64 = 1;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS notes (
    id INTEGER PRIMARY KEY,
    vault BLOB NOT NULL,
    path BLOB NOT NULL,
    changed INTEGER NOT NULL,
    size INTEGER NOT NULL,
    readable INTEGER NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    UNIQUE (vault, path)
);
CREATE TABLE IF NOT EXISTS vaults (
    vault BLOB PRIMARY KEY,
    synced INTEGER NOT NULL
);
CREATE VIRTUAL TABLE IF NOT EXISTS notes_fts USING fts5(
    title, body, content='notes', content_rowid='id',
    tokenize='unicode61 remove_diacritics 2'
);
CREATE TRIGGER IF NOT EXISTS notes_ai AFTER INSERT ON notes BEGIN
    INSERT INTO notes_fts(rowid, title, body) VALUES (new.id, new.title, new.body);
END;
CREATE TRIGGER IF NOT EXISTS notes_ad AFTER DELETE ON notes BEGIN
    INSERT INTO notes_fts(notes_fts, rowid, title, body)
        VALUES ('delete', old.id, old.title, old.body);
END;
CREATE TRIGGER IF NOT EXISTS notes_au AFTER UPDATE ON notes BEGIN
    INSERT INTO notes_fts(notes_fts, rowid, title, body)
        VALUES ('delete', old.id, old.title, old.body);
    INSERT INTO notes_fts(rowid, title, body) VALUES (new.id, new.title, new.body);
END;
";

const DROP: &str = "
DROP TRIGGER IF EXISTS notes_ai;
DROP TRIGGER IF EXISTS notes_ad;
DROP TRIGGER IF EXISTS notes_au;
DROP TABLE IF EXISTS notes_fts;
DROP TABLE IF EXISTS notes;
DROP TABLE IF EXISTS vaults;
";

#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    #[error("notes index: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("notes index: {0}")]
    Io(#[from] std::io::Error),
}

/// What one update of a vault did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Synced {
    /// Notes read because they were new or had changed.
    pub read: usize,
    /// Notes dropped because they are gone.
    pub removed: usize,
    /// Notes in the index for the vault afterwards.
    pub notes: usize,
}

/// What the index holds for one vault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultStatus {
    pub vault: PathBuf,
    pub notes: usize,
    /// When it was last brought up to date.
    pub synced: Option<SystemTime>,
}

pub struct NoteIndex {
    db: Connection,
}

#[cfg(unix)]
fn key(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

#[cfg(unix)]
fn from_key(bytes: Vec<u8>) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    PathBuf::from(std::ffi::OsString::from_vec(bytes))
}

#[cfg(not(unix))]
fn key(path: &Path) -> Vec<u8> {
    path.to_string_lossy().into_owned().into_bytes()
}

#[cfg(not(unix))]
fn from_key(bytes: Vec<u8>) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(&bytes).into_owned())
}

fn nanos(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// The FTS5 query for `terms`: any of them, each also as the start of a
/// longer word. Terms hold only letters and digits, quoted all the same.
fn match_query(terms: &[String]) -> String {
    terms
        .iter()
        .map(|term| format!("\"{}\"*", term.replace('"', "")))
        .collect::<Vec<_>>()
        .join(" OR ")
}

impl NoteIndex {
    /// Opens the index at `path`, creating it (and its folder) when needed.
    /// An index from another version is emptied and filled again.
    pub fn open(path: &Path) -> Result<Self, IndexError> {
        // Owner-only, as the notes it holds may be.
        crate::private::prepare_database(path)?;
        let db = Connection::open(path)?;
        // The desktop app and the command line may use it at the same time.
        db.busy_timeout(std::time::Duration::from_secs(3))?;
        let _: String = db.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version != VERSION {
            db.execute_batch(DROP)?;
            db.execute_batch(SCHEMA)?;
            db.execute_batch(&format!("PRAGMA user_version = {VERSION}"))?;
        } else {
            db.execute_batch(SCHEMA)?;
        }
        Ok(Self { db })
    }

    /// Brings the vault at `root` up to date with `files`, the notes found
    /// in it just now: new and changed notes are read, missing ones dropped.
    pub(crate) fn sync(&self, root: &Path, files: &[NoteFile]) -> Result<Synced, IndexError> {
        let vault = key(root);
        let tx = self.db.unchecked_transaction()?;
        let mut known: HashMap<Vec<u8>, (i64, i64, i64)> = HashMap::new();
        {
            let mut rows =
                tx.prepare_cached("SELECT id, path, changed, size FROM notes WHERE vault = ?1")?;
            let found = rows.query_map(params![vault], |row| {
                Ok((
                    row.get::<_, Vec<u8>>(1)?,
                    (row.get(0)?, row.get(2)?, row.get(3)?),
                ))
            })?;
            for row in found {
                let (path, entry) = row?;
                known.insert(path, entry);
            }
        }
        let mut synced = Synced::default();
        for file in files {
            let relative = file.path.strip_prefix(root).unwrap_or(&file.path);
            let path = key(relative);
            let changed = nanos(file.changed);
            let size = i64::try_from(file.size).unwrap_or(i64::MAX);
            let before = known.remove(&path);
            if before.is_some_and(|(_, c, s)| c == changed && s == size) {
                continue;
            }
            synced.read += 1;
            // Not UTF-8, or gone: kept as unreadable so it is not read
            // again until it changes, and never matched.
            let (readable, body) = match fs::read_to_string(&file.path) {
                Ok(text) => (true, strip_front_matter(&text).to_string()),
                Err(_) => (false, String::new()),
            };
            let title = title_of(&file.path);
            match before {
                Some((id, _, _)) => {
                    tx.prepare_cached(
                        "UPDATE notes SET changed = ?2, size = ?3, readable = ?4, title = ?5, \
                         body = ?6 WHERE id = ?1",
                    )?
                    .execute(params![id, changed, size, readable, title, body])?;
                }
                None => {
                    tx.prepare_cached(
                        "INSERT INTO notes (vault, path, changed, size, readable, title, body) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    )?
                    .execute(params![vault, path, changed, size, readable, title, body])?;
                }
            }
        }
        for (id, _, _) in known.into_values() {
            tx.execute("DELETE FROM notes WHERE id = ?1", params![id])?;
            synced.removed += 1;
        }
        tx.execute(
            "INSERT INTO vaults (vault, synced) VALUES (?1, ?2) \
             ON CONFLICT (vault) DO UPDATE SET synced = excluded.synced",
            params![vault, now_secs()],
        )?;
        synced.notes = tx.query_row(
            "SELECT COUNT(*) FROM notes WHERE vault = ?1",
            params![vault],
            |row| row.get::<_, i64>(0),
        )? as usize;
        tx.commit()?;
        Ok(synced)
    }

    /// The readable notes of the vault at `root` that hold any of `terms`,
    /// best first, at most `limit`: each one's path inside the vault, title
    /// and text.
    pub(crate) fn candidates(
        &self,
        root: &Path,
        terms: &[String],
        limit: usize,
    ) -> Result<Vec<(PathBuf, String, String)>, IndexError> {
        if terms.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let mut rows = self.db.prepare_cached(
            "SELECT n.path, n.title, n.body FROM notes_fts JOIN notes n ON n.id = notes_fts.rowid \
             WHERE notes_fts MATCH ?1 AND n.vault = ?2 AND n.readable = 1 \
             ORDER BY rank LIMIT ?3",
        )?;
        let found = rows.query_map(
            params![
                match_query(terms),
                key(root),
                i64::try_from(limit).unwrap_or(i64::MAX)
            ],
            |row| {
                Ok((
                    from_key(row.get(0)?),
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// Drops vaults that are not in `keep` and whose folder is gone.
    pub fn forget_vanished(&self, keep: &[PathBuf]) -> Result<usize, IndexError> {
        self.forget(keep, |vault| !vault.exists())
    }

    /// Drops every vault that is not in `keep`.
    pub fn forget_others(&self, keep: &[PathBuf]) -> Result<usize, IndexError> {
        self.forget(keep, |_| true)
    }

    fn forget(&self, keep: &[PathBuf], drop: impl Fn(&Path) -> bool) -> Result<usize, IndexError> {
        let keep: Vec<Vec<u8>> = keep.iter().map(|path| key(path)).collect();
        let vaults: Vec<Vec<u8>> = {
            let mut rows = self
                .db
                .prepare("SELECT vault FROM vaults UNION SELECT DISTINCT vault FROM notes")?;
            let found = rows.query_map([], |row| row.get(0))?;
            found.collect::<Result<_, _>>()?
        };
        let mut dropped = 0;
        for vault in vaults {
            if keep.contains(&vault) || !drop(&from_key(vault.clone())) {
                continue;
            }
            let tx = self.db.unchecked_transaction()?;
            tx.execute("DELETE FROM notes WHERE vault = ?1", params![vault])?;
            tx.execute("DELETE FROM vaults WHERE vault = ?1", params![vault])?;
            tx.commit()?;
            dropped += 1;
        }
        Ok(dropped)
    }

    /// Empties the index of the vault at `root`, so it is read afresh.
    pub fn clear(&self, root: &Path) -> Result<(), IndexError> {
        let vault = key(root);
        self.db
            .execute("DELETE FROM notes WHERE vault = ?1", params![vault])?;
        self.db
            .execute("DELETE FROM vaults WHERE vault = ?1", params![vault])?;
        Ok(())
    }

    /// What the index holds for the vault at `root`.
    pub fn status(&self, root: &Path) -> Result<VaultStatus, IndexError> {
        let vault = key(root);
        let notes: i64 = self.db.query_row(
            "SELECT COUNT(*) FROM notes WHERE vault = ?1",
            params![vault],
            |row| row.get(0),
        )?;
        let synced: Option<i64> = self
            .db
            .query_row(
                "SELECT synced FROM vaults WHERE vault = ?1",
                params![vault],
                |row| row.get(0),
            )
            .optional()?;
        Ok(VaultStatus {
            vault: root.to_path_buf(),
            notes: usize::try_from(notes).unwrap_or(0),
            synced: synced.map(|secs| {
                UNIX_EPOCH + std::time::Duration::from_secs(u64::try_from(secs).unwrap_or(0))
            }),
        })
    }
}

/// Builds the index of `vaults` at `path` from scratch: every note is read
/// again and vaults no longer connected are dropped. Returns what was done
/// for each vault that could be read.
pub fn reindex(path: &Path, vaults: &[super::Vault]) -> Result<Vec<(PathBuf, Synced)>, IndexError> {
    let index = NoteIndex::open(path)?;
    let keep: Vec<PathBuf> = vaults.iter().map(|vault| vault.path.clone()).collect();
    index.forget_others(&keep)?;
    let mut done = Vec::new();
    for vault in vaults {
        if fs::read_dir(&vault.path).is_err() {
            continue;
        }
        index.clear(&vault.path)?;
        let (files, _) = super::note_files(&vault.path);
        done.push((vault.path.clone(), index.sync(&vault.path, &files)?));
    }
    Ok(done)
}

/// What the index at `path` holds for each of `vaults`, without changing
/// it. `None` when there is no index yet.
pub fn status(path: &Path, vaults: &[super::Vault]) -> Option<Vec<VaultStatus>> {
    if !path.exists() {
        return None;
    }
    let index = NoteIndex::open(path).ok()?;
    vaults
        .iter()
        .map(|vault| index.status(&vault.path).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::{look_up_in, Vault};
    use super::*;

    fn note(root: &Path, name: &str, text: &str) {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn sync(index: &NoteIndex, root: &Path) -> Synced {
        let (files, _) = super::super::note_files(root);
        index.sync(root, &files).unwrap()
    }

    fn terms(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn only_changed_notes_are_read_again_and_removed_ones_dropped() {
        let home = tempfile::tempdir().unwrap();
        let vault = tempfile::tempdir().unwrap();
        let root = vault.path();
        note(root, "A.md", "apples and pears");
        note(root, "Sub/B.md", "bananas");
        note(root, ".obsidian/C.md", "apples hidden");
        note(root, "AlwaysBot/Memory.md", "- apples remembered");
        let index = NoteIndex::open(&home.path().join("index.db")).unwrap();

        let first = sync(&index, root);
        assert_eq!(
            first,
            Synced {
                read: 2,
                removed: 0,
                notes: 2
            }
        );
        assert_eq!(sync(&index, root).read, 0);

        note(root, "Sub/B.md", "bananas and apples, longer now");
        fs::remove_file(root.join("A.md")).unwrap();
        note(root, "D.md", "dates");
        let again = sync(&index, root);
        assert_eq!(
            again,
            Synced {
                read: 2,
                removed: 1,
                notes: 2
            }
        );

        let found = index.candidates(root, &terms(&["apple"]), 10).unwrap();
        let paths: Vec<_> = found.iter().map(|(p, _, _)| p.clone()).collect();
        assert_eq!(paths, [PathBuf::from("Sub/B.md")]);
        assert_eq!(index.status(root).unwrap().notes, 2);
        assert!(index.status(root).unwrap().synced.is_some());
    }

    #[test]
    fn a_note_that_is_not_text_is_kept_out_of_matches() {
        let home = tempfile::tempdir().unwrap();
        let vault = tempfile::tempdir().unwrap();
        fs::write(vault.path().join("zebra.md"), [0xff, 0xfe, 0x00]).unwrap();
        let index = NoteIndex::open(&home.path().join("index.db")).unwrap();
        sync(&index, vault.path());
        assert!(index
            .candidates(vault.path(), &terms(&["zebra"]), 10)
            .unwrap()
            .is_empty());
        // Unchanged, so not read again.
        assert_eq!(sync(&index, vault.path()).read, 0);
    }

    #[test]
    fn the_index_finds_what_reading_the_folders_finds() {
        let home = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        note(
            root,
            "Recipes/Sourdough.md",
            "---\ntags: [baking]\n---\n# Sourdough\n\nIntro.\n\n## Feeding\n\nFeed the starter every 12 hours.",
        );
        note(root, "Daily/2026-12-01.md", "Bought flour for the starter.");
        note(root, "Garden.md", "Tomatoes in May.");
        let vaults = [Vault {
            path: root.to_path_buf(),
            write: false,
        }];
        let index = home.path().join("index.db");
        let query = "how often do I feed my sourdough starter";
        let scanned = look_up_in(None, &vaults, query, 3, 200, 5);
        let indexed = look_up_in(Some(&index), &vaults, query, 3, 200, 5);
        assert_eq!(indexed, scanned);
        assert_eq!(indexed.excerpts[0].heading.as_deref(), Some("Feeding"));
        // And again, from the index alone.
        assert_eq!(look_up_in(Some(&index), &vaults, query, 3, 200, 5), scanned);
        assert!(index.exists());
        // No index file is ever written into the vault.
        assert!(!root.join("notes-index.db").exists());
    }

    #[test]
    fn an_index_that_cannot_be_opened_falls_back_to_reading_the_folders() {
        let dir = tempfile::tempdir().unwrap();
        note(dir.path(), "Passport.md", "Expires in March 2031.");
        let vaults = [Vault {
            path: dir.path().to_path_buf(),
            write: false,
        }];
        // A folder where the file should be.
        let blocked = tempfile::tempdir().unwrap();
        let found = look_up_in(Some(blocked.path()), &vaults, "passport", 3, 200, 0);
        assert_eq!(found.excerpts[0].title, "Passport");
    }

    #[test]
    fn reindex_drops_vaults_no_longer_connected_and_reports_status() {
        let home = tempfile::tempdir().unwrap();
        let one = tempfile::tempdir().unwrap();
        let two = tempfile::tempdir().unwrap();
        note(one.path(), "A.md", "apples");
        note(two.path(), "B.md", "bananas");
        let path = home.path().join("index.db");
        let both = [
            Vault {
                path: one.path().to_path_buf(),
                write: false,
            },
            Vault {
                path: two.path().to_path_buf(),
                write: false,
            },
        ];
        assert!(status(&path, &both).is_none());
        let done = reindex(&path, &both).unwrap();
        assert_eq!(done.len(), 2);
        assert_eq!(done[0].1.read, 1);
        let only = &both[..1];
        reindex(&path, only).unwrap();
        let index = NoteIndex::open(&path).unwrap();
        assert_eq!(index.status(two.path()).unwrap().notes, 0);
        let shown = status(&path, only).unwrap();
        assert_eq!(shown[0].notes, 1);
    }

    #[test]
    fn vaults_whose_folder_is_gone_leave_the_index() {
        let home = tempfile::tempdir().unwrap();
        let gone = tempfile::tempdir().unwrap();
        note(gone.path(), "A.md", "apples");
        let root = gone.path().to_path_buf();
        let index = NoteIndex::open(&home.path().join("index.db")).unwrap();
        sync(&index, &root);
        assert_eq!(index.forget_vanished(&[]).unwrap(), 0);
        drop(gone);
        assert_eq!(index.forget_vanished(&[]).unwrap(), 1);
        assert_eq!(index.status(&root).unwrap().notes, 0);
    }

    #[test]
    fn search_words_become_a_safe_prefix_query() {
        assert_eq!(
            match_query(&terms(&["feed", "star\"ter"])),
            "\"feed\"* OR \"starter\"*"
        );
    }
}
