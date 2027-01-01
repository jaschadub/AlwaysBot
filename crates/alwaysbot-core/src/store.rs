//! The character store: community character packs kept in their own
//! repository, listed in an index, and added to AlwaysBot only when the
//! user asks.
//!
//! The index lists every pack with each file's size and SHA-256. Adding a
//! pack downloads exactly those files, refuses any that do not match, runs
//! the same checks a pack in the user's own folder gets, and only then
//! writes it to the user's `characters/` folder. Nothing here runs in the
//! background: browsing, adding and updating are things the user does.
//!
//! Downloading is left to the caller, so this module never touches the
//! network and can be tested without it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::character::{self, Pack, Problems, MANIFEST, MAX_FILE_BYTES, MAX_PACK_BYTES};
use crate::paths::Paths;

/// Where people see the store and send in packs.
pub const STORE_PAGE: &str = "https://github.com/jaschadub/alwaysbot-characters";
/// Where the index and the packs' files are downloaded from. Always this
/// repository, always over HTTPS.
pub const STORE_BASE: &str =
    "https://raw.githubusercontent.com/jaschadub/alwaysbot-characters/main/";
/// The index's file name, at the top of the store.
pub const INDEX: &str = "index.json";
/// What the store knows about its packs beyond the index: the day each
/// joined, and whatever comes later. Kept out of `index.json` because
/// AlwaysBot 0.4.0-beta.2 and older refuse an index with a field they do
/// not know; an AlwaysBot without this file simply goes without.
pub const EXTRAS: &str = "extras.json";
/// The folder in the store that holds one folder per pack.
pub const PACKS: &str = "packs";
/// The version of the index format this program reads.
pub const INDEX_FORMAT: u32 = 1;
/// The index is refused when larger than this.
pub const MAX_INDEX_BYTES: u64 = 2 * 1024 * 1024;
/// A pack's optional picture for the store's list.
pub const PREVIEW: &str = "preview.png";
/// Licenses a pack in the store may use: open ones that let anyone share
/// and change the art.
pub const LICENSES: &[&str] = &["CC0-1.0", "CC-BY-4.0", "CC-BY-SA-4.0", "Apache-2.0", "MIT"];

const MAX_ENTRIES: usize = 2000;
const MAX_FILES: usize = 64;
/// Which packs came from the store, and which revision, kept in the user's
/// `characters/` folder. A file, so it is never taken for a pack.
const RECORD: &str = ".store.json";

/// The store's list of packs. Fields this AlwaysBot does not know are
/// skipped rather than refused, and a pack this AlwaysBot cannot read is
/// left out of the list rather than taking the whole store down with it.
/// The store itself still publishes only the fields every released
/// AlwaysBot knows (see `EXTRAS`); a change older copies must not misread
/// raises `format` instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    pub format: u32,
    pub packs: Vec<Entry>,
    /// Why packs were left out when the index was read. Never published.
    #[serde(skip)]
    pub skipped: Vec<String>,
}

/// The contents of `extras.json`: more about each pack, by id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Extras {
    pub format: u32,
    #[serde(default)]
    pub packs: BTreeMap<String, EntryExtras>,
}

/// More about one pack. Every field is optional, and fields this AlwaysBot
/// does not know are skipped.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryExtras {
    /// The day the pack joined the store (YYYY-MM-DD).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<String>,
    /// Votes for the pack (see [`Entry::popularity`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub popularity: u64,
    /// A hand-picked rank (see [`Entry::featured`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub featured: Option<u32>,
    /// Pack files that AlwaysBots from before them would refuse to find in
    /// `index.json` (see [`Entry::more_files`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileRef>,
    /// `media.toml` and the pictures only it shows, apart from `files`:
    /// an AlwaysBot that knows props but not this file would take such a
    /// picture from there and refuse the pack over it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media_files: Vec<FileRef>,
    /// The same for `habits.toml` and the pictures only it shows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub habit_files: Vec<FileRef>,
}

/// One pack in the store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub author: String,
    pub license: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Changes whenever any of the pack's files change.
    pub revision: String,
    /// The files AlwaysBot downloads: the manifest and its pictures.
    pub files: Vec<FileRef>,
    /// A picture of the pack for the store's list; never installed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<FileRef>,
    /// The day the pack joined the store (YYYY-MM-DD), from the store
    /// repository's history; the store's list sorts "newest" by it. Read
    /// from `extras.json` (or from an index that still carries it), never
    /// written into `index.json`, where older AlwaysBots would refuse it.
    #[serde(default, skip_serializing)]
    pub added: Option<String>,
    /// How many people voted for the pack (thumbs-up reactions on its vote
    /// issue in the store repository), counted by the store's own workflow
    /// from what GitHub already shows. AlwaysBot only reads the number; it
    /// never counts or reports anything itself. Like `added`, it travels
    /// in `extras.json`, never in `index.json`.
    #[serde(default, skip_serializing)]
    pub popularity: u64,
    /// A rank the store's maintainers picked by hand (1 comes first);
    /// featured packs lead the "popular" order. In `extras.json` only.
    #[serde(default, skip_serializing)]
    pub featured: Option<u32>,
    /// Pack files newer than the index format, such as the character's
    /// own lines (`lines.toml`). An AlwaysBot from before them refuses an
    /// index that lists a file it does not know, so they travel in
    /// `extras.json` (signed like the index) and join `files` when this
    /// AlwaysBot reads it. Never written into `index.json`.
    #[serde(default, skip_serializing)]
    pub more_files: Vec<FileRef>,
    /// The same for `media.toml` (see [`EntryExtras::media_files`]).
    #[serde(default, skip_serializing)]
    pub media_files: Vec<FileRef>,
    /// The same for `habits.toml` (see [`EntryExtras::habit_files`]).
    #[serde(default, skip_serializing)]
    pub habit_files: Vec<FileRef>,
}

fn is_zero(number: &u64) -> bool {
    *number == 0
}

/// The orders the store's list can be shown in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// The day each joined the store, newest first; packs without a day
    /// go last.
    Newest,
    /// By name, A to Z.
    Name,
    /// Featured packs first by their rank, then the most votes.
    Popular,
}

impl Order {
    /// Reads an order's name: `newest`, `name` or `popular`.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "newest" => Some(Self::Newest),
            "name" => Some(Self::Name),
            "popular" => Some(Self::Popular),
            _ => None,
        }
    }
}

