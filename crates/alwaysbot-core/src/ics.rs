//! Today's events from iCalendar (.ics) text: a single file, a folder of
//! them (as vdirsyncer and khal keep them), or what a calendar's private
//! link returns.
//!
//! Repeating events are expanded with their own rule (RRULE, EXDATE,
//! RDATE, and changed or canceled single days by RECURRENCE-ID), in the
//! event's own time zone, so daylight saving time and events made in
//! another zone land at the right hour on this computer's clock.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use rrule::{RRule, Tz, Unvalidated};

use crate::brief::Event;

/// Largest .ics file read, in bytes.
pub const MAX_FILE: u64 = 32 * 1024 * 1024;
/// Most .ics files read from one folder.
pub const MAX_FILES: usize = 50_000;
/// How deep a folder is searched for .ics files.
const MAX_DEPTH: usize = 4;
/// Most instances of one repeating event looked at for one day.
const MAX_INSTANCES: u16 = 50;

/// A date or time as written in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum When {
    /// All day (VALUE=DATE).
    Date(NaiveDate),
    /// No zone: the same clock time wherever you are.
    Floating(NaiveDateTime),
    Utc(NaiveDateTime),
    Zoned(NaiveDateTime, chrono_tz::Tz),
}

impl When {
    /// The moment, with floating times on `zone`'s clock.
    fn at(self, zone: Tz) -> Option<DateTime<Tz>> {
        match self {
            When::Date(date) => zone
                .from_local_datetime(&date.and_time(NaiveTime::MIN))
                .earliest(),
            When::Floating(time) => zone.from_local_datetime(&time).earliest(),
            When::Utc(time) => Some(Tz::UTC.from_utc_datetime(&time)),
            When::Zoned(time, tz) => {
                let tz = Tz::Tz(tz);
                // A time inside a skipped hour moves past it.
                tz.from_local_datetime(&time).earliest().or_else(|| {
                    tz.from_local_datetime(&(time + Duration::hours(1)))
                        .earliest()
                })
            }
        }
    }

    fn date(self) -> Option<NaiveDate> {
        match self {
            When::Date(date) => Some(date),
            _ => None,
        }
    }
}

/// One VEVENT, as read.
#[derive(Debug, Clone, Default)]
struct Raw {
    uid: String,
    summary: String,
    location: Option<String>,
    start: Option<When>,
    end: Option<When>,
    duration: Option<Duration>,
    rrule: Option<String>,
    exdates: Vec<When>,
    rdates: Vec<When>,
    recurrence_id: Option<When>,
    canceled: bool,
}

/// Parses every VEVENT in `text`. Broken lines are skipped.
fn parse(text: &str) -> Vec<Raw> {
    let mut events = Vec::new();
    let mut current: Option<Raw> = None;
    // Components inside an event (alarms) whose lines are not the event's.
    let mut nested = 0usize;
    for line in unfold(text) {
        let Some((name, params, value)) = split_line(&line) else {
            continue;
        };
        match name.as_str() {
            "BEGIN" if value.eq_ignore_ascii_case("VEVENT") && current.is_none() => {
                current = Some(Raw::default());
                nested = 0;
                continue;
            }
            "BEGIN" if current.is_some() => {
                nested += 1;
                continue;
            }
            "END" if current.is_some() && nested > 0 => {
                nested -= 1;
                continue;
            }
            "END" if value.eq_ignore_ascii_case("VEVENT") => {
                if let Some(event) = current.take() {
                    if event.start.is_some() {
                        events.push(event);
                    }
                }
                continue;
            }
            _ => {}
        }
        let Some(event) = current.as_mut() else {
            continue;
        };
        if nested > 0 {
            continue;
        }
        match name.as_str() {
            "UID" => event.uid = value.trim().to_string(),
            "SUMMARY" => event.summary = unescape(&value),
            "LOCATION" => {
                let place = unescape(&value);
                event.location = (!place.is_empty()).then_some(place);
            }
            "DTSTART" => event.start = when(&params, &value),
            "DTEND" => event.end = when(&params, &value),
            "DURATION" => event.duration = duration(&value),
            "RRULE" => event.rrule = Some(value.trim().to_string()),
            "EXDATE" => event.exdates.extend(whens(&params, &value)),
            "RDATE" => event.rdates.extend(whens(&params, &value)),
            "RECURRENCE-ID" => event.recurrence_id = when(&params, &value),
            "STATUS" => event.canceled = value.trim().eq_ignore_ascii_case("CANCELLED"),
            _ => {}
        }
    }
    events
}

