//! Sheets that keep themselves up to date: the weather, a GitHub
//! repository's open issues, any MCP tool the user turned on that only
//! reads, this computer's log or a log file, and other agents. What to fetch is saved with the
//! sheet, never what came back. No brain is asked to fetch or to write
//! them; `alwaysbot_brain::feeds` does the fetching.
//!
//! What comes back was written by others: it is shown as text in the
//! sheet's own parts and never followed.

use chrono::{DateTime, Datelike, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::board::Page;
use super::compose;
use super::cut;
use super::facts::Item;
use super::logs;
use super::surface::{
    Row, Slot, Tone, Unit, MAX_CELL, MAX_COLUMN, MAX_LABEL, MAX_ROWS, MAX_ROW_LABEL, MAX_ROW_VALUE,
};
use crate::units;

/// Rows of a table from a tool or GitHub: enough to look through.
const MAX_LISTED: usize = 30;
/// The columns that fit a sheet of the usual width.
const MAX_FIELDS: usize = 5;
/// The longest a cell of such a table gets.
const MAX_FIELD: usize = 140;
/// From this many characters on average, a field is a paragraph.
const A_PARAGRAPH: usize = 80;
/// The longest place or label.
const MAX_WORDS: usize = 80;

/// What a sheet keeps fetching.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Feed {
    /// The weather at a place; at the user's own when it is empty.
    Weather {
        #[serde(default)]
        place: String,
    },
    /// The open issues of a repository on GitHub, as "owner/name".
    Issues { repo: String },
    /// What a turned-on MCP tool that only reads answers.
    Tool {
        /// Its name as `alwaysbot mcp list` shows it (`mcp_...`).
        tool: String,
        /// Fixed arguments, one JSON object as text, or empty.
        #[serde(default)]
        arguments: String,
        #[serde(default)]
        label: String,
    },
    /// A log file, or the system's own log when it is empty.
    Log {
        #[serde(default)]
        path: String,
    },
    /// The coding agents' sessions on this computer and Symbiont's agents.
    Agents,
}

impl Feed {
    /// The sheet's title until what was fetched has a better one.
    pub fn title(&self) -> String {
        match self {
            Feed::Weather { place } if place.is_empty() => "Weather".to_string(),
            Feed::Weather { place } => format!("Weather in {place}"),
            Feed::Issues { repo } => format!("Issues in {repo}"),
            Feed::Tool { tool, label, .. } if label.is_empty() => tool.clone(),
            Feed::Tool { label, .. } => label.clone(),
            Feed::Agents => "Agents".to_string(),
            Feed::Log { path } if path.is_empty() => "This computer's log".to_string(),
            Feed::Log { path } => cut(path.rsplit(['/', '\\']).next().unwrap_or(path), MAX_WORDS),
        }
    }

    /// Whom it is fetched from.
    pub fn source(&self) -> &str {
        match self {
            Feed::Weather { .. } => "Open-Meteo",
            Feed::Issues { .. } => "GitHub",
            Feed::Tool { tool, .. } => tool,
            Feed::Agents => "this computer",
            Feed::Log { path } if path.is_empty() => "the system's log",
            Feed::Log { path } => path,
        }
    }

    /// How often it is fetched again while the canvas is open, in seconds.
    pub fn every(&self) -> i64 {
        match self {
            Feed::Weather { .. } => 900,
            Feed::Issues { .. } | Feed::Tool { .. } => 300,
            Feed::Log { .. } | Feed::Agents => 10,
        }
    }

    /// Whether the user may hand the sheet to a brain with "Ask about
    /// this". What tools answer stays on this computer, as for watches, and
    /// so do logs and what agents work on: keys and names turn up in them.
    pub fn may_be_asked_about(&self) -> bool {
        !matches!(self, Feed::Tool { .. } | Feed::Log { .. } | Feed::Agents)
    }

    /// The page with more of the same.
    pub fn page(&self) -> Option<Page> {
        match self {
            Feed::Issues { repo } => Some(Page {
                label: "GitHub".to_string(),
                url: format!("https://github.com/{repo}/issues"),
            }),
            _ => None,
        }
    }

