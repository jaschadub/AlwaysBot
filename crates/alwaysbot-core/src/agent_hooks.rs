//! Codex and Antigravity do not list their sessions, but both can run a
//! command when something happens in one. When the user turns that on,
//! AlwaysBot adds its command to the tool's own hooks file, and the canvas's
//! agents sheet shows what was heard.
//!
//! The file is the user's: everything else in it stays, in its order, and
//! a file that cannot be read as JSON is left alone. Of an event only the
//! session, its folder, its state and the name of a tool that asks are
//! kept, never what was written or run. The answer to a hook never decides
//! anything: a session goes on as if AlwaysBot were not there.

use std::collections::hash_map::DefaultHasher;
use std::collections::BTreeMap;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::de::{MapAccess, SeqAccess, Visitor};
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Number, Value};

use crate::agent_running::{same, Running};
use crate::paths::expand_home;

/// How the command is told from the user's own hooks.
const MARK: &str = " agents heard ";
/// The name of AlwaysBot's entry in Antigravity's file.
const ENTRY: &str = "alwaysbot-agents-sheet";
/// Seconds a tool waits for the command; it takes a few milliseconds.
const PATIENCE: u32 = 3;
/// Helpers of one session that are kept count of.
const MAX_HELPERS: usize = 64;
const HOUR: i64 = 3600;
/// An idle session is dropped after this long without news, in seconds.
/// Codex tells of a closed session about a minute later, Antigravity never.
const IDLE_FOR: i64 = 2 * HOUR;
/// One that works or asks, when its program is known to run and when not.
const BUSY_FOR: i64 = 72 * HOUR;
const BUSY_UNKNOWN_FOR: i64 = 12 * HOUR;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    Codex,
    Antigravity,
}

impl Tool {
    pub const ALL: [Tool; 2] = [Tool::Codex, Tool::Antigravity];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Codex => "Codex",
            Tool::Antigravity => "Antigravity",
        }
    }

    /// Its name in commands and file names.
    pub fn id(self) -> &'static str {
        match self {
            Tool::Codex => "codex",
            Tool::Antigravity => "antigravity",
        }
    }

    /// The tool's hooks file for this user.
    pub fn file(self) -> PathBuf {
        match self {
            Tool::Codex => std::env::var_os("CODEX_HOME")
                .filter(|home| !home.is_empty())
                .map_or_else(|| expand_home("~/.codex"), PathBuf::from)
                .join("hooks.json"),
            Tool::Antigravity => expand_home("~/.gemini/config/hooks.json"),
        }
    }

    /// Whether this user seems to have the tool.
    pub fn is_here(self) -> bool {
        match self {
            Tool::Codex => crate::program::found("codex"),
            Tool::Antigravity => {
                ["agy", "antigravity"]
                    .into_iter()
                    .any(crate::program::found)
                    || expand_home("~/.gemini/antigravity").is_dir()
            }
        }
    }

    fn events(self) -> &'static [&'static str] {
        match self {
            Tool::Codex => &[
                "SessionStart",
                "UserPromptSubmit",
                "PermissionRequest",
                "PostToolUse",
                "SubagentStart",
                "SubagentStop",
                "Stop",
                "Interrupt",
                "SessionEnd",
            ],
            // Not PreToolUse: what a hook prints there decides whether the
            // tool may run.
            Tool::Antigravity => &["SessionStart", "PreInvocation", "Stop"],
        }
    }

    /// What the command prints so that the session goes on unchanged.
    pub fn reply(self, event: &Value) -> &'static str {
        match self {
            // Silence means "go on" for every event.
            Tool::Codex => "",
            // Anything but "continue" lets it stop, as it was about to.
            Tool::Antigravity if event["hookEventName"] == "Stop" => "{\"decision\":\"stop\"}",
            Tool::Antigravity => "{}",
        }
    }

    /// Whether a session of the tool runs in a program of this name.
    #[cfg(target_os = "linux")]
    fn runs_as(self, program: &str) -> bool {
        match self {
            Tool::Codex => program.starts_with("codex"),
            Tool::Antigravity => program == "agy" || program.starts_with("antigravity"),
        }
    }
}