/// Sorts the store's packs. Ties fall back to the name, then the id, so
/// the order never jumps around.
pub fn sort(entries: &mut [Entry], order: Order) {
    let by_name = |a: &Entry, b: &Entry| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    };
    match order {
        Order::Name => entries.sort_by(by_name),
        Order::Newest => entries.sort_by(|a, b| {
            b.added
                .as_deref()
                .unwrap_or("")
                .cmp(a.added.as_deref().unwrap_or(""))
                .then_with(|| by_name(a, b))
        }),
        Order::Popular => entries.sort_by(|a, b| {
            // Some(rank) before None, then the lower rank.
            let featured = |entry: &Entry| entry.featured.map_or((1, 0), |rank| (0, rank));
            featured(a)
                .cmp(&featured(b))
                .then_with(|| b.popularity.cmp(&a.popularity))
                .then_with(|| by_name(a, b))
        }),
    }
}

/// Whether `text` is a plain YYYY-MM-DD day.
pub fn day_ok(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(i, b)| match i {
            4 | 7 => *b == b'-',
            _ => b.is_ascii_digit(),
        })
}

/// A file in a pack, with its size and SHA-256 (lowercase hex).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileRef {
    pub name: String,
    pub bytes: u64,
    pub sha256: String,
}

/// Why the store could not do something, said for the user.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("{0}")]
    Refused(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

fn refused<T>(message: impl Into<String>) -> Result<T, StoreError> {
    Err(StoreError::Refused(message.into()))
}

/// SHA-256 of `bytes`, as lowercase hex.
pub fn sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

fn sha_ok(text: &str) -> bool {
    text.len() == 64
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// Pack files newer than the index format, which travel in `extras.json`
/// so released AlwaysBots still read `index.json`.
fn later_file(name: &str) -> bool {
    name == crate::lines::LINES || name == crate::sheet_style::SHEET || name == crate::props::PROPS
}

fn file_name_ok(name: &str) -> bool {
    name == MANIFEST
        || name == crate::moves::MOVES
        || name == crate::states::STATES
        || name == crate::lines::LINES
        || name == crate::sheet_style::SHEET
        || name == crate::props::PROPS
        || name == crate::media_looks::MEDIA
        || name == crate::habits::HABITS
        || character::picture_name_ok(name)
}

impl Index {
    /// Reads and checks an index downloaded from the store. Anything odd
    /// refuses the whole index: it is built by the store's own checks, so
    /// a strange one means something is wrong.
    pub fn parse(bytes: &[u8]) -> Result<Self, Problems> {
        if bytes.len() as u64 > MAX_INDEX_BYTES {
            return Err(Problems(vec![format!(
                "the store's index is larger than {} KB",
                MAX_INDEX_BYTES / 1024
            )]));
        }
        // Read the format first, so a newer index says so plainly.
        #[derive(Deserialize)]
        struct Head {
            format: u32,
        }
        let head: Head = serde_json::from_slice(bytes)
            .map_err(|error| Problems(vec![format!("the store's index is unreadable: {error}")]))?;
        if head.format != INDEX_FORMAT {
            return Err(Problems(vec![format!(
                "the store's index is format {}; this AlwaysBot reads format {INDEX_FORMAT}. Update AlwaysBot to use the store.",
                head.format
            )]));
        }
        // Each pack on its own, so one this AlwaysBot cannot read is left
        // out instead of making the whole store unreadable.
        #[derive(Deserialize)]
        struct Raw {
            packs: Vec<serde_json::Value>,
        }
        let raw: Raw = serde_json::from_slice(bytes)
            .map_err(|error| Problems(vec![format!("the store's index is unreadable: {error}")]))?;
        if raw.packs.len() > MAX_ENTRIES {
            return Err(Problems(vec![format!(
                "the store lists more than {MAX_ENTRIES} packs"
            )]));
        }
        let mut index = Index {
            format: head.format,
            packs: Vec::new(),
            skipped: Vec::new(),
        };
        let mut ids = BTreeSet::new();
        for (at, value) in raw.packs.into_iter().enumerate() {
            let mut entry: Entry = match serde_json::from_value(value) {
                Ok(entry) => entry,
                Err(error) => {
                    index.skipped.push(format!(
                        "pack {} in the list is unreadable: {error}",
                        at + 1
                    ));
                    continue;
                }
            };
            // A day that is not a plain date is dropped, not the pack.
            entry.added = entry.added.filter(|day| day_ok(day));
            if let Err(Problems(found)) = entry.check() {
                index.skipped.extend(found);
                continue;
            }
            if !ids.insert(entry.id.clone()) {
                index
                    .skipped
                    .push(format!("the store lists \"{}\" twice", entry.id));
                continue;
            }
            index.packs.push(entry);
        }
        Ok(index)
    }

    /// Takes what `extras.json` says about the packs. A file that is
    /// unreadable, or a value that is not right, is left out: these are
    /// niceties, never a reason to fail.
    pub fn apply_extras(&mut self, bytes: &[u8]) {
        if bytes.len() as u64 > MAX_INDEX_BYTES {
            return;
        }
        let Ok(extras) = serde_json::from_slice::<Extras>(bytes) else {
            return;
        };
        if extras.format != INDEX_FORMAT {
            return;
        }
        for entry in &mut self.packs {
            if let Some(more) = extras.packs.get(&entry.id) {
                if let Some(day) = more.added.as_deref().filter(|day| day_ok(day)) {
                    entry.added = Some(day.to_owned());
                }
                entry.popularity = more.popularity;
                // A rank of 0 is not a rank.
                entry.featured = more.featured.filter(|rank| *rank > 0);
                // Only files this AlwaysBot expects there, checked like the
                // index's own; anything else is left out.
                for file in more
                    .files
                    .iter()
                    .chain(&more.media_files)
                    .chain(&more.habit_files)
                {
                    // Pictures here are those only a pack's props show,
                    // which versions from before props would refuse as
                    // unused; `verify` still wants every one used.
                    let fits = (later_file(&file.name)
                        || file.name == crate::media_looks::MEDIA
                        || file.name == crate::habits::HABITS
                        || character::picture_name_ok(&file.name))
                        && file.bytes <= MAX_FILE_BYTES
                        && sha_ok(&file.sha256)
                        && !entry.files.iter().any(|known| known.name == file.name);
                    if fits {
                        entry.files.push(file.clone());
                    }
                }
            }
        }
    }

    /// `extras.json` as the store publishes it.
    pub fn extras_json(&self) -> String {
        let extras = Extras {
            format: INDEX_FORMAT,
            packs: self
                .packs
                .iter()
                .map(|entry| {
                    (
                        entry.id.clone(),
                        EntryExtras {
                            added: entry.added.clone(),
                            popularity: entry.popularity,
                            featured: entry.featured,
                            files: entry.more_files.clone(),
                            media_files: entry.media_files.clone(),
                            habit_files: entry.habit_files.clone(),
                        },
                    )
                })
                .collect(),
        };
        let mut text = serde_json::to_string_pretty(&extras).unwrap_or_default();
        text.push('\n');
        text
    }

    pub fn find(&self, id: &str) -> Option<&Entry> {
        self.packs.iter().find(|entry| entry.id == id)
    }

    /// The index as the store publishes it: only fields every released
    /// AlwaysBot reads.
    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text
    }
}

impl Entry {
    fn check(&self) -> Result<(), Problems> {
        let id = &self.id;
        let mut problems = Vec::new();
        if !character::id_ok(id) {
            problems.push(format!("the store lists a pack with a bad name: {id:?}"));
            return Err(Problems(problems));
        }
        let short = |text: &str, max: usize| text.chars().count() <= max;
        if self.name.trim().is_empty()
            || !short(&self.name, 32)
            || !short(&self.description, 200)
            || !short(&self.author, 160)
            || !short(&self.license, 64)
            || !self
                .source
                .as_deref()
                .is_none_or(|source| short(source, 200))
            || !short(&self.revision, 64)
        {
            problems.push(format!("{id}: a text field is too long or empty"));
        }
        if self.featured == Some(0) {
            problems.push(format!("{id}: a featured rank starts at 1"));
        }
        if self.files.is_empty() || self.files.len() > MAX_FILES {
            problems.push(format!("{id}: lists {} files", self.files.len()));
        }
        let mut names = BTreeSet::new();
        let mut total = 0u64;
        for file in &self.files {
            if !file_name_ok(&file.name) {
                problems.push(format!(
                    "{id}: the file name {:?} is not allowed",
                    file.name
                ));
            }
            if !names.insert(file.name.as_str()) {
                problems.push(format!("{id}: lists {} twice", file.name));
            }
            if file.bytes > MAX_FILE_BYTES {
                problems.push(format!("{id}: {} is too large", file.name));
            }
            if !sha_ok(&file.sha256) {
                problems.push(format!("{id}: {} has no proper SHA-256", file.name));
            }
            total = total.saturating_add(file.bytes);
        }
        if !names.contains(MANIFEST) {
            problems.push(format!("{id}: lists no {MANIFEST}"));
        }
        if total > MAX_PACK_BYTES + MAX_FILE_BYTES {
            problems.push(format!("{id}: is too large"));
        }
        if let Some(preview) = &self.preview {
            if preview.name != PREVIEW || preview.bytes > MAX_FILE_BYTES || !sha_ok(&preview.sha256)
            {
                problems.push(format!("{id}: its preview is not allowed"));
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(Problems(problems))
        }
    }

    /// The address of one of this pack's files under `base`.
    pub fn url(&self, base: &str, file: &FileRef) -> String {
        format!("{base}{PACKS}/{}/{}", self.id, file.name)
    }

    /// Total size of the files that would be downloaded.
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|file| file.bytes).sum()
    }

    /// Checks downloaded files against the index, then checks the pack the
    /// way AlwaysBot checks any pack. Returns the pack ready to install.
    pub fn verify(&self, downloaded: &BTreeMap<String, Vec<u8>>) -> Result<Pack, Problems> {
        self.check()?;
        let mut problems = Vec::new();
        for file in &self.files {
            match downloaded.get(&file.name) {
                None => problems.push(format!("{} was not downloaded", file.name)),
                Some(bytes) if bytes.len() as u64 != file.bytes => problems.push(format!(
                    "{} is {} bytes; the store says {}",
                    file.name,
                    bytes.len(),
                    file.bytes
                )),
                Some(bytes) if sha256(bytes) != file.sha256 => {
                    problems.push(format!("{} does not match the store's checksum", file.name))
                }
                Some(_) => {}
            }
        }
        for name in downloaded.keys() {
            if !self.files.iter().any(|file| &file.name == name) {
                problems.push(format!("{name} is not in the store's list"));
            }
        }
        if !problems.is_empty() {
            return Err(Problems(problems));
        }
        let manifest = downloaded
            .get(MANIFEST)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .ok_or_else(|| Problems(vec![format!("{MANIFEST} is not UTF-8 text")]))?;
        let pictures = downloaded
            .iter()
            .filter(|(name, _)| name.as_str() != MANIFEST)
            .map(|(name, bytes)| (name.clone(), bytes.clone()))
            .collect();
        let pack = Pack::parse(&self.id, manifest, pictures, false)?;
        // What the user agreed to is what they get.
        let manifest = &pack.manifest;
        if manifest.name != self.name
            || manifest.author != self.author
            || manifest.license != self.license
        {
            return Err(Problems(vec![
                "the pack's name, author or license differ from the store's list".into(),
            ]));
        }
        // Every file downloaded must be used: no extra baggage on disk.
        let used = pack.pictures().len() + 1;
        if used != downloaded.len() {
            return Err(Problems(vec![
                "the pack holds files its manifest does not use".into(),
            ]));
        }
        Ok(pack)
    }
}

