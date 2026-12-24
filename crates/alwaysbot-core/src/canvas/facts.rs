//! Sheets from what this computer knows itself: its load, the calendar,
//! reminders, watches and what the bot did. No brain is asked and none
//! sees them, and only the subjects are saved (see [`super::board`]).

use chrono::{DateTime, Local, NaiveTime};
use serde::{Deserialize, Serialize};

use super::cut;
use super::logs::{self, Level, Raw};
use super::surface::{
    Meter, Point, Row, Slot, Surface, Unit, MAX_CELL, MAX_ROWS, MAX_ROW_LABEL, MAX_ROW_VALUE,
};
use crate::activity::Record;
use crate::brief::Event;
use crate::reminders::Reminders;
use crate::watches::Watches;

/// What a sheet from this computer can be about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Topic {
    Computer,
    Day,
    Reminders,
    Watches,
    Activity,
}

impl Topic {
    pub const ALL: [Topic; 5] = [
        Topic::Computer,
        Topic::Day,
        Topic::Reminders,
        Topic::Watches,
        Topic::Activity,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Topic::Computer => "This computer",
            Topic::Day => "My day",
            Topic::Reminders => "Reminders",
            Topic::Watches => "Watches",
            Topic::Activity => "What I did",
        }
    }

    /// How often its contents are read again, in seconds.
    pub fn every(self) -> i64 {
        match self {
            Topic::Computer => 2,
            Topic::Day => 1800,
            Topic::Reminders | Topic::Watches | Topic::Activity => 10,
        }
    }

    /// Whether the user may hand the sheet to a brain with "Ask about
    /// this". The calendar and what watches found never go to one.
    pub fn may_be_asked_about(self) -> bool {
        matches!(self, Topic::Computer)
    }
}

/// The title of a sheet about several subjects.
pub fn title(topics: &[Topic]) -> String {
    let names: Vec<&str> = topics.iter().map(|topic| topic.title()).collect();
    match names.split_last() {
        Some((last, [])) => last.to_string(),
        Some((last, rest)) => format!("{} and {}", rest.join(", "), last.to_lowercase()),
        None => "Sheet".to_string(),
    }
}

/// A labeled value for a sheet.
pub type Item = (String, Slot);

/// The sheet `id` from the parts of its subjects.
pub fn sheet(id: &str, title: &str, items: Vec<Item>) -> Surface {
    let items = items
        .into_iter()
        .enumerate()
        .map(|(n, (label, slot))| {
            let id = format!("{}_{n}", slot.kind().to_ascii_lowercase());
            (id, label, slot)
        })
        .collect();
    Surface::new(id, title, items)
}

fn text(label: &str, text: impl Into<String>) -> Item {
    (label.to_string(), Slot::Text { text: text.into() })
}

/// How busy this computer is, in percent; `None` when it does not say.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Load {
    pub cpu: Option<f64>,
    pub memory: Option<f64>,
}

/// A Mac tells how pressed it is for memory, which is less than what its
/// Activity Monitor counts as used.
const MEMORY: &str = if cfg!(target_os = "macos") {
    "Memory pressure"
} else {
    "Memory"
};

/// Meters for now, and the processor over the last while (oldest first,
/// one sample every `Topic::Computer.every()` seconds).
pub fn computer(now: Load, past: &[f64]) -> Vec<Item> {
    let items: Vec<Meter> = [("Processor", now.cpu), (MEMORY, now.memory)]
        .into_iter()
        .filter_map(|(label, share)| {
            let percent = share?.clamp(0.0, 100.0).round();
            Some(Meter {
                label: label.to_string(),
                percent,
            })
        })
        .collect();
    if items.is_empty() {
        return vec![text("Now", "This computer does not say how busy it is.")];
    }
    let mut out = vec![("Now".to_string(), Slot::Meters { items })];
    if past.len() >= 2 {
        let every = Topic::Computer.every();
        let points = past
            .iter()
            .rev()
            .enumerate()
            .map(|(n, share)| Point {
                label: match n as i64 * every {
                    0 => "now".to_string(),
                    ago if ago < 60 => format!("{ago} s ago"),
                    ago => format!("{} min {} s ago", ago / 60, ago % 60),
                },
                value: share.clamp(0.0, 100.0).round(),
            })
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let slot = Slot::Trend {
            unit: Unit::Pct,
            points,
        };
        out.push(("Processor lately".to_string(), slot));
    }
    out
}

/// Today's and tomorrow's events, in the user's way of writing times.
pub fn day(today: &[Event], tomorrow: &[Event], time: &dyn Fn(NaiveTime) -> String) -> Vec<Item> {
    let rows = |events: &[Event]| -> Vec<Vec<String>> {
        let mut events: Vec<&Event> = events.iter().collect();
        events.sort_by_key(|event| event.start);
        events
            .iter()
            .take(MAX_ROWS)
            .map(|event| {
                let when = event.start.map_or("All day".to_string(), time);
                let place = event.location.as_deref().unwrap_or_default();
                [when.as_str(), &event.title, place]
                    .iter()
                    .map(|cell| cut(cell.trim(), MAX_CELL))
                    .collect()
            })
            .collect()
    };
    [("Today", today), ("Tomorrow", tomorrow)]
        .into_iter()
        .map(|(label, events)| {
            if events.is_empty() {
                return text(label, "Nothing on the calendar.");
            }
            let mut rows = rows(events);
            let mut columns = vec!["When".to_string(), "What".to_string()];
            // An empty "Where" would only take room.
            if rows.iter().any(|row| !row[2].is_empty()) {
                columns.push("Where".to_string());
            } else {
                for row in &mut rows {
                    row.truncate(2);
                }
            }
            (label.to_string(), Slot::Table { columns, rows })
        })
        .collect()
}

