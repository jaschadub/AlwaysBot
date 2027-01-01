//! Note vaults: folders of Markdown files, such as an Obsidian vault or any
//! file-based wiki, used as long-term memory.
//!
//! Reading: before each reply the vaults are searched for notes that match
//! what the user said, and short excerpts are handed to the brain.
//!
//! Writing (opt-in per vault): facts the bot remembers and summaries of past
//! sessions are appended as plain Markdown inside one folder of the vault, so
//! they show up in the user's own tools and stay editable by hand.

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// The folder inside a vault that the bot writes to. It is never searched,
/// because its content already reaches the brain through memory.
pub const BOT_FOLDER: &str = "AlwaysBot";

/// Files larger than this are skipped when searching.
const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// Upper bound on files read per vault and search, to keep replies quick.
const MAX_FILES: usize = 5000;
/// How deep folders are followed.
const MAX_DEPTH: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vault {
    /// The vault's folder.
    pub path: PathBuf,
    /// Let the bot add its facts and session summaries to the vault.
    #[serde(default)]
    pub write: bool,
}

pub mod index;
pub mod sources;

/// A piece of a note that matched the user's words.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Excerpt {
    /// The note's name, without its extension.
    pub title: String,
    /// Path of the note inside its vault.
    pub path: PathBuf,
    pub text: String,
    /// The nearest heading above the matching text, if the note has one.
    pub heading: Option<String>,
    /// The vault the note is in.
    pub vault: PathBuf,
}

const STOPWORDS: [&str; 60] = [
    "the", "and", "for", "are", "but", "not", "you", "all", "can", "her", "was", "one", "our",
    "out", "has", "have", "had", "how", "what", "when", "where", "who", "why", "which", "with",
    "this", "that", "these", "those", "from", "they", "them", "then", "than", "your", "about",
    "would", "could", "should", "there", "their", "will", "been", "were", "does", "did", "just",
    "into", "some", "any", "tell", "know", "want", "please", "need", "like", "its", "his", "she",
    "him",
];

/// The words of `text` that are worth searching for.
fn terms(text: &str) -> Vec<String> {
    let mut terms: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 3 && !STOPWORDS.contains(&w.as_str()))
        .collect();
    terms.sort();
    terms.dedup();
    terms
}

fn count(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

fn is_note(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "md" | "markdown" | "txt"))
}

/// A note file found in a vault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NoteFile {
    pub path: PathBuf,
    /// When it last changed.
    pub changed: SystemTime,
    pub size: u64,
}

/// The note's name: its file name without the extension.
fn title_of(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Collects the note files of a vault with the time each last changed.
/// Hidden folders (`.obsidian`, `.git`, `.trash`), the bot's own folder and
/// symlinks are skipped. The second value says whether the walk stopped at
/// [`MAX_FILES`].
fn note_files(root: &Path) -> (Vec<NoteFile>, bool) {
    let mut files = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if name.starts_with('.') || kind.is_symlink() {
                continue;
            }
            let path = entry.path();
            if kind.is_dir() {
                let own_folder = depth == 0 && name == BOT_FOLDER;
                if !own_folder && depth < MAX_DEPTH {
                    stack.push((path, depth + 1));
                }
            } else if kind.is_file() && is_note(&path) {
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if meta.len() <= MAX_FILE_BYTES {
                    let changed = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    files.push(NoteFile {
                        path,
                        changed,
                        size: meta.len(),
                    });
                    if files.len() >= MAX_FILES {
                        return (files, true);
                    }
                }
            }
        }
    }
    (files, false)
}

/// How a folder relates to a vault that is already connected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Overlap {
    /// The folder is inside this connected vault, so its notes are already
    /// searched.
    Inside(PathBuf),
    /// The folder holds this connected vault.
    Contains(PathBuf),
}

/// A folder's real location, or the path as given when it cannot be
/// resolved (it is gone, say).
fn real(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The first connected vault that `folder` is inside of, or else the first
/// one it contains, compared by real location. The same folder is no
/// overlap: connecting it again only changes its settings.
pub fn overlap(folder: &Path, vaults: &[Vault]) -> Option<Overlap> {
    let folder = real(folder);
    let others: Vec<(PathBuf, PathBuf)> = vaults
        .iter()
        .map(|vault| (vault.path.clone(), real(&vault.path)))
        .filter(|(_, real)| *real != folder)
        .collect();
    others
        .iter()
        .find(|(_, real)| folder.starts_with(real))
        .map(|(path, _)| Overlap::Inside(path.clone()))
        .or_else(|| {
            others
                .iter()
                .find(|(_, real)| real.starts_with(&folder))
                .map(|(path, _)| Overlap::Contains(path.clone()))
        })
}

/// Whether a vault's folder can be read, and how many notes it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Access {
    /// The folder opens. `capped` means there are more notes than are
    /// searched.
    Readable { notes: usize, capped: bool },
    /// Nothing is at that path any more.
    Missing,
    /// Something is there but it cannot be read, with the reason.
    Unreadable(String),
}