    /// Whether it can be fetched, before it is saved and again before it
    /// is fetched: the file may have been changed by hand.
    pub fn check(&self) -> Result<(), String> {
        let plain =
            |text: &str| text.chars().count() <= MAX_WORDS && !text.chars().any(|c| c.is_control());
        match self {
            Feed::Weather { place } if !plain(place) => {
                Err("That is not the name of a place.".to_string())
            }
            Feed::Issues { repo } if repository(repo).as_deref() != Some(repo) => {
                Err("A repository is written as owner/name.".to_string())
            }
            Feed::Log { path } if path.len() > 4096 || path.contains('\0') => {
                Err("That is not the name of a file.".to_string())
            }
            Feed::Tool { label, .. } if !plain(label) => Err("That label is too long.".to_string()),
            Feed::Tool { arguments, .. } => crate::brief::fixed_arguments(arguments)
                .map(|_| ())
                .map_err(|e| format!("The arguments: {e}")),
            _ => Ok(()),
        }
    }

    /// Everything in it that is words, for finding a mention.
    pub(super) fn words(&self) -> String {
        match self {
            Feed::Weather { place } => place.clone(),
            Feed::Issues { repo } => repo.clone(),
            Feed::Log { path } => path.clone(),
            Feed::Agents => String::new(),
            Feed::Tool {
                tool,
                arguments,
                label,
            } => format!("{tool}\n{arguments}\n{label}"),
        }
    }
}

/// "owner/name" from a repository's name or its address on GitHub.
pub fn repository(text: &str) -> Option<String> {
    let text = text.trim();
    let path = ["https://github.com/", "http://github.com/", "github.com/"]
        .iter()
        .find_map(|start| text.strip_prefix(start));
    let mut parts = path.unwrap_or(text).split('/');
    let owner = parts.next()?;
    let name = parts.next()?;
    let name = name.strip_suffix(".git").unwrap_or(name);
    if path.is_none() && parts.next().is_some() {
        return None;
    }
    let owner_ok = (1..=39).contains(&owner.len())
        && owner.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && !owner.starts_with('-');
    let name_ok = (1..=100).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !matches!(name, "." | "..");
    (owner_ok && name_ok).then(|| format!("{owner}/{name}"))
}

/// A tool that can be put on the canvas by its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Offer {
    pub label: String,
    #[serde(skip)]
    pub server: String,
    /// Its name on its server.
    #[serde(skip)]
    pub on_server: String,
    pub feed: Feed,
}

impl Offer {
    pub fn new(name: &str, server: &str, on_server: &str) -> Self {
        let label = cut(
            &capital(&format!("{} from {server}", spaced(on_server))),
            MAX_WORDS,
        );
        Self {
            feed: Feed::Tool {
                tool: name.to_string(),
                arguments: String::new(),
                label: label.clone(),
            },
            label,
            server: server.to_string(),
            on_server: on_server.to_string(),
        }
    }

    /// The ways to name it: "list recipes", "recipes", "recipes from
    /// mealie", "mealie recipes", or its full name.
    fn names(&self) -> Vec<String> {
        let whole = spaced(&self.on_server);
        let server = spaced(&self.server);
        let what = ["list ", "get ", "search ", "find ", "read ", "fetch "]
            .iter()
            .find_map(|verb| whole.strip_prefix(verb))
            .unwrap_or(&whole)
            .to_string();
        let mut names = Vec::new();
        for name in [&whole, &what] {
            names.push(name.clone());
            names.push(format!("{name} from {server}"));
            names.push(format!("{server} {name}"));
        }
        if let Feed::Tool { tool, .. } = &self.feed {
            names.push(spaced(tool));
        }
        names
    }
}

/// The one tool `wish` names, if any. A name two tools share names none.
pub fn named<'a>(wish: &str, offers: &'a [Offer]) -> Option<&'a Offer> {
    let wish = spaced(wish);
    let mut found = offers.iter().filter(|offer| offer.names().contains(&wish));
    let one = found.next()?;
    found.next().is_none().then_some(one)
}