/// Joins folded lines (a line break followed by a space or tab).
fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        match raw.strip_prefix([' ', '\t']) {
            Some(rest) if !lines.is_empty() => lines.last_mut().expect("one").push_str(rest),
            _ => lines.push(raw.to_string()),
        }
    }
    lines
}

/// "DTSTART;TZID=Europe/Berlin:20261213T090000" into its name (upper
/// case), parameters (names upper case) and value.
fn split_line(line: &str) -> Option<(String, BTreeMap<String, String>, String)> {
    // The first colon outside quotes ends the name and parameters.
    let mut quoted = false;
    let mut colon = None;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = head.split(';');
    let name = parts.next()?.trim().to_ascii_uppercase();
    if name.is_empty() {
        return None;
    }
    let mut params = BTreeMap::new();
    for part in parts {
        if let Some((key, val)) = part.split_once('=') {
            params.insert(
                key.trim().to_ascii_uppercase(),
                val.trim().trim_matches('"').to_string(),
            );
        }
    }
    Some((name, params, value.to_string()))
}

/// iCalendar text into one plain line.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push(' '),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn whens(params: &BTreeMap<String, String>, value: &str) -> Vec<When> {
    value
        .split(',')
        .filter_map(|one| when(params, one))
        .collect()
}

fn when(params: &BTreeMap<String, String>, value: &str) -> Option<When> {
    let value = value.trim();
    let is_date = params
        .get("VALUE")
        .is_some_and(|v| v.eq_ignore_ascii_case("DATE"))
        || (value.len() == 8 && value.bytes().all(|b| b.is_ascii_digit()));
    if is_date {
        return NaiveDate::parse_from_str(value.get(..8)?, "%Y%m%d")
            .ok()
            .map(When::Date);
    }
    if let Some(utc) = value.strip_suffix(['Z', 'z']) {
        return parse_datetime(utc).map(When::Utc);
    }
    let time = parse_datetime(value)?;
    match params.get("TZID") {
        Some(name) => Some(match zone_named(name) {
            Some(tz) => When::Zoned(time, tz),
            None => When::Floating(time),
        }),
        None => Some(When::Floating(time)),
    }
}

fn parse_datetime(text: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(text, "%Y%m%dT%H%M%S")
        .or_else(|_| NaiveDateTime::parse_from_str(text, "%Y%m%dT%H%M"))
        .ok()
}

