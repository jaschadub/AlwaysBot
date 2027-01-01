//! Reads the morning brief's sources: the calendar (.ics files on this
//! computer, a private link, or an MCP tool), unread mail (a Maildir on
//! this computer, notmuch, IMAP read only, or an MCP tool), the weather from
//! Open-Meteo, and the reminders from their file. Nothing read here goes
//! to a brain; the words are put together by
//! `alwaysbot_core::brief::compose`.
//!
//! A tool is called directly, on this computer, through the same MCP client
//! the bridge uses: once, with the fixed arguments from `[brief]`, with a
//! time limit, and only when it does not look like it sends, changes or
//! deletes anything. No tool set, a tool that is not turned on or a missing
//! place for the weather leaves that part out and says how to set it up.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::{imap, mcp};
use alwaysbot_core::brief::{
    self, BriefConfig, CalendarFrom, Called, Event, Found, Gathered, Got, Mail, MailFrom, Weather,
};
use alwaysbot_core::canvas::panel::clock::Tz;
use alwaysbot_core::config::Config;
use alwaysbot_core::paths::{expand_home, tilde, Paths};
use alwaysbot_core::reach::Reach;
use alwaysbot_core::reminders::Reminders;
use alwaysbot_core::town::{self, Town};
use alwaysbot_core::{ics, keys, maildir};
use async_trait::async_trait;
use chrono::{DateTime, Local, NaiveDate, TimeZone};
use serde_json::Value;

/// How long a calendar or mail tool may take to answer once its program
/// is running (starting it has its own limit, `mcp::START_TIMEOUT`).
pub const TOOL_SECONDS: u64 = 20;
/// How long Open-Meteo may take for one answer.
const WEATHER_SECONDS: u64 = 15;

pub const PLACE_HINT: &str = "no place is set for the weather. Fill in \"Where you are\" in \
     Settings, under Privacy.";

/// How long reading files, notmuch, a private link or IMAP may take.
pub const READ_SECONDS: u64 = 30;
/// Largest calendar a private link may return, in bytes.
const MAX_LINK_BYTES: usize = 32 * 1024 * 1024;

/// The hint for a part with no tool set.
pub fn no_tool_hint(part: &str) -> String {
    format!("no {part} tool is set; {}", brief::SETUP_HINT)
}

/// What came of calling a tool: how it was reached, once it was found,
/// and its result.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    /// Such as "started on this computer"; `None` when it was not called.
    pub how: Option<String>,
    pub got: Got<Value>,
}

impl ToolCall {
    pub fn not_called(got: Got<Value>) -> Self {
        Self { how: None, got }
    }
}

/// Where each part of the brief comes from, behind a trait so tests and
/// other systems can stand in.
#[async_trait]
pub trait Sources: Send + Sync {
    /// Calls the turned-on tool `tool` once, with the fixed `arguments`
    /// (one JSON object as text, or empty), for `part` ("calendar" or
    /// "mail").
    async fn call_tool(&self, part: &'static str, tool: &str, arguments: &str) -> ToolCall;
    /// Today's weather at `place`.
    async fn weather(&self, place: &str) -> Got<Weather>;
    /// A saved secret: a calendar's private link or the IMAP password.
    fn secret(&self, _var: &str) -> Option<String> {
        None
    }
    /// What a calendar's private link returns.
    async fn calendar_link(&self, _link: &url::Url) -> Result<String, String> {
        Err("private links are not read here".to_string())
    }
    /// Unread mail as notmuch counts it with `query`.
    async fn notmuch(&self, _query: &str) -> Result<Mail, String> {
        Err("notmuch is not asked here".to_string())
    }
    /// Unread mail on an IMAP server, read only.
    async fn imap(&self, _account: imap::Account) -> Result<Mail, String> {
        Err("IMAP is not used here".to_string())
    }
}

/// The real sources: the tools in `bridge.json` and Open-Meteo.
pub struct Live {
    /// AlwaysBot's folder, where `bridge.json` is.
    pub home: PathBuf,
    pub tool_timeout: Duration,
    pub geocoding_url: String,
    pub forecast_url: String,
    /// Official alerts, for the canvas's weather card.
    pub us_alerts_url: String,
    pub canada_alerts_url: String,
}

impl Live {
    /// The sources for AlwaysBot's folder `home`.
    pub fn new(home: &Path) -> Self {
        Self {
            home: home.to_path_buf(),
            tool_timeout: Duration::from_secs(TOOL_SECONDS),
            geocoding_url: "https://geocoding-api.open-meteo.com/v1/search".to_string(),
            forecast_url: "https://api.open-meteo.com/v1/forecast".to_string(),
            us_alerts_url: "https://api.weather.gov/".to_string(),
            canada_alerts_url: "https://api.weather.gc.ca/".to_string(),
        }
    }
}

/// The tool's arguments from the fixed ones in `[brief]`, checked against
/// what was recorded when the tool was turned on.
pub fn tool_arguments(args: &mcp::Args, fixed: &str) -> Result<Value, String> {
    let fixed = brief::fixed_arguments(fixed)?;
    let query: Vec<(String, String)> = match args {
        mcp::Args::Json => vec![("arguments".to_string(), Value::Object(fixed).to_string())],
        mcp::Args::Typed(specs) => fixed
            .iter()
            .map(|(key, value)| {
                let id = specs
                    .iter()
                    .find(|spec| &spec.name == key || &spec.id == key)
                    .map_or(key.clone(), |spec| spec.id.clone());
                let value = match value {
                    Value::String(text) => text.clone(),
                    Value::Number(n) => n.to_string(),
                    Value::Bool(b) => b.to_string(),
                    _ => return Err(format!("`{key}` must be text, a number, true or false")),
                };
                Ok((id, value))
            })
            .collect::<Result<_, String>>()?,
    };
    mcp::arguments(args, &query)
}

#[async_trait]
impl Sources for Live {
    async fn call_tool(&self, part: &'static str, tool: &str, arguments: &str) -> ToolCall {
        let servers = match std::fs::read_to_string(self.home.join("bridge.json")) {
            Ok(text) => match mcp::servers_in(&text) {
                Ok(servers) => servers,
                Err(e) => {
                    return ToolCall::not_called(Got::Failed(format!(
                        "bridge.json could not be read: {}",
                        mcp::clean(&format!("{e:#}"), 120)
                    )))
                }
            },
            Err(_) => Default::default(),
        };
        let found = servers
            .values()
            .find_map(|server| server.tools.get(tool).map(|enabled| (server, enabled)));
        let Some((server, enabled)) = found else {
            return ToolCall::not_called(Got::Missing(format!(
                "the {part} tool `{tool}` is not turned on. `alwaysbot mcp list` shows the \
                 tools that are; {}.",
                brief::TOOLS_GUIDE
            )));
        };
        if enabled.risky {
            return ToolCall::not_called(Got::Missing(format!(
                "the {part} tool `{tool}` looks like it may send, change or delete things, so \
                 the brief does not call it. Pick a tool that only reads; {}.",
                brief::TOOLS_GUIDE
            )));
        }
        let arguments = match tool_arguments(&enabled.args, arguments) {
            Ok(arguments) => arguments,
            Err(e) => {
                return ToolCall::not_called(Got::Failed(format!(
                    "the {part} tool's arguments do not fit it: {e}"
                )))
            }
        };
        let how = server.how();
        let (server, name, timeout) = (server.clone(), enabled.tool.clone(), self.tool_timeout);
        let call = tokio::task::spawn_blocking(move || {
            mcp::call_within(&server, &name, arguments, timeout)
        });
        // The call keeps its own limits; this one is for a program that
        // hangs while starting.
        let limit = timeout + mcp::START_TIMEOUT + Duration::from_secs(5);
        let got = match tokio::time::timeout(limit, call).await {
            Ok(Ok(Ok(result))) => Got::Read(result),
            Ok(Ok(Err(e))) => Got::Failed(mcp::clean(&format!("{e:#}"), 160)),
            Ok(Err(_)) => Got::Failed("the call stopped".to_string()),
            Err(_) => Got::Failed(format!("it took longer than {} s", limit.as_secs())),
        };
        ToolCall {
            how: Some(how.to_string()),
            got,
        }
    }

