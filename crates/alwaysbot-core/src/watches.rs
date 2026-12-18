//! Watches: saved rules that call a read-only tool now and then and say
//! when something new turns up, such as mail from one person.
//!
//! This file holds everything that needs no network: the saved list
//! (`watches.json`), understanding "alert me when mail arrives from Dana",
//! the answers to the confirming question, finding people in an address
//! book (vCard files) or in a mail tool's sender counts, picking the new
//! items out of a tool's answer, and the words of an alert. The calls
//! themselves are made in `alwaysbot-brain` (`watch.rs`) and the desktop
//! app runs the clock (`alwaysbot-desktop/src/watches.rs`).
//!
//! A check never asks a model: the tool's answer is compared with the keys
//! seen before. What a tool returns never reaches a brain, the journal or
//! memory; only the alert is shown, and it is spoken only when the user
//! asked for that.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::card;

/// The file, in AlwaysBot's folder.
pub const FILE: &str = "watches.json";
/// How often a watch looks, unless it says otherwise.
pub const DEFAULT_MINUTES: u32 = 5;
/// The shortest time between two looks.
pub const MIN_MINUTES: u32 = 2;
/// The longest time between two looks (a day).
pub const MAX_MINUTES: u32 = 24 * 60;
/// Most watches at once.
pub const MAX_WATCHES: usize = 50;
/// Keys of items already seen, kept per watch.
const MAX_SEEN: usize = 500;
/// Most alerts one look gives for one watch; more become one alert.
pub const MAX_ALERTS: usize = 3;
/// How many messages a mail check asks for.
pub const MAIL_LIMIT: u32 = 25;
/// How long a question about a new watch waits for its answer, in seconds.
pub const ASK_SECONDS: i64 = 180;
/// Most people offered when a name fits several.
pub const MAX_CHOICES: usize = 5;

/// One process changes the file at a time: the engine adds and removes,
/// the clock notes what it saw.
static FILE_LOCK: Mutex<()> = Mutex::new(());

/// What a watch looks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WatchKind {
    /// New mail from one address.
    Mail {
        /// The name the user said or the address book has, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        address: String,
    },
    /// Anything new in what a tool returns.
    Tool,
}

/// One saved watch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watch {
    pub id: u64,
    /// What it watches, in a few words, such as "mail from Dana".
    pub label: String,
    pub kind: WatchKind,
    /// The turned-on tool it calls, by its Symbiont name (`mcp_...`).
    pub tool: String,
    /// The fixed arguments, one JSON object as text.
    #[serde(default)]
    pub arguments: String,
    #[serde(default = "default_minutes")]
    pub every_minutes: u32,
    /// Say the alert out loud (only when nothing keeps the bot quiet).
    #[serde(default)]
    pub out_loud: bool,
    /// When it was saved, in seconds since 1970.
    pub created: i64,
    /// When it last looked.
    #[serde(default)]
    pub checked: Option<i64>,
    /// It has looked once: what was there then is not new.
    #[serde(default)]
    pub primed: bool,
    /// Keys of items seen, oldest first.
    #[serde(default)]
    pub seen: Vec<String>,
    /// Why the last look failed, until one works again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failing: Option<String>,
}

fn default_minutes() -> u32 {
    DEFAULT_MINUTES
}

impl Watch {
    /// A mail watch for `address` through the search tool `tool`, saved
    /// at `now`.
    pub fn mail(name: Option<&str>, address: &str, tool: &str, now: i64) -> Self {
        let address = address.trim().to_lowercase();
        let name = name
            .map(|n| card::plain(n, 60))
            .filter(|n| !n.is_empty() && !n.eq_ignore_ascii_case(&address));
        let label = match &name {
            Some(name) => format!("mail from {name}"),
            None => format!("mail from {address}"),
        };
        Self {
            id: 0,
            label,
            arguments: mail_arguments(&address, now),
            kind: WatchKind::Mail { name, address },
            tool: tool.to_string(),
            every_minutes: DEFAULT_MINUTES,
            out_loud: false,
            created: now,
            checked: None,
            primed: false,
            seen: Vec::new(),
            failing: None,
        }
    }

    /// Who the mail comes from, as the alert names them.
    pub fn sender(&self) -> Option<String> {
        match &self.kind {
            WatchKind::Mail { name, address } => Some(name.clone().unwrap_or(address.clone())),
            WatchKind::Tool => None,
        }
    }

    /// Whether it is time to look again at `now`.
    pub fn due(&self, now: i64) -> bool {
        match self.checked {
            None => true,
            Some(at) => {
                let every = i64::from(self.every_minutes.clamp(MIN_MINUTES, MAX_MINUTES)) * 60;
                // A clock set back counts as due, so a watch never stalls.
                now < at || now - at >= every
            }
        }
    }

    /// One line for a list: "1. mail from Dana (dana@example.com), every 5 min".
    pub fn line(&self, number: usize) -> String {
        let mut line = format!("{number}. {}", self.label);
        if let WatchKind::Mail {
            name: Some(_),
            address,
        } = &self.kind
        {
            line.push_str(&format!(" ({address})"));
        }
        line.push_str(&format!(", every {} min", self.every_minutes));
        if self.out_loud {
            line.push_str(", out loud");
        }
        if let Some(why) = &self.failing {
            line.push_str(&format!(" (last look failed: {why})"));
        }
        line
    }