/// "P1D", "PT1H30M", "-PT15M", "P2W".
fn duration(text: &str) -> Option<Duration> {
    let text = text.trim();
    let (negative, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let text = text.strip_prefix(['P', 'p'])?;
    let mut total = Duration::zero();
    let mut number = String::new();
    let mut in_time = false;
    for c in text.chars() {
        match c.to_ascii_uppercase() {
            'T' => in_time = true,
            d if d.is_ascii_digit() => number.push(d),
            unit => {
                let n: i64 = number.parse().ok()?;
                number.clear();
                total += match (unit, in_time) {
                    ('W', false) => Duration::weeks(n),
                    ('D', false) => Duration::days(n),
                    ('H', true) => Duration::hours(n),
                    ('M', true) => Duration::minutes(n),
                    ('S', true) => Duration::seconds(n),
                    _ => return None,
                };
            }
        }
    }
    if !number.is_empty() {
        return None;
    }
    Some(if negative { -total } else { total })
}

/// A time zone by the name in the file: an IANA name, one with a prefix
/// such as "/mozilla.org/20050126_1/Europe/Berlin", or a Windows name as
/// Outlook and Exchange write them.
fn zone_named(name: &str) -> Option<chrono_tz::Tz> {
    let name = name.trim().trim_matches('"');
    if let Ok(tz) = chrono_tz::Tz::from_str(name) {
        return Some(tz);
    }
    let parts: Vec<&str> = name.split('/').filter(|p| !p.is_empty()).collect();
    for take in [3, 2, 1] {
        if parts.len() >= take {
            let tail = parts[parts.len() - take..].join("/");
            if let Ok(tz) = chrono_tz::Tz::from_str(&tail) {
                return Some(tz);
            }
        }
    }
    let windows = WINDOWS_ZONES
        .iter()
        .find(|(windows, _)| windows.eq_ignore_ascii_case(name))?;
    chrono_tz::Tz::from_str(windows.1).ok()
}

/// The Windows time zone names seen most, with their IANA zone.
const WINDOWS_ZONES: &[(&str, &str)] = &[
    ("Dateline Standard Time", "Etc/GMT+12"),
    ("Hawaiian Standard Time", "Pacific/Honolulu"),
    ("Alaskan Standard Time", "America/Anchorage"),
    ("Pacific Standard Time", "America/Los_Angeles"),
    ("Pacific Standard Time (Mexico)", "America/Tijuana"),
    ("US Mountain Standard Time", "America/Phoenix"),
    ("Mountain Standard Time", "America/Denver"),
    ("Central America Standard Time", "America/Guatemala"),
    ("Central Standard Time", "America/Chicago"),
    ("Central Standard Time (Mexico)", "America/Mexico_City"),
    ("Canada Central Standard Time", "America/Regina"),
    ("SA Pacific Standard Time", "America/Bogota"),
    ("Eastern Standard Time", "America/New_York"),
    ("US Eastern Standard Time", "America/Indianapolis"),
    ("Atlantic Standard Time", "America/Halifax"),
    ("Newfoundland Standard Time", "America/St_Johns"),
    ("E. South America Standard Time", "America/Sao_Paulo"),
    ("Argentina Standard Time", "America/Buenos_Aires"),
    ("UTC", "Etc/UTC"),
    ("GMT Standard Time", "Europe/London"),
    ("Greenwich Standard Time", "Atlantic/Reykjavik"),
    ("W. Europe Standard Time", "Europe/Berlin"),
    ("Central Europe Standard Time", "Europe/Budapest"),
    ("Romance Standard Time", "Europe/Paris"),
    ("Central European Standard Time", "Europe/Warsaw"),
    ("W. Central Africa Standard Time", "Africa/Lagos"),
    ("GTB Standard Time", "Europe/Bucharest"),
    ("FLE Standard Time", "Europe/Kiev"),
    ("E. Europe Standard Time", "Europe/Chisinau"),
    ("Israel Standard Time", "Asia/Jerusalem"),
    ("South Africa Standard Time", "Africa/Johannesburg"),
    ("Egypt Standard Time", "Africa/Cairo"),
    ("Turkey Standard Time", "Europe/Istanbul"),
    ("Russian Standard Time", "Europe/Moscow"),
    ("Arabian Standard Time", "Asia/Dubai"),
    ("Arab Standard Time", "Asia/Riyadh"),
    ("Iran Standard Time", "Asia/Tehran"),
    ("Pakistan Standard Time", "Asia/Karachi"),
    ("India Standard Time", "Asia/Calcutta"),
    ("Nepal Standard Time", "Asia/Katmandu"),
    ("Bangladesh Standard Time", "Asia/Dhaka"),
    ("SE Asia Standard Time", "Asia/Bangkok"),
    ("China Standard Time", "Asia/Shanghai"),
    ("Singapore Standard Time", "Asia/Singapore"),
    ("Taipei Standard Time", "Asia/Taipei"),
    ("W. Australia Standard Time", "Australia/Perth"),
    ("Tokyo Standard Time", "Asia/Tokyo"),
    ("Korea Standard Time", "Asia/Seoul"),
    ("Cen. Australia Standard Time", "Australia/Adelaide"),
    ("AUS Central Standard Time", "Australia/Darwin"),
    ("E. Australia Standard Time", "Australia/Brisbane"),
    ("AUS Eastern Standard Time", "Australia/Sydney"),
    ("Tasmania Standard Time", "Australia/Hobart"),
    ("New Zealand Standard Time", "Pacific/Auckland"),
];

/// The day from midnight to midnight on `zone`'s clock.
fn day_bounds(day: NaiveDate, zone: Tz) -> Option<(DateTime<Tz>, DateTime<Tz>)> {
    let start = zone
        .from_local_datetime(&day.and_time(NaiveTime::MIN))
        .earliest()?;
    let end = zone
        .from_local_datetime(&(day + Duration::days(1)).and_time(NaiveTime::MIN))
        .earliest()?;
    Some((start, end))
}

/// The RRULE without UNTIL, and UNTIL on its own: the rule library refuses
/// UNTIL values real calendars write (a date with a timed start, a zone
/// other than the start's), so the end is applied here.
fn split_until(rule: &str) -> (String, Option<When>) {
    let mut until = None;
    let kept: Vec<&str> = rule
        .trim()
        .trim_start_matches("RRULE:")
        .split(';')
        .filter(|part| {
            if let Some(value) = part
                .split_once('=')
                .filter(|(k, _)| k.trim().eq_ignore_ascii_case("UNTIL"))
                .map(|(_, v)| v)
            {
                until = when(&BTreeMap::new(), value);
                false
            } else {
                !part.trim().is_empty()
            }
        })
        .collect();
    (kept.join(";"), until)
}

/// The starts of a repeating event that can touch `[from, to)`, after its
/// own start, on its own clock.
fn instances(
    rule: &str,
    start: DateTime<Tz>,
    from: DateTime<Tz>,
    to: DateTime<Tz>,
    zone: Tz,
) -> Vec<DateTime<Tz>> {
    let (rule, until) = split_until(rule);
    let Ok(parsed) = RRule::<Unvalidated>::from_str(&rule) else {
        return vec![start];
    };
    let Ok(set) = parsed.build(start) else {
        return vec![start];
    };
    let until = until.and_then(|u| match u {
        // A date: the whole of that day still counts.
        When::Date(date) => When::Floating(date.and_time(NaiveTime::MIN) + Duration::days(1))
            .at(start.timezone())
            .map(|end| end - Duration::seconds(1)),
        other => other.at(zone),
    });
    set.after(from)
        .before(to)
        .all(MAX_INSTANCES)
        .dates
        .into_iter()
        .filter(|at| until.is_none_or(|until| *at <= until))
        .collect()
}

/// Today's events in `raws`, on `zone`'s clock.
fn on_day(raws: &[Raw], day: NaiveDate, zone: Tz) -> Vec<Event> {
    let Some((day_start, day_end)) = day_bounds(day, zone) else {
        return Vec::new();
    };
    // Single days of a repeating event changed or canceled on their own.
    let mut moved: HashSet<(String, i64)> = HashSet::new();
    let mut moved_dates: HashSet<(String, NaiveDate)> = HashSet::new();
    for raw in raws.iter().filter(|r| !r.uid.is_empty()) {
        match raw.recurrence_id {
            Some(When::Date(date)) => {
                moved_dates.insert((raw.uid.clone(), date));
            }
            Some(id) => {
                if let Some(at) = id.at(zone) {
                    moved.insert((raw.uid.clone(), at.timestamp()));
                }
            }
            None => {}
        }
    }
    let mut found = Vec::new();
    for raw in raws {
        if raw.canceled {
            continue;
        }
        let Some(start) = raw.start else { continue };
        let is_override = raw.recurrence_id.is_some();
        if let Some(date) = start.date() {
            // All day: from the start date up to, not including, the end date.
            let days = match (raw.end.and_then(When::date), raw.duration) {
                (Some(end), _) if end > date => (end - date).num_days(),
                (_, Some(length)) if length.num_days() > 0 => length.num_days(),
                _ => 1,
            };
            let mut dates = vec![date];
            if let (Some(rule), false) = (&raw.rrule, is_override) {
                let at = |d: NaiveDate| {
                    Tz::UTC
                        .from_local_datetime(&d.and_time(NaiveTime::MIN))
                        .earliest()
                };
                if let (Some(first), Some(from), Some(to)) = (
                    at(date),
                    at(day - Duration::days(days)),
                    at(day + Duration::days(1)),
                ) {
                    dates = instances(rule, first, from, to, Tz::UTC)
                        .into_iter()
                        .map(|d| d.date_naive())
                        .collect();
                }
            }
            if !is_override {
                dates.extend(raw.rdates.iter().filter_map(|w| w.date()));
            }
            let skipped: HashSet<NaiveDate> = raw.exdates.iter().filter_map(|w| w.date()).collect();
            let hit = dates.into_iter().any(|d| {
                d <= day
                    && day < d + Duration::days(days)
                    && !skipped.contains(&d)
                    && (is_override || !moved_dates.contains(&(raw.uid.clone(), d)))
            });
            if hit {
                found.push(Event {
                    title: title(raw),
                    start: None,
                    end: None,
                    location: raw.location.clone(),
                });
            }
            continue;
        }
        let Some(first) = start.at(zone) else {
            continue;
        };
        let length = match (raw.end.and_then(|e| e.at(zone)), raw.duration) {
            (Some(end), _) if end > first => end - first,
            (_, Some(length)) if length > Duration::zero() => length,
            _ => Duration::zero(),
        };
        let mut starts = vec![first];
        if let (Some(rule), false) = (&raw.rrule, is_override) {
            starts = instances(
                rule,
                first,
                day_start - length - Duration::seconds(1),
                day_end,
                zone,
            );
        }
        if !is_override {
            starts.extend(raw.rdates.iter().filter_map(|w| w.at(zone)));
        }
        let skipped: HashSet<i64> = raw
            .exdates
            .iter()
            .filter_map(|w| w.at(zone))
            .map(|at| at.timestamp())
            .collect();
        let mut seen = HashSet::new();
        for at in starts {
            let end = at + length;
            let touches = if length.is_zero() {
                at >= day_start && at < day_end
            } else {
                at < day_end && end > day_start
            };
            if !touches
                || skipped.contains(&at.timestamp())
                || (!is_override && moved.contains(&(raw.uid.clone(), at.timestamp())))
                || !seen.insert(at.timestamp())
            {
                continue;
            }
            let local_start = at.with_timezone(&zone);
            let local_end = end.with_timezone(&zone);
            let starts_today = local_start.date_naive() == day;
            let ends_today = local_end.date_naive() == day && local_end > day_start;
            let (start, end) = match (starts_today, ends_today) {
                (true, _) => (
                    Some(local_start.time()),
                    (ends_today && !length.is_zero()).then(|| local_end.time()),
                ),
                // Began on an earlier day and ends today.
                (false, true) => (Some(NaiveTime::MIN), Some(local_end.time())),
                // Runs through the whole day.
                (false, false) => (None, None),
            };
            found.push(Event {
                title: title(raw),
                start,
                end,
                location: raw.location.clone(),
            });
        }
    }
    found.sort_by(|a, b| {
        (a.start.is_some(), a.start, &a.title).cmp(&(b.start.is_some(), b.start, &b.title))
    });
    found.dedup();
    found
}

fn title(raw: &Raw) -> String {
    if raw.summary.trim().is_empty() {
        "(no title)".to_string()
    } else {
        raw.summary.clone()
    }
}

/// Today's events in one piece of iCalendar text, on `zone`'s clock.
pub fn events_on(text: &str, day: NaiveDate, zone: Tz) -> Vec<Event> {
    on_day(&parse(text), day, zone)
}

/// Today's events in several pieces of text read together, so a changed
/// single day in one file replaces its day in the repeating event of
/// another.
pub fn events_in_texts<'a>(
    texts: impl IntoIterator<Item = &'a str>,
    day: NaiveDate,
    zone: Tz,
) -> Vec<Event> {
    let raws: Vec<Raw> = texts.into_iter().flat_map(parse).collect();
    on_day(&raws, day, zone)
}

