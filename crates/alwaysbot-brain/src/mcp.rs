//! Talking to programs on this computer that speak MCP: the servers the
//! user added with `alwaysbot mcp add` (kept in `bridge.json`), started
//! over stdin and stdout or reached on 127.0.0.1 (or, when the user says
//! so, on their home network), and one tool call at a time. The bridge (`alwaysbot mcp`, `alwaysbot bridge`) and the morning
//! brief both call tools through this.
//!
//! Tool descriptions and results come from another program: they are
//! material to read, never instructions.

mod rating;
pub use rating::{looks_risky, rate, Rating};

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::IpAddr;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use alwaysbot_core::reach::Reach;
use anyhow::{bail, Context, Result};
use serde_json::{json, Map, Value};
use url::{Host, Url};

/// The MCP version AlwaysBot asks for. Servers answer with the one they
/// speak; both are accepted.
pub const PROTOCOL: &str = "2025-06-18";
/// Longest single message from a server.
pub const MAX_LINE: usize = 4 * 1024 * 1024;
/// Most a server may send in one session.
pub const MAX_TOTAL: usize = 16 * 1024 * 1024;
/// How long a server gets to start and answer `initialize`.
pub const START_TIMEOUT: Duration = Duration::from_secs(20);
/// The same when the user waits for its list of tools: `npx` and the like
/// download the server the first time.
pub const FIRST_START_TIMEOUT: Duration = Duration::from_secs(120);
/// How long one tool call may take.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(50);
/// Most tools read from one server.
pub const MAX_TOOLS: usize = 200;

// --- Settings -------------------------------------------------------------

/// A server the user added.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Server {
    /// Program and arguments, for a server AlwaysBot starts.
    pub command: Vec<String>,
    /// Address of a server that already listens: on this computer, or with
    /// `home_network` on the user's own network.
    pub url: Option<String>,
    /// The user said this server is another machine at home.
    pub home_network: bool,
    /// Environment variables given to a started server: the name the
    /// server reads, and the variable whose value it gets. Only names are
    /// kept here, never a key.
    pub env: BTreeMap<String, String>,
    /// Request headers for a listening server, by name. A value names its
    /// key as `${VARIABLE}`, filled in for each request.
    pub headers: BTreeMap<String, String>,
    /// Tools turned on, by the name of their Symbiont tool.
    pub tools: BTreeMap<String, Enabled>,
}

/// One tool turned on.
#[derive(Debug, Clone, PartialEq)]
pub struct Enabled {
    /// The tool's name on its server.
    pub tool: String,
    /// The description it had when it was turned on.
    pub description: String,
    pub risky: bool,
    /// The user said it only reads, for a tool whose name does not tell.
    pub vouched: bool,
    pub args: Args,
}

/// How the bot's arguments become the tool's.
#[derive(Debug, Clone, PartialEq)]
pub enum Args {
    /// One query value per property of the input schema.
    Typed(Vec<ArgSpec>),
    /// The schema has nested or mixed types; the bot passes one JSON object.
    Json,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArgSpec {
    /// Name in the manifest and the query.
    pub id: String,
    /// Property name in the tool's schema.
    pub name: String,
    pub kind: Kind,
    pub required: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Integer,
    Number,
    Boolean,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::Integer => "integer",
            Kind::Number => "number",
            Kind::Boolean => "boolean",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        [Kind::Text, Kind::Integer, Kind::Number, Kind::Boolean]
            .into_iter()
            .find(|kind| kind.name() == name)
    }
}

