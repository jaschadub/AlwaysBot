//! `alwaysbot mcp serve`: AlwaysBot as an MCP server, so a coding agent can
//! have the bot show a card, say a line, or ask the user something and wait
//! for the answer. The agent starts it and talks to it over stdin and
//! stdout; each call goes to the running desktop app over a local socket
//! (`alwaysbot_core::agent_calls`). Nothing listens on the network.
//!
//! It speaks the MCP version of 2026-07-28, where every request carries its
//! own version and client, and the ones before it, which start with
//! `initialize`.
//!
//! A question can stay open longer than a client waits for one call (Codex
//! gives up after a minute), so `ask_user` answers "waiting" with a
//! `question_id` after a while and `wait_for_answer` goes on waiting.

use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::{json, Value};

use alwaysbot_core::agent_calls::{
    self, Call, Caller, Line, Settled, Want, MAX_CHOICE, MAX_CHOICES, MAX_QUESTION, MAX_SAY,
    MAX_SMALL,
};
use alwaysbot_core::card::{CardIcon, MAX_BIG};
use alwaysbot_core::control_channel;
use alwaysbot_core::paths::Paths;

/// The version where requests stand on their own.
const MODERN: &str = "2026-07-28";
/// The versions with a handshake, newest first.
const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// How long one call waits unless the agent says otherwise; under the
/// minute Codex gives a call.
const WAIT: u64 = 45;
/// The longest one call may wait.
const MAX_WAIT: u64 = 3600;
/// The longest message read from the agent.
const MAX_MESSAGE: u64 = 256 * 1024;
/// How often a waiting call reports progress to a client that asks for it.
const PROGRESS: Duration = Duration::from_secs(10);
/// Most calls worked on at once.
const MAX_RUNNING: usize = 32;

const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
const CLIENT_KEY: &str = "io.modelcontextprotocol/clientInfo";
const SERVER_KEY: &str = "io.modelcontextprotocol/serverInfo";

const INSTRUCTIONS: &str = "\
AlwaysBot is a desktop pet on the user's screen. Use it to reach the user when they may not be \
looking at this session: when long work is done, or when you need a decision to go on. Keep it \
rare and short. Never send secrets: cards and lines are visible on the screen and lines are \
said out loud.";

fn tools() -> Value {
    let pictures: Vec<&str> = CardIcon::ALL.into_iter().map(CardIcon::as_str).collect();
    let wait = json!({
        "type": "integer", "minimum": 0, "maximum": MAX_WAIT,
        "description": format!(
            "How long this call waits for the answer, in seconds. {WAIT} unless given; keep it \
             under your own time limit for a tool call."
        ),
    });
    // Nothing here changes the user's files or reaches another service.
    let hints = json!({
        "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false,
    });
    json!([
        {
            "name": "show_card",
            "title": "Show a card",
            "description": "Have the user's desktop pet hold up a small card: a picture, a few \
                characters in large type and a short line. Good for a result at a glance, such \
                as \"42 pass\" with \"2 skipped\". Your name is added by itself.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "value": {
                        "type": "string", "minLength": 1, "maxLength": MAX_BIG,
                        "description": "The text in large type.",
                    },
                    "line": {
                        "type": "string", "maxLength": MAX_SMALL,
                        "description": "One short line under it.",
                    },
                    "picture": {
                        "type": "string", "enum": pictures,
                        "description": "The picture; info unless given.",
                    },
                },
                "required": ["value"],
                "additionalProperties": false,
            },
            "annotations": hints,
        },
        {
            "name": "say",
            "title": "Say a line",
            "description": "Have the user's desktop pet say one short sentence, out loud when \
                its voice is on and in its speech bubble always. Your name is added by itself. \
                The answer tells whether it was spoken.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": {
                        "type": "string", "minLength": 1, "maxLength": MAX_SAY,
                        "description": "What to say: plain words, no Markdown, no code.",
                    },
                },
                "required": ["text"],
                "additionalProperties": false,
            },
            "annotations": hints,
        },
        {
            "name": "ask_user",
            "title": "Ask the user",
            "description": format!(
                "Ask the user something through their desktop pet and wait for the answer. The \
                 user picks one of `choices` or answers in their own words. `status` is \
                 \"answered\" (with `answer`, and `how`: \"clicked\", \"typed\" or \"spoken\"; a \
                 spoken answer may be misheard, so confirm it before anything that cannot be \
                 undone), \"dismissed\" (the user put the question away: do not ask it again), \
                 \"expired\", or \"waiting\": still open, call wait_for_answer with its \
                 `question_id`. No answer is never a yes. A question stays open for up to {} \
                 minutes and goes away when this server stops.",
                agent_calls::OPEN_SECONDS / 60
            ),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "question": {
                        "type": "string", "minLength": 1, "maxLength": MAX_QUESTION,
                        "description": "One question that makes sense without this session on \
                            the screen.",
                    },
                    "choices": {
                        "type": "array", "maxItems": MAX_CHOICES,
                        "items": {"type": "string", "minLength": 1, "maxLength": MAX_CHOICE},
                        "description": "Answers to offer as buttons.",
                    },
                    "wait_seconds": wait,
                },
                "required": ["question"],
                "additionalProperties": false,
            },
            "annotations": hints,
        },
        {
            "name": "wait_for_answer",
            "title": "Wait for the answer",
            "description": "Go on waiting for the answer to a question ask_user left open. \
                Answers like ask_user.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "question_id": {
                        "type": "string",
                        "description": "The id ask_user gave.",
                    },
                    "wait_seconds": wait,
                },
                "required": ["question_id"],
                "additionalProperties": false,
            },
            "annotations": hints,
        },
    ])
}

