//! Logs as events: the system journal, a program's log file, or a tool's
//! list of events, each read into the same few things a person looks for.
//! When it was, how bad it is, who says so, and what happened.
//!
//! Lines are what programs wrote, sometimes with words from strangers in
//! them. They are shown as plain text and never go to a brain.

use chrono::{DateTime, Datelike, Local, NaiveDateTime, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::cut;

/// The most events on a sheet.
pub const MAX_EVENTS: usize = 200;
/// The longest an event's text gets.
pub const MAX_EVENT: usize = 600;
pub const MAX_EVENT_SOURCE: usize = 48;
/// The longest day or time.
pub const MAX_WHEN: usize = 32;
/// How many times one event can say it happened.
pub const MAX_TIMES: u32 = 100_000;

/// How bad an event is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Debug,
    #[default]
    Info,
    Warning,
    Error,
}

impl Level {
    fn read(word: &str) -> Option<Self> {
        let word = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        Some(match word.to_ascii_lowercase().as_str() {
            "trace" | "debug" | "dbg" | "verbose" => Level::Debug,
            "info" | "notice" | "information" => Level::Info,
            "warn" | "warning" | "wrn" => Level::Warning,
            "error" | "err" | "fatal" | "critical" | "crit" | "panic" | "alert" | "emerg"
            | "severe" => Level::Error,
            _ => return None,
        })
    }

    pub fn word(self) -> &'static str {
        match self {
            Level::Debug => "Debug",
            Level::Info => "Info",
            Level::Warning => "Warning",
            Level::Error => "Error",
        }
    }
}

/// One event on a sheet, newest first. `day` and `time` are as the user
/// writes them, and empty when the log does not say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    #[serde(default)]
    pub day: String,
    #[serde(default)]
    pub time: String,
    #[serde(default)]
    pub level: Level,
    #[serde(default)]
    pub source: String,
    pub text: String,
    /// How often it was said in a row.
    #[serde(default = "once")]
    pub times: u32,
}

fn once() -> u32 {
    1
}

/// An event as it was read, before it is worded for the sheet.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Raw {
    pub at: Option<DateTime<Local>>,
    pub level: Level,
    pub source: String,
    pub text: String,
}

/// `raw` (oldest first) as a sheet shows it: newest first, with the same
/// thing said over and over as one event.
pub fn events(raw: Vec<Raw>, now: DateTime<Local>) -> Vec<Event> {
    let mut out: Vec<Event> = Vec::new();
    for raw in raw.into_iter().rev() {
        let text = tidy(&raw.text, MAX_EVENT);
        if text.is_empty() {
            continue;
        }
        let source = tidy(&raw.source.replace('\n', " "), MAX_EVENT_SOURCE);
        if let Some(last) = out.last_mut() {
            if last.text == text && last.source == source && last.level == raw.level {
                last.times = (last.times + 1).min(MAX_TIMES);
                continue;
            }
        }
        if out.len() == MAX_EVENTS {
            break;
        }
        let (day, time) = raw.at.map(|at| when(at, now)).unwrap_or_default();
        out.push(Event {
            day,
            time,
            level: raw.level,
            source,
            text,
            times: 1,
        });
    }
    out
}

/// The day and the time of `at`, as an event shows them.
pub(super) fn when(at: DateTime<Local>, now: DateTime<Local>) -> (String, String) {
    (day(at, now), crate::hours::time(&at))
}

fn day(at: DateTime<Local>, now: DateTime<Local>) -> String {
    let (day, today) = (at.date_naive(), now.date_naive());
    if day == today {
        "Today".to_string()
    } else if Some(day) == today.pred_opt() {
        "Yesterday".to_string()
    } else if day.year() == today.year() {
        at.format("%A, %B %-d").to_string()
    } else {
        at.format("%B %-d, %Y").to_string()
    }
}

/// Plain text without terminal colors and control characters; lines stay.
fn tidy(text: &str, most: usize) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // ESC [ ... letter, a terminal's color.
            if chars.next_if_eq(&'[').is_some() {
                while chars.next_if(|c| !c.is_ascii_alphabetic()).is_some() {}
                chars.next();
            }
            continue;
        }
        plain.push(if c == '\t' { ' ' } else { c });
    }
    cut(crate::text::clean_controls(&plain).trim(), most)
}

