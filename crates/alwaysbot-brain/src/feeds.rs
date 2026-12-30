//! Fetches what the canvas's live sheets show
//! (`alwaysbot_core::canvas::feeds`): the weather from Open-Meteo, a
//! repository's open issues from GitHub, and the answer of a turned-on MCP
//! tool that only reads. No model is involved.
//!
//! Logs are read on this computer: the system's with `journalctl`, or the
//! end of a file.
//!
//! Other agents are read on this computer too: Claude Code's sessions from
//! `claude agents --json`, Symbiont's from its runtime API, and those of
//! Codex and Antigravity from what their hooks told. They are only
//! read, never answered or told anything.
//!
//! What is sent: the place to Open-Meteo, a city of the world clock it does
//! not know the time zone of too, the repository's name to GitHub,
//! and a tool's fixed arguments to that tool. GitHub also gets the user's
//! `GITHUB_TOKEN` when one is saved, which private repositories need; it
//! goes to api.github.com and nowhere else.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use alwaysbot_core::agent_hooks::{self, Tool};
use alwaysbot_core::agent_running;
use alwaysbot_core::approval::Standing;
use alwaysbot_core::canvas::feeds::{self, Feed, Fetched, Offer, Trouble};
use alwaysbot_core::canvas::panel::clock::Tz;
use alwaysbot_core::canvas::{agents, logs, panel, weather as sky};
use alwaysbot_core::config::{BrainKind, Config};
use alwaysbot_core::home::Home;
use alwaysbot_core::paths::{expand_home, Paths};
use alwaysbot_core::{hours, units};
use chrono::Local;
use serde_json::Value;

use crate::approvals::SymbiontGate;
use crate::brief::{forecast, zone_of, Live, OPEN_METEO_BUSY, PLACE_HINT};
use crate::mcp;
use crate::watch::{Bridge, Caller};

const GITHUB: &str = "https://api.github.com/";
const GITHUB_SECONDS: u64 = 20;
/// Far above what thirty issues take.
const MAX_ANSWER: usize = 8 * 1024 * 1024;
/// How much of a log file's end is read.
const LOG_END: u64 = 256 * 1024;
/// The variable `alwaysbot mcp key` keeps a GitHub token in.
const TOKEN: &str = "GITHUB_TOKEN";
/// Listing sessions takes a fraction of a second.
const CLAUDE_SECONDS: u64 = 10;

/// The turned-on tools that can be put on the canvas by name: they only
/// read, need no arguments, and the user never said "never" to them.
pub fn offers(paths: &Paths, caller: &dyn Caller) -> Vec<Offer> {
    let standing = Standing::load(&paths.standing_answers());
    caller
        .tools()
        .into_iter()
        .filter(|tool| !tool.risky && !tool.needs && standing.get(&tool.name) != Some(false))
        .map(|tool| Offer::new(&tool.name, &tool.server, &tool.tool))
        .collect()
}

/// Fetches `feed` once. It blocks for up to a minute, so it runs on a
/// thread of its own.
pub fn fetch(paths: &Paths, feed: &Feed) -> Result<Fetched, Trouble> {
    feed.check()?;
    match feed {
        Feed::Tool {
            tool,
            arguments,
            label,
        } => Ok(ask_tool(
            paths,
            &Bridge::new(&paths.home),
            tool,
            arguments,
            label,
        )?),
        Feed::Weather { place } => {
            let config = Config::load(&paths.config()).map_err(|e| e.to_string())?;
            wait_for(weather(&Live::new(&paths.home), &config, place))?.map_err(|why| Trouble {
                wait: why.contains(OPEN_METEO_BUSY).then_some(1800),
                why,
            })
        }
        Feed::Agents => {
            let config = Config::load(&paths.config()).map_err(|e| e.to_string())?;
            Ok(wait_for(other_agents(paths, &config))??)
        }
        Feed::Music { .. } => Err("only the desktop app sees the music player"
            .to_string()
            .into()),
        Feed::Log { path } => Ok(log(path, &feed.title())?),
        Feed::Issues { repo } => wait_for(issues(GITHUB, repo, mcp::find_key(TOKEN)))?,
        Feed::Builds { repo } => wait_for(builds(GITHUB, repo, mcp::find_key(TOKEN)))?,
        Feed::Timer => {
            let now = Local::now().timestamp();
            Ok(panel::timer::card(&paths.home, &paths.reminders(), now).fetched(None))
        }
        Feed::Clock { cities } => Ok(wait_for(clock(paths, cities))?),
        Feed::News { sites } => Ok(wait_for(news(sites))?),
        Feed::Home => {
            let home = Home::load(&paths.home)?;
            Ok(wait_for(house(paths, &home))??)
        }
        Feed::Controls | Feed::Clips => Err("only the desktop app sees these".to_string().into()),
    }
}

