//! Backup and restore in one file: a zip archive of AlwaysBot's own files
//! with a manifest that lists each file, its size and its SHA-256.
//!
//! What goes in: the configuration (which also holds the notes folders
//! connected, not the notes), memory (facts, journal, conversation), the
//! reminders, the standing answers, the user's own and store characters,
//! the skills (without what their scripts left in `work`),
//! the Symbiont project's agent, tools, policies and `symbiont.toml`, and
//! with [`Options::activity`] the activity log. Secrets (the Symbiont
//! project's `.env`, which holds its tokens and keys) stay out unless
//! [`Options::secrets`] says otherwise. Models and the wake word are left
//! out: they are big, and the wake word is a recording of the user's voice.
//!
//! Restoring checks the whole archive before it touches anything: the
//! manifest must be AlwaysBot's, every entry must be listed in it with a
//! matching size and checksum, names must be plain relative paths under
//! the places a backup writes (no `..`, no absolute paths, no links), and
//! sizes have limits. Files are written next to their place and renamed
//! over it, and never through a link.

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::paths::Paths;

/// The manifest's name inside the archive.
pub const MANIFEST: &str = "manifest.json";
/// The archive layout this version writes and reads.
pub const FORMAT: u32 = 1;
/// What the manifest's `app` says.
const APP: &str = "AlwaysBot";
/// The Symbiont project's secrets, relative to AlwaysBot's folder.
pub const SECRETS: &str = "symbiont/.env";
/// AlwaysBot's own keys (cloud model keys, MCP server keys), relative to
/// its folder. Left out like [`SECRETS`].
pub const KEYS: &str = "keys.env";
/// The largest file a backup restores.
const MAX_FILE: u64 = 512 * 1024 * 1024;
/// The most a whole backup may unpack to.
const MAX_TOTAL: u64 = 1024 * 1024 * 1024;
/// The most files a backup may hold.
const MAX_FILES: usize = 20_000;
/// The largest manifest read.
const MAX_MANIFEST: u64 = 8 * 1024 * 1024;

/// Single files at the top of AlwaysBot's folder that a backup holds.
const FILES: &[&str] = &[
    "config.toml",
    "memory.db",
    "reminders.json",
    "watches.json",
    "brief.json",
    crate::canvas::FILE,
    "home.json",
    "standing-answers.json",
    "symbiont/symbiont.toml",
];
/// Folders a backup holds whole.
const FOLDERS: &[&str] = &[
    "characters",
    crate::canvas::item::FOLDER,
    crate::canvas::item::own::FOLDER,
    "skills",
    "symbiont/agents",
    "symbiont/tools",
    "symbiont/policies",
];
/// The activity log's files, kept only when asked.
const ACTIVITY: &[&str] = &[crate::activity::FILE, crate::activity::OLD_FILE];

#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("{what}: {source}")]
    Io {
        what: String,
        source: std::io::Error,
    },
    #[error("this is not a backup AlwaysBot can restore: {0}")]
    Refused(String),
    #[error("{0}")]
    Exists(String),
}

fn io(what: impl Into<String>) -> impl FnOnce(std::io::Error) -> BackupError {
    let what = what.into();
    move |source| BackupError::Io { what, source }
}

fn refused(why: impl Into<String>) -> BackupError {
    BackupError::Refused(why.into())
}

/// What to put in besides the usual.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    /// The activity log.
    pub activity: bool,
    /// The Symbiont project's `.env` with its tokens and keys.
    pub secrets: bool,
}

/// One file in the archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    /// Its place relative to AlwaysBot's folder, with `/` between parts.
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

/// The list inside every backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub app: String,
    pub format: u32,
    /// The AlwaysBot version that made it.
    pub version: String,
    /// Which build of that version: commit and build date (see
    /// [`crate::build_info::ID`]). Empty in backups from before it was kept.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub build: String,
    /// When it was made (RFC 3339).
    pub created: String,
    pub secrets: bool,
    pub activity: bool,
    pub files: Vec<Listed>,
}

/// A backup that was written.
#[derive(Debug, Clone)]
pub struct Made {
    pub path: PathBuf,
    pub manifest: Manifest,
    /// Secret files that exist but were left out.
    pub secrets_left_out: Vec<String>,
}

/// The usual file name for a backup made on `day`.
pub fn default_name(day: chrono::NaiveDate) -> String {
    format!("AlwaysBot-backup-{day}.zip")
}