/// "listFeed" and "list_feed" as "list feed".
fn spaced(name: &str) -> String {
    let mut out = String::new();
    let mut lower = false;
    for c in name.chars() {
        if c.is_uppercase() && lower {
            out.push(' ');
        }
        lower = c.is_lowercase() || c.is_ascii_digit();
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else {
            out.push(' ');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + chars.as_str()
    })
}

/// What was fetched, ready for its sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct Fetched {
    /// A better title than the feed's own.
    pub title: Option<String>,
    pub items: Vec<Item>,
}

/// Why nothing was fetched, and how many seconds to wait before the next
/// try when the service said so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    pub why: String,
    pub wait: Option<i64>,
}

impl From<String> for Trouble {
    fn from(why: String) -> Self {
        Self { why, wait: None }
    }
}

/// The weather at `place`: now, and the days in Open-Meteo's `answer`.
pub fn weather(answer: &Value, place: &str, system: units::System) -> Result<Fetched, String> {
    let now = crate::brief::parse_weather(answer, place)?.in_units(system);
    let scale = if now.fahrenheit { "°F" } else { "°C" };
    let degrees = |celsius: f64| {
        let shown = if now.fahrenheit {
            units::to_fahrenheit(celsius)
        } else {
            celsius
        };
        // Never "-0°".
        format!("{:.0}°", shown.round() + 0.0)
    };
    let row = |label: &str, value: String| Row {
        label: label.to_string(),
        value,
    };
    let mut items = vec![
        row(
            "Temperature",
            format!("{:.0} {scale}", now.now.round() + 0.0),
        ),
        row("Sky", capital(crate::brief::sky(now.code_now))),
    ];
    let current = &answer["current"];
    if let Some(feels) = current["apparent_temperature"].as_f64() {
        items.push(row("Feels like", degrees(feels)));
    }
    let metric = matches!(system, units::System::Metric);
    if let Some(wind) = current["wind_speed_10m"].as_f64() {
        let said = if metric {
            format!("{wind:.0} km/h")
        } else {
            format!("{:.0} mph", wind / 1.609_344)
        };
        items.push(row("Wind", said));
    }
    let mut out = vec![("Now".to_string(), Slot::Rows { items })];

    let daily = &answer["daily"];
    let number = |key: &str, day: usize| daily[key].get(day).and_then(Value::as_f64);
    let mut rows = Vec::new();
    for (n, date) in daily["time"].as_array().into_iter().flatten().enumerate() {
        let Some(date) = date
            .as_str()
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
        else {
            continue;
        };
        let name = match n {
            0 => "Today".to_string(),
            _ => date.format("%A").to_string(),
        };
        let or_none = |text: Option<String>| text.unwrap_or_default();
        rows.push(vec![
            name,
            or_none(number("weather_code", n).map(|code| capital(crate::brief::sky(code as u32)))),
            or_none(number("temperature_2m_max", n).map(&degrees)),
            or_none(number("temperature_2m_min", n).map(&degrees)),
            or_none(number("precipitation_probability_max", n).map(|c| format!("{c:.0}%"))),
        ]);
    }
    rows.truncate(MAX_LISTED);
    if !rows.is_empty() {
        let columns = ["Day", "Sky", "High", "Low", "Rain"]
            .map(str::to_string)
            .to_vec();
        out.push(("Next days".to_string(), Slot::Table { columns, rows }));
    }
    Ok(Fetched {
        title: Some(cut(&format!("Weather in {}", now.place), MAX_LABEL)),
        items: out,
    })
}