/// Checks that a vault can be read right now, the way a search reads it.
pub fn access(vault: &Vault) -> Access {
    match fs::read_dir(&vault.path) {
        Ok(_) => {
            let (files, capped) = note_files(&vault.path);
            Access::Readable {
                notes: files.len(),
                capped,
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Access::Missing,
        Err(e) => Access::Unreadable(e.to_string()),
    }
}

/// What the brain is told about the connected vaults with every request,
/// so it knows it can see the user's notes even when nothing matched.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shelf {
    /// Connected vaults.
    pub folders: usize,
    /// Vaults that could be opened just now.
    pub readable: usize,
    /// Notes found in them.
    pub notes: usize,
    /// More notes exist than are searched.
    pub capped: bool,
    /// Titles of the most recently changed notes, newest first.
    pub recent: Vec<String>,
    /// Some vault also keeps the bot's memory.
    pub writes: bool,
}

/// The connected vaults and the notes in them that match the user's words.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lookup {
    pub shelf: Shelf,
    pub excerpts: Vec<Excerpt>,
}

/// Longest note title handed to the brain in the list of recent notes.
const MAX_TITLE_CHARS: usize = 60;

/// Removes a leading YAML front matter block (`---` ... `---`).
fn strip_front_matter(text: &str) -> &str {
    let Some(rest) = text.strip_prefix("---") else {
        return text;
    };
    match rest.find("\n---") {
        Some(end) => rest[end + 4..].trim_start_matches(['-', '\r']).trim_start(),
        None => text,
    }
}

/// Cuts `text` to at most `max_chars` characters, on a word boundary.
fn shorten(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let cut: String = text.chars().take(max_chars).collect();
    let cut = cut
        .rfind(char::is_whitespace)
        .map_or(cut.as_str(), |i| &cut[..i]);
    format!("{}…", cut.trim_end())
}

/// The first paragraph of `body` that matches the most terms, with where it
/// starts in `body`. With no terms, the first paragraph.
fn best_paragraph<'a>(body: &'a str, terms: &[String]) -> Option<(usize, &'a str)> {
    let mut best: Option<(usize, usize, &str)> = None;
    let mut start = 0;
    for part in body.split("\n\n") {
        let at = start + (part.len() - part.trim_start().len());
        start += part.len() + 2;
        let paragraph = part.trim();
        if paragraph.is_empty() {
            continue;
        }
        if terms.is_empty() {
            return Some((at, paragraph));
        }
        let lower = paragraph.to_lowercase();
        let score: usize = terms.iter().map(|t| count(&lower, t).min(3)).sum();
        if score > 0 && best.is_none_or(|(top, _, _)| score > top) {
            best = Some((score, at, paragraph));
        }
    }
    best.map(|(_, at, paragraph)| (at, paragraph))
}

/// The text of a Markdown heading line (`# Title`, up to six marks), or
/// `None` for any other line.
fn heading_text(line: &str) -> Option<&str> {
    let line = line.trim_end();
    let marks = line.chars().take_while(|&c| c == '#').count();
    if marks == 0 || marks > 6 {
        return None;
    }
    let rest = &line[marks..];
    if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
        return None; // A tag such as #idea.
    }
    let text = rest.trim().trim_end_matches('#').trim_end();
    (!text.is_empty()).then_some(text)
}

/// Longest heading handed on with an excerpt.
const MAX_HEADING_CHARS: usize = 80;

/// The nearest heading above byte `at` of `body`, or on the line where it
/// is: `# Title` headings and underlined ones (`===` or `---` below a line
/// of text). Lines inside fenced code blocks are not headings.
pub(crate) fn heading_above(body: &str, at: usize) -> Option<String> {
    let mut at = at.min(body.len());
    while !body.is_char_boundary(at) {
        at -= 1;
    }
    // The whole line the position is on counts as "above".
    let end = body[at..].find('\n').map_or(body.len(), |i| at + i);
    let mut found: Option<&str> = None;
    let mut fenced = false;
    let mut previous: Option<&str> = None;
    for line in body[..end].lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            previous = None;
            continue;
        }
        if fenced {
            continue;
        }
        if let Some(text) = heading_text(trimmed) {
            found = Some(text);
            previous = None;
            continue;
        }
        let underline = !trimmed.is_empty()
            && (trimmed.chars().all(|c| c == '=') || trimmed.chars().all(|c| c == '-'))
            && trimmed.len() >= 2;
        match previous {
            Some(text) if underline => {
                found = Some(text);
                previous = None;
            }
            _ => previous = (!trimmed.is_empty()).then_some(trimmed),
        }
    }
    found
        .map(|text| shorten(&one_line(text), MAX_HEADING_CHARS))
        .filter(|text| !text.is_empty())
}