/// The command for a hooks file. It is run by `sh`, or on Windows by `cmd`
/// or PowerShell.
pub fn command(tool: Tool, program: &Path) -> String {
    let program = program.display().to_string();
    if cfg!(windows) {
        return command_on_windows(tool, &program);
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+:".contains(c);
    let program = if program.chars().all(plain) {
        program
    } else {
        format!("'{}'", program.replace('\'', "'\\''"))
    };
    // A failing command must never hold the session up: Codex takes the
    // status 2 for a no, and that is also what an unknown command ends with.
    format!("{program}{MARK}{} || exit 0", tool.id())
}

/// Reads the same to `cmd` and to every PowerShell: Windows' own has no
/// `||`, and takes a quoted path at the start for a text, not a program. A
/// missing program ends with 1 in both, which holds nothing up.
fn command_on_windows(tool: Tool, program: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+:\\".contains(c);
    if program.chars().all(plain) {
        format!("{program}{MARK}{}", tool.id())
    } else {
        format!("cmd /d /c \"{program}\"{MARK}{}", tool.id())
    }
}

/// The full path of AlwaysBot's program for that command: a tool started
/// from a menu may not have the terminal's `PATH`.
pub fn program_at(program: &Path) -> PathBuf {
    let bare = program.to_str().filter(|_| program.is_relative());
    bare.and_then(crate::autostart::on_path)
        .unwrap_or_else(|| program.to_path_buf())
}

/// Whether AlwaysBot's command is in the tool's hooks file.
pub fn is_on(tool: Tool) -> bool {
    fs::read_to_string(tool.file()).is_ok_and(|text| text.contains(&format!("{MARK}{}", tool.id())))
}

/// Whether the tool runs AlwaysBot's command: Codex notes in its settings
/// which hooks the user trusts, and skips the others without a word. `None`
/// when that cannot be told.
pub fn is_trusted(tool: Tool) -> Option<bool> {
    let file = match tool {
        Tool::Codex => tool.file(),
        Tool::Antigravity => return None,
    };
    let hooks = serde_json::from_str(&fs::read_to_string(&file).ok()?).ok()?;
    let settings = match fs::read_to_string(file.with_file_name("config.toml")) {
        Ok(text) => text.parse().ok()?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => toml::Table::new(),
        Err(_) => return None,
    };
    trusts(&hooks, &settings)
}

fn trusts(hooks: &Value, settings: &toml::Table) -> Option<bool> {
    // One event stands for all: Codex asks about them together. It names a
    // hook by its file, event and place.
    let groups = hooks["hooks"]["Stop"].as_array()?;
    let ours = |hook: &Value| hook["command"].as_str().is_some_and(|c| c.contains(MARK));
    let (group, hook) = groups.iter().enumerate().find_map(|(at, group)| {
        let inside = group["hooks"].as_array()?.iter().position(ours)?;
        Some((at, inside))
    })?;
    let end = format!("hooks.json:stop:{group}:{hook}");
    let state = settings
        .get("hooks")
        .and_then(|hooks| hooks.get("state")?.as_table());
    let noted = state.and_then(|state| state.iter().find(|(name, _)| name.ends_with(&end)));
    Some(noted.is_some_and(|(_, note)| {
        note.get("trusted_hash").is_some()
            && note.get("enabled").and_then(toml::Value::as_bool) != Some(false)
    }))
}

/// Adds AlwaysBot's command to the tool's hooks file, or takes it out.
/// Says whether the file changed.
pub fn switch(file: &Path, tool: Tool, command: Option<&str>) -> Result<bool, String> {
    // A link, as people keep their settings in a repository, stays one.
    let file = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let shown = file.display();
    let before = match fs::read_to_string(&file) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{shown} could not be read: {e}")),
    };
    let text = before.as_deref().unwrap_or_default();
    let Some(after) =
        changed(text, tool, command).map_err(|why| format!("{shown} was left as it is: {why}"))?
    else {
        return Ok(false);
    };
    let write = || -> io::Result<()> {
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let temporary = file.with_extension("json.alwaysbot-new");
        fs::write(&temporary, after)?;
        if before.is_some() {
            fs::set_permissions(&temporary, fs::metadata(&file)?.permissions())?;
        }
        fs::rename(&temporary, &file)
    };
    write().map_err(|e| format!("{shown} could not be written: {e}"))?;
    Ok(true)
}

