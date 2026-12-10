//! AlwaysBot's bridge: a small web server on 127.0.0.1 that runs calendar
//! and mail reads through gog and calls local MCP servers, on behalf of
//! Symbiont tools.
//!
//! Symbiont runs command tools in its sandbox, with no network, no home
//! folder and no session bus, so a program that needs the keyring (gog) or a
//! desktop app (a mail app's MCP server) cannot run there. Its web tools can
//! reach one exact loopback address, though, with a key from the
//! environment. So each of these tools is a GET to this bridge, with the
//! bridge's token (`ALWAYSBOT_BRIDGE_TOKEN` in the Symbiont project's
//! `.env`), and the bridge runs only what the user turned on, with fixed
//! arguments, typed values and limits on time and size.
//!
//! `alwaysbot symbiont up` starts the bridge beside the runtime when
//! something is turned on, and it stops when the runtime does.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use alwaysbot_core::symbiont_env;
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};

use crate::gog;
use crate::mcp;
use crate::paths::Paths;

/// The variable that holds the bridge's token, in the Symbiont project's
/// `.env` (where `symbi up` reads it for the tools' header) and nowhere
/// else.
pub const TOKEN_ENV: &str = "ALWAYSBOT_BRIDGE_TOKEN";
/// The bridge's port unless `bridge.json` says otherwise.
pub const DEFAULT_PORT: u16 = 8097;
/// Requests handled at once; more are turned away.
const MAX_ACTIVE: usize = 4;
/// Longest request head.
const MAX_HEAD: usize = 16 * 1024;

/// A Cedar rule kept beside the presets: a tool marked high risk never runs
/// without the user's yes, whichever preset is on. Symbiont enforces the
/// same for such tools by itself; this says it in policy too.
pub const POLICY_FILE: &str = "policies/alwaysbot-tools.cedar";
const POLICY: &str = "\
// Written by AlwaysBot for calendar, mail and local MCP tools.
//
// A tool marked risk_tier = \"high\" or \"critical\" (mail search, a local
// program's tool that may send, change or delete) never runs without your
// yes for that exact call, whichever permissions preset is on. The presets
// leave this file alone; delete it only together with those tools.

forbid(principal, action, resource)
when { resource has risk_tier && (resource.risk_tier == \"high\" || resource.risk_tier == \"critical\") }
unless { context has has_human_approval && context.has_human_approval == true };
";

/// What is turned on, kept in `bridge.json` in AlwaysBot's folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub port: u16,
    pub calendar: bool,
    pub mail: bool,
    /// The Google account gog uses, when the user named one.
    pub account: Option<String>,
    pub servers: BTreeMap<String, mcp::Server>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            calendar: false,
            mail: false,
            account: None,
            servers: BTreeMap::new(),
        }
    }
}

impl Settings {
    pub fn path(paths: &Paths) -> PathBuf {
        paths.home.join("bridge.json")
    }