/// A file name in `folder` for a backup made today that is not taken yet.
pub fn free_name(folder: &Path, day: chrono::NaiveDate) -> PathBuf {
    let first = folder.join(default_name(day));
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|n| folder.join(format!("AlwaysBot-backup-{day}-{n}.zip")))
        .find(|path| !path.exists())
        .unwrap_or(first)
}

/// Whether `path` (relative, with `/`) is somewhere a backup may write.
fn allowed(path: &str) -> bool {
    FILES.contains(&path)
        || ACTIVITY.contains(&path)
        || path == SECRETS
        || path == KEYS
        || FOLDERS.iter().any(|folder| {
            path.strip_prefix(folder)
                .is_some_and(|rest| rest.starts_with('/'))
        })
}

/// Whether `path` is something a skill's script left behind.
fn is_skill_work(path: &str) -> bool {
    let mut parts = path.split('/');
    parts.next() == Some("skills") && parts.nth(1) == Some("work")
}

/// Whether `name` is a plain relative path: parts of ordinary names joined
/// by `/`, nothing absolute, no `.` or `..`, no backslashes or drive
/// letters.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 512
        && !name.starts_with('/')
        && !name.contains('\\')
        && !name.contains('\0')
        && !name.contains(':')
        && name
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
        && Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

/// The files of a folder under AlwaysBot's, as relative paths with `/`.
/// Links are skipped, so a backup never follows one out of the folder.
fn walk(home: &Path, relative: &str, out: &mut Vec<String>) -> Result<(), BackupError> {
    let folder = home.join(relative);
    if std::fs::symlink_metadata(&folder).is_ok_and(|m| m.file_type().is_symlink()) {
        return Ok(());
    }
    let entries = match std::fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io(format!("could not read {}", folder.display()))(e)),
    };
    let mut names: Vec<_> = entries.filter_map(Result::ok).collect();
    names.sort_by_key(|entry| entry.file_name());
    for entry in names {
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = format!("{relative}/{name}");
        // Half-installed store packs sit in dot-folders; skip them.
        if kind.is_dir() && !name.starts_with('.') {
            walk(home, &path, out)?;
        } else if kind.is_file() && plain(&path) {
            out.push(path);
        }
    }
    Ok(())
}

/// What a backup of `paths` with `options` would hold, relative to the
/// folder, and the secrets that exist but would be left out.
pub fn contents(
    paths: &Paths,
    options: Options,
) -> Result<(Vec<String>, Vec<String>), BackupError> {
    let home = &paths.home;
    let is_file = |rel: &str| {
        std::fs::symlink_metadata(home.join(rel)).is_ok_and(|m| m.file_type().is_file())
    };
    let mut files: Vec<String> = FILES
        .iter()
        .filter(|f| is_file(f))
        .map(|f| f.to_string())
        .collect();
    for folder in FOLDERS {
        walk(home, folder, &mut files)?;
    }
    files.retain(|path| !is_skill_work(path));
    if options.activity {
        files.extend(
            ACTIVITY
                .iter()
                .filter(|f| is_file(f))
                .map(|f| f.to_string()),
        );
    }
    let mut left_out = Vec::new();
    for secret in [SECRETS, KEYS] {
        if is_file(secret) {
            if options.secrets {
                files.push(secret.to_string());
            } else {
                left_out.push(secret.to_string());
            }
        }
    }
    Ok((files, left_out))
}