/// The text of a hooks file with `command` in it, or without AlwaysBot's
/// when there is none; `None` when that changes nothing.
fn changed(text: &str, tool: Tool, command: Option<&str>) -> Result<Option<String>, String> {
    let mut json = if text.trim().is_empty() {
        Json::Object(Vec::new())
    } else {
        serde_json::from_str(text).map_err(|e| format!("it is not valid JSON ({e})"))?
    };
    let before = json.clone();
    let hooks = match tool {
        Tool::Codex => {
            take_out(&mut json)?;
            if command.is_some() {
                Some(json.object()?.entry("hooks"))
            } else {
                None
            }
        }
        Tool::Antigravity => {
            let entries = json.object()?;
            match command {
                None => {
                    entries.retain(|(name, _)| name != ENTRY);
                    None
                }
                Some(_) => {
                    let entry = entries.entry(ENTRY);
                    *entry = Json::Object(Vec::new());
                    Some(entry)
                }
            }
        }
    };
    if let (Some(hooks), Some(command)) = (hooks, command) {
        let handler = Json::Object(vec![
            ("type".into(), Json::Text("command".into())),
            ("command".into(), Json::Text(command.into())),
            ("timeout".into(), Json::Number(PATIENCE.into())),
        ]);
        for event in tool.events() {
            // Last, since Codex remembers which hooks the user trusts by
            // their place.
            let list = hooks.object()?.entry_or(event, Json::Array(Vec::new()));
            let Json::Array(list) = list else {
                return Err(format!("\"{event}\" is not a list"));
            };
            list.push(match tool {
                Tool::Codex => {
                    Json::Object(vec![("hooks".into(), Json::Array(vec![handler.clone()]))])
                }
                Tool::Antigravity => handler.clone(),
            });
        }
    }
    if json == before {
        return Ok(None);
    }
    let mut out = serde_json::to_string_pretty(&json).map_err(|e| e.to_string())?;
    out.push('\n');
    Ok(Some(out))
}

/// Takes AlwaysBot's command out of a Codex hooks file, with the groups and
/// lists that held nothing else.
fn take_out(json: &mut Json) -> Result<(), String> {
    let Some(at) = json.object()?.iter().position(|(name, _)| name == "hooks") else {
        return Ok(());
    };
    let ours = |handler: &Json| match handler {
        Json::Object(fields) => fields.iter().any(|(name, value)| {
            name == "command" && matches!(value, Json::Text(text) if text.contains(MARK))
        }),
        _ => false,
    };
    let events = json.object()?[at].1.object()?;
    let mut touched = false;
    events.retain_mut(|(_, groups)| {
        let Json::Array(groups) = groups else {
            return true;
        };
        let mut here = false;
        groups.retain_mut(|group| {
            let Json::Object(fields) = group else {
                return true;
            };
            let Some((_, Json::Array(handlers))) =
                fields.iter_mut().find(|(name, _)| name == "hooks")
            else {
                return true;
            };
            let count = handlers.len();
            handlers.retain(|handler| !ours(handler));
            let taken = handlers.len() < count;
            here |= taken;
            !(taken && handlers.is_empty())
        });
        touched |= here;
        !(here && groups.is_empty())
    });
    if touched && events.is_empty() {
        json.object()?.remove(at);
    }
    Ok(())
}

/// JSON that keeps the order of its fields, so that a user's file reads as
/// they wrote it.
#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(Number),
    Text(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    fn object(&mut self) -> Result<&mut Vec<(String, Json)>, String> {
        match self {
            Json::Object(fields) => Ok(fields),
            _ => Err("it is not laid out as a hooks file".to_string()),
        }
    }
}

trait Fields {
    /// The field `name`, added when missing.
    fn entry_or(&mut self, name: &str, new: Json) -> &mut Json;
    fn entry(&mut self, name: &str) -> &mut Json {
        self.entry_or(name, Json::Object(Vec::new()))
    }
}

impl Fields for Vec<(String, Json)> {
    fn entry_or(&mut self, name: &str, new: Json) -> &mut Json {
        let at = self
            .iter()
            .position(|(field, _)| field == name)
            .unwrap_or_else(|| {
                self.push((name.to_string(), new));
                self.len() - 1
            });
        &mut self[at].1
    }
}