    /// Takes in what one look found. Returns the items that are new;
    /// nothing on the first look, which only learns what is there.
    pub fn take(&mut self, items: &[Item], now: i64) -> Vec<Item> {
        self.checked = Some(now);
        self.failing = None;
        let known: BTreeSet<&str> = self.seen.iter().map(String::as_str).collect();
        let fresh: Vec<Item> = items
            .iter()
            .filter(|item| !known.contains(item.key.as_str()))
            .cloned()
            .collect();
        for item in &fresh {
            self.seen.push(item.key.clone());
        }
        if self.seen.len() > MAX_SEEN {
            let extra = self.seen.len() - MAX_SEEN;
            self.seen.drain(..extra);
        }
        if self.primed {
            fresh
        } else {
            self.primed = true;
            Vec::new()
        }
    }

    /// Notes a failed look. Returns whether it just started failing, so
    /// the user hears about it once, not every few minutes.
    pub fn failed(&mut self, why: &str, now: i64) -> bool {
        self.checked = Some(now);
        let first = self.failing.is_none();
        self.failing = Some(card::plain(why, 160));
        first
    }
}

/// The arguments of a mail check: messages received from `address` since
/// the day before the watch was saved. A structured filter, so the mail
/// program searches its own copy and does not ask the mail server every
/// few minutes (Mailspring's `search_mail`).
pub fn mail_arguments(address: &str, now: i64) -> String {
    let since = chrono::DateTime::from_timestamp(now - 24 * 3600, 0)
        .unwrap_or_default()
        .format("%Y-%m-%d")
        .to_string();
    serde_json::json!({
        "filter": {"and": [
            {"from": address},
            {"direction": "received"},
            {"date": {"after": since}},
        ]},
        "limit": MAIL_LIMIT,
    })
    .to_string()
}

/// Every watch, and the number the next one gets.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watches {
    #[serde(default)]
    pub next_id: u64,
    #[serde(default)]
    pub watches: Vec<Watch>,
}

impl Watches {
    /// The saved watches; none when the file is missing or unreadable.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Writes beside the file, then renames, so a reader never sees half.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let part = path.with_extension("json.part");
        std::fs::write(&part, text)?;
        std::fs::rename(&part, path)
    }

    /// Loads, changes and saves under the lock, so the clock and the chat
    /// never undo each other's change.
    pub fn update<R>(path: &Path, change: impl FnOnce(&mut Watches) -> R) -> std::io::Result<R> {
        let _held = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut watches = Self::load(path);
        let out = change(&mut watches);
        watches.save(path)?;
        Ok(out)
    }

    /// Adds `watch` with a new number. Refuses a second watch for the same
    /// thing and more than [`MAX_WATCHES`].
    pub fn add(&mut self, mut watch: Watch) -> Result<Watch, String> {
        if let Some(same) = self.watches.iter().find(|w| same_target(w, &watch)) {
            return Err(format!("I'm already watching for {}", same.label));
        }
        if self.watches.len() >= MAX_WATCHES {
            return Err(format!(
                "there are {MAX_WATCHES} watches already; remove one first"
            ));
        }
        self.next_id = self
            .next_id
            .max(self.watches.iter().map(|w| w.id).max().unwrap_or(0))
            + 1;
        watch.id = self.next_id;
        watch.every_minutes = watch.every_minutes.clamp(MIN_MINUTES, MAX_MINUTES);
        self.watches.push(watch.clone());
        Ok(watch)
    }

    /// Removes the watches `which` picks and returns them.
    pub fn remove(&mut self, which: &Which) -> Vec<Watch> {
        let picked: Vec<u64> = self.find(which).iter().map(|w| w.id).collect();
        let (gone, kept) = std::mem::take(&mut self.watches)
            .into_iter()
            .partition(|w| picked.contains(&w.id));
        self.watches = kept;
        gone
    }

    /// The watches `which` picks.
    pub fn find(&self, which: &Which) -> Vec<&Watch> {
        match which {
            Which::All => self.watches.iter().collect(),
            Which::Number(n) => self.watches.get(n.wrapping_sub(1)).into_iter().collect(),
            Which::Words(words) if words.trim().is_empty() => Vec::new(),
            Which::Words(words) => {
                let words = words.to_lowercase();
                self.watches
                    .iter()
                    .filter(|w| {
                        let mut hay = w.label.to_lowercase();
                        if let WatchKind::Mail { address, .. } = &w.kind {
                            hay.push(' ');
                            hay.push_str(address);
                        }
                        hay.contains(&words) || name_fits(&hay, &words)
                    })
                    .collect()
            }
        }
    }

    /// The list as lines, or a line saying there is none.
    pub fn lines(&self) -> Vec<String> {
        if self.watches.is_empty() {
            return vec!["No watches yet. Say \"alert me when mail arrives from Dana\".".into()];
        }
        self.watches
            .iter()
            .enumerate()
            .map(|(i, w)| w.line(i + 1))
            .collect()
    }
}

fn same_target(a: &Watch, b: &Watch) -> bool {
    match (&a.kind, &b.kind) {
        (WatchKind::Mail { address: x, .. }, WatchKind::Mail { address: y, .. }) => x == y,
        (WatchKind::Tool, WatchKind::Tool) => a.tool == b.tool && a.arguments == b.arguments,
        _ => false,
    }
}

/// Which watches a "stop" means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Which {
    All,
    /// As numbered in the list, from 1.
    Number(usize),
    /// A name, address or words of the label.
    Words(String),
}

impl Which {
    /// "all", "2", or words.
    pub fn parse(text: &str) -> Self {
        let text = text.trim();
        let lower = text.to_lowercase();
        if matches!(
            lower.as_str(),
            "all" | "everything" | "all of them" | "all watches"
        ) {
            return Which::All;
        }
        let digits = lower
            .trim_start_matches("number ")
            .trim_start_matches('#')
            .trim();
        if let Ok(n) = digits.parse::<usize>() {
            return Which::Number(n);
        }
        Which::Words(text.to_string())
    }
}