/// How well a note matches `terms`: words in the title count five times,
/// and a note matching several different words beats one repeating a
/// single word. Zero when nothing matches.
fn score(title: &str, body: &str, terms: &[String]) -> usize {
    let title_lower = title.to_lowercase();
    let body_lower = body.to_lowercase();
    let mut score = 0;
    let mut matched = 0;
    for term in terms {
        let hits = count(&title_lower, term) * 5 + count(&body_lower, term).min(5);
        if hits > 0 {
            matched += 1;
        }
        score += hits;
    }
    score * matched
}

/// The excerpt shown for a note that matched: its best paragraph, cut to
/// `max_chars`, and the heading above it.
fn excerpt_of(
    vault: &Path,
    path: PathBuf,
    title: String,
    body: &str,
    terms: &[String],
    max_chars: usize,
) -> Excerpt {
    let (at, paragraph) = best_paragraph(body, terms)
        .or_else(|| best_paragraph(body, &[]))
        .unwrap_or((0, ""));
    // A paragraph that is only a heading tells little; the heading still
    // names the section.
    let heading = heading_above(body, at).filter(|heading| *heading != title);
    Excerpt {
        title,
        path,
        text: shorten(&one_line(paragraph), max_chars),
        heading,
        vault: vault.to_path_buf(),
    }
}

/// Finds the notes that best match `query` across all vaults. Returns at most
/// `limit` excerpts of at most `max_chars` characters each, best first.
pub fn search(vaults: &[Vault], query: &str, limit: usize, max_chars: usize) -> Vec<Excerpt> {
    if terms(query).is_empty() || limit == 0 {
        return Vec::new();
    }
    look_up(vaults, query, limit, max_chars, 0).excerpts
}

/// The search index AlwaysBot keeps in its own folder, when that folder
/// exists. Tests of this crate never touch the user's folder.
pub fn default_index() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    let paths = crate::paths::Paths::discover().ok()?;
    paths.home.is_dir().then(|| paths.notes_index())
}

/// Reads the vaults once: what is on the shelf (with the titles of the
/// `recent` most recently changed notes) and the excerpts that best match
/// `query`, as in [`search`]. Uses the search index in AlwaysBot's folder
/// ([`default_index`]), so only notes that changed since the last request
/// are read again; without one it reads every note.
pub fn look_up(
    vaults: &[Vault],
    query: &str,
    limit: usize,
    max_chars: usize,
    recent: usize,
) -> Lookup {
    look_up_in(
        default_index().as_deref(),
        vaults,
        query,
        limit,
        max_chars,
        recent,
    )
}

/// Most notes the index hands on for scoring per vault and request.
const MAX_CANDIDATES: usize = 400;

/// [`look_up`] with the index at `index`, or none. An index that cannot be
/// opened or read is no error: the notes are then read from their folders.
pub fn look_up_in(
    index: Option<&Path>,
    vaults: &[Vault],
    query: &str,
    limit: usize,
    max_chars: usize,
    recent: usize,
) -> Lookup {
    let terms = terms(query);
    let wanted = !terms.is_empty() && limit > 0;
    let mut shelf = Shelf {
        folders: vaults.len(),
        writes: vaults.iter().any(|vault| vault.write),
        ..Shelf::default()
    };
    let mut changed: Vec<(SystemTime, String)> = Vec::new();
    let mut opened = index.and_then(|path| index::NoteIndex::open(path).ok());
    if let Some(open) = &opened {
        // Vaults whose folder is gone (a removed temporary folder, say)
        // leave the index; others are kept for `notes reindex` to decide.
        let _ = open.forget_vanished(&vaults.iter().map(|v| v.path.clone()).collect::<Vec<_>>());
    }

    // A folder connected inside another one (or the same folder under two
    // names) would see the same notes twice: each note counts once, for the
    // first vault that holds it. The bot's own folder of every vault stays
    // out, also when another vault holds it.
    let own_folders: Vec<PathBuf> = vaults
        .iter()
        .map(|vault| real(&vault.path).join(BOT_FOLDER))
        .collect();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    let mut found: Vec<(usize, Excerpt)> = Vec::new();
    for vault in vaults {
        if fs::read_dir(&vault.path).is_err() {
            continue;
        }
        shelf.readable += 1;
        let (mut files, capped) = note_files(&vault.path);
        let root = real(&vault.path);
        files.retain(|file| {
            let at = root.join(file.path.strip_prefix(&vault.path).unwrap_or(&file.path));
            !own_folders.iter().any(|own| at.starts_with(own)) && seen.insert(at)
        });
        shelf.notes += files.len();
        shelf.capped |= capped;
        if recent > 0 {
            changed.extend(
                files
                    .iter()
                    .map(|file| (file.changed, title_of(&file.path))),
            );
        }
        if !wanted {
            // Kept up to date even so, so the next question is quick.
            if let Some(open) = &opened {
                if open.sync(&vault.path, &files).is_err() {
                    opened = None;
                }
            }
            continue;
        }
        let indexed = opened.as_ref().and_then(|open| {
            open.sync(&vault.path, &files).ok()?;
            open.candidates(&vault.path, &terms, MAX_CANDIDATES).ok()
        });
        if indexed.is_none() {
            opened = None;
        }
        let notes: Vec<(PathBuf, String, String)> = match indexed {
            Some(notes) => notes,
            None => files
                .iter()
                .filter_map(|file| {
                    // Not UTF-8, or it vanished.
                    let text = fs::read_to_string(&file.path).ok()?;
                    let path = file
                        .path
                        .strip_prefix(&vault.path)
                        .unwrap_or(&file.path)
                        .to_path_buf();
                    Some((
                        path,
                        title_of(&file.path),
                        strip_front_matter(&text).to_string(),
                    ))
                })
                .collect(),
        };
        for (path, title, body) in notes {
            let score = score(&title, &body, &terms);
            if score > 0 {
                found.push((
                    score,
                    excerpt_of(&vault.path, path, title, &body, &terms, max_chars),
                ));
            }
        }
    }

    changed.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    shelf.recent = changed
        .into_iter()
        .map(|(_, title)| shorten(&one_line(&title), MAX_TITLE_CHARS))
        .filter(|title| !title.is_empty())
        .take(recent)
        .collect();
    found.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.path.cmp(&b.1.path))
            .then_with(|| a.1.vault.cmp(&b.1.vault))
    });
    Lookup {
        shelf,
        excerpts: found.into_iter().take(limit).map(|(_, e)| e).collect(),
    }
}

