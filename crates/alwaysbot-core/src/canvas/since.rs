//! What is new on the canvas since the user last looked: a mark of each
//! sheet is kept when the canvas closes and compared when it opens the next
//! time. All of it happens on this computer.
//!
//! Only what public services said (prices, the weather, builds, issues) is
//! kept to be read again. Of everything else there is only a fingerprint,
//! which can say that a sheet changed and never what was on it. Nothing at
//! all is kept of a private conversation.

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::path::Path;

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

use super::board::{Origin, Sheet};
use super::facts::Topic;
use super::feeds::Feed;
use super::glance::glance;
use super::item::draw::Drawn;
use super::item::Source;
use super::surface::{Slot, Tone};

pub const FILE: &str = "canvas-seen.json";
/// A shorter time away is no time away, in seconds.
pub const AWAY: i64 = 4 * 3600;
/// A price that moved less than this many percent is no news.
const MOVED: f64 = 2.0;
/// Nor is weather that is warmer or colder by less, in degrees.
const DEGREES: f64 = 8.0;

/// A sheet as it was when the user last saw it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    /// Changes when what the sheet shows does.
    print: u64,
    /// Names and numbers, of public things only.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    values: Vec<(String, f64)>,
    /// The first thing on it, of public things only.
    #[serde(skip_serializing_if = "String::is_empty")]
    first: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    bad: bool,
}

/// When the user last saw the canvas, and how it was.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Seen {
    pub at: i64,
    pub marks: BTreeMap<String, Mark>,
}

impl Seen {
    pub fn load(folder: &Path) -> Self {
        std::fs::read_to_string(folder.join(FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, folder: &Path) -> std::io::Result<()> {
        crate::private::write(&folder.join(FILE), serde_json::to_string(self)?)
    }
}

/// Forgetting something forgets that it was seen.
pub fn wipe_in(folder: &Path) {
    let _ = std::fs::remove_file(folder.join(FILE));
}

/// What of a sheet is compared.
#[derive(Clone, Copy, PartialEq)]
enum What {
    Prices,
    Weather,
    Builds,
    Issues,
    /// Only whether it changed.
    Print,
}

fn what(sheet: &Sheet) -> Option<What> {
    Some(match &sheet.origin {
        Origin::Live { feed } => match feed {
            Feed::Weather { .. } => What::Weather,
            Feed::Builds { .. } => What::Builds,
            Feed::Issues { .. } => What::Issues,
            Feed::Tool { .. } => What::Print,
            // Never the same twice, or only there to be pressed.
            _ => return None,
        },
        Origin::Item { item, .. } => match &item.source {
            Source::Prices { .. } | Source::Rates { .. } => What::Prices,
            Source::Sample { .. } | Source::Nothing {} => return None,
            _ => What::Print,
        },
        Origin::Computer { topics } => {
            if topics.contains(&Topic::Computer) || topics.contains(&Topic::Activity) {
                return None;
            }
            What::Print
        }
        Origin::Program => What::Print,
        Origin::Bot { .. } | Origin::You => return None,
    })
}

/// The mark of a sheet whose contents are there. None when there is nothing
/// to compare, and for anything private.
pub fn mark(sheet: &Sheet) -> Option<Mark> {
    let what = what(sheet).filter(|_| !sheet.private && !sheet.busy)?;
    let surface = sheet.surface.as_ref()?;
    // The parts as text, without what only the page counts on.
    let mut print = std::collections::hash_map::DefaultHasher::new();
    for (_, label, slot) in surface.reading() {
        label.hash(&mut print);
        serde_json::to_string(slot).ok()?.hash(&mut print);
    }
    let mut mark = Mark {
        print: print.finish(),
        ..Mark::default()
    };
    if what == What::Print {
        return Some(mark);
    }
    let glance = glance(surface, &sheet.edits);
    mark.bad = matches!(glance.tone, Tone::Negative | Tone::Caution);
    mark.first = match what {
        What::Issues => first_row(sheet),
        What::Weather if !mark.bad => String::new(),
        What::Weather => glance.small,
        _ => glance.big,
    };
    for (_, _, slot) in surface.reading() {
        match slot {
            Slot::Weather { card } => mark.values.push((String::new(), card.temperature)),
            Slot::Piece { piece } if mark.values.is_empty() => match piece {
                Drawn::Line { points, .. } => {
                    mark.values
                        .extend(points.last().map(|(_, value)| (String::new(), *value)));
                }
                Drawn::Cards { items, .. } => {
                    let number = |text: &str| {
                        let digits: String = text
                            .chars()
                            .filter(|c| c.is_ascii_digit() || *c == '.')
                            .collect();
                        digits.parse::<f64>().ok()
                    };
                    let all = items
                        .iter()
                        .filter_map(|line| Some((line.title.clone(), number(&line.value)?)));
                    mark.values.extend(all);
                }
                _ => {}
            },
            _ => {}
        }
    }
    Some(mark)
}

fn first_row(sheet: &Sheet) -> String {
    let surface = sheet.surface.iter();
    let mut rows = surface
        .flat_map(|s| s.reading())
        .filter_map(|(_, _, slot)| match slot {
            Slot::Table { rows, .. } => rows.first().map(|row| row.join(" ")),
            _ => None,
        });
    rows.next().unwrap_or_default()
}

/// What is new on `sheet`, in a few words without a capital or a period.
pub fn news(before: &Mark, sheet: &Sheet) -> Option<String> {
    let now = mark(sheet)?;
    let title = sheet.title.trim();
    match what(sheet)? {
        What::Print => (now.print != before.print).then(|| format!("something changed on {title}")),
        What::Builds => (now.bad && !before.bad).then(|| "a build failed".to_string()),
        What::Issues => {
            let new = !now.first.is_empty() && now.first != before.first;
            new.then(|| format!("there is something new in {title}"))
        }
        What::Weather => {
            if now.bad && now.first != before.first {
                return Some(format!("{} for {title}", now.first));
            }
            let (was, is) = (before.values.first()?.1, now.values.first()?.1);
            let by = (is - was).round();
            (by.abs() >= DEGREES).then(|| {
                let way = if by > 0.0 { "warmer" } else { "colder" };
                format!("it is {}° {way} in {title}", by.abs())
            })
        }
        What::Prices => {
            let moved = now.values.iter().filter_map(|(name, is)| {
                let (_, was) = before.values.iter().find(|(there, _)| there == name)?;
                (*was > 0.0).then(|| (name.as_str(), (is - was) / was * 100.0))
            });
            let (name, by) = moved.max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))?;
            // In another currency it is another number, not a move.
            if !(MOVED..60.0).contains(&by.abs()) {
                return None;
            }
            let name = if name.is_empty() {
                title.trim_end_matches(" price")
            } else {
                name
            };
            let way = if by > 0.0 { "rose" } else { "fell" };
            Some(format!("{name} {way} {}%", by.abs().round()))
        }
    }
}