/// A short code that changes when any of a pack's files change.
fn revision(files: &[FileRef]) -> String {
    let mut all = String::new();
    for file in files {
        all.push_str(&file.name);
        all.push(' ');
        all.push_str(&file.sha256);
        all.push('\n');
    }
    sha256(all.as_bytes())[..12].to_string()
}

fn file_ref(name: &str, bytes: &[u8]) -> FileRef {
    FileRef {
        name: name.to_string(),
        bytes: bytes.len() as u64,
        sha256: sha256(bytes),
    }
}

/// Builds the store's index from a folder holding one folder per pack,
/// running every check a pack must pass to be listed. Used by the store's
/// own checks; returns every problem with every pack.
pub fn build_index(packs: &Path) -> Result<Index, Vec<String>> {
    let mut problems = Vec::new();
    let mut folders: Vec<PathBuf> = match fs::read_dir(packs) {
        Ok(entries) => entries.flatten().map(|entry| entry.path()).collect(),
        Err(error) => return Err(vec![format!("{}: {error}", packs.display())]),
    };
    folders.sort();
    let built_in: BTreeSet<String> = character::built_in().into_iter().map(|p| p.id).collect();
    let mut entries = Vec::new();
    for folder in folders {
        let name = folder
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Ok(meta) = fs::symlink_metadata(&folder) else {
            continue;
        };
        if name.starts_with('.')
            || (meta.is_file() && name.to_ascii_uppercase().starts_with("README"))
        {
            continue;
        }
        if !meta.is_dir() {
            problems.push(format!(
                "{name}: only pack folders belong in {}",
                packs.display()
            ));
            continue;
        }
        match index_entry(&folder, &built_in) {
            Ok(entry) => entries.push(entry),
            Err(found) => problems.extend(
                found
                    .into_iter()
                    .map(|problem| format!("{name}: {problem}")),
            ),
        }
    }
    if problems.is_empty() {
        Ok(Index {
            format: INDEX_FORMAT,
            packs: entries,
            skipped: Vec::new(),
        })
    } else {
        Err(problems)
    }
}