    pub fn load(paths: &Paths) -> Result<Self> {
        let path = Self::path(paths);
        match fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text)
                .with_context(|| format!("{} is not readable; fix or delete it", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("could not read {}", path.display())),
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        let value: Value = serde_json::from_str(text)?;
        let flag = |key: &str| value.pointer(key).and_then(Value::as_bool).unwrap_or(false);
        let mut servers = BTreeMap::new();
        for (name, server) in value
            .get("mcp")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            let server = mcp::Server::from_json(server)
                .with_context(|| format!("the MCP server {name} is not readable"))?;
            servers.insert(name.clone(), server);
        }
        Ok(Self {
            port: value
                .get("port")
                .and_then(Value::as_u64)
                .and_then(|p| u16::try_from(p).ok())
                .filter(|p| *p >= 1024)
                .unwrap_or(DEFAULT_PORT),
            calendar: flag("/google/calendar"),
            mail: flag("/google/mail"),
            account: value
                .pointer("/google/account")
                .and_then(Value::as_str)
                .map(str::to_string),
            servers,
        })
    }

    pub fn to_json(&self) -> Value {
        let servers: serde_json::Map<String, Value> = self
            .servers
            .iter()
            .map(|(name, server)| (name.clone(), server.to_json()))
            .collect();
        json!({
            "port": self.port,
            "google": {"calendar": self.calendar, "mail": self.mail, "account": self.account},
            "mcp": servers,
        })
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        let path = Self::path(paths);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(&self.to_json())? + "\n";
        fs::write(&path, text).with_context(|| format!("could not write {}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    /// Whether the bridge has anything to serve.
    pub fn anything_on(&self) -> bool {
        self.calendar || self.mail || self.servers.values().any(|s| !s.tools.is_empty())
    }
}

/// Gets the Symbiont project ready for bridge tools: the token in `.env`
/// and the high-risk rule in its policies.
pub fn prepare_project(project: &Path) -> Result<()> {
    if !project.join("symbiont.toml").exists() {
        bail!("no Symbiont project yet; run `alwaysbot symbiont init` first");
    }
    symbiont_env::add_missing(project, &[(TOKEN_ENV, secret()?)]).with_context(|| {
        format!(
            "could not write {}",
            symbiont_env::env_file(project).display()
        )
    })?;
    let policy = project.join(POLICY_FILE);
    if !policy.exists() {
        if let Some(parent) = policy.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&policy, POLICY)
            .with_context(|| format!("could not write {}", policy.display()))?;
    }
    Ok(())
}

/// 24 random bytes as hex.
fn secret() -> Result<String> {
    let mut bytes = [0u8; 24];
    fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .context("could not read random bytes for a token")?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Keeps AlwaysBot's and Symbiont's tokens and model keys away from the
/// programs the bridge starts.
pub fn scrub_environment(command: &mut Command) {
    for (name, _) in std::env::vars_os() {
        let Some(name) = name.to_str() else {
            continue;
        };
        let secret = name.starts_with("ALWAYSBOT_")
            || name.starts_with("SYMBIONT_")
            || name.starts_with("TOOLCLAD_")
            || symbiont_env::PROVIDERS.iter().any(|p| p.key == name);
        if secret {
            command.env_remove(name);
        }
    }
}

/// What a program printed, cut off at a limit.
#[derive(Debug, Default)]
pub struct Output {
    pub status_ok: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Runs a program with explicit arguments (never a shell), no input, a
/// scrubbed environment, a time limit and a cap on what it may print.
pub fn run_program(argv: &[String], timeout: Duration, max: usize) -> Result<Output> {
    let (program, args) = argv.split_first().context("nothing to run")?;
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    scrub_environment(&mut command);
    let mut child = command
        .spawn()
        .with_context(|| format!("could not start `{program}`"))?;
    let capture = |stream: Option<Box<dyn Read + Send>>, cap: usize| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(stream) = stream {
                let _ = stream.take(cap as u64).read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let stdout = capture(child.stdout.take().map(|s| Box::new(s) as _), max);
    let stderr = capture(child.stderr.take().map(|s| Box::new(s) as _), 8192);
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    let output = Output {
        status_ok: status.is_some_and(|s| s.success()),
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    };
    if status.is_none() {
        bail!(
            "`{program}` took longer than {} s and was stopped",
            timeout.as_secs()
        );
    }
    Ok(output)
}

/// What the bridge does for a request, behind a trait so tests can stand in
/// for gog and MCP servers.
pub trait Backend {
    fn gog(&self, argv: &[String]) -> Result<Vec<u8>, String>;
    fn mcp(&self, server: &mcp::Server, tool: &str, arguments: Value) -> Result<Value, String>;
}

/// The real thing: runs gog and talks to MCP servers.
pub struct Live;

impl Backend for Live {
    fn gog(&self, argv: &[String]) -> Result<Vec<u8>, String> {
        let output = run_program(argv, Duration::from_secs(40), 4 * 1024 * 1024)
            .map_err(|e| e.to_string())?;
        if !output.status_ok {
            let said = String::from_utf8_lossy(&output.stderr);
            let first = said
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("no reason given");
            return Err(format!("gog failed: {}", mcp::clean(first, 300)));
        }
        Ok(output.stdout)
    }

    fn mcp(&self, server: &mcp::Server, tool: &str, arguments: Value) -> Result<Value, String> {
        mcp::call(server, tool, arguments).map_err(|e| format!("{e:#}"))
    }
}

/// A parsed request head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub authorization: Option<String>,
}

/// Parses the head of an HTTP/1.1 request.
pub fn parse_head(head: &str) -> Option<Request> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_string();
    let target = first.next()?;
    if !first.next()?.starts_with("HTTP/1.") {
        return None;
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let query = url::form_urlencoded::parse(query.as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let authorization = lines
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("authorization"))
        .map(|(_, value)| value.trim().to_string());
    Some(Request {
        method,
        path: path.to_string(),
        query,
        authorization,
    })
}

/// Compares without stopping at the first difference.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn refuse(status: u16, message: &str) -> (u16, Value) {
    (status, json!({"error": message}))
}

/// Answers one request: status and JSON body.
pub fn answer(
    request: &Request,
    token: &str,
    settings: &Settings,
    backend: &dyn Backend,
) -> (u16, Value) {
    let expected = format!("Bearer {token}");
    let allowed = request
        .authorization
        .as_deref()
        .is_some_and(|given| same(given.as_bytes(), expected.as_bytes()));
    if token.is_empty() || !allowed {
        return refuse(401, "not allowed");
    }
    if request.method != "GET" {
        return refuse(405, "only GET");
    }
    match request.path.as_str() {
        "/gog/calendar_events" => {
            if !settings.calendar {
                return refuse(
                    403,
                    "the calendar is turned off (`alwaysbot google connect calendar`)",
                );
            }
            let argv = match gog::calendar_argv(settings.account.as_deref(), &request.query) {
                Ok(argv) => argv,
                Err(e) => return refuse(400, &e),
            };
            match backend.gog(&argv) {
                Ok(out) => (200, gog::shape_calendar(&out)),
                Err(e) => refuse(502, &e),
            }
        }
        "/gog/mail_search" => {
            if !settings.mail {
                return refuse(403, "mail is turned off (`alwaysbot google connect mail`)");
            }
            let argv = match gog::mail_argv(settings.account.as_deref(), &request.query) {
                Ok(argv) => argv,
                Err(e) => return refuse(400, &e),
            };
            match backend.gog(&argv) {
                Ok(out) => (200, gog::shape_mail(&out)),
                Err(e) => refuse(502, &e),
            }
        }
        path => match path.strip_prefix("/mcp/") {
            Some(name) => call_mcp(name, request, settings, backend),
            None => refuse(404, "no such tool"),
        },
    }
}

/// Calls the MCP tool turned on as `name`.
fn call_mcp(
    name: &str,
    request: &Request,
    settings: &Settings,
    backend: &dyn Backend,
) -> (u16, Value) {
    let found = settings.servers.iter().find_map(|(server_name, server)| {
        server
            .tools
            .get(name)
            .map(|enabled| (server_name, server, enabled))
    });
    let Some((server_name, server, enabled)) = found else {
        return refuse(404, "that tool is not turned on");
    };
    let arguments = match mcp::arguments(&enabled.args, &request.query) {
        Ok(arguments) => arguments,
        Err(e) => return refuse(400, &e),
    };
    match backend.mcp(server, &enabled.tool, arguments) {
        Ok(result) => (200, mcp::shape_result(server_name, &result)),
        Err(e) => refuse(502, &mcp::clean(&e, 400)),
    }
}

fn read_head(stream: &mut TcpStream) -> Option<String> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut byte).ok()?;
        if n == 0 || head.len() + n > MAX_HEAD {
            return None;
        }
        head.extend_from_slice(&byte[..n]);
    }
    let end = head.windows(4).position(|w| w == b"\r\n\r\n")?;
    String::from_utf8(head[..end].to_vec()).ok()
}