/// Where Symbiont's file tools see the vaults: each one read-only below
/// this folder, under its own name.
pub const SANDBOX_FOLDER: &str = "/workspace/notes";

/// Whether a vault's path can be shared with Symbiont's sandbox, whose
/// entries use `:` to separate their parts.
pub fn shareable(vault: &Vault) -> bool {
    vault.path.is_absolute() && vault.path.to_str().is_some_and(|p| !p.contains(':'))
}

/// The `[sandbox.roots] source_roots` entries that let Symbiont's read-only
/// file tools (`list_files`, `grep_files`, `read_file`) see the vaults:
/// `"<vault>:/workspace/notes/<name>:ro"`, one per shareable vault.
pub fn sandbox_roots(vaults: &[Vault]) -> Vec<String> {
    let mut taken: Vec<String> = Vec::new();
    let mut roots = Vec::new();
    for vault in vaults.iter().filter(|vault| shareable(vault)) {
        let base: String = vault
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let base = if base.trim_matches('_').is_empty() {
            "vault".to_string()
        } else {
            base
        };
        let mut name = base.clone();
        let mut n = 2;
        while taken.contains(&name) {
            name = format!("{base}-{n}");
            n += 1;
        }
        roots.push(format!(
            "{}:{SANDBOX_FOLDER}/{name}:ro",
            vault.path.display()
        ));
        taken.push(name);
    }
    roots
}

/// Whether `entry` is a `source_roots` entry that AlwaysBot manages.
pub fn is_sandbox_root(entry: &str) -> bool {
    entry
        .split(':')
        .nth(1)
        .is_some_and(|dest| dest.starts_with(&format!("{SANDBOX_FOLDER}/")))
}

