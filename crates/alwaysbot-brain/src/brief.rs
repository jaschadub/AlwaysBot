//! Reads the morning brief's sources on this computer: the calendar and
//! unread mail through gog, the weather from Open-Meteo, and the reminders
//! from their file. Nothing read here goes to a brain; the words are put
//! together by `alwaysbot_core::brief::compose`.
//!
//! gog runs with the same fixed, read-only command shape as the calendar
//! and mail tools (`--readonly`, `--gmail-no-send`, `--no-input`, one exact
//! command allowed), with explicit arguments and no shell, and without
//! AlwaysBot's or Symbiont's secrets in its environment. A missing gog, a
//! gog that is not signed in or a missing place for the weather leaves that
//! part out and says how to set it up.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use alwaysbot_core::brief::{self, Event, Gathered, Got, Mail, Weather};
use alwaysbot_core::config::Config;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::reminders::Reminders;
use async_trait::async_trait;
use chrono::{DateTime, Local, NaiveDate, TimeZone};
use serde_json::Value;

/// How long gog may take for one answer.
const GOG_SECONDS: u64 = 30;
/// How long Open-Meteo may take for one answer.
const WEATHER_SECONDS: u64 = 15;
/// Unread messages asked for; more shows as "20 or more".
pub const MAIL_MAX: usize = 20;
/// The unread mail in the inbox, as a Gmail search.
pub const MAIL_QUERY: &str = "is:unread in:inbox";

pub const INSTALL_HINT: &str = "gog is not installed. Install it and sign in read only with \
     `gog auth add you@gmail.com --services calendar,gmail --readonly` (see \"Calendar and \
     mail\" in the tools guide).";
pub const SIGN_IN_HINT: &str = "gog is not signed in to Google. Run `gog auth add \
     you@gmail.com --services calendar,gmail --readonly`.";
pub const PLACE_HINT: &str = "no place is set for the weather. Fill in \"Where you are\" in \
     the settings, or set `location` under `[brief]`.";

/// Where each part of the brief comes from, behind a trait so tests and
/// other systems can stand in.
#[async_trait]
pub trait Sources: Send + Sync {
    /// Today's events.
    async fn calendar(&self, day: NaiveDate) -> Got<Vec<Event>>;
    /// Unread mail in the inbox.
    async fn mail(&self) -> Got<Mail>;
    /// Today's weather at `place`.
    async fn weather(&self, place: &str) -> Got<Weather>;
}

/// The real sources: gog and Open-Meteo.
pub struct Live {
    /// The gog program; `gog` on the `PATH`.
    pub gog: PathBuf,
    /// The Google account, as `alwaysbot google connect` kept it.
    pub account: Option<String>,
    pub geocoding_url: String,
    pub forecast_url: String,
}

