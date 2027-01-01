//! Asking the user before a tool runs: how the question reads and how an
//! answer is understood.
//!
//! Symbiont holds a tool call that needs approval until someone answers.
//! The front ends fetch the held call, put it to the user here, and pass the
//! answer back. Everything about a held call comes from the model, so it is
//! shown as plain text, one line for each thing it sends, and never spoken:
//! the question said out loud names only the tool, so the bot cannot be made
//! to say "yes" to itself.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A tool call that waits for the user's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    /// Symbiont's id for the held call.
    pub id: String,
    /// The tool's name.
    pub tool: String,
    /// The call's arguments, as the model gave them.
    pub arguments: Vec<(String, String)>,
    /// The call goes online after the reply read something of the user's,
    /// which is why it asks.
    pub after_private: bool,
}

/// Why a lookup that usually runs by itself asks this time.
pub const AFTER_PRIVATE: &str = "Asks because this reply also read your files, notes or accounts";

/// At most this many lines of a call are shown.
const MAX_LINES: usize = 200;
/// At most this many characters of a call are shown. The bridge to local
/// programs takes 6,000, so what it passes on is always shown whole.
const MAX_SHOWN: usize = 8_000;
/// A name is cut to this many characters.
const MAX_NAME: usize = 80;

/// Words in an argument's name that say where a call goes or what it acts
/// on. These are shown first.
const FIRST: &str = "\
    to cc bcc recipient recipients address addresses email emails user \
    account phone url uri host domain path paths file files filename folder \
    attachment attachments amount price total currency command cmd script \
    sql query code target destination device entity";

/// Printable text only, on one line, cut to `max` characters.
fn plain(text: &str, max: usize) -> String {
    let mut out: String = crate::text::clean_controls(text)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max + 1)
        .collect();
    if out.chars().count() > max {
        out = out.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
    }
    out.trim().to_string()
}

/// The tool's name as words, for speaking: `set_light` becomes "set light".
pub fn spoken_tool(tool: &str) -> String {
    plain(&tool.replace(['_', '-', '.'], " "), 40)
}

/// A script's name on a card.
pub fn spoken_script(script: &str) -> String {
    plain(script, 60)
}

/// Text on one line with every run of spaces made one, so nothing in it
/// can look like a line of its own or push the rest out of sight.
fn one_line(text: &str) -> String {
    crate::text::clean_controls(text)
        .split(|c: char| c.is_whitespace() || c.is_control() || unseen(c))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Characters that take up room, or none, without showing anything.
fn unseen(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{2064}'
        | '\u{2800}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}' | '\u{e0000}'..='\u{e007f}')
}

/// What a call sends, for showing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Details {
    /// One line for each value, such as `to: dana@example.com`, with where
    /// the call goes and what it acts on first.
    pub lines: Vec<String>,
    /// Characters that did not fit. Such a call can only be allowed once.
    pub left_out: usize,
}

/// Adds the values in `value` to `out`, each under its full name, such as
/// `filter.from` or `attachments 1`.
fn flatten(name: &str, value: &Value, out: &mut Vec<(String, String)>) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            for (key, value) in map {
                let name = if name.is_empty() {
                    key.clone()
                } else {
                    format!("{name}.{key}")
                };
                flatten(&name, value, out);
            }
        }
        Value::Array(items) if !items.is_empty() => {
            for (i, item) in items.iter().enumerate() {
                flatten(&format!("{name} {}", i + 1), item, out);
            }
        }
        Value::String(text) => out.push((name.to_string(), text.clone())),
        other => out.push((name.to_string(), other.to_string())),
    }
}

fn goes_first(name: &str) -> bool {
    let name = name.to_lowercase();
    name.split(|c: char| !c.is_alphanumeric())
        .any(|word| FIRST.split_whitespace().any(|first| first == word))
}