/// `text` on one line, without control characters or escape sequences.
fn one_line(text: &str) -> String {
    crate::text::clean_controls(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn append(path: &Path, header: &str, line: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let is_new = !path.exists();
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    if is_new {
        file.write_all(header.as_bytes())?;
    }
    file.write_all(line.as_bytes())
}

/// Appends a remembered fact to `AlwaysBot/Memory.md` in the vault.
pub fn write_fact(vault: &Vault, fact: &str, today: NaiveDate) -> std::io::Result<()> {
    let path = vault.path.join(BOT_FOLDER).join("Memory.md");
    append(
        &path,
        "# Memory\n\nThings your bot was asked to remember. Edit freely.\n\n",
        &format!("- {} ({today})\n", one_line(fact)),
    )
}

/// Adds a song, an album or an artist to `AlwaysBot/Music.md` in the vault.
/// Returns false when it is there already.
pub fn write_music(vault: &Vault, line: &str, today: NaiveDate) -> std::io::Result<bool> {
    let path = vault.path.join(BOT_FOLDER).join("Music.md");
    let line = one_line(line);
    let there = match fs::read_to_string(&path) {
        Ok(text) => text
            .lines()
            .filter_map(|old| old.strip_prefix("- ")?.rsplit_once(" ("))
            .any(|(old, _)| old == line),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    if !there {
        append(
            &path,
            "# Music\n\nSongs, albums and artists you kept. Edit freely.\n\n",
            &format!("- {line} ({today})\n"),
        )?;
    }
    Ok(!there)
}

/// Saves an Info Sheet as a note of its own in the vault's `AlwaysBot/Sheets`
/// folder, named after the day and its title. A sheet saved twice on one day
/// gets a number rather than replacing the first. Returns the note's path.
pub fn write_sheet(
    vault: &Vault,
    title: &str,
    text: &str,
    today: NaiveDate,
) -> std::io::Result<PathBuf> {
    write_page(vault, "Sheets", title, text, today)
}

/// Saves something handed to the bot as a note in the vault's
/// `AlwaysBot/Inbox` folder. Returns the note's path.
pub fn write_inbox(
    vault: &Vault,
    title: &str,
    text: &str,
    today: NaiveDate,
) -> std::io::Result<PathBuf> {
    write_page(vault, "Inbox", title, text, today)
}

/// Saves a note the user asked for ("save this as a note") in the vault's
/// `AlwaysBot/Notes` folder. Returns the note's path.
pub fn write_note(
    vault: &Vault,
    title: &str,
    text: &str,
    today: NaiveDate,
) -> std::io::Result<PathBuf> {
    write_page(vault, "Notes", title, text, today)
}

/// A note of its own in `AlwaysBot/<folder>`, named after the day and its
/// title, never replacing one that is there.
fn write_page(
    vault: &Vault,
    folder: &str,
    title: &str,
    text: &str,
    today: NaiveDate,
) -> std::io::Result<PathBuf> {
    let folder = vault.path.join(BOT_FOLDER).join(folder);
    fs::create_dir_all(&folder)?;
    let name = file_name(title);
    let mut path = folder.join(format!("{today} {name}.md"));
    let mut n = 2;
    while path.exists() {
        path = folder.join(format!("{today} {name} {n}.md"));
        n += 1;
    }
    let body = format!("# {}\n\n{}\n", one_line(title), text.trim());
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    file.write_all(body.as_bytes())?;
    Ok(path)
}

/// A title as a file name: letters, digits, spaces and a few marks, at most
/// 60 characters, never empty and never a path.
fn file_name(title: &str) -> String {
    let kept: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '(' | ')' | ',') {
                c
            } else {
                ' '
            }
        })
        .collect();
    let name: String = one_line(&kept).chars().take(60).collect();
    let name = name.trim().to_string();
    if name.is_empty() {
        "Info Sheet".to_string()
    } else {
        name
    }
}

/// Removes a fact written by [`write_fact`] from the vault's `Memory.md`.
/// Returns whether a line was removed.
pub fn remove_fact(vault: &Vault, fact: &str) -> std::io::Result<bool> {
    let path = vault.path.join(BOT_FOLDER).join("Memory.md");
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    let prefix = format!("- {} (", one_line(fact));
    let kept: Vec<&str> = text
        .lines()
        .filter(|line| !line.starts_with(&prefix))
        .collect();
    if kept.len() == text.lines().count() {
        return Ok(false);
    }
    crate::private::replace(&path, format!("{}\n", kept.join("\n")))?;
    Ok(true)
}

/// Whether the vault's `Memory.md` still lists `fact`.
pub fn mirror_has_fact(vault: &Vault, fact: &str) -> bool {
    let path = vault.path.join(BOT_FOLDER).join("Memory.md");
    let prefix = format!("- {} (", one_line(fact));
    fs::read_to_string(path).is_ok_and(|text| text.lines().any(|line| line.starts_with(&prefix)))
}

/// The bot's own `Memory.md` in the vault.
pub fn mirror_file(vault: &Vault) -> PathBuf {
    vault.path.join(BOT_FOLDER).join("Memory.md")
}

/// Goes through the summaries in the vault's `AlwaysBot/Journal/` files.
/// `rewrite` gets each summary and returns `None` to keep it, `Some(None)`
/// to drop it or `Some(Some(text))` to replace it. Files are only changed
/// when `apply` is set. Returns each file that has (or would have) changed
/// lines and how many.
pub fn rewrite_journal(
    vault: &Vault,
    apply: bool,
    rewrite: impl Fn(&str) -> Option<Option<String>>,
) -> std::io::Result<Vec<(PathBuf, usize)>> {
    let folder = vault.path.join(BOT_FOLDER).join("Journal");
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md") && path.is_file())
        .collect();
    files.sort();
    let mut changed = Vec::new();
    for path in files {
        let text = fs::read_to_string(&path)?;
        let mut count = 0;
        let mut kept = Vec::new();
        for line in text.lines() {
            let rewritten = line.strip_prefix("- ").and_then(&rewrite);
            match rewritten {
                None => kept.push(line.to_string()),
                Some(None) => count += 1,
                Some(Some(new)) => {
                    count += 1;
                    kept.push(format!("- {}", one_line(&new)));
                }
            }
        }
        if count > 0 {
            if apply {
                crate::private::replace(&path, format!("{}\n", kept.join("\n")))?;
            }
            changed.push((path, count));
        }
    }
    Ok(changed)
}