/// A repository's open issues, newest first, from GitHub's issue search.
pub fn issues(answer: &Value, now: DateTime<Local>) -> Result<Fetched, String> {
    let list = answer["items"]
        .as_array()
        .ok_or("GitHub's answer could not be read")?;
    let total = answer["total_count"].as_u64().unwrap_or(list.len() as u64);
    let opened = |issue: &Value| {
        let at = DateTime::parse_from_rfc3339(issue["created_at"].as_str()?).ok()?;
        Some(at.with_timezone(&Local))
    };
    let today = list
        .iter()
        .filter_map(opened)
        .filter(|at| (now - *at).num_hours() < 24)
        .count();
    let count = |value: f64| Slot::Metric {
        value,
        unit: Unit::Count,
        tone: Tone::Neutral,
    };
    let mut items = vec![("Open".to_string(), count(total as f64))];
    if today > 0 {
        items.push(("New in the last day".to_string(), count(today as f64)));
    }
    let rows: Vec<Vec<String>> = list
        .iter()
        .take(MAX_LISTED)
        .map(|issue| {
            vec![
                issue["number"].to_string(),
                opened(issue).map(|at| when(at, now)).unwrap_or_default(),
                line(issue["title"].as_str().unwrap_or_default(), MAX_CELL),
            ]
        })
        .collect();
    let columns = ["#", "Opened", "Issue"].map(str::to_string).to_vec();
    items.push(if rows.is_empty() {
        let text = "No open issues.".to_string();
        ("Newest".to_string(), Slot::Text { text })
    } else {
        ("Newest".to_string(), Slot::Table { columns, rows })
    });
    Ok(Fetched { title: None, items })
}

/// A tool's answer: a list of records becomes a table, one record its
/// facts, and text what it would be in an answer.
pub fn tool(result: &Value, label: &str, now: DateTime<Local>) -> Result<Fetched, String> {
    let (text, json) = crate::brief::tool_answer(result)?;
    let items = json
        .as_ref()
        .and_then(|json| parts(json, now))
        .unwrap_or_else(|| {
            let text = crate::brief::tool_text(&text);
            let text = if text.is_empty() {
                "It answered with nothing."
            } else {
                &text
            };
            compose::sheet("s_tool", label, text)
                .reading()
                .into_iter()
                .map(|(_, label, slot)| (label.to_string(), slot.clone()))
                .collect()
        });
    Ok(Fetched { title: None, items })
}

/// A log's events as a sheet.
pub fn log(label: &str, raw: Vec<logs::Raw>, now: DateTime<Local>) -> Vec<Item> {
    let events = logs::events(raw, now);
    if events.is_empty() {
        let text = "Nothing in it.".to_string();
        return vec![(label.to_string(), Slot::Text { text })];
    }
    vec![(label.to_string(), Slot::Log { events })]
}

fn parts(json: &Value, now: DateTime<Local>) -> Option<Vec<Item>> {
    match json {
        Value::Array(list) => Some(listed("Newest answer", list, now)),
        Value::Object(record) => {
            // The list a tool wraps in counts and cursors.
            let list = record
                .iter()
                .filter_map(|(key, value)| Some((key, value.as_array()?)))
                .filter(|(_, list)| list.iter().any(Value::is_object))
                .max_by_key(|(_, list)| list.len());
            if let Some((key, list)) = list {
                return Some(listed(&heading(key), list, now));
            }
            // An empty one says there is nothing.
            let mut lists = record.iter().filter(|(_, value)| value.is_array());
            if let (Some((key, Value::Array(list))), None) = (lists.next(), lists.next()) {
                return Some(listed(&heading(key), list, now));
            }
            let items: Vec<Row> = record
                .iter()
                .filter_map(|(key, value)| {
                    Some(Row {
                        label: cut(&heading(key), MAX_ROW_LABEL),
                        value: cut(&cell(value, now)?, MAX_ROW_VALUE),
                    })
                })
                .take(MAX_ROWS)
                .collect();
            (!items.is_empty()).then(|| vec![("Facts".to_string(), Slot::Rows { items })])
        }
        _ => None,
    }
}