/// The system journal, from `journalctl --output=json`: one JSON object on
/// each line, oldest first.
pub fn journal(text: &str) -> Vec<Raw> {
    text.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|entry| {
            let field = |name: &str| entry[name].as_str().map(str::to_string);
            // What is not plain text comes as a list of bytes.
            let text = field("MESSAGE").or_else(|| {
                let bytes: Option<Vec<u8>> = entry["MESSAGE"]
                    .as_array()?
                    .iter()
                    .map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok()))
                    .collect();
                Some(String::from_utf8_lossy(&bytes?).into_owned())
            })?;
            let at = field("__REALTIME_TIMESTAMP")
                .and_then(|at| at.parse().ok())
                .and_then(DateTime::from_timestamp_micros)
                .map(|at| at.with_timezone(&Local));
            let level = match field("PRIORITY").as_deref() {
                Some("0" | "1" | "2" | "3") => Level::Error,
                Some("4") => Level::Warning,
                Some("7") => Level::Debug,
                _ => Level::Info,
            };
            let source = field("SYSLOG_IDENTIFIER")
                .or_else(|| field("_COMM"))
                .unwrap_or_default();
            Some(Raw {
                at,
                level,
                source,
                text,
            })
        })
        .collect()
}

/// A log file's lines, oldest first. Lines without a time that follow one
/// with a time belong to it, such as where a program crashed.
pub fn lines(text: &str, now: DateTime<Local>) -> Vec<Raw> {
    let mut out: Vec<Raw> = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let raw = record(line, now).unwrap_or_else(|| written(line, now));
        match out.last_mut() {
            Some(last) if raw.at.is_none() && last.at.is_some() => {
                if last.text.len() < MAX_EVENT * 4 {
                    last.text.push('\n');
                    last.text.push_str(line.trim_end());
                }
                last.level = last.level.max(raw.level);
            }
            _ => out.push(raw),
        }
    }
    out
}

/// Whether `text` is a log: most of its lines start with a time.
pub fn is_log(text: &str, now: DateTime<Local>) -> bool {
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .take(50)
        .collect();
    let timed = lines
        .iter()
        .filter(|line| starts_with_time(line, now).is_some())
        .count();
    lines.len() >= 3 && timed * 2 > lines.len()
}

/// One line of a log that writes JSON.
fn record(line: &str, now: DateTime<Local>) -> Option<Raw> {
    if !line.trim_start().starts_with('{') {
        return None;
    }
    raw_record(&serde_json::from_str(line).ok()?, now)
}

const TIME_KEYS: &[&str] = &[
    "time",
    "timestamp",
    "@timestamp",
    "ts",
    "at",
    "date",
    "created_at",
];
const LEVEL_KEYS: &[&str] = &["level", "severity", "lvl", "priority"];
const TEXT_KEYS: &[&str] = &["message", "msg", "event", "text"];
const SOURCE_KEYS: &[&str] = &[
    "source",
    "logger",
    "service",
    "target",
    "component",
    "host",
    "name",
];

/// An event from a record with a level and a message.
fn raw_record(record: &Value, now: DateTime<Local>) -> Option<Raw> {
    let text_of = |keys: &[&str]| {
        keys.iter()
            .find_map(|key| record.get(key)?.as_str().map(str::to_string))
    };
    let at = TIME_KEYS.iter().find_map(|key| match record.get(key)? {
        Value::String(text) => starts_with_time(text, now).map(|(at, _)| at),
        Value::Number(n) => {
            let n = n.as_f64()?;
            // Seconds, or milliseconds.
            let seconds = if n > 1e11 { n / 1000.0 } else { n };
            Some(DateTime::from_timestamp(seconds as i64, 0)?.with_timezone(&Local))
        }
        _ => None,
    });
    let level = text_of(LEVEL_KEYS).and_then(|level| Level::read(&level));
    let text = text_of(TEXT_KEYS)?;
    (at.is_some() || level.is_some()).then(|| Raw {
        at,
        level: level.unwrap_or_default(),
        source: text_of(SOURCE_KEYS).unwrap_or_default(),
        text,
    })
}