fn index_entry(folder: &Path, built_in: &BTreeSet<String>) -> Result<Entry, Vec<String>> {
    let pack = Pack::load(folder).map_err(|problems| problems.0)?;
    let mut problems = Vec::new();
    if built_in.contains(&pack.id) {
        problems.push(format!(
            "a character called \"{}\" ships with AlwaysBot; choose another folder name",
            pack.id
        ));
    }
    let manifest = &pack.manifest;
    if !LICENSES.contains(&manifest.license.as_str()) {
        problems.push(format!(
            "license \"{}\" is not one the store takes: {}",
            manifest.license,
            LICENSES.join(", ")
        ));
    }
    // Every character in the store must show at a glance whether the bot
    // is listening, speaking or working.
    let missing = pack.states.missing();
    if !missing.is_empty() {
        problems.push(format!(
            "give it a look of its own while {} in {} (see \"Show what the bot is doing\" in SKILL.md)",
            missing.join(", "),
            crate::states::STATES
        ));
    }
    let unused = pack.unused(folder);
    if !unused.is_empty() {
        problems.push(format!(
            "files the manifest does not use: {} (only {}, {}, {}, {}, {}, {}, {}, the pictures it names, README, LICENSE and {PREVIEW} may sit beside it)",
            unused.join(", "),
            crate::moves::MOVES,
            crate::states::STATES,
            crate::lines::LINES,
            crate::sheet_style::SHEET,
            crate::props::PROPS,
            crate::media_looks::MEDIA,
            crate::habits::HABITS
        ));
    }
    // Only one preview name, so the store's list knows where to look.
    if let Ok(entries) = fs::read_dir(folder) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.to_ascii_uppercase().starts_with("PREVIEW") && name != PREVIEW {
                problems.push(format!("call the preview {PREVIEW}, not {name}"));
            }
            if entry.file_type().is_ok_and(|kind| !kind.is_file()) {
                problems.push(format!("{name} must be a plain file, not a link or folder"));
            }
        }
    }
    let manifest_bytes =
        fs::read(folder.join(MANIFEST)).map_err(|error| vec![error.to_string()])?;
    let mut files = vec![file_ref(MANIFEST, &manifest_bytes)];
    let mut more_files = Vec::new();
    let mut media_files = Vec::new();
    let mut habit_files = Vec::new();
    let habit_only = pack.habit_only_pictures();
    let media_only = pack.media_only_pictures();
    let prop_only = pack.prop_only_pictures();
    for (name, bytes) in pack.pictures() {
        if name == crate::habits::HABITS || habit_only.contains(&name.as_str()) {
            habit_files.push(file_ref(name, bytes));
        } else if name == crate::media_looks::MEDIA || media_only.contains(&name.as_str()) {
            media_files.push(file_ref(name, bytes));
        } else if later_file(name) || prop_only.contains(&name.as_str()) {
            more_files.push(file_ref(name, bytes));
        } else {
            files.push(file_ref(name, bytes));
        }
    }
    let preview_path = folder.join(PREVIEW);
    let preview = match fs::symlink_metadata(&preview_path) {
        Ok(meta) if meta.is_file() => match fs::read(&preview_path) {
            Ok(bytes) => {
                let mut found = Vec::new();
                character::check_picture(PREVIEW, &bytes, &mut found);
                problems.extend(found);
                Some(file_ref(PREVIEW, &bytes))
            }
            Err(error) => {
                problems.push(format!("{PREVIEW}: {error}"));
                None
            }
        },
        _ => None,
    };
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(Entry {
        id: pack.id.clone(),
        name: manifest.name.clone(),
        description: manifest.description.clone(),
        author: manifest.author.clone(),
        license: manifest.license.clone(),
        source: manifest.source.clone(),
        revision: revision(
            &[
                files.as_slice(),
                more_files.as_slice(),
                media_files.as_slice(),
            ]
            .concat(),
        ),
        files,
        preview,
        added: None,
        popularity: 0,
        featured: None,
        more_files,
        media_files,
        habit_files,
    })
}

/// Packs added from the store, with the revision each was added at.
pub fn installed(paths: &Paths) -> BTreeMap<String, String> {
    let record = character::user_folder(paths).join(RECORD);
    fs::read(record)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_installed(paths: &Paths, record: &BTreeMap<String, String>) -> Result<(), StoreError> {
    let folder = character::user_folder(paths);
    let path = folder.join(RECORD);
    let staging = folder.join(format!("{RECORD}.new"));
    fs::write(
        &staging,
        serde_json::to_vec_pretty(record).unwrap_or_default(),
    )?;
    fs::rename(staging, path)?;
    Ok(())
}

/// Whether `path` is a real folder, not a link to one.
fn is_real_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

/// Clears away a leftover from an earlier attempt, only if it is a real
/// folder or file inside the characters folder.
fn clear(path: &Path) -> Result<(), StoreError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path)?,
        Ok(_) => fs::remove_file(path)?,
        Err(_) => {}
    }
    Ok(())
}