/// The newest events of the system's log, or of the file `path`.
fn log(path: &str, title: &str) -> Result<Fetched, String> {
    let now = Local::now();
    let raw = if path.is_empty() {
        logs::journal(&journal()?)
    } else {
        logs::lines(&end_of(&expand_home(path))?, now)
    };
    Ok(Fetched {
        title: None,
        items: feeds::log(title, raw, now),
    })
}

/// Whether there is an agent program to watch on this computer.
pub fn has_agents(paths: &Paths, config: &Config) -> bool {
    alwaysbot_core::program::found("claude")
        || runtime(paths, config).is_some()
        || Tool::ALL
            .into_iter()
            .any(|tool| agent_hooks::is_on(tool) || tool.is_here())
}

/// The user's Symbiont runtime, if they use one: it answers for the bot,
/// or its token is set.
fn runtime(paths: &Paths, config: &Config) -> Option<SymbiontGate> {
    let gate = SymbiontGate::new(&config.brain.symbiont).with_project(Some(paths.symbiont()));
    (config.brain.kind == BrainKind::Symbiont || gate.has_token()).then_some(gate)
}

async fn other_agents(paths: &Paths, config: &Config) -> Result<Fetched, String> {
    let claude = alwaysbot_core::program::found("claude");
    let gate = runtime(paths, config);
    let now = Local::now();
    let home = paths.home.clone();
    let tools = tokio::task::spawn_blocking(move || seen(&home, now.timestamp()))
        .await
        .unwrap_or_default();
    if !claude && gate.is_none() && tools.is_empty() {
        return Err(
            "I found no Claude Code, Codex, Antigravity or Symbiont on this computer".to_string(),
        );
    }
    let sessions = async {
        match claude {
            true => Some(claude_sessions("claude").await),
            false => None,
        }
    };
    let runtime = async {
        let gate = gate?;
        Some(async { tokio::try_join!(gate.read("agents"), gate.read("approvals")) }.await)
    };
    let (sessions, runtime) = tokio::join!(sessions, runtime);
    let runtime = runtime.map(|said| match said {
        Ok((agents, held)) => Ok(agents::Runtime { agents, held }),
        Err(why) if why.contains("did not answer") => Err("Symbiont is not running.".to_string()),
        Err(why) => Err(why),
    });
    Ok(agents::sheet(sessions, runtime, tools, now))
}

/// Codex and Antigravity, if they are here, with what is known of their
/// sessions.
fn seen(home: &Path, now: i64) -> Vec<agents::Seen> {
    Tool::ALL
        .into_iter()
        .filter_map(|tool| {
            let watched = agent_hooks::is_on(tool);
            let running = agent_running::running(tool);
            if !watched && running.is_empty() && !tool.is_here() {
                return None;
            }
            Some(agents::Seen {
                tool,
                watched,
                trusted: watched.then(|| agent_hooks::is_trusted(tool)).flatten(),
                heard: match watched {
                    true => agent_hooks::heard(home, tool, &running, now),
                    false => Vec::new(),
                },
                running,
                file: alwaysbot_core::paths::tilde(&tool.file()),
            })
        })
        .collect()
}