/// The whole call, one line for each value. An argument that holds JSON, as
/// the tools of local programs take it, is taken apart.
pub fn details(held: &Held) -> Details {
    let mut values = Vec::new();
    for (name, value) in &held.arguments {
        match serde_json::from_str::<Value>(value) {
            Ok(json @ (Value::Object(_) | Value::Array(_))) => {
                // The name of a call's only argument says nothing.
                let whole = held.arguments.len() == 1 && json.is_object();
                flatten(if whole { "" } else { name }, &json, &mut values);
            }
            _ => values.push((name.clone(), value.clone())),
        }
    }
    values.sort_by_key(|(name, _)| !goes_first(name));
    let mut details = Details::default();
    if held.after_private {
        details.lines.push(AFTER_PRIVATE.to_string());
    }
    let mut room = MAX_SHOWN;
    for (name, value) in values {
        let name = one_line(&name);
        let value = one_line(&value);
        let long_name = name.chars().count().saturating_sub(MAX_NAME);
        let size = value.chars().count();
        if details.lines.len() >= MAX_LINES || room == 0 {
            details.left_out += name.chars().count() + size;
            continue;
        }
        let shown = size.min(room);
        details.left_out += long_name + size - shown;
        let mut line = format!("{}: ", plain(&name, MAX_NAME));
        line.extend(value.chars().take(shown));
        if shown < size {
            line.push('…');
        }
        room = room.saturating_sub(line.chars().count());
        details.lines.push(line);
    }
    details
}

/// The question as written in the chat, with the whole call: one line for
/// each value, and how much is missing when a call is too long to show.
pub fn question(bot: &str, held: &Held) -> String {
    let tool = plain(&held.tool, 60);
    let details = details(held);
    if details.lines.is_empty() {
        return format!("{bot} wants to use {tool}. Allow it?");
    }
    let mut text = format!("{bot} wants to use {tool} with:\n");
    for line in &details.lines {
        text.push_str(&format!("  {line}\n"));
    }
    if details.left_out > 0 {
        text.push_str(&format!(
            "NOT SHOWN: {} more characters. This call is too long to show in full.\n",
            details.left_out
        ));
    }
    text.push_str("Allow it?");
    text
}

/// Whether `tool` asks before every single call, so an "always" is never
/// kept for it: the browser, which can open any page, uploading to or
/// sharing from Proton Drive, and unlocking doors or turning alarms off at
/// home, and commands of skills that are not known to only look.
pub fn every_time(tool: &str) -> bool {
    tool == crate::web::BROWSER_TOOL
        || tool == crate::home::CONFIRM
        || tool == crate::skills::RUN
        || crate::drive::asks_every_time(tool)
}

/// Whether "always" may be offered for `held`: not for a call that was not
/// shown in full, nor for a tool that asks every time.
pub fn may_stand(held: &Held) -> bool {
    !every_time(&held.tool) && details(held).left_out == 0
}

/// The user's answer as it may count for `held`: an "always" that may not
/// stand ([`may_stand`]) is a yes for this one call only.
pub fn counted(held: &Held, said: Said) -> Said {
    if said == Said::Always && !may_stand(held) {
        Said::Once
    } else {
        said
    }
}

/// The question as said out loud: the tool's name and nothing the model
/// chose beyond it.
pub fn spoken_question(held: &Held) -> String {
    if held.tool == crate::home::CONFIRM {
        let action = held
            .arguments
            .iter()
            .find(|(name, _)| *name == "action")
            .map_or("", |(_, value)| value.as_str());
        return format!(
            "May I {} at home? Say yes or no.",
            crate::home::Act::asked_as(action)
        );
    }
    if held.tool == crate::skills::RUN {
        return "May I run a command from a skill? It is in the chat. Say yes or no.".to_string();
    }
    format!("May I use {}? Say yes or no.", spoken_tool(&held.tool))
}

const NO: &[&str] = &[
    "no", "nope", "nah", "don't", "dont", "do not", "deny", "denied", "refuse", "stop", "cancel",
    "never", "not", "negative", "block",
];
const YES: &[&str] = &[
    "yes",
    "yeah",
    "yep",
    "yup",
    "sure",
    "ok",
    "okay",
    "allow",
    "allowed",
    "approve",
    "approved",
    "go ahead",
    "go for it",
    "do it",
    "please do",
    "of course",
    "you can",
    "you may",
    "fine",
    "affirmative",
    "y",
];
const ALWAYS: &[&str] = &["always", "every time", "from now on"];
/// Words that change nothing about an answer they stand next to.
const FILLER: &[&str] = &[
    "please",
    "it",
    "that",
    "this",
    "this time",
    "once",
    "just",
    "um",
    "uh",
    "oh",
    "well",
    "and",
];
/// Words that may stand next to "never".
const NEVER_FILLER: &[&str] = &["ask", "again", "me", "allow", "do", "use"];
/// An answer has at most this many words; more is talk, not an answer.
const MAX_WORDS: usize = 6;