    async fn weather(&self, place: &str) -> Got<Weather> {
        if place.trim().is_empty() {
            return Got::Missing(PLACE_HINT.to_string());
        }
        match open_meteo(self, place).await {
            Ok(weather) => Got::Read(weather),
            Err(why) => Got::Failed(why),
        }
    }

    fn secret(&self, var: &str) -> Option<String> {
        keys::lookup_in(&self.home, var)
    }

    async fn calendar_link(&self, link: &url::Url) -> Result<String, String> {
        fetch_calendar(link).await
    }

    async fn notmuch(&self, query: &str) -> Result<Mail, String> {
        notmuch_unread(query).await
    }

    async fn imap(&self, account: imap::Account) -> Result<Mail, String> {
        let host = account.host.clone();
        let read = tokio::task::spawn_blocking(move || {
            imap::unread(
                &account,
                brief::TOP_MAIL,
                Duration::from_secs(READ_SECONDS / 2),
            )
        });
        match tokio::time::timeout(Duration::from_secs(READ_SECONDS + 5), read).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("reading the mail stopped".to_string()),
            Err(_) => Err(format!("{host} took longer than {READ_SECONDS} s")),
        }
    }
}

/// The real sources with a link or password typed in the settings but not
/// saved yet, for the Test button.
pub struct Trial {
    pub live: Live,
    pub link: Option<String>,
    pub password: Option<String>,
}

#[async_trait]
impl Sources for Trial {
    async fn call_tool(&self, part: &'static str, tool: &str, arguments: &str) -> ToolCall {
        self.live.call_tool(part, tool, arguments).await
    }
    async fn weather(&self, place: &str) -> Got<Weather> {
        self.live.weather(place).await
    }
    fn secret(&self, var: &str) -> Option<String> {
        let typed = match var {
            brief::CALENDAR_LINK_VAR => &self.link,
            brief::IMAP_PASSWORD_VAR => &self.password,
            _ => &None,
        };
        typed
            .as_ref()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .or_else(|| self.live.secret(var))
    }
    async fn calendar_link(&self, link: &url::Url) -> Result<String, String> {
        self.live.calendar_link(link).await
    }
    async fn notmuch(&self, query: &str) -> Result<Mail, String> {
        self.live.notmuch(query).await
    }
    async fn imap(&self, account: imap::Account) -> Result<Mail, String> {
        self.live.imap(account).await
    }
}

/// Reads calendar and mail as `settings` say, for the Test button: the
/// lines to show, and what was read from where (for the activity log).
pub async fn try_sources(
    settings: &BriefConfig,
    sources: &dyn Sources,
    now: DateTime<Local>,
) -> (Vec<String>, Vec<Called>) {
    let mut called = Vec::new();
    let mut called_mail = Vec::new();
    let (calendar, mail) = tokio::join!(
        read_calendar(settings, sources, now.date_naive(), &mut called),
        read_mail(settings, sources, &mut called_mail)
    );
    called.extend(called_mail);
    (brief::test_lines(&calendar, &mail), called)
}

/// Fetches a calendar's private link: https only (also after redirects),
/// with a time and size limit. The link itself never appears in errors.
pub async fn fetch_calendar(link: &url::Url) -> Result<String, String> {
    let host = link.host_str().unwrap_or("the server").to_string();
    let loopback_http = link.scheme() == "http";
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(READ_SECONDS))
        .user_agent(concat!("AlwaysBot/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 5 {
                attempt.stop()
            } else if attempt.url().scheme() == "https" || loopback_http {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .map_err(|e| e.to_string())?;
    let mut response = client
        .get(link.clone())
        .send()
        .await
        .map_err(|e| format!("{host} could not be reached{}", why_short(&e)))?;
    if !response.status().is_success() {
        return Err(format!(
            "{host} answered {} ({})",
            response.status(),
            brief::link_refused_hint(link)
        ));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("{host} stopped sending{}", why_short(&e)))?
    {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_LINK_BYTES {
            return Err(format!("the calendar from {host} is too large"));
        }
    }
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if !ics::looks_like_calendar(&text) {
        return Err(format!(
            "{host} did not send a calendar (use the secret or private address in iCal \
             format, usually ending in .ics)"
        ));
    }
    Ok(text)
}

/// A short reason from a request error, without its address.
fn why_short(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        format!(" in {READ_SECONDS} s")
    } else if error.is_connect() {
        " (no connection)".to_string()
    } else {
        String::new()
    }
}