fn listed(label: &str, list: &[Value], now: DateTime<Local>) -> Vec<Item> {
    let label = cut(label, MAX_LABEL);
    if let Some(raw) = logs::records(list, now) {
        return log(&label, raw, now);
    }
    let records: Vec<&Map<String, Value>> = list.iter().filter_map(Value::as_object).collect();
    let (columns, rows) = if records.is_empty() {
        let rows = list
            .iter()
            .filter_map(|value| Some(vec![cell(value, now)?]))
            .take(MAX_LISTED)
            .collect::<Vec<_>>();
        (vec![label.clone()], rows)
    } else {
        let shown = &records[..records.len().min(MAX_LISTED)];
        let fields = fields(shown, now);
        if let Some(events) = told(shown, &fields, now) {
            return with_rest(label, Slot::Log { events }, list.len() - shown.len());
        }
        let rows = shown
            .iter()
            .map(|record| {
                fields
                    .iter()
                    .map(|key| {
                        let value = record.get(key).and_then(|value| cell(value, now));
                        value.unwrap_or_default()
                    })
                    .collect()
            })
            .collect();
        let columns = fields
            .iter()
            .map(|key| cut(&heading(key), MAX_COLUMN))
            .collect::<Vec<_>>();
        (columns, rows)
    };
    if rows.is_empty() || columns.is_empty() {
        let text = "Nothing right now.".to_string();
        return vec![(label, Slot::Text { text })];
    }
    let left = list.len().saturating_sub(rows.len());
    with_rest(label, Slot::Table { columns, rows }, left)
}

fn with_rest(label: String, slot: Slot, left: usize) -> Vec<Item> {
    let mut out = vec![(label, slot)];
    if left > 0 {
        let text = format!("{left} more not shown.");
        out.push(("More".to_string(), Slot::Text { text }));
    }
    out
}

/// Records that each have a paragraph to say do not fit a table: they are
/// listed like a log, in their own order, with the short fields above the
/// text.
fn told(
    records: &[&Map<String, Value>],
    fields: &[String],
    now: DateTime<Local>,
) -> Option<Vec<logs::Event>> {
    let long = fields.last()?;
    let whole = |record: &Map<String, Value>| {
        let text = record.get(long)?.as_str()?;
        Some(cut(
            crate::text::clean_controls(text).trim(),
            logs::MAX_EVENT,
        ))
    };
    let total: usize = records
        .iter()
        .filter_map(|record| whole(record))
        .map(|text| text.chars().count())
        .sum();
    if total / records.len().max(1) < A_PARAGRAPH {
        return None;
    }
    let short = &fields[..fields.len() - 1];
    let moment = |record: &Map<String, Value>, key: &String| {
        let at = DateTime::parse_from_rfc3339(record.get(key)?.as_str()?).ok()?;
        Some(at.with_timezone(&Local))
    };
    let time = short
        .iter()
        .find(|key| records.iter().any(|record| moment(record, key).is_some()));
    let events = records
        .iter()
        .map(|record| {
            let about: Vec<String> = short
                .iter()
                .filter(|key| Some(*key) != time)
                .filter_map(|key| {
                    let value = record.get(key)?;
                    let said = cell(value, now)?;
                    // A bare number says nothing without its name.
                    Some(if value.is_number() {
                        format!("{} {said}", heading(key))
                    } else {
                        said
                    })
                })
                .take(3)
                .collect();
            let at = time.and_then(|key| moment(record, key));
            let (day, time) = at.map(|at| logs::when(at, now)).unwrap_or_default();
            let text = whole(record).filter(|text| !text.is_empty());
            logs::Event {
                day,
                time,
                level: logs::Level::Info,
                source: cut(&about.join(" · "), logs::MAX_EVENT_SOURCE),
                text: text.unwrap_or_else(|| "(no text)".to_string()),
                times: 1,
            }
        })
        .collect();
    Some(events)
}

/// What people look for in a record, best first; words of a key.
const TELLING: &[&[&str]] = &[
    &["id", "key", "number", "cve"],
    &["title", "name", "subject", "summary", "label"],
    &["severity", "priority", "status", "state"],
    &["description", "text", "message"],
    &["score", "cvss", "count", "amount", "price", "total", "epss"],
    &[
        "published",
        "created",
        "date",
        "due",
        "time",
        "updated",
        "modified",
    ],
    &["product", "products", "package", "project", "repository"],
];