fn reply(stream: &mut TcpStream, status: u16, body: &Value) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        503 => "Service Unavailable",
        _ => "Bad Gateway",
    };
    let body = body.to_string();
    let _ = write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\n\
         content-length: {}\r\ncache-control: no-store\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.flush();
}

fn handle(mut stream: TcpStream, paths: &Paths, token: &str) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let Some(request) = read_head(&mut stream).as_deref().and_then(parse_head) else {
        reply(&mut stream, 400, &json!({"error": "bad request"}));
        return;
    };
    // Read the settings for every request, so turning something off takes
    // effect at once.
    let (status, body) = match Settings::load(paths) {
        Ok(settings) => answer(&request, token, &settings, &Live),
        Err(e) => refuse(503, &format!("{e:#}")),
    };
    reply(&mut stream, status, &body);
}

/// Runs the bridge until it is stopped, or until the process `parent`
/// (the runtime it was started beside) is gone.
pub fn serve(paths: &Paths, project: &Path, parent: Option<u32>) -> Result<()> {
    let settings = Settings::load(paths)?;
    let token = symbiont_env::lookup_in(project, TOKEN_ENV, TOKEN_ENV).with_context(|| {
        format!(
            "the bridge has no token yet; turn something on first \
             (`alwaysbot google connect calendar` or `alwaysbot mcp enable`), which puts \
             {TOKEN_ENV} in {}",
            symbiont_env::env_file(project).display()
        )
    })?;
    let listener = TcpListener::bind(("127.0.0.1", settings.port)).with_context(|| {
        format!(
            "could not listen on 127.0.0.1:{}; is a bridge already running? \
             (the port is `port` in {})",
            settings.port,
            Settings::path(paths).display()
        )
    })?;
    eprintln!("AlwaysBot's bridge listens on 127.0.0.1:{}.", settings.port);
    #[cfg(unix)]
    if let Some(parent) = parent {
        std::thread::spawn(move || loop {
            if std::os::unix::process::parent_id() != parent {
                std::process::exit(0);
            }
            std::thread::sleep(Duration::from_secs(1));
        });
    }
    #[cfg(not(unix))]
    let _ = parent;
    let active = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else {
            continue;
        };
        if active.fetch_add(1, Ordering::SeqCst) >= MAX_ACTIVE {
            active.fetch_sub(1, Ordering::SeqCst);
            reply(&mut stream, 503, &json!({"error": "busy; try again"}));
            continue;
        }
        let (paths, token, active) = (paths.clone(), token.clone(), active.clone());
        std::thread::spawn(move || {
            handle(stream, &paths, &token);
            active.fetch_sub(1, Ordering::SeqCst);
        });
    }
    Ok(())
}