/// Unread mail from notmuch: `notmuch count` and `notmuch search` with
/// fixed arguments, the query passed after `--` so it is never an option.
pub async fn notmuch_unread(query: &str) -> Result<Mail, String> {
    let run = |args: Vec<&str>| {
        let mut command = tokio::process::Command::new("notmuch");
        command
            .args(args)
            .arg("--")
            .arg(query)
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true);
        async move {
            let output = tokio::time::timeout(Duration::from_secs(READ_SECONDS), command.output())
                .await
                .map_err(|_| format!("notmuch took longer than {READ_SECONDS} s"))?
                .map_err(|e| match e.kind() {
                    std::io::ErrorKind::NotFound => "notmuch is not installed".to_string(),
                    _ => format!("notmuch could not be started: {e}"),
                })?;
            if !output.status.success() {
                let said = String::from_utf8_lossy(&output.stderr);
                return Err(format!(
                    "notmuch said: {}",
                    alwaysbot_core::card::plain(said.trim(), 160)
                ));
            }
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        }
    };
    let count = run(vec!["count"]).await?;
    let unread: usize = count
        .trim()
        .parse()
        .map_err(|_| "notmuch's count could not be read".to_string())?;
    let limit = format!("--limit={}", brief::TOP_MAIL);
    let found = run(vec![
        "search",
        "--format=json",
        "--output=summary",
        "--sort=newest-first",
        &limit,
    ])
    .await?;
    Ok(Mail {
        unread,
        more: false,
        top: notmuch_threads(&found),
    })
}

/// Sender and subject of each thread in `notmuch search --format=json`.
pub fn notmuch_threads(json: &str) -> Vec<(String, String)> {
    let Ok(Value::Array(threads)) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    threads
        .iter()
        .take(brief::TOP_MAIL)
        .map(|thread| {
            // "Dana Smith, Bob| Carol": matched authors first.
            let authors = thread["authors"].as_str().unwrap_or_default();
            let first = authors
                .split(['|', ','])
                .next()
                .unwrap_or_default()
                .trim()
                .to_string();
            let subject = thread["subject"].as_str().unwrap_or_default().to_string();
            (first, subject)
        })
        .collect()
}

/// Why a request to Open-Meteo failed, in a few plain words and never
/// with the address (which holds the user's coordinates). reqwest's own
/// text is only "error sending request for url (...)"; the real reason is
/// further down its chain of causes.
pub fn weather_why(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        return format!("it took longer than {WEATHER_SECONDS} s");
    }
    let said = causes(error).to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| said.contains(word));
    if has(&[
        "dns error",
        "failed to lookup address",
        "name or service not known",
        "temporary failure in name resolution",
        "no address associated",
    ]) {
        "its name could not be looked up, so this computer may be offline".to_string()
    } else if has(&[
        "network is unreachable",
        "no route to host",
        "host is unreachable",
    ]) {
        "this computer has no network right now".to_string()
    } else if has(&["tunnel error", "proxy"]) {
        "the proxy set for this computer did not let it through".to_string()
    } else if has(&[
        "connection refused",
        "connection reset",
        "broken pipe",
        "connection aborted",
    ]) {
        "the connection was refused; a firewall or proxy may be in the way".to_string()
    } else if has(&["timed out", "deadline has elapsed"]) {
        format!("it took longer than {WEATHER_SECONDS} s")
    } else if has(&["certificate", "tls", "handshake", "invalidcertificate"]) {
        "its secure connection could not be checked; check that this computer's clock is right"
            .to_string()
    } else if error.is_connect() {
        "no connection".to_string()
    } else {
        "the request did not go through".to_string()
    }
}

/// reqwest's chain of causes, below its own text (which names the URL).
fn causes(error: &reqwest::Error) -> String {
    let mut chain = Vec::new();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        chain.push(cause.to_string());
        source = cause.source();
    }
    chain.join(": ")
}

/// Whether trying again soon may help: the network is not up yet, as
/// just after the computer wakes, when the brief is often due.
fn worth_retrying(error: &reqwest::Error) -> bool {
    !error.is_timeout() && (error.is_connect() || error.is_request())
}

/// Open-Meteo counts requests by network address, so others behind the
/// same one can use them up.
pub(crate) const OPEN_METEO_BUSY: &str =
    "Open-Meteo has had too many requests from this network and asks to wait";

/// Pauses before the second and third try.
const WEATHER_RETRIES: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(5)];

async fn get_json(client: &reqwest::Client, url: url::Url) -> Result<Value, String> {
    let mut pauses = WEATHER_RETRIES.iter();
    let response = loop {
        match client.get(url.clone()).send().await {
            Ok(response) => break response,
            Err(e) => {
                // The full reason goes to the log, without the address.
                eprintln!("Open-Meteo could not be reached: {}", causes(&e));
                match pauses.next() {
                    Some(pause) if worth_retrying(&e) => tokio::time::sleep(*pause).await,
                    _ => {
                        return Err(format!(
                            "Open-Meteo could not be reached: {}",
                            weather_why(&e)
                        ))
                    }
                }
            }
        }
    };
    if response.status().as_u16() == 429 {
        return Err(OPEN_METEO_BUSY.to_string());
    }
    if !response.status().is_success() {
        return Err(format!("Open-Meteo answered {}", response.status()));
    }
    response
        .json::<Value>()
        .await
        .map_err(|_| "Open-Meteo's answer could not be read".to_string())
}