// ---- Understanding what the user says ---------------------------------------

/// What a message asks about watches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// Watch for mail from someone, a name or an address.
    MailFrom { who: String, out_loud: bool },
    /// List the watches.
    List,
    /// Stop some.
    Stop(Which),
}

const ASKS: [&str; 12] = [
    "alert me",
    "let me know",
    "tell me",
    "notify me",
    "ping me",
    "warn me",
    "give me a heads up",
    "give me a heads-up",
    "watch for",
    "watch my mail",
    "watch my email",
    "keep an eye out for",
];

const MAIL_WORDS: [&str; 6] = ["e-mail", "email", "mail", "message", "messages", "emails"];

const STOPS: [&str; 7] = [
    "stop watching",
    "stop alerting me",
    "stop telling me",
    "stop letting me know",
    "remove the watch",
    "remove watch",
    "delete watch",
];

/// What `text` asks about watches, if anything. Typed or spoken, with or
/// without the bot's name in front.
pub fn understand(text: &str) -> Option<Asked> {
    let lower = normalized(text);
    if lower.is_empty() {
        return None;
    }
    if matches!(
        lower.as_str(),
        "watches"
            | "/watches"
            | "list watches"
            | "list my watches"
            | "show watches"
            | "show my watches"
            | "my watches"
    ) || lower.contains("what are you watching")
        || lower.contains("what are you watching for")
        || lower.contains("which watches")
        || lower.contains("what watches")
    {
        return Some(Asked::List);
    }
    let stopping = ["stop", "remove", "cancel", "delete", "clear"]
        .iter()
        .any(|w| lower.starts_with(w) || lower.contains(&format!(" {w} ")));
    if stopping && (lower.contains("all watches") || lower.contains("all my watches")) {
        return Some(Asked::Stop(Which::All));
    }
    for stop in STOPS
        .iter()
        .chain(["cancel the watch", "cancel watch"].iter())
    {
        if let Some(at) = lower.find(stop) {
            let rest = lower[at + stop.len()..].trim();
            let rest = strip_any(
                rest,
                &[
                    "for ", "on ", "about ", "of ", "number ", "the ", "my ", "new ",
                ],
            );
            let rest = strip_any(
                rest,
                &["e-mail ", "email ", "emails ", "mail ", "messages "],
            );
            let rest = strip_any(rest, &["from ", "for "]);
            let rest = rest.trim_end_matches(" for me").trim();
            return Some(Asked::Stop(Which::parse(rest)));
        }
    }
    if !ASKS.iter().any(|ask| lower.contains(ask)) {
        return None;
    }
    if !MAIL_WORDS.iter().any(|w| has_word(&lower, w)) && !lower.contains(" emails me") {
        return None;
    }
    let out_loud = ["out loud", "aloud", "say it", "speak it", "and say"]
        .iter()
        .any(|w| lower.contains(w));
    let who = mail_sender(&lower, text)?;
    Some(Asked::MailFrom { who, out_loud })
}

/// The person in "... mail from Dana ..." or "when Dana emails me".
fn mail_sender(lower: &str, original: &str) -> Option<String> {
    let cut = |found: &str| -> Option<String> {
        let mut who = found.trim().to_string();
        for end in [
            " arrives",
            " comes in",
            " comes",
            " gets here",
            " shows up",
            " lands",
            " out loud",
            " aloud",
            " please",
            " for me",
            " in my inbox",
            " to my inbox",
            " and say",
            " and tell",
            " is here",
            " came",
            ",",
            ". ",
            "?",
            "!",
        ] {
            if let Some(at) = who.find(end) {
                who.truncate(at);
            }
        }
        let who = who
            .trim()
            .trim_matches(|c| c == '"' || c == '\'' || c == '<' || c == '>');
        let who = strip_any(who, &["my ", "the "]);
        (!who.is_empty() && who.split_whitespace().count() <= 6).then(|| who.to_string())
    };
    let who = if let Some(at) = lower.rfind(" from ") {
        cut(&lower[at + " from ".len()..])
    } else {
        // "when Dana emails me", "when dana@x.com writes"
        let at = lower.find("when ")?;
        let rest = &lower[at + 5..];
        let end = ["emails", "mails", "writes", "messages", "sends"]
            .iter()
            .filter_map(|verb| rest.find(&format!(" {verb}")))
            .min()?;
        cut(&rest[..end])
    }?;
    // Keep the user's own capitals: find the same words in the original.
    let original_lower = original.to_lowercase();
    Some(match original_lower.find(&who) {
        Some(at) if original.is_char_boundary(at) && original.is_char_boundary(at + who.len()) => {
            original[at..at + who.len()].to_string()
        }
        _ => who,
    })
}

fn normalized(text: &str) -> String {
    let lower = text.trim().to_lowercase().replace(['’', '`'], "'");
    lower
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_end_matches(['.', '!', '?'])
        .to_string()
}

fn strip_any<'a>(text: &'a str, prefixes: &[&str]) -> &'a str {
    let mut text = text.trim();
    let mut again = true;
    while again {
        again = false;
        for prefix in prefixes {
            if let Some(rest) = text.strip_prefix(prefix) {
                text = rest.trim_start();
                again = true;
            }
        }
    }
    text
}

fn has_word(text: &str, word: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric() && c != '-')
        .any(|w| w == word)
}