impl Serialize for Json {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Json::Null => serializer.serialize_unit(),
            Json::Bool(value) => serializer.serialize_bool(*value),
            Json::Number(value) => value.serialize(serializer),
            Json::Text(value) => serializer.serialize_str(value),
            Json::Array(list) => {
                let mut out = serializer.serialize_seq(Some(list.len()))?;
                for value in list {
                    out.serialize_element(value)?;
                }
                out.end()
            }
            Json::Object(fields) => {
                let mut out = serializer.serialize_map(Some(fields.len()))?;
                for (name, value) in fields {
                    out.serialize_entry(name, value)?;
                }
                out.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Any;
        impl<'de> Visitor<'de> for Any {
            type Value = Json;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("JSON")
            }
            fn visit_unit<E>(self) -> Result<Json, E> {
                Ok(Json::Null)
            }
            fn visit_bool<E>(self, value: bool) -> Result<Json, E> {
                Ok(Json::Bool(value))
            }
            fn visit_i64<E>(self, value: i64) -> Result<Json, E> {
                Ok(Json::Number(value.into()))
            }
            fn visit_u64<E>(self, value: u64) -> Result<Json, E> {
                Ok(Json::Number(value.into()))
            }
            fn visit_f64<E>(self, value: f64) -> Result<Json, E> {
                Ok(Number::from_f64(value).map_or(Json::Null, Json::Number))
            }
            fn visit_str<E>(self, value: &str) -> Result<Json, E> {
                Ok(Json::Text(value.to_string()))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Json, A::Error> {
                let mut out = Vec::new();
                while let Some(value) = list.next_element()? {
                    out.push(value);
                }
                Ok(Json::Array(out))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
                let mut out = Vec::new();
                while let Some(field) = map.next_entry()? {
                    out.push(field);
                }
                Ok(Json::Object(out))
            }
        }
        deserializer.deserialize_any(Any)
    }
}

/// What a session was last heard doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Doing {
    Working,
    Asking,
    Idle,
}

/// A session, from its hooks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heard {
    pub tool: Tool,
    /// The folder it works in.
    pub folder: String,
    /// What the session itself does, apart from its helpers.
    pub doing: Doing,
    /// The tool it asks to use.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub wants: String,
    /// Its helpers that work, by a hash of their id, each with the tool it
    /// asks to use if it asks. They can go on after the session's own turn.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub helpers: BTreeMap<String, Option<String>>,
    /// The first and the last news of it, in Unix seconds.
    pub began: i64,
    pub at: i64,
    /// The program it runs in, where that is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<Process>,
}

impl Heard {
    /// What the session and its helpers do, taken together, and the tool
    /// that one of them asks to use.
    pub fn state(&self) -> (Doing, &str) {
        if self.doing == Doing::Asking {
            return (Doing::Asking, &self.wants);
        }
        match self.helpers.values().flatten().next() {
            Some(wants) => (Doing::Asking, wants),
            None if !self.helpers.is_empty() => (Doing::Working, ""),
            None => (self.doing, ""),
        }
    }
}

/// A running program. The start tells it from a later one with its number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Process {
    id: u32,
    started: u64,
}

/// What an event says of its session, or of a helper in it.
#[derive(Debug, PartialEq, Eq)]
enum News {
    Is(Doing, String),
    /// A session is closed, or a helper is done.
    Ended,
}

/// The helper an event is about. All of them have the id of the session
/// they work for, too.
fn helper(tool: Tool, event: &Value) -> Option<&str> {
    let text = |key: &str| event[key].as_str().filter(|id| !id.is_empty());
    match tool {
        Tool::Codex => text("agent_id"),
        Tool::Antigravity => {
            let root = text("rootConversationId")?;
            text("conversationId").filter(|id| *id != root)
        }
    }
}

fn news(tool: Tool, event: &Value) -> Option<News> {
    let is = |doing| Some(News::Is(doing, String::new()));
    let helps = helper(tool, event).is_some();
    match tool {
        Tool::Codex => match event["hook_event_name"].as_str()? {
            // Its memory was shortened in the middle of the work.
            "SessionStart" if event["source"] == "compact" => None,
            "SubagentStop" | "Stop" | "Interrupt" if helps => Some(News::Ended),
            "SessionStart" | "Stop" | "Interrupt" if !helps => is(Doing::Idle),
            "SubagentStart" if helps => is(Doing::Working),
            "UserPromptSubmit" | "PostToolUse" => is(Doing::Working),
            "PermissionRequest" => {
                let wants = event["tool_name"].as_str().unwrap_or_default();
                let wants = crate::text::clean_controls(wants)
                    .chars()
                    .take(60)
                    .collect();
                Some(News::Is(Doing::Asking, wants))
            }
            "SessionEnd" if !helps => Some(News::Ended),
            _ => None,
        },
        Tool::Antigravity => match event["hookEventName"].as_str()? {
            "PreInvocation" => is(Doing::Working),
            "Stop" if event["fullyIdle"] == false => is(Doing::Working),
            "Stop" if helps => Some(News::Ended),
            "SessionStart" if helps => None,
            "Stop" | "SessionStart" => is(Doing::Idle),
            _ => None,
        },
    }
}

