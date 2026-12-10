//! Reads the morning brief's sources: the calendar and unread mail through
//! tools of programs on this computer (MCP servers the user added with
//! `alwaysbot mcp add` and whose tools they turned on), the weather from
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

use crate::mcp;
use alwaysbot_core::brief::{self, Called, Event, Found, Gathered, Got, Mail, Weather};
use alwaysbot_core::config::Config;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::reminders::Reminders;
use async_trait::async_trait;
use chrono::{DateTime, Local, NaiveDate, TimeZone};
use serde_json::Value;

/// How long a calendar or mail tool may take to answer once its program
/// is running (starting it has its own limit, `mcp::START_TIMEOUT`).
pub const TOOL_SECONDS: u64 = 20;
/// How long Open-Meteo may take for one answer.
const WEATHER_SECONDS: u64 = 15;

pub const PLACE_HINT: &str = "no place is set for the weather. Fill in \"Where you are\" in \
     the settings, or set `location` under `[brief]`.";

/// The hint for a part with no tool set.
pub fn no_tool_hint(part: &str) -> String {
    let (holds, what, setting, key) = match part {
        "calendar" => ("your calendar", "events", "Calendar tool", "calendar_tool"),
        _ => ("your mail", "unread mail", "Mail tool", "mail_tool"),
    };
    format!(
        "no {part} tool is set. Add the program on this computer that holds {holds} with \
         `alwaysbot mcp add`, turn on its tool that lists today's {what} with `alwaysbot mcp \
         enable`, and put that tool's name in the settings (Bot tab, \"{setting}\") or in \
         `{key}` under `[brief]`; {}.",
        brief::TOOLS_GUIDE,
    )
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
}

/// The real sources: the tools in `bridge.json` and Open-Meteo.
pub struct Live {
    /// AlwaysBot's folder, where `bridge.json` is.
    pub home: PathBuf,
    pub tool_timeout: Duration,
    pub geocoding_url: String,
    pub forecast_url: String,
}

impl Live {
    /// The sources for AlwaysBot's folder `home`.
    pub fn new(home: &Path) -> Self {
        Self {
            home: home.to_path_buf(),
            tool_timeout: Duration::from_secs(TOOL_SECONDS),
            geocoding_url: "https://geocoding-api.open-meteo.com/v1/search".to_string(),
            forecast_url: "https://api.open-meteo.com/v1/forecast".to_string(),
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
        let how = if server.url.is_some() {
            "listening on this computer"
        } else {
            "started on this computer"
        };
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
}

async fn get_json(client: &reqwest::Client, url: url::Url) -> Result<Value, String> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Open-Meteo could not be reached: {e}"))?;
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
async fn open_meteo(live: &Live, place: &str) -> Result<Weather, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(WEATHER_SECONDS))
        .user_agent(concat!("AlwaysBot/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())?;
    let (latitude, longitude, name) = match brief::coordinates(place) {
        Some((lat, lon)) => (lat, lon, place.trim().to_string()),
        None => {
            let url = url::Url::parse_with_params(
                &live.geocoding_url,
                [
                    ("name", brief::search_name(place)),
                    ("count", "1"),
                    ("format", "json"),
                ],
            )
            .map_err(|e| e.to_string())?;
            let found = get_json(&client, url).await?;
            let first = &found["results"][0];
            match (first["latitude"].as_f64(), first["longitude"].as_f64()) {
                (Some(lat), Some(lon)) => (
                    lat,
                    lon,
                    first["name"].as_str().unwrap_or(place).to_string(),
                ),
                _ => return Err(format!("Open-Meteo does not know the place \"{place}\"")),
            }
        }
    };
    let url = url::Url::parse_with_params(
        &live.forecast_url,
        [
            ("latitude", latitude.to_string().as_str()),
            ("longitude", longitude.to_string().as_str()),
            ("current", "temperature_2m,weather_code"),
            (
                "daily",
                "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max",
            ),
            ("timezone", "auto"),
            ("forecast_days", "1"),
        ],
    )
    .map_err(|e| e.to_string())?;
    let answer = get_json(&client, url).await?;
    brief::parse_weather(&answer, &name)
}

/// Calls the tool for `part` if it is wanted and set, and reads its answer
/// with `read`. Notes in `called` when it was called.
async fn from_tool<T>(
    sources: &dyn Sources,
    part: &'static str,
    wanted: bool,
    (tool, arguments): (&str, &str),
    read: impl FnOnce(&Value) -> Result<Found<T>, String>,
    called: &mut Vec<Called>,
) -> Got<Found<T>> {
    if !wanted {
        return Got::Off;
    }
    let tool = tool.trim();
    if tool.is_empty() {
        return Got::Missing(no_tool_hint(part));
    }
    let answer = sources.call_tool(part, tool, arguments).await;
    if let Some(how) = answer.how {
        called.push(Called {
            part,
            tool: tool.to_string(),
            how,
        });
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
    let mut called = Vec::new();
    let mut called_mail = Vec::new();
    let calendar = from_tool(
        sources,
        "calendar",
        wanted.calendar,
        (&settings.calendar_tool, &settings.calendar_arguments),
        |result| brief::calendar_answer(result, today, &Local),
        &mut called,
    );
    let mail = from_tool(
        sources,
        "mail",
        wanted.mail,
        (&settings.mail_tool, &settings.mail_arguments),
        brief::mail_answer,
        &mut called_mail,
    );
    let weather = async {
        if wanted.weather {
            sources.weather(&place).await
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
        // No calendar tool set: left out, with the way to set one up.
        assert_eq!(gathered.calendar, Got::Missing(no_tool_hint("calendar")));
        assert!(no_tool_hint("calendar").contains("docs.alwaysbot.org/tools/"));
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

    /// A stand-in MCP server: answers `initialize`, then the tool call
    /// with `answer`, after `pause` seconds, writing the call it got to
    /// `seen`.
    #[cfg(unix)]
    fn stand_in(dir: &Path, answer: &Value, pause: u32) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let script = dir.join("cal-mcp");
        let seen = dir.join("seen");
        let reply = serde_json::json!({"jsonrpc": "2.0", "id": 2, "result": answer});
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nread line\necho '{{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{{}}}}}}'\nread line\nread line\nprintf '%s\\n' \"$line\" > '{}'\nsleep {pause}\necho '{}'\n",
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
    async fn the_weather_comes_from_open_meteo() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/search"))
            .and(query_param("name", "Lisbon"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "results": [{"name": "Lisbon", "latitude": 38.72, "longitude": -9.14}]
            })))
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
            ("Lisbon", Some(61))
        );

        let unknown = live.weather("Atlantis").await;
        assert!(matches!(unknown, Got::Failed(_)), "{unknown:?}");
    }
}