/// Whether `text` is an e-mail address, loosely.
pub fn is_address(text: &str) -> bool {
    let text = text.trim();
    let Some((local, domain)) = text.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !text
            .chars()
            .any(|c| c.is_whitespace() || c == '<' || c == '>' || c == '"')
        && !domain.contains('@')
}

/// The first address in `text`, such as in "it's dana@example.com".
pub fn address_in(text: &str) -> Option<String> {
    text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | ',' | ';' | '(' | ')'))
        .map(|w| w.trim_matches(|c: char| matches!(c, '.' | '"' | '\'' | '!' | '?')))
        .find(|w| is_address(w))
        .map(str::to_lowercase)
}

/// The answer to a question about a new watch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Yes,
    No,
    /// One of the offered people, from 0.
    Pick(usize),
    /// An address typed or said.
    Address(String),
    /// Not an answer: the message is about something else.
    Other,
}

/// Reads `text` as the answer to a question with `choices` offered.
pub fn reply(text: &str, choices: usize) -> Reply {
    let lower = normalized(text);
    if let Some(address) = address_in(text) {
        return Reply::Address(address);
    }
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .collect();
    if choices > 0 {
        const ORDINALS: [&str; 5] = ["first", "second", "third", "fourth", "fifth"];
        for (i, word) in words.iter().enumerate() {
            if let Ok(n) = word.parse::<usize>() {
                if (1..=choices).contains(&n) && words.len() <= 4 {
                    return Reply::Pick(n - 1);
                }
            }
            if let Some(n) = ORDINALS.iter().position(|o| o == word) {
                if n < choices && words.len() <= 4 {
                    return Reply::Pick(n);
                }
            }
            if *word == "one" && i > 0 && words[i - 1] == "the" {
                continue;
            }
        }
    }
    if words.len() > 6 {
        return Reply::Other;
    }
    const NO: [&str; 9] = [
        "no", "nope", "nah", "cancel", "don't", "dont", "stop", "forget", "never",
    ];
    const YES: [&str; 11] = [
        "yes", "yeah", "yep", "yup", "sure", "ok", "okay", "please", "correct", "right", "save",
    ];
    if words.iter().any(|w| NO.contains(w)) || lower.contains("never mind") {
        return Reply::No;
    }
    if words.iter().any(|w| YES.contains(w)) || lower == "do it" || lower == "go ahead" {
        return Reply::Yes;
    }
    Reply::Other
}

// ---- Finding people ------------------------------------------------------------

/// Someone with an address, as an address book or the mail knows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub name: Option<String>,
    pub address: String,
    /// Where they were found, such as "your contacts" or "your mail".
    pub from: &'static str,
    /// How many messages came from them, when the mail said.
    pub count: u64,
}

impl Person {
    /// "Dana Smith <dana@example.com>", or the address alone.
    pub fn shown(&self) -> String {
        match &self.name {
            Some(name) => format!("{name} <{}>", self.address),
            None => self.address.clone(),
        }
    }
}

/// Whether every word of `who` starts a word of `name` ("dana" fits
/// "Dana Smith", "dana s" too).
pub fn name_fits(name: &str, who: &str) -> bool {
    let name = name.to_lowercase();
    let parts: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let wanted: Vec<String> = who
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    !wanted.is_empty()
        && wanted
            .iter()
            .all(|w| parts.iter().any(|part| part.starts_with(w.as_str())))
}

/// People in one vCard file's text whose name or address fits `who`.
pub fn vcard_people(text: &str, who: &str) -> Vec<Person> {
    // Folded lines go on with a space or tab.
    let mut lines: Vec<String> = Vec::new();
    for raw in text.lines() {
        if (raw.starts_with(' ') || raw.starts_with('\t')) && !lines.is_empty() {
            let last = lines.len() - 1;
            lines[last].push_str(&raw[1..]);
        } else {
            lines.push(raw.to_string());
        }
    }
    let mut people = Vec::new();
    let mut name: Option<String> = None;
    let mut addresses: Vec<String> = Vec::new();
    for line in lines {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.to_uppercase();
        // "item1.EMAIL;TYPE=work" counts as EMAIL.
        let field = key
            .split(';')
            .next()
            .unwrap_or("")
            .rsplit('.')
            .next()
            .unwrap_or("");
        match field {
            "BEGIN" => {
                name = None;
                addresses.clear();
            }
            "FN" => name = Some(card::plain(&value.replace("\\,", ","), 80)),
            "EMAIL" => {
                let address = value.trim().trim_start_matches("mailto:").to_lowercase();
                if is_address(&address) {
                    addresses.push(address);
                }
            }
            "END" => {
                let fits_name = name.as_deref().is_some_and(|n| name_fits(n, who));
                for address in addresses.drain(..) {
                    if fits_name || address_fits(&address, who) {
                        people.push(Person {
                            name: name.clone().filter(|n| !n.is_empty()),
                            address,
                            from: "your contacts",
                            count: 0,
                        });
                    }
                }
            }
            _ => {}
        }
    }
    people
}

fn address_fits(address: &str, who: &str) -> bool {
    let who = who.trim().to_lowercase();
    if is_address(&who) {
        return address == who;
    }
    let local = address.split('@').next().unwrap_or("");
    !who.contains(' ') && who.len() >= 3 && local.starts_with(&who)
}