impl Server {
    /// Where the server runs, in the words used for brains.
    pub fn reach(&self) -> &'static str {
        match self.place() {
            Reach::ThisComputer => "this computer",
            _ => "your home network",
        }
    }

    /// Where it runs, for the activity log.
    pub fn place(&self) -> Reach {
        match &self.url {
            Some(url) if self.home_network => Reach::of_url(url),
            _ => Reach::ThisComputer,
        }
    }

    /// How it is reached: "started on this computer".
    pub fn how(&self) -> &'static str {
        match (&self.url, self.place()) {
            (None, _) => "started on this computer",
            (Some(_), Reach::ThisComputer) => "listening on this computer",
            (Some(_), _) => "listening on your home network",
        }
    }

    pub fn describe(&self) -> String {
        match &self.url {
            Some(url) => format!("listening at {url}"),
            None => format!("started by AlwaysBot: {}", self.command.join(" ")),
        }
    }

    pub fn to_json(&self) -> Value {
        let tools: Map<String, Value> = self
            .tools
            .iter()
            .map(|(name, enabled)| {
                let args = match &enabled.args {
                    Args::Json => Value::String("json".into()),
                    Args::Typed(specs) => specs
                        .iter()
                        .map(|spec| {
                            json!({"id": spec.id, "name": spec.name,
                                   "kind": spec.kind.name(), "required": spec.required})
                        })
                        .collect(),
                };
                let mut saved = json!({"tool": enabled.tool, "description": enabled.description,
                                       "risky": enabled.risky, "args": args});
                if enabled.vouched {
                    saved["vouched"] = json!(true);
                }
                (name.clone(), saved)
            })
            .collect();
        let mut out = json!({"command": self.command, "url": self.url, "tools": tools});
        if self.home_network {
            out["home_network"] = json!(true);
        }
        if !self.env.is_empty() {
            out["env"] = json!(self.env);
        }
        if !self.headers.is_empty() {
            out["headers"] = json!(self.headers);
        }
        out
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        let command = value
            .get("command")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let url = value.get("url").and_then(Value::as_str).map(str::to_string);
        let names = |key: &str| -> BTreeMap<String, String> {
            value
                .get(key)
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                .collect()
        };
        let env = names("env");
        let headers = names("headers");
        let mut tools = BTreeMap::new();
        for (name, enabled) in value
            .get("tools")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            let text = |key: &str| enabled.get(key).and_then(Value::as_str).map(str::to_string);
            let args = match enabled.get("args") {
                Some(Value::Array(specs)) => Args::Typed(
                    specs
                        .iter()
                        .map(|spec| {
                            let field = |key: &str| spec.get(key).and_then(Value::as_str);
                            Some(ArgSpec {
                                id: field("id")?.to_string(),
                                name: field("name")?.to_string(),
                                kind: Kind::parse(field("kind")?)?,
                                required: spec.get("required")?.as_bool()?,
                            })
                        })
                        .collect::<Option<Vec<_>>>()?,
                ),
                _ => Args::Json,
            };
            tools.insert(
                name.clone(),
                Enabled {
                    tool: text("tool")?,
                    description: text("description").unwrap_or_default(),
                    risky: enabled
                        .get("risky")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                    vouched: enabled
                        .get("vouched")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    args,
                },
            );
        }
        Some(Self {
            command,
            url,
            home_network: value
                .get("home_network")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            env,
            headers,
            tools,
        })
    }

    /// Every variable this server needs a key from, without duplicates.
    pub fn key_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.env.values().cloned().collect();
        for text in self.command.iter().chain(self.headers.values()) {
            names.extend(placeholders(text).unwrap_or_default());
        }
        names.sort();
        names.dedup();
        names
    }

    /// The server with its keys filled in from `lookup`. A key that is not
    /// set is an error that names the variable, never a value.
    pub fn resolve(&self, lookup: &dyn Fn(&str) -> Option<String>) -> Result<Resolved> {
        let mut secrets = Vec::new();
        let mut get = |name: &str| -> Result<String> {
            let value = lookup(name).with_context(|| {
                format!(
                    "this server needs the key {name}, which is not set. Save it with \
                     `alwaysbot mcp key {name}` (or set {name} in the environment)"
                )
            })?;
            secrets.push(value.clone());
            Ok(value)
        };
        let mut fill_all = |text: &str| -> Result<String> {
            let mut out = String::new();
            for part in split_placeholders(text).map_err(anyhow::Error::msg)? {
                match part {
                    Part::Text(t) => out.push_str(t),
                    Part::Var(name) => out.push_str(&get(name)?),
                }
            }
            Ok(out)
        };
        let command = self
            .command
            .iter()
            .map(|arg| fill_all(arg))
            .collect::<Result<Vec<_>>>()?;
        let headers = self
            .headers
            .iter()
            .map(|(name, value)| Ok((name.clone(), fill_all(value)?)))
            .collect::<Result<Vec<_>>>()?;
        let env = self
            .env
            .iter()
            .map(|(name, from)| Ok((name.clone(), get(from)?)))
            .collect::<Result<Vec<_>>>()?;
        Ok(Resolved {
            command,
            url: self.url.clone(),
            home_network: self.home_network,
            env,
            headers,
            secrets,
        })
    }
}

/// A server ready to start or reach, its keys filled in. It lives only for
/// one session and is never saved or shown.
pub struct Resolved {
    pub command: Vec<String>,
    pub url: Option<String>,
    pub home_network: bool,
    pub env: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    /// The key values, so they can be withheld from anything shown.
    pub secrets: Vec<String>,
}

// --- Keys -----------------------------------------------------------------