/// Checks downloaded files (`Entry::verify`) and writes them into the
/// user's characters folder. A pack added from the store before is
/// replaced (an update); a pack of the user's own with the same name is
/// never touched. Returns the pack's folder.
pub fn install(
    paths: &Paths,
    entry: &Entry,
    downloaded: &BTreeMap<String, Vec<u8>>,
) -> Result<PathBuf, StoreError> {
    let pack = entry.verify(downloaded).map_err(|problems| {
        StoreError::Refused(format!("\"{}\" did not pass:\n{problems}", entry.id))
    })?;
    let id = &pack.id;
    if character::built_in().iter().any(|known| known.id == *id) {
        return refused(format!(
            "a character called \"{id}\" already ships with AlwaysBot"
        ));
    }
    let folder = character::user_folder(paths);
    crate::private::create_folder(&folder)?;
    let target = folder.join(id);
    let mut record = installed(paths);
    let exists = fs::symlink_metadata(&target).is_ok();
    if exists && (!record.contains_key(id) || !is_real_folder(&target)) {
        return refused(format!(
            "you already have a character called \"{id}\" in {}; AlwaysBot will not replace your own. Rename or remove that folder first.",
            folder.display()
        ));
    }

    // Write beside the target, check it the way it will be loaded, then
    // move it into place.
    // The folder keeps the pack's name, since loading goes by it; the
    // dot keeps the half-written pack out of the list.
    let work = folder.join(".adding");
    clear(&work)?;
    fs::create_dir(&work)?;
    let staging = work.join(id);
    fs::create_dir(&staging)?;
    for (name, bytes) in downloaded {
        // `verify` allowed only the manifest, moves.toml, states.toml and
        // plain picture names.
        fs::write(staging.join(name), bytes)?;
    }
    if let Err(problems) = Pack::load(&staging).and_then(|loaded| {
        if loaded.pictures() == pack.pictures() {
            Ok(())
        } else {
            Err(Problems(
                vec!["the files changed while writing them".into()],
            ))
        }
    }) {
        clear(&work)?;
        return refused(format!(
            "the pack did not pass after writing it:\n{problems}"
        ));
    }
    if exists {
        let old = folder.join(format!(".old-{id}"));
        clear(&old)?;
        fs::rename(&target, &old)?;
        fs::rename(&staging, &target)?;
        clear(&old)?;
    } else {
        fs::rename(&staging, &target)?;
    }
    clear(&work)?;
    record.insert(id.clone(), entry.revision.clone());
    save_installed(paths, &record)?;
    Ok(target)
}