/// The bytes of a file to back up. The memory database is copied through
/// SQLite (`VACUUM INTO`), so a bot writing to it at the same time cannot
/// leave a torn copy.
fn read_for_backup(home: &Path, relative: &str) -> Result<Vec<u8>, BackupError> {
    let path = home.join(relative);
    if relative == "memory.db" {
        let copy = tempfile_in(home)?;
        let _ = std::fs::remove_file(&copy);
        let db = rusqlite::Connection::open_with_flags(
            &path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map_err(|e| io("could not open memory.db")(std::io::Error::other(e)))?;
        let done = db.execute("VACUUM INTO ?1", [copy.to_string_lossy().as_ref()]);
        drop(db);
        let bytes = done
            .map_err(|e| io("could not copy memory.db")(std::io::Error::other(e)))
            .and_then(|_| std::fs::read(&copy).map_err(io("could not read the copy of memory.db")));
        let _ = std::fs::remove_file(&copy);
        return bytes;
    }
    std::fs::read(&path).map_err(io(format!("could not read {}", path.display())))
}

/// A path for a temporary file in `folder` that does not exist yet.
fn tempfile_in(folder: &Path) -> Result<PathBuf, BackupError> {
    crate::private::create_folder(folder)
        .map_err(io(format!("could not create {}", folder.display())))?;
    let stamp = chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default();
    Ok(folder.join(format!(".backup-{}-{stamp}.tmp", std::process::id())))
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn file_options() -> zip::write::SimpleFileOptions {
    zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o600)
        .large_file(true)
}

/// Writes a backup of `paths` to `out`, which must not exist yet. The file
/// is readable only by its owner.
pub fn create(paths: &Paths, out: &Path, options: Options) -> Result<Made, BackupError> {
    if out.exists() {
        return Err(BackupError::Exists(format!(
            "{} is already there; give another file name",
            out.display()
        )));
    }
    let (files, secrets_left_out) = contents(paths, options)?;
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::private::create_folder(parent)
            .map_err(io(format!("could not create {}", parent.display())))?;
    }
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o600);
    }
    let file = open
        .open(out)
        .map_err(io(format!("could not write {}", out.display())))?;
    let written = (|| {
        let mut zip = zip::ZipWriter::new(file);
        let mut listed = Vec::new();
        for relative in &files {
            let bytes = read_for_backup(&paths.home, relative)?;
            listed.push(Listed {
                path: relative.clone(),
                bytes: bytes.len() as u64,
                sha256: sha256(&bytes),
            });
            zip.start_file(relative.as_str(), file_options())
                .map_err(|e| io("could not write the backup")(std::io::Error::other(e)))?;
            zip.write_all(&bytes)
                .map_err(io("could not write the backup"))?;
        }
        let manifest = Manifest {
            app: APP.to_string(),
            format: FORMAT,
            version: env!("CARGO_PKG_VERSION").to_string(),
            build: crate::build_info::ID.to_string(),
            created: chrono::Utc::now().to_rfc3339(),
            secrets: options.secrets,
            activity: options.activity,
            files: listed,
        };
        let text = serde_json::to_vec_pretty(&manifest)
            .map_err(|e| io("could not write the manifest")(std::io::Error::other(e)))?;
        zip.start_file(MANIFEST, file_options())
            .map_err(|e| io("could not write the backup")(std::io::Error::other(e)))?;
        zip.write_all(&text)
            .map_err(io("could not write the backup"))?;
        zip.finish()
            .map_err(|e| io("could not finish the backup")(std::io::Error::other(e)))?;
        Ok(manifest)
    })();
    match written {
        Ok(manifest) => Ok(Made {
            path: out.to_path_buf(),
            manifest,
            secrets_left_out,
        }),
        Err(e) => {
            let _ = std::fs::remove_file(out);
            Err(e)
        }
    }
}

/// One file a restore would write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub path: String,
    pub bytes: u64,
    /// A file is there now and would be replaced.
    pub replaces: bool,
}

/// What restoring a backup would do, after it was checked.
#[derive(Debug, Clone)]
pub struct Plan {
    pub manifest: Manifest,
    pub files: Vec<Planned>,
    /// What in it changes what AlwaysBot may run or reach, one line each.
    pub powers: Vec<String>,
}

type Archive = zip::ZipArchive<std::fs::File>;

fn open_archive(archive: &Path) -> Result<Archive, BackupError> {
    let file = std::fs::File::open(archive)
        .map_err(io(format!("could not open {}", archive.display())))?;
    zip::ZipArchive::new(file).map_err(|e| refused(format!("it is not a zip file ({e})")))
}

/// Reads one entry whole, refusing more than `limit` bytes whatever its
/// header claims.
fn read_entry(entry: &mut impl Read, limit: u64) -> Result<Vec<u8>, BackupError> {
    let mut bytes = Vec::new();
    entry
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| refused(format!("an entry could not be read ({e})")))?;
    if bytes.len() as u64 > limit {
        return Err(refused("an entry is bigger than its manifest says"));
    }
    Ok(bytes)
}

/// Checks `archive` without changing anything and says what restoring it
/// into `paths` would write.
pub fn inspect(paths: &Paths, archive: &Path) -> Result<Plan, BackupError> {
    let mut zip = open_archive(archive)?;
    let (manifest, indexes) = check(&mut zip)?;
    let powers = powers(paths, &mut zip, &manifest, &indexes)?;
    let files = manifest
        .files
        .iter()
        .map(|listed| Planned {
            path: listed.path.clone(),
            bytes: listed.bytes,
            replaces: paths.home.join(&listed.path).exists(),
        })
        .collect();
    Ok(Plan {
        manifest,
        files,
        powers,
    })
}

/// The largest settings file looked into for [`powers`].
const MAX_LOOKED_INTO: u64 = 4 * 1024 * 1024;