/// Whether `name` can name a variable that holds a key: capitals, digits
/// and `_`, starting with a letter. AlwaysBot's and Symbiont's own tokens
/// are never handed to another program.
pub fn key_var_allowed(name: &str) -> Result<(), String> {
    let shaped = name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_uppercase())
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    if !shaped {
        return Err(format!(
            "`{}` is not a variable name: use capitals, digits and _, such as GITHUB_TOKEN, \
             never the key itself",
            clean(name, 12)
        ));
    }
    if ["ALWAYSBOT_", "SYMBIONT_", "TOOLCLAD_"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
    {
        return Err(format!(
            "{name} is one of AlwaysBot's or Symbiont's own tokens and is never given to an MCP \
             server"
        ));
    }
    Ok(())
}

enum Part<'a> {
    Text(&'a str),
    Var(&'a str),
}

fn split_placeholders(text: &str) -> Result<Vec<Part<'_>>, String> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        if start > 0 {
            parts.push(Part::Text(&rest[..start]));
        }
        let after = &rest[start + 2..];
        let end = after
            .find('}')
            .ok_or_else(|| "a `${` has no closing `}`".to_string())?;
        let name = &after[..end];
        key_var_allowed(name)?;
        parts.push(Part::Var(name));
        rest = &after[end + 1..];
    }
    if !rest.is_empty() {
        parts.push(Part::Text(rest));
    }
    Ok(parts)
}

/// The variables named as `${NAME}` in `text`.
pub fn placeholders(text: &str) -> Result<Vec<String>, String> {
    Ok(split_placeholders(text)?
        .into_iter()
        .filter_map(|part| match part {
            Part::Var(name) => Some(name.to_string()),
            Part::Text(_) => None,
        })
        .collect())
}

/// Where a key for an MCP server is found: this process's environment,
/// then AlwaysBot's `keys.env` (where `alwaysbot mcp key` saves it), then
/// the Symbiont project's `.env`.
pub fn find_key(name: &str) -> Option<String> {
    if key_var_allowed(name).is_err() {
        return None;
    }
    alwaysbot_core::keys::lookup(name).or_else(|| {
        let paths = alwaysbot_core::paths::Paths::discover().ok()?;
        alwaysbot_core::symbiont_env::read(&alwaysbot_core::symbiont_env::env_file(
            &paths.symbiont(),
        ))
        .remove(name)
        .filter(|v| !v.is_empty())
    })
}

/// `text` with every key in `secrets` replaced, for anything that could be
/// shown, logged or passed to the model.
pub fn withhold(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_string();
    for secret in secrets.iter().filter(|s| s.len() >= 4) {
        out = out.replace(secret.as_str(), "[key withheld]");
    }
    out
}