/// Removes a pack that was added from the store. The user's own packs are
/// left alone: those they remove from the folder themselves.
pub fn remove(paths: &Paths, id: &str) -> Result<(), StoreError> {
    if !character::id_ok(id) {
        return refused(format!("\"{id}\" is not a pack name"));
    }
    if character::built_in().iter().any(|known| known.id == id) {
        return refused(format!(
            "\"{id}\" ships with AlwaysBot and cannot be removed"
        ));
    }
    let mut record = installed(paths);
    let folder = character::user_folder(paths);
    if !record.contains_key(id) {
        return refused(format!(
            "\"{id}\" was not added from the store. Your own packs live in {}; remove the folder there if you want it gone.",
            folder.display()
        ));
    }
    let target = folder.join(id);
    match fs::symlink_metadata(&target) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(&target)?,
        Ok(_) => {
            return refused(format!(
                "{} is not a plain folder; remove it yourself",
                target.display()
            ))
        }
        Err(_) => {}
    }
    record.remove(id);
    save_installed(paths, &record)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_characters() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../characters")
    }

    /// A store folder holding a copy of the cat under another name.
    fn store_with_kitten() -> tempfile::TempDir {
        let store = tempfile::tempdir().expect("temp");
        let kitten = store.path().join("kitten");
        fs::create_dir(&kitten).expect("folder");
        for entry in fs::read_dir(repo_characters().join("cat")).expect("cat") {
            let entry = entry.expect("entry");
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("README") {
                continue;
            }
            fs::copy(entry.path(), kitten.join(&name)).expect("copy");
        }
        let manifest = fs::read_to_string(kitten.join(MANIFEST)).expect("manifest");
        fs::write(
            kitten.join(MANIFEST),
            manifest.replace("name = \"Cat\"", "name = \"Kitten\""),
        )
        .expect("rename");
        store
    }

    fn download(store: &Path, entry: &Entry) -> BTreeMap<String, Vec<u8>> {
        entry
            .files
            .iter()
            .map(|file| {
                let bytes = fs::read(store.join(&entry.id).join(&file.name)).expect("file");
                (file.name.clone(), bytes)
            })
            .collect()
    }

    #[test]
    fn an_index_is_built_checked_and_read_back() {
        let store = store_with_kitten();
        let index = build_index(store.path()).expect("index");
        assert_eq!(index.packs.len(), 1);
        let entry = &index.packs[0];
        assert_eq!(entry.id, "kitten");
        assert_eq!(entry.name, "Kitten");
        assert_eq!(entry.files[0].name, MANIFEST);
        assert!(entry.preview.is_some());
        assert_eq!(entry.revision.len(), 12);
        let again = Index::parse(index.to_json().as_bytes()).expect("parse");
        // The cat's lines travel in extras.json, not the index.
        let mut published = index.clone();
        published.packs[0].more_files.clear();
        published.packs[0].media_files.clear();
        assert_eq!(again, published);
    }

    /// An AlwaysBot that knows props but not `media.toml` would refuse a
    /// pack with a picture nothing it knows uses, so both stay out of the
    /// lists it reads.
    #[test]
    fn media_looks_travel_apart_and_still_install() {
        let store = store_with_kitten();
        let kitten = store.path().join("kitten");
        let robot = repo_characters().join("robot");
        fs::copy(robot.join("glasses.svg"), kitten.join("glasses.svg")).expect("glasses");
        fs::copy(robot.join("media.toml"), kitten.join("media.toml")).expect("media");
        let looks = fs::read_to_string(kitten.join("media.toml")).expect("read");
        fs::write(kitten.join("media.toml"), looks.replace("antenna", "tail")).expect("write");
        let index = build_index(store.path()).expect("index");
        let entry = &index.packs[0];
        let named = |files: &[FileRef]| -> Vec<String> {
            files.iter().map(|file| file.name.clone()).collect()
        };
        assert!(named(&entry.media_files).contains(&"media.toml".to_string()));
        assert!(named(&entry.media_files).contains(&"glasses.svg".to_string()));
        for file in named(&entry.files).iter().chain(&named(&entry.more_files)) {
            assert!(file != "media.toml" && file != "glasses.svg", "{file}");
        }
        let mut read = Index::parse(index.to_json().as_bytes()).expect("parse");
        read.apply_extras(index.extras_json().as_bytes());
        let files = download(store.path(), &read.packs[0]);
        let pack = read.packs[0].verify(&files).expect("fits");
        assert_eq!(pack.media.props[0].name, "glasses");
    }

    /// The same goes for `habits.toml` and what it shows.
    #[test]
    fn habits_travel_apart_and_still_install() {
        let store = store_with_kitten();
        let kitten = store.path().join("kitten");
        let robot = repo_characters().join("robot");
        fs::copy(robot.join("glasses.svg"), kitten.join("goggles.svg")).expect("goggles");
        let habits = "open_eyes = true\n[stunts]\nseconds = 1\n[[stunts.wear]]\nname = \"goggles\"\nimage = \"goggles.svg\"\npart = \"head\"\nx = 0\ny = 0\nwidth = 30\nheight = 12\n";
        fs::write(kitten.join("habits.toml"), habits).expect("write");
        let index = build_index(store.path()).expect("index");
        let entry = &index.packs[0];
        let apart: Vec<&str> = entry.habit_files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(apart, ["goggles.svg", "habits.toml"]);
        for file in entry.files.iter().chain(&entry.more_files) {
            assert!(!apart.contains(&file.name.as_str()), "{}", file.name);
        }
        let mut read = Index::parse(index.to_json().as_bytes()).expect("parse");
        read.apply_extras(index.extras_json().as_bytes());
        let files = download(store.path(), &read.packs[0]);
        let pack = read.packs[0].verify(&files).expect("fits");
        assert_eq!(pack.repertoire().kit_seconds, 1.0);
    }

    /// AlwaysBot 0.4.0-beta.2 and older read the index with
    /// `deny_unknown_fields`: the published index must hold only the
    /// fields they know, and the rest travels in `extras.json`.
    #[test]
    fn the_published_index_stays_readable_by_released_versions() {
        let store = store_with_kitten();
        let mut index = build_index(store.path()).expect("index");
        index.packs[0].added = Some("2026-12-09".into());
        let published: serde_json::Value = serde_json::from_str(&index.to_json()).expect("json");
        let top: BTreeSet<&str> = published
            .as_object()
            .expect("object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(top, BTreeSet::from(["format", "packs"]));
        let released = [
            "id",
            "name",
            "description",
            "author",
            "license",
            "source",
            "revision",
            "files",
            "preview",
        ];
        for entry in published["packs"].as_array().expect("packs") {
            for key in entry.as_object().expect("entry").keys() {
                assert!(
                    released.contains(&key.as_str()),
                    "{key} would break 0.4.0-beta.2"
                );
            }
        }

        let mut read = Index::parse(index.to_json().as_bytes()).expect("parse");
        assert_eq!(read.packs[0].added, None);
        read.apply_extras(index.extras_json().as_bytes());
        assert_eq!(read.packs[0].added.as_deref(), Some("2026-12-09"));

        // Broken or odd extras change nothing.
        let mut again = Index::parse(index.to_json().as_bytes()).expect("parse");
        for bad in [
            "not json",
            r#"{"format": 9, "packs": {"kitten": {"added": "2026-12-09"}}}"#,
            r#"{"format": 1, "packs": {"kitten": {"added": "next week"}}}"#,
            r#"{"format": 1, "packs": {"kitten": {"added": 7}}}"#,
        ] {
            again.apply_extras(bad.as_bytes());
            assert_eq!(again.packs[0].added, None, "{bad}");
        }
        let newer =
            r#"{"format": 1, "packs": {"kitten": {"added": "2026-12-01", "votes": 3}}, "x": 1}"#;
        again.apply_extras(newer.as_bytes());
        assert_eq!(again.packs[0].added.as_deref(), Some("2026-12-01"));
    }

    /// Released AlwaysBots refuse an index that lists a file name they do
    /// not know, so a pack's lines travel in `extras.json`, and this
    /// AlwaysBot downloads and checks them like any other file.
    #[test]
    fn lines_travel_in_extras_and_still_install() {
        let store = store_with_kitten();
        let kitten = store.path().join("kitten");
        fs::write(
            kitten.join(crate::lines::LINES),
            "move = [\"Mrrp! My {move}.\"]\n",
        )
        .expect("lines");
        let index = build_index(store.path()).expect("index");
        let published = index.to_json();
        assert!(!published.contains(crate::lines::LINES), "{published}");
        assert!(index.extras_json().contains(crate::lines::LINES));

        let mut read = Index::parse(published.as_bytes()).expect("parse");
        let without = read.packs[0].revision.clone();
        read.apply_extras(index.extras_json().as_bytes());
        let entry = &read.packs[0];
        assert_eq!(
            entry.revision, without,
            "the revision already counts the lines"
        );
        assert!(entry.files.iter().any(|f| f.name == crate::lines::LINES));
        let pack = entry
            .verify(&download(store.path(), entry))
            .expect("verified");
        assert_eq!(pack.move_lines(), ["Mrrp! My {move}."]);

        // Only lines may come that way.
        let sneaky = index
            .extras_json()
            .replace(crate::lines::LINES, "notes.toml");
        let mut again = Index::parse(published.as_bytes()).expect("parse");
        again.apply_extras(sneaky.as_bytes());
        assert!(!again.packs[0].files.iter().any(|f| f.name == "notes.toml"));
    }

    /// The sheet style is as new as the lines, so it travels the same way.
    #[test]
    fn the_sheet_style_travels_in_extras_and_still_installs() {
        let store = store_with_kitten();
        let kitten = store.path().join("kitten");
        fs::write(
            kitten.join(crate::sheet_style::SHEET),
            "style = \"parchment\"\n",
        )
        .expect("sheet");
        let index = build_index(store.path()).expect("index");
        let published = index.to_json();
        assert!(
            !published.contains(crate::sheet_style::SHEET),
            "{published}"
        );
        let mut read = Index::parse(published.as_bytes()).expect("parse");
        read.apply_extras(index.extras_json().as_bytes());
        let entry = &read.packs[0];
        let pack = entry
            .verify(&download(store.path(), entry))
            .expect("verified");
        assert_eq!(pack.sheet_style(), Some("parchment"));
    }

    /// Props are newer still: `props.toml` and the pictures only props
    /// show travel in `extras.json`, so a released AlwaysBot installs the
    /// pack without them (and finds no unused file), and this one with.
    #[test]
    fn props_and_their_pictures_travel_in_extras() {
        let store = store_with_kitten();
        let kitten = store.path().join("kitten");
        fs::write(
            kitten.join("box.svg"),
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="#8fedb9"/></svg>"##,
        )
        .expect("picture");
        fs::write(
            kitten.join(crate::props::PROPS),
            "[[props]]\nname = \"box\"\nimage = \"box.svg\"\nx = -20\ny = 10\nwidth = 30\nheight = 30\n\n[[scenes]]\nname = \"box-hop\"\nwhen = \"idle\"\nseconds = 2\nprops = [\"box\"]\n[[scenes.poses]]\nat = 0.5\nparts.box = { move = [-40, 0] }\n",
        )
        .expect("props");
        let index = build_index(store.path()).expect("index");
        let published = index.to_json();
        assert!(!published.contains("box.svg"), "{published}");
        assert!(!published.contains(crate::props::PROPS), "{published}");
        let extras = index.extras_json();
        assert!(extras.contains("box.svg") && extras.contains(crate::props::PROPS));

        // As a version from before props sees it: the index alone.
        let old = Index::parse(published.as_bytes()).expect("parse");
        let entry = &old.packs[0];
        let pack = entry
            .verify(&download(store.path(), entry))
            .expect("installs without props");
        assert!(pack.props.scenes.is_empty());

        let mut read = Index::parse(published.as_bytes()).expect("parse");
        read.apply_extras(extras.as_bytes());
        let entry = &read.packs[0];
        let pack = entry
            .verify(&download(store.path(), entry))
            .expect("installs with props");
        assert_eq!(
            pack.repertoire().get("box-hop").map(|m| m.props),
            Some(true)
        );
        assert_eq!(pack.spec().props.props.len(), 1);
    }

    #[test]
    fn the_store_refuses_a_style_it_does_not_know() {
        let store = store_with_kitten();
        let kitten = store.path().join("kitten");
        fs::write(kitten.join(crate::sheet_style::SHEET), "style = \"neon\"\n").expect("sheet");
        assert!(build_index(store.path()).is_err());
    }

    #[test]
    fn a_pack_that_cannot_be_read_is_left_out_not_the_store() {
        let store = store_with_kitten();
        let index = build_index(store.path()).expect("index");
        let good = index.to_json();
        let value: serde_json::Value = serde_json::from_str(&good).expect("json");
        let kitten = value["packs"][0].clone();
        let mut odd = kitten.clone();
        odd["id"] = "odd".into();
        odd["files"] = "lots".into();
        let mut dup = kitten.clone();
        dup["name"] = "Copy".into();
        let mut dated = kitten.clone();
        dated["id"] = "dated".into();
        dated["added"] = "next week".into();
        let text = serde_json::json!({
            "format": 1,
            "packs": [kitten, odd, dup, dated, 42],
        })
        .to_string();
        let read = Index::parse(text.as_bytes()).expect("readable");
        let ids: Vec<&str> = read.packs.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(ids, ["kitten", "dated"]);
        assert_eq!(read.packs[1].added, None);
        assert_eq!(read.skipped.len(), 3, "{:?}", read.skipped);
    }

    #[test]
    fn fields_from_a_newer_store_are_skipped() {
        let text = r#"{"format": 1, "packs": [], "featured": ["x"]}"#;
        assert!(Index::parse(text.as_bytes()).is_ok());
    }

    #[test]
    fn popularity_travels_in_extras_and_never_in_the_index() {
        let store = store_with_kitten();
        let mut index = build_index(store.path()).expect("index");
        index.packs[0].popularity = 12;
        index.packs[0].featured = Some(2);
        let published = index.to_json();
        assert!(!published.contains("popularity"), "{published}");
        assert!(!published.contains("featured"), "{published}");
        let mut read = Index::parse(published.as_bytes()).expect("index");
        assert_eq!(read.packs[0].popularity, 0);
        assert_eq!(read.packs[0].featured, None);

        read.apply_extras(index.extras_json().as_bytes());
        assert_eq!(read.packs[0].popularity, 12);
        assert_eq!(read.packs[0].featured, Some(2));

        // A rank of 0 is no rank; odd values change nothing.
        let mut again = Index::parse(published.as_bytes()).expect("index");
        again.apply_extras(
            br#"{"format": 1, "packs": {"kitten": {"featured": 0, "popularity": 3}}}"#,
        );
        assert_eq!(again.packs[0].featured, None);
        assert_eq!(again.packs[0].popularity, 3);
        let mut odd = Index::parse(published.as_bytes()).expect("index");
        odd.apply_extras(br#"{"format": 1, "packs": {"kitten": {"popularity": "lots"}}}"#);
        assert_eq!(odd.packs[0].popularity, 0);
    }

    fn listed(
        id: &str,
        name: &str,
        added: Option<&str>,
        votes: u64,
        featured: Option<u32>,
    ) -> Entry {
        Entry {
            id: id.into(),
            name: name.into(),
            description: String::new(),
            author: "Someone".into(),
            license: "CC0-1.0".into(),
            source: None,
            revision: "abc".into(),
            files: Vec::new(),
            preview: None,
            added: added.map(str::to_owned),
            popularity: votes,
            featured,
            more_files: Vec::new(),
            media_files: Vec::new(),
            habit_files: Vec::new(),
        }
    }

    fn ids(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|entry| entry.id.as_str()).collect()
    }

    #[test]
    fn the_store_sorts_newest_by_name_and_by_popularity() {
        let mut entries = vec![
            listed("bee", "Bee", Some("2026-01-02"), 3, None),
            listed("ant", "ant", None, 40, None),
            listed("cow", "Cow", Some("2026-03-01"), 3, None),
            listed("dog", "Dog", Some("2025-12-31"), 0, Some(2)),
            listed("eel", "Eel", Some("2026-02-01"), 1, Some(1)),
        ];
        sort(&mut entries, Order::Newest);
        assert_eq!(ids(&entries), ["cow", "eel", "bee", "dog", "ant"]);
        sort(&mut entries, Order::Name);
        assert_eq!(ids(&entries), ["ant", "bee", "cow", "dog", "eel"]);
        // Featured by rank, then the most votes, ties by name.
        sort(&mut entries, Order::Popular);
        assert_eq!(ids(&entries), ["eel", "dog", "ant", "bee", "cow"]);

        // Without any numbers (an older index), popular is A to Z.
        for entry in &mut entries {
            entry.popularity = 0;
            entry.featured = None;
        }
        sort(&mut entries, Order::Popular);
        assert_eq!(ids(&entries), ["ant", "bee", "cow", "dog", "eel"]);

        assert_eq!(Order::parse("popular"), Some(Order::Popular));
        assert_eq!(Order::parse("newest"), Some(Order::Newest));
        assert_eq!(Order::parse("name"), Some(Order::Name));
        assert_eq!(Order::parse("votes"), None);
    }

    #[test]
    fn the_added_day_must_be_a_plain_date() {
        assert!(day_ok("2026-12-09"));
        for bad in ["2026-12-9", "2026/12/09", "20261209xx", "", "<b>-12-09"] {
            assert!(!day_ok(bad), "{bad}");
        }
    }

    #[test]
    fn built_in_names_odd_licenses_and_stray_files_are_refused() {
        let store = tempfile::tempdir().expect("temp");
        let cat = store.path().join("cat");
        fs::create_dir(&cat).expect("folder");
        for entry in fs::read_dir(repo_characters().join("cat")).expect("cat") {
            let entry = entry.expect("entry");
            fs::copy(entry.path(), cat.join(entry.file_name())).expect("copy");
        }
        let problems = build_index(store.path()).expect_err("clash").join("\n");
        assert!(problems.contains("ships with AlwaysBot"), "{problems}");

        let store = store_with_kitten();
        let kitten = store.path().join("kitten");
        let manifest = fs::read_to_string(kitten.join(MANIFEST)).expect("manifest");
        fs::write(
            kitten.join(MANIFEST),
            manifest.replace("CC0-1.0", "LicenseRef-Mine"),
        )
        .expect("write");
        fs::write(kitten.join("notes.txt"), "hello").expect("stray");
        fs::remove_file(kitten.join(crate::states::STATES)).expect("no looks");
        let problems = build_index(store.path()).expect_err("refused").join("\n");
        assert!(problems.contains("not one the store takes"), "{problems}");
        assert!(problems.contains("notes.txt"), "{problems}");
        assert!(
            problems.contains("while listening, speaking, working in states.toml"),
            "{problems}"
        );
    }

    #[test]
    fn downloads_must_match_the_index() {
        let store = store_with_kitten();
        let index = build_index(store.path()).expect("index");
        let entry = &index.packs[0];
        let files = download(store.path(), entry);
        assert!(entry.verify(&files).is_ok());

        let mut changed = files.clone();
        let picture = entry.files[1].name.clone();
        changed.get_mut(&picture).expect("picture").push(b' ');
        let problems = entry.verify(&changed).expect_err("changed").to_string();
        assert!(problems.contains(&picture), "{problems}");

        let mut extra = files.clone();
        extra.insert("evil.svg".into(), b"<svg/>".to_vec());
        assert!(entry.verify(&extra).is_err());

        let mut missing = files;
        missing.remove(&picture);
        assert!(entry.verify(&missing).is_err());
    }

    #[test]
    fn a_lying_index_is_refused() {
        let store = store_with_kitten();
        let index = build_index(store.path()).expect("index");
        let good = index.to_json();
        for (from, to) in [
            ("\"kitten\"", "\"../kitten\""),
            ("\"torso.svg\"", "\"../../.bashrc\""),
        ] {
            let bad = good.replacen(from, to, 1);
            assert_ne!(bad, good, "{from}");
            let read = Index::parse(bad.as_bytes()).expect("the rest of the store");
            assert!(read.packs.is_empty(), "{from} -> {to}");
            assert!(!read.skipped.is_empty(), "{from} -> {to}");
        }
        let newer = good.replacen("\"format\": 1", "\"format\": 9", 1);
        assert!(Index::parse(newer.as_bytes()).is_err());
        let too_big = vec![b' '; MAX_INDEX_BYTES as usize + 1];
        assert!(Index::parse(&too_big).is_err());

        // A pack whose manifest names someone else than the index does.
        let mut entry = index.packs[0].clone();
        let files = download(store.path(), &entry);
        entry.author = "Somebody famous".into();
        assert!(entry.verify(&files).is_err());
    }

    #[test]
    fn adding_updating_and_removing() {
        let store = store_with_kitten();
        let index = build_index(store.path()).expect("index");
        let entry = &index.packs[0];
        let files = download(store.path(), entry);

        let home = tempfile::tempdir().expect("home");
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        let folder = install(&paths, entry, &files).expect("install");
        assert!(folder.join(MANIFEST).is_file());
        assert!(!folder.join(PREVIEW).exists());
        assert_eq!(installed(&paths).get("kitten"), Some(&entry.revision));
        let (packs, broken) = character::available(&paths);
        assert!(broken.is_empty(), "{broken:?}");
        assert!(packs.iter().any(|pack| pack.id == "kitten"));

        // Adding again replaces it, and leaves nothing behind.
        install(&paths, entry, &files).expect("update");
        let names: Vec<_> = fs::read_dir(character::user_folder(&paths))
            .expect("folder")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");

        remove(&paths, "kitten").expect("remove");
        assert!(!folder.exists());
        assert!(installed(&paths).is_empty());
        assert!(remove(&paths, "kitten").is_err());
        assert!(remove(&paths, "robot").is_err());
    }

    #[test]
    fn the_users_own_packs_are_never_replaced_or_removed() {
        let store = store_with_kitten();
        let index = build_index(store.path()).expect("index");
        let entry = &index.packs[0];
        let files = download(store.path(), entry);

        let home = tempfile::tempdir().expect("home");
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        let mine = character::user_folder(&paths).join("kitten");
        fs::create_dir_all(&mine).expect("mine");
        fs::write(mine.join("art.svg"), "<svg/>").expect("art");
        let refused = install(&paths, entry, &files)
            .expect_err("refused")
            .to_string();
        assert!(refused.contains("will not replace your own"), "{refused}");
        assert!(mine.join("art.svg").exists());
        assert!(remove(&paths, "kitten").is_err());
        assert!(mine.join("art.svg").exists());
    }
}
