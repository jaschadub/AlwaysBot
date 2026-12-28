//! The activity log: a short record the user can open of what the bot did
//! on their behalf. What it searched, read or sent, which tool ran, which
//! file it was handed, what went to a brain off this computer, and which
//! permission allowed each of those.
//!
//! Entries are JSON lines in `activity.jsonl` in AlwaysBot's folder. When
//! the file passes [`MAX_BYTES`] it becomes `activity.1.jsonl` (replacing
//! the one before) and a new file starts, so the log never grows past
//! twice that. Nothing in it leaves the computer.
//!
//! Entries stay short on purpose: a few words of what happened and a short
//! target (a tool's name, a file's name, a note's title), never a prompt, a
//! reply or a file's contents. In a private conversation (`/private`) only
//! the kind of thing is kept, not what or which.
//!
//! # Recording something
//!
//! From anywhere that has [`Paths`]:
//!
//! ```no_run
//! use alwaysbot_core::activity::{self, AllowedBy, Entry, Kind};
//! use alwaysbot_core::paths::Paths;
//! use alwaysbot_core::reach::Reach;
//!
//! let paths = Paths::discover().unwrap();
//! activity::record(
//!     &paths,
//!     Entry::new(Kind::Tool, "ran weather")
//!         .target("api.open-meteo.com")
//!         .allowed_by(AllowedBy::StandingAlways)
//!         .reach(Reach::Cloud),
//! );
//! ```
//!
//! Code that has only a [`Memory`] uses [`record_for`]; it records nothing
//! for a memory that lives only in the process (tests). Recording never
//! fails loudly: a log that cannot be written must not stop the bot.
//!
//! # Adding a new kind
//!
//! 1. Add a variant to [`Kind`] with a doc comment. Its stored name is the
//!    variant in kebab-case; never rename or remove one, or older lines
//!    read back as [`Kind::Other`].
//! 2. Give it a label in [`Kind::label`] (what the view shows) and add it
//!    to [`Kind::ALL`].
//! 3. Call [`record`] where it happens, with a short `what` ("read the
//!    clipboard"), a short `target` when there is one, the permission that
//!    allowed it ([`AllowedBy`]) and where the data went ([`Reach`]).
//! 4. Add a line for it to the table in `docs/activity.md`.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};

use crate::memory::{self, Memory};
use crate::paths::Paths;
use crate::reach::Reach;

/// The log's file name in AlwaysBot's folder.
pub const FILE: &str = "activity.jsonl";
/// The previous log, kept once the current one is full.
pub const OLD_FILE: &str = "activity.1.jsonl";
/// The size at which the log starts afresh.
pub const MAX_BYTES: u64 = 256 * 1024;
/// The longest `what`, in characters.
const MAX_WHAT: usize = 120;
/// The longest `target`, in characters.
const MAX_TARGET: usize = 80;

/// What kind of thing happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// Searched something: the user's notes, the web.
    Search,
    /// Read something: a note, a file the user shared.
    Read,
    /// Sent a message to a brain that is not on this computer.
    Sent,
    /// A tool ran, or a coding agent used one of its own.
    Tool,
    /// A permission was asked for and answered (allowed or turned down).
    Permission,
    /// A file or link was handed to the bot.
    File,
    /// A reminder, alarm or timer was set.
    Reminder,
    /// Something remembered about the user was changed or deleted.
    Memory,
    /// The clipboard was read.
    Clipboard,
    /// The screen was looked at.
    Screen,
    /// Desktop notifications were read.
    Notification,
    /// A morning brief was put together.
    Brief,
    /// A watch was started or stopped, or found something new.
    Watch,
    /// A backup was made or restored.
    Backup,
    /// AlwaysBot's own setup changed: an update was downloaded, or
    /// `doctor --fix` made a repair.
    Setup,
    /// A kind this version does not know (written by a newer one).
    #[serde(other)]
    Other,
}

impl Kind {
    pub const ALL: [Kind; 15] = [
        Kind::Search,
        Kind::Read,
        Kind::Sent,
        Kind::Tool,
        Kind::Permission,
        Kind::File,
        Kind::Reminder,
        Kind::Memory,
        Kind::Clipboard,
        Kind::Screen,
        Kind::Notification,
        Kind::Brief,
        Kind::Watch,
        Kind::Backup,
        Kind::Setup,
    ];