/// The .ics files at `path`: the file itself, or those in the folder and
/// the folders below it (a vdirsyncer or khal folder holds one folder per
/// calendar).
pub fn ics_files(path: &Path) -> Result<Vec<PathBuf>, String> {
    let meta = std::fs::metadata(path)
        .map_err(|_| format!("{} is not there", crate::paths::tilde(path)))?;
    if meta.is_file() {
        return Ok(vec![path.to_path_buf()]);
    }
    let mut found = Vec::new();
    let mut folders = vec![(path.to_path_buf(), 0usize)];
    while let Some((folder, depth)) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() && depth < MAX_DEPTH {
                folders.push((entry.path(), depth + 1));
            } else if (kind.is_file() || kind.is_symlink())
                && name.to_ascii_lowercase().ends_with(".ics")
            {
                found.push(entry.path());
                if found.len() >= MAX_FILES {
                    return Ok(found);
                }
            }
        }
    }
    Ok(found)
}

/// Today's events in the .ics file or folder at `path`.
pub fn events_in_path(path: &Path, day: NaiveDate, zone: Tz) -> Result<Vec<Event>, String> {
    let files = ics_files(path)?;
    if files.is_empty() {
        return Err(format!(
            "there are no .ics files in {}",
            crate::paths::tilde(path)
        ));
    }
    let mut texts = Vec::with_capacity(files.len());
    for file in files {
        let fits = std::fs::metadata(&file).is_ok_and(|m| m.len() <= MAX_FILE);
        if !fits {
            continue;
        }
        if let Ok(bytes) = std::fs::read(&file) {
            texts.push(String::from_utf8_lossy(&bytes).into_owned());
        }
    }
    Ok(events_in_texts(texts.iter().map(String::as_str), day, zone))
}