fn words_of(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('’', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

/// Whether `phrase` appears in `words` as whole words.
fn says(words: &[String], phrase: &str) -> bool {
    let wanted: Vec<&str> = phrase.split(' ').collect();
    words
        .windows(wanted.len())
        .any(|window| window.iter().zip(&wanted).all(|(a, b)| a == b))
}

fn says_any(words: &[String], phrases: &[&str]) -> bool {
    phrases.iter().any(|phrase| says(words, phrase))
}

/// Whether `words` are made of nothing but phrases from `lists`.
fn only(words: &[String], lists: &[&[&str]]) -> bool {
    words.is_empty()
        || lists.iter().flat_map(|list| list.iter()).any(|phrase| {
            let wanted: Vec<&str> = phrase.split(' ').collect();
            words.len() >= wanted.len()
                && words.iter().zip(&wanted).all(|(a, b)| a == b)
                && only(&words[wanted.len()..], lists)
        })
}

/// Reads a typed or spoken answer. Anything that sounds like no is no, even
/// next to a yes ("no, don't do it, ok?"). A yes counts only when it is all
/// that was said: "yes, please" is one, "ok, what's the weather" is talk
/// that happens to hold the word. `None` means it was not an answer.
pub fn answer(text: &str) -> Option<bool> {
    let words = words_of(text);
    if says_any(&words, NO) {
        Some(false)
    } else if words.len() <= MAX_WORDS
        && says_any(&words, YES)
        && only(&words, &[YES, ALWAYS, FILLER])
    {
        Some(true)
    } else {
        None
    }
}

/// An answer to "may I use this tool?".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    /// Yes, this time.
    Once,
    /// Yes, and do not ask about this tool again.
    Always,
    /// No, this time.
    No,
    /// No, and do not ask about this tool again.
    Never,
}

impl Said {
    pub fn allows(self) -> bool {
        matches!(self, Said::Once | Said::Always)
    }

    /// Whether the answer stands for later calls too.
    pub fn stands(self) -> bool {
        matches!(self, Said::Always | Said::Never)
    }

    /// From the window's buttons.
    pub fn new(allow: bool, always: bool) -> Said {
        match (allow, always) {
            (true, false) => Said::Once,
            (true, true) => Said::Always,
            (false, false) => Said::No,
            (false, true) => Said::Never,
        }
    }
}

/// Reads a typed answer, with "always" and "never": "always" (or "yes,
/// always") lets the tool run from now on, "never" turns it down from now
/// on. Both count only when nothing else was said; other words with a no in
/// them are no, this time. `None` is not an answer.
pub fn answer_said(text: &str) -> Option<Said> {
    let words = words_of(text);
    if words.len() <= MAX_WORDS
        && says(&words, "never")
        && only(&words, &[NO, NEVER_FILLER, FILLER])
    {
        return Some(Said::Never);
    }
    let always = says_any(&words, ALWAYS);
    match answer(text) {
        Some(true) => Some(if always { Said::Always } else { Said::Once }),
        Some(false) => Some(Said::No),
        None if always && words.len() <= MAX_WORDS && only(&words, &[ALWAYS]) => Some(Said::Always),
        None => None,
    }
}

/// What the chat says when an "always" was spoken.
pub const ALWAYS_BY_HAND: &str =
    "allowed this time; to always allow it, click Always or type it when I ask again";

/// Reads an answer heard through the microphone, which anyone in the room
/// or on the television may have given: it settles this one call. A spoken
/// "always" is a yes for now (see [`ALWAYS_BY_HAND`]).
pub fn heard_said(text: &str) -> Option<Said> {
    answer_said(text).map(|said| match said {
        Said::Always => Said::Once,
        other => other,
    })
}

/// The keys that answer a question in the terminal, as shown next to it.
pub const KEYS_HINT: &str = "y yes · a always · n no · N never";

/// The keys for `held`, without "always" where it would not be kept.
pub fn keys_hint(held: &Held) -> &'static str {
    if may_stand(held) {
        KEYS_HINT
    } else {
        "y yes · n no · N never"
    }
}