/// Folders where address books are kept as vCard files: khard,
/// vdirsyncer, Evolution's exports, GNOME Contacts' and KDE's local
/// files, under the home folder `home`.
pub fn vcard_folders(home: &Path) -> Vec<PathBuf> {
    [
        ".contacts",
        "Contacts",
        ".local/share/contacts",
        ".local/share/khard",
        ".local/share/vdirsyncer",
        ".local/share/vdirsyncer/contacts",
        ".local/share/evolution/addressbook",
        ".local/share/kpeoplevcard",
        ".vdirsyncer",
    ]
    .iter()
    .map(|p| home.join(p))
    .filter(|p| p.is_dir())
    .collect()
}

/// Most vCard files read in one search.
const MAX_VCARD_FILES: usize = 5000;
/// Largest vCard file read.
const MAX_VCARD_BYTES: u64 = 4 * 1024 * 1024;

/// People fitting `who` in the vCard files under `folders`, three levels
/// deep at most.
pub fn contacts(folders: &[PathBuf], who: &str) -> Vec<Person> {
    let mut found = Vec::new();
    let mut files = 0usize;
    let mut stack: Vec<(PathBuf, usize)> = folders.iter().map(|f| (f.clone(), 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() && depth < 3 {
                stack.push((path, depth + 1));
            } else if kind.is_file()
                && path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("vcf"))
            {
                files += 1;
                if files > MAX_VCARD_FILES {
                    return unique(found);
                }
                if entry.metadata().is_ok_and(|m| m.len() <= MAX_VCARD_BYTES) {
                    if let Ok(text) = std::fs::read_to_string(&path) {
                        found.extend(vcard_people(&text, who));
                    }
                }
            }
        }
    }
    unique(found)
}

/// People fitting `who` among the senders a mail tool counted
/// (Mailspring's `count_mail` grouped by sender: rows of
/// `{"key": {"sender": ...}, "labels": {"sender": ...}, "isMe": ..., "count": ...}`),
/// or in messages' `from` fields (a thread with its messages).
pub fn senders(answer: &Value, who: &str) -> Vec<Person> {
    let mut found = Vec::new();
    let mut look = |value: &Value| {
        // count_mail rows.
        if let Some(address) = value
            .get("key")
            .and_then(|k| k.get("sender"))
            .and_then(Value::as_str)
        {
            let me = value
                .get("isMe")
                .and_then(|m| m.get("sender"))
                .and_then(Value::as_bool)
                == Some(true);
            let name = value
                .get("labels")
                .and_then(|l| l.get("sender"))
                .and_then(Value::as_str)
                .map(|n| card::plain(n, 80))
                .filter(|n| !n.is_empty());
            let address = address.trim().to_lowercase();
            let fits =
                name.as_deref().is_some_and(|n| name_fits(n, who)) || address_fits(&address, who);
            if !me && is_address(&address) && fits {
                found.push(Person {
                    name,
                    address,
                    from: "your mail",
                    count: value.get("count").and_then(Value::as_u64).unwrap_or(0),
                });
            }
        }
        // Messages with senders.
        for message in value
            .get("messages")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .chain(std::iter::once(value))
        {
            for sender in message
                .get("from")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let address = sender
                    .get("email")
                    .or_else(|| sender.get("address"))
                    .and_then(Value::as_str)
                    .map(|a| a.trim().to_lowercase());
                let name = sender
                    .get("name")
                    .and_then(Value::as_str)
                    .map(|n| card::plain(n, 80))
                    .filter(|n| !n.is_empty());
                if let Some(address) = address.filter(|a| is_address(a)) {
                    if name.as_deref().is_some_and(|n| name_fits(n, who))
                        || address_fits(&address, who)
                    {
                        found.push(Person {
                            name,
                            address,
                            from: "your mail",
                            count: 1,
                        });
                    }
                }
            }
        }
    };
    match answer {
        Value::Array(rows) => rows.iter().for_each(&mut look),
        other => look(other),
    }
    unique(found)
}

/// One entry per address; counts added up, the first name kept, the
/// most written-to first.
pub fn unique(people: Vec<Person>) -> Vec<Person> {
    let mut out: Vec<Person> = Vec::new();
    for person in people {
        match out.iter_mut().find(|p| p.address == person.address) {
            Some(known) => {
                known.count += person.count;
                if known.name.is_none() {
                    known.name = person.name;
                }
                if person.from == "your contacts" {
                    known.from = person.from;
                }
            }
            None => out.push(person),
        }
    }
    out.sort_by(|a, b| {
        (b.from == "your contacts")
            .cmp(&(a.from == "your contacts"))
            .then(b.count.cmp(&a.count))
    });
    out
}

// ---- Reading a tool's answer ------------------------------------------------------

/// Something a watched tool returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// What tells it apart from the others and from itself changed.
    pub key: String,
    /// A subject or title, if it has one.
    pub title: Option<String>,
}

const LIST_KEYS: [&str; 9] = [
    "threads", "messages", "emails", "items", "results", "events", "data", "value", "entries",
];
const ID_KEYS: [&str; 7] = [
    "id",
    "uid",
    "messageId",
    "message_id",
    "threadId",
    "key",
    "url",
];
const STAMP_KEYS: [&str; 8] = [
    "lastMessageReceivedTimestamp",
    "last_message_received_timestamp",
    "updated",
    "updatedAt",
    "modified",
    "date",
    "timestamp",
    "receivedAt",
];
const TITLE_KEYS: [&str; 5] = ["subject", "title", "name", "summary", "snippet"];