fn folder(home: &Path) -> PathBuf {
    home.join("agents")
}

/// The file a session is kept in. Its id comes from outside, so only a
/// hash of it is part of the name.
fn kept_in(home: &Path, tool: Tool, session: &str) -> PathBuf {
    folder(home).join(format!("{}-{}.json", tool.id(), hash(session)))
}

fn hash(id: &str) -> String {
    let mut hash = DefaultHasher::new();
    id.hash(&mut hash);
    format!("{:016x}", hash.finish())
}

/// Keeps what an event of `tool` says about its session.
pub fn hear(home: &Path, tool: Tool, event: &Value, now: i64) -> io::Result<()> {
    let text = |key: &str| event[key].as_str().filter(|text| !text.is_empty());
    let session = match tool {
        Tool::Codex => text("session_id"),
        Tool::Antigravity => text("rootConversationId").or_else(|| text("conversationId")),
    };
    let (Some(session), Some(news)) = (session, news(tool, event)) else {
        return Ok(());
    };
    let helper = helper(tool, event);
    fs::create_dir_all(folder(home))?;
    // Two events can come at once, and each adds to what is there.
    let held = private_file(&folder(home).join("lock"))?;
    held.lock()?;
    let file = kept_in(home, tool, session);
    if helper.is_none() && news == News::Ended {
        return match fs::remove_file(&file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let earlier = read(&file);
    let place = match tool {
        Tool::Codex => text("cwd"),
        Tool::Antigravity => event["workspacePaths"][0].as_str().or_else(|| text("cwd")),
    };
    let place: String = place.unwrap_or_default().chars().take(4096).collect();
    let mut heard = earlier.unwrap_or_else(|| Heard {
        tool,
        folder: place.clone(),
        doing: Doing::Idle,
        wants: String::new(),
        helpers: BTreeMap::new(),
        began: now,
        at: now,
        process: None,
    });
    heard.at = now;
    heard.process = program_of(tool);
    match (helper, news) {
        (Some(id), News::Ended) => {
            heard.helpers.remove(&hash(id));
        }
        (Some(id), News::Is(doing, wants)) => {
            let asks = (doing == Doing::Asking).then_some(wants);
            if heard.helpers.len() < MAX_HELPERS || heard.helpers.contains_key(&hash(id)) {
                heard.helpers.insert(hash(id), asks);
            }
        }
        (None, News::Is(doing, wants)) => {
            heard.folder = place;
            (heard.doing, heard.wants) = (doing, wants);
            // Not done yet because of its helpers, which tell when they are.
            if event["fullyIdle"] == false && !heard.helpers.is_empty() {
                heard.doing = Doing::Idle;
            }
            let name = event["hook_event_name"].as_str();
            if matches!(name, Some("Interrupt" | "SessionStart")) || event["fullyIdle"] == true {
                // They stopped with it, and nothing else tells of that.
                heard.helpers.clear();
            }
            if name == Some("UserPromptSubmit") {
                // A no to a helper is told by nothing. But whoever writes to
                // the session has its question out of the way.
                heard.helpers.retain(|_, wants| wants.is_none());
            }
        }
        (None, News::Ended) => {}
    }
    let temporary = file.with_extension(format!("{}.new", std::process::id()));
    let mut out = private_file(&temporary)?;
    out.write_all(&serde_json::to_vec(&heard)?)?;
    drop(out);
    fs::rename(&temporary, &file)
}

fn read(file: &Path) -> Option<Heard> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

/// The sessions of `tool` that are still there, as far as can be told. What
/// was kept of the others is deleted. An idle one stays for as long as a
/// session is `open` in its folder.
pub fn heard(home: &Path, tool: Tool, open: &[Running], now: i64) -> Vec<Heard> {
    let mut out = Vec::new();
    for file in files(home, tool) {
        let stays = |heard: &Heard| {
            let idle = heard.state().0 == Doing::Idle;
            let open = || open.iter().any(|one| same(&one.folder, &heard.folder));
            is_there(heard, now) || (idle && open())
        };
        match read(&file).filter(stays) {
            Some(heard) => out.push(heard),
            None => {
                let _ = fs::remove_file(file);
            }
        }
    }
    out
}

/// Deletes what was heard from `tool`.
pub fn forget(home: &Path, tool: Tool) {
    for file in files(home, tool) {
        let _ = fs::remove_file(file);
    }
}

fn files(home: &Path, tool: Tool) -> Vec<PathBuf> {
    let start = format!("{}-", tool.id());
    let Ok(entries) = fs::read_dir(folder(home)) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().and_then(|name| name.to_str());
            name.is_some_and(|name| name.starts_with(&start) && name.ends_with(".json"))
        })
        .collect()
}