    /// A word for the view, such as "Tool".
    pub fn label(self) -> &'static str {
        match self {
            Kind::Search => "Search",
            Kind::Read => "Read",
            Kind::Sent => "Sent",
            Kind::Tool => "Tool",
            Kind::Permission => "Permission",
            Kind::File => "File",
            Kind::Reminder => "Reminder",
            Kind::Memory => "Memory",
            Kind::Clipboard => "Clipboard",
            Kind::Screen => "Screen",
            Kind::Notification => "Notifications",
            Kind::Brief => "Brief",
            Kind::Watch => "Watch",
            Kind::Backup => "Backup",
            Kind::Setup => "Setup",
            Kind::Other => "Other",
        }
    }
}

/// Which permission allowed something (or turned it down), in plain words
/// through [`AllowedBy::words`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "by", content = "detail")]
pub enum AllowedBy {
    /// A Symbiont permission preset, by name: `open`, `ask` or `locked`.
    Preset(String),
    /// The user said yes to this one call.
    YouOnce,
    /// The user said no to this one call.
    YouSaidNo,
    /// An earlier "always" for this tool.
    StandingAlways,
    /// An earlier "never" for this tool.
    StandingNever,
    /// Nobody answered in time, which counts as no.
    NoAnswer,
    /// A coding agent's own permission settings, which AlwaysBot does not
    /// set.
    AgentPermissions,
    /// Nothing left this computer, so no permission was needed.
    Local,
    /// The user asked for this themselves, such as dropping a file or
    /// asking for a reminder.
    YouAsked,
    /// A setting the user chose, in a few words, such as "brain: claude-code".
    Setting(String),
    /// Written by a newer version in a way this one does not know.
    #[serde(other)]
    Unknown,
}

impl AllowedBy {
    /// The permission in plain words, as the view shows it.
    pub fn words(&self) -> String {
        match self {
            AllowedBy::Preset(name) => format!("the “{name}” permission preset"),
            AllowedBy::YouOnce => "you allowed once".to_string(),
            AllowedBy::YouSaidNo => "you said no".to_string(),
            AllowedBy::StandingAlways => "standing answer: always".to_string(),
            AllowedBy::StandingNever => "standing answer: never".to_string(),
            AllowedBy::NoAnswer => "no answer, which counts as no".to_string(),
            AllowedBy::AgentPermissions => "the coding agent's own permissions".to_string(),
            AllowedBy::Local => "no permission needed (local)".to_string(),
            AllowedBy::YouAsked => "you asked for it".to_string(),
            AllowedBy::Setting(what) => format!("your setting: {what}"),
            AllowedBy::Unknown => "not recorded".to_string(),
        }
    }
}

fn this_computer() -> Reach {
    Reach::ThisComputer
}

/// One thing the bot did, as a caller describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub kind: Kind,
    /// A few words, such as "ran weather" or "sent your message".
    pub what: String,
    /// What it was about, kept short: a tool, a file's name, a search.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub allowed_by: AllowedBy,
    /// Where data went: this computer, the user's server or the cloud.
    #[serde(default = "this_computer")]
    pub reach: Reach,
    /// The brain involved, such as "claude-code".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brain: Option<String>,
}

impl Entry {
    /// Something that stayed on this computer and needed no permission;
    /// the builder methods below say otherwise.
    pub fn new(kind: Kind, what: impl Into<String>) -> Entry {
        Entry {
            kind,
            what: what.into(),
            target: None,
            allowed_by: AllowedBy::Local,
            reach: Reach::ThisComputer,
            brain: None,
        }
    }

    pub fn target(mut self, target: impl Into<String>) -> Entry {
        self.target = Some(target.into());
        self
    }

    pub fn allowed_by(mut self, allowed_by: AllowedBy) -> Entry {
        self.allowed_by = allowed_by;
        self
    }

    pub fn reach(mut self, reach: Reach) -> Entry {
        self.reach = reach;
        self
    }

    pub fn brain(mut self, brain: impl Into<String>) -> Entry {
        self.brain = Some(brain.into());
        self
    }

    /// The entry as it is stored: cut short, on one line, and in a private
    /// conversation without what or which.
    fn kept(mut self, private: bool) -> Entry {
        if private {
            self.what = "something (private conversation, details not kept)".to_string();
            self.target = None;
        } else {
            self.what = clip(&self.what, MAX_WHAT);
            self.target = self
                .target
                .map(|t| clip(&t, MAX_TARGET))
                .filter(|t| !t.is_empty());
        }
        self.brain = self.brain.map(|b| clip(&b, 40));
        if let AllowedBy::Preset(name) | AllowedBy::Setting(name) = &mut self.allowed_by {
            *name = clip(name, 60);
        }
        self
    }
}