/// Whether `text` looks like iCalendar at all.
pub fn looks_like_calendar(text: &str) -> bool {
    text.trim_start_matches('\u{feff}')
        .trim_start()
        .to_ascii_uppercase()
        .starts_with("BEGIN:VCALENDAR")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn la() -> Tz {
        Tz::Tz(chrono_tz::America::Los_Angeles)
    }

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn t(h: u32, m: u32) -> Option<NaiveTime> {
        NaiveTime::from_hms_opt(h, m, 0)
    }

    fn cal(body: &str) -> String {
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{body}END:VCALENDAR\r\n")
    }

    #[test]
    fn a_plain_event_in_another_zone_lands_on_this_clock() {
        let text = cal(
            "BEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Call with\r\n  Berlin\r\nLOCATION:Room 4\\, upstairs\r\n\
             DTSTART;TZID=Europe/Berlin:20261214T180000\r\nDTEND;TZID=Europe/Berlin:20261214T190000\r\n\
             BEGIN:VALARM\r\nTRIGGER:-PT15M\r\nDESCRIPTION:Not the title\r\nEND:VALARM\r\nEND:VEVENT\r\n",
        );
        let events = events_on(&text, d(2026, 12, 14), la());
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].title, "Call with Berlin");
        assert_eq!(events[0].location.as_deref(), Some("Room 4, upstairs"));
        assert_eq!((events[0].start, events[0].end), (t(9, 0), t(10, 0)));
        assert!(events_on(&text, d(2026, 12, 13), la()).is_empty());
    }

    #[test]
    fn a_weekly_meeting_keeps_its_hour_across_daylight_saving_time() {
        // Made in winter in New York, seen in Los Angeles after the change.
        let text = cal(
            "BEGIN:VEVENT\r\nUID:w\r\nSUMMARY:Standup\r\nDTSTART;TZID=America/New_York:20260105T100000\r\n\
             DURATION:PT15M\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE\r\nEND:VEVENT\r\n",
        );
        let monday_summer = events_on(&text, d(2026, 7, 6), la());
        assert_eq!(monday_summer.len(), 1);
        assert_eq!(
            (monday_summer[0].start, monday_summer[0].end),
            (t(7, 0), t(7, 15))
        );
        assert!(events_on(&text, d(2026, 7, 7), la()).is_empty(), "Tuesday");
        assert_eq!(
            events_on(&text, d(2026, 12, 16), la()).len(),
            1,
            "Wednesday"
        );
    }

    #[test]
    fn skipped_moved_and_ended_repeats_are_respected() {
        let text = cal(
            "BEGIN:VEVENT\r\nUID:r\r\nSUMMARY:Gym\r\nDTSTART:20261201T170000Z\r\nDTEND:20261201T180000Z\r\n\
             RRULE:FREQ=DAILY;UNTIL=20261220\r\nEXDATE:20261210T170000Z,20261211T170000Z\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:r\r\nRECURRENCE-ID:20261212T170000Z\r\nSUMMARY:Gym (late)\r\n\
             DTSTART:20261212T200000Z\r\nDTEND:20261212T210000Z\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:r\r\nRECURRENCE-ID:20261213T170000Z\r\nSTATUS:CANCELLED\r\n\
             DTSTART:20261213T170000Z\r\nEND:VEVENT\r\n",
        );
        let utc = Tz::UTC;
        assert_eq!(events_on(&text, d(2026, 12, 9), utc)[0].start, t(17, 0));
        assert!(events_on(&text, d(2026, 12, 10), utc).is_empty(), "EXDATE");
        assert!(
            events_on(&text, d(2026, 12, 11), utc).is_empty(),
            "EXDATE list"
        );
        let moved = events_on(&text, d(2026, 12, 12), utc);
        assert_eq!(moved.len(), 1, "{moved:?}");
        assert_eq!(
            (moved[0].title.as_str(), moved[0].start),
            ("Gym (late)", t(20, 0))
        );
        assert!(
            events_on(&text, d(2026, 12, 13), utc).is_empty(),
            "canceled day"
        );
        assert_eq!(
            events_on(&text, d(2026, 12, 20), utc).len(),
            1,
            "UNTIL date counts"
        );
        assert!(
            events_on(&text, d(2026, 12, 21), utc).is_empty(),
            "after UNTIL"
        );
    }

    #[test]
    fn all_day_and_multi_day_events() {
        let text = cal(
            "BEGIN:VEVENT\r\nUID:b\r\nSUMMARY:Birthday\r\nDTSTART;VALUE=DATE:20000314\r\n\
             DTEND;VALUE=DATE:20000315\r\nRRULE:FREQ=YEARLY\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:c\r\nSUMMARY:Conference\r\nDTSTART;VALUE=DATE:20261214\r\n\
             DTEND;VALUE=DATE:20261217\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:n\r\nSUMMARY:Night shift\r\nDTSTART:20261215T220000\r\n\
             DTEND:20261216T060000\r\nEND:VEVENT\r\n",
        );
        let birthday = events_on(&text, d(2027, 3, 14), la());
        assert_eq!(birthday.len(), 1);
        assert_eq!(birthday[0].start, None);
        let middle = events_on(&text, d(2026, 12, 16), la());
        let titles: Vec<&str> = middle.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["Conference", "Night shift"], "all day first");
        assert_eq!((middle[1].start, middle[1].end), (t(0, 0), t(6, 0)));
        assert!(
            events_on(&text, d(2026, 12, 17), la()).is_empty(),
            "end date is not a day"
        );
        let night = events_on(&text, d(2026, 12, 15), la());
        assert_eq!((night[1].start, night[1].end), (t(22, 0), None));
    }

    #[test]
    fn an_old_daily_event_and_a_counted_one() {
        let text = cal(
            "BEGIN:VEVENT\r\nUID:o\r\nSUMMARY:Pills\r\nDTSTART;TZID=Europe/Berlin:20100101T080000\r\n\
             RRULE:FREQ=DAILY\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:c\r\nSUMMARY:Course\r\nDTSTART:20261201T100000\r\n\
             RRULE:FREQ=DAILY;COUNT=3\r\nEND:VEVENT\r\n",
        );
        let berlin = Tz::Tz(chrono_tz::Europe::Berlin);
        let today = events_on(&text, d(2026, 12, 2), berlin);
        assert_eq!(today.len(), 2, "{today:?}");
        assert_eq!(events_on(&text, d(2026, 12, 3), berlin).len(), 2);
        assert_eq!(
            events_on(&text, d(2026, 12, 4), berlin).len(),
            1,
            "COUNT ran out"
        );
    }

    #[test]
    fn windows_and_prefixed_zone_names() {
        assert_eq!(
            zone_named("Pacific Standard Time"),
            Some(chrono_tz::America::Los_Angeles)
        );
        assert_eq!(
            zone_named("/mozilla.org/20050126_1/Europe/Berlin"),
            Some(chrono_tz::Europe::Berlin)
        );
        assert_eq!(zone_named("Nowhere/Special"), None);
        assert_eq!(duration("PT1H30M"), Some(Duration::minutes(90)));
        assert_eq!(duration("-P1W"), Some(-Duration::weeks(1)));
        assert_eq!(duration("P1X"), None);
    }

    #[test]
    fn a_folder_of_calendars_is_read_together() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("work")).unwrap();
        std::fs::write(
            dir.path().join("work/1.ics"),
            cal("BEGIN:VEVENT\r\nUID:x\r\nSUMMARY:Review\r\nDTSTART:20261214T090000\r\nRRULE:FREQ=DAILY\r\nEND:VEVENT\r\n"),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("work/2.ics"),
            cal("BEGIN:VEVENT\r\nUID:x\r\nRECURRENCE-ID:20261215T090000\r\nSUMMARY:Review moved\r\nDTSTART:20261215T110000\r\nEND:VEVENT\r\n"),
        )
        .unwrap();
        std::fs::write(dir.path().join("notes.txt"), "BEGIN:VEVENT").unwrap();
        let moved = events_in_path(dir.path(), d(2026, 12, 15), la()).unwrap();
        assert_eq!(moved.len(), 1, "{moved:?}");
        assert_eq!(moved[0].start, t(11, 0));
        assert!(events_in_path(&dir.path().join("none"), d(2026, 12, 15), la()).is_err());
        assert!(looks_like_calendar("\u{feff}BEGIN:VCALENDAR\r\n"));
    }
}