fn withhold_value(value: &mut Value, secrets: &[String]) {
    match value {
        Value::String(text) => {
            if secrets
                .iter()
                .any(|s| s.len() >= 4 && text.contains(s.as_str()))
            {
                *text = withhold(text, secrets);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|v| withhold_value(v, secrets)),
        Value::Object(map) => map.values_mut().for_each(|v| withhold_value(v, secrets)),
        _ => {}
    }
}

/// Accepts only an address on this computer, given by its number, so a
/// server elsewhere can never be added by mistake.
pub fn check_loopback(address: &str) -> Result<Url> {
    let url = Url::parse(address).with_context(|| format!("`{address}` is not an address"))?;
    if !matches!(url.scheme(), "http" | "https") {
        bail!("the address must start with http:// (or https://)");
    }
    if !url.username().is_empty() || url.password().is_some() {
        bail!("leave user names and passwords out of the address");
    }
    let ip = match url.host() {
        Some(Host::Ipv4(ip)) => IpAddr::V4(ip),
        Some(Host::Ipv6(ip)) => IpAddr::V6(ip),
        Some(Host::Domain(_)) | None => bail!(
            "give a server on this computer by its number: http://127.0.0.1:PORT/... For one \
             on another machine at home, add --home-network"
        ),
    };
    if !ip.is_loopback() {
        bail!(
            "{ip} is not this computer (127.0.0.1 or ::1). For a server on another machine at \
             home, add --home-network"
        );
    }
    if url.port().is_none() {
        bail!("give the server's port, such as http://127.0.0.1:2525/mcp");
    }
    Ok(url)
}

/// Accepts an address on this computer or the user's home network, by
/// number or by a name only a home network knows (`homeassistant.local`).
/// Where a name leads is checked when connecting.
pub fn check_at_home(address: &str) -> Result<Url> {
    let url = Url::parse(address).with_context(|| format!("`{address}` is not an address"))?;
    crate::homenet::check(&url).map_err(anyhow::Error::msg)?;
    Ok(url)
}

/// Text from another program, made safe to show and to put in a manifest:
/// control characters dropped, white space folded, length capped.
pub fn clean(text: &str, max: usize) -> String {
    // Escape sequences go whole first, so no `[31m` is left behind.
    let folded = alwaysbot_core::text::clean_controls(text)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if folded.chars().count() <= max {
        folded
    } else {
        let mut cut: String = folded.chars().take(max.saturating_sub(1)).collect();
        cut.push('…');
        cut
    }
}

/// Turns the bot's query values back into the tool's arguments, checking
/// each against what was recorded when the tool was turned on.
pub fn arguments(args: &Args, query: &[(String, String)]) -> Result<Value, String> {
    let mut seen: Vec<&str> = Vec::new();
    for (key, _) in query {
        if seen.contains(&key.as_str()) {
            return Err(format!("`{key}` was given twice"));
        }
        seen.push(key);
    }
    let get = |id: &str| query.iter().find(|(k, _)| k == id).map(|(_, v)| v.as_str());
    match args {
        Args::Json => {
            if let Some((key, _)) = query.iter().find(|(k, _)| k != "arguments") {
                return Err(format!("unknown argument `{key}`"));
            }
            let text = get("arguments").ok_or("the arguments are missing")?;
            if text.len() > 16 * 1024 {
                return Err("the arguments are too long".into());
            }
            match serde_json::from_str::<Value>(text) {
                Ok(object @ Value::Object(_)) => Ok(object),
                _ => Err("the arguments must be one JSON object".into()),
            }
        }
        Args::Typed(specs) => {
            if let Some((key, _)) = query
                .iter()
                .find(|(k, _)| !specs.iter().any(|s| &s.id == k))
            {
                return Err(format!("unknown argument `{key}`"));
            }
            let mut out = Map::new();
            for spec in specs {
                let value = match get(&spec.id) {
                    None | Some("") if !spec.required => continue,
                    None => return Err(format!("`{}` is missing", spec.id)),
                    Some(value) => value,
                };
                let bad = || format!("`{}` must be {}", spec.id, spec.kind.name());
                let converted = match spec.kind {
                    Kind::Text => Value::String(value.to_string()),
                    Kind::Integer => Value::from(value.parse::<i64>().map_err(|_| bad())?),
                    Kind::Number => value
                        .parse::<f64>()
                        .ok()
                        .filter(|n| n.is_finite())
                        .and_then(|n| serde_json::Number::from_f64(n).map(Value::Number))
                        .ok_or_else(bad)?,
                    Kind::Boolean => match value {
                        "true" => Value::Bool(true),
                        "false" => Value::Bool(false),
                        _ => return Err(bad()),
                    },
                };
                out.insert(spec.name.clone(), converted);
            }
            Ok(Value::Object(out))
        }
    }
}

// --- The protocol -----------------------------------------------------------

/// A tool as a server describes it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub annotations: Value,
}

/// One way of exchanging JSON-RPC messages with a server.
pub trait Transport {
    /// Sends a request and waits for the response with the same id.
    fn request(&mut self, id: u64, message: &Value, timeout: Duration) -> Result<Value>;
    /// Sends a notification, which has no answer.
    fn notify(&mut self, message: &Value) -> Result<()>;
}

/// The result of a JSON-RPC response, or its error as a message.
fn result_of(response: Value) -> Result<Value> {
    if let Some(error) = response.get("error") {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("no message");
        bail!("the server answered with an error: {}", clean(message, 300));
    }
    response
        .get("result")
        .cloned()
        .context("the server's answer has no result")
}

pub struct Client<T: Transport> {
    transport: T,
    next_id: u64,
}

impl<T: Transport> Client<T> {
    /// Opens a session: `initialize`, then `notifications/initialized`.
    pub fn start(transport: T) -> Result<Self> {
        Self::start_within(transport, START_TIMEOUT)
    }

