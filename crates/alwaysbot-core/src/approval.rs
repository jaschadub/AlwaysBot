//! Asking the user before a tool runs: how the question reads and how an
//! answer is understood.
//!
//! Symbiont holds a tool call that needs approval until someone answers.
//! The front ends fetch the held call, put it to the user here, and pass the
//! answer back. Everything about a held call comes from the model, so it is
//! shown as plain, shortened text and never spoken in full: the question
//! said out loud names only the tool, so the bot cannot be made to say "yes"
//! to itself.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// A tool call that waits for the user's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    /// Symbiont's id for the held call.
    pub id: String,
    /// The tool's name.
    pub tool: String,
    /// The call's arguments, as the model gave them.
    pub arguments: Vec<(String, String)>,
}

/// At most this many arguments are shown.
const MAX_ARGUMENTS: usize = 6;
/// Each shown value is cut to this many characters.
const MAX_VALUE: usize = 80;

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

/// The question as written in the chat, with the call's arguments.
pub fn question(bot: &str, held: &Held) -> String {
    let mut text = format!("{bot} wants to use {}", plain(&held.tool, 60));
    let shown: Vec<String> = held
        .arguments
        .iter()
        .take(MAX_ARGUMENTS)
        .map(|(name, value)| format!("{}: {}", plain(name, 32), plain(value, MAX_VALUE)))
        .collect();
    if !shown.is_empty() {
        text.push_str(" (");
        text.push_str(&shown.join(", "));
        if held.arguments.len() > MAX_ARGUMENTS {
            text.push_str(", …");
        }
        text.push(')');
    }
    text.push_str(". Allow it?");
    text
}

/// The question as said out loud: the tool's name and nothing the model
/// chose beyond it.
pub fn spoken_question(held: &Held) -> String {
    format!(
        "May I use {}? Say yes, no, always or never.",
        spoken_tool(&held.tool)
    )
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
    "do it",
    "please do",
    "fine",
    "affirmative",
    "y",
];

/// Whether `phrase` appears in `words` as whole words.
fn says(words: &[String], phrase: &str) -> bool {
    let wanted: Vec<&str> = phrase.split(' ').collect();
    words
        .windows(wanted.len())
        .any(|window| window.iter().zip(&wanted).all(|(a, b)| a == b))
}

/// Reads a typed or spoken answer. Anything that sounds like no is no, even
/// next to a yes ("no, don't do it, ok?"); `None` means it was not an answer.
pub fn answer(text: &str) -> Option<bool> {
    let words: Vec<String> = text
        .to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect();
    if NO.iter().any(|phrase| says(&words, phrase)) {
        Some(false)
    } else if YES.iter().any(|phrase| says(&words, phrase)) {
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

/// Reads a typed or spoken answer, with "always" and "never": "always" (or
/// "yes, always") lets the tool run from now on, "never" turns it down from
/// now on. Anything with a no in it is no; `None` is not an answer.
pub fn answer_said(text: &str) -> Option<Said> {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|word| !word.is_empty())
        .collect();
    if words.contains(&"never") {
        return Some(Said::Never);
    }
    let always = words.contains(&"always") || lower.contains("every time");
    match answer(text) {
        Some(true) => Some(if always { Said::Always } else { Said::Once }),
        Some(false) => Some(Said::No),
        None if always => Some(Said::Always),
        None => None,
    }
}

/// The keys that answer a question in the terminal, as shown next to it.
pub const KEYS_HINT: &str = "y yes · a always · n no · N never";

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
}

impl Standing {
    /// Reads the file; a missing or unreadable file stands for nothing.
    pub fn load(path: &Path) -> Standing {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(path, text + "\n")
    }

    /// The standing answer for `tool`: `Some(true)` always, `Some(false)`
    /// never, `None` ask.
    pub fn get(&self, tool: &str) -> Option<bool> {
        self.tools.get(tool).copied()
    }

    pub fn set(&mut self, tool: &str, allow: bool) {
        self.tools.insert(tool.to_string(), allow);
        self.since
            .insert(tool.to_string(), chrono::Utc::now().to_rfc3339());
    }

    /// Asks about `tool` again. Returns whether there was an answer to drop.
    pub fn forget(&mut self, tool: &str) -> bool {
        self.since.remove(tool);
        self.tools.remove(tool).is_some()
    }
}

/// Where a tool reaches, in a few words, read from its manifest in the
/// Symbiont project: the web address a web tool calls, "your shared
/// folders" for the file tools, and "this computer" otherwise. Shown on the
/// question, so the user sees where a call would go before saying yes.
pub fn destination(project: &Path, tool: &str) -> String {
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
        assert_eq!(Standing::load(&path), Standing::default());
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

    fn held(arguments: &[(&str, &str)]) -> Held {
        Held {
            id: "h1".to_string(),
            tool: "set_light".to_string(),
            arguments: arguments
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    #[test]
    fn the_written_question_shows_the_call() {
        assert_eq!(
            question("Pixel", &held(&[("room", "kitchen"), ("state", "on")])),
            "Pixel wants to use set_light (room: kitchen, state: on). Allow it?"
        );
        assert_eq!(
            question("Pixel", &held(&[])),
            "Pixel wants to use set_light. Allow it?"
        );
    }

    #[test]
    fn model_text_is_shortened_and_kept_on_one_line() {
        let long = "x".repeat(500);
        let text = question("Pixel", &held(&[("note", &format!("a\nb\u{1b}[2J{long}"))]));
        assert!(!text.contains('\n') && !text.contains('\u{1b}'));
        assert!(text.chars().count() < 160, "{text}");
        let many: Vec<(String, String)> = (0..10).map(|i| (format!("a{i}"), "v".into())).collect();
        let text = question(
            "Pixel",
            &Held {
                arguments: many,
                ..held(&[])
            },
        );
        assert!(text.contains("a5: v, …)"));
        assert!(!text.contains("a6"));
    }

    #[test]
    fn the_spoken_question_leaves_the_arguments_out() {
        let text = spoken_question(&held(&[("message", "yes yes yes")]));
        assert_eq!(text, "May I use set light? Say yes, no, always or never.");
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