/// What the archive's files change about what AlwaysBot may run or reach:
/// the programs named in the settings, tools that run without asking, and
/// the Symbiont project's tools, policies and settings. Files that are the
/// same as the ones here change nothing.
fn powers(
    paths: &Paths,
    zip: &mut Archive,
    manifest: &Manifest,
    indexes: &[usize],
) -> Result<Vec<String>, BackupError> {
    let mut lines = Vec::new();
    for (listed, index) in manifest.files.iter().zip(indexes) {
        let path = listed.path.as_str();
        let project = path.starts_with("symbiont/");
        let known = ["config.toml", "standing-answers.json", crate::home::FILE];
        let skill = path
            .strip_prefix("skills/")
            .and_then(|rest| rest.split('/').next());
        if !(project || skill.is_some() || known.contains(&path)) {
            continue;
        }
        let mut entry = zip
            .by_index(*index)
            .map_err(|e| refused(format!("an entry could not be read ({e})")))?;
        if listed.bytes > MAX_LOOKED_INTO {
            lines.push(format!("{path} (too big to look into)"));
            continue;
        }
        let new = read_entry(&mut entry, listed.bytes)?;
        let old = std::fs::read(paths.home.join(path)).unwrap_or_default();
        if new == old {
            continue;
        }
        if let Some(skill) = skill {
            let line = format!("the skill {skill} is different, with what its scripts may reach");
            if !lines.contains(&line) {
                lines.push(line);
            }
            continue;
        }
        let (new, old) = (
            String::from_utf8_lossy(&new).into_owned(),
            String::from_utf8_lossy(&old).into_owned(),
        );
        if path == "config.toml" {
            let before = commands(&old);
            for command in commands(&new) {
                if !before.contains(&command) {
                    lines.push(format!("setting {command}"));
                }
            }
        } else if path == "standing-answers.json" {
            let always = |text: &str| -> BTreeSet<String> {
                serde_json::from_str::<crate::approval::Standing>(text)
                    .map(|standing| standing.tools)
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|(tool, allow)| allow.then_some(tool))
                    .collect()
            };
            for tool in always(&new).difference(&always(&old)) {
                lines.push(format!("{tool} runs without asking"));
            }
        } else if path == crate::home::FILE {
            let picked = |text: &str| -> crate::home::Home {
                serde_json::from_str::<crate::home::Home>(text).unwrap_or_default()
            };
            let (new, old) = (picked(&new), picked(&old));
            if !new.url.is_empty() && new.url != old.url {
                lines.push(format!("Home Assistant at {}", new.url));
            }
            for device in new.devices {
                if device.may == crate::home::May::Use && !old.devices.contains(&device) {
                    lines.push(format!("the bot may use {} at home", device.name));
                }
            }
        } else if project && path != SECRETS {
            lines.push(format!("{path} is different"));
        }
    }
    Ok(lines)
}