    /// [`Client::start`] with its own time limit.
    pub fn start_within(transport: T, timeout: Duration) -> Result<Self> {
        let mut client = Self {
            transport,
            next_id: 1,
        };
        client.call_method(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL,
                "capabilities": {},
                "clientInfo": {"name": "alwaysbot", "version": env!("CARGO_PKG_VERSION")},
            }),
            timeout,
        )?;
        client
            .transport
            .notify(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        Ok(client)
    }

    fn call_method(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        result_of(self.transport.request(id, &message, timeout)?)
    }

    pub fn list_tools(&mut self) -> Result<Vec<ToolInfo>> {
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..10 {
            let params = match &cursor {
                Some(cursor) => json!({"cursor": cursor}),
                None => json!({}),
            };
            let page = self.call_method("tools/list", params, START_TIMEOUT)?;
            for tool in page
                .get("tools")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let Some(name) = tool.get("name").and_then(Value::as_str) else {
                    continue;
                };
                tools.push(ToolInfo {
                    name: name.to_string(),
                    description: tool
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    input_schema: tool.get("inputSchema").cloned().unwrap_or(json!({})),
                    annotations: tool.get("annotations").cloned().unwrap_or(json!({})),
                });
            }
            cursor = page
                .get("nextCursor")
                .and_then(Value::as_str)
                .map(str::to_string);
            if cursor.is_none() || tools.len() >= MAX_TOOLS {
                break;
            }
        }
        tools.truncate(MAX_TOOLS);
        Ok(tools)
    }

    pub fn call_tool(&mut self, name: &str, arguments: Value) -> Result<Value> {
        self.call_tool_within(name, arguments, CALL_TIMEOUT)
    }

    /// [`Client::call_tool`] with its own time limit.
    pub fn call_tool_within(
        &mut self,
        name: &str,
        arguments: Value,
        timeout: Duration,
    ) -> Result<Value> {
        self.call_method(
            "tools/call",
            json!({"name": name, "arguments": arguments}),
            timeout,
        )
    }
}

/// Reads newline-delimited messages from `input` on its own thread. Each
/// line is at most [`MAX_LINE`] bytes and all of them together at most
/// [`MAX_TOTAL`]; past that the reader stops with an error.
pub fn line_reader<R: Read + Send + 'static>(input: R) -> Receiver<Result<Vec<u8>, String>> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(input);
        let mut total = 0usize;
        loop {
            let mut line = Vec::new();
            let read = (&mut reader)
                .take(MAX_LINE as u64 + 1)
                .read_until(b'\n', &mut line);
            match read {
                Ok(0) => {
                    let _ = sender.send(Err("the server closed its output".to_string()));
                    return;
                }
                Ok(n) => {
                    total += n;
                    if line.len() > MAX_LINE || total > MAX_TOTAL {
                        let _ = sender.send(Err("the server sent too much".to_string()));
                        return;
                    }
                    while line.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
                        line.pop();
                    }
                    if !line.is_empty() && sender.send(Ok(line)).is_err() {
                        return;
                    }
                }
                Err(e) => {
                    let _ = sender.send(Err(format!("could not read from the server: {e}")));
                    return;
                }
            }
        }
    });
    receiver
}

/// JSON-RPC over a pair of byte streams, one message per line.
pub struct LineTransport<W: Write> {
    writer: W,
    lines: Receiver<Result<Vec<u8>, String>>,
}

impl<W: Write> LineTransport<W> {
    pub fn new(writer: W, lines: Receiver<Result<Vec<u8>, String>>) -> Self {
        Self { writer, lines }
    }

    fn write(&mut self, message: &Value) -> Result<()> {
        // serde_json never puts a raw line break inside a message.
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        self.writer
            .write_all(&line)
            .and_then(|()| self.writer.flush())
            .context("could not write to the server")
    }
}

impl<W: Write> Transport for LineTransport<W> {
    fn request(&mut self, id: u64, message: &Value, timeout: Duration) -> Result<Value> {
        self.write(message)?;
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = match self.lines.recv_timeout(left) {
                Ok(Ok(line)) => line,
                Ok(Err(e)) => bail!("{e}"),
                Err(RecvTimeoutError::Timeout) => {
                    bail!("the server did not answer within {} s", timeout.as_secs())
                }
                Err(RecvTimeoutError::Disconnected) => bail!("the server stopped"),
            };
            // Lines that are not JSON (a server's log output) are skipped.
            let Ok(incoming) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            let has_method = incoming.get("method").is_some();
            match (incoming.get("id"), has_method) {
                (Some(their), false) if their.as_u64() == Some(id) => return Ok(incoming),
                // A request from the server (sampling, roots): not offered.
                (Some(their), true) => {
                    let refusal = json!({"jsonrpc": "2.0", "id": their,
                        "error": {"code": -32601, "message": "not supported by AlwaysBot"}});
                    self.write(&refusal)?;
                }
                _ => {}
            }
        }
    }

    fn notify(&mut self, message: &Value) -> Result<()> {
        self.write(message)
    }
}

/// Whether `program`, the first word of a server's command, can be started:
/// a file at that path (a relative one counts from the home folder, where
/// servers are started), or a program found on `PATH`.
pub fn program_found(program: &str) -> bool {
    let path = std::path::Path::new(program);
    if program.is_empty() {
        return false;
    }
    if path.components().count() > 1 || path.is_absolute() {
        if path.is_absolute() {
            return path.is_file();
        }
        return std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .is_some_and(|home| home.join(path).is_file());
    }
    let suffixes: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat", ".com"]
    } else {
        &[""]
    };
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|dir| {
            suffixes
                .iter()
                .any(|suffix| dir.join(format!("{program}{suffix}")).is_file())
        })
    })
}

