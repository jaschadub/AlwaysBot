//! AlwaysBot's bridge: a small web server on 127.0.0.1 that calls local
//! MCP servers, Proton's Drive program (`drive.rs`) and the scripts of
//! skills (`skills.rs`) on behalf of Symbiont tools.
//!
//! Symbiont runs command tools in its sandbox, with no network, no home
//! folder and no session bus, so a program that needs the keyring or a
//! desktop app (a mail app's MCP server) cannot run there. Its web tools can
//! reach one exact loopback address, though, with a key from the
//! environment. So each of these tools is a GET to this bridge, with the
//! bridge's token (`ALWAYSBOT_BRIDGE_TOKEN` in the Symbiont project's
//! `.env`), and the bridge runs only what the user turned on, with fixed
//! arguments, typed values and limits on time and size.
//!
//! `alwaysbot symbiont up` starts the bridge beside the runtime when
//! something is turned on or a home is set up, and it stops when the runtime does.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use alwaysbot_brain::home;
use alwaysbot_core::activity::{self, AllowedBy, Entry, Kind};
use alwaysbot_core::reach::Reach;
use alwaysbot_core::symbiont_env;
use alwaysbot_core::symbiont_setup::Readiness;
use alwaysbot_core::Config;
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};

use crate::paths::Paths;
use crate::{drive, mcp, skills};

/// The variable that holds the bridge's token, in the Symbiont project's
/// `.env` (where `symbi up` reads it for the tools' header) and nowhere
/// else.
pub const TOKEN_ENV: &str = "ALWAYSBOT_BRIDGE_TOKEN";
/// The bridge's port unless `bridge.json` says otherwise.
pub const DEFAULT_PORT: u16 = 8098;
/// Requests handled at once; more are turned away.
const MAX_ACTIVE: usize = 4;
/// Longest request head.
const MAX_HEAD: usize = 16 * 1024;

/// A Cedar rule kept beside the presets: a tool marked high risk never runs
/// without the user's yes, whichever preset is on. Symbiont enforces the
/// same for such tools by itself; this says it in policy too.
pub const POLICY_FILE: &str = "policies/alwaysbot-tools.cedar";
const POLICY: &str = "\
// Written by AlwaysBot for local MCP tools.
//
// A tool marked risk_tier = \"high\" or \"critical\" (a local program's
// tool that may send, change or delete) never runs without your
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
    pub servers: BTreeMap<String, mcp::Server>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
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
        let servers = mcp::servers_in(text)?;
        Ok(Self {
            port: value
                .get("port")
                .and_then(Value::as_u64)
                .and_then(|p| u16::try_from(p).ok())
                .filter(|p| *p >= 1024)
                .unwrap_or(DEFAULT_PORT),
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
            "mcp": servers,
        })
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        let path = Self::path(paths);
        let text = serde_json::to_string_pretty(&self.to_json())? + "\n";
        alwaysbot_core::private::write(&path, text)
            .with_context(|| format!("could not write {}", path.display()))
    }

    /// Whether the bridge has anything to serve.
    pub fn anything_on(&self) -> bool {
        self.servers.values().any(|s| !s.tools.is_empty())
    }
}

/// Gets the Symbiont project ready for bridge tools: the token in `.env`
/// and the high-risk rule in its policies.
pub fn prepare_project(project: &Path) -> Result<()> {
    if !project.join("symbiont.toml").exists() {
        bail!(
            "{}",
            Readiness::here().no_project("the bridge serves the bot's Symbiont tools")
        );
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
        alwaysbot_core::private::replace(&policy, POLICY)
            .with_context(|| format!("could not write {}", policy.display()))?;
    }
    Ok(())
}