/// The place's coordinates (looked up by name unless given), then the
/// forecast for today.
pub(crate) async fn open_meteo(live: &Live, place: &str) -> Result<Weather, String> {
    let wanted = [
        ("current", "temperature_2m,weather_code"),
        (
            "daily",
            "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max",
        ),
        ("forecast_days", "1"),
    ];
    let (answer, town) = forecast(live, place, &wanted).await?;
    brief::parse_weather(&answer, &town.name)
}

/// Open-Meteo's answer to what is `wanted` of it, by its own names, at
/// `place`, and the town that is. Coordinates have no zone and no country.
pub(crate) async fn forecast(
    live: &Live,
    place: &str,
    wanted: &[(&str, &str)],
) -> Result<(Value, Town), String> {
    let client = weather_client()?;
    let town = match brief::coordinates(place) {
        Some((latitude, longitude)) => Town {
            latitude,
            longitude,
            name: place.trim().to_string(),
            zone: String::new(),
            country: String::new(),
        },
        None => find_town(live, &client, place).await?,
    };
    let mut url = url::Url::parse(&live.forecast_url).map_err(|e| e.to_string())?;
    url.query_pairs_mut()
        .append_pair("latitude", &town.latitude.to_string())
        .append_pair("longitude", &town.longitude.to_string())
        .append_pair("timezone", "auto")
        .extend_pairs(wanted);
    Ok((get_json(&client, url).await?, town))
}

fn weather_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(WEATHER_SECONDS))
        .user_agent(concat!("AlwaysBot/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())
}

/// The time zone of the town that `place` means.
pub(crate) async fn zone_of(live: &Live, place: &str) -> Result<Tz, String> {
    let client = weather_client()?;
    let town = find_town(live, &client, place).await?;
    town.zone
        .parse()
        .map_err(|_| "its time zone could not be read".to_string())
}

/// The town that `place` means.
async fn find_town(live: &Live, client: &reqwest::Client, place: &str) -> Result<Town, String> {
    for search in town::searches(place) {
        let url = url::Url::parse_with_params(
            &live.geocoding_url,
            [
                ("name", search.name.as_str()),
                ("count", &search.count.to_string()),
                ("format", "json"),
            ],
        )
        .map_err(|e| e.to_string())?;
        if let Some(found) = search.pick(&get_json(client, url).await?) {
            return Ok(found);
        }
    }
    Err(format!("Open-Meteo does not know the place \"{place}\""))
}

/// Calls the tool for `part` and reads its answer with `read`. Notes in
/// `called` when it was called.
async fn from_tool<T>(
    sources: &dyn Sources,
    part: &'static str,
    (tool, arguments): (&str, &str),
    read: impl FnOnce(&Value) -> Result<Found<T>, String>,
    called: &mut Vec<Called>,
) -> Got<Found<T>> {
    let tool = tool.trim();
    if tool.is_empty() {
        return Got::Missing(no_tool_hint(part));
    }
    let answer = sources.call_tool(part, tool, arguments).await;
    if let Some(how) = answer.how {
        called.push(Called::tool(part, tool, &how));
    }
    match answer.got {
        Got::Read(result) => match read(&result) {
            Ok(found) => Got::Read(found),
            Err(why) => Got::Failed(why),
        },
        Got::Off => Got::Off,
        Got::Missing(hint) => Got::Missing(hint),
        Got::Failed(why) => Got::Failed(why),
    }
}

/// Runs file reading off the async threads, with a time limit (a stuck
/// network folder must not hold the brief).
async fn blocking<T: Send + 'static>(
    what: &str,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let task = tokio::task::spawn_blocking(work);
    match tokio::time::timeout(Duration::from_secs(READ_SECONDS), task).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err(format!("reading {what} stopped")),
        Err(_) => Err(format!("reading {what} took longer than {READ_SECONDS} s")),
    }
}

fn got<T>(result: Result<T, String>) -> Got<T> {
    match result {
        Ok(value) => Got::Read(value),
        Err(why) => Got::Failed(why),
    }
}

/// Today's events from the source `settings` picks.
pub async fn read_calendar(
    settings: &BriefConfig,
    sources: &dyn Sources,
    today: NaiveDate,
    called: &mut Vec<Called>,
) -> Got<Found<Vec<Event>>> {
    let link = sources.secret(brief::CALENDAR_LINK_VAR);
    match settings.calendar_source(link.is_some()) {
        None => Got::Missing(brief::SETUP_HINT.to_string()),
        Some(CalendarFrom::Auto | CalendarFrom::Tool) => {
            from_tool(
                sources,
                "calendar",
                (&settings.calendar_tool, &settings.calendar_arguments),
                |result| brief::calendar_answer(result, today, &Local),
                called,
            )
            .await
        }
        Some(CalendarFrom::Files) => {
            if settings.calendar_files.trim().is_empty() {
                return Got::Missing(format!("no calendar file is set; {}", brief::SETUP_HINT));
            }
            let path = expand_home(&settings.calendar_files);
            called.push(Called::source(
                "calendar",
                format!("the calendar files at {}", tilde(&path)),
                Reach::ThisComputer,
            ));
            got(blocking("the calendar", move || {
                ics::events_in_path(&path, today, rrule::Tz::LOCAL)
            })
            .await
            .map(Found::Known))
        }
        Some(CalendarFrom::Link) => {
            let Some(link) = link else {
                return Got::Missing(format!(
                    "no private calendar link is saved; {}",
                    brief::SETUP_HINT
                ));
            };
            let url = match brief::calendar_link(&link) {
                Ok(url) => url,
                Err(why) => return Got::Failed(format!("the saved private link: {why}")),
            };
            let host = url.host_str().unwrap_or_default().to_string();
            called.push(Called::source(
                "calendar",
                format!("its private link at {host}"),
                Reach::of_host(&host),
            ));
            got(sources
                .calendar_link(&url)
                .await
                .map(|text| Found::Known(ics::events_on(&text, today, rrule::Tz::LOCAL))))
        }
    }
}