fn is_there(heard: &Heard, now: i64) -> bool {
    let quiet = now - heard.at;
    // Both keep sessions in a program that outlives their windows, so one
    // that runs does not prove much, but one that is gone does.
    match &heard.process {
        Some(process) if started(process.id) != Some(process.started) => false,
        _ if heard.state().0 == Doing::Idle => quiet < IDLE_FOR,
        Some(_) => quiet < BUSY_FOR,
        None => quiet < BUSY_UNKNOWN_FOR,
    }
}

/// The program of `tool` this process was started from, directly or through
/// a shell.
#[cfg(target_os = "linux")]
fn program_of(tool: Tool) -> Option<Process> {
    let mut id = std::os::unix::process::parent_id();
    for _ in 0..6 {
        let name = fs::read_to_string(format!("/proc/{id}/comm")).ok()?;
        if tool.runs_as(name.trim()) {
            return Some(Process {
                id,
                started: started(id)?,
            });
        }
        id = stat(id)?.first()?.parse().ok()?;
    }
    None
}

#[cfg(not(target_os = "linux"))]
fn program_of(_: Tool) -> Option<Process> {
    None
}

/// When the process began, in the system's own count.
fn started(id: u32) -> Option<u64> {
    // Field 22 of the file, 20 after the parent's number.
    stat(id)?.get(18)?.parse().ok()
}

/// The fields of `/proc/<id>/stat` from the parent's number on. The name
/// before it can hold spaces and brackets.
fn stat(id: u32) -> Option<Vec<String>> {
    let text = fs::read_to_string(format!("/proc/{id}/stat")).ok()?;
    let (_, rest) = text.rsplit_once(')')?;
    Some(rest.split_whitespace().skip(1).map(String::from).collect())
}