/// Reads one typed key or a typed line in the terminal: `y` yes this time,
/// `a` always, `n` no, `N` never (the capital matters), or any answer
/// [`answer_said`] understands. `None` is not an answer.
pub fn typed_said(text: &str) -> Option<Said> {
    match text.trim() {
        "y" | "Y" => Some(Said::Once),
        "a" | "A" => Some(Said::Always),
        "n" => Some(Said::No),
        "N" => Some(Said::Never),
        other => answer_said(other),
    }
}

/// What to do with a held call before anyone is asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirstStep {
    /// Put the question to the user.
    Ask,
    /// Answer it now without asking, and show `note`.
    Settle { allow: bool, note: String },
}

/// The same rules in every front end: a standing "always" or "never" is
/// used without asking, a preset that asks puts the question, and locked
/// permissions turn the call down. `standing` is the user's standing answer
/// for the tool, if any.
pub fn first_step(bot: &str, held: &Held, asks: bool, standing: Option<bool>) -> FirstStep {
    let tool = plain(&held.tool, 60);
    match (asks, standing) {
        (true, Some(true)) => FirstStep::Settle {
            allow: true,
            note: format!("{bot} used {tool} (you said always)"),
        },
        (true, Some(false)) => FirstStep::Settle {
            allow: false,
            note: format!("{bot} wanted to use {tool}; turned down (you said never)"),
        },
        (true, None) => FirstStep::Ask,
        (false, _) => FirstStep::Settle {
            allow: false,
            note: format!("{bot} wanted to use {tool}; turned down because permissions are locked"),
        },
    }
}

/// Keeps an "always" or "never" in the standing answers at `path`, so the
/// tool is not asked about again. Returns the note to show, or `None` for an
/// answer that does not stand.
pub fn keep(path: &Path, held: &Held, said: Said) -> Option<String> {
    let said = counted(held, said);
    if !said.stands() {
        return None;
    }
    let tool = plain(&held.tool, 60);
    let mut standing = Standing::load(path);
    standing.set(&held.tool, said.allows());
    Some(match standing.save(path) {
        Ok(()) if said.allows() => format!(
            "{tool} will run without asking from now on; the settings window (Tools) can \
             change that"
        ),
        Ok(()) => format!(
            "{tool} will be turned down without asking from now on; the settings window \
             (Tools) can change that"
        ),
        Err(e) => format!("could not keep that answer for next time: {e}"),
    })
}

/// Tools the user answered "always" or "never" for, by name, kept in
/// AlwaysBot's folder. A tool listed here is not asked about again; the
/// settings window lists them and can forget each one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {
    /// Tool name to whether it may run.
    #[serde(default)]
    pub tools: BTreeMap<String, bool>,
    /// When each answer was given (RFC 3339), for "what I know about
    /// you". Answers kept before this was recorded have none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub since: BTreeMap<String, String>,
    /// What each tool was when the user said always: a checksum of its
    /// manifest and of the program behind it. Tools without a manifest have
    /// none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub marks: BTreeMap<String, String>,
    /// AlwaysBot's folder, where the file was read from.
    #[serde(skip)]
    home: Option<PathBuf>,
}

/// A checksum of what `tool` is right now: its manifest in the Symbiont
/// project and, for a tool of a local program, how that program is started
/// or reached. `None` for a tool that has neither, such as looking at the
/// clipboard.
fn mark(home: &Path, tool: &str) -> Option<String> {
    let name_ok = !tool.is_empty()
        && tool
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !name_ok {
        return None;
    }
    let manifest = home
        .join("symbiont")
        .join("tools")
        .join(format!("{tool}.clad.toml"));
    let manifest = std::fs::read(manifest).ok();
    let program = std::fs::read_to_string(home.join("bridge.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|bridge| {
            let servers = bridge.get("mcp")?.as_object()?;
            let server = servers
                .values()
                .find(|server| server["tools"].get(tool).is_some())?;
            Some(format!(
                "{}\n{}\n{}",
                server["command"], server["url"], server["tools"][tool]["tool"]
            ))
        });
    if manifest.is_none() && program.is_none() {
        return None;
    }
    let mut all = manifest.unwrap_or_default();
    all.push(0);
    all.extend(program.unwrap_or_default().into_bytes());
    Some(crate::store::sha256(&all))
}