/// "Since yesterday, 6:12 PM: a build failed and Ethereum fell 4%."
pub fn line(at: DateTime<Local>, now: DateTime<Local>, news: &[String]) -> Option<String> {
    let time = crate::hours::time(&at);
    let days = (now.date_naive() - at.date_naive()).num_days();
    let when = match days {
        0 => time,
        1 => format!("yesterday, {time}"),
        2..=6 => at.format("%A").to_string(),
        _ => at.format("%B %-d").to_string(),
    };
    let most = news.len().min(3);
    let mut said: Vec<String> = news[..most].to_vec();
    if news.len() > most {
        said.push(match news.len() - most {
            1 => "one more thing changed".to_string(),
            n => format!("{n} more things changed"),
        });
    }
    let all = match said.as_slice() {
        [] => return None,
        [one] => one.clone(),
        [one, two] => format!("{one} and {two}"),
        [first @ .., last] => format!("{}, and {last}", first.join(", ")),
    };
    Some(format!("Since {when}: {all}."))
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::super::board::Board;
    use super::super::facts;
    use super::super::item::{price_chart, Item};
    use super::*;

    fn sheet(origin: Origin, title: &str, items: Vec<(String, Slot)>) -> Sheet {
        let mut board = Board::default();
        let make = |id: &str| Some(facts::sheet(id, title, items));
        let id = board.add(title, origin, make, 0).unwrap();
        board.sheet(&id).unwrap().clone()
    }

    fn price(item: Item, value: f64) -> Sheet {
        let piece = Drawn::Line {
            points: vec![(1, 5.0), (2, value)],
            money: "USD".into(),
        };
        let origin = Origin::Item {
            item: Box::new(item),
            before: None,
            kept: false,
        };
        let items = vec![(String::new(), Slot::Piece { piece })];
        sheet(origin, "Ethereum price", items)
    }

    #[test]
    fn only_a_real_move_of_a_price_is_news() {
        let eth = price_chart("ETH", "USD");
        let before = mark(&price(eth.clone(), 1600.0)).unwrap();
        let said = |value| news(&before, &price(eth.clone(), value));
        assert_eq!(said(1536.0).as_deref(), Some("Ethereum fell 4%"));
        assert_eq!(said(1605.0), None);
    }

    #[test]
    fn of_private_things_only_the_change_is_known() {
        let day = |text: &str| {
            let origin = Origin::Computer {
                topics: vec![Topic::Day],
            };
            let slot = Slot::Text { text: text.into() };
            sheet(origin, "Your day", vec![("Today".into(), slot)])
        };
        let before = mark(&day("Dentist at 9")).unwrap();
        assert!(!serde_json::to_string(&before).unwrap().contains("Dentist"));
        assert_eq!(news(&before, &day("Dentist at 9")), None);
        assert_eq!(
            news(&before, &day("Lawyer at 10")).as_deref(),
            Some("something changed on Your day")
        );
        let mut private = day("Dentist at 9");
        private.private = true;
        assert_eq!(mark(&private), None);
    }

    #[test]
    fn the_line_says_since_when() {
        let at = |day, hour| Local.with_ymd_and_hms(2026, 12, day, hour, 12, 0).unwrap();
        let news = ["a build failed", "Ethereum fell 4%"].map(String::from);
        let said = line(at(29, 18), at(30, 9), &news).unwrap();
        assert!(said.starts_with("Since yesterday, "), "{said}");
        assert!(
            said.ends_with(": a build failed and Ethereum fell 4%."),
            "{said}"
        );
        assert!(line(at(27, 18), at(30, 9), &news)
            .unwrap()
            .starts_with("Since Sunday: "));
        assert_eq!(line(at(29, 18), at(30, 9), &[]), None);
    }

    #[test]
    fn what_was_seen_is_kept_and_forgotten() {
        let home = tempfile::tempdir().unwrap();
        let mut seen = Seen {
            at: 5,
            ..Seen::default()
        };
        seen.marks.insert("s_1".into(), Mark::default());
        seen.save(home.path()).unwrap();
        assert_eq!(Seen::load(home.path()), seen);
        wipe_in(home.path());
        assert_eq!(Seen::load(home.path()), Seen::default());
    }
}
