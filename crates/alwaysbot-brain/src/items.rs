//! Reads what the items on the canvas show
//! (`alwaysbot_core::canvas::item`), and has the brain design one from the
//! user's words. Once an item is there, no model is involved in keeping it
//! fresh.
//!
//! What is sent: to Kraken the codes of the coins, to Frankfurter those of
//! the currencies, to a web address only the request for it, and to a tool
//! or a skill its fixed arguments. How much of a coin the user holds is
//! worked out here. The brain gets the user's words, what the sources are
//! for, a skill's own instructions and the names of the fields, never what
//! is in them.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use alwaysbot_core::approval::Standing;
use alwaysbot_core::canvas::feeds::Trouble;
use alwaysbot_core::canvas::item::maker::{self, Answer, Sources};
use alwaysbot_core::canvas::item::{data, draw, own, Check, Coin, Item, Looks, Source};
use alwaysbot_core::canvas::panel::news::{self, Headline};
use alwaysbot_core::paths::{expand_home, Paths};
use alwaysbot_core::{links, skills};
use serde_json::{json, Value};

use crate::watch::{Bridge, Caller};
use crate::{brief, mcp, Brain, BrainRequest};

const KRAKEN: &str = "https://api.kraken.com/0/public/";
const FRANKFURTER: &str = "https://api.frankfurter.dev/v2/";
const SECONDS: u64 = 20;
const SKILL_SECONDS: u64 = 60;
/// The most a source may answer.
const MAX_ANSWER: u64 = 4 * 1024 * 1024;
/// How long prices by the hour and by the day are kept: only the newest
/// price changes with every look.
const HOURLY_KEPT: Duration = Duration::from_secs(15 * 60);
const DAILY_KEPT: Duration = Duration::from_secs(6 * 3600);
/// Said when no answer of the brain made an item.
const CANNOT: &str = "I couldn't make a card for that. A card can show what a skill, a connected \
    tool, a file, a web address, prices or exchange rates bring; it can't control other apps";
/// How often the brain may correct an answer.
const TRIES: usize = 4;

/// Reads `source` once. It blocks, so it runs on a thread of its own.
pub fn fetch(paths: &Paths, source: &Source) -> Result<Value, Trouble> {
    let run = |work: &mut dyn FnMut(&tokio::runtime::Runtime) -> Result<Value, Trouble>| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        work(&runtime)
    };
    if let Source::Tool { .. } = source {
        // An item from a file can name any tool.
        may_use(paths, source)?;
    }
    match source {
        Source::Skill { skill, command } => Ok(ask_skill(skill, command)?),
        Source::Tool { tool, arguments } => {
            Ok(ask_tool(paths, &Bridge::new(&paths.home), tool, arguments)?)
        }
        Source::File { path } => Ok(file(&expand_home(path))?),
        Source::Web { url } => run(&mut |r| r.block_on(web(url))),
        Source::Prices { coins, currency } => {
            run(&mut |r| r.block_on(prices(KRAKEN, coins, currency)))
        }
        Source::Rates { base, quotes } => {
            run(&mut |r| r.block_on(rates(FRANKFURTER, base, quotes)))
        }
        Source::Sample { rows } => Ok(Value::Array(rows.clone())),
        Source::Mine { list } => Ok(own::read(&paths.home, list)?),
        Source::Calendar {} => {
            let config =
                alwaysbot_core::Config::load(&paths.config()).map_err(|e| e.to_string())?;
            let sources = brief::Live::new(&paths.home);
            let now = chrono::Local::now();
            run(&mut |r| {
                let read = crate::watch::calendar_records(&config, &sources, now);
                r.block_on(read).map_err(Trouble::from)
            })
        }
        Source::Checks { checks } => run(&mut |r| Ok(r.block_on(looked_after(checks)))),
        Source::Nothing {} => Ok(json!([])),
    }
}

fn ask_tool(
    paths: &Paths,
    caller: &dyn Caller,
    tool: &str,
    arguments: &str,
) -> Result<Value, String> {
    if Standing::load(&paths.standing_answers()).get(tool) == Some(false) {
        return Err(format!("you said never to use `{tool}`"));
    }
    let answer = caller.call(tool, arguments)?;
    let (text, json) = alwaysbot_core::brief::tool_answer(&answer)?;
    Ok(json.unwrap_or_else(|| data::read(&text)))
}

/// Runs a skill's command in its sandbox, which the command line program
/// has.
fn ask_skill(skill: &str, command: &str) -> Result<Value, String> {
    let out = skill_command("look", skill, command)?;
    Ok(data::read(&String::from_utf8_lossy(&out)))
}