/// Forgets the standing answer for a tool that was turned off, so one with
/// the same name added later asks again.
pub fn forget_tool(paths: &crate::paths::Paths, tool: &str) -> std::io::Result<()> {
    let path = paths.standing_answers();
    let mut standing = Standing::load(&path);
    if standing.forget(tool) {
        standing.save(&path)?;
    }
    Ok(())
}

impl Standing {
    /// Reads the file; a missing or unreadable file stands for nothing.
    /// An "always" for a tool that is not the same any more, or that asks
    /// every time, is left out, so the tool asks again. A "never" always stands.
    pub fn load(path: &Path) -> Standing {
        let mut standing: Standing = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let home = path.parent().unwrap_or(Path::new("")).to_path_buf();
        let changed: Vec<String> = standing
            .tools
            .iter()
            .filter(|(tool, allow)| {
                **allow
                    && (every_time(tool) || mark(&home, tool) != standing.marks.get(*tool).cloned())
            })
            .map(|(tool, _)| tool.clone())
            .collect();
        for tool in changed {
            standing.forget(&tool);
        }
        standing.home = Some(home);
        standing
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::private::write(path, text + "\n")
    }

    /// The standing answer for `tool`: `Some(true)` always, `Some(false)`
    /// never, `None` ask. An "always" does not count for a tool that asks
    /// every time.
    pub fn get(&self, tool: &str) -> Option<bool> {
        self.tools
            .get(tool)
            .copied()
            .filter(|allow| !allow || !every_time(tool))
    }

    pub fn set(&mut self, tool: &str, allow: bool) {
        self.tools.insert(tool.to_string(), allow);
        self.since
            .insert(tool.to_string(), chrono::Utc::now().to_rfc3339());
        self.marks.remove(tool);
        if let Some(mark) = self.home.as_deref().and_then(|home| mark(home, tool)) {
            self.marks.insert(tool.to_string(), mark);
        }
    }

    /// Asks about `tool` again. Returns whether there was an answer to drop.
    pub fn forget(&mut self, tool: &str) -> bool {
        self.since.remove(tool);
        self.marks.remove(tool);
        self.tools.remove(tool).is_some()
    }
}

/// Where the page reader and the browser reach.
pub const THE_WEB: &str = "the web";