/// Claude Code's own list of its sessions, finished ones included.
async fn claude_sessions(program: &str) -> Result<Value, String> {
    let program = alwaysbot_core::program::find(program).unwrap_or_else(|| program.into());
    let output = tokio::process::Command::new(program)
        .args(["agents", "--json", "--all"])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(Duration::from_secs(CLAUDE_SECONDS), output)
        .await
        .map_err(|_| "Claude Code took too long to list its sessions")?
        .map_err(|e| format!("Claude Code could not be started: {e}"))?;
    serde_json::from_slice(&output.stdout)
        .ok()
        .filter(|_| output.status.success())
        .ok_or_else(|| {
            "Claude Code did not list its sessions; an older version cannot, so update it with \
             `claude update`"
                .to_string()
        })
}

/// Whether this computer keeps a log AlwaysBot can read by itself.
pub fn has_journal() -> bool {
    cfg!(target_os = "linux") && mcp::program_found("journalctl")
}

fn journal() -> Result<String, String> {
    if !has_journal() {
        return Err(
            "this computer keeps no log I can read by itself; name a log file, such as \
             “show ~/build.log”"
                .to_string(),
        );
    }
    let output = std::process::Command::new("journalctl")
        .args(["--no-pager", "--quiet", "--output=json", "--lines=400"])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("the system's log could not be read: {e}"))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "the system's log could not be read: {}",
            alwaysbot_core::card::plain(said.trim(), 160)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The last lines of the file `path`.
fn end_of(path: &Path) -> Result<String, String> {
    let unread = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::NotFound => format!("there is no file {}", path.display()),
        std::io::ErrorKind::PermissionDenied => {
            format!("you may not read {}", path.display())
        }
        _ => format!("{} could not be read: {e}", path.display()),
    };
    // Opening a pipe would wait for someone to write to it.
    if !std::fs::metadata(path).map_err(unread)?.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    let mut file = std::fs::File::open(path).map_err(unread)?;
    let size = file.metadata().map_err(unread)?.len();
    let mut skipped = size.saturating_sub(LOG_END);
    let mut bytes = Vec::new();
    if skipped > 0 {
        // Two bytes a character, as Windows' PowerShell writes a file: the
        // mark that says so is at its start.
        let mut mark = Vec::new();
        let start = (&mut file).take(2).read_to_end(&mut mark);
        start.map_err(unread)?;
        if matches!(mark[..], [0xff, 0xfe] | [0xfe, 0xff]) {
            skipped += skipped % 2;
            bytes = mark;
        }
    }
    file.seek(SeekFrom::Start(skipped)).map_err(unread)?;
    file.take(LOG_END).read_to_end(&mut bytes).map_err(unread)?;
    let text = alwaysbot_core::canvas::text_of(&bytes);
    // What is cut in half at the start is left out.
    let whole = match text.split_once('\n') {
        Some((_, rest)) if skipped > 0 => rest,
        _ => &text,
    };
    Ok(whole.to_string())
}

fn wait_for<T>(work: impl std::future::Future<Output = T>) -> Result<T, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    Ok(runtime.block_on(work))
}

fn ask_tool(
    paths: &Paths,
    caller: &dyn Caller,
    tool: &str,
    arguments: &str,
    label: &str,
) -> Result<Fetched, String> {
    if Standing::load(&paths.standing_answers()).get(tool) == Some(false) {
        return Err(format!("you said never to use `{tool}`"));
    }
    // Refuses a tool that is off or may change things, each time: it may
    // have been turned off since the sheet was made.
    feeds::tool(&caller.call(tool, arguments)?, label, Local::now())
}

async fn weather(live: &Live, config: &Config, place: &str) -> Result<Fetched, String> {
    let place = match place.trim() {
        "" => config.brief.place(&config.bot.location),
        named => named,
    };
    if place.is_empty() {
        return Err(PLACE_HINT.to_string());
    }
    let wanted = [
        ("current", sky::CURRENT),
        ("hourly", sky::HOURLY),
        ("daily", sky::DAILY),
        ("forecast_hours", &sky::HOURS.to_string()),
        ("forecast_days", &sky::DAYS.to_string()),
    ];
    let (answer, name) = forecast(live, place, &wanted).await?;
    let (units, hours) = (units::for_config(config), hours::for_config(config));
    sky::card(&answer, &name, units, hours)
}