fn private_file(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const THEIRS: &str = r#"{
  "description": "mine",
  "hooks": {
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "notify-send done",
            "async": true
          }
        ]
      }
    ],
    "PreToolUse": []
  }
}
"#;

    #[test]
    fn codex_says_which_hooks_it_trusts() {
        let ours = changed(
            THEIRS,
            Tool::Codex,
            Some("/x/alwaysbot agents heard codex || exit 0"),
        );
        let hooks: Value = serde_json::from_str(&ours.unwrap().unwrap()).unwrap();
        let settings = |at: &str, more: &str| {
            format!(
                "[hooks.state.\"/h/.codex/hooks.json:stop:{at}\"]\ntrusted_hash = \"x\"\n{more}"
            )
            .parse::<toml::Table>()
            .unwrap()
        };
        assert_eq!(trusts(&hooks, &toml::Table::new()), Some(false));
        // The first is the user's own.
        assert_eq!(trusts(&hooks, &settings("0:0", "")), Some(false));
        assert_eq!(trusts(&hooks, &settings("1:0", "")), Some(true));
        assert_eq!(
            trusts(&hooks, &settings("1:0", "enabled = false")),
            Some(false)
        );
        assert_eq!(trusts(&json!({}), &toml::Table::new()), None);
    }

    #[test]
    fn on_windows_the_command_suits_cmd_and_powershell() {
        assert_eq!(
            command_on_windows(Tool::Codex, r"C:\Apps\alwaysbot.exe"),
            r"C:\Apps\alwaysbot.exe agents heard codex"
        );
        assert_eq!(
            command_on_windows(Tool::Antigravity, r"C:\Users\Ann Lee\alwaysbot.exe"),
            r#"cmd /d /c "C:\Users\Ann Lee\alwaysbot.exe" agents heard antigravity"#
        );
    }

    #[test]
    fn turning_it_on_and_off_leaves_the_users_hooks_as_they_were() {
        let command = command(Tool::Codex, Path::new("/opt/my apps/alwaysbot"));
        if !cfg!(windows) {
            assert_eq!(
                command,
                "'/opt/my apps/alwaysbot' agents heard codex || exit 0"
            );
        }
        let on = changed(THEIRS, Tool::Codex, Some(&command))
            .unwrap()
            .unwrap();
        let read: Value = serde_json::from_str(&on).unwrap();
        // Behind the user's own.
        assert_eq!(read["hooks"]["Stop"][0]["hooks"][0]["async"], true);
        assert_eq!(read["hooks"]["Stop"][1]["hooks"][0]["command"], command);
        assert_eq!(read["hooks"]["SessionEnd"].as_array().unwrap().len(), 1);
        // Again changes nothing.
        assert_eq!(changed(&on, Tool::Codex, Some(&command)).unwrap(), None);
        let off = changed(&on, Tool::Codex, None).unwrap().unwrap();
        assert_eq!(off, THEIRS);
        assert_eq!(changed(THEIRS, Tool::Codex, None).unwrap(), None);

        let theirs = "{\n  \"z\": {\n    \"Stop\": []\n  },\n  \"a\": {}\n}\n";
        let on = changed(
            theirs,
            Tool::Antigravity,
            Some("x agents heard antigravity"),
        )
        .unwrap()
        .unwrap();
        let read: Value = serde_json::from_str(&on).unwrap();
        assert_eq!(read[ENTRY]["Stop"][0]["timeout"], 3);
        assert_eq!(
            changed(&on, Tool::Antigravity, None).unwrap().unwrap(),
            theirs
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_touched() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("deep/hooks.json");
        // Made when it is missing.
        assert_eq!(switch(&file, Tool::Codex, None), Ok(false));
        assert_eq!(
            switch(&file, Tool::Codex, Some("a agents heard codex")),
            Ok(true)
        );
        assert!(file.exists());
        for text in [
            "{ // mine\n}",
            "[1]",
            "{\"hooks\": 3}",
            "{\"hooks\":{\"Stop\":{}}}",
        ] {
            fs::write(&file, text).unwrap();
            let why = switch(&file, Tool::Codex, Some("a agents heard codex")).unwrap_err();
            assert!(why.contains("left as it is"), "{why}");
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_file_stays_a_link_and_keeps_its_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let (real, link) = (folder.path().join("real"), folder.path().join("hooks.json"));
        fs::write(&real, THEIRS).unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        switch(&link, Tool::Codex, Some("a agents heard codex")).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert!(fs::read_to_string(&real).unwrap().contains(MARK));
        assert_eq!(
            fs::metadata(&real).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn a_codex_session_is_followed_and_nothing_said_in_it_is_kept() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let tell = |name: &str, more: Value, at: i64| {
            let mut event = json!({"hook_event_name": name, "session_id": "../../x",
                "cwd": "/home/a/shop", "prompt": "secret", "last_assistant_message": "secret"});
            for (key, value) in more.as_object().unwrap() {
                event[key] = value.clone();
            }
            hear(home, Tool::Codex, &event, at).unwrap();
            let mut all = heard(home, Tool::Codex, &[], at);
            assert!(all.len() < 2);
            all.pop()
        };
        let none = json!({});
        let first = tell("SessionStart", none.clone(), 100).unwrap();
        assert_eq!((first.doing, first.began), (Doing::Idle, 100));
        tell("UserPromptSubmit", none.clone(), 110);
        let asks = json!({"tool_name": "Bash", "tool_input": {"command": "secret"}});
        let asking = tell("PermissionRequest", asks, 120).unwrap();
        assert_eq!(
            (asking.doing, asking.wants.as_str()),
            (Doing::Asking, "Bash")
        );
        assert_eq!((asking.began, asking.at), (100, 120));
        let file = files(home, Tool::Codex).pop().unwrap();
        assert!(!fs::read_to_string(&file).unwrap().contains("secret"));
        assert_eq!(
            tell("PostToolUse", none.clone(), 130).unwrap().doing,
            Doing::Working
        );
        let compact = tell("SessionStart", json!({"source": "compact"}), 135).unwrap();
        assert_eq!(compact.doing, Doing::Working);
        assert_eq!(
            tell("Interrupt", none.clone(), 140).unwrap().doing,
            Doing::Idle
        );
        assert_eq!(tell("SessionEnd", none, 150), None);
        assert!(files(home, Tool::Codex).is_empty());
    }

    /// As Codex 0.180 tells it: a helper has the session's id and goes on
    /// after the session's own turn has ended.
    #[test]
    fn a_codex_helper_neither_keeps_its_session_busy_nor_hides_a_question() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let tell = |name: &str, helper: &str| {
            let mut event = json!({"hook_event_name": name, "session_id": "s", "cwd": "/a",
                "tool_name": if helper.is_empty() { "Bash" } else { "Edit" }});
            if !helper.is_empty() {
                event["agent_id"] = helper.into();
            }
            hear(home, Tool::Codex, &event, 5).unwrap();
            let heard = heard(home, Tool::Codex, &[], 5).pop().unwrap();
            let (doing, wants) = heard.state();
            (doing, wants.to_string())
        };
        let is = |doing, wants: &str| (doing, wants.to_string());
        tell("UserPromptSubmit", "");
        tell("SubagentStart", "one");
        tell("SubagentStart", "two");
        assert_eq!(tell("Stop", ""), is(Doing::Working, ""));
        assert_eq!(tell("PermissionRequest", "one"), is(Doing::Asking, "Edit"));
        // Others going on do not answer it.
        assert_eq!(tell("PostToolUse", "two"), is(Doing::Asking, "Edit"));
        assert_eq!(tell("PermissionRequest", ""), is(Doing::Asking, "Bash"));
        assert_eq!(tell("PostToolUse", ""), is(Doing::Asking, "Edit"));
        assert_eq!(tell("Stop", ""), is(Doing::Asking, "Edit"));
        assert_eq!(tell("PostToolUse", "one"), is(Doing::Working, ""));
        assert_eq!(tell("SubagentStop", "one"), is(Doing::Working, ""));
        assert_eq!(tell("SubagentStop", "two"), is(Doing::Idle, ""));
        tell("SubagentStart", "four");
        tell("PermissionRequest", "four");
        tell("UserPromptSubmit", "");
        assert_eq!(tell("Stop", ""), is(Doing::Idle, ""));
        tell("SubagentStart", "three");
        assert_eq!(tell("Interrupt", ""), is(Doing::Idle, ""));
    }

    #[test]
    fn events_that_come_at_once_all_count() {
        let home = tempfile::tempdir().unwrap();
        std::thread::scope(|scope| {
            for n in 0..16 {
                let home = home.path();
                scope.spawn(move || {
                    let event = json!({"hook_event_name": "SubagentStart", "session_id": "s",
                        "agent_id": format!("{n}")});
                    hear(home, Tool::Codex, &event, 5).unwrap();
                });
            }
        });
        let all = heard(home.path(), Tool::Codex, &[], 5);
        assert_eq!(all[0].helpers.len(), 16);
    }

    #[test]
    fn an_antigravity_session_and_its_helpers_are_one() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let tell = |name: &str, id: &str, idle: bool, at: i64| {
            let event = json!({"hookEventName": name, "conversationId": id,
                "rootConversationId": "root", "workspacePaths": ["/home/a/api"],
                "cwd": "/", "fullyIdle": idle});
            hear(home, Tool::Antigravity, &event, at).unwrap();
            let all = heard(home, Tool::Antigravity, &[], at);
            assert_eq!(all.len(), 1);
            assert_eq!(all[0].folder, "/home/a/api");
            all[0].state().0
        };
        assert_eq!(tell("PreInvocation", "root", true, 1), Doing::Working);
        assert_eq!(tell("Stop", "helper", true, 2), Doing::Working);
        assert_eq!(tell("Stop", "root", false, 3), Doing::Working);
        assert_eq!(tell("Stop", "root", true, 4), Doing::Idle);
        assert_eq!(tell("PreInvocation", "helper", true, 4), Doing::Working);
        assert_eq!(tell("Stop", "helper", true, 4), Doing::Idle);
        tell("PreInvocation", "root", true, 4);
        tell("PreInvocation", "helper", true, 4);
        assert_eq!(tell("Stop", "root", false, 4), Doing::Working);
        assert_eq!(tell("Stop", "helper", true, 4), Doing::Idle);
        // Nothing says that it was closed.
        assert_eq!(heard(home, Tool::Antigravity, &[], 4 + IDLE_FOR).len(), 0);
        let stop = json!({"hookEventName": "Stop"});
        assert_eq!(Tool::Antigravity.reply(&stop), "{\"decision\":\"stop\"}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_session_is_gone_with_its_program() {
        let id = std::process::id();
        let mut heard = Heard {
            tool: Tool::Codex,
            folder: String::new(),
            doing: Doing::Asking,
            wants: String::new(),
            helpers: BTreeMap::new(),
            began: 0,
            at: 0,
            process: Some(Process {
                id,
                started: started(id).unwrap(),
            }),
        };
        assert!(is_there(&heard, BUSY_UNKNOWN_FOR));
        heard.doing = Doing::Idle;
        assert!(!is_there(&heard, IDLE_FOR));
        heard.process.as_mut().unwrap().started += 1;
        assert!(!is_there(&heard, 1));
    }
}