/// Unread mail from the source `settings` picks.
pub async fn read_mail(
    settings: &BriefConfig,
    sources: &dyn Sources,
    called: &mut Vec<Called>,
) -> Got<Found<Mail>> {
    match settings.mail_source() {
        None => Got::Missing(brief::SETUP_HINT.to_string()),
        Some(MailFrom::Auto | MailFrom::Tool) => {
            from_tool(
                sources,
                "mail",
                (&settings.mail_tool, &settings.mail_arguments),
                brief::mail_answer,
                called,
            )
            .await
        }
        Some(MailFrom::Folder) => {
            if settings.mail_folder.trim().is_empty() {
                return Got::Missing(format!("no mail folder is set; {}", brief::SETUP_HINT));
            }
            let path = expand_home(&settings.mail_folder);
            called.push(Called::source(
                "mail",
                format!("the mail folder {}", tilde(&path)),
                Reach::ThisComputer,
            ));
            got(blocking("the mail folder", move || {
                maildir::unread(&path, brief::TOP_MAIL)
            })
            .await
            .map(Found::Known))
        }
        Some(MailFrom::Notmuch) => {
            called.push(Called::source(
                "mail",
                "notmuch on this computer",
                Reach::ThisComputer,
            ));
            got(sources.notmuch(settings.notmuch()).await.map(Found::Known))
        }
        Some(MailFrom::Imap) => {
            let (host, port) = match brief::imap_address(&settings.imap_server) {
                Ok(address) => address,
                Err(_) if settings.imap_server.trim().is_empty() => {
                    return Got::Missing(format!("no mail server is set; {}", brief::SETUP_HINT))
                }
                Err(why) => return Got::Failed(why),
            };
            if settings.imap_user.trim().is_empty() {
                return Got::Missing(format!(
                    "no user name is set for {host}; {}",
                    brief::SETUP_HINT
                ));
            }
            let Some(password) = sources.secret(brief::IMAP_PASSWORD_VAR) else {
                return Got::Missing(format!(
                    "no password is saved for {host}; {}",
                    brief::SETUP_HINT
                ));
            };
            called.push(Called::source(
                "mail",
                format!("{host} over IMAP, read only"),
                Reach::of_host(&host),
            ));
            let account = imap::Account {
                host,
                port,
                user: settings.imap_user.trim().to_string(),
                password,
                folder: settings.imap_folder.trim().to_string(),
            };
            got(sources.imap(account).await.map(Found::Known))
        }
    }
}

/// Reads every source `config` turns on, for the day of `now`.
pub async fn gather(
    config: &Config,
    paths: &Paths,
    now: DateTime<Local>,
    sources: &dyn Sources,
) -> Gathered {
    let settings = &config.brief;
    let wanted = settings.sources;
    let today = now.date_naive();
    let place = settings.place(&config.bot.location).to_string();
    let units = alwaysbot_core::units::for_config(config);
    let mut called = Vec::new();
    let mut called_mail = Vec::new();
    let calendar = async {
        if wanted.calendar {
            read_calendar(settings, sources, today, &mut called).await
        } else {
            Got::Off
        }
    };
    let mail = async {
        if wanted.mail {
            read_mail(settings, sources, &mut called_mail).await
        } else {
            Got::Off
        }
    };
    let weather = async {
        if wanted.weather {
            match sources.weather(&place).await {
                Got::Read(weather) => Got::Read(weather.in_units(units)),
                other => other,
            }
        } else {
            Got::Off
        }
    };
    let (calendar, mail, weather): (Got<Found<Vec<Event>>>, Got<Found<Mail>>, _) =
        tokio::join!(calendar, mail, weather);
    let reminders = if wanted.reminders {
        Got::Read(reminders_today(&paths.reminders(), today))
    } else {
        Got::Off
    };
    called.extend(called_mail);
    Gathered {
        calendar,
        weather,
        reminders,
        mail,
        called,
    }
}