/// The items in a tool's answer (`answer` is the JSON it returned, or
/// `None` with its text). A list gives one item per entry, keyed by its id
/// and the time it last changed, so a new message in a known thread counts
/// as new; anything else is one item keyed by its whole text, so any
/// change counts.
pub fn items(json: Option<&Value>, text: &str) -> Vec<Item> {
    let list = json.and_then(|json| match json {
        Value::Array(list) => Some(list),
        other => LIST_KEYS
            .iter()
            .find_map(|k| other.get(k).and_then(Value::as_array)),
    });
    match list {
        Some(list) => list
            .iter()
            .map(|entry| {
                let id = ID_KEYS
                    .iter()
                    .find_map(|k| entry.get(k).filter(|v| !v.is_null()).map(scalar));
                let stamp = STAMP_KEYS
                    .iter()
                    .find_map(|k| entry.get(k).filter(|v| !v.is_null()).map(scalar));
                let key = match (id, stamp) {
                    (Some(id), Some(stamp)) => format!("{id}@{stamp}"),
                    (Some(id), None) => id,
                    _ => format!("#{:016x}", digest(&entry.to_string())),
                };
                Item {
                    key,
                    title: TITLE_KEYS.iter().find_map(|k| {
                        entry
                            .get(k)
                            .and_then(Value::as_str)
                            .map(|t| card::plain(t, 120))
                            .filter(|t| !t.is_empty())
                    }),
                }
            })
            .collect(),
        None if text.trim().is_empty() => Vec::new(),
        None => vec![Item {
            key: format!("#{:016x}", digest(text.trim())),
            title: None,
        }],
    }
}