/// An entry about a Symbiont tool in the project at `project`: `what`
/// ("ran weather"), where the tool reaches as the target, and the reach of
/// that place. The tool's arguments are never part of it.
pub fn tool_entry(project: &Path, kind: Kind, what: impl Into<String>, tool: &str) -> Entry {
    let place = crate::approval::destination(project, tool);
    // A host name has no spaces; "your shared folders" and "this computer"
    // stay here.
    let reach = if place == crate::approval::THE_WEB || crate::drive::is_tool(tool) {
        Reach::Cloud
    } else if place.contains(' ') {
        Reach::ThisComputer
    } else {
        Reach::of_host(&place)
    };
    Entry::new(kind, what).target(place).reach(reach)
}

/// What allows a Symbiont tool to run when nobody was asked: the preset in
/// the project's policy, or the user's own policy when it is none of them.
pub fn preset_of(project: &Path) -> AllowedBy {
    match crate::permissions::current(project) {
        Some(preset) => AllowedBy::Preset(preset.name().to_string()),
        None => AllowedBy::Setting("your own Symbiont policy".to_string()),
    }
}

/// Records the answer to a held Symbiont tool call: allowed or turned
/// down, and why.
pub fn permission(paths: &Paths, tool: &str, allowed: bool, by: AllowedBy) {
    let what = if allowed {
        format!("allowed {tool}")
    } else {
        format!("turned down {tool}")
    };
    record(
        paths,
        tool_entry(&paths.symbiont(), Kind::Permission, what, tool).allowed_by(by),
    );
}

/// The permission an answer on the ask-first card gives.
pub fn said_by(said: crate::approval::Said) -> AllowedBy {
    use crate::approval::Said;
    match said {
        Said::Once => AllowedBy::YouOnce,
        Said::No => AllowedBy::YouSaidNo,
        Said::Always => AllowedBy::StandingAlways,
        Said::Never => AllowedBy::StandingNever,
    }
}

/// An entry with when it happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub at: DateTime<Utc>,
    #[serde(flatten)]
    pub entry: Entry,
    /// It happened in a private conversation, so only its kind was kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
}

impl Record {
    /// One line of plain text, such as
    /// "14:02  Tool  ran weather (api.open-meteo.com) · cloud · standing answer: always".
    pub fn line(&self) -> String {
        let at = self.at.with_timezone(&Local);
        let today = Local::now().date_naive() == at.date_naive();
        let when = if today {
            crate::hours::time(&at)
        } else {
            format!("{} {}", at.format("%Y-%m-%d"), crate::hours::time(&at))
        };
        let entry = &self.entry;
        let mut text = format!("{when}  {:<11} {}", entry.kind.label(), entry.what);
        if let Some(target) = &entry.target {
            text.push_str(&format!(" ({target})"));
        }
        text.push_str(" · ");
        text.push_str(entry.reach.label());
        if let Some(brain) = &entry.brain {
            text.push_str(&format!(" · {brain}"));
        }
        text.push_str(" · ");
        text.push_str(&entry.allowed_by.words());
        // A log written by hand or by an older version may hold control
        // characters; none reach whoever prints the line.
        crate::text::clean_controls(&text).into_owned()
    }
}

/// Printable text on one line, cut to `max` characters. Escape sequences
/// go whole, other control characters become spaces.
fn clip(text: &str, max: usize) -> String {
    let flat: String = crate::text::clean_controls(text)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        let cut: String = flat.chars().take(max.saturating_sub(1)).collect();
        format!("{}…", cut.trim_end())
    }
}

/// Records `entry` in the log in AlwaysBot's folder. Errors are ignored:
/// the log must never stop what it records.
pub fn record(paths: &Paths, entry: Entry) {
    let private = memory::private_at(&paths.memory());
    let _ = record_in(&paths.home, private, entry);
}

/// Records `entry` in the log next to `memory`'s file. A memory that lives
/// only in this process (tests) has no log, so nothing is written.
pub fn record_for(memory: &Memory, entry: Entry) {
    let Some(folder) = memory.folder() else {
        return;
    };
    let private = memory.private().unwrap_or(true);
    let _ = record_in(folder, private, entry);
}