impl Live {
    /// The sources for AlwaysBot's folder `home`: the account named in
    /// `bridge.json`, if any.
    pub fn new(home: &Path) -> Self {
        let account = std::fs::read_to_string(home.join("bridge.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|v| v["account"].as_str().map(str::to_string))
            .filter(|a| is_account(a));
        Self {
            gog: PathBuf::from("gog"),
            account,
            geocoding_url: "https://geocoding-api.open-meteo.com/v1/search".to_string(),
            forecast_url: "https://api.open-meteo.com/v1/forecast".to_string(),
        }
    }

    /// gog's options for one command: read only, no prompts, no sending,
    /// only `command` allowed, JSON.
    fn argv(&self, command: &str) -> Vec<String> {
        let mut argv = Vec::new();
        if let Some(account) = &self.account {
            argv.extend(["--account".to_string(), account.clone()]);
        }
        argv.extend(
            [
                "--readonly",
                "--no-input",
                "--gmail-no-send",
                "--enable-commands-exact",
                command,
                "--json",
                "--color",
                "never",
            ]
            .map(str::to_string),
        );
        argv
    }

    async fn run_gog(&self, args: Vec<String>) -> Result<Vec<u8>, Got<()>> {
        let mut command = tokio::process::Command::new(&self.gog);
        command
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        scrub_environment(&mut command);
        let child = match command.spawn() {
            Ok(child) => child,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(Got::Missing(INSTALL_HINT.to_string()))
            }
            Err(e) => return Err(Got::Failed(format!("gog did not start: {e}"))),
        };
        let output =
            tokio::time::timeout(Duration::from_secs(GOG_SECONDS), child.wait_with_output())
                .await
                .map_err(|_| Got::Failed(format!("gog took longer than {GOG_SECONDS} s")))?
                .map_err(|e| Got::Failed(format!("gog failed: {e}")))?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        Err(gog_trouble(&String::from_utf8_lossy(&output.stderr)))
    }
}

/// What gog's complaint means: not signed in, or something else.
pub fn gog_trouble(said: &str) -> Got<()> {
    let lower = said.to_lowercase();
    let signed_out = [
        "auth",
        "token",
        "credential",
        "no account",
        "login",
        "sign in",
        "keyring",
    ]
    .iter()
    .any(|word| lower.contains(word));
    if signed_out {
        return Got::Missing(SIGN_IN_HINT.to_string());
    }
    let first = said
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("no reason given");
    Got::Failed(format!(
        "gog failed: {}",
        alwaysbot_core::card::plain(first, 160)
    ))
}

fn is_account(account: &str) -> bool {
    account.len() <= 254
        && !account.starts_with('-')
        && account.contains('@')
        && account
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._%+-@".contains(c))
}

/// Keeps AlwaysBot's and Symbiont's tokens and model keys away from gog.
fn scrub_environment(command: &mut tokio::process::Command) {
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

fn retyped<T>(got: Got<()>) -> Got<T> {
    match got {
        Got::Off => Got::Off,
        Got::Read(()) => Got::Failed("nothing came back".to_string()),
        Got::Missing(hint) => Got::Missing(hint),
        Got::Failed(why) => Got::Failed(why),
    }
}

#[async_trait]
impl Sources for Live {
    async fn calendar(&self, day: NaiveDate) -> Got<Vec<Event>> {
        let day_text = day.format("%Y-%m-%d").to_string();
        let mut args = self.argv("calendar.events");
        args.extend(
            [
                "calendar", "events", "--all", "--from", &day_text, "--to", &day_text, "--max",
                "50", "--sort", "start",
            ]
            .map(str::to_string),
        );
        match self.run_gog(args).await {
            Ok(output) => match brief::parse_calendar(&output, day, &Local) {
                Ok(events) => Got::Read(events),
                Err(why) => Got::Failed(why),
            },
            Err(got) => retyped(got),
        }
    }

    async fn mail(&self) -> Got<Mail> {
        let mut args = self.argv("gmail.messages.search");
        args.extend(
            [
                "gmail",
                "messages",
                "search",
                "--max",
                &MAIL_MAX.to_string(),
                // Everything after this is the query.
                "--",
                MAIL_QUERY,
            ]
            .map(str::to_string),
        );
        match self.run_gog(args).await {
            Ok(output) => match brief::parse_mail(&output, MAIL_MAX) {
                Ok(mail) => Got::Read(mail),
                Err(why) => Got::Failed(why),
            },
            Err(got) => retyped(got),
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

/// Reads every source `config` turns on, for the day of `now`.
pub async fn gather(
    config: &Config,
    paths: &Paths,
    now: DateTime<Local>,
    sources: &dyn Sources,
) -> Gathered {
    let wanted = config.brief.sources;
    let today = now.date_naive();
    let place = config.brief.place(&config.bot.location).to_string();
    let calendar = async {
        if wanted.calendar {
            sources.calendar(today).await
        } else {
            Got::Off
        }
    };
    let mail = async {
        if wanted.mail {
            sources.mail().await
        } else {
            Got::Off
        }
    };
    let weather = async {
        if wanted.weather {
            sources.weather(&place).await
        } else {
            Got::Off
        }
    };
    let (calendar, mail, weather) = tokio::join!(calendar, mail, weather);
    let reminders = if wanted.reminders {
        Got::Read(reminders_today(&paths.reminders(), today))
    } else {
        Got::Off
    };
    Gathered {
        calendar,
        weather,
        reminders,
        mail,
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
        async fn calendar(&self, _day: NaiveDate) -> Got<Vec<Event>> {
            Got::Missing(INSTALL_HINT.to_string())
        }
        async fn mail(&self) -> Got<Mail> {
            Got::Failed("gog took longer than 30 s".to_string())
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
        let gathered = gather(&config, &paths, now, &Fixed).await;
        assert!(matches!(gathered.calendar, Got::Missing(_)));
        assert!(matches!(gathered.mail, Got::Failed(_)));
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

    #[tokio::test]
    async fn a_missing_gog_says_how_to_install_it() {
        let live = Live {
            gog: PathBuf::from("/nonexistent/gog"),
            ..Live::new(Path::new("/nonexistent"))
        };
        let day = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        assert_eq!(live.calendar(day).await, Got::Missing(INSTALL_HINT.into()));
        assert_eq!(live.mail().await, Got::Missing(INSTALL_HINT.into()));
        assert_eq!(live.weather(" ").await, Got::Missing(PLACE_HINT.into()));
    }

    #[test]
    fn gog_complaints_are_sorted() {
        assert_eq!(
            gog_trouble("error: no auth token for you@example.com"),
            Got::Missing(SIGN_IN_HINT.into())
        );
        assert_eq!(
            gog_trouble("\nquota exceeded\nmore"),
            Got::Failed("gog failed: quota exceeded".into())
        );
    }

    #[test]
    fn gog_is_called_read_only_with_one_command() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("bridge.json"),
            r#"{"account": "me@example.com", "calendar": true}"#,
        )
        .unwrap();
        let live = Live::new(dir.path());
        assert_eq!(live.account.as_deref(), Some("me@example.com"));
        let argv = live.argv("gmail.messages.search");
        assert_eq!(
            argv,
            [
                "--account",
                "me@example.com",
                "--readonly",
                "--no-input",
                "--gmail-no-send",
                "--enable-commands-exact",
                "gmail.messages.search",
                "--json",
                "--color",
                "never"
            ]
        );
        std::fs::write(dir.path().join("bridge.json"), r#"{"account": "--help"}"#).unwrap();
        assert_eq!(Live::new(dir.path()).account, None);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn gog_output_is_read_and_its_arguments_are_fixed() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("gog");
        let args_file = dir.path().join("args");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\necho '{{\"messages\": [{{\"from\": \"Dana <d@x.com>\", \"subject\": \"Hi\"}}], \"resultSizeEstimate\": 4}}'\n",
                args_file.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let live = Live {
            gog: script,
            ..Live::new(dir.path())
        };
        let mail = live.mail().await;
        assert_eq!(mail.read().map(|m| m.unread), Some(4));
        let args = std::fs::read_to_string(&args_file).unwrap();
        assert!(args.contains("--readonly\n"));
        assert!(args.ends_with("--\nis:unread in:inbox\n"), "{args}");
        assert!(!args.contains("--include-body"), "no message bodies");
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