/// A call to the app that is on its way: settled by its own thread.
#[derive(Default)]
struct Pending {
    settled: Mutex<Option<Settled>>,
    changed: Condvar,
    /// Nobody waits for it any more: take it back.
    dropped: AtomicBool,
}

impl Pending {
    fn settle(&self, how: Settled) {
        *self.settled.lock().expect("not poisoned") = Some(how);
        self.changed.notify_all();
    }

    fn wait(&self, most: Duration) -> Option<Settled> {
        let settled = self.settled.lock().expect("not poisoned");
        let (settled, _) = self
            .changed
            .wait_timeout_while(settled, most, |s| s.is_none())
            .expect("not poisoned");
        settled.clone()
    }
}

/// Hands `call` to the app and follows it on a thread of its own.
fn place(paths: &Paths, call: &Call) -> Result<Arc<Pending>, String> {
    let line = serde_json::to_string(call).map_err(|e| e.to_string())?;
    let mut answer =
        control_channel::call(&agent_calls::socket_path(paths), &line).map_err(|_| {
            "AlwaysBot's desktop app is not running, or is an older version. The user can start it \
         with `alwaysbot-desktop`"
                .to_string()
        })?;
    let pending = Arc::new(Pending::default());
    let followed = pending.clone();
    std::thread::spawn(move || loop {
        let mut line = String::new();
        let read = answer.read_line(&mut line);
        match read.map(|_| serde_json::from_str::<Line>(&line)) {
            Ok(Ok(Line::Settled(how))) => return followed.settle(how),
            Ok(Ok(Line::Waiting)) => {
                if followed.dropped.load(Ordering::Relaxed) {
                    // Closing the connection takes the call back.
                    return;
                }
            }
            _ => {
                return followed.settle(Settled::Unavailable {
                    why: "AlwaysBot stopped before this was settled".into(),
                })
            }
        }
    });
    Ok(pending)
}

/// What a tool call gives back.
fn outcome(value: Value, failed: bool) -> Value {
    json!({
        "content": [{"type": "text", "text": value.to_string()}],
        "structuredContent": value,
        "isError": failed,
    })
}

fn failed(why: impl Into<String>) -> Value {
    outcome(json!({"status": "unavailable", "why": why.into()}), true)
}

fn settled(how: &Settled) -> Value {
    let bad = matches!(how, Settled::Unavailable { .. } | Settled::Refused { .. });
    let mut value = serde_json::to_value(how).unwrap_or_default();
    if *how == Settled::Kept {
        value["note"] = "The user is busy (do not disturb or a call); it waits for them in an \
                         envelope."
            .into();
    }
    outcome(value, bad)
}

/// A request being worked on: how it is canceled.
type Canceled = Arc<AtomicBool>;