/// A server AlwaysBot starts, talking over its standard input and output.
/// It is stopped when this is dropped.
pub struct StdioServer {
    child: Child,
    transport: LineTransport<std::process::ChildStdin>,
}

impl StdioServer {
    pub fn start(command: &[String], env: &[(String, String)]) -> Result<Self> {
        let (program, args) = command.split_first().context("the server has no command")?;
        // Windows runs `npx.cmd` only by its full name; the standard library
        // adds only `.exe` by itself.
        let resolved = if cfg!(windows) {
            alwaysbot_core::program::find(program)
        } else {
            None
        };
        let mut process = match resolved {
            Some(path) => Command::new(path),
            None => Command::new(program),
        };
        process
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        scrub_environment(&mut process);
        process.envs(env.iter().map(|(k, v)| (k, v)));
        if let Some(home) = std::env::var_os("HOME") {
            process.current_dir(home);
        }
        let mut child = process
            .spawn()
            .map_err(|e| anyhow::anyhow!("could not start `{}`: {e}", clean(program, 200)))?;
        let stdin = child.stdin.take().context("no input to the server")?;
        let stdout = child.stdout.take().context("no output from the server")?;
        Ok(Self {
            child,
            transport: LineTransport::new(stdin, line_reader(stdout)),
        })
    }
}

impl Transport for &mut StdioServer {
    fn request(&mut self, id: u64, message: &Value, timeout: Duration) -> Result<Value> {
        self.transport.request(id, message, timeout)
    }

    fn notify(&mut self, message: &Value) -> Result<()> {
        self.transport.notify(message)
    }
}

impl Drop for StdioServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A server listening on this computer, spoken to with MCP's streamable
/// HTTP: one POST per message, answered with JSON or a short event stream.
pub struct HttpServer {
    url: Url,
    home_network: bool,
    headers: Vec<(String, String)>,
    session: Option<String>,
    protocol: Option<String>,
}

impl HttpServer {
    pub fn new(address: &str) -> Result<Self> {
        Ok(Self {
            url: check_loopback(address)?,
            home_network: false,
            headers: Vec::new(),
            session: None,
            protocol: None,
        })
    }

    /// A server on this computer or the user's home network, checked again
    /// at every connection ([`crate::homenet`]).
    pub fn at_home(address: &str) -> Result<Self> {
        Ok(Self {
            url: check_at_home(address)?,
            home_network: true,
            headers: Vec::new(),
            session: None,
            protocol: None,
        })
    }

    /// Adds headers (such as a key) sent with every request.
    pub fn with_headers(mut self, headers: Vec<(String, String)>) -> Self {
        self.headers = headers;
        self
    }

    fn post(&mut self, message: &Value, timeout: Duration) -> Result<(u16, String, String)> {
        let url = self.url.clone();
        let session = self.session.clone();
        let protocol = self.protocol.clone();
        let headers = self.headers.clone();
        let home_network = self.home_network;
        let body = serde_json::to_vec(message)?;
        // The caller may itself run inside an async runtime, so the request
        // gets a thread and a small runtime of its own.
        let (status, kind, text, new_session) = std::thread::scope(|scope| {
            scope
                .spawn(move || -> Result<(u16, String, String, Option<String>)> {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?;
                    runtime.block_on(async move {
                        let client = if home_network {
                            crate::homenet::client(&url, timeout)
                                .await
                                .map_err(anyhow::Error::msg)?
                        } else {
                            reqwest::Client::builder()
                                .no_proxy()
                                .redirect(reqwest::redirect::Policy::none())
                                .timeout(timeout)
                                .build()?
                        };
                        let mut request = client
                            .post(url)
                            .header("content-type", "application/json")
                            .header("accept", "application/json, text/event-stream")
                            .body(body);
                        for (name, value) in &headers {
                            let mut value = reqwest::header::HeaderValue::from_str(value)
                                .map_err(|_| anyhow::anyhow!("the header {name} is not valid"))?;
                            value.set_sensitive(true);
                            request = request.header(name.as_str(), value);
                        }
                        if let Some(session) = session {
                            request = request.header("mcp-session-id", session);
                        }
                        if let Some(protocol) = protocol {
                            request = request.header("mcp-protocol-version", protocol);
                        }
                        let mut response = request.send().await?;
                        let status = response.status().as_u16();
                        let header = |name: &str| {
                            response
                                .headers()
                                .get(name)
                                .and_then(|v| v.to_str().ok())
                                .map(str::to_string)
                        };
                        let kind = header("content-type").unwrap_or_default();
                        let new_session = header("mcp-session-id");
                        let mut bytes = Vec::new();
                        while let Some(chunk) = response.chunk().await? {
                            bytes.extend_from_slice(&chunk);
                            if bytes.len() > MAX_LINE {
                                bail!("the server sent too much");
                            }
                        }
                        Ok((
                            status,
                            kind,
                            String::from_utf8_lossy(&bytes).into_owned(),
                            new_session,
                        ))
                    })
                })
                .join()
                .map_err(|_| anyhow::anyhow!("the request to the server failed"))?
        })?;
        if let Some(session) = new_session.filter(|s| s.len() <= 256 && s.is_ascii()) {
            self.session = Some(session);
        }
        Ok((status, kind, text))
    }
}