/// The fields worth a column: ones most records have, the telling ones
/// first.
fn fields(records: &[&Map<String, Value>], now: DateTime<Local>) -> Vec<String> {
    let mut keys: Vec<&String> = Vec::new();
    for key in records.iter().flat_map(|record| record.keys()) {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    let mut ranked: Vec<(usize, &String)> = keys
        .into_iter()
        .filter(|key| {
            let told = records
                .iter()
                .filter(|record| record.get(*key).and_then(|v| cell(v, now)).is_some())
                .count();
            told * 2 >= records.len()
        })
        .map(|key| {
            let words = spaced(key);
            // "published" before "published by", and whole keys first.
            let rank = TELLING
                .iter()
                .position(|group| group.contains(&words.as_str()))
                .map(|at| at * 2)
                .or_else(|| {
                    TELLING
                        .iter()
                        .position(|group| words.split(' ').any(|w| group.contains(&w)))
                        .map(|at| at * 2 + 1)
                })
                .unwrap_or(TELLING.len() * 2);
            (rank, key)
        })
        .collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    let mut fields: Vec<String> = ranked
        .into_iter()
        .take(MAX_FIELDS)
        .map(|(_, key)| key.clone())
        .collect();
    // Long text goes last, where it may wrap without pushing the short
    // fields out of sight.
    let length = |key: &String| {
        let said = records
            .iter()
            .filter_map(|record| cell(record.get(key)?, now));
        said.map(|text| text.chars().count()).sum::<usize>() / records.len().max(1)
    };
    let longest = (0..fields.len()).max_by_key(|&n| length(&fields[n]));
    if let Some(at) = longest.filter(|&n| length(&fields[n]) > 30) {
        let key = fields.remove(at);
        fields.push(key);
    }
    fields
}

/// A value as a cell. Addresses are left out: nothing on a sheet from a
/// tool can be opened.
fn cell(value: &Value, now: DateTime<Local>) -> Option<String> {
    let said = match value {
        Value::Null => return None,
        Value::Bool(true) => "yes".to_string(),
        Value::Bool(false) => "no".to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(text) => match DateTime::parse_from_rfc3339(text) {
            Ok(at) => when(at.with_timezone(&Local), now),
            Err(_) if text.starts_with("https://") || text.starts_with("http://") => return None,
            Err(_) => line(text, MAX_FIELD),
        },
        Value::Array(list) => {
            let said: Vec<String> = list
                .iter()
                .filter(|v| !v.is_array())
                .filter_map(|v| cell(v, now))
                .take(3)
                .collect();
            let more = if list.len() > 3 { ", …" } else { "" };
            cut(&format!("{}{more}", said.join(", ")), MAX_FIELD)
        }
        Value::Object(record) => ["name", "title", "login", "label", "score", "value"]
            .iter()
            .find_map(|key| record.get(*key).filter(|v| !v.is_object() && !v.is_array()))
            .and_then(|value| cell(value, now))?,
    };
    (!said.is_empty()).then_some(said)
}

/// One line of plain text.
pub(super) fn line(text: &str, most: usize) -> String {
    let clean = crate::text::clean_controls(text);
    cut(
        &clean.split_whitespace().collect::<Vec<_>>().join(" "),
        most,
    )
}

/// "2:05 PM" today, "Dec 22" this year, "Dec 22, 2025" before.
pub(super) fn when(at: DateTime<Local>, now: DateTime<Local>) -> String {
    if at.date_naive() == now.date_naive() {
        crate::hours::time(&at)
    } else if at.year() == now.year() {
        at.format("%b %-d").to_string()
    } else {
        at.format("%b %-d, %Y").to_string()
    }
}

/// "cvss_score" as "CVSS score".
fn heading(key: &str) -> String {
    let words: Vec<String> = spaced(key)
        .split(' ')
        .map(|word| match word {
            "id" | "url" | "cve" | "cwe" | "cvss" | "epss" | "kev" | "ip" => word.to_uppercase(),
            _ => word.to_string(),
        })
        .collect();
    capital(&words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::facts;
    use chrono::TimeZone;
    use serde_json::json;

    fn noon() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 23, 12, 0, 0).unwrap()
    }

    fn checked(fetched: &Fetched) {
        facts::sheet("s_a", "T", fetched.items.clone())
            .check()
            .unwrap();
    }

    fn table(fetched: &Fetched) -> (&[String], &[Vec<String>]) {
        fetched
            .items
            .iter()
            .find_map(|(_, slot)| match slot {
                Slot::Table { columns, rows } => Some((columns.as_slice(), rows.as_slice())),
                _ => None,
            })
            .expect("a table")
    }

    fn answered(json: Value) -> Value {
        json!({"content": [{"type": "text", "text": json.to_string()}]})
    }

    #[test]
    fn a_repository_is_read_from_its_name_or_address() {
        for text in [
            "tauri-apps/tauri",
            "https://github.com/tauri-apps/tauri",
            "github.com/tauri-apps/tauri/issues/12",
            "https://github.com/tauri-apps/tauri.git",
        ] {
            assert_eq!(repository(text).as_deref(), Some("tauri-apps/tauri"));
        }
        for text in [
            "tauri",
            "a/b/c",
            "a/..",
            "a/b?x=1",
            "-a/b",
            "https://evil.test/a/b",
            "/",
        ] {
            assert_eq!(repository(text), None, "{text}");
        }
    }

    #[test]
    fn a_feed_from_a_changed_file_is_checked() {
        let tool = |arguments: &str| Feed::Tool {
            tool: "mcp_a_b".into(),
            arguments: arguments.into(),
            label: String::new(),
        };
        assert!(tool("").check().is_ok());
        assert!(tool("{\"limit\": 5}").check().is_ok());
        assert!(tool("[1]").check().is_err());
        let issues = |repo: &str| Feed::Issues { repo: repo.into() };
        assert!(issues("a/b").check().is_ok());
        assert!(issues("a/b is:closed").check().is_err());
        let place = Feed::Weather {
            place: "x".repeat(200),
        };
        assert!(place.check().is_err());
    }

    #[test]
    fn the_weather_has_now_and_the_days() {
        let answer = json!({
            "current": {"temperature_2m": -0.3, "weather_code": 3,
                        "apparent_temperature": -4.0, "wind_speed_10m": 16.1},
            "daily": {"time": ["2026-12-23", "2026-12-24"], "weather_code": [61, 0],
                      "temperature_2m_max": [4.6, 7.0], "temperature_2m_min": [-0.2, null],
                      "precipitation_probability_max": [80, 0]}
        });
        let metric = weather(&answer, "Oslo", units::System::Metric).unwrap();
        checked(&metric);
        assert_eq!(metric.title.as_deref(), Some("Weather in Oslo"));
        let (_, rows) = table(&metric);
        assert_eq!(rows[0], ["Today", "Rain", "5°", "0°", "80%"]);
        assert_eq!(rows[1], ["Thursday", "Clear", "7°", "", "0%"]);
        let Slot::Rows { items } = &metric.items[0].1 else {
            panic!()
        };
        assert_eq!(items[0].value, "0 °C");
        assert_eq!(items[3].value, "16 km/h");
        let imperial = weather(&answer, "Oslo", units::System::Imperial).unwrap();
        assert_eq!(table(&imperial).1[0][2], "40°");
        assert!(weather(&json!({}), "Oslo", units::System::Metric).is_err());
    }

    #[test]
    fn issues_are_listed_with_the_new_ones_counted() {
        let at = |hours: i64| (noon() - chrono::Duration::hours(hours)).to_rfc3339();
        let answer = json!({"total_count": 1301, "items": [
            {"number": 9, "title": "Crash\non start", "created_at": at(1),
             "user": {"login": "dana"}},
            {"number": 8, "title": "Old", "created_at": at(24 * 400), "user": null},
        ]});
        let fetched = issues(&answer, noon()).unwrap();
        checked(&fetched);
        let new = &fetched.items[1];
        assert_eq!(new.0, "New in the last day");
        assert!(matches!(new.1, Slot::Metric { value, .. } if value == 1.0));
        let (_, rows) = table(&fetched);
        assert_eq!(rows[0][2], "Crash on start");
        assert_eq!(rows[1][1], "Nov 18, 2025");
        let none = issues(&json!({"total_count": 0, "items": []}), noon()).unwrap();
        checked(&none);
        assert!(issues(&json!({"message": "no"}), noon()).is_err());
    }

    #[test]
    fn a_tools_records_become_a_table_of_the_telling_fields() {
        let answer = answered(json!({"next_cursor": "abc", "items": [
            {"url": "https://x.test", "cve_id": "CVE-2026-1", "kev": false, "zone": "z",
             "severity": "high", "title": "A hole", "cvss": {"score": 8.1},
             "published": "2026-12-22T09:00:00Z", "products": ["a", "b", "c", "d"]},
            {"cve_id": "CVE-2026-2", "severity": "low", "title": "Another",
             "cvss": {"score": 2.0}, "published": "2026-12-21T09:00:00Z", "rare": null},
        ]}));
        let fetched = tool(&answer, "New holes", noon()).unwrap();
        checked(&fetched);
        let (columns, rows) = table(&fetched);
        assert_eq!(
            columns,
            ["CVE ID", "Title", "Severity", "CVSS", "Published"]
        );
        assert_eq!(rows[0][3], "8.1");
        assert_eq!(rows[1][0], "CVE-2026-2");
    }

    #[test]
    fn records_with_a_paragraph_are_listed_like_a_log() {
        let entry = |n: usize| {
            json!({"cve": format!("CVE-2026-{n}"), "score": 8.4, "kev": null,
                   "published": "2026-12-22T18:00:00Z", "description": "word ".repeat(200)})
        };
        let answer = answered(json!({"entries": [entry(2), entry(1)], "attribution": ["x"]}));
        let fetched = tool(&answer, "New holes", noon()).unwrap();
        checked(&fetched);
        let (label, Slot::Log { events }) = &fetched.items[0] else {
            panic!("{fetched:?}")
        };
        assert_eq!(label, "Entries");
        assert_eq!(events[0].source, "CVE-2026-2 · Score 8.4");
        assert_eq!(events[0].day, "Yesterday");
        assert_eq!(events.len(), 2);
    }

    #[test]
    fn any_answer_of_a_tool_makes_a_whole_sheet() {
        let many: Vec<Value> = (0..200)
            .map(|n| json!({"name": "x".repeat(500), "n": n}))
            .collect();
        for json in [
            json!([]),
            json!({"items": []}),
            json!({}),
            json!(["one", "two"]),
            json!([[1], null]),
            json!([{"a": null}]),
            json!({"open": true, "count": 3, "nested": {"x": {}}}),
            json!(many),
        ] {
            checked(&tool(&answered(json), "Things", noon()).unwrap());
        }
        let text = |text: &str| json!({"content": [{"type": "text", "text": text}]});
        for words in ["", "All quiet.", "| a | b |\n|---|---|\n| 1 | 2 |"] {
            checked(&tool(&text(words), "Things", noon()).unwrap());
        }
        let failed =
            json!({"isError": true, "content": [{"type": "text", "text": "rate limited"}]});
        assert!(tool(&failed, "Things", noon())
            .unwrap_err()
            .contains("rate limited"));
    }

    #[test]
    fn a_tool_is_named_in_words_unless_two_share_the_name() {
        let offers = [
            Offer::new("mcp_cve_list_feed", "cve", "list_feed"),
            Offer::new("mcp_mealie_listRecipes", "mealie", "listRecipes"),
            Offer::new("mcp_cook_list_recipes", "cook", "list_recipes"),
        ];
        assert_eq!(offers[0].label, "List feed from cve");
        for text in [
            "cve feed",
            "list feed",
            "the feed",
            "mcp_cve_list_feed",
            "feed from cve",
        ] {
            let found = named(text.trim_start_matches("the "), &offers);
            assert_eq!(found, Some(&offers[0]), "{text}");
        }
        assert_eq!(named("recipes", &offers), None);
        assert_eq!(named("recipes from cook", &offers), Some(&offers[2]));
        assert_eq!(named("a feed of news", &offers), None);
    }
}