/// The events in a tool's list, oldest first, when each record is one: it
/// has a time, a level and a message.
pub fn records(list: &[Value], now: DateTime<Local>) -> Option<Vec<Raw>> {
    let mut out: Vec<Raw> = list
        .iter()
        .map(|record| {
            let leveled = LEVEL_KEYS.iter().any(|key| record.get(key).is_some());
            raw_record(record, now).filter(|raw| leveled && raw.at.is_some())
        })
        .collect::<Option<_>>()?;
    out.sort_by_key(|raw| raw.at);
    (!out.is_empty()).then_some(out)
}

/// One written line: its time, how bad it is, who says it, and the rest.
fn written(line: &str, now: DateTime<Local>) -> Raw {
    let (at, rest) = match starts_with_time(line, now) {
        Some((at, rest)) => (Some(at), rest),
        None => (None, line),
    };
    let mut rest = rest.trim_start_matches([' ', '\t', ':', '-', '|']);
    let mut level = None;
    let mut source = String::new();
    // "dana-laptop kernel: ..." and "myapp[123]: ...", as syslog writes
    // them; the computer's name says nothing here. After another way of
    // writing the time it can be a sentence: "Connection failed: timeout".
    let syslog = line.trim_start().starts_with(|c: char| c.is_alphabetic());
    if at.is_some() {
        let mut words = rest.splitn(3, ' ');
        if let (Some(host), Some(program), Some(said)) = (words.next(), words.next(), words.next())
        {
            let name = program.strip_suffix(':').filter(|p| !p.is_empty());
            if let Some(name) = name.filter(|name| syslog || name.ends_with(']')) {
                if Level::read(name).is_none() && Level::read(host).is_none() {
                    source = name.split('[').next().unwrap_or(name).to_string();
                    rest = said;
                }
            }
        }
    }
    // "[2026-12-23T18:00:00Z INFO app::net] ready"
    let opened = rest.trim_start_matches(|c: char| c == '[' || c.is_whitespace());
    let first = opened.split_whitespace().next().unwrap_or_default();
    if let Some(found) = Level::read(first).filter(|_| {
        let bare = first.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        // "error" may start a sentence; "ERROR", "error:" and "[error]"
        // are levels.
        bare.chars().all(|c| !c.is_lowercase()) || bare.len() < first.len() || rest != opened
    }) {
        level = Some(found);
        rest = opened[first.len()..].trim_start_matches([' ', '\t', ':', ']', '|', '-']);
    } else {
        // Further in, only as a word that stands out.
        level = level.or_else(|| {
            rest.split_whitespace().take(6).find_map(|word| {
                let bare = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
                let loud = bare.len() > 2 && bare.chars().all(|c| c.is_ascii_uppercase());
                let boxed = word.starts_with('[') && word.ends_with(']');
                Level::read(word).filter(|_| loud || boxed)
            })
        });
    }
    let level = level.unwrap_or_else(|| {
        let lower = rest.to_lowercase();
        let starts = |words: &[&str]| words.iter().any(|word| lower.starts_with(word));
        if starts(&["error:", "error[", "fatal:", "panic:", "traceback "])
            || lower.contains(" panicked at ")
        {
            Level::Error
        } else if starts(&["warning:", "warn:"]) {
            Level::Warning
        } else {
            Level::Info
        }
    });
    Raw {
        at,
        level,
        source,
        text: rest.to_string(),
    }
}