/// `how` is `look`, or `press` once the user said yes to this very command.
pub(crate) fn skill_command(how: &str, skill: &str, command: &str) -> Result<Vec<u8>, String> {
    let program = alwaysbot_core::program::command_line()
        .ok_or("the `alwaysbot` command line program, which runs skills, was not found")?;
    let mut child = std::process::Command::new(program)
        .args(["skills", how, skill, command])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("the skill could not be started: {e}"))?;
    let read = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(pipe) = pipe {
                let _ = pipe.take(MAX_ANSWER + 1).read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let out = read(child.stdout.take().map(|p| Box::new(p) as _));
    let err = read(child.stderr.take().map(|p| Box::new(p) as _));
    let until = Instant::now() + Duration::from_secs(SKILL_SECONDS);
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status,
            None if Instant::now() > until => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("the skill {skill} took too long"));
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    let out = out.join().unwrap_or_default();
    if !status.success() {
        let said = String::from_utf8_lossy(&err.join().unwrap_or_default()).into_owned();
        let last = said.lines().rfind(|line| !line.trim().is_empty());
        let last = last.unwrap_or("it did not say why");
        let why = ["error: ", "Error: "]
            .iter()
            .fold(last, |said, start| said.trim_start_matches(start));
        return Err(mcp::clean(why, 200));
    }
    if out.len() as u64 > MAX_ANSWER {
        return Err(format!(
            "the skill {skill} answered too much; ask it for less"
        ));
    }
    Ok(out)
}

fn file(path: &Path) -> Result<Value, String> {
    let unread = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::NotFound => format!("there is no file {}", path.display()),
        _ => format!("{} could not be read: {e}", path.display()),
    };
    // Opening a pipe would wait for someone to write to it.
    let about = std::fs::metadata(path).map_err(unread)?;
    if !about.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    if about.len() > MAX_ANSWER {
        return Err(format!("{} is too long for an item", path.display()));
    }
    let bytes = std::fs::read(path).map_err(unread)?;
    Ok(data::read(&alwaysbot_core::canvas::text_of(&bytes)))
}

// --- Checks ------------------------------------------------------------------------

/// How long one check may take, and from when on a site is slow.
const CHECK_SECONDS: u64 = 10;
const SLOW: Duration = Duration::from_secs(3);

/// Whether each is there. Only that is asked: a site gets a request for its
/// head, a port a connection that is closed again.
async fn looked_after(checks: &[Check]) -> Value {
    let mut all = Vec::new();
    for check in checks {
        let check = check.clone();
        all.push(tokio::spawn(async move {
            let (state, detail) = match check.looks() {
                Some(Looks::Site) => site(&check.what).await,
                Some(Looks::Port) => port(&check.what).await,
                Some(Looks::Ping) => ping(&check.what["ping:".len()..]).await,
                Some(Looks::File) => changed(&expand_home(&check.what), check.hours),
                None => ("unknown", "not something I can check".to_string()),
            };
            json!({"name": check.called(), "state": state, "detail": detail, "what": check.what})
        }));
    }
    let mut records = Vec::new();
    for one in all {
        records.extend(one.await.ok());
    }
    Value::Array(records)
}