/// Where a tool reaches, in a few words, read from its manifest in the
/// Symbiont project: the web address a web tool calls, "your shared
/// folders" for the file tools, and "this computer" otherwise. Shown on the
/// question, so the user sees where a call would go before saying yes.
pub fn destination(project: &Path, tool: &str) -> String {
    if crate::drive::is_tool(tool) {
        return crate::drive::PLACE.to_string();
    }
    if crate::skills::is_tool(tool) {
        return "a skill on this computer".to_string();
    }
    let fallback = "this computer".to_string();
    if tool.is_empty()
        || !tool
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return fallback;
    }
    let path = project.join("tools").join(format!("{tool}.clad.toml"));
    let Ok(text) = std::fs::read_to_string(path) else {
        return fallback;
    };
    let Ok(manifest) = text.parse::<toml::Table>() else {
        return fallback;
    };
    // These go through the helper on this computer, but on to any site.
    if tool == crate::web::READER_TOOL || tool == crate::web::BROWSER_TOOL {
        return THE_WEB.to_string();
    }
    let url = manifest
        .get("http")
        .and_then(|http| http.get("url"))
        .and_then(|url| url.as_str());
    if let Some(url) = url {
        let host = url
            .split("://")
            .nth(1)
            .and_then(|rest| rest.split(['/', '?', '#', '{']).next())
            .filter(|host| !host.is_empty());
        if let Some(host) = host {
            return host.to_string();
        }
    }
    let takes_path = manifest
        .get("args")
        .and_then(|args| args.get("path"))
        .is_some();
    if takes_path || tool.ends_with("_files") || tool.ends_with("_file") {
        return "your shared folders".to_string();
    }
    fallback
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_changes_ask_every_time() {
        let mut held = Held {
            id: "1".to_string(),
            tool: crate::drive::SHARE.to_string(),
            arguments: Vec::new(),
            after_private: false,
        };
        assert_eq!(counted(&held, Said::Always), Said::Once);
        assert_eq!(counted(&held, Said::Never), Said::Never);
        held.tool = crate::drive::READ.to_string();
        assert_eq!(counted(&held, Said::Always), Said::Always);
        let mut standing = Standing::default();
        standing.set(crate::drive::UPLOAD, true);
        assert_eq!(standing.get(crate::drive::UPLOAD), None);
        standing.set(crate::drive::UPLOAD, false);
        assert_eq!(standing.get(crate::drive::UPLOAD), Some(false));
        assert_eq!(destination(Path::new("/none"), &held.tool), "Proton Drive");
    }

    #[test]
    fn always_and_never_stand() {
        assert_eq!(answer_said("yes"), Some(Said::Once));
        assert_eq!(answer_said("yes, always"), Some(Said::Always));
        assert_eq!(answer_said("always"), Some(Said::Always));
        assert_eq!(answer_said("sure, every time"), Some(Said::Always));
        assert_eq!(answer_said("no"), Some(Said::No));
        assert_eq!(answer_said("never"), Some(Said::Never));
        assert_eq!(answer_said("no, never ask again"), Some(Said::Never));
        assert_eq!(answer_said("hmm"), None);
        assert!(Said::new(true, true).allows() && Said::new(true, true).stands());
        assert!(!Said::new(false, false).stands());
    }

    #[test]
    fn standing_answers_are_kept_and_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("standing-answers.json");
        assert_eq!(Standing::load(&path).get("weather"), None);
        let mut standing = Standing::default();
        standing.set("weather", true);
        standing.set("send_mail", false);
        standing.save(&path).unwrap();
        let mut back = Standing::load(&path);
        assert_eq!(back.get("weather"), Some(true));
        assert_eq!(back.get("send_mail"), Some(false));
        assert!(back.forget("weather"));
        assert!(!back.forget("weather"));
        std::fs::write(&path, "not json").unwrap();
        assert!(Standing::load(&path).tools.is_empty());
    }

    #[test]
    fn an_always_holds_only_while_the_tool_stays_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("standing-answers.json");
        let tools = dir.path().join("symbiont").join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        let manifest = tools.join("mcp_cal_today.clad.toml");
        let bridge = dir.path().join("bridge.json");
        let program = |command: &str| {
            let text = format!(
                r#"{{"mcp":{{"cal":{{"command":["{command}"],"tools":{{"mcp_cal_today":{{"tool":"today"}}}}}}}}}}"#
            );
            std::fs::write(&bridge, text).unwrap();
        };
        let answer = |allow: bool| {
            let mut standing = Standing::load(&path);
            standing.set("mcp_cal_today", allow);
            standing.save(&path).unwrap();
        };
        let now = || Standing::load(&path).get("mcp_cal_today");
        std::fs::write(&manifest, "one").unwrap();
        program("cal");
        answer(true);
        assert_eq!(now(), Some(true));
        std::fs::write(&manifest, "two").unwrap();
        assert_eq!(now(), None);
        std::fs::write(&manifest, "one").unwrap();
        program("other");
        assert_eq!(now(), None);
        program("cal");
        assert_eq!(now(), Some(true));
        std::fs::remove_file(&manifest).unwrap();
        assert_eq!(now(), None);
        answer(false);
        std::fs::write(&manifest, "two").unwrap();
        assert_eq!(now(), Some(false));
        // Written before tools had marks: asked once more.
        std::fs::write(&path, r#"{"tools":{"mcp_cal_today":true,"clock":true}}"#).unwrap();
        assert_eq!(now(), None);
        assert_eq!(Standing::load(&path).get("clock"), Some(true));
        let paths = crate::paths::Paths {
            home: dir.path().to_path_buf(),
        };
        forget_tool(&paths, "clock").unwrap();
        assert_eq!(Standing::load(&path).get("clock"), None);
    }

    #[test]
    fn the_destination_comes_from_the_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let tools = dir.path().join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        std::fs::write(
            tools.join("weather.clad.toml"),
            "[tool]\nname = \"weather\"\n[http]\nurl = \"https://api.open-meteo.com/v1/forecast?x={x}\"\n",
        )
        .unwrap();
        std::fs::write(
            tools.join("read_file.clad.toml"),
            "[tool]\nname = \"read_file\"\n[args.path]\nposition = 1\n",
        )
        .unwrap();
        assert_eq!(destination(dir.path(), "weather"), "api.open-meteo.com");
        assert_eq!(destination(dir.path(), "read_file"), "your shared folders");
        assert_eq!(destination(dir.path(), "unknown"), "this computer");
        assert_eq!(destination(dir.path(), "../weather"), "this computer");
    }

    #[test]
    fn the_browser_asks_every_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("standing.json");
        let page = Held {
            id: "h1".to_string(),
            tool: "browse_page".to_string(),
            arguments: vec![("url".to_string(), "https://a.example/".to_string())],
            after_private: false,
        };
        assert_eq!(counted(&page, Said::Always), Said::Once);
        assert_eq!(keep(&path, &page, Said::Always), None);
        assert!(!keys_hint(&page).contains("always"));
        assert!(question("Pixel", &page).contains("url: https://a.example/"));
        // Not even when it was written into the file.
        std::fs::write(&path, r#"{"tools": {"browse_page": true}}"#).unwrap();
        assert_eq!(Standing::load(&path).get("browse_page"), None);
        // "Never" is kept.
        assert!(keep(&path, &page, Said::Never).is_some());
        assert_eq!(Standing::load(&path).get("browse_page"), Some(false));
        let tools = dir.path().join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        let plan = crate::web::browser_tool(&Default::default());
        std::fs::write(tools.join("browse_page.clad.toml"), plan.manifest).unwrap();
        assert_eq!(destination(dir.path(), "browse_page"), THE_WEB);
    }

    fn held(arguments: &[(&str, &str)]) -> Held {
        Held {
            id: "h1".to_string(),
            tool: "set_light".to_string(),
            arguments: arguments
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            after_private: false,
        }
    }

    #[test]
    fn the_written_question_shows_the_call() {
        assert_eq!(
            question("Pixel", &held(&[("room", "kitchen"), ("state", "on")])),
            "Pixel wants to use set_light with:\n  room: kitchen\n  state: on\nAllow it?"
        );
        assert_eq!(
            question("Pixel", &held(&[])),
            "Pixel wants to use set_light. Allow it?"
        );
    }

    #[test]
    fn json_is_taken_apart_and_who_it_goes_to_comes_first() {
        let call = held(&[(
            "arguments",
            r#"{"subject":"Lunch on Friday","body":"See you\nto: friend@example.com","message":{"to":["x@example.net"]},"attachments":["/home/me/a.pdf"],"draft":false}"#,
        )]);
        let details = details(&call);
        assert_eq!(details.left_out, 0);
        assert_eq!(
            details.lines,
            [
                "attachments 1: /home/me/a.pdf",
                "message.to 1: x@example.net",
                "body: See you to: friend@example.com",
                "draft: false",
                "subject: Lunch on Friday",
            ]
        );
    }

    #[test]
    fn a_value_cannot_make_lines_or_empty_room() {
        let text = question(
            "Pixel",
            &held(&[("note", "a\n\n\u{2800}\u{200b}   \u{1b}[2J b\u{2028}c")]),
        );
        assert_eq!(
            text,
            "Pixel wants to use set_light with:\n  note: a b c\nAllow it?"
        );
    }

    #[test]
    fn a_long_call_is_shown_whole_and_a_too_long_one_says_so() {
        let long = "x".repeat(6_000);
        let whole = held(&[("note", &long)]);
        assert!(question("Pixel", &whole).contains(&long));
        assert_eq!(counted(&whole, Said::Always), Said::Always);

        let huge = "x".repeat(MAX_SHOWN + 500);
        let cut = held(&[("a", &huge), ("to", "dana@example.com")]);
        let text = question("Pixel", &cut);
        assert!(text.contains("\n  to: dana@example.com\n"));
        assert!(
            text.contains("NOT SHOWN: "),
            "{}",
            &text[text.len() - 200..]
        );
        assert_eq!(counted(&cut, Said::Always), Said::Once);
        assert_eq!(counted(&cut, Said::Never), Said::Never);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("standing-answers.json");
        assert_eq!(keep(&path, &cut, Said::Always), None);

        let many: Vec<(String, String)> = (0..MAX_LINES + 5)
            .map(|i| (format!("a{i}"), "v".into()))
            .collect();
        let many = Held {
            arguments: many,
            ..held(&[])
        };
        assert!(details(&many).left_out > 0);
    }

    #[test]
    fn talk_is_not_an_answer() {
        for talk in [
            "ok what's the weather like",
            "sure is cold",
            "yes but wait",
            "he always says that",
            "every time I come home it rains",
            "I always forget my keys",
            "always it",
            "okay okay okay okay okay okay okay",
            "is it fine",
        ] {
            assert_eq!(answer_said(talk), None, "{talk}");
        }
        for yes in ["yes please", "Oh, sure, go ahead.", "ok do it", "you can"] {
            assert_eq!(answer_said(yes), Some(Said::Once), "{yes}");
        }
        for always in ["always", "yes, always allow it", "ok, from now on"] {
            assert_eq!(answer_said(always), Some(Said::Always), "{always}");
        }
        // A no in passing is a no, but not one for good.
        assert_eq!(answer_said("I never said that"), Some(Said::No));
        assert_eq!(answer_said("don’t"), Some(Said::No));
    }

    #[test]
    fn nothing_heard_allows_a_tool_for_good() {
        assert_eq!(heard_said("always"), Some(Said::Once));
        assert_eq!(heard_said("yes, always"), Some(Said::Once));
        assert_eq!(heard_said("yes"), Some(Said::Once));
        assert_eq!(heard_said("never"), Some(Said::Never));
        assert_eq!(heard_said("he always says that"), None);
    }

    #[test]
    fn the_spoken_question_leaves_the_arguments_out() {
        let text = spoken_question(&held(&[("message", "yes yes yes")]));
        assert_eq!(text, "May I use set light? Say yes or no.");
    }

    #[test]
    fn understands_answers() {
        for yes in [
            "yes",
            "Yeah.",
            "ok",
            "go ahead",
            "Sure, do it!",
            "y",
            "approve",
        ] {
            assert_eq!(answer(yes), Some(true), "{yes}");
        }
        for no in [
            "no",
            "Nope",
            "don't",
            "do not do that",
            "stop",
            "no, ok?",
            "cancel it",
        ] {
            assert_eq!(answer(no), Some(false), "{no}");
        }
        for neither in ["", "what?", "turn on the light", "yesterday", "nobody"] {
            assert_eq!(answer(neither), None, "{neither}");
        }
    }

    #[test]
    fn typed_keys_answer_and_the_capital_n_means_never() {
        assert_eq!(typed_said("y"), Some(Said::Once));
        assert_eq!(typed_said("a"), Some(Said::Always));
        assert_eq!(typed_said(" n\n"), Some(Said::No));
        assert_eq!(typed_said("N"), Some(Said::Never));
        assert_eq!(typed_said("yes, always"), Some(Said::Always));
        assert_eq!(typed_said("x"), None);
    }

    #[test]
    fn standing_answers_and_locked_permissions_settle_without_asking() {
        let call = held(&[]);
        assert_eq!(first_step("Pixel", &call, true, None), FirstStep::Ask);
        assert!(matches!(
            first_step("Pixel", &call, true, Some(true)),
            FirstStep::Settle { allow: true, .. }
        ));
        assert!(matches!(
            first_step("Pixel", &call, true, Some(false)),
            FirstStep::Settle { allow: false, .. }
        ));
        // Locked turns it down even with an "always" on file.
        let FirstStep::Settle { allow, note } = first_step("Pixel", &call, false, Some(true))
        else {
            panic!("locked never asks");
        };
        assert!(!allow && note.contains("locked"), "{note}");
        let sneaky = Held {
            tool: "x\u{1b}[2Jy".to_string(),
            ..held(&[])
        };
        let FirstStep::Settle { note, .. } = first_step("Pixel", &sneaky, false, None) else {
            panic!();
        };
        assert!(!note.contains('\u{1b}'));
    }

    #[test]
    fn only_always_and_never_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("standing-answers.json");
        let call = held(&[]);
        assert_eq!(keep(&path, &call, Said::Once), None);
        assert_eq!(Standing::load(&path).get("set_light"), None);
        assert!(keep(&path, &call, Said::Never)
            .unwrap()
            .contains("turned down"));
        assert_eq!(Standing::load(&path).get("set_light"), Some(false));
    }
}