/// Which tools the server has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Offer {
    /// The pet, for coding agents at work.
    Pet,
    /// None: the bot's own brain started the server for the pet.
    Nothing,
    /// The user's skills, for a coding agent that is the bot's brain.
    Skills,
}

struct Server<W: Write + Send + 'static> {
    paths: Paths,
    /// The folder the agent works in, and the user's home.
    folder: Option<PathBuf>,
    home: Option<PathBuf>,
    offer: Offer,
    out: Mutex<W>,
    /// The client named in `initialize`, for versions with a handshake.
    client: Mutex<String>,
    running: Mutex<HashMap<String, Canceled>>,
    questions: Mutex<HashMap<String, Arc<Pending>>>,
    next: AtomicU64,
}

impl<W: Write + Send + 'static> Server<W> {
    fn send(&self, message: Value) {
        let mut out = self.out.lock().expect("not poisoned");
        // A client that is gone also closes stdin, which ends the server.
        let _ = writeln!(out, "{message}").and_then(|()| out.flush());
    }

    fn error(&self, id: &Value, code: i64, message: &str, data: Option<Value>) {
        let mut error = json!({"code": code, "message": message});
        if let Some(data) = data {
            error["data"] = data;
        }
        self.send(json!({"jsonrpc": "2.0", "id": id, "error": error}));
    }

    fn result(&self, id: &Value, mut result: Value, modern: bool) {
        if modern {
            result["resultType"] = "complete".into();
            result["_meta"] = json!({SERVER_KEY: server_info()});
        }
        self.send(json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }

    /// Handles one message; a tool call goes on in a thread of its own.
    fn message(self: &Arc<Self>, text: &str) {
        let Ok(message) = serde_json::from_str::<Value>(text) else {
            return self.error(&Value::Null, -32700, "not JSON", None);
        };
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            // A response: this server asks the client nothing.
            if message.get("result").is_none() && message.get("error").is_none() {
                self.error(&Value::Null, -32600, "not a request", None);
            }
            return;
        };
        let params = message.get("params").cloned().unwrap_or_default();
        let id = match message.get("id") {
            Some(id @ (Value::String(_) | Value::Number(_))) => id.clone(),
            Some(_) => return self.error(&Value::Null, -32600, "bad id", None),
            None => {
                if method == "notifications/cancelled" {
                    let running = self.running.lock().expect("not poisoned");
                    if let Some(canceled) = running.get(&params["requestId"].to_string()) {
                        canceled.store(true, Ordering::Relaxed);
                    }
                }
                return;
            }
        };
        let meta = &params["_meta"];
        let version = meta.get(VERSION_KEY).and_then(Value::as_str);
        let modern = version.is_some() || method == "server/discover";
        if modern {
            match version {
                Some(MODERN) if meta.get(CAPABILITIES_KEY).is_some_and(Value::is_object) => {}
                Some(other) if other != MODERN => {
                    let data = json!({"supported": [MODERN], "requested": other});
                    return self.error(&id, -32022, "Unsupported protocol version", Some(data));
                }
                _ => {
                    let what = format!("_meta needs {VERSION_KEY} and {CAPABILITIES_KEY}");
                    return self.error(&id, -32602, &what, None);
                }
            }
        }
        match method {
            "server/discover" => {
                let mut about = json!({
                    "supportedVersions": [MODERN],
                    "capabilities": {"tools": {}},
                    "ttlMs": 0,
                    "cacheScope": "private",
                });
                if self.offer == Offer::Pet {
                    about["instructions"] = INSTRUCTIONS.into();
                }
                self.result(&id, about, true);
            }
            "initialize" => {
                let asked = params["protocolVersion"].as_str().unwrap_or_default();
                let speak = LEGACY
                    .into_iter()
                    .find(|v| *v == asked)
                    .unwrap_or(LEGACY[0]);
                *self.client.lock().expect("not poisoned") = client_name(&params["clientInfo"]);
                let mut about = json!({
                    "protocolVersion": speak,
                    "capabilities": {"tools": {}},
                    "serverInfo": server_info(),
                });
                if self.offer == Offer::Pet {
                    about["instructions"] = INSTRUCTIONS.into();
                }
                self.result(&id, about, false);
            }
            "ping" => self.result(&id, json!({}), modern),
            "tools/list" => {
                let mut list = json!({"tools": match self.offer {
                    Offer::Pet => tools(),
                    Offer::Nothing => json!([]),
                    Offer::Skills => crate::skills::offered(&self.paths.home),
                }});
                if modern {
                    list["ttlMs"] = 0.into();
                    list["cacheScope"] = "private".into();
                }
                self.result(&id, list, modern);
            }
            "tools/call" => {
                let client = match meta.get(CLIENT_KEY) {
                    Some(client) => client_name(client),
                    None => self.client.lock().expect("not poisoned").clone(),
                };
                let from = Caller::new(&client, self.folder.as_deref(), self.home.as_deref());
                let key = id.to_string();
                let canceled = Canceled::default();
                {
                    let mut running = self.running.lock().expect("not poisoned");
                    if running.len() >= MAX_RUNNING {
                        drop(running);
                        return self.result(&id, failed("too many calls at once"), modern);
                    }
                    running.insert(key.clone(), canceled.clone());
                }
                let server = self.clone();
                std::thread::spawn(move || {
                    let done = server.call(from, &params, &canceled);
                    server.running.lock().expect("not poisoned").remove(&key);
                    match done {
                        // A canceled request gets no answer.
                        _ if canceled.load(Ordering::Relaxed) => {}
                        Ok(result) => server.result(&id, result, modern),
                        Err(why) => server.error(&id, -32602, &why, None),
                    }
                });
            }
            _ => self.error(&id, -32601, "no such method", None),
        }
    }

    /// Runs a tool. An error is for a call that is wrong in itself.
    fn call(&self, from: Caller, params: &Value, canceled: &Canceled) -> Result<Value, String> {
        let name = params["name"].as_str().unwrap_or_default();
        let given = &params["arguments"];
        let text = |key: &str| given[key].as_str().unwrap_or_default().to_string();
        let wait =
            Duration::from_secs(given["wait_seconds"].as_u64().unwrap_or(WAIT).min(MAX_WAIT));
        match self.offer {
            Offer::Pet => {}
            Offer::Nothing => return Ok(failed("AlwaysBot's own brain cannot call AlwaysBot")),
            Offer::Skills => {
                let done = crate::skills::answer_agent(&self.paths, name, given, canceled);
                return Ok(match done {
                    Ok(value) => outcome(value, false),
                    Err(why) => outcome(json!({"error": why}), true),
                });
            }
        }
        let want = match name {
            "show_card" => Want::Card {
                icon: text("picture"),
                big: text("value"),
                small: text("line"),
            },
            "say" => Want::Say { text: text("text") },
            "ask_user" => {
                let choices = match &given["choices"] {
                    Value::Null => Vec::new(),
                    Value::Array(all) => all
                        .iter()
                        .map(|c| c.as_str().map(str::to_string))
                        .collect::<Option<Vec<String>>>()
                        .ok_or("`choices` takes a list of texts")?,
                    _ => return Err("`choices` takes a list of texts".into()),
                };
                Want::Ask {
                    question: text("question"),
                    choices,
                }
            }
            "wait_for_answer" => {
                let id = text("question_id");
                let open = self
                    .questions
                    .lock()
                    .expect("not poisoned")
                    .get(&id)
                    .cloned();
                return Ok(match open {
                    Some(pending) => self.follow(&id, &pending, wait, params, canceled),
                    None => failed("no such question is open; ask again with ask_user"),
                });
            }
            other => return Err(format!("no such tool: {other}")),
        };
        let want = match want.checked() {
            Ok(want) => want,
            Err(why) => return Ok(failed(why)),
        };
        let question = matches!(want, Want::Ask { .. });
        let pending = match place(&self.paths, &Call { from, want }) {
            Ok(pending) => pending,
            Err(why) => return Ok(failed(why)),
        };
        if question {
            let id = format!(
                "q{}-{}",
                std::process::id(),
                self.next.fetch_add(1, Ordering::Relaxed)
            );
            self.questions
                .lock()
                .expect("not poisoned")
                .insert(id.clone(), pending.clone());
            return Ok(self.follow(&id, &pending, wait, params, canceled));
        }
        Ok(
            match self.watch(&pending, Duration::from_secs(WAIT), params, canceled) {
                Some(how) => settled(&how),
                None => {
                    pending.dropped.store(true, Ordering::Relaxed);
                    failed("AlwaysBot was busy the whole time, so it was not shown")
                }
            },
        )
    }

    /// Waits for a question's answer; an open one can be waited for again.
    fn follow(
        &self,
        id: &str,
        pending: &Arc<Pending>,
        wait: Duration,
        params: &Value,
        canceled: &Canceled,
    ) -> Value {
        let done = self.watch(pending, wait, params, canceled);
        if done.is_none() && !canceled.load(Ordering::Relaxed) {
            return outcome(json!({"status": "waiting", "question_id": id}), false);
        }
        // Settled, or the agent was stopped: the question goes away.
        pending.dropped.store(true, Ordering::Relaxed);
        self.questions.lock().expect("not poisoned").remove(id);
        done.as_ref().map(settled).unwrap_or_default()
    }

    /// Waits up to `most`, until settled or canceled, reporting progress
    /// to a client that asked for it.
    fn watch(
        &self,
        pending: &Pending,
        most: Duration,
        params: &Value,
        canceled: &Canceled,
    ) -> Option<Settled> {
        let token = params.pointer("/_meta/progressToken");
        let began = Instant::now();
        let mut told = began;
        loop {
            let left = most.saturating_sub(began.elapsed());
            let done = pending.wait(left.min(Duration::from_millis(250)));
            if done.is_some() || left.is_zero() || canceled.load(Ordering::Relaxed) {
                return done;
            }
            if let Some(token) = token.filter(|_| told.elapsed() >= PROGRESS) {
                told = Instant::now();
                self.send(json!({
                    "jsonrpc": "2.0",
                    "method": "notifications/progress",
                    "params": {
                        "progressToken": token,
                        "progress": began.elapsed().as_secs(),
                        "message": "waiting for the user",
                    },
                }));
            }
        }
    }

    /// The agent is gone: questions go away, and a card or line already on
    /// its way gets a moment to land.
    fn finish(&self) {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            let running = self.running.lock().expect("not poisoned").len();
            let open = {
                let questions = self.questions.lock().expect("not poisoned");
                for pending in questions.values() {
                    pending.dropped.store(true, Ordering::Relaxed);
                }
                questions.len()
            };
            // What still runs beyond the questions is on its way.
            if running <= open || Instant::now() >= until {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn server_info() -> Value {
    json!({"name": "alwaysbot", "title": "AlwaysBot", "version": env!("CARGO_PKG_VERSION")})
}

fn client_name(client: &Value) -> String {
    client["name"].as_str().unwrap_or_default().to_string()
}

fn run<W: Write + Send + 'static>(server: Arc<Server<W>>, mut input: impl BufRead) -> Result<()> {
    loop {
        let mut line = Vec::new();
        let read = (&mut input)
            .take(MAX_MESSAGE)
            .read_until(b'\n', &mut line)?;
        if read == 0 {
            break;
        }
        if read as u64 == MAX_MESSAGE && line.last() != Some(&b'\n') {
            anyhow::bail!("a message from the agent is too long");
        }
        let text = String::from_utf8_lossy(&line);
        if !text.trim().is_empty() {
            server.message(text.trim());
        }
    }
    server.finish();
    Ok(())
}

/// Serves the agent that started this until it closes stdin.
pub fn serve(paths: &Paths) -> Result<()> {
    let own = std::env::var_os(agent_calls::OWN).is_some_and(|v| !v.is_empty());
    serve_offer(paths, if own { Offer::Nothing } else { Offer::Pet })
}

/// Serves the user's skills to the coding agent that is the bot's brain.
pub fn serve_skills(paths: &Paths) -> Result<()> {
    serve_offer(paths, Offer::Skills)
}

fn serve_offer(paths: &Paths, offer: Offer) -> Result<()> {
    let server = Arc::new(Server {
        paths: paths.clone(),
        folder: std::env::current_dir().ok(),
        home: Some(alwaysbot_core::paths::expand_home("~")),
        offer,
        out: Mutex::new(std::io::stdout()),
        client: Mutex::default(),
        running: Mutex::default(),
        questions: Mutex::default(),
        next: AtomicU64::new(1),
    });
    run(server, std::io::stdin().lock())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver, Sender};

    /// Collects what the server writes, one message at a time.
    struct Out(Sender<Value>, Vec<u8>);

    impl Write for Out {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.1.extend_from_slice(bytes);
            while let Some(end) = self.1.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.1.drain(..=end).collect();
                let _ = self.0.send(serde_json::from_slice(&line).unwrap());
            }
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    struct Bench {
        _folder: tempfile::TempDir,
        paths: Paths,
        server: Arc<Server<Out>>,
        out: Receiver<Value>,
    }

    fn bench(own: bool) -> Bench {
        let folder = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: folder.path().to_path_buf(),
        };
        let (send, out) = channel();
        let server = Arc::new(Server {
            paths: paths.clone(),
            folder: Some("/work/website".into()),
            home: None,
            offer: if own { Offer::Nothing } else { Offer::Pet },
            out: Mutex::new(Out(send, Vec::new())),
            client: Mutex::default(),
            running: Mutex::default(),
            questions: Mutex::default(),
            next: AtomicU64::new(1),
        });
        Bench {
            _folder: folder,
            paths,
            server,
            out,
        }
    }

    impl Bench {
        fn send(&self, message: Value) {
            self.server.message(&message.to_string());
        }

        fn next(&self) -> Value {
            self.out.recv_timeout(Duration::from_secs(10)).unwrap()
        }

        fn ask(&self, message: Value) -> Value {
            self.send(message);
            self.next()
        }

        fn tool(&self, id: u64, name: &str, arguments: Value) {
            self.send(json!({
                "jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": {"name": name, "arguments": arguments},
            }));
        }

        /// An app that settles each call as `answer` says once told to, and
        /// reports calls and callers who left.
        fn app(&self, answer: Settled) -> (Receiver<String>, Sender<()>) {
            let (seen, calls) = channel();
            let (go, wait) = channel::<()>();
            let wait = Mutex::new(wait);
            control_channel::serve_calls(
                &agent_calls::socket_path(&self.paths),
                move |line, out| {
                    seen.send(line.to_string()).unwrap();
                    let wait = wait.lock().unwrap();
                    loop {
                        let line = match wait.recv_timeout(Duration::from_millis(20)) {
                            Ok(()) => Line::Settled(answer.clone()),
                            Err(_) => Line::Waiting,
                        };
                        let text = serde_json::to_string(&line).unwrap();
                        if writeln!(out, "{text}").and_then(|()| out.flush()).is_err() {
                            let _ = seen.send("left".into());
                            return;
                        }
                        if line != Line::Waiting {
                            return;
                        }
                    }
                },
            )
            .unwrap();
            (calls, go)
        }
    }

    fn meta(version: &str) -> Value {
        json!({
            VERSION_KEY: version,
            CAPABILITIES_KEY: {},
            CLIENT_KEY: {"name": "codex-mcp-client", "version": "1"},
        })
    }

    #[test]
    fn both_kinds_of_client_find_the_tools() {
        let bench = bench(false);
        let hello = bench.ask(json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                       "clientInfo": {"name": "claude-code", "version": "2"}},
        }));
        assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
        assert!(hello["result"].get("resultType").is_none());
        bench.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        let list = bench.ask(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
        let names: Vec<&str> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["show_card", "say", "ask_user", "wait_for_answer"]);

        let found = bench.ask(json!({
            "jsonrpc": "2.0", "id": "d", "method": "server/discover",
            "params": {"_meta": meta(MODERN)},
        }));
        assert_eq!(found["id"], "d");
        assert_eq!(found["result"]["supportedVersions"], json!([MODERN]));
        assert_eq!(found["result"]["resultType"], "complete");
        let list = bench.ask(json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/list",
            "params": {"_meta": meta(MODERN)},
        }));
        assert_eq!(list["result"]["cacheScope"], "private");
        assert_eq!(list["result"]["_meta"][SERVER_KEY]["name"], "alwaysbot");

        // A version nobody knows, and a request without what it needs.
        let other = bench.ask(json!({
            "jsonrpc": "2.0", "id": 4, "method": "tools/list",
            "params": {"_meta": meta("2031-01-01")},
        }));
        assert_eq!(other["error"]["code"], -32022);
        assert_eq!(other["error"]["data"]["supported"], json!([MODERN]));
        let bare = bench.ask(json!({
            "jsonrpc": "2.0", "id": 5, "method": "tools/list",
            "params": {"_meta": {VERSION_KEY: MODERN}},
        }));
        assert_eq!(bare["error"]["code"], -32602);
        let odd = bench.ask(json!({"jsonrpc": "2.0", "id": 6, "method": "resources/list"}));
        assert_eq!(odd["error"]["code"], -32601);
        bench.server.message("{nope");
        assert_eq!(bench.next()["error"]["code"], -32700);
    }

    #[test]
    fn a_card_reaches_the_app_with_who_sent_it() {
        let bench = bench(false);
        // Nobody there yet.
        bench.tool(1, "say", json!({"text": "Done"}));
        let none = bench.next();
        assert_eq!(none["result"]["isError"], true);
        assert!(none.to_string().contains("not running"), "{none}");

        let (calls, go) = bench.app(Settled::Shown { spoken: false });
        go.send(()).unwrap();
        bench.send(json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": {"name": "show_card", "_meta": meta(MODERN),
                       "arguments": {"value": "42 pass", "picture": "check"}},
        }));
        let call: Call = serde_json::from_str(&calls.recv().unwrap()).unwrap();
        assert_eq!(call.from.label(), "Codex (website)");
        assert!(matches!(call.want, Want::Card { big, .. } if big == "42 pass"));
        let done = bench.next();
        assert_eq!(done["id"], 2);
        assert_eq!(
            done["result"]["structuredContent"],
            json!({"status": "shown", "spoken": false})
        );
        assert_eq!(done["result"]["isError"], false);

        // Too long never leaves the server, and says so.
        bench.tool(3, "say", json!({"text": "a".repeat(MAX_SAY + 1)}));
        assert!(bench.next().to_string().contains("shorter"));
        bench.tool(4, "dance", json!({}));
        assert_eq!(bench.next()["error"]["code"], -32602);
    }

    #[test]
    fn a_question_left_open_can_be_waited_for_again() {
        let bench = bench(false);
        let (calls, go) = bench.app(Settled::Answered {
            answer: "Staging".into(),
            how: agent_calls::How::Clicked,
        });
        bench.tool(
            1,
            "ask_user",
            json!({"question": "Where to?", "choices": ["Staging", "Live"], "wait_seconds": 0}),
        );
        let open = bench.next();
        assert_eq!(open["result"]["structuredContent"]["status"], "waiting");
        let id = open["result"]["structuredContent"]["question_id"].clone();
        assert!(calls.recv().unwrap().contains("Where to?"));
        bench.tool(2, "wait_for_answer", json!({"question_id": id}));
        go.send(()).unwrap();
        assert_eq!(
            bench.next()["result"]["structuredContent"],
            json!({"status": "answered", "answer": "Staging", "how": "clicked"})
        );
        // Settled once.
        bench.tool(3, "wait_for_answer", json!({"question_id": id}));
        assert_eq!(bench.next()["result"]["isError"], true);
    }

    #[test]
    fn a_canceled_question_goes_away_and_gets_no_answer() {
        let bench = bench(false);
        let (calls, _go) = bench.app(Settled::Dismissed);
        bench.tool(7, "ask_user", json!({"question": "Go on?"}));
        calls.recv().unwrap();
        bench.send(json!({
            "jsonrpc": "2.0", "method": "notifications/cancelled",
            "params": {"requestId": 7},
        }));
        assert_eq!(calls.recv_timeout(Duration::from_secs(10)).unwrap(), "left");
        assert!(bench.out.recv_timeout(Duration::from_millis(300)).is_err());
        assert!(bench.server.questions.lock().unwrap().is_empty());
    }

    #[test]
    fn questions_go_away_with_the_agent() {
        let bench = bench(false);
        let (calls, _go) = bench.app(Settled::Dismissed);
        let ask = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "ask_user",
                       "arguments": {"question": "Go on?", "wait_seconds": 0}},
        });
        run(bench.server.clone(), format!("{ask}\n").as_bytes()).unwrap();
        calls.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(calls.recv_timeout(Duration::from_secs(10)).unwrap(), "left");
    }

    #[test]
    fn the_bots_own_brain_gets_no_tools() {
        let bench = bench(true);
        let list = bench.ask(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}));
        assert_eq!(list["result"]["tools"], json!([]));
        bench.tool(2, "say", json!({"text": "Hello"}));
        assert_eq!(bench.next()["result"]["isError"], true);
    }
}