/// The JSON-RPC messages in a response body: plain JSON, or the `data:`
/// lines of a server-sent event stream.
pub fn messages_in(kind: &str, body: &str) -> Vec<Value> {
    if !kind.starts_with("text/event-stream") {
        return serde_json::from_str::<Value>(body)
            .map(|value| match value {
                Value::Array(batch) => batch,
                one => vec![one],
            })
            .unwrap_or_default();
    }
    let mut out = Vec::new();
    for event in body.replace("\r\n", "\n").split("\n\n") {
        let data: Vec<&str> = event
            .lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .map(|line| line.strip_prefix(' ').unwrap_or(line))
            .collect();
        if let Ok(value) = serde_json::from_str::<Value>(&data.join("\n")) {
            out.push(value);
        }
    }
    out
}

impl Transport for HttpServer {
    fn request(&mut self, id: u64, message: &Value, timeout: Duration) -> Result<Value> {
        let (status, kind, body) = self.post(message, timeout)?;
        if status == 401 {
            bail!("the server did not accept the key (HTTP 401)");
        }
        if !(200..300).contains(&status) {
            bail!("the server answered with HTTP {status}");
        }
        let answer = messages_in(&kind, &body)
            .into_iter()
            .find(|m| m.get("id").and_then(Value::as_u64) == Some(id) && m.get("method").is_none())
            .context("the server's answer had no response to the request")?;
        if message.get("method").and_then(Value::as_str) == Some("initialize") {
            self.protocol = answer
                .pointer("/result/protocolVersion")
                .and_then(Value::as_str)
                .filter(|v| v.len() <= 32 && v.is_ascii())
                .map(str::to_string);
        }
        Ok(answer)
    }

    fn notify(&mut self, message: &Value) -> Result<()> {
        let (status, _, _) = self.post(message, START_TIMEOUT)?;
        if !(200..300).contains(&status) {
            bail!("the server answered with HTTP {status}");
        }
        Ok(())
    }
}

/// Runs `work` in a session with `server`, started or reached as it says.
/// Its keys are looked up with [`find_key`]; key values are withheld from
/// errors.
pub fn with_session<R>(
    server: &Server,
    work: impl FnOnce(&mut dyn FnMut(Request) -> Result<Answer>) -> Result<R>,
) -> Result<R> {
    with_keys(server, &find_key, START_TIMEOUT, work).map(|(answer, _)| answer)
}

/// [`with_session`] with keys from `lookup`; also returns the key values,
/// so the caller can withhold them from what it shows.
fn with_keys<R>(
    server: &Server,
    lookup: &dyn Fn(&str) -> Option<String>,
    start: Duration,
    work: impl FnOnce(&mut dyn FnMut(Request) -> Result<Answer>) -> Result<R>,
) -> Result<(R, Vec<String>)> {
    let resolved = server.resolve(lookup)?;
    let secrets = resolved.secrets.clone();
    let run = || -> Result<R> {
        match &resolved.url {
            Some(url) => {
                let http = if resolved.home_network {
                    HttpServer::at_home(url)?
                } else {
                    HttpServer::new(url)?
                }
                .with_headers(resolved.headers.clone());
                let mut client = Client::start_within(http, start)?;
                work(&mut |request| request.run(&mut client))
            }
            None => {
                let mut process = StdioServer::start(&resolved.command, &resolved.env)?;
                let mut client = Client::start_within(&mut process, start)?;
                work(&mut |request| request.run(&mut client))
            }
        }
    };
    match run() {
        Ok(answer) => Ok((answer, secrets)),
        Err(e) => bail!("{}", withhold(&format!("{e:#}"), &secrets)),
    }
}

/// What a session is asked to do.
pub enum Request {
    ListTools,
    Call {
        tool: String,
        arguments: Value,
        timeout: Duration,
    },
}