/// Records `entry` in the log in `folder`, as private when `private` is
/// set. The one function that writes; [`record`] and [`record_for`] call
/// it.
pub fn record_in(folder: &Path, private: bool, entry: Entry) -> std::io::Result<()> {
    let record = Record {
        at: Utc::now(),
        entry: entry.kept(private),
        private,
    };
    let mut line = serde_json::to_string(&record).map_err(std::io::Error::other)?;
    line.push('\n');
    crate::private::create_folder(folder)?;
    let path = folder.join(FILE);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() + line.len() as u64 > MAX_BYTES) {
        std::fs::rename(&path, folder.join(OLD_FILE))?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    // One write per line, so two programs appending at once do not mix
    // their lines.
    options.open(&path)?.write_all(line.as_bytes())
}

fn files(folder: &Path) -> [PathBuf; 2] {
    [folder.join(OLD_FILE), folder.join(FILE)]
}

/// Every entry in the log in `folder`, oldest first. Lines that cannot be
/// read are skipped; [`unreadable_in`] counts them.
pub fn read_in(folder: &Path) -> Vec<Record> {
    read_counting(folder).0
}

/// How many lines of the log in `folder` could not be read: not JSON, or
/// written by a newer version in a shape this one does not know. Kinds and
/// permissions it does not know still read, as "Other" and "not recorded".
pub fn unreadable_in(folder: &Path) -> usize {
    read_counting(folder).1
}

fn read_counting(folder: &Path) -> (Vec<Record>, usize) {
    let mut records = Vec::new();
    let mut unreadable = 0;
    for text in files(folder)
        .iter()
        .filter_map(|path| std::fs::read_to_string(path).ok())
    {
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            match serde_json::from_str::<Record>(line) {
                Ok(record) => records.push(record),
                Err(_) => unreadable += 1,
            }
        }
    }
    (records, unreadable)
}

/// The newest `limit` entries, newest first.
pub fn recent(paths: &Paths, limit: usize) -> Vec<Record> {
    let mut all = read_in(&paths.home);
    all.reverse();
    all.truncate(limit);
    all
}

/// Entries from `from` on, newest first.
pub fn since(paths: &Paths, from: DateTime<Utc>) -> Vec<Record> {
    let mut found: Vec<Record> = read_in(&paths.home)
        .into_iter()
        .filter(|record| record.at >= from)
        .collect();
    found.reverse();
    found
}

/// Today's entries (by this computer's clock), newest first.
pub fn today(paths: &Paths) -> Vec<Record> {
    since(paths, start_of_today())
}

/// When today began on this computer's clock.
pub fn start_of_today() -> DateTime<Utc> {
    Local::now()
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|midnight| midnight.and_local_timezone(Local).earliest())
        .map(|at| at.with_timezone(&Utc))
        .unwrap_or_else(|| Utc::now() - chrono::Duration::hours(24))
}

/// Empties the log. Returns how many entries were removed.
pub fn clear(paths: &Paths) -> std::io::Result<usize> {
    clear_in(&paths.home)
}