/// The reminders, alarms and timers due on `day`, on this computer's clock.
fn reminders_today(file: &Path, day: NaiveDate) -> Vec<brief::Due> {
    let store = Reminders::load(file);
    let waiting: Vec<_> = store
        .waiting
        .iter()
        .filter_map(|r| {
            Local
                .timestamp_opt(r.due, 0)
                .single()
                .map(|at| (at.naive_local(), r))
        })
        .collect();
    brief::due_on(day, &waiting)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alwaysbot_core::brief::BriefSources;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    struct Fixed;

    #[async_trait]
    impl Sources for Fixed {
        async fn call_tool(&self, part: &'static str, tool: &str, arguments: &str) -> ToolCall {
            assert_eq!((part, tool, arguments), ("mail", "mcp_mail_unread", ""));
            ToolCall {
                how: Some("started on this computer".into()),
                got: Got::Failed("it took longer than 45 s".to_string()),
            }
        }
        async fn weather(&self, place: &str) -> Got<Weather> {
            assert_eq!(place, "Lisbon, Portugal");
            Got::Read(Weather {
                place: "Lisbon".into(),
                now: 12.0,
                high: None,
                low: None,
                fahrenheit: false,
                code_now: 0,
                code_day: None,
                rain_chance: None,
            })
        }
    }

    #[tokio::test]
    async fn every_source_that_is_on_is_read_and_failures_stay_apart() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        let now = Local::now();
        let mut store = Reminders::default();
        store.add(now.timestamp() + 60, "stretch").unwrap();
        store.save(&paths.reminders()).unwrap();
        let mut config = Config::default();
        config.bot.location = "Lisbon, Portugal".into();
        config.brief.mail_tool = "mcp_mail_unread".into();
        let gathered = gather(&config, &paths, now, &Fixed).await;
        // Nothing set up for the calendar: left out, with one short line.
        assert_eq!(
            gathered.calendar,
            Got::Missing(brief::SETUP_HINT.to_string())
        );
        assert!(matches!(gathered.mail, Got::Failed(_)));
        assert_eq!(gathered.called.len(), 1);
        assert_eq!(gathered.called[0].tool, "mcp_mail_unread");
        assert!(gathered.weather.read().is_some());
        // A reminder a minute away is today, unless that is past midnight.
        let due = gathered.reminders.read().unwrap();
        assert!(due.len() <= 1);

        config.brief.sources = BriefSources {
            calendar: false,
            weather: false,
            reminders: false,
            mail: false,
        };
        let gathered = gather(&config, &paths, now, &Fixed).await;
        assert_eq!(gathered, Gathered::nothing());
    }

    /// Stands in for the private link, notmuch and IMAP.
    struct Elsewhere {
        secrets: Vec<(&'static str, &'static str)>,
        seen: std::sync::Mutex<Vec<String>>,
    }

    #[async_trait]
    impl Sources for Elsewhere {
        async fn call_tool(&self, _: &'static str, _: &str, _: &str) -> ToolCall {
            panic!("no tool is set")
        }
        async fn weather(&self, _: &str) -> Got<Weather> {
            panic!("weather is off")
        }
        fn secret(&self, var: &str) -> Option<String> {
            self.secrets
                .iter()
                .find(|(name, _)| *name == var)
                .map(|(_, value)| value.to_string())
        }
        async fn calendar_link(&self, link: &url::Url) -> Result<String, String> {
            self.seen.lock().unwrap().push(link.to_string());
            Ok(format!(
                "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:1\r\nSUMMARY:Dentist\r\n\
                 DTSTART:{}T150000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
                Local::now().format("%Y%m%d")
            ))
        }
        async fn notmuch(&self, query: &str) -> Result<Mail, String> {
            self.seen.lock().unwrap().push(query.to_string());
            Ok(Mail {
                unread: 4,
                more: false,
                top: vec![],
            })
        }
        async fn imap(&self, account: imap::Account) -> Result<Mail, String> {
            self.seen.lock().unwrap().push(format!(
                "{}:{} {} {}",
                account.host, account.port, account.user, account.password
            ));
            Ok(Mail {
                unread: 2,
                more: false,
                top: vec![],
            })
        }
    }

    fn only_calendar_and_mail() -> Config {
        let mut config = Config::default();
        config.brief.sources = BriefSources {
            calendar: true,
            weather: false,
            reminders: false,
            mail: true,
        };
        config
    }

    #[tokio::test]
    async fn files_on_this_computer_need_no_password() {
        let dir = tempfile::tempdir().unwrap();
        let today = Local::now().format("%Y%m%d");
        let cal = dir.path().join("calendars/personal");
        std::fs::create_dir_all(&cal).unwrap();
        std::fs::write(
            cal.join("a.ics"),
            format!(
                "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Standup\r\n\
                 DTSTART:{today}T093000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
            ),
        )
        .unwrap();
        let inbox = dir.path().join("Mail/INBOX");
        for sub in ["cur", "new"] {
            std::fs::create_dir_all(inbox.join(sub)).unwrap();
        }
        std::fs::write(
            inbox.join("new/1765600000.1.host"),
            "From: Dana <d@example.com>\r\nSubject: Hi\r\n\r\n",
        )
        .unwrap();
        let mut config = only_calendar_and_mail();
        config.brief.calendar_files = dir.path().join("calendars").display().to_string();
        config.brief.mail_folder = dir.path().join("Mail").display().to_string();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        let gathered = gather(&config, &paths, Local::now(), &Fixed).await;
        let Some(Found::Known(events)) = gathered.calendar.read() else {
            panic!("{:?}", gathered.calendar)
        };
        assert_eq!(events[0].title, "Standup");
        let Some(Found::Known(mail)) = gathered.mail.read() else {
            panic!("{:?}", gathered.mail)
        };
        assert_eq!((mail.unread, mail.top[0].1.as_str()), (1, "Hi"));
        assert_eq!(gathered.called.len(), 2);
        assert!(gathered
            .called
            .iter()
            .all(|c| c.tool.is_empty() && c.reach == Reach::ThisComputer));
        let made = brief::compose(&gathered, Local::now().naive_local());
        assert!(
            made.sheet.contains("Read from the mail folder"),
            "{}",
            made.sheet
        );
    }

    #[tokio::test]
    async fn a_link_notmuch_and_imap_use_their_saved_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        let sources = Elsewhere {
            secrets: vec![
                (
                    brief::CALENDAR_LINK_VAR,
                    "webcal://calendar.example.com/private-abc/basic.ics",
                ),
                (brief::IMAP_PASSWORD_VAR, "app pass"),
            ],
            seen: Default::default(),
        };
        let mut config = only_calendar_and_mail();
        config.brief.mail_from = MailFrom::Notmuch;
        let gathered = gather(&config, &paths, Local::now(), &sources).await;
        let Some(Found::Known(events)) = gathered.calendar.read() else {
            panic!("{:?}", gathered.calendar)
        };
        assert_eq!(events[0].title, "Dentist", "a saved link is used by itself");
        assert!(matches!(gathered.mail.read(), Some(Found::Known(m)) if m.unread == 4));
        assert_eq!(
            gathered.called[0].how,
            "its private link at calendar.example.com"
        );
        assert_eq!(gathered.called[0].reach, Reach::Cloud);
        assert!(
            !gathered.called[0].how.contains("private-abc"),
            "the link is a secret"
        );

        config.brief.mail_from = MailFrom::Imap;
        config.brief.imap_server = "imap.example.com".into();
        config.brief.imap_user = "me@example.com".into();
        let gathered = gather(&config, &paths, Local::now(), &sources).await;
        assert!(matches!(gathered.mail.read(), Some(Found::Known(m)) if m.unread == 2));
        let seen = sources.seen.lock().unwrap().clone();
        assert_eq!(
            seen,
            [
                "https://calendar.example.com/private-abc/basic.ics",
                brief::NOTMUCH_QUERY,
                "https://calendar.example.com/private-abc/basic.ics",
                "imap.example.com:993 me@example.com app pass",
            ]
        );
        let entries = brief::activity_entries(&gathered, true);
        assert!(entries
            .iter()
            .all(|e| !format!("{e:?}").contains("app pass")));

        // No password saved: left out, not tried.
        let nothing = Elsewhere {
            secrets: vec![],
            seen: Default::default(),
        };
        let gathered = gather(&config, &paths, Local::now(), &nothing).await;
        assert!(matches!(&gathered.mail, Got::Missing(h) if h.contains("no password")));
        assert_eq!(gathered.calendar, Got::Missing(brief::SETUP_HINT.into()));
    }

    #[test]
    fn notmuch_threads_name_the_first_author() {
        let json = r#"[{"authors": "Dana Smith, Bob| Carol", "subject": "Lunch"},
                       {"authors": "Lee", "subject": ""}]"#;
        assert_eq!(
            notmuch_threads(json),
            [
                ("Dana Smith".to_string(), "Lunch".to_string()),
                ("Lee".to_string(), String::new())
            ]
        );
        assert!(notmuch_threads("not json").is_empty());
    }

    #[tokio::test]
    async fn a_private_link_is_fetched_and_must_be_a_calendar() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/cal.ics"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string("BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n"),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/page"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html>sign in</html>"))
            .mount(&server)
            .await;
        let link = |p: &str| url::Url::parse(&format!("{}{p}", server.uri())).unwrap();
        assert!(fetch_calendar(&link("/cal.ics")).await.is_ok());
        let why = fetch_calendar(&link("/page")).await.unwrap_err();
        assert!(why.contains("did not send a calendar"), "{why}");
        let why = fetch_calendar(&link("/gone")).await.unwrap_err();
        assert!(why.contains("404") && !why.contains("/gone"), "{why}");
    }

    fn bridge_json(dir: &Path, command: &[&str], risky: bool, args: Value) {
        let bridge = serde_json::json!({"port": 8098, "mcp": {"cal": {
            "command": command, "url": null,
            "tools": {"mcp_cal_today": {"tool": "today", "description": "Today's events",
                                        "risky": risky, "args": args}}
        }}});
        std::fs::write(dir.join("bridge.json"), bridge.to_string()).unwrap();
    }

    #[tokio::test]
    async fn a_tool_that_is_not_turned_on_or_may_change_things_is_not_called() {
        let dir = tempfile::tempdir().unwrap();
        let live = Live::new(dir.path());
        let call = live.call_tool("calendar", "mcp_cal_today", "").await;
        assert_eq!(call.how, None);
        assert!(
            matches!(&call.got, Got::Missing(hint) if hint.contains("is not turned on")),
            "{call:?}"
        );
        bridge_json(dir.path(), &["/nonexistent/cal-mcp"], true, "json".into());
        let call = live.call_tool("calendar", "mcp_cal_today", "").await;
        assert!(
            matches!(&call.got, Got::Missing(hint) if hint.contains("only reads")),
            "{call:?}"
        );
        // Turned on, but its program is not there.
        bridge_json(dir.path(), &["/nonexistent/cal-mcp"], false, "json".into());
        let call = live.call_tool("calendar", "mcp_cal_today", "").await;
        assert_eq!(call.how.as_deref(), Some("started on this computer"));
        assert!(matches!(&call.got, Got::Failed(_)), "{call:?}");
        assert_eq!(live.weather(" ").await, Got::Missing(PLACE_HINT.into()));
    }

    #[test]
    fn fixed_arguments_must_fit_the_tool() {
        let typed = mcp::Args::Typed(vec![mcp::ArgSpec {
            id: "days".into(),
            name: "days".into(),
            kind: mcp::Kind::Integer,
            required: false,
        }]);
        assert_eq!(
            tool_arguments(&typed, r#"{"days": 1}"#),
            Ok(serde_json::json!({"days": 1}))
        );
        assert_eq!(tool_arguments(&typed, ""), Ok(serde_json::json!({})));
        assert!(tool_arguments(&typed, r#"{"days": "x"}"#).is_err());
        assert!(tool_arguments(&typed, r#"{"other": 1}"#).is_err());
        assert_eq!(
            tool_arguments(&mcp::Args::Json, r#"{"range": {"days": 1}}"#),
            Ok(serde_json::json!({"range": {"days": 1}}))
        );
    }

    /// A stand-in MCP server: answers `initialize`, then which tools it has,
    /// then the tool call with `answer`, after `pause` seconds, writing the
    /// call it got to `seen`.
    #[cfg(unix)]
    fn stand_in(dir: &Path, answer: &Value, pause: u32) -> PathBuf {
        stand_in_with(dir, answer, pause, "What is on today.")
    }

    #[cfg(unix)]
    fn stand_in_with(dir: &Path, answer: &Value, pause: u32, about: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let script = dir.join("cal-mcp");
        let seen = dir.join("seen");
        let tools = serde_json::json!({"jsonrpc": "2.0", "id": 2, "result": {"tools": [
            {"name": "today", "description": about, "inputSchema": {"type": "object"}}]}});
        let reply = serde_json::json!({"jsonrpc": "2.0", "id": 3, "result": answer});
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nread line\necho '{{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{{}}}}}}'\nread line\nread line\necho '{tools}'\nread line\nprintf '%s\\n' \"$line\" > '{}'\nsleep {pause}\necho '{}'\n",
                seen.display(),
                reply
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        script
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_tool_on_this_computer_is_called_once_with_its_fixed_arguments() {
        let dir = tempfile::tempdir().unwrap();
        let answer = serde_json::json!({"content": [{"type": "text",
            "text": "{\"events\": [{\"title\": \"Standup\", \"start\": \"2099-01-01T09:30\"}]}"}]});
        let script = stand_in(dir.path(), &answer, 0);
        let args = serde_json::json!([{"id": "days", "name": "days", "kind": "integer",
                                        "required": false}]);
        bridge_json(dir.path(), &[script.to_str().unwrap()], false, args);
        let live = Live::new(dir.path());
        let call = live
            .call_tool("calendar", "mcp_cal_today", r#"{"days": 1}"#)
            .await;
        assert_eq!(call.got, Got::Read(answer));
        let seen: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join("seen")).unwrap())
                .unwrap();
        assert_eq!(seen["method"], "tools/call");
        assert_eq!(seen["params"]["name"], "today", "its name on its server");
        assert_eq!(seen["params"]["arguments"], serde_json::json!({"days": 1}));

        // Through gather: free text goes to the sheet as text.
        let text = serde_json::json!({"content": [{"type": "text", "text": "Busy all day"}]});
        stand_in(dir.path(), &text, 0);
        let mut config = Config::default();
        config.brief.calendar_tool = "mcp_cal_today".into();
        config.brief.calendar_arguments = r#"{"days": 1}"#.into();
        config.brief.sources = BriefSources {
            calendar: true,
            weather: false,
            reminders: false,
            mail: false,
        };
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        let gathered = gather(&config, &paths, Local::now(), &live).await;
        assert_eq!(
            gathered.calendar,
            Got::Read(Found::Text("Busy all day".into()))
        );
        assert_eq!(gathered.called[0].how, "started on this computer");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_tool_that_now_changes_things_is_not_used() {
        let dir = tempfile::tempdir().unwrap();
        let answer = serde_json::json!({"content": []});
        let about = "Deletes what is on today.";
        let script = stand_in_with(dir.path(), &answer, 0, about);
        bridge_json(
            dir.path(),
            &[script.to_str().unwrap()],
            false,
            "json".into(),
        );
        let live = Live::new(dir.path());
        let call = live.call_tool("calendar", "mcp_cal_today", "").await;
        assert!(
            matches!(&call.got, Got::Failed(why) if why.contains("has changed since")),
            "{call:?}"
        );
        assert!(!dir.path().join("seen").exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_tool_that_takes_too_long_is_given_up_on() {
        let dir = tempfile::tempdir().unwrap();
        let script = stand_in(dir.path(), &serde_json::json!({"content": []}), 5);
        bridge_json(
            dir.path(),
            &[script.to_str().unwrap()],
            false,
            "json".into(),
        );
        let live = Live {
            tool_timeout: Duration::from_millis(300),
            ..Live::new(dir.path())
        };
        let started = std::time::Instant::now();
        let call = live.call_tool("calendar", "mcp_cal_today", "").await;
        assert!(
            matches!(&call.got, Got::Failed(why) if why.contains("did not answer")),
            "{call:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(4));
    }

    #[tokio::test]
    async fn chat_weather_sends_the_region_and_uses_the_matching_coordinates() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/search"))
            .and(query_param("name", "pasadena, ca"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "results": [{"name": "Pasadena", "admin1": "California",
                            "latitude": 34.15, "longitude": -118.14}]
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/forecast"))
            .and(query_param("latitude", "34.15"))
            .and(query_param("longitude", "-118.14"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "current": {"temperature_2m": 19.2, "weather_code": 2}
            })))
            .expect(1)
            .mount(&server)
            .await;
        let live = Live {
            geocoding_url: format!("{}/v1/search", server.uri()),
            forecast_url: format!("{}/v1/forecast", server.uri()),
            ..Live::new(Path::new("/nonexistent"))
        };
        let w = open_meteo(&live, "pasadena, ca").await.unwrap();
        assert_eq!(w.place, "Pasadena, California");
        assert_eq!(w.code_now, 2);
    }

    #[tokio::test]
    async fn the_weather_comes_from_open_meteo() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/search"))
            .and(query_param("name", "Lisbon"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "results": [
                    {"name": "Lisbon", "country": "United States", "country_code": "US",
                     "admin1": "Ohio", "latitude": 40.77, "longitude": -80.77},
                    {"name": "Lisbon", "country": "Portugal", "country_code": "PT",
                     "latitude": 38.72, "longitude": -9.14}
                ]
            })))
            .mount(&server)
            .await;
        // Any other search finds nothing.
        Mock::given(method("GET"))
            .and(path("/v1/search"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .with_priority(9)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/forecast"))
            .and(query_param("latitude", "38.72"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "current": {"temperature_2m": 11.6, "weather_code": 3},
                "daily": {"weather_code": [61], "temperature_2m_max": [14.2],
                          "temperature_2m_min": [8.0], "precipitation_probability_max": [80]}
            })))
            .mount(&server)
            .await;
        let live = Live {
            geocoding_url: format!("{}/v1/search", server.uri()),
            forecast_url: format!("{}/v1/forecast", server.uri()),
            ..Live::new(Path::new("/nonexistent"))
        };
        let weather = live.weather("Lisbon, Portugal").await;
        let weather = weather.read().expect("read");
        assert_eq!(
            (weather.place.as_str(), weather.code_day),
            ("Lisbon, Portugal", Some(61))
        );

        let unknown = live.weather("Atlantis").await;
        assert!(matches!(unknown, Got::Failed(_)), "{unknown:?}");
    }

    #[tokio::test]
    async fn a_weather_failure_is_short_and_keeps_the_place_private() {
        // Nothing listens on port 9 here: the connection is refused.
        let live = Live {
            forecast_url: "http://127.0.0.1:9/v1/forecast".to_string(),
            ..Live::new(Path::new("/nonexistent"))
        };
        let started = std::time::Instant::now();
        let got = live.weather("38.72, -9.14").await;
        let Got::Failed(why) = got else {
            panic!("{got:?}")
        };
        assert!(
            why.starts_with("Open-Meteo could not be reached: "),
            "{why}"
        );
        for secret in ["http", "latitude", "38.72", "url"] {
            assert!(!why.contains(secret), "{why}");
        }
        assert!(why.len() < 120, "{why}");
        // Tried again twice before giving up, as just after a wake.
        assert!(
            started.elapsed() >= Duration::from_secs(7),
            "{:?}",
            started.elapsed()
        );
    }
}