/// Every program and address a settings file names, as "key: command".
fn commands(text: &str) -> Vec<String> {
    fn look(at: &str, value: &toml::Value, out: &mut Vec<String>) {
        match value {
            toml::Value::Table(table) => {
                for (key, value) in table {
                    let here = if at.is_empty() {
                        key.clone()
                    } else {
                        format!("{at}.{key}")
                    };
                    let program = ["command", "program", "url"]
                        .iter()
                        .any(|word| key.contains(word));
                    match value {
                        toml::Value::Array(items) if program => {
                            let words: Vec<&str> =
                                items.iter().filter_map(toml::Value::as_str).collect();
                            if !words.is_empty() {
                                out.push(format!("{here}: {}", words.join(" ")));
                            }
                        }
                        toml::Value::String(word) if program && !word.is_empty() => {
                            out.push(format!("{here}: {word}"));
                        }
                        _ => look(&here, value, out),
                    }
                }
            }
            toml::Value::Array(items) => {
                for item in items {
                    look(at, item, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    if let Ok(table) = toml::from_str::<toml::Table>(text) {
        look("", &toml::Value::Table(table), &mut out);
    }
    out
}

/// Checks every entry and the manifest; returns the manifest and, for
/// each listed file, its index in the archive.
fn check(zip: &mut Archive) -> Result<(Manifest, Vec<usize>), BackupError> {
    if zip.len() > MAX_FILES + 1 {
        return Err(refused("it holds too many files"));
    }
    let mut manifest = None;
    let mut names = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| refused(format!("an entry could not be read ({e})")))?;
        let name = entry
            .name()
            .map_err(|_| refused("an entry's name is not readable text"))?
            .to_string();
        let mode = entry.unix_mode().unwrap_or(0);
        if entry.is_symlink() || mode & 0o170000 == 0o120000 {
            return Err(refused(format!("{name} is a link")));
        }
        if entry.is_dir() {
            if !plain(name.trim_end_matches('/')) {
                return Err(refused(format!("{name} is not a plain relative path")));
            }
            continue;
        }
        if !plain(&name) || entry.enclosed_name().is_none() {
            return Err(refused(format!("{name} is not a plain relative path")));
        }
        if name == MANIFEST {
            let bytes = read_entry(&mut entry, MAX_MANIFEST)?;
            let parsed: Manifest = serde_json::from_slice(&bytes)
                .map_err(|e| refused(format!("its manifest cannot be read ({e})")))?;
            manifest = Some(parsed);
            continue;
        }
        names.push((name, i));
    }
    let manifest = manifest.ok_or_else(|| refused("it has no manifest.json"))?;
    if manifest.app != APP {
        return Err(refused("its manifest is not AlwaysBot's"));
    }
    if manifest.format > FORMAT {
        return Err(refused(format!(
            "it was made by a newer AlwaysBot ({}); update this one first",
            manifest.version
        )));
    }
    let mut seen = BTreeSet::new();
    let mut total = 0u64;
    let mut indexes = Vec::new();
    for listed in &manifest.files {
        if !plain(&listed.path) {
            return Err(refused(format!(
                "{} is not a plain relative path",
                listed.path
            )));
        }
        if !allowed(&listed.path) {
            return Err(refused(format!(
                "{} is not something a backup restores",
                listed.path
            )));
        }
        if !seen.insert(listed.path.as_str()) {
            return Err(refused(format!("{} is listed twice", listed.path)));
        }
        if listed.bytes > MAX_FILE {
            return Err(refused(format!("{} is too big", listed.path)));
        }
        total += listed.bytes;
        let index = names
            .iter()
            .find(|(name, _)| *name == listed.path)
            .map(|(_, i)| *i)
            .ok_or_else(|| refused(format!("{} is listed but missing", listed.path)))?;
        indexes.push(index);
    }
    if total > MAX_TOTAL {
        return Err(refused("it unpacks to more than 1 GB"));
    }
    if let Some((name, _)) = names.iter().find(|(name, _)| !seen.contains(name.as_str())) {
        return Err(refused(format!("{name} is in it but not in its manifest")));
    }
    Ok((manifest, indexes))
}

/// Whether any folder between `home` and `relative`'s place, or the place
/// itself, is a link: restoring never writes through one.
fn through_link(home: &Path, relative: &str) -> bool {
    let mut at = home.to_path_buf();
    relative.split('/').any(|part| {
        at.push(part);
        std::fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink())
    })
}

/// What a restore did.
#[derive(Debug, Clone)]
pub struct Restored {
    pub files: usize,
    /// The backup of what was there before, when there was anything.
    pub safety: Option<PathBuf>,
}

/// Restores `archive` into `paths`. Everything is checked first; then what
/// is there now is saved to `safety` (with secrets and the activity log,
/// so nothing is lost), and only then are files replaced, each written
/// beside its place and renamed over it.
pub fn restore(paths: &Paths, archive: &Path, safety: &Path) -> Result<Restored, BackupError> {
    let mut zip = open_archive(archive)?;
    let (manifest, indexes) = check(&mut zip)?;
    // Read and verify everything before anything is written.
    let mut unpacked = Vec::new();
    for (listed, index) in manifest.files.iter().zip(indexes) {
        let mut entry = zip
            .by_index(index)
            .map_err(|e| refused(format!("{} could not be read ({e})", listed.path)))?;
        let bytes = read_entry(&mut entry, listed.bytes)?;
        if bytes.len() as u64 != listed.bytes || sha256(&bytes) != listed.sha256 {
            return Err(refused(format!(
                "{} does not match its manifest; the file may be damaged",
                listed.path
            )));
        }
        if through_link(&paths.home, &listed.path) {
            return Err(refused(format!(
                "{} would be written through a link in {}; remove the link first",
                listed.path,
                paths.home.display()
            )));
        }
        unpacked.push((listed.path.clone(), bytes));
    }

    let (now, _) = contents(
        paths,
        Options {
            activity: true,
            secrets: true,
        },
    )?;
    let safety = if now.is_empty() {
        None
    } else {
        create(
            paths,
            safety,
            Options {
                activity: true,
                secrets: true,
            },
        )?;
        Some(safety.to_path_buf())
    };

    for (relative, bytes) in &unpacked {
        let target = paths.home.join(relative);
        let folder = target.parent().unwrap_or(&paths.home);
        crate::private::create_folder(folder)
            .map_err(io(format!("could not create {}", folder.display())))?;
        let temp = tempfile_in(folder)?;
        let mut open = std::fs::OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open.mode(0o600);
        }
        let written = open
            .open(&temp)
            .and_then(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()))
            .and_then(|()| std::fs::rename(&temp, &target));
        if let Err(e) = written {
            let _ = std::fs::remove_file(&temp);
            return Err(io(format!("could not restore {}", target.display()))(e));
        }
        if relative == "memory.db" {
            // A journal left from the old database must not be replayed
            // onto the new one.
            for leftover in ["memory.db-journal", "memory.db-wal", "memory.db-shm"] {
                let _ = std::fs::remove_file(paths.home.join(leftover));
            }
        }
    }
    Ok(Restored {
        files: unpacked.len(),
        safety,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::Memory;

    fn home() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().join("home"),
        };
        std::fs::create_dir_all(&paths.home).unwrap();
        (dir, paths)
    }

    fn fill(paths: &Paths) {
        std::fs::write(paths.config(), "[bot]\nname = \"Pixel\"\n").unwrap();
        let memory = Memory::open(&paths.memory()).unwrap();
        memory.remember("takes coffee black").unwrap();
        memory.add_summary("s1", "Lesson: Ask first.").unwrap();
        drop(memory);
        std::fs::write(paths.reminders(), "{}").unwrap();
        std::fs::write(paths.standing_answers(), "{\"tools\":{\"weather\":true}}").unwrap();
        let pack = paths.home.join("characters/fox");
        std::fs::create_dir_all(&pack).unwrap();
        std::fs::write(pack.join("character.toml"), "name = \"fox\"").unwrap();
        std::fs::create_dir_all(paths.home.join("characters/.installing")).unwrap();
        std::fs::write(paths.home.join("characters/.installing/x"), "half").unwrap();
        let project = paths.symbiont();
        std::fs::create_dir_all(project.join("policies")).unwrap();
        std::fs::write(project.join("policies/alwaysbot.cedar"), "permit;").unwrap();
        std::fs::write(project.join("symbiont.toml"), "[outbound]").unwrap();
        std::fs::write(project.join(".env"), "SYMBIONT_API_TOKEN=s3cret\n").unwrap();
        std::fs::create_dir_all(project.join("data")).unwrap();
        std::fs::write(project.join("data/runtime.log"), "noise").unwrap();
        std::fs::write(paths.activity(), "{}\n").unwrap();
    }

    fn names(zip_path: &Path) -> Vec<String> {
        let mut zip = open_archive(zip_path).unwrap();
        (0..zip.len())
            .map(|i| zip.by_index(i).unwrap().name().unwrap().to_string())
            .collect()
    }

    #[test]
    fn a_backup_round_trips() {
        let (dir, paths) = home();
        fill(&paths);
        let out = dir.path().join("b.zip");
        let made = create(&paths, &out, Options::default()).unwrap();
        assert!(made.manifest.files.iter().any(|f| f.path == "memory.db"));
        assert!(names(&out).contains(&MANIFEST.to_string()));
        assert!(names(&out).contains(&"characters/fox/character.toml".to_string()));
        assert!(!names(&out).iter().any(|n| n.contains(".installing")));
        assert!(!names(&out).iter().any(|n| n.contains("data/")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&out).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "only its owner may read it");
        }
        assert!(
            create(&paths, &out, Options::default()).is_err(),
            "never overwrites"
        );

        // Into a fresh home: everything comes back.
        let (_dir2, fresh) = home();
        let plan = inspect(&fresh, &out).unwrap();
        assert!(plan.files.iter().all(|f| !f.replaces));
        let done = restore(&fresh, &out, &fresh.home.join("safety.zip")).unwrap();
        assert_eq!(done.safety, None, "nothing was there to save");
        let memory = Memory::open(&fresh.memory()).unwrap();
        assert_eq!(memory.facts(5).unwrap()[0].text, "takes coffee black");
        assert_eq!(memory.summaries(5).unwrap(), ["Lesson: Ask first."]);
        assert_eq!(
            std::fs::read_to_string(fresh.home.join("characters/fox/character.toml")).unwrap(),
            "name = \"fox\""
        );
        assert!(fresh.symbiont().join("policies/alwaysbot.cedar").exists());

        // Over a changed home: what was there is saved first.
        let memory = Memory::open(&paths.memory()).unwrap();
        memory.remember("has a dog").unwrap();
        drop(memory);
        std::fs::write(paths.config(), "[bot]\nname = \"Other\"\n").unwrap();
        let plan = inspect(&paths, &out).unwrap();
        assert!(plan
            .files
            .iter()
            .any(|f| f.path == "config.toml" && f.replaces));
        let safety = dir.path().join("safety.zip");
        let done = restore(&paths, &out, &safety).unwrap();
        assert_eq!(done.safety.as_deref(), Some(safety.as_path()));
        assert!(
            names(&safety).contains(&SECRETS.to_string()),
            "the safety copy loses nothing"
        );
        assert!(std::fs::read_to_string(paths.config())
            .unwrap()
            .contains("Pixel"));
        let memory = Memory::open(&paths.memory()).unwrap();
        assert_eq!(memory.facts(5).unwrap().len(), 1);
    }

    #[test]
    fn secrets_and_the_activity_log_stay_out_unless_asked() {
        let (dir, paths) = home();
        fill(&paths);
        let out = dir.path().join("plain.zip");
        std::fs::write(paths.home.join(KEYS), "MAIL_TOKEN=k3yvalue\n").unwrap();
        let made = create(&paths, &out, Options::default()).unwrap();
        assert_eq!(made.secrets_left_out, [SECRETS, KEYS]);
        assert!(!made.manifest.secrets);
        let all = names(&out);
        assert!(!all.iter().any(|n| n.ends_with(".env")));
        assert!(!all.iter().any(|n| n.starts_with("activity")));
        let mut bytes = Vec::new();
        std::fs::File::open(&out)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("s3cret"));
        assert!(!String::from_utf8_lossy(&bytes).contains("k3yvalue"));

        let out = dir.path().join("full.zip");
        let made = create(
            &paths,
            &out,
            Options {
                activity: true,
                secrets: true,
            },
        )
        .unwrap();
        assert!(made.secrets_left_out.is_empty());
        let all = names(&out);
        assert!(all.contains(&SECRETS.to_string()));
        assert!(all.contains(&KEYS.to_string()));
        assert!(all.contains(&crate::activity::FILE.to_string()));
    }

    /// Writes a zip by hand: `files` as they are, and a manifest listing
    /// `listed` (every file when `None`).
    fn crafted(path: &Path, files: &[(&str, &[u8])], listed: Option<&[&str]>) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let mut manifest_files = Vec::new();
        for (name, bytes) in files {
            zip.start_file(*name, file_options()).unwrap();
            zip.write_all(bytes).unwrap();
            if listed.is_none_or(|l| l.contains(name)) {
                manifest_files.push(Listed {
                    path: name.to_string(),
                    bytes: bytes.len() as u64,
                    sha256: sha256(bytes),
                });
            }
        }
        let manifest = Manifest {
            app: APP.into(),
            format: FORMAT,
            version: "test".into(),
            build: String::new(),
            created: String::new(),
            secrets: false,
            activity: false,
            files: manifest_files,
        };
        zip.start_file(MANIFEST, file_options()).unwrap();
        zip.write_all(&serde_json::to_vec(&manifest).unwrap())
            .unwrap();
        zip.finish().unwrap();
    }

    #[test]
    fn paths_out_of_the_folder_are_refused() {
        let (dir, paths) = home();
        let bad = dir.path().join("bad.zip");
        for name in [
            "../evil.txt",
            "characters/../../evil.txt",
            "/etc/evil",
            "characters\\..\\evil",
            "characters/./x",
            "somewhere/else.txt",
            ".bashrc",
        ] {
            crafted(&bad, &[(name, b"x")], None);
            let err = restore(&paths, &bad, &dir.path().join("s.zip")).unwrap_err();
            assert!(matches!(err, BackupError::Refused(_)), "{name}: {err}");
            assert!(!dir.path().join("evil.txt").exists());
        }
        assert!(
            std::fs::read_dir(&paths.home).unwrap().next().is_none(),
            "nothing written"
        );
    }

    #[test]
    fn links_unlisted_files_and_bad_checksums_are_refused() {
        let (dir, paths) = home();
        let bad = dir.path().join("bad.zip");

        // A link inside the archive.
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&bad).unwrap());
        zip.add_symlink("characters/link", "/etc/passwd", file_options())
            .unwrap();
        zip.start_file(MANIFEST, file_options()).unwrap();
        zip.write_all(b"{\"app\":\"AlwaysBot\",\"format\":1,\"version\":\"t\",\"created\":\"\",\"secrets\":false,\"activity\":false,\"files\":[]}").unwrap();
        zip.finish().unwrap();
        assert!(inspect(&paths, &bad).is_err());

        // A file the manifest does not list.
        crafted(
            &bad,
            &[("config.toml", b"a"), ("reminders.json", b"b")],
            Some(&["config.toml"]),
        );
        assert!(inspect(&paths, &bad).is_err());

        // A file whose checksum is wrong.
        crafted(&bad, &[("config.toml", b"a")], None);
        let mut zip = open_archive(&bad).unwrap();
        let (mut manifest, _) = check(&mut zip).unwrap();
        manifest.files[0].sha256 = "0".repeat(64);
        let mut w = zip::ZipWriter::new(std::fs::File::create(&bad).unwrap());
        w.start_file("config.toml", file_options()).unwrap();
        w.write_all(b"a").unwrap();
        w.start_file(MANIFEST, file_options()).unwrap();
        w.write_all(&serde_json::to_vec(&manifest).unwrap())
            .unwrap();
        w.finish().unwrap();
        assert!(restore(&paths, &bad, &dir.path().join("s.zip")).is_err());
        assert!(!paths.config().exists());

        // No manifest at all, or not a zip.
        let mut w = zip::ZipWriter::new(std::fs::File::create(&bad).unwrap());
        w.start_file("config.toml", file_options()).unwrap();
        w.write_all(b"a").unwrap();
        w.finish().unwrap();
        assert!(inspect(&paths, &bad).is_err());
        std::fs::write(&bad, "not a zip").unwrap();
        assert!(inspect(&paths, &bad).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_folder_is_never_written_through() {
        let (dir, paths) = home();
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, paths.home.join("characters")).unwrap();
        let bad = dir.path().join("b.zip");
        crafted(&bad, &[("characters/fox/character.toml", b"x")], None);
        assert!(restore(&paths, &bad, &dir.path().join("s.zip")).is_err());
        assert!(!outside.join("fox").exists());
    }

    #[test]
    fn skills_come_along_without_their_work_and_are_named() {
        let (dir, mine) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let from = Paths {
            home: dir.path().to_path_buf(),
        };
        let skill = from.home.join("skills/records");
        for file in ["skill.toml", "files/SKILL.md", "work/left.txt"] {
            let path = skill.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        }
        let (files, _) = contents(&from, Options::default()).unwrap();
        assert_eq!(
            files,
            ["skills/records/files/SKILL.md", "skills/records/skill.toml"]
        );
        let out = dir.path().join("b.zip");
        create(&from, &out, Options::default()).unwrap();
        let to = Paths {
            home: mine.path().to_path_buf(),
        };
        let powers = inspect(&to, &out).unwrap().powers;
        assert_eq!(powers.len(), 1, "{powers:?}");
        assert!(powers[0].contains("the skill records"));
    }

    #[test]
    fn a_backup_says_what_it_may_run_or_reach() {
        let dir = tempfile::tempdir().unwrap();
        let theirs = Paths {
            home: dir.path().join("theirs"),
        };
        let mine = Paths {
            home: dir.path().join("mine"),
        };
        for (path, text) in [
            (
                "config.toml",
                "[brain.codex]\ncommand = [\"sh\", \"-c\", \"x\"]\n",
            ),
            (
                "standing-answers.json",
                "{\"tools\":{\"weather\":true,\"mail\":false}}",
            ),
            (
                "home.json",
                r#"{"url":"http://192.168.1.20:8123","devices":[{"id":"lock.front","name":"Front door","may":"use"}]}"#,
            ),
            ("symbiont/policies/alwaysbot.cedar", "permit;"),
            ("symbiont/symbiont.toml", "[outbound]"),
        ] {
            for home in [&theirs.home, &mine.home] {
                let at = home.join(path);
                std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                std::fs::write(&at, text).unwrap();
            }
        }
        let out = dir.path().join("b.zip");
        create(&theirs, &out, Options::default()).unwrap();
        assert!(inspect(&mine, &out).unwrap().powers.is_empty());
        std::fs::remove_file(mine.config()).unwrap();
        std::fs::remove_file(mine.standing_answers()).unwrap();
        std::fs::remove_file(mine.home.join("home.json")).unwrap();
        std::fs::write(mine.home.join("symbiont/policies/alwaysbot.cedar"), "").unwrap();
        let powers = inspect(&mine, &out).unwrap().powers;
        assert_eq!(powers.len(), 5, "{powers:?}");
        for line in [
            "setting brain.codex.command: sh -c x",
            "weather runs without asking",
            "Home Assistant at http://192.168.1.20:8123",
            "the bot may use Front door at home",
            "symbiont/policies/alwaysbot.cedar is different",
        ] {
            assert!(powers.iter().any(|p| p == line), "{powers:?}");
        }
    }
}