/// Appends a session summary to `AlwaysBot/Journal/<date>.md` in the vault.
pub fn write_summary(vault: &Vault, summary: &str, today: NaiveDate) -> std::io::Result<()> {
    let path = vault
        .path
        .join(BOT_FOLDER)
        .join("Journal")
        .join(format!("{today}.md"));
    append(
        &path,
        &format!("# {today}\n\n"),
        &format!("- {}\n", one_line(summary)),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_sheet_is_saved_as_its_own_note_and_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault {
            path: dir.path().to_path_buf(),
            write: true,
        };
        let day = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        let first = write_sheet(&vault, "../Backup: plan/*", "- one\n- two\n", day).unwrap();
        assert_eq!(
            first,
            dir.path()
                .join("AlwaysBot/Sheets/2026-12-07 Backup plan.md")
        );
        assert_eq!(
            std::fs::read_to_string(&first).unwrap(),
            "# ../Backup: plan/*\n\n- one\n- two\n"
        );
        let second = write_sheet(&vault, "Backup plan", "again", day).unwrap();
        assert!(second.ends_with("2026-12-07 Backup plan 2.md"));
        let blank = write_sheet(&vault, "///", "x", day).unwrap();
        assert!(blank.ends_with("2026-12-07 Info Sheet.md"));
    }

    use super::*;

    fn vault(write: bool) -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault {
            path: dir.path().to_path_buf(),
            write,
        };
        (dir, vault)
    }

    fn note(vault: &Vault, name: &str, text: &str) {
        let path = vault.path.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 5).unwrap()
    }

    #[test]
    fn picks_search_terms() {
        assert_eq!(
            terms("What did I write about the Sourdough starter?"),
            ["sourdough", "starter", "write"]
        );
        assert!(terms("how are you").is_empty());
    }

    #[test]
    fn finds_the_matching_note_and_paragraph() {
        let (_dir, vault) = vault(false);
        note(
            &vault,
            "Recipes/Sourdough.md",
            "---\ntags: [baking]\n---\n# Sourdough\n\nIntro text.\n\nFeed the starter every 12 hours with equal parts flour and water.\n\nBake at 230 degrees.",
        );
        note(&vault, "Projects/Garden.md", "Plant tomatoes in May.");
        note(
            &vault,
            "Daily/2026-12-01.md",
            "Bought flour for the starter.",
        );

        let found = search(
            &[vault],
            "how often do I feed my sourdough starter?",
            2,
            200,
        );
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].title, "Sourdough");
        assert_eq!(found[0].path, Path::new("Recipes/Sourdough.md"));
        assert!(found[0].text.starts_with("Feed the starter every 12 hours"));
        assert!(!found[0].text.contains("tags:"));
        assert_eq!(found[1].title, "2026-12-01");
    }

    #[test]
    fn a_title_match_alone_still_returns_some_text() {
        let (_dir, vault) = vault(false);
        note(
            &vault,
            "Passport.md",
            "Expires in March 2031.\n\nKept in the top drawer.",
        );
        let found = search(&[vault], "passport", 3, 200);
        assert_eq!(found[0].text, "Expires in March 2031.");
    }

    #[test]
    fn skips_hidden_folders_other_files_and_its_own_folder() {
        let (_dir, vault) = vault(false);
        note(&vault, ".obsidian/workspace.md", "zebra");
        note(&vault, "image.png", "zebra");
        note(&vault, "AlwaysBot/Memory.md", "- zebra");
        note(&vault, "Animals.md", "The zebra has stripes.");
        note(&vault, "Nested/AlwaysBot/Notes.md", "zebra crossing");
        let found = search(&[vault], "zebra", 10, 200);
        let titles: Vec<_> = found.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["Animals", "Notes"]);
    }

    #[test]
    fn no_match_no_terms_or_missing_vault_gives_nothing() {
        let (_dir, vault) = vault(false);
        note(&vault, "A.md", "apples");
        assert!(search(std::slice::from_ref(&vault), "bananas", 3, 200).is_empty());
        assert!(search(std::slice::from_ref(&vault), "how are you", 3, 200).is_empty());
        assert!(search(std::slice::from_ref(&vault), "apples", 0, 200).is_empty());
        let missing = Vault {
            path: PathBuf::from("/no/such/vault"),
            write: false,
        };
        assert!(search(&[missing], "apples", 3, 200).is_empty());
    }

    #[test]
    fn long_excerpts_are_cut_on_a_word() {
        let (_dir, vault) = vault(false);
        note(&vault, "Long.md", &"lighthouse keeper ".repeat(100));
        let found = search(&[vault], "lighthouse", 1, 50);
        assert!(found[0].text.chars().count() <= 51);
        assert!(found[0].text.ends_with('…'));
        assert!(!found[0].text.contains("keep…"));
    }

    #[test]
    fn writes_facts_and_summaries_as_markdown() {
        let (_dir, vault) = vault(true);
        write_fact(&vault, "likes\ngreen tea", day()).unwrap();
        write_fact(&vault, "has a dog called Rex", day()).unwrap();
        let memory = fs::read_to_string(vault.path.join("AlwaysBot/Memory.md")).unwrap();
        assert!(memory.starts_with("# Memory\n"));
        assert!(memory
            .ends_with("- likes green tea (2026-12-05)\n- has a dog called Rex (2026-12-05)\n"));
        assert_eq!(memory.matches("# Memory").count(), 1);

        assert!(remove_fact(&vault, "likes green tea").unwrap());
        assert!(!remove_fact(&vault, "likes green tea").unwrap());
        let memory = fs::read_to_string(vault.path.join("AlwaysBot/Memory.md")).unwrap();
        assert!(!memory.contains("green tea"));
        assert!(memory.ends_with("- has a dog called Rex (2026-12-05)\n"));

        write_summary(&vault, "Talked about tea.", day()).unwrap();
        let journal =
            fs::read_to_string(vault.path.join("AlwaysBot/Journal/2026-12-05.md")).unwrap();
        assert_eq!(journal, "# 2026-12-05\n\n- Talked about tea.\n");
    }

    #[test]
    fn removing_a_fact_from_a_vault_without_memory_is_a_no_op() {
        let (_dir, vault) = vault(true);
        assert!(!remove_fact(&vault, "anything").unwrap());
    }

    #[test]
    fn front_matter_is_stripped_only_when_closed() {
        assert_eq!(strip_front_matter("---\na: 1\n---\nBody"), "Body");
        assert_eq!(
            strip_front_matter("--- not front matter"),
            "--- not front matter"
        );
        assert_eq!(strip_front_matter("Plain"), "Plain");
    }

    #[test]
    fn reports_whether_a_vault_can_be_read() {
        let (dir, vault) = vault(false);
        assert_eq!(
            access(&vault),
            Access::Readable {
                notes: 0,
                capped: false
            }
        );
        note(&vault, "A.md", "apples");
        note(&vault, "Sub/B.md", "bananas");
        note(&vault, "AlwaysBot/Memory.md", "- not counted");
        assert_eq!(
            access(&vault),
            Access::Readable {
                notes: 2,
                capped: false
            }
        );

        let file = Vault {
            path: dir.path().join("A.md"),
            write: false,
        };
        assert!(matches!(access(&file), Access::Unreadable(_)));
        let missing = Vault {
            path: dir.path().join("gone"),
            write: false,
        };
        assert_eq!(access(&missing), Access::Missing);
    }

    #[test]
    fn a_folder_inside_another_vault_does_not_count_its_notes_twice() {
        let (dir, outer) = vault(false);
        note(&outer, "bread recipes.md", "sourdough starter");
        note(&outer, "sub dir/bread recipes.md", "more sourdough");
        note(
            &outer,
            "sub dir/AlwaysBot/Memory.md",
            "- sourdough (2026-12-07)",
        );
        note(&outer, "plain.md", "nothing here");
        // The same folder under a second name, and one inside it.
        let inner = Vault {
            path: dir.path().join("sub dir/../sub dir"),
            write: true,
        };
        let index_dir = tempfile::tempdir().unwrap();
        let index = index_dir.path().join("notes.db");
        for index in [None, Some(index.as_path())] {
            for vaults in [
                vec![outer.clone(), inner.clone()],
                vec![inner.clone(), outer.clone()],
            ] {
                let found = look_up_in(index, &vaults, "sourdough", 5, 200, 10);
                assert_eq!(found.shelf.notes, 3, "{vaults:?}");
                assert_eq!(found.shelf.recent.len(), 3);
                assert_eq!(found.excerpts.len(), 2, "{:?}", found.excerpts);
                let mut real_paths: Vec<PathBuf> = found
                    .excerpts
                    .iter()
                    .map(|e| fs::canonicalize(e.vault.join(&e.path)).unwrap())
                    .collect();
                real_paths.dedup();
                assert_eq!(real_paths.len(), 2);
            }
        }
    }

    #[test]
    fn overlapping_folders_are_found_by_real_location() {
        let (dir, outer) = vault(false);
        fs::create_dir_all(dir.path().join("sub dir/deeper")).unwrap();
        fs::create_dir_all(dir.path().join("subway")).unwrap();
        let vaults = std::slice::from_ref(&outer);
        assert_eq!(
            overlap(&dir.path().join("sub dir/../sub dir"), vaults),
            Some(Overlap::Inside(outer.path.clone()))
        );
        // Same folder: no overlap; a sibling with a longer name neither.
        assert_eq!(overlap(&dir.path().join("."), vaults), None);
        let inner = [Vault {
            path: dir.path().join("sub dir"),
            write: false,
        }];
        assert_eq!(overlap(&dir.path().join("subway"), &inner), None);
        assert_eq!(
            overlap(dir.path(), &inner),
            Some(Overlap::Contains(inner[0].path.clone()))
        );
        assert_eq!(
            overlap(&dir.path().join("sub dir/deeper"), &inner),
            Some(Overlap::Inside(inner[0].path.clone()))
        );
    }

    #[test]
    fn look_up_describes_the_shelf_even_without_a_match() {
        let (dir, vault) = vault(true);
        note(&vault, "Old.md", "apples");
        note(&vault, "New.md", "bananas");
        let old = fs::File::options()
            .write(true)
            .open(vault.path.join("Old.md"))
            .unwrap();
        old.set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000))
            .unwrap();
        let missing = Vault {
            path: dir.path().join("gone"),
            write: false,
        };

        let found = look_up(&[vault.clone(), missing], "can you see my data", 3, 200, 5);
        assert!(found.excerpts.is_empty());
        assert_eq!(
            found.shelf,
            Shelf {
                folders: 2,
                readable: 1,
                notes: 2,
                capped: false,
                recent: vec!["New".to_string(), "Old".to_string()],
                writes: true,
            }
        );

        let found = look_up(std::slice::from_ref(&vault), "bananas", 3, 200, 1);
        assert_eq!(found.excerpts[0].title, "New");
        assert_eq!(found.shelf.recent, ["New"]);
    }

    #[cfg(unix)]
    #[test]
    fn vaults_become_read_only_sandbox_roots_with_their_own_names() {
        let vaults = [
            Vault {
                path: PathBuf::from("/home/sam/Documents/obsidian-jnotes"),
                write: true,
            },
            Vault {
                path: PathBuf::from("/srv/wiki/obsidian-jnotes"),
                write: false,
            },
            Vault {
                path: PathBuf::from("/home/sam/My Notes"),
                write: false,
            },
            Vault {
                path: PathBuf::from("/home/sam/odd:name"),
                write: false,
            },
            Vault {
                path: PathBuf::from("relative"),
                write: false,
            },
        ];
        let roots = sandbox_roots(&vaults);
        assert_eq!(
            roots,
            [
                "/home/sam/Documents/obsidian-jnotes:/workspace/notes/obsidian-jnotes:ro",
                "/srv/wiki/obsidian-jnotes:/workspace/notes/obsidian-jnotes-2:ro",
                "/home/sam/My Notes:/workspace/notes/My_Notes:ro",
            ]
        );
        assert!(roots.iter().all(|root| is_sandbox_root(root)));
        assert!(!is_sandbox_root("/home/sam/project:/workspace:ro"));
        assert!(!is_sandbox_root("/x:/workspace/notesy:ro"));
        assert!(!shareable(&vaults[3]));

        let hidden = [Vault {
            path: PathBuf::from("/home/sam/.notes"),
            write: false,
        }];
        assert_eq!(
            sandbox_roots(&hidden),
            ["/home/sam/.notes:/workspace/notes/_notes:ro"]
        );
    }
    #[test]
    fn finds_the_nearest_heading_above_a_match() {
        let body = "Intro line.\n\n# Bread\n\nAbout bread.\n\n## Feeding ##\n\nFeed it.\n\n\
                    ```\n# not a heading\n```\n\nStill feeding.\n\nPlain\n=====\n\nUnder plain.\n\n#tag line";
        let at = |text: &str| body.find(text).unwrap();
        assert_eq!(heading_above(body, at("Intro")), None);
        assert_eq!(heading_above(body, at("About")).as_deref(), Some("Bread"));
        assert_eq!(
            heading_above(body, at("Feed it")).as_deref(),
            Some("Feeding")
        );
        assert_eq!(heading_above(body, at("Still")).as_deref(), Some("Feeding"));
        assert_eq!(heading_above(body, at("Under")).as_deref(), Some("Plain"));
        assert_eq!(heading_above(body, at("#tag")).as_deref(), Some("Plain"));
        // A match on the heading's own line belongs to it.
        assert_eq!(heading_above(body, at("Bread")).as_deref(), Some("Bread"));
        assert_eq!(
            heading_above(body, body.len() + 5).as_deref(),
            Some("Plain")
        );
        assert_eq!(heading_text("####### seven"), None);
        assert_eq!(heading_text("#"), None);
    }

    #[test]
    fn excerpts_carry_their_vault_and_heading() {
        let (_dir, vault) = vault(false);
        note(
            &vault,
            "Bread.md",
            "# Bread\n\nIntro.\n\n## Feeding\n\nFeed the starter daily.",
        );
        let found = search(std::slice::from_ref(&vault), "starter", 1, 200);
        assert_eq!(found[0].heading.as_deref(), Some("Feeding"));
        assert_eq!(found[0].vault, vault.path);
        // A heading that only repeats the title is left out.
        let found = search(std::slice::from_ref(&vault), "intro", 1, 200);
        assert_eq!(found[0].heading, None);
    }

    #[test]
    fn music_is_kept_once() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault {
            path: dir.path().to_path_buf(),
            write: true,
        };
        let day = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        let song = "Song: So What by Miles Davis";
        assert!(write_music(&vault, song, day).unwrap());
        assert!(!write_music(&vault, song, day.succ_opt().unwrap()).unwrap());
        assert!(write_music(&vault, "Artist: Miles\n# Davis", day).unwrap());
        let text = fs::read_to_string(dir.path().join(BOT_FOLDER).join("Music.md")).unwrap();
        assert!(text.ends_with(
            "- Song: So What by Miles Davis (2026-12-28)\n- Artist: Miles # Davis (2026-12-28)\n"
        ));
    }
}