/// 24 random bytes as hex.
fn secret() -> Result<String> {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes)
        .map_err(|e| anyhow::anyhow!("could not read random bytes for a token: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// What the bridge does for a request, behind a trait so tests can stand in
/// for MCP servers.
pub trait Backend {
    fn mcp(&self, server: &mcp::Server, tool: &str, arguments: Value) -> Result<Value, String>;

    /// One of the `home_*` tools, with its query as the model gave it.
    fn home(&self, tool: &str, query: &[(String, String)]) -> Result<(Value, Entry), String>;
}

/// The real thing: talks to MCP servers and Home Assistant.
pub struct Live<'a> {
    /// AlwaysBot's folder, where the home and its token are kept.
    pub folder: &'a Path,
}

impl Backend for Live<'_> {
    fn mcp(&self, server: &mcp::Server, tool: &str, arguments: Value) -> Result<Value, String> {
        mcp::call(server, tool, arguments).map_err(|e| format!("{e:#}"))
    }

    fn home(&self, tool: &str, query: &[(String, String)]) -> Result<(Value, Entry), String> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?
            .block_on(home::tool(self.folder, tool, query))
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

/// The refusal for a request without the token, or that is not a GET.
fn turned_away(request: &Request, token: &str) -> Option<(u16, Value)> {
    let expected = format!("Bearer {token}");
    let allowed = request
        .authorization
        .as_deref()
        .is_some_and(|given| same(given.as_bytes(), expected.as_bytes()));
    if token.is_empty() || !allowed {
        return Some(refuse(401, "not allowed"));
    }
    (request.method != "GET").then(|| refuse(405, "only GET"))
}

/// Answers one request, with the activity log's entry when a program on
/// this computer was called. The bridge is where the program runs, so this
/// is where the call is logged; the brief calls its tools itself and logs
/// them there.
pub fn answer_logged(
    request: &Request,
    token: &str,
    settings: &Settings,
    backend: &dyn Backend,
) -> (u16, Value, Option<Entry>) {
    let unlogged = |(status, body): (u16, Value)| (status, body, None);
    if let Some(refused) = turned_away(request, token) {
        return unlogged(refused);
    }
    if let Some(name) = request.path.strip_prefix("/home/") {
        return match backend.home(name, &request.query) {
            Ok((body, entry)) => (200, body, Some(entry)),
            // An answer rather than a failed call, so the model reads why
            // and what to do instead.
            Err(why) => (200, json!({"error": mcp::clean(&why, 400)}), None),
        };
    }
    match request.path.strip_prefix("/mcp/") {
        Some(name) => call_mcp(name, request, settings, backend),
        None => unlogged(refuse(404, "no such tool")),
    }
}

/// The activity log's entry for a call to `name`, a tool of the MCP server
/// `server_name`. What it was asked and what it answered are never part of
/// it.
fn call_entry(server_name: &str, server: &mcp::Server, name: &str) -> Entry {
    let place = match server.place() {
        Reach::ThisComputer => "a program on this computer",
        _ => "a server at home",
    };
    Entry::new(
        Kind::Tool,
        format!("ran {name} through {place} ({})", server.how()),
    )
    .target(server_name.to_string())
    .allowed_by(AllowedBy::Setting(format!(
        "{name} turned on with mcp enable"
    )))
    .reach(server.place())
}

/// Calls the MCP tool turned on as `name`.
fn call_mcp(
    name: &str,
    request: &Request,
    settings: &Settings,
    backend: &dyn Backend,
) -> (u16, Value, Option<Entry>) {
    let found = settings.servers.iter().find_map(|(server_name, server)| {
        server
            .tools
            .get(name)
            .map(|enabled| (server_name, server, enabled))
    });
    let Some((server_name, server, enabled)) = found else {
        let (status, body) = refuse(404, "that tool is not turned on");
        return (status, body, None);
    };
    let arguments = match mcp::arguments(&enabled.args, &request.query) {
        Ok(arguments) => arguments,
        Err(e) => {
            let (status, body) = refuse(400, &e);
            return (status, body, None);
        }
    };
    let entry = call_entry(server_name, server, name);
    let (status, body) = match backend.mcp(server, &enabled.tool, arguments) {
        Ok(result) => (200, mcp::shape_result(server_name, server.reach(), &result)),
        Err(e) => refuse(502, &mcp::clean(&e, 400)),
    };
    (status, body, Some(entry))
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
    if let Some(name) = request.path.strip_prefix("/drive/") {
        let (status, body) = match turned_away(&request, token) {
            Some(refused) => refused,
            None => match drive::answer_live(paths, &paths.symbiont(), name, &request.query) {
                Some((body, entry)) => {
                    if let Some(entry) = entry {
                        activity::record(paths, entry);
                    }
                    (200, body)
                }
                None => refuse(404, "that tool is not turned on"),
            },
        };
        reply(&mut stream, status, &body);
        return;
    }
    if let Some(name) = request.path.strip_prefix("/skill/") {
        let (status, body) = match turned_away(&request, token) {
            Some(refused) => refused,
            None => match skills::answer_bridge(paths, name, &request.query) {
                Some((body, entry)) => {
                    if let Some(entry) = entry {
                        activity::record(paths, entry);
                    }
                    (200, body)
                }
                None => refuse(404, "that tool is not turned on"),
            },
        };
        reply(&mut stream, status, &body);
        return;
    }
    // Read the settings for every request, so turning something off takes
    // effect at once.
    let (status, body) = match Settings::load(paths) {
        Ok(settings) => {
            let (status, body, entry) = answer_logged(
                &request,
                token,
                &settings,
                &Live {
                    folder: &paths.home,
                },
            );
            if let Some(entry) = entry {
                activity::record(paths, entry);
            }
            (status, body)
        }
        Err(e) => refuse(503, &format!("{e:#}")),
    };
    reply(&mut stream, status, &body);
}

/// Runs the bridge until it is stopped, or until the process `parent`
/// (the runtime it was started beside) is gone.
pub fn serve(paths: &Paths, project: &Path, parent: Option<u32>) -> Result<()> {
    if !project.join("symbiont.toml").exists() {
        let said = Readiness::here().no_project("the bridge serves the bot's Symbiont tools");
        bail!(
            "{}. The morning brief calls its tools itself and does not need the bridge.",
            said.trim_end_matches('.')
        );
    }
    let settings = Settings::load(paths)?;
    let token = symbiont_env::lookup_in(project, TOKEN_ENV, TOKEN_ENV).with_context(|| {
        format!(
            "the bridge has no token yet; turn something on first \
             (`alwaysbot mcp enable`), which puts \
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
    drive::clear_leftovers(paths);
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
    let drive_on = Config::load(&paths.config()).is_ok_and(|config| config.drive.on);
    let skills_on = !alwaysbot_core::skills::names(&paths.home).is_empty();
    if !settings.anything_on() && !drive_on && !skills_on && !crate::home::wanted(paths) {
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
        "  started AlwaysBot's bridge on 127.0.0.1:{} for tools that run on this computer",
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
        called: RefCell<Vec<(String, Value)>>,
    }

    impl Backend for Stand {
        fn mcp(&self, _: &mcp::Server, tool: &str, arguments: Value) -> Result<Value, String> {
            self.called.borrow_mut().push((tool.to_string(), arguments));
            Ok(json!({"content": [{"type": "text", "text": "ok"}]}))
        }

        fn home(&self, tool: &str, _: &[(String, String)]) -> Result<(Value, Entry), String> {
            self.called
                .borrow_mut()
                .push((tool.to_string(), Value::Null));
            Err("that needs the user's yes".into())
        }
    }

    #[test]
    fn home_tools_need_the_token_and_say_why_not() {
        let backend = Stand::default();
        let settings = Settings::default();
        let mut request = parse_head(
            "GET /home/home_do?device=door&action=unlock HTTP/1.1\r\nauthorization: Bearer nope\r\n",
        )
        .unwrap();
        assert_eq!(answer(&request, "secret", &settings, &backend).0, 401);
        assert!(backend.called.borrow().is_empty());
        request.authorization = Some("Bearer secret".into());
        let (status, body) = answer(&request, "secret", &settings, &backend);
        assert_eq!(status, 200);
        assert_eq!(body["error"], "that needs the user's yes");
        assert_eq!(backend.called.borrow()[0].0, "home_do");
    }

    /// Status and body only.
    fn answer(
        request: &Request,
        token: &str,
        settings: &Settings,
        backend: &dyn Backend,
    ) -> (u16, Value) {
        let (status, body, _) = answer_logged(request, token, settings, backend);
        (status, body)
    }

    fn get(path: &str, token: &str) -> Request {
        parse_head(&format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:8098\r\nAuthorization: Bearer {token}"
        ))
        .unwrap()
    }

    fn settings() -> Settings {
        let mut settings = Settings::default();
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
                vouched: false,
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
    fn calls_that_run_a_program_are_logged() {
        let stand = Stand::default();
        let s = settings();
        let (status, _, entry) =
            answer_logged(&get("/mcp/mcp_mail_search?q=rent", "k"), "k", &s, &stand);
        assert_eq!(status, 200);
        let entry = entry.expect("a call that ran is logged");
        assert_eq!(entry.kind, Kind::Tool);
        assert!(entry.what.contains("mcp_mail_search"));
        assert!(entry.what.contains("through a program on this computer"));
        assert!(!entry.what.contains("rent"), "what was asked stays out");
        assert_eq!(entry.target.as_deref(), Some("mail"));
        for refused in [
            answer_logged(&get("/mcp/mcp_mail_search?q=rent", "x"), "k", &s, &stand),
            answer_logged(&get("/mcp/mcp_mail_other", "k"), "k", &s, &stand),
            answer_logged(&get("/mcp/mcp_mail_search?x=1", "k"), "k", &s, &stand),
        ] {
            assert!(refused.2.is_none(), "nothing ran, nothing logged");
        }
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