/// What could not be read, said on the sheet.
pub fn trouble(topic: Topic, why: &str) -> Vec<Item> {
    vec![text(topic.title(), cut(why, 600))]
}

fn rows(label: &str, rows: Vec<Row>, none: &str) -> Vec<Item> {
    if rows.is_empty() {
        return vec![text(label, none)];
    }
    let more = rows.len().saturating_sub(MAX_ROWS);
    let items = rows.into_iter().take(MAX_ROWS).collect();
    let mut out = vec![(label.to_string(), Slot::Rows { items })];
    if more > 0 {
        out.push(text("More", format!("{more} more not shown.")));
    }
    out
}

pub fn reminders(reminders: &Reminders, now: DateTime<Local>) -> Vec<Item> {
    let mut waiting: Vec<_> = reminders.waiting.iter().collect();
    waiting.sort_by_key(|reminder| reminder.due);
    let list = waiting
        .iter()
        .map(|reminder| Row {
            label: cut(&reminder.text, MAX_ROW_LABEL),
            value: cut(
                &crate::reminders::when_said(reminder.due_local(), now),
                MAX_ROW_VALUE,
            ),
        })
        .collect();
    rows(
        "Waiting",
        list,
        "No reminders. Say “remind me to …” to set one.",
    )
}

pub fn watches(watches: &Watches) -> Vec<Item> {
    let list = watches
        .watches
        .iter()
        .map(|watch| Row {
            label: cut(&watch.label, MAX_ROW_LABEL),
            value: cut(
                &match &watch.failing {
                    Some(why) => format!("not working: {why}"),
                    None => format!("looks every {} min", watch.every_minutes),
                },
                MAX_ROW_VALUE,
            ),
        })
        .collect();
    rows("Watching", list, "Nothing is being watched.")
}

/// Today's entries of the activity log, newest first.
pub fn activity(records: &[Record], now: DateTime<Local>) -> Vec<Item> {
    if records.is_empty() {
        return vec![text("Today", "Nothing yet today.")];
    }
    let mut records: Vec<&Record> = records.iter().collect();
    records.sort_by_key(|record| record.at);
    let raw = records
        .iter()
        .map(|record| {
            let what = match &record.entry.target {
                Some(target) => format!("{} ({target})", record.entry.what),
                None => record.entry.what.clone(),
            };
            Raw {
                at: Some(record.at.with_timezone(&Local)),
                level: Level::Info,
                source: record.entry.kind.label().to_string(),
                text: format!("{what}\nAllowed by: {}", record.entry.allowed_by.words()),
            }
        })
        .collect();
    let events = logs::events(raw, now);
    vec![("Today".to_string(), Slot::Log { events })]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::{Entry, Kind};

    fn plain(t: NaiveTime) -> String {
        t.format("%H:%M").to_string()
    }

    fn checked(items: Vec<Item>) -> Surface {
        let surface = sheet("s_a", "T", items);
        surface.check().unwrap();
        surface
    }

    #[test]
    fn every_subject_makes_a_whole_sheet() {
        let long = "x".repeat(500);
        let event = |title: &str, hour: Option<u32>| Event {
            title: title.to_string(),
            start: hour.and_then(|h| NaiveTime::from_hms_opt(h, 0, 0)),
            end: None,
            location: None,
        };
        let mut waiting = Reminders::default();
        waiting.add(2_000_000_000, &"y".repeat(150)).unwrap();
        let record = Record {
            at: chrono::Utc::now(),
            entry: Entry::new(Kind::Tool, long.clone()).target(long.clone()),
            private: false,
        };
        let day = day(
            &[event(&long, Some(9)), event("Holiday", None)],
            &[],
            &plain,
        );
        let surface = checked(day);
        match surface.reading()[0].2 {
            Slot::Table { columns, rows } => {
                assert_eq!(columns.len(), 2);
                assert_eq!(rows[0], ["All day", "Holiday"]);
            }
            other => panic!("{other:?}"),
        }
        for items in [
            reminders(&waiting, Local::now()),
            reminders(&Reminders::default(), Local::now()),
            activity(&[record], Local::now()),
            activity(&[], Local::now()),
            watches(&Watches::default()),
            trouble(Topic::Day, &long.repeat(20)),
            computer(Load::default(), &[]),
        ] {
            checked(items);
        }
    }

    #[test]
    fn the_load_reads_from_the_past_to_now() {
        let load = Load {
            cpu: Some(12.4),
            memory: Some(140.0),
        };
        let surface = checked(computer(load, &[10.0, 20.0, 12.4]));
        match surface.reading()[1].2 {
            Slot::Trend { points, .. } => {
                assert_eq!(points[0].label, "4 s ago");
                assert_eq!((points[2].label.as_str(), points[2].value), ("now", 12.0));
            }
            other => panic!("{other:?}"),
        }
        match surface.reading()[0].2 {
            Slot::Meters { items } => assert_eq!(items[1].percent, 100.0),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn titles_name_the_subjects() {
        assert_eq!(title(&[Topic::Day]), "My day");
        assert_eq!(
            title(&[Topic::Day, Topic::Computer]),
            "My day and this computer"
        );
    }
}