fn scalar(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// FNV-1a: steady across runs and versions, unlike std's hasher.
fn digest(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

// ---- Alerts ---------------------------------------------------------------------

/// What one look turned up, ready to carry to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub watch: u64,
    /// On the envelope, such as "Mail from Dana".
    pub label: String,
    /// Under it, such as "2 new" or "at 3:05 PM"; never what the mail says.
    pub small: String,
    /// What is shown and said when it is opened.
    pub sentence: String,
    /// The subjects or titles, shown when it is opened.
    pub titles: Vec<String>,
    /// Said as it comes, when the user asked and nothing keeps the bot quiet.
    pub out_loud: bool,
    /// Said out loud: who, never what.
    pub spoken: String,
}

/// The alerts for `fresh` items of `watch`: one each, or one for all when
/// there are more than [`MAX_ALERTS`].
pub fn alerts(watch: &Watch, fresh: &[Item], at: &str) -> Vec<Alert> {
    if fresh.is_empty() {
        return Vec::new();
    }
    let (label, spoken, what) = match watch.sender() {
        Some(sender) => (
            format!("Mail from {sender}"),
            format!("New mail from {sender}."),
            "mail".to_string(),
        ),
        None => (
            format!("New in {}", watch.label),
            format!("Something new in {}.", watch.label),
            watch.label.clone(),
        ),
    };
    let one = |items: &[Item]| {
        let titles: Vec<String> = items.iter().filter_map(|i| i.title.clone()).collect();
        let sentence = match (watch.sender(), titles.as_slice()) {
            (Some(sender), [title]) => format!("New mail from {sender}: {title}"),
            (Some(sender), []) => format!("New mail from {sender}."),
            (Some(sender), _) => format!("{} new messages from {sender}.", items.len()),
            (None, [title]) => format!("New in {what}: {title}"),
            (None, _) if items.len() == 1 => format!("Something new in {what}."),
            (None, _) => format!("{} new in {what}.", items.len()),
        };
        Alert {
            watch: watch.id,
            label: label.clone(),
            small: if items.len() > 1 {
                format!("{} new, {at}", items.len())
            } else {
                at.to_string()
            },
            sentence,
            titles,
            out_loud: watch.out_loud,
            spoken: spoken.clone(),
        }
    };
    if fresh.len() > MAX_ALERTS {
        vec![one(fresh)]
    } else {
        fresh
            .iter()
            .map(|item| one(std::slice::from_ref(item)))
            .collect()
    }
}

// ---- Tests ------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn mail_from(who: &str) -> Option<Asked> {
        Some(Asked::MailFrom {
            who: who.to_string(),
            out_loud: false,
        })
    }

    #[test]
    fn asking_for_a_mail_watch_is_understood() {
        assert_eq!(
            understand("Alert me when a new email arrives from Dana"),
            mail_from("Dana")
        );
        assert_eq!(
            understand("Pixel, let me know when I get mail from Dana Smith."),
            mail_from("Dana Smith")
        );
        assert_eq!(
            understand("tell me when Dana emails me"),
            mail_from("dana").map(|_| Asked::MailFrom {
                who: "Dana".into(),
                out_loud: false
            })
        );
        assert_eq!(
            understand("notify me when mail comes in from dana@example.com"),
            mail_from("dana@example.com")
        );
        assert_eq!(
            understand("watch for email from the Bank of Somewhere"),
            mail_from("Bank of Somewhere")
        );
        assert_eq!(
            understand("alert me out loud when an email from Mom arrives"),
            Some(Asked::MailFrom {
                who: "Mom".into(),
                out_loud: true
            })
        );
    }

    #[test]
    fn other_messages_are_not_watches() {
        for text in [
            "remind me at 5 to call Dana",
            "tell me a joke",
            "let me know what you think of this email",
            "what's the weather",
            "tell me when it's 5",
            "",
        ] {
            let got = understand(text);
            assert!(
                !matches!(got, Some(Asked::MailFrom { .. })),
                "{text:?} gave {got:?}"
            );
        }
    }

    #[test]
    fn listing_and_stopping_are_understood() {
        assert_eq!(understand("What are you watching?"), Some(Asked::List));
        assert_eq!(understand("/watches"), Some(Asked::List));
        assert_eq!(
            understand("stop watching mail from Dana"),
            Some(Asked::Stop(Which::Words("dana".into())))
        );
        assert_eq!(
            understand("stop watching for emails from dana@example.com"),
            Some(Asked::Stop(Which::Words("dana@example.com".into())))
        );
        assert_eq!(
            understand("remove watch 2"),
            Some(Asked::Stop(Which::Number(2)))
        );
        assert_eq!(
            understand("stop all watches"),
            Some(Asked::Stop(Which::All))
        );
    }

    #[test]
    fn answers_to_the_question_are_read() {
        assert_eq!(reply("yes", 0), Reply::Yes);
        assert_eq!(reply("Yeah, save it", 0), Reply::Yes);
        assert_eq!(reply("no thanks", 0), Reply::No);
        assert_eq!(reply("never mind", 0), Reply::No);
        assert_eq!(reply("2", 3), Reply::Pick(1));
        assert_eq!(reply("the first one", 3), Reply::Pick(0));
        assert_eq!(reply("4", 3), Reply::Other);
        assert_eq!(
            reply("it's Dana@Example.com.", 0),
            Reply::Address("dana@example.com".into())
        );
        assert_eq!(
            reply("what's the weather like in Lisbon today", 0),
            Reply::Other
        );
    }

    #[test]
    fn addresses_are_told_apart() {
        assert!(is_address("dana@example.com"));
        assert!(!is_address("dana@example"));
        assert!(!is_address("dana example.com"));
        assert!(!is_address("@example.com"));
        assert_eq!(
            address_in("mail from <Dana@Example.com>"),
            Some("dana@example.com".into())
        );
    }

    #[test]
    fn names_fit_by_word_starts() {
        assert!(name_fits("Dana Smith", "dana"));
        assert!(name_fits("Dana Smith", "Dana S"));
        assert!(name_fits("Smith, Dana", "dana smith"));
        assert!(!name_fits("Danielle Smith", "dana"));
        assert!(!name_fits("Dana Smith", ""));
    }

    #[test]
    fn people_are_found_in_vcards() {
        let text =
            "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Dana Smith\r\nEMAIL;TYPE=work:dana@work.example\r\n\
                    item1.EMAIL:Dana@Home.Example\r\nEND:VCARD\r\nBEGIN:VCARD\r\nFN:Sam Jones\r\n\
                    EMAIL:sam@example.com\r\nEND:VCARD\r\nBEGIN:VCARD\r\nFN:Long Na\r\n me\r\n\
                    EMAIL:long@example.com\r\nEND:VCARD\r\n";
        let found = vcard_people(text, "dana");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].name.as_deref(), Some("Dana Smith"));
        assert_eq!(found[1].address, "dana@home.example");
        let folded = vcard_people(text, "long name");
        assert_eq!(folded.len(), 1, "folded FN line joined");
        assert!(vcard_people(text, "nobody").is_empty());
    }

    #[test]
    fn contacts_are_read_from_folders() {
        let dir = tempfile::tempdir().unwrap();
        let book = dir.path().join(".contacts/default");
        std::fs::create_dir_all(&book).unwrap();
        std::fs::write(
            book.join("a.vcf"),
            "BEGIN:VCARD\nFN:Dana Smith\nEMAIL:dana@example.com\nEND:VCARD\n",
        )
        .unwrap();
        std::fs::write(book.join("notes.txt"), "FN:Dana\nEMAIL:x@y.z").unwrap();
        let folders = vcard_folders(dir.path());
        assert_eq!(folders, [dir.path().join(".contacts")]);
        let found = contacts(&folders, "Dana");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].shown(), "Dana Smith <dana@example.com>");
        assert_eq!(found[0].from, "your contacts");
    }

    #[test]
    fn senders_come_from_mail_counts_and_threads() {
        let counts = serde_json::json!([
            {"key": {"sender": "dana@example.com"}, "labels": {"sender": "Dana Smith"},
             "isMe": {"sender": false}, "count": 12},
            {"key": {"sender": "me@example.com"}, "labels": {"sender": "Dana Me"},
             "isMe": {"sender": true}, "count": 40},
            {"key": {"sender": "dana.s@other.example"}, "labels": {"sender": "Dana S."},
             "isMe": {"sender": false}, "count": 30},
            {"key": {"sender": "bob@example.com"}, "labels": {"sender": "Bob"},
             "isMe": {"sender": false}, "count": 99},
        ]);
        let found = senders(&counts, "Dana");
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].address, "dana.s@other.example", "most mail first");
        let thread = serde_json::json!({"messages": [
            {"from": [{"name": "Dana Smith", "email": "Dana@Example.com"}]},
            {"from": [{"name": "Me", "email": "me@example.com"}]},
        ]});
        let found = senders(&thread, "dana");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].address, "dana@example.com");
    }

    #[test]
    fn contacts_come_before_mail_and_addresses_once() {
        let people = vec![
            Person {
                name: None,
                address: "a@x.com".into(),
                from: "your mail",
                count: 5,
            },
            Person {
                name: Some("Ann".into()),
                address: "a@x.com".into(),
                from: "your mail",
                count: 2,
            },
            Person {
                name: Some("Ann B".into()),
                address: "b@x.com".into(),
                from: "your contacts",
                count: 0,
            },
        ];
        let out = unique(people);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].address, "b@x.com");
        assert_eq!(out[1].count, 7);
        assert_eq!(out[1].name.as_deref(), Some("Ann"));
    }

    fn threads(list: &[(&str, i64, &str)]) -> Value {
        Value::Array(
            list.iter()
                .map(|(id, at, subject)| {
                    serde_json::json!({"id": id, "subject": subject,
                        "lastMessageReceivedTimestamp": at, "unread": true})
                })
                .collect(),
        )
    }

    #[test]
    fn the_first_look_learns_and_later_ones_find_new_items() {
        let mut watch = Watch::mail(Some("Dana"), "Dana@Example.com", "mcp_ms_search_mail", 1000);
        assert_eq!(watch.label, "mail from Dana");
        let first = threads(&[("t1", 100, "Lunch"), ("t2", 200, "Invoice")]);
        assert!(watch.take(&items(Some(&first), ""), 1000).is_empty());
        assert!(watch.primed);
        // Same answer: nothing new.
        assert!(watch.take(&items(Some(&first), ""), 1300).is_empty());
        // A new thread, and a new message in a known one.
        let later = threads(&[
            ("t1", 100, "Lunch"),
            ("t2", 900, "Invoice"),
            ("t3", 950, "Hi"),
        ]);
        let fresh = watch.take(&items(Some(&later), ""), 1600);
        assert_eq!(fresh.len(), 2);
        assert_eq!(fresh[1].title.as_deref(), Some("Hi"));
        let alerts = alerts(&watch, &fresh, "3:05 PM");
        assert_eq!(alerts.len(), 2);
        assert_eq!(alerts[0].label, "Mail from Dana");
        assert_eq!(alerts[1].sentence, "New mail from Dana: Hi");
        assert_eq!(alerts[1].spoken, "New mail from Dana.");
        assert!(!alerts[1].spoken.contains("Hi"), "subjects are never said");
    }

    #[test]
    fn many_new_items_make_one_alert() {
        let mut watch = Watch::mail(None, "x@y.com", "t", 0);
        watch.primed = true;
        let list: Vec<(String, i64, String)> = (0..5)
            .map(|i| (format!("t{i}"), i, format!("s{i}")))
            .collect();
        let json = Value::Array(
            list.iter()
                .map(|(id, at, s)| serde_json::json!({"id": id, "date": at, "subject": s}))
                .collect(),
        );
        let fresh = watch.take(&items(Some(&json), ""), 10);
        let got = alerts(&watch, &fresh, "now");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].sentence, "5 new messages from x@y.com.");
        assert_eq!(got[0].small, "5 new, now");
    }

    #[test]
    fn text_answers_count_as_changed_when_they_change() {
        let mut watch = Watch::mail(None, "x@y.com", "t", 0);
        watch.kind = WatchKind::Tool;
        watch.label = "the build status".into();
        assert!(watch.take(&items(None, "green"), 1).is_empty());
        assert!(watch.take(&items(None, "green"), 2).is_empty());
        let fresh = watch.take(&items(None, "red"), 3);
        assert_eq!(fresh.len(), 1);
        let got = alerts(&watch, &fresh, "now");
        assert_eq!(got[0].label, "New in the build status");
        assert_eq!(got[0].sentence, "Something new in the build status.");
    }

    #[test]
    fn watches_are_saved_numbered_listed_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let added = Watches::update(&path, |w| {
            w.add(Watch::mail(Some("Dana Smith"), "dana@example.com", "t", 0))
        })
        .unwrap()
        .unwrap();
        assert_eq!(added.id, 1);
        let again = Watches::update(&path, |w| {
            w.add(Watch::mail(None, "DANA@example.com", "t", 0))
        })
        .unwrap();
        assert!(again.is_err(), "one watch per address");
        Watches::update(&path, |w| {
            w.add(Watch::mail(None, "sam@example.com", "t", 0))
        })
        .unwrap()
        .unwrap();
        let saved = Watches::load(&path);
        assert_eq!(
            saved.lines(),
            [
                "1. mail from Dana Smith (dana@example.com), every 5 min",
                "2. mail from sam@example.com, every 5 min"
            ]
        );
        assert_eq!(saved.find(&Which::Words("dana".into())).len(), 1);
        let gone = Watches::update(&path, |w| w.remove(&Which::Number(2))).unwrap();
        assert_eq!(gone[0].label, "mail from sam@example.com");
        let gone = Watches::update(&path, |w| w.remove(&Which::All)).unwrap();
        assert_eq!(gone.len(), 1);
        assert_eq!(Watches::load(&path).lines().len(), 1, "the empty line");
        // Numbers are not reused.
        let next = Watches::update(&path, |w| w.add(Watch::mail(None, "z@z.com", "t", 0)))
            .unwrap()
            .unwrap();
        assert_eq!(next.id, 3);
    }

    #[test]
    fn a_watch_is_due_after_its_minutes() {
        let mut watch = Watch::mail(None, "x@y.com", "t", 0);
        assert!(watch.due(0));
        watch.checked = Some(1000);
        assert!(!watch.due(1000 + 299));
        assert!(watch.due(1000 + 300));
        assert!(watch.due(500), "clock set back");
        assert!(watch.failed("no answer", 1000));
        assert!(!watch.failed("no answer", 1300), "said once");
        watch.take(&[], 1600);
        assert!(watch.failing.is_none());
    }

    #[test]
    fn mail_arguments_filter_on_the_sender_since_the_day_before() {
        // 2026-12-18 02:00 UTC.
        let args: Value =
            serde_json::from_str(&mail_arguments("dana@example.com", 1_797_559_200)).unwrap();
        assert_eq!(args["filter"]["and"][0]["from"], "dana@example.com");
        assert_eq!(args["filter"]["and"][2]["date"]["after"], "2026-12-17");
        assert_eq!(args["limit"], MAIL_LIMIT);
    }
}