async fn site(url: &str) -> (&'static str, String) {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(CHECK_SECONDS))
        .user_agent(concat!("AlwaysBot/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .build();
    let Ok(client) = client else {
        return ("unknown", "it could not be asked".to_string());
    };
    let began = Instant::now();
    match client.head(url).send().await {
        Ok(answer) => {
            let took = began.elapsed();
            let status = answer.status();
            // A site that turns this kind of question or a stranger down is
            // there all the same.
            let refused = matches!(status.as_u16(), 405 | 501);
            if status.is_server_error() && !refused || matches!(status.as_u16(), 404 | 410) {
                return ("down", format!("answered {}", status.as_u16()));
            }
            let state = if took > SLOW { "slow" } else { "up" };
            (state, format!("{} ms", took.as_millis()))
        }
        Err(e) => ("down", brief::weather_why(&e)),
    }
}

/// Whether a device answers, by the system's own `ping`. One that is told
/// not to answer those still opens or refuses a port.
async fn ping(host: &str) -> (&'static str, String) {
    let program = alwaysbot_core::program::find("ping").or_else(|| {
        let usual = ["/bin/ping", "/sbin/ping", "/usr/bin/ping"].map(PathBuf::from);
        usual.into_iter().find(|path| path.is_file())
    });
    if let Some(program) = program {
        // Two tries: the first can get lost while a device wakes up.
        let options: &[&str] = if cfg!(windows) {
            &["-n", "2", "-w", "2000"]
        } else if cfg!(target_os = "macos") {
            &["-c", "2", "-W", "2000"]
        } else {
            &["-c", "2", "-W", "2"]
        };
        let mut command = tokio::process::Command::new(program);
        command
            .args(options)
            .arg(host)
            .env("LC_ALL", "C")
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // no console window
        let limit = Duration::from_secs(CHECK_SECONDS);
        if let Ok(Ok(output)) = tokio::time::timeout(limit, command.output()).await {
            let said = String::from_utf8_lossy(&output.stdout);
            let lower = said.to_lowercase();
            // The network itself says that nothing is there.
            if !lower.contains("ttl=") && lower.contains("unreachable") {
                return ("down", "it cannot be reached".to_string());
            }
            // Windows calls "destination unreachable" a success; only a real
            // answer has a time to live.
            if output.status.success() && lower.contains("ttl=") {
                return (
                    "up",
                    round_trip(&said).unwrap_or_else(|| "it answers".to_string()),
                );
            }
        }
    }
    let mut tries = tokio::task::JoinSet::new();
    for port in [443, 80, 22, 53] {
        let host = host.to_string();
        tries.spawn(async move {
            let connect = tokio::net::TcpStream::connect((host.as_str(), port));
            let done = tokio::time::timeout(Duration::from_secs(3), connect).await;
            match done {
                Ok(Ok(_)) => true,
                Ok(Err(e)) => e.kind() == std::io::ErrorKind::ConnectionRefused,
                Err(_) => false,
            }
        });
    }
    while let Some(found) = tries.join_next().await {
        if found.unwrap_or(false) {
            return ("up", "it is there, but does not answer a ping".to_string());
        }
    }
    ("down", "it does not answer".to_string())
}

/// "0.42 ms" of what `ping` printed.
fn round_trip(said: &str) -> Option<String> {
    let end = said.find("ms")?;
    let before = said[..end].trim_end();
    let at = before.rfind(['=', '<'])?;
    let number: f64 = before[at + 1..].trim().parse().ok()?;
    let sign = if before[at..].starts_with('<') {
        "<"
    } else {
        ""
    };
    Some(match number {
        n if n >= 10.0 => format!("{sign}{n:.0} ms"),
        n => format!("{sign}{n} ms"),
    })
}

async fn port(what: &str) -> (&'static str, String) {
    let began = Instant::now();
    let connect = tokio::net::TcpStream::connect(what);
    match tokio::time::timeout(Duration::from_secs(CHECK_SECONDS), connect).await {
        Ok(Ok(_)) => ("up", format!("{} ms", began.elapsed().as_millis())),
        Ok(Err(e)) => (
            "down",
            match e.kind() {
                std::io::ErrorKind::ConnectionRefused => "refused the connection".to_string(),
                _ => "could not be reached".to_string(),
            },
        ),
        Err(_) => ("down", "did not answer".to_string()),
    }
}

/// How long ago a file changed; for a folder, the newest thing in it.
fn changed(path: &Path, hours: usize) -> (&'static str, String) {
    let Ok(about) = std::fs::metadata(path) else {
        return ("missing", "it is not there".to_string());
    };
    let mut newest = about.modified().ok();
    if about.is_dir() {
        let entries = std::fs::read_dir(path).into_iter().flatten().flatten();
        let inside = entries.filter_map(|entry| entry.metadata().ok()?.modified().ok());
        newest = inside.max().or(newest);
    }
    let Some(age) = newest.map(|at| at.elapsed().unwrap_or_default()) else {
        return ("ok", "it is there".to_string());
    };
    let minutes = age.as_secs() / 60;
    let ago = match minutes {
        0 => "changed just now".to_string(),
        1..=119 => format!("changed {minutes} min ago"),
        120..=2879 => format!("changed {} hours ago", minutes / 60),
        _ => format!("changed {} days ago", minutes / 1440),
    };
    match hours > 0 && minutes > hours as u64 * 60 {
        true => ("old", ago),
        false => ("ok", ago),
    }
}

async fn body(host: &str, mut response: reqwest::Response) -> Result<Vec<u8>, Trouble> {
    let status = response.status();
    if status.as_u16() == 429 {
        return Err(Trouble {
            why: format!("{host} asks to wait a little before asking again"),
            wait: Some(300),
        });
    }
    if status.is_redirection() {
        return Err(format!("{host} says that this has moved elsewhere").into());
    }
    if !status.is_success() {
        return Err(format!("{host} answered {status}").into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| format!("{host} stopped sending"))?
    {
        bytes.extend_from_slice(&chunk);
        if bytes.len() as u64 > MAX_ANSWER {
            return Err(format!("{host} answered too much").into());
        }
    }
    Ok(bytes)
}

/// Reads a public address the user agreed to. It goes nowhere else: no
/// redirect is followed, and no address inside the user's network is
/// reached.
async fn web(url: &str) -> Result<Value, Trouble> {
    let url = url::Url::parse(url).map_err(|e| e.to_string())?;
    let accept = "application/json, text/csv;q=0.9, */*;q=0.1";
    let host = url.host_str().unwrap_or_default().to_string();
    let response = ask(url, accept, links::is_public).await?;
    let bytes = body(&host, response).await?;
    Ok(data::read(&alwaysbot_core::canvas::text_of(&bytes)))
}

/// Asks one address, which has to be one `allow` lets through. No redirect
/// is followed.
async fn ask(
    url: url::Url,
    accept: &str,
    allow: fn(IpAddr) -> bool,
) -> Result<reqwest::Response, String> {
    let host = url.host_str().unwrap_or_default().to_string();
    let mut builder = client();
    if let Some(url::Host::Domain(name)) = url.host() {
        let found = crate::pictures::addresses(&url, allow).await?;
        builder = builder.no_proxy().resolve_to_addrs(name, &found);
    } else {
        crate::pictures::addresses(&url, allow).await?;
    }
    builder
        .build()
        .map_err(|e| e.to_string())?
        .get(url)
        .header(reqwest::header::ACCEPT, accept)
        .send()
        .await
        .map_err(|e| format!("{host} could not be reached: {}", brief::weather_why(&e)))
}

/// Where a site keeps its headlines when its page does not say.
const FEED_PATHS: &[&str] = &["/feed", "/rss.xml", "/feed.xml", "/atom.xml", "/rss"];
/// How often a site may send its reader on.
const MOVES: usize = 4;

/// The headlines of a site the user named: of its feed, or of the feed its
/// page names. Like [`web`], but a site may send its reader on to another
/// public address, which is checked the same way.
pub(crate) async fn headlines(site: &str) -> Result<Vec<Headline>, Trouble> {
    let site = url::Url::parse(site).map_err(|e| e.to_string())?;
    read_headlines(site, |url| url.scheme() == "https", links::is_public).await
}

async fn read_headlines(
    site: url::Url,
    may: fn(&url::Url) -> bool,
    allow: fn(IpAddr) -> bool,
) -> Result<Vec<Headline>, Trouble> {
    let (home, text) = follow(site, may, allow).await?;
    if let Some(found) = news::read(&text, &home) {
        return Ok(found);
    }
    let named = news::feed_of(&text, &home).filter(may);
    let usual = FEED_PATHS.iter().filter_map(|path| home.join(path).ok());
    let tries: Vec<url::Url> = match named {
        Some(feed) => vec![feed],
        None => usual.collect(),
    };
    for feed in tries {
        if let Ok((at, text)) = follow(feed, may, allow).await {
            if let Some(found) = news::read(&text, &at) {
                return Ok(found);
            }
        }
    }
    Err(
        "it has no headlines I can read; try the address of its RSS feed"
            .to_string()
            .into(),
    )
}

async fn follow(
    mut url: url::Url,
    may: fn(&url::Url) -> bool,
    allow: fn(IpAddr) -> bool,
) -> Result<(url::Url, String), Trouble> {
    for _ in 0..=MOVES {
        if !may(&url) {
            return Err("only https:// sites are read".to_string().into());
        }
        let accept = "application/rss+xml, application/atom+xml, application/xml;q=0.9, \
                      text/html;q=0.8, */*;q=0.1";
        let host = url.host_str().unwrap_or_default().to_string();
        let response = ask(url.clone(), accept, allow).await?;
        let next = response
            .headers()
            .get(reqwest::header::LOCATION)
            .filter(|_| response.status().is_redirection())
            .and_then(|to| url.join(to.to_str().ok()?).ok());
        match next {
            Some(next) => url = next,
            None => {
                let bytes = body(&host, response).await?;
                return Ok((url, alwaysbot_core::canvas::text_of(&bytes)));
            }
        }
    }
    Err("it sends its readers on too often".to_string().into())
}

fn client() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(SECONDS))
        .user_agent(concat!("AlwaysBot/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
}

async fn get(host: &str, base: &str, path: &str, query: &[(&str, &str)]) -> Result<Value, Trouble> {
    let mut url = url::Url::parse(base)
        .and_then(|base| base.join(path))
        .map_err(|e| e.to_string())?;
    url.query_pairs_mut().extend_pairs(query);
    let response = client()
        .build()
        .map_err(|e| e.to_string())?
        .get(url)
        .send()
        .await
        .map_err(|e| format!("{host} could not be reached: {}", brief::weather_why(&e)))?;
    let bytes = body(host, response).await?;
    serde_json::from_slice(&bytes).map_err(|_| format!("{host}'s answer could not be read").into())
}

// --- Prices ------------------------------------------------------------------------

/// Times in seconds with the price then.
type Past = Vec<(i64, f64)>;

async fn kraken(base: &str, path: &str, query: &[(&str, &str)]) -> Result<Value, Trouble> {
    let mut answer = get("Kraken", base, path, query).await?;
    let error = answer["error"][0].as_str().unwrap_or_default();
    if error.contains("Rate limit") || error.contains("Too many") {
        return Err(Trouble {
            why: "Kraken asks to wait a little before asking again".to_string(),
            wait: Some(120),
        });
    }
    if error.contains("Unknown asset") {
        return Err(
            "Kraken has no price for one of these coins in this currency"
                .to_string()
                .into(),
        );
    }
    if !error.is_empty() {
        return Err(format!("Kraken answered: {}", mcp::clean(error, 100)).into());
    }
    Ok(answer["result"].take())
}

/// The prices of `pair` every `minutes`, kept for a while.
async fn past(base: &str, pair: &str, minutes: u32, keep: Duration) -> Result<Past, Trouble> {
    type Kept = Mutex<BTreeMap<(String, String, u32), (Instant, Past)>>;
    static KEPT: OnceLock<Kept> = OnceLock::new();
    let kept = KEPT.get_or_init(Kept::default);
    let key = (base.to_string(), pair.to_string(), minutes);
    let there = |key| {
        let kept = kept.lock().unwrap_or_else(|e| e.into_inner());
        kept.get(key)
            .filter(|(at, _)| at.elapsed() < keep)
            .map(|(_, past)| past.clone())
    };
    if let Some(past) = there(&key) {
        return Ok(past);
    }
    let interval = minutes.to_string();
    let query = [
        ("pair", pair),
        ("interval", interval.as_str()),
        ("assetVersion", "1"),
    ];
    let answer = kraken(base, "OHLC", &query).await?;
    let past: Past = answer[pair]
        .as_array()
        .into_iter()
        .flatten()
        // The time is when the price at place 4 was still to come.
        .filter_map(|c| {
            let at = c[0].as_i64()? + i64::from(minutes) * 60;
            Some((at, data::number(&c[4])?))
        })
        .collect();
    let mut all = kept.lock().unwrap_or_else(|e| e.into_inner());
    all.insert(key, (Instant::now(), past.clone()));
    Ok(past)
}

async fn prices(base: &str, coins: &[Coin], currency: &str) -> Result<Value, Trouble> {
    let pair = |coin: &Coin| format!("{}/{currency}", coin.code);
    let pairs: Vec<String> = coins.iter().map(pair).collect();
    let query = [("pair", &*pairs.join(",")), ("assetVersion", "1")];
    let now = kraken(base, "Ticker", &query).await?;
    // Each pair may be asked about once a second, so all by the hour first.
    let mut hours = Vec::new();
    for pair in &pairs {
        hours.push(past(base, pair, 60, HOURLY_KEPT).await?);
    }
    if pairs.len() < 3 {
        tokio::time::sleep(Duration::from_millis(1000 / pairs.len() as u64)).await;
    }
    let mut rows = Vec::new();
    for ((coin, pair), hours) in coins.iter().zip(&pairs).zip(hours) {
        let days = past(base, pair, 1440, DAILY_KEPT).await?;
        let price = data::number(&now[pair]["c"][0])
            .ok_or_else(|| format!("Kraken has no price for {}", coin.code))?;
        rows.push(row(
            coin,
            currency,
            price,
            &hours,
            &days,
            chrono::Utc::now().timestamp(),
        ));
    }
    Ok(Value::Array(rows))
}

/// What is known about one coin.
fn row(
    coin: &Coin,
    currency: &str,
    price: f64,
    hours: &[(i64, f64)],
    days: &[(i64, f64)],
    now: i64,
) -> Value {
    const DAY: i64 = 24 * 3600;
    let hours: Past = hours.iter().copied().filter(|(at, _)| *at < now).collect();
    let since = hours.first().map_or(now, |(at, _)| *at);
    // By the day for a year, by the hour for the last month.
    let mut history: Past = days
        .iter()
        .copied()
        .filter(|(at, _)| *at > now - 366 * DAY && *at < since)
        .collect();
    history.extend(&hours);
    history.push((now, price));
    let before = hours.iter().rev().find(|(at, _)| *at <= now - DAY);
    let change = before.map(|(_, then)| (price / then - 1.0) * 100.0);
    let mut week: Vec<f64> = hours
        .iter()
        .filter(|(at, _)| *at > now - 7 * DAY)
        .map(|(_, price)| *price)
        .collect();
    week.push(price);
    let mut row = json!({
        "code": coin.code,
        "name": data::coin_name(&coin.code).unwrap_or(&coin.code),
        "price": price,
        "currency": currency,
        "day_change": change,
        "week": week,
        "history": history,
    });
    if let Some(amount) = data::number_in(&coin.amount) {
        row["amount"] = json!(amount);
        row["holding"] = json!(format!("{} {}", draw::plain(amount), coin.code));
        row["worth"] = json!(amount * price);
    }
    row
}

// --- Exchange rates ----------------------------------------------------------------

async fn rates(base: &str, from: &str, quotes: &[String]) -> Result<Value, Trouble> {
    let start = chrono::Utc::now().date_naive() - chrono::Days::new(366);
    let quotes: Vec<&str> = quotes
        .iter()
        .map(String::as_str)
        .filter(|q| *q != from)
        .collect();
    if quotes.is_empty() {
        return Err("both currencies are the same".to_string().into());
    }
    let query = [
        ("from", &*start.to_string()),
        ("base", from),
        ("quotes", &*quotes.join(",")),
    ];
    let answer = get("Frankfurter", base, "rates", &query).await?;
    let all = answer
        .as_array()
        .ok_or_else(|| "Frankfurter's answer could not be read".to_string())?;
    let rows: Vec<Value> = quotes
        .iter()
        .filter_map(|quote| {
            let history: Vec<(&str, f64)> = all
                .iter()
                .filter(|rate| rate["quote"] == **quote)
                .filter_map(|rate| Some((rate["date"].as_str()?, rate["rate"].as_f64()?)))
                .collect();
            let (date, rate) = *history.last()?;
            let month = &history[history.len().saturating_sub(31)..];
            let first = month.first()?.1;
            Some(json!({
                "base": from,
                "currency": quote,
                "name": data::currency_name(quote).unwrap_or(quote),
                "rate": rate,
                "date": date,
                "month_change": (rate / first - 1.0) * 100.0,
                "month": month.iter().map(|(_, rate)| rate).collect::<Vec<_>>(),
                "history": history,
            }))
        })
        .collect();
    if rows.is_empty() {
        return Err("Frankfurter has no rates for these currencies"
            .to_string()
            .into());
    }
    Ok(Value::Array(rows))
}

// --- Designing ---------------------------------------------------------------------

/// What an item may be made from: the user's skills, where they can run,
/// and turned-on tools that only read.
pub fn sources(paths: &Paths, caller: &dyn Caller) -> Sources {
    let standing = Standing::load(&paths.standing_answers());
    let acts = caller
        .tools()
        .into_iter()
        .filter(|tool| tool.risky && standing.get(&tool.name) != Some(false))
        .map(|tool| (tool.name, format!("{} of {}.", tool.tool, tool.server)))
        .take(40)
        .collect();
    let tools = caller
        .tools()
        .into_iter()
        .filter(|tool| !tool.risky && standing.get(&tool.name) != Some(false))
        .map(|tool| {
            let needs = if tool.needs {
                " It needs arguments."
            } else {
                ""
            };
            (
                tool.name,
                format!("{} of {}.{needs}", tool.tool, tool.server),
            )
        })
        .take(40)
        .collect();
    let skills = match cfg!(target_os = "linux") {
        true => skills::all(&paths.home),
        false => Vec::new(),
    };
    Sources {
        tools,
        acts,
        skills: skills
            .iter()
            .map(|skill| {
                (
                    skill.name().to_string(),
                    skill.front.description.clone(),
                    None,
                )
            })
            .collect(),
    }
}

/// What the brain is asked for.
#[derive(Debug, Clone)]
pub enum Job {
    /// A new item for these words.
    New(String),
    /// This one changed as the words say; the names of its fields.
    Change(Box<Item>, String, Vec<String>),
    /// This one fitted to the fields its data turned out to have; the names
    /// that fit none come first.
    Refit(Box<Item>, Vec<String>, Vec<String>),
}

/// Has `brain` do `job`. An answer that cannot be used is sent back with
/// what is wrong with it a few times.
pub async fn design(brain: &dyn Brain, paths: &Paths, job: &Job) -> Result<Item, String> {
    let mut sources = sources(paths, &Bridge::new(&paths.home));
    let ask = match job {
        Job::New(wish) => {
            // The one skill the words are about is opened right away.
            let near: Vec<usize> = (0..sources.skills.len())
                .filter(|n| is_about(wish, &sources.skills[*n].1))
                .collect();
            if let [one] = near[..] {
                open(paths, &mut sources, one);
            }
            maker::wish(wish)
        }
        Job::Change(item, words, fields) => maker::change(item, words, fields),
        Job::Refit(item, unknown, fields) => maker::refit(item, unknown, fields),
    };
    if let Job::Change(item, ..) | Job::Refit(item, ..) = job {
        if let Source::Skill { skill, .. } = &item.source {
            let at = sources.skills.iter().position(|(name, ..)| name == skill);
            if let Some(at) = at {
                open(paths, &mut sources, at);
            }
        }
    }
    let mut user = ask.clone();
    let mut trouble = "it did not design one".to_string();
    for _ in 0..TRIES {
        let request = BrainRequest {
            system: maker::system(&sources),
            user: user.clone(),
            // The words and the skills are the user's own: they go to the
            // brain in use, never to a stand-in in the cloud.
            question_only: None,
            self_report: false,
            ..Default::default()
        };
        let (sink, _chunks) = tokio::sync::mpsc::unbounded_channel();
        let said = brain
            .reply(&request, &sink)
            .await
            .map_err(|e| e.to_string())?;
        match maker::read(&said) {
            Ok(Answer::Item(item)) => match usable(paths, &item) {
                Ok(()) => return Ok(*item),
                Err(why) => trouble = why,
            },
            Ok(Answer::None(why)) => return Err(why),
            Ok(Answer::Read(name)) => {
                let at = sources
                    .skills
                    .iter()
                    .position(|(n, _, text)| *n == name && text.is_none());
                match at {
                    Some(at) => {
                        open(paths, &mut sources, at);
                        user.clone_from(&ask);
                        continue;
                    }
                    None => trouble = format!("there is no skill {name} left to read"),
                }
            }
            Err(why) => trouble = why,
        }
        user = maker::again(&ask, &trouble);
    }
    // The reason is about the brain's answer, which the user never saw.
    eprintln!("No item for this wish: {trouble}");
    Err(CANNOT.to_string())
}

fn open(paths: &Paths, sources: &mut Sources, at: usize) {
    let (name, _, text) = &mut sources.skills[at];
    let read = skills::load(&paths.home, name)
        .and_then(|skill| skills::file(&skill, ""))
        .and_then(|path| std::fs::read_to_string(path).map_err(|e| e.to_string()));
    *text = Some(read.unwrap_or_default());
}

/// Whether the wish shares a telling word with what a skill is for.
fn is_about(wish: &str, about: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        text.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() > 3)
            .map(|w| w.trim_end_matches('s').to_string())
            .collect()
    };
    const COMMON: [&str; 14] = [
        "card", "make", "with", "that", "show", "what", "from", "their", "have", "they", "item",
        "widget", "when", "price",
    ];
    let about = words(about);
    words(wish)
        .iter()
        .any(|w| !COMMON.contains(&w.as_str()) && about.contains(w))
}

/// Whether everything an item reads and every button of it can be used.
fn usable(paths: &Paths, item: &Item) -> Result<(), String> {
    for source in item.sources() {
        may_use(paths, source)?;
    }
    for run in item.pieces.iter().filter_map(|piece| piece.run.as_ref()) {
        crate::press::question(paths, run)?;
    }
    Ok(())
}

/// Whether the source is there and only reads.
pub fn may_use(paths: &Paths, source: &Source) -> Result<(), String> {
    match source {
        Source::Skill { skill, command } => {
            let skill = skills::load(&paths.home, skill)?;
            let files = skill.files();
            let command = skills::Command::read(&files, command)?;
            if command.asks(&files, &skill.access) {
                return Err(format!(
                    "items only use commands of {} that look something up: {}",
                    skill.name(),
                    skill.access.without_asking.join(", ")
                ));
            }
            Ok(())
        }
        Source::Tool { tool, .. } => {
            let tools = Bridge::new(&paths.home).tools();
            match tools.iter().find(|t| t.name == *tool) {
                Some(tool) if !tool.risky => Ok(()),
                Some(_) => Err(format!("{tool} may change things, and items only read")),
                None => Err(format!("there is no tool {tool}")),
            }
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn checks_say_what_is_there() {
        let server = MockServer::start().await;
        Mock::given(path("/ok"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        Mock::given(path("/broken"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("backup.tar"), "x").unwrap();
        let folder = dir.path().display().to_string();
        let port = server.address().to_string();
        let check = |what: String, hours| Check {
            name: String::new(),
            what,
            hours,
        };
        let seen = looked_after(&[
            check(format!("{}/ok", server.uri()), 0),
            check(format!("{}/broken", server.uri()), 0),
            check(port, 0),
            check(folder.clone(), 24),
            check(format!("{folder}/none"), 0),
            check("127.0.0.1:1".to_string(), 0),
        ])
        .await;
        let states: Vec<&str> = seen
            .as_array()
            .unwrap()
            .iter()
            .map(|one| one["state"].as_str().unwrap())
            .collect();
        assert_eq!(
            states,
            ["up", "down", "up", "ok", "missing", "down"],
            "{seen}"
        );
    }

    #[tokio::test]
    async fn prices_come_with_their_past_and_what_is_held_stays_here() {
        let server = MockServer::start().await;
        let now = chrono::Utc::now().timestamp();
        let candle = |at: i64, price: &str| json!([at, "1", "1", "1", price, "1", "1", 1]);
        let hour = now - now % 3600;
        let ok = |result: Value| {
            ResponseTemplate::new(200).set_body_json(json!({"error": [], "result": result}))
        };
        Mock::given(path("/Ticker"))
            .and(query_param("pair", "BTC/USD"))
            .respond_with(ok(json!({"BTC/USD": {"c": ["110.0", "1"]}})))
            .mount(&server)
            .await;
        Mock::given(path("/OHLC"))
            .and(query_param("interval", "60"))
            .respond_with(ok(json!({"BTC/USD": [
                candle(hour - 30 * 3600, "100.0"), candle(hour - 7200, "105.0"), candle(hour, "109.0")
            ]})))
            .mount(&server)
            .await;
        Mock::given(path("/OHLC"))
            .and(query_param("interval", "1440"))
            .respond_with(ok(json!({"BTC/USD": [
                candle(now - 500 * 86400, "1.0"), candle(now - 90 * 86400, "50.0"), candle(now - 3600, "108.0")
            ]})))
            .mount(&server)
            .await;
        Mock::given(path("/Ticker"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"error": ["EQuery:Unknown asset pair"]})),
            )
            .with_priority(9)
            .mount(&server)
            .await;
        let base = format!("{}/", server.uri());
        let coin = |code: &str, amount: &str| Coin {
            code: code.into(),
            amount: amount.into(),
        };
        let rows = prices(&base, &[coin("BTC", "0.5")], "USD").await.unwrap();
        let row = &rows[0];
        assert_eq!(
            (&row["worth"], &row["holding"]),
            (&json!(55.0), &json!("0.5 BTC"))
        );
        assert!((row["day_change"].as_f64().unwrap() - 10.0).abs() < 1e-9);
        // Neither what is over a year old nor the hour still running.
        let history: Vec<f64> = row["history"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p[1].as_f64().unwrap())
            .collect();
        assert_eq!(history, [50.0, 100.0, 105.0, 110.0]);
        let asked = server.received_requests().await.unwrap();
        assert!(asked.iter().all(|r| !r.url.as_str().contains("0.5")));
        let unknown = prices(&base, &[coin("NOPE", "")], "USD").await.unwrap_err();
        assert!(unknown.why.contains("no price"), "{unknown:?}");
    }

    #[tokio::test]
    async fn rates_come_by_currency() {
        let server = MockServer::start().await;
        let rate = |date: &str, quote: &str, rate: f64| json!({"date": date, "base": "USD", "quote": quote, "rate": rate});
        Mock::given(path("/rates"))
            .and(query_param("quotes", "EUR,GBP"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                rate("2026-12-01", "EUR", 0.8),
                rate("2026-12-01", "GBP", 0.7),
                rate("2026-12-02", "EUR", 0.88),
                rate("2026-12-02", "GBP", 0.7)
            ])))
            .mount(&server)
            .await;
        let quotes = ["EUR", "USD", "GBP"].map(String::from);
        let rows = rates(&format!("{}/", server.uri()), "USD", &quotes)
            .await
            .unwrap();
        assert_eq!(rows.as_array().unwrap().len(), 2);
        assert_eq!(rows[0]["rate"], 0.88);
        assert!((rows[0]["month_change"].as_f64().unwrap() - 10.0).abs() < 1e-9);
        assert_eq!(rows[1]["name"], "British pound");
    }

    #[tokio::test]
    async fn headlines_are_found_through_a_sites_page() {
        let server = MockServer::start().await;
        let page = r#"<html><head><link type="application/rss+xml" href="/moved"></head></html>"#;
        let feed = "<rss><channel><item><title>Hi</title><link>/1</link></item></channel></rss>";
        let answers = [
            ("/", ResponseTemplate::new(200).set_body_string(page)),
            (
                "/moved",
                ResponseTemplate::new(302).insert_header("location", "/news.xml"),
            ),
            (
                "/news.xml",
                ResponseTemplate::new(200).set_body_string(feed),
            ),
            (
                "/none",
                ResponseTemplate::new(200).set_body_string("<p>Hello"),
            ),
            (
                "/loop",
                ResponseTemplate::new(302).insert_header("location", "/loop"),
            ),
        ];
        for (at, answer) in answers {
            Mock::given(path(at))
                .respond_with(answer)
                .mount(&server)
                .await;
        }
        let site = |at: &str| url::Url::parse(&server.uri()).unwrap().join(at).unwrap();
        let found = read_headlines(site("/"), |_| true, |_| true).await.unwrap();
        assert_eq!(found[0].title, "Hi");
        assert_eq!(found[0].page, site("/1").as_str());
        let why = |at| async move { read_headlines(site(at), |_| true, |_| true).await };
        assert!(why("/none").await.unwrap_err().why.contains("no headlines"));
        assert!(why("/loop").await.unwrap_err().why.contains("too often"));
        let inside = read_headlines(site("/moved"), |_| true, links::is_public).await;
        assert!(inside.unwrap_err().why.contains("public"));
        assert!(headlines(&server.uri()).await.is_err());
    }

    #[tokio::test]
    async fn an_address_inside_the_users_network_is_not_read() {
        for url in ["https://127.0.0.1/x", "https://192.168.1.1/x"] {
            assert!(web(url).await.is_err());
        }
    }

    #[test]
    fn files_are_read_and_say_what_is_wrong() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.csv");
        std::fs::write(&path, "a,b\n1,2\n").unwrap();
        assert_eq!(file(&path).unwrap(), json!([{"a": "1", "b": "2"}]));
        assert!(file(&dir.path().join("no.csv"))
            .unwrap_err()
            .contains("no file"));
        assert!(file(dir.path()).is_err());
    }
}

/// Skills run on Linux only.
#[cfg(all(test, target_os = "linux"))]
mod skill_tests {
    use super::*;
    use crate::BrainError;
    use tokio::sync::mpsc::UnboundedSender;

    struct Scripted(Mutex<Vec<BrainRequest>>, Vec<&'static str>);

    #[async_trait::async_trait]
    impl Brain for Scripted {
        fn name(&self) -> &str {
            "scripted"
        }

        async fn reply(
            &self,
            request: &BrainRequest,
            _: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            let mut seen = self.0.lock().unwrap();
            seen.push(request.clone());
            Ok(self.1[seen.len() - 1].to_string())
        }
    }

    fn with_skill() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("skills/records");
        std::fs::create_dir_all(folder.join("files/scripts")).unwrap();
        std::fs::write(
            folder.join("files/SKILL.md"),
            "---\nname: records\ndescription: Looks up the user's vinyl\n---\nRun scripts/a.py find\n",
        )
        .unwrap();
        std::fs::write(folder.join("files/scripts/a.py"), "print(1)\n").unwrap();
        std::fs::write(
            folder.join("skill.toml"),
            "without_asking = [\"scripts/a.py find\"]\n",
        )
        .unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        (dir, paths)
    }

    #[tokio::test]
    async fn a_brain_opens_the_skill_and_is_corrected() {
        let (_dir, paths) = with_skill();
        let brain = Scripted(
            Mutex::default(),
            vec![
                r#"{"read": "records"}"#,
                r#"{"name": "A", "source": {"from": "skill", "skill": "records", "command": "scripts/a.py remove 3"}}"#,
                r#"{"name": "A", "source": {"from": "skill", "skill": "records", "command": "scripts/a.py find blue"}}"#,
            ],
        );
        let job = Job::New("a wall of what I own".to_string());
        let item = design(&brain, &paths, &job).await.unwrap();
        assert!(matches!(item.source, Source::Skill { command, .. } if command.ends_with("blue")));
        let seen = brain.0.lock().unwrap();
        assert!(!seen[0].system.contains("Run scripts/a.py find"));
        assert!(seen[1].system.contains("Run scripts/a.py find"));
        assert!(
            seen[2].user.contains("only use commands"),
            "{}",
            seen[2].user
        );
        assert!(seen.iter().all(|request| request.question_only.is_none()));
        // Words it is about open it at once.
        assert!(is_about("my newest vinyls", "Looks up the user's vinyl"));
        assert!(!is_about("make a card with prices", "What a card costs"));
    }

    #[tokio::test]
    async fn a_device_that_answers_is_up_and_one_that_cannot_be_is_down() {
        assert_eq!(ping("127.0.0.1").await.0, "up");
        // Kept for documentation: no device has it.
        assert_eq!(ping("name.invalid").await.0, "down");
    }

    #[test]
    fn how_long_a_ping_took_is_read_on_every_system() {
        for (said, took) in [
            (
                "64 bytes from 192.0.2.1: icmp_seq=1 ttl=64 time=0.42 ms",
                "0.42 ms",
            ),
            ("Reply from 192.0.2.1: bytes=32 time=12ms TTL=64", "12 ms"),
            ("Antwort: Bytes=32 Zeit<1ms TTL=128", "<1 ms"),
        ] {
            assert_eq!(round_trip(said).as_deref(), Some(took), "{said}");
        }
        assert_eq!(round_trip("no answer"), None);
    }
}