/// The time in `cities`. One whose zone is not known here is looked up on
/// Open-Meteo's map once.
async fn clock(paths: &Paths, cities: &[String]) -> Fetched {
    static LOOKED_UP: Mutex<BTreeMap<String, Tz>> = Mutex::new(BTreeMap::new());
    let looked_up = || LOOKED_UP.lock().unwrap_or_else(|e| e.into_inner());
    let mut found = Vec::new();
    for city in cities {
        let known = panel::clock::zone(city).or_else(|| looked_up().get(city).copied());
        let zone = match known {
            Some(zone) => Ok(zone),
            None => zone_of(&Live::new(&paths.home), city).await,
        };
        if let Ok(zone) = zone {
            looked_up().insert(city.clone(), zone);
        }
        found.push((city.clone(), zone));
    }
    panel::clock::card(&found, Local::now()).fetched(None)
}

/// The headlines of `sites`, all asked at once.
async fn news(sites: &[String]) -> Fetched {
    let read = sites.iter().map(|site| async move {
        let headlines = crate::items::headlines(site).await;
        (site.clone(), headlines.map_err(|trouble| trouble.why))
    });
    panel::news::card(futures_util::future::join_all(read).await).fetched(None)
}

async fn house(paths: &Paths, home: &Home) -> Result<Fetched, String> {
    if !home.ready() {
        return Err(
            "Connect Home Assistant in Settings, under Home, and pick the devices to show"
                .to_string(),
        );
    }
    let client = crate::home::Client::saved(&paths.home, home).await?;
    let states = client.look(&home.devices).await?;
    Ok(panel::house::card(home, &states).fetched(None))
}

async fn issues(api: &str, repo: &str, token: Option<String>) -> Result<Fetched, Trouble> {
    let query = [
        ("q", format!("repo:{repo} is:issue is:open")),
        ("sort", "created".to_string()),
        ("order", "desc".to_string()),
        ("per_page", "30".to_string()),
    ];
    let answer = github(api, "search/issues", &query, repo, token).await?;
    Ok(feeds::issues(&answer, Local::now())?)
}

/// The newest builds and release of `repo`.
async fn builds(api: &str, repo: &str, token: Option<String>) -> Result<Fetched, Trouble> {
    let list = |count: &str| [("per_page", count.to_string())];
    let (runs, releases) = (list("50"), list("5"));
    let (runs_at, releases_at) = (
        format!("repos/{repo}/actions/runs"),
        format!("repos/{repo}/releases"),
    );
    let (runs, releases) = tokio::join!(
        github(api, &runs_at, &runs, repo, token.clone()),
        github(api, &releases_at, &releases, repo, token.clone()),
    );
    let card = panel::builds::card(&runs?, releases.ok().as_ref())?;
    Ok(card.fetched(None))
}