/// Starts the bridge beside `symbi up` when something is turned on. It
/// watches this process, which `symbi` replaces, and stops with it.
pub fn start_beside_runtime(paths: &Paths) -> Result<()> {
    let settings = Settings::load(paths)?;
    if !settings.anything_on() {
        return Ok(());
    }
    if TcpListener::bind(("127.0.0.1", settings.port)).is_err() {
        println!(
            "  port {} is taken; if that is a bridge you started yourself, it keeps serving",
            settings.port
        );
        return Ok(());
    }
    let program = std::env::current_exe().context("could not find the alwaysbot program")?;
    Command::new(program)
        .args(["bridge", "--parent", &std::process::id().to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .context("could not start AlwaysBot's bridge")?;
    println!(
        "  started AlwaysBot's bridge on 127.0.0.1:{} for calendar, mail and MCP tools",
        settings.port
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Stand {
        ran: RefCell<Vec<Vec<String>>>,
        called: RefCell<Vec<(String, Value)>>,
    }

    impl Backend for Stand {
        fn gog(&self, argv: &[String]) -> Result<Vec<u8>, String> {
            self.ran.borrow_mut().push(argv.to_vec());
            Ok(br#"{"events": [], "messages": []}"#.to_vec())
        }

        fn mcp(&self, _: &mcp::Server, tool: &str, arguments: Value) -> Result<Value, String> {
            self.called.borrow_mut().push((tool.to_string(), arguments));
            Ok(json!({"content": [{"type": "text", "text": "ok"}]}))
        }
    }

    fn get(path: &str, token: &str) -> Request {
        parse_head(&format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:8097\r\nAuthorization: Bearer {token}"
        ))
        .unwrap()
    }

    fn settings() -> Settings {
        let mut settings = Settings {
            calendar: true,
            ..Settings::default()
        };
        let mut server = mcp::Server {
            command: vec!["mail-mcp".into()],
            ..mcp::Server::default()
        };
        server.tools.insert(
            "mcp_mail_search".into(),
            mcp::Enabled {
                tool: "search".into(),
                description: String::new(),
                risky: false,
                args: mcp::plan_args(
                    &json!({"properties": {"q": {"type": "string"}}, "required": ["q"]}),
                ),
            },
        );
        settings.servers.insert("mail".into(), server);
        settings
    }

    #[test]
    fn heads_parse() {
        let request = get("/mcp/mcp_mail_search?q=from%3Alandlord+rent&max=5", "t");
        assert_eq!(request.method, "GET");
        assert_eq!(request.path, "/mcp/mcp_mail_search");
        assert_eq!(
            request.query,
            [
                ("q".to_string(), "from:landlord rent".to_string()),
                ("max".to_string(), "5".to_string())
            ]
        );
        assert_eq!(request.authorization.as_deref(), Some("Bearer t"));
        assert!(parse_head("nonsense").is_none());
    }

    #[test]
    fn only_the_token_gets_in_and_only_what_is_on_runs() {
        let stand = Stand::default();
        let s = settings();
        let path = "/mcp/mcp_mail_search?q=rent";
        assert_eq!(answer(&get(path, "wrong"), "secret", &s, &stand).0, 401);
        assert_eq!(
            answer(&get(path, ""), "", &s, &stand).0,
            401,
            "no token, no entry"
        );
        let mut post = get(path, "secret");
        post.method = "POST".into();
        assert_eq!(answer(&post, "secret", &s, &stand).0, 405);
        assert_eq!(answer(&get(path, "secret"), "secret", &s, &stand).0, 200);
        assert_eq!(stand.called.borrow().len(), 1);
        assert_eq!(
            answer(&get("/elsewhere", "secret"), "secret", &s, &stand).0,
            404
        );
        assert_eq!(
            answer(&get("/mcp/mcp_mail_other", "secret"), "secret", &s, &stand).0,
            404
        );
        assert_eq!(
            stand.called.borrow().len(),
            1,
            "refused requests run nothing"
        );
    }

    #[test]
    fn calendar_and_mail_are_separate_switches() {
        let stand = Stand::default();
        let mut s = settings();
        let calendar = get("/gog/calendar_events?from=2026-12-10&to=2026-12-11", "k");
        let mail = get("/gog/mail_search?query=from%3Alandlord", "k");
        assert_eq!(answer(&calendar, "k", &s, &stand).0, 200);
        assert_eq!(answer(&mail, "k", &s, &stand).0, 403, "mail is off");
        s.mail = true;
        assert_eq!(answer(&mail, "k", &s, &stand).0, 200);
        let bad = get("/gog/calendar_events?from=tomorrow", "k");
        assert_eq!(answer(&bad, "k", &s, &stand).0, 400);
        s.calendar = false;
        assert_eq!(answer(&calendar, "k", &s, &stand).0, 403);
        let ran = stand.ran.borrow();
        assert_eq!(ran.len(), 2, "refused requests run nothing");
        assert_eq!(ran[1].last().map(String::as_str), Some("from:landlord"));
    }

    #[test]
    fn mcp_calls_go_through_with_typed_arguments() {
        let stand = Stand::default();
        let s = settings();
        let (status, body) = answer(&get("/mcp/mcp_mail_search?q=rent", "k"), "k", &s, &stand);
        assert_eq!(status, 200);
        assert_eq!(body["content"][0], "ok");
        assert_eq!(
            stand.called.borrow()[0],
            ("search".to_string(), json!({"q": "rent"}))
        );
        let (status, _) = answer(&get("/mcp/mcp_mail_search?x=1", "k"), "k", &s, &stand);
        assert_eq!(status, 400);
        assert_eq!(stand.called.borrow().len(), 1);
    }

    #[test]
    fn settings_round_trip_and_default() {
        let s = settings();
        assert_eq!(Settings::parse(&s.to_json().to_string()).unwrap(), s);
        assert!(s.anything_on());
        assert!(!Settings::default().anything_on());
        assert_eq!(Settings::parse("{}").unwrap(), Settings::default());
        assert_eq!(
            Settings::parse("{\"port\": 80}").unwrap().port,
            DEFAULT_PORT
        );
    }

    #[test]
    fn programs_run_with_limits() {
        let out = run_program(
            &["echo".into(), "a; rm -rf /".into()],
            Duration::from_secs(5),
            1024,
        )
        .unwrap();
        assert!(out.status_ok);
        assert_eq!(
            out.stdout, b"a; rm -rf /\n",
            "arguments are never a shell's"
        );
        // `yes` prints forever: the output is capped and the program ends.
        if let Ok(capped) = run_program(&["yes".into()], Duration::from_secs(2), 100) {
            assert!(!capped.status_ok);
            assert_eq!(capped.stdout.len(), 100);
        }
        let slow = run_program(
            &["sleep".into(), "5".into()],
            Duration::from_millis(200),
            10,
        );
        assert!(slow.unwrap_err().to_string().contains("was stopped"));
        assert!(run_program(&["no-such-program-xyz".into()], Duration::from_secs(1), 10).is_err());
    }

    #[test]
    fn the_project_gets_a_token_and_the_rule() {
        let dir = tempfile::tempdir().unwrap();
        assert!(prepare_project(dir.path()).is_err(), "no project yet");
        fs::write(dir.path().join("symbiont.toml"), "").unwrap();
        prepare_project(dir.path()).unwrap();
        let token = symbiont_env::read(&symbiont_env::env_file(dir.path()))[TOKEN_ENV].clone();
        assert_eq!(token.len(), 48);
        prepare_project(dir.path()).unwrap();
        let again = symbiont_env::read(&symbiont_env::env_file(dir.path()))[TOKEN_ENV].clone();
        assert_eq!(token, again, "the token is made once");
        let rule = fs::read_to_string(dir.path().join(POLICY_FILE)).unwrap();
        assert!(rule.contains("resource.risk_tier == \"high\""));
    }
}