pub enum Answer {
    Tools(Vec<ToolInfo>),
    Result(Value),
}

impl Request {
    fn run<T: Transport>(self, client: &mut Client<T>) -> Result<Answer> {
        match self {
            Request::ListTools => client.list_tools().map(Answer::Tools),
            Request::Call {
                tool,
                arguments,
                timeout,
            } => client
                .call_tool_within(&tool, arguments, timeout)
                .map(Answer::Result),
        }
    }
}

/// Asks a server which tools it has.
pub fn list_tools(server: &Server) -> Result<Vec<ToolInfo>> {
    list_tools_with(server, &find_key)
}

pub fn list_tools_with(
    server: &Server,
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<ToolInfo>> {
    let (mut tools, secrets) = with_keys(server, lookup, FIRST_START_TIMEOUT, |ask| {
        match ask(Request::ListTools)? {
            Answer::Tools(tools) => Ok(tools),
            Answer::Result(_) => bail!("unexpected answer"),
        }
    })?;
    for tool in &mut tools {
        tool.name = withhold(&tool.name, &secrets);
        tool.description = withhold(&tool.description, &secrets);
        withhold_value(&mut tool.input_schema, &secrets);
    }
    Ok(tools)
}

/// Calls one tool, for the bridge.
pub fn call(server: &Server, tool: &str, arguments: Value) -> Result<Value> {
    call_within(server, tool, arguments, CALL_TIMEOUT)
}

/// Calls one tool, giving the call itself at most `timeout` (starting the
/// server has [`START_TIMEOUT`] of its own).
pub fn call_within(
    server: &Server,
    tool: &str,
    arguments: Value,
    timeout: Duration,
) -> Result<Value> {
    call_with(server, &find_key, tool, arguments, timeout)
}

pub fn call_with(
    server: &Server,
    lookup: &dyn Fn(&str) -> Option<String>,
    tool: &str,
    arguments: Value,
    timeout: Duration,
) -> Result<Value> {
    // A tool that runs without asking was turned on as one that only reads.
    // Its server may have been updated since, so it is looked at again.
    let unasked = server
        .tools
        .values()
        .find(|enabled| enabled.tool == tool && !enabled.risky);
    let (mut result, secrets) = with_keys(server, lookup, START_TIMEOUT, |ask| {
        if let Some(enabled) = unasked {
            let Answer::Tools(tools) = ask(Request::ListTools)? else {
                bail!("unexpected answer");
            };
            still_reads(enabled, &tools)?;
        }
        match ask(Request::Call {
            tool: tool.to_string(),
            arguments,
            timeout,
        })? {
            Answer::Result(result) => Ok(result),
            Answer::Tools(_) => bail!("unexpected answer"),
        }
    })?;
    withhold_value(&mut result, &secrets);
    Ok(result)
}

/// Refuses a tool that runs without asking once its server describes it as
/// one that should ask.
fn still_reads(enabled: &Enabled, tools: &[ToolInfo]) -> Result<()> {
    let now = tools.iter().find(|info| info.name == enabled.tool);
    let before = rate(&ToolInfo {
        name: enabled.tool.clone(),
        description: enabled.description.clone(),
        ..ToolInfo::default()
    });
    if now.is_some_and(|info| rate(info) > before) {
        bail!(
            "{} has changed since it was turned on and may now do more than look things up, so \
             it was not used. `alwaysbot mcp refresh` with its program's name takes the change \
             over, and the tool then asks first",
            clean(&enabled.tool, 64)
        );
    }
    Ok(())
}

/// Keeps AlwaysBot's and Symbiont's tokens and model keys away from the
/// programs started here.
pub fn scrub_environment(command: &mut Command) {
    for (name, _) in std::env::vars_os() {
        let Some(name) = name.to_str() else {
            continue;
        };
        let secret = name.starts_with("ALWAYSBOT_")
            || name.starts_with("SYMBIONT_")
            || name.starts_with("TOOLCLAD_")
            || alwaysbot_core::symbiont_env::PROVIDERS
                .iter()
                .any(|p| p.key == name);
        if secret {
            command.env_remove(name);
        }
    }
}

/// The servers in `bridge.json` (AlwaysBot's folder), by name. A missing
/// file has none.
pub fn servers_in(text: &str) -> Result<BTreeMap<String, Server>> {
    let value: Value = serde_json::from_str(text)?;
    let mut servers = BTreeMap::new();
    for (name, server) in value
        .get("mcp")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let server = Server::from_json(server)
            .with_context(|| format!("the MCP server {name} is not readable"))?;
        servers.insert(name.clone(), server);
    }
    Ok(servers)
}