/// One answer of GitHub's API about `repo`.
async fn github(
    api: &str,
    path: &str,
    query: &[(&str, String)],
    repo: &str,
    token: Option<String>,
) -> Result<Value, Trouble> {
    let host = url::Url::parse(api).map_err(|e| e.to_string())?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(GITHUB_SECONDS))
        .user_agent(concat!("AlwaysBot/", env!("CARGO_PKG_VERSION")))
        // The token stays with the host it is for.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())?;
    let mut url = host.join(path).map_err(|e| e.to_string())?;
    url.query_pairs_mut().extend_pairs(query);
    let mut request = client
        .get(url)
        .header("Accept", "application/vnd.github+json");
    let has_token = token.is_some();
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let mut response = request.send().await.map_err(|e| {
        let why = crate::brief::weather_why(&e);
        format!("GitHub could not be reached: {why}")
    })?;
    let status = response.status().as_u16();
    if !response.status().is_success() {
        let header = |name: &str| -> Option<i64> {
            response.headers().get(name)?.to_str().ok()?.parse().ok()
        };
        let spent = header("x-ratelimit-remaining") == Some(0);
        let until = header("retry-after").or_else(|| {
            let reset = header("x-ratelimit-reset").filter(|_| spent)?;
            Some(reset - Local::now().timestamp())
        });
        return Err(match status {
            401 => format!("GitHub did not accept the saved {TOKEN}").into(),
            403 | 429 if spent || until.is_some() => Trouble {
                why: "GitHub asks to wait a little before asking again".to_string(),
                wait: Some(until.unwrap_or(60).clamp(30, 3600)),
            },
            404 | 422 if has_token => {
                format!("GitHub knows no repository {repo} that the saved {TOKEN} may read").into()
            }
            404 | 422 => format!(
                "GitHub knows no public repository {repo}. For a private one, save a token \
                 that may read it: alwaysbot mcp key {TOKEN}"
            )
            .into(),
            _ => format!("GitHub answered {}", response.status()).into(),
        });
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "GitHub stopped sending".to_string())?
    {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_ANSWER {
            return Err("GitHub's answer is too large".to_string().into());
        }
    }
    serde_json::from_slice(&bytes)
        .map_err(|_| "GitHub's answer could not be read".to_string().into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watch::Turned;
    use alwaysbot_core::canvas::surface::Slot;
    use serde_json::json;
    use wiremock::matchers::{header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    struct Tools;

    impl Caller for Tools {
        fn tools(&self) -> Vec<Turned> {
            let tool = |name: &str, risky, needs| Turned {
                name: format!("mcp_cve_{name}"),
                tool: name.to_string(),
                risky,
                server: "cve".into(),
                needs,
            };
            vec![
                tool("list_feed", false, false),
                tool("get_vulnerability", false, true),
                tool("list_other", false, false),
                tool("send_report", true, false),
            ]
        }
        fn call(&self, tool: &str, arguments: &str) -> Result<Value, String> {
            assert_eq!((tool, arguments), ("mcp_cve_list_feed", "{\"limit\":2}"));
            Ok(json!({"structuredContent": {"items": [{"id": "CVE-1", "severity": "high"}]}}))
        }
    }

    #[test]
    fn only_tools_that_read_and_were_not_refused_are_offered_and_asked() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        let mut standing = Standing::default();
        standing.set("mcp_cve_list_other", false);
        standing.save(&paths.standing_answers()).unwrap();
        let labels: Vec<String> = offers(&paths, &Tools)
            .into_iter()
            .map(|o| o.label)
            .collect();
        assert_eq!(labels, ["List feed from cve"]);

        let ask = |tool: &str| ask_tool(&paths, &Tools, tool, "{\"limit\":2}", "Holes");
        let fetched = ask("mcp_cve_list_feed").unwrap();
        assert!(matches!(&fetched.items[0].1, Slot::Table { rows, .. } if rows[0][0] == "CVE-1"));
        assert!(ask("mcp_cve_list_other").unwrap_err().contains("never"));
        // The real bridge has no such tool turned on.
        let feed = Feed::Tool {
            tool: "mcp_cve_list_feed".into(),
            arguments: String::new(),
            label: String::new(),
        };
        assert!(fetch(&paths, &feed)
            .unwrap_err()
            .why
            .contains("not turned on"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn sessions_come_from_claude_code_itself() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let program = |name: &str, script: &str| {
            let file = folder.path().join(name);
            std::fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
            file.display().to_string()
        };
        let new = program(
            "new",
            "[ \"$*\" = 'agents --json --all' ] && echo '[{\"status\":\"idle\"}]'",
        );
        assert_eq!(
            claude_sessions(&new).await.unwrap(),
            json!([{"status": "idle"}])
        );
        let old = program("old", "echo \"unknown option '--json'\" >&2; exit 1");
        assert!(claude_sessions(&old).await.unwrap_err().contains("update"));
    }

    #[test]
    fn a_long_log_in_windows_own_encoding_is_read() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a.log");
        let text: String = (0..20_000).map(|n| format!("line {n}\r\n")).collect();
        let bytes: Vec<u8> = format!("\u{feff}{text}")
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        std::fs::write(&file, bytes).unwrap();
        let end = end_of(&file).unwrap();
        assert!(end.starts_with("line ") && end.ends_with("line 19999\r\n"));
    }

    #[test]
    fn a_log_files_end_is_read_and_nothing_but_files() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("app.log");
        let line = |n: usize| format!("2026-12-23 08:00:00 ERROR line {n} {}\n", "x".repeat(90));
        let text: String = (0..5000).map(line).collect();
        std::fs::write(&file, &text).unwrap();
        let fetched = log(&file.display().to_string(), "app.log").unwrap();
        let Slot::Log { events } = &fetched.items[0].1 else {
            panic!("{fetched:?}")
        };
        assert!(events[0].text.starts_with("line 4999 "));
        let end = end_of(&file).unwrap();
        assert!(end.len() as u64 <= LOG_END && end.starts_with("2026-12-23"));
        let not_a_file = folder.path().display().to_string();
        assert!(log(&not_a_file, "x").unwrap_err().contains("not a file"));
        assert!(log("/nonexistent/a.log", "x")
            .unwrap_err()
            .contains("no file"));
    }

    #[tokio::test]
    async fn issues_come_from_github_with_the_token_when_there_is_one() {
        let server = MockServer::start().await;
        let found = json!({"total_count": 1, "items": [{"number": 7, "title": "A bug",
            "created_at": "2026-12-01T00:00:00Z", "user": {"login": "dana"}}]});
        Mock::given(method("GET"))
            .and(path("/search/issues"))
            .and(query_param("q", "repo:a/private is:issue is:open"))
            .and(header("authorization", "Bearer secret"))
            .respond_with(ResponseTemplate::new(200).set_body_json(found))
            .mount(&server)
            .await;
        Mock::given(query_param("q", "repo:a/busy is:issue is:open"))
            .respond_with(
                ResponseTemplate::new(403)
                    .insert_header("x-ratelimit-remaining", "0")
                    .insert_header("retry-after", "90"),
            )
            .mount(&server)
            .await;
        Mock::given(query_param("q", "repo:a/moved is:issue is:open"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", "https://elsewhere.test/"),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(422))
            .with_priority(9)
            .mount(&server)
            .await;
        let api = format!("{}/", server.uri());
        let fetched = issues(&api, "a/private", Some("secret".into()))
            .await
            .unwrap();
        assert!(matches!(&fetched.items[1].1, Slot::Table { rows, .. } if rows[0][2] == "A bug"));
        let private = issues(&api, "a/private", None).await.unwrap_err();
        assert!(private.why.contains("mcp key GITHUB_TOKEN"), "{private:?}");
        assert!(builds(&api, "a/private", None).await.is_err());
        let busy = issues(&api, "a/busy", None).await.unwrap_err();
        assert_eq!(busy.wait, Some(90));
        let moved = issues(&api, "a/moved", Some("secret".into())).await;
        assert!(moved.unwrap_err().why.contains("302"));
    }

    #[tokio::test]
    async fn the_weather_sheet_uses_the_place_asked_for_or_the_users_own() {
        let server = MockServer::start().await;
        for (name, latitude) in [("Oslo", 59.9), ("Lisbon, Portugal", 38.7)] {
            Mock::given(path("/search"))
                .and(query_param("name", name))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "results": [{"name": name.split(',').next(), "country": name.split(", ").nth(1), "country_code": "PT",
                                 "latitude": latitude, "longitude": 1.0}]
                })))
                .mount(&server)
                .await;
        }
        Mock::given(path("/forecast"))
            .and(query_param("forecast_days", "7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "current": {"temperature_2m": 3.0, "weather_code": 0}
            })))
            .mount(&server)
            .await;
        let live = Live {
            geocoding_url: format!("{}/search", server.uri()),
            forecast_url: format!("{}/forecast", server.uri()),
            ..Live::new(std::path::Path::new("/nonexistent"))
        };
        let mut config = Config::default();
        let none = weather(&live, &config, "").await.unwrap_err();
        assert!(none.contains("Where you are"), "{none}");
        config.bot.location = "Lisbon, Portugal".into();
        for (asked, title) in [
            ("Oslo", "Weather in Oslo"),
            ("", "Weather in Lisbon, Portugal"),
        ] {
            let fetched = weather(&live, &config, asked).await.unwrap();
            assert_eq!(fetched.title.as_deref(), Some(title));
        }
    }
}