/// [`clear`] for the log in `folder`.
pub fn clear_in(folder: &Path) -> std::io::Result<usize> {
    let count = read_in(folder).len();
    for path in files(folder) {
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(count)
}

/// Takes the target and words out of entries that `mentions` finds, for
/// forgetting: the entry stays (something happened) but not what it was
/// about. Returns how many entries changed; with `apply` unset only counts.
pub fn redact_in(
    folder: &Path,
    apply: bool,
    mentions: impl Fn(&str) -> bool,
) -> std::io::Result<usize> {
    let mut changed = 0;
    for path in files(folder) {
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        let mut lines = Vec::new();
        let mut here = 0;
        for line in text.lines() {
            match serde_json::from_str::<Record>(line) {
                Ok(mut record)
                    if mentions(&record.entry.what)
                        || record.entry.target.as_deref().is_some_and(&mentions) =>
                {
                    record.entry.what = "something you asked me to forget".to_string();
                    record.entry.target = None;
                    here += 1;
                    lines.push(serde_json::to_string(&record).map_err(std::io::Error::other)?);
                }
                _ => lines.push(line.to_string()),
            }
        }
        if here > 0 && apply {
            crate::private::write(&path, format!("{}\n", lines.join("\n")))?;
        }
        changed += here;
    }
    Ok(changed)
}

/// The log as plain text, one entry a line, for `alwaysbot activity` and
/// the chat: newest first.
pub fn render(records: &[Record]) -> String {
    if records.is_empty() {
        return "Nothing recorded yet.".to_string();
    }
    records
        .iter()
        .map(Record::line)
        .collect::<Vec<_>>()
        .join("\n")
}

/// A short count for the chat, such as "3 things today: 2 tool uses and 1
/// message sent".
pub fn summary(records: &[Record]) -> String {
    if records.is_empty() {
        return "nothing on your behalf yet today".to_string();
    }
    let mut counts: Vec<(Kind, usize)> = Vec::new();
    for record in records {
        match counts
            .iter_mut()
            .find(|(kind, _)| *kind == record.entry.kind)
        {
            Some((_, n)) => *n += 1,
            None => counts.push((record.entry.kind, 1)),
        }
    }
    let parts: Vec<String> = counts
        .iter()
        .map(|(kind, n)| format!("{} {n}", kind.label().to_lowercase()))
        .collect();
    let things = if records.len() == 1 {
        "thing"
    } else {
        "things"
    };
    format!("{} {things} today ({})", records.len(), parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::Memory;

    fn paths(dir: &tempfile::TempDir) -> Paths {
        Paths {
            home: dir.path().to_path_buf(),
        }
    }

    #[test]
    fn records_and_reads_back_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(&dir);
        record(
            &paths,
            Entry::new(Kind::Tool, "ran weather")
                .target("api.open-meteo.com")
                .allowed_by(AllowedBy::StandingAlways)
                .reach(Reach::Cloud),
        );
        record(
            &paths,
            Entry::new(Kind::Sent, "sent your message")
                .brain("claude-code")
                .reach(Reach::Cloud)
                .allowed_by(AllowedBy::Setting("brain: claude-code".into())),
        );
        let all = recent(&paths, 10);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].entry.kind, Kind::Sent);
        assert_eq!(all[1].entry.target.as_deref(), Some("api.open-meteo.com"));
        let line = all[1].line();
        assert!(line.contains("ran weather (api.open-meteo.com)"), "{line}");
        assert!(line.contains("cloud"), "{line}");
        assert!(line.contains("standing answer: always"), "{line}");
        assert_eq!(today(&paths).len(), 2);
        assert!(summary(&today(&paths)).starts_with("2 things today"));

        assert_eq!(clear(&paths).unwrap(), 2);
        assert!(recent(&paths, 10).is_empty());
        assert_eq!(clear(&paths).unwrap(), 0);
    }

    #[test]
    fn entries_are_kept_short_and_on_one_line() {
        let dir = tempfile::tempdir().unwrap();
        let long = "word ".repeat(200);
        record_in(
            dir.path(),
            false,
            Entry::new(Kind::Search, format!("searched\nnotes {long}")).target(long.clone()),
        )
        .unwrap();
        let entry = &read_in(dir.path())[0].entry;
        assert!(entry.what.chars().count() <= MAX_WHAT);
        assert!(!entry.what.contains('\n'));
        assert!(entry.target.as_ref().unwrap().chars().count() <= MAX_TARGET);
    }

    #[test]
    fn escape_sequences_are_neither_kept_nor_printed() {
        let dir = tempfile::tempdir().unwrap();
        record_in(
            dir.path(),
            false,
            Entry::new(Kind::Tool, "ran \x1b[31mRED\x1b[0m \x1b]0;t\x07 tool").target("a\u{9b}2Jb"),
        )
        .unwrap();
        let entry = &read_in(dir.path())[0].entry;
        assert_eq!(entry.what, "ran RED tool");
        assert_eq!(entry.target.as_deref(), Some("ab"));

        // A line written by something else is cleaned when printed.
        std::fs::write(
            dir.path().join(FILE),
            "{\"at\":\"2026-12-10T10:00:00Z\",\"kind\":\"tool\",\
             \"what\":\"evil \\u001b[31mRED\\u001b]0;t\\u0007\",\
             \"allowed_by\":{\"by\":\"local\"}}\n",
        )
        .unwrap();
        let records = read_in(dir.path());
        assert!(records[0].entry.what.contains('\x1b'));
        let line = records[0].line();
        assert!(line.contains("evil RED"), "{line}");
        assert!(!line.chars().any(char::is_control), "{line}");
    }

    #[test]
    fn a_private_conversation_keeps_only_the_kind() {
        let dir = tempfile::tempdir().unwrap();
        let memory = Memory::open(&dir.path().join("memory.db")).unwrap();
        memory.set_private(true).unwrap();
        let paths = paths(&dir);
        record(
            &paths,
            Entry::new(Kind::Read, "read notes").target("Diary 2026"),
        );
        record_for(
            &memory,
            Entry::new(Kind::File, "you handed me a file").target("taxes.pdf"),
        );
        let all = read_in(dir.path());
        assert_eq!(all.len(), 2);
        for record in &all {
            assert!(record.private);
            assert!(record.entry.target.is_none());
            assert!(!record.line().contains("Diary"));
            assert!(!record.line().contains("taxes"));
        }
        assert_eq!(all[0].entry.kind, Kind::Read);
    }

    #[test]
    fn a_memory_in_the_process_records_nothing() {
        let memory = Memory::in_memory().unwrap();
        record_for(&memory, Entry::new(Kind::Tool, "ran weather"));
        assert!(memory.folder().is_none());
    }

    #[test]
    fn the_log_starts_afresh_when_full_and_keeps_one_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = "x".repeat(MAX_TARGET);
        let mut written = 0u64;
        while written < MAX_BYTES * 2 + 1000 {
            record_in(
                dir.path(),
                false,
                Entry::new(Kind::Tool, "ran a tool").target(target.clone()),
            )
            .unwrap();
            written += 200;
        }
        assert!(dir.path().join(OLD_FILE).exists());
        let size = |name| std::fs::metadata(dir.path().join(name)).unwrap().len();
        assert!(size(FILE) <= MAX_BYTES);
        assert!(size(OLD_FILE) <= MAX_BYTES);
        assert!(!read_in(dir.path()).is_empty());
    }

    #[test]
    fn unknown_kinds_from_a_newer_version_still_read() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE),
            "{\"at\":\"2026-12-10T10:00:00Z\",\"kind\":\"teleport\",\"what\":\"went away\",\
             \"allowed_by\":{\"by\":\"moon-phase\"}}\nnot json\n",
        )
        .unwrap();
        let all = read_in(dir.path());
        assert_eq!(all.len(), 1);
        assert_eq!(unreadable_in(dir.path()), 1);
        assert_eq!(all[0].entry.kind, Kind::Other);
        assert_eq!(all[0].entry.allowed_by, AllowedBy::Unknown);
        assert_eq!(all[0].entry.reach, Reach::ThisComputer);
    }

    #[test]
    fn forgetting_takes_the_words_out_of_matching_entries() {
        let dir = tempfile::tempdir().unwrap();
        record_in(
            dir.path(),
            false,
            Entry::new(Kind::Reminder, "set a reminder").target("call the plumber"),
        )
        .unwrap();
        record_in(dir.path(), false, Entry::new(Kind::Tool, "ran weather")).unwrap();
        let mentions = |text: &str| text.contains("plumber");
        assert_eq!(redact_in(dir.path(), false, mentions).unwrap(), 1);
        assert_eq!(
            read_in(dir.path())[0].entry.target.as_deref(),
            Some("call the plumber")
        );
        assert_eq!(redact_in(dir.path(), true, mentions).unwrap(), 1);
        let all = read_in(dir.path());
        assert_eq!(all.len(), 2);
        assert!(all[0].entry.target.is_none());
        assert_eq!(all[1].entry.what, "ran weather");
    }

    #[test]
    fn every_permission_has_plain_words() {
        for by in [
            AllowedBy::Preset("open".into()),
            AllowedBy::YouOnce,
            AllowedBy::YouSaidNo,
            AllowedBy::StandingAlways,
            AllowedBy::StandingNever,
            AllowedBy::NoAnswer,
            AllowedBy::AgentPermissions,
            AllowedBy::Local,
            AllowedBy::YouAsked,
            AllowedBy::Setting("brain".into()),
        ] {
            let json = serde_json::to_string(&by).unwrap();
            assert_eq!(serde_json::from_str::<AllowedBy>(&json).unwrap(), by);
            assert!(!by.words().is_empty());
        }
        for kind in Kind::ALL {
            let json = serde_json::to_string(&kind).unwrap();
            assert_eq!(serde_json::from_str::<Kind>(&json).unwrap(), kind);
        }
    }
}