/// The time a line starts with, and what follows it.
fn starts_with_time<'a>(line: &'a str, now: DateTime<Local>) -> Option<(DateTime<Local>, &'a str)> {
    let line = line.trim_start().trim_start_matches(['[', '(']);
    let ends = |text: &'a str| text.trim_start_matches([']', ')']);
    let local = |at: NaiveDateTime| Local.from_local_datetime(&at).earliest();

    // One word: "2026-12-23T18:54:12.123Z", with a zone or without.
    let word = line
        .split(|c: char| c.is_whitespace() || matches!(c, ']' | ')'))
        .next()?;
    if let Ok(at) = DateTime::parse_from_rfc3339(word) {
        return Some((at.with_timezone(&Local), ends(&line[word.len()..])));
    }
    if let Ok(at) = NaiveDateTime::parse_from_str(word, "%Y-%m-%dT%H:%M:%S%.f") {
        return Some((local(at)?, ends(&line[word.len()..])));
    }
    // "2026-12-23 18:54:12,123" and "2026/12/23 18:54:12".
    let digits = line.as_bytes();
    if digits.len() >= 19 && digits[..4].iter().all(u8::is_ascii_digit) && line.is_char_boundary(19)
    {
        let (start, rest) = line.split_at(19);
        let start = start.replace('/', "-");
        if let Ok(at) = NaiveDateTime::parse_from_str(&start, "%Y-%m-%d %H:%M:%S") {
            let fraction =
                rest.trim_start_matches(|c: char| matches!(c, '.' | ',') || c.is_ascii_digit());
            let zone = fraction.trim_start();
            let (word, after) = zone.split_once([' ', ']']).unwrap_or((zone, ""));
            if matches!(word, "Z" | "UTC" | "+0000" | "+00:00") {
                return Some((at.and_utc().with_timezone(&Local), ends(after)));
            }
            return Some((local(at)?, ends(fraction)));
        }
    }
    // "Dec 23 18:54:12", as syslog writes it, without a year.
    if line.len() >= 15 && line.is_char_boundary(15) {
        let (start, rest) = line.split_at(15);
        for year in [now.year(), now.year() - 1] {
            let dated = format!("{year} {start}");
            if let Ok(at) = NaiveDateTime::parse_from_str(&dated, "%Y %b %e %H:%M:%S") {
                let at = local(at)?;
                if at <= now + chrono::Duration::days(1) {
                    return Some((at, ends(rest)));
                }
            }
        }
    }
    // "18:54:12", today.
    if line.len() >= 8 && line.is_char_boundary(8) {
        let (start, rest) = line.split_at(8);
        if let Ok(at) = NaiveTime::parse_from_str(start, "%H:%M:%S") {
            let rest =
                rest.trim_start_matches(|c: char| matches!(c, '.' | ',') || c.is_ascii_digit());
            return Some((local(now.date_naive().and_time(at))?, ends(rest)));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn now() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 23, 20, 0, 0).unwrap()
    }

    fn one(line: &str) -> Raw {
        let mut raw = lines(line, now());
        assert_eq!(raw.len(), 1, "{line}");
        raw.remove(0)
    }

    #[test]
    fn the_usual_ways_to_write_a_line_are_read() {
        let at = Local.with_ymd_and_hms(2026, 12, 23, 18, 54, 12).unwrap();
        for (line, level, source, text) in [
            (
                "2026-12-23 18:54:12,123 ERROR disk is full",
                Level::Error,
                "",
                "disk is full",
            ),
            (
                "[2026-12-23 18:54:12] [warn] slow",
                Level::Warning,
                "",
                "slow",
            ),
            ("2026/12/23 18:54:12 started", Level::Info, "", "started"),
            (
                "Dec 23 18:54:12 laptop sshd[812]: Failed password",
                Level::Info,
                "sshd",
                "Failed password",
            ),
            (
                "Dec 23 18:54:12 laptop kernel: error: bad block",
                Level::Error,
                "kernel",
                "bad block",
            ),
            ("18:54:12 INFO ready", Level::Info, "", "ready"),
            ("2026-12-23T18:54:12 DEBUG: tick", Level::Debug, "", "tick"),
            (
                "2026-12-23 18:54:12 main WARN low memory",
                Level::Warning,
                "",
                "main WARN low memory",
            ),
            (
                "2026-12-23 18:54:12 error handling improved",
                Level::Info,
                "",
                "error handling improved",
            ),
        ] {
            let raw = one(line);
            assert_eq!(raw.at, Some(at), "{line}");
            assert_eq!(
                (raw.level, raw.source.as_str(), raw.text.as_str()),
                (level, source, text),
                "{line}"
            );
        }
        let utc = one("2026-12-23T18:54:12.5Z  WARN app::net: gone");
        assert_eq!(utc.at.unwrap().timestamp(), 1_798_052_052);
        assert_eq!(
            (utc.level, utc.text.as_str()),
            (Level::Warning, "app::net: gone")
        );
        let json = one(r#"{"ts": 1798052052, "level": "error", "msg": "no", "logger": "db"}"#);
        assert_eq!((json.level, json.source.as_str()), (Level::Error, "db"));
        assert_eq!(json.at.unwrap().timestamp(), 1_798_052_052);
        // A date without a year is never far in the future.
        assert_eq!(one("Dec 30 10:00:00 a b: c").at.unwrap().year(), 2025);
        assert_eq!(one("Größe unbekannt").text, "Größe unbekannt");
    }

    #[test]
    fn a_crash_stays_with_its_line_and_repeats_are_counted() {
        let text = "2026-12-22 23:59:59 ERROR it broke\n  at main.rs:3\n  at lib.rs:9\n\
                    2026-12-23 08:00:00 tick\n2026-12-23 08:00:01 tick\n2026-12-23 08:00:02 tick\n";
        let events = events(lines(text, now()), now());
        assert_eq!(events.len(), 2);
        assert_eq!((events[0].times, events[0].day.as_str()), (3, "Today"));
        assert_eq!(events[1].day, "Yesterday");
        assert_eq!(events[1].text, "it broke\n  at main.rs:3\n  at lib.rs:9");
    }

    #[test]
    fn the_journal_is_read_with_its_levels() {
        let text = [
            json!({"MESSAGE": "Started a thing", "PRIORITY": "6", "SYSLOG_IDENTIFIER": "systemd",
                   "__REALTIME_TIMESTAMP": "1798052052000000"}),
            json!({"MESSAGE": [104, 105, 255], "PRIORITY": "3", "_COMM": "app"}),
            json!({"PRIORITY": "3"}),
        ]
        .map(|line| line.to_string())
        .join("\n");
        let raw = journal(&format!("{text}\nnot json"));
        assert_eq!(raw.len(), 2);
        assert_eq!(raw[0].source, "systemd");
        assert_eq!(
            (raw[1].level, raw[1].source.as_str()),
            (Level::Error, "app")
        );
    }

    #[test]
    fn colors_and_floods_do_not_get_through() {
        let raw = Raw {
            text: "\u{1b}[31mred\u{1b}[0m\u{7} words".to_string(),
            ..Raw::default()
        };
        assert_eq!(events(vec![raw], now())[0].text, "red words");
        let many = (0..1000).map(|n| Raw {
            text: format!("{n} {}", "x".repeat(5000)),
            source: "s".repeat(500),
            ..Raw::default()
        });
        let shown = events(many.collect(), now());
        assert_eq!(shown.len(), MAX_EVENTS);
        assert!(shown[0].text.starts_with("999 "));
        assert_eq!(shown[0].text.chars().count(), MAX_EVENT);
    }

    #[test]
    fn a_log_is_told_from_other_text() {
        let log = "2026-12-23 08:00:00 a\n  more\n2026-12-23 08:00:01 b\n2026-12-23 08:00:02 c";
        assert!(is_log(log, now()));
        assert!(!is_log(
            "# Plan\n\n- [ ] one\n- [ ] two\n- [ ] three",
            now()
        ));
        assert!(records(
            &[json!({"title": "a", "created_at": "2026-12-23T08:00:00Z"})],
            now()
        )
        .is_none());
        let event = json!({"time": "2026-12-23T08:00:00Z", "severity": "warning", "message": "hm"});
        assert_eq!(records(&[event], now()).unwrap()[0].level, Level::Warning);
    }

    #[test]
    fn a_sentence_is_not_taken_for_a_program() {
        let one = |line: &str| written(line, now());
        let raw = one("2026-12-23 08:00:00 Connection failed: timeout");
        assert_eq!(
            (raw.source.as_str(), raw.text.as_str()),
            ("", "Connection failed: timeout")
        );
        let raw = one("2026-12-23T08:00:00Z box app[12]: ready");
        assert_eq!((raw.source.as_str(), raw.text.as_str()), ("app", "ready"));
        let raw = one("Dec 23 08:00:00 box kernel: up");
        assert_eq!((raw.source.as_str(), raw.text.as_str()), ("kernel", "up"));
        let raw = one("2026-12-23 08:00:00 [ ERROR ] gone");
        assert_eq!((raw.level, raw.text.as_str()), (Level::Error, "gone"));
        one("2026-12-23 08:00:00 [\u{3000}ERROR\u{65e5}\u{672c}");
    }
}
