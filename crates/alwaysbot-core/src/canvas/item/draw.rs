//! From records and pieces to what the page draws. Names in a recipe that
//! fit no field are filled in by what the data looks like, so a recipe
//! from a small model, or one whose source changed a name, still shows
//! something sensible.

use chrono::{DateTime, Datelike, Days, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::data::{self, Record};
use super::live::{self, Found, Lane, Light};
use super::{How, Item, Kind, Piece, Size, MAX_SHOWN};
use crate::canvas::cut;
use crate::canvas::feeds::{cell, heading, line, spaced, when};
use crate::canvas::surface::{
    Point, Row, Shape, Slot, Unit, MAX_CELL, MAX_COLUMN, MAX_ROWS, MAX_ROW_LABEL, MAX_ROW_VALUE,
    MAX_SLICES, MAX_TEXT,
};

/// A detail left out on purpose, which is not filled in.
pub const NOTHING: &str = "-";
const MAX_WORDS: usize = 120;
const MAX_ADDRESS: usize = 2048;
/// The most points of a big line, and of a small one beside a value.
const MAX_LINE: usize = 1500;
const MAX_TREND: usize = 60;
/// How many days of squares there are.
const CALENDAR_DAYS: u64 = 182;

/// A piece ready to be drawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Drawn {
    Pictures {
        size: Size,
        items: Vec<Tile>,
    },
    Cards {
        size: Size,
        items: Vec<Line>,
    },
    Number {
        value: String,
        /// Percent up or down.
        change: Option<f64>,
        detail: String,
        trend: Vec<f64>,
        /// The user has an alert on it, and it is past its limit.
        #[serde(default)]
        alert: bool,
    },
    Dial {
        /// From 0 to 1; more than 1 when it is past the limit.
        share: f64,
        value: String,
        detail: String,
    },
    Line {
        /// Seconds since 1970 and a value, in order.
        points: Vec<(i64, f64)>,
        /// The code of the currency; empty for plain numbers.
        money: String,
    },
    Timeline {
        items: Vec<Event>,
    },
    Budget {
        items: Vec<Spent>,
        /// The whole of it.
        total: Spent,
    },
    Converter {
        base: String,
        /// The day the rates are of.
        date: String,
        rates: Vec<(String, f64)>,
    },
    Calendar {
        /// The day of the first square.
        from: NaiveDate,
        days: Vec<f64>,
    },
    Countdown {
        /// Seconds since 1970.
        at: i64,
        title: String,
        /// The date in words.
        date: String,
    },
    /// Tabs and a search box, over the pieces they are for.
    Finder {
        tabs: Vec<String>,
        /// The one that is picked; empty for all.
        tab: String,
        search: bool,
        text: String,
        /// How many records are left.
        found: usize,
    },
    Log {
        /// Which of the item's pieces it is.
        at: usize,
        taps: Vec<String>,
        hint: String,
        total: String,
        detail: String,
        /// How much of the day's goal is reached.
        share: Option<f64>,
        /// The newest entry, in words.
        last: String,
    },
    Button {
        at: usize,
        label: String,
        /// What it really does.
        detail: String,
    },
    Kanban {
        at: usize,
        /// The cards are in a list of the user's own; else a moved card
        /// moves only here.
        own: bool,
        source: String,
        lanes: Vec<Lane>,
    },
    Status {
        items: Vec<Light>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tile {
    pub picture: String,
    pub title: String,
    pub detail: String,
    /// A short value in the corner, such as a price.
    pub badge: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub picture: String,
    pub title: String,
    pub detail: String,
    pub value: String,
    pub change: Option<f64>,
    pub trend: Vec<f64>,
    #[serde(default)]
    pub alert: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub when: String,
    pub title: String,
    pub detail: String,
    /// Yet to come.
    pub ahead: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spent {
    pub label: String,
    /// "$236 of $200".
    pub said: String,
    /// "$36 over" or "$188 left".
    pub left: String,
    pub share: f64,
}

impl Drawn {
    /// Whether its size and numbers are ones the page can draw, for a
    /// sheet from a program.
    pub fn check(&self) -> Result<(), String> {
        let few = |n: usize, most: usize| match n <= most {
            true => Ok(()),
            false => Err(format!("a piece has more than {most} entries")),
        };
        let words = |all: &[&String]| match all.iter().all(|t| t.chars().count() <= MAX_ADDRESS) {
            true => Ok(()),
            false => Err("a text in a piece is too long".to_string()),
        };
        let fine = |n: &f64| match n.is_finite() && n.abs() <= 1e15 {
            true => Ok(()),
            false => Err("a number is out of range".to_string()),
        };
        match self {
            Drawn::Pictures { items, .. } => {
                few(items.len(), MAX_SHOWN)?;
                items
                    .iter()
                    .try_for_each(|t| words(&[&t.picture, &t.title, &t.detail, &t.badge]))
            }
            Drawn::Cards { items, .. } => {
                few(items.len(), MAX_SHOWN)?;
                items.iter().try_for_each(|l| {
                    few(l.trend.len(), MAX_TREND)?;
                    l.trend.iter().chain(&l.change).try_for_each(fine)?;
                    words(&[&l.picture, &l.title, &l.detail, &l.value])
                })
            }
            Drawn::Number {
                value,
                change,
                detail,
                trend,
                ..
            } => {
                few(trend.len(), MAX_TREND)?;
                trend.iter().chain(change).try_for_each(fine)?;
                words(&[value, detail])
            }
            Drawn::Dial {
                share,
                value,
                detail,
            } => {
                fine(share)?;
                words(&[value, detail])
            }
            Drawn::Line { points, money } => {
                few(points.len(), MAX_LINE)?;
                points.iter().try_for_each(|(_, v)| fine(v))?;
                words(&[money])
            }
            Drawn::Timeline { items } => {
                few(items.len(), MAX_SHOWN)?;
                items
                    .iter()
                    .try_for_each(|e| words(&[&e.when, &e.title, &e.detail]))
            }
            Drawn::Budget { items, total } => {
                few(items.len(), MAX_SHOWN)?;
                items.iter().chain([total]).try_for_each(|s| {
                    fine(&s.share)?;
                    words(&[&s.label, &s.said, &s.left])
                })
            }
            Drawn::Converter { base, date, rates } => {
                few(rates.len(), MAX_SHOWN)?;
                rates.iter().try_for_each(|(code, rate)| {
                    fine(rate)?;
                    words(&[code])
                })?;
                words(&[base, date])
            }
            Drawn::Calendar { days, .. } => {
                few(days.len(), 400)?;
                days.iter().try_for_each(fine)
            }
            Drawn::Countdown { title, date, .. } => words(&[title, date]),
            Drawn::Finder {
                tabs, tab, text, ..
            } => {
                few(tabs.len(), MAX_SHOWN)?;
                tabs.iter().chain([tab, text]).try_for_each(|t| words(&[t]))
            }
            Drawn::Log {
                taps,
                hint,
                total,
                detail,
                share,
                last,
                ..
            } => {
                few(taps.len(), MAX_SHOWN)?;
                share.iter().try_for_each(fine)?;
                let rest = [hint, total, detail, last];
                taps.iter().chain(rest).try_for_each(|t| words(&[t]))
            }
            Drawn::Button { label, detail, .. } => words(&[label, detail]),
            Drawn::Kanban { source, lanes, .. } => {
                few(lanes.len(), MAX_SHOWN)?;
                words(&[source])?;
                lanes.iter().try_for_each(|lane| {
                    few(lane.cards.len(), MAX_SHOWN)?;
                    words(&[&lane.name])?;
                    let mut cards = lane.cards.iter();
                    cards.try_for_each(|c| words(&[&c.key, &c.title, &c.detail, &c.value]))
                })
            }
            Drawn::Status { items } => {
                few(items.len(), MAX_SHOWN)?;
                items
                    .iter()
                    .try_for_each(|l| words(&[&l.label, &l.state, &l.detail]))
            }
        }
    }

    /// It in words, a line each, for copying and for a note.
    pub fn lines(&self) -> Vec<String> {
        let entry = |title: &str, rest: &[&str]| {
            let rest: Vec<&str> = rest.iter().copied().filter(|t| !t.is_empty()).collect();
            match (title.is_empty(), rest.is_empty()) {
                (_, true) => format!("- {title}"),
                (true, _) => format!("- {}", rest.join(", ")),
                _ => format!("- {title}: {}", rest.join(", ")),
            }
        };
        let moved = |change: &Option<f64>| change.map(percent).unwrap_or_default();
        match self {
            Drawn::Pictures { items, .. } => items
                .iter()
                .map(|t| entry(&t.title, &[&t.detail, &t.badge]))
                .collect(),
            Drawn::Cards { items, .. } => items
                .iter()
                .map(|l| entry(&l.title, &[&l.detail, &l.value, &moved(&l.change)]))
                .collect(),
            Drawn::Number {
                value,
                change,
                detail,
                ..
            } => vec![entry(value, &[detail, &moved(change)])],
            Drawn::Dial { value, detail, .. } => vec![entry(value, &[detail])],
            Drawn::Line { points, money } => [points.first(), points.last()]
                .into_iter()
                .flatten()
                .filter_map(|(at, value)| {
                    let day = DateTime::from_timestamp(*at, 0)?.with_timezone(&Local);
                    let day = day.format("%b %-d, %Y").to_string();
                    Some(entry(&day, &[&said(*value, money)]))
                })
                .collect(),
            Drawn::Timeline { items } => items
                .iter()
                .map(|e| entry(&e.when, &[&e.title, &e.detail]))
                .collect(),
            Drawn::Budget { items, total } => items
                .iter()
                .chain([total])
                .map(|s| entry(&s.label, &[&s.said, &s.left]))
                .collect(),
            Drawn::Converter { base, rates, .. } => rates
                .iter()
                .map(|(code, rate)| format!("- 1 {base} = {} {code}", plain(*rate)))
                .collect(),
            Drawn::Calendar { from, days } => days
                .iter()
                .enumerate()
                .filter(|(_, n)| **n != 0.0)
                .filter_map(|(at, n)| {
                    let day = from.checked_add_days(Days::new(at as u64))?;
                    Some(format!("- {day}: {}", plain(*n)))
                })
                .collect(),
            Drawn::Countdown { title, date, .. } => vec![entry(title, &[date])],
            Drawn::Finder { .. } | Drawn::Button { .. } => Vec::new(),
            Drawn::Log {
                total,
                detail,
                last,
                ..
            } => vec![entry(total, &[detail, last])],
            Drawn::Kanban { lanes, .. } => lanes
                .iter()
                .flat_map(|lane| {
                    let cards = lane.cards.iter();
                    cards.map(|c| entry(&c.title, &[&lane.name, &c.detail, &c.value]))
                })
                .collect(),
            Drawn::Status { items } => items
                .iter()
                .map(|l| entry(&l.label, &[&l.state, &l.detail]))
                .collect(),
        }
    }
}

// --- Numbers in words --------------------------------------------------------------

/// "1,234.5"; small numbers keep what matters of them.
pub fn plain(n: f64) -> String {
    let decimals = match n.abs() {
        a if a == a.trunc() => 0,
        a if a >= 1.0 => 2,
        a if a >= 0.01 => 4,
        _ => 6,
    };
    let text = format!("{:.decimals$}", n.abs());
    let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
    let mut out = String::new();
    for (n, c) in whole.chars().enumerate() {
        if n > 0 && (whole.len() - n) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    let part = part.trim_end_matches('0');
    if !part.is_empty() {
        out = format!("{out}.{part}");
    }
    if n < 0.0 && out != "0" {
        out.insert(0, '-');
    }
    out
}

/// `n` in the currency `money`, or as a plain number without one.
pub fn said(n: f64, money: &str) -> String {
    if money.is_empty() {
        return plain(n);
    }
    let mut text = plain(n.abs());
    // Money has two decimals or none.
    if let Some((whole, part)) = text.clone().split_once('.') {
        if part.len() < 2 {
            text = format!("{whole}.{part:0<2}");
        }
    }
    let sign = if n < 0.0 { "-" } else { "" };
    let symbol = match money {
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" => "¥",
        "INR" => "₹",
        "KRW" => "₩",
        _ => return format!("{sign}{text} {money}"),
    };
    format!("{sign}{symbol}{text}")
}

fn percent(n: f64) -> String {
    format!("{}{:.1}%", if n >= 0.05 { "+" } else { "" }, n)
}

// --- What the data looks like ------------------------------------------------------

/// The fields by what they can be used for.
#[derive(Debug, Default)]
struct Roles {
    picture: Option<String>,
    title: Option<String>,
    /// Other words, the telling ones first.
    words: Vec<String>,
    when: Option<String>,
    /// Numbers that measure something, the telling ones first.
    numbers: Vec<String>,
    limit: Option<String>,
    trend: Option<String>,
    change: Option<String>,
}

const TITLES: &[&str] = &[
    "title", "name", "subject", "summary", "category", "label", "item",
];
const WORDS: &[&str] = &[
    "artist",
    "author",
    "status",
    "description",
    "kind",
    "type",
    "city",
    "place",
];
const NUMBERS: &[&str] = &[
    "worth", "value", "price", "spent", "amount", "total", "score", "count", "rate", "balance",
];
const LIMITS: &[&str] = &["limit", "budget", "goal", "target", "max"];
const PICTURES: &[&str] = &[
    "cover",
    "thumb",
    "thumbnail",
    "image",
    "images",
    "picture",
    "photo",
    "poster",
    "art",
    "artwork",
    "avatar",
    "icon",
    "uri150",
];

fn has_word(name: &str, words: &[&str]) -> Option<usize> {
    let name = spaced(name);
    words
        .iter()
        .position(|word| name.split(' ').any(|part| part == *word))
}

fn is_address(value: &Value) -> bool {
    value.as_str().is_some_and(|text| {
        ["https://", "http://", "file:///", "~/", "/"]
            .iter()
            .any(|start| text.starts_with(start))
            || crate::pictures::on_a_drive(text)
    })
}

fn is_picture(name: &str, value: &Value) -> bool {
    let ending = |text: &str| {
        let text = text.to_ascii_lowercase();
        let text = text.split(['?', '#']).next().unwrap_or_default();
        [".jpg", ".jpeg", ".png", ".webp", ".gif"]
            .iter()
            .any(|end| text.ends_with(end))
    };
    is_address(value) && (value.as_str().is_some_and(ending) || has_word(name, PICTURES).is_some())
}

/// A name or a place in a list, not something measured.
fn is_mark(name: &str) -> bool {
    has_word(name, &["id", "ids", "year", "number", "no", "code", "zip"]).is_some()
}

fn roles(records: &[Record], fields: &[String]) -> Roles {
    let few = &records[..records.len().min(30)];
    let most = |name: &str, fits: &dyn Fn(&Value) -> bool| {
        let there: Vec<&Value> = few
            .iter()
            .filter_map(|r| data::at(r, name))
            .filter(|v| !v.is_null() && *v != "")
            .collect();
        !there.is_empty() && there.iter().filter(|v| fits(v)).count() * 10 >= there.len() * 8
    };
    let mut found = Roles::default();
    let mut titles = Vec::new();
    for name in fields {
        if most(name, &|v| is_picture(name, v)) {
            // The one that says what it is; "thumb" before "avatar".
            let rank = |name: &str| has_word(name, PICTURES).unwrap_or(PICTURES.len());
            if found
                .picture
                .as_deref()
                .is_none_or(|p| rank(name) < rank(p))
            {
                found.picture = Some(name.clone());
            }
        } else if most(name, &|v| {
            v.as_array()
                .is_some_and(|l| l.len() > 1 && !points(v).is_empty())
        }) {
            found.trend.get_or_insert(name.clone());
        } else if most(name, &|v| v.is_string() && data::moment(v).is_some()) {
            found.when.get_or_insert(name.clone());
        } else if most(name, &|v| data::number(v).is_some()) {
            if has_word(name, LIMITS).is_some() {
                found.limit.get_or_insert(name.clone());
            } else if has_word(name, &["change", "percent", "pct"]).is_some() {
                found.change.get_or_insert(name.clone());
            } else if is_mark(name) {
                if has_word(name, &["id", "ids"]).is_none() {
                    found.words.push(name.clone());
                }
            } else {
                found.numbers.push(name.clone());
            }
        } else if most(name, &|v| v.is_string() && !is_address(v)) {
            match has_word(name, TITLES) {
                Some(rank) => titles.push((rank, name.clone())),
                None => found.words.push(name.clone()),
            }
        }
    }
    let rank = |words: &'static [&str]| {
        move |name: &String| {
            let mark = usize::from(is_mark(name)) * 100;
            has_word(name, words).unwrap_or(words.len()) + mark
        }
    };
    found.words.sort_by_key(rank(WORDS));
    found.numbers.sort_by_key(rank(NUMBERS));
    titles.sort_by_key(|(rank, _)| *rank);
    let mut titles = titles.into_iter().map(|(_, name)| name);
    found.title = titles.next();
    found.words.splice(0..0, titles);
    if found.title.is_none() {
        let at = found.words.iter().position(|name| !is_mark(name));
        found.title = at.map(|at| found.words.remove(at));
    }
    found
}

/// The pieces that suit the data, when the recipe names none that do.
pub fn design(records: &[Record]) -> Vec<Piece> {
    let fields = data::fields(records);
    let roles = roles(records, &fields);
    let has = |field: &Option<String>| field.is_some();
    let kind = if records.is_empty() {
        return Vec::new();
    } else if records.len() == 1 {
        if has(&roles.picture) {
            Kind::Cards
        } else if has(&roles.trend) {
            Kind::Line
        } else if roles.numbers.len() == 1 && fields.len() <= 2 {
            Kind::Number
        } else if fields.len() == 1 && roles.numbers.is_empty() {
            Kind::Quote
        } else {
            Kind::Facts
        }
    } else if has(&roles.picture) {
        Kind::Pictures
    } else if has(&roles.limit) && !roles.numbers.is_empty() && has(&roles.title) {
        Kind::Budget
    } else if has(&roles.trend) && has(&roles.title) {
        Kind::Cards
    } else if has(&roles.when) && !roles.numbers.is_empty() && !has(&roles.title) {
        Kind::Line
    } else if has(&roles.when) && has(&roles.title) && fields.len() <= 4 {
        Kind::Timeline
    } else if has(&roles.title)
        && roles.numbers.len() == 1
        && fields.len() <= 3
        && records.len() <= 12
    {
        Kind::Bars
    } else {
        Kind::Table
    };
    vec![filled(Piece::new(kind), &fields, &roles)]
}

/// `piece` with its names matched to fields, and what is missing filled in.
fn filled(mut piece: Piece, fields: &[String], roles: &Roles) -> Piece {
    let kind = piece.kind;
    let find = |name: &str| data::field(fields, name).unwrap_or_default();
    let named = [&piece.title, &piece.value, &piece.detail];
    let bare = named.iter().all(|name| name.is_empty());
    let no_value = piece.value == NOTHING;
    for name in [
        &mut piece.picture,
        &mut piece.title,
        &mut piece.value,
        &mut piece.limit,
        &mut piece.change,
        &mut piece.trend,
        &mut piece.when,
    ] {
        *name = find(name);
    }
    let some = |field: &Option<String>| field.clone().unwrap_or_default();
    let mut detail: Vec<String> = piece
        .detail
        .split(',')
        .map(find)
        .filter(|name| !name.is_empty())
        .collect();
    piece.columns = piece
        .columns
        .iter()
        .map(|name| find(name))
        .filter(|name| !name.is_empty())
        .collect();
    piece.columns.dedup();
    let take = |name: &mut String, from: String| {
        if name.is_empty() {
            *name = from;
        }
    };
    let measured = roles.numbers.first().cloned().unwrap_or_default();
    match kind {
        Kind::Pictures | Kind::Cards => {
            if kind == Kind::Pictures {
                take(&mut piece.picture, some(&roles.picture));
            }
            // A price belongs on it. Any other number does only where
            // nobody said what to show.
            let telling = bare || has_word(&measured, NUMBERS).is_some();
            if telling && !no_value && !detail.contains(&measured) {
                take(&mut piece.value, measured);
            }
        }
        Kind::Number if piece.how == How::Count => {}
        Kind::Number | Kind::Dial | Kind::Bars | Kind::Pie | Kind::Budget | Kind::Converter => {
            take(&mut piece.value, measured);
        }
        Kind::Line => {
            if piece.value.is_empty() && piece.when.is_empty() {
                take(&mut piece.trend, some(&roles.trend));
            }
            if piece.trend.is_empty() {
                take(&mut piece.when, some(&roles.when));
                take(&mut piece.value, measured);
            }
        }
        Kind::Timeline | Kind::Calendar | Kind::Countdown => {
            take(&mut piece.when, some(&roles.when));
        }
        _ => {}
    }
    piece.by = find(&piece.by);
    if matches!(kind, Kind::Dial | Kind::Budget) {
        take(&mut piece.limit, some(&roles.limit));
    }
    let titled = matches!(
        kind,
        Kind::Pictures
            | Kind::Cards
            | Kind::Bars
            | Kind::Pie
            | Kind::Timeline
            | Kind::Budget
            | Kind::Converter
            | Kind::Countdown
            | Kind::Kanban
            | Kind::Status
    );
    if titled {
        // A name somebody gave wrongly is not worth less than none.
        let first = roles.title.clone().or_else(|| roles.words.first().cloned());
        take(&mut piece.title, first.unwrap_or_default());
    }
    if kind == Kind::Quote && detail.is_empty() {
        let text = roles.title.clone().or_else(|| roles.words.first().cloned());
        detail.extend(text);
    }
    if matches!(
        kind,
        Kind::Pictures | Kind::Cards | Kind::Timeline | Kind::Kanban | Kind::Status
    ) && detail.is_empty()
        && piece.detail.is_empty()
    {
        let used = [&piece.title, &piece.value, &piece.by];
        let more = roles.words.iter().filter(|name| !used.contains(name));
        detail.extend(more.take(2).cloned());
    }
    piece.detail = detail.join(",");
    if kind == Kind::Table && piece.columns.is_empty() {
        let first = [&roles.title, &roles.when].into_iter().flatten();
        let all = first
            .chain(roles.words.iter())
            .chain(roles.numbers.iter())
            .chain(roles.change.iter())
            .chain(roles.limit.iter());
        for name in all {
            if piece.columns.len() < 5 && !piece.columns.contains(name) {
                piece.columns.push(name.clone());
            }
        }
    }
    piece
}

/// Whether it has what its kind cannot do without.
fn is_whole(piece: &Piece) -> bool {
    let has = |all: &[&String]| all.iter().all(|name| !name.is_empty());
    match piece.kind {
        Kind::Pictures => has(&[&piece.picture]),
        Kind::Cards => has(&[&piece.title]),
        Kind::Table => !piece.columns.is_empty(),
        Kind::Number => piece.how == How::Count || has(&[&piece.value]),
        Kind::Dial => has(&[&piece.value]),
        Kind::Bars | Kind::Pie | Kind::Converter => has(&[&piece.title, &piece.value]),
        Kind::Line => has(&[&piece.trend]) || has(&[&piece.when, &piece.value]),
        Kind::Timeline => has(&[&piece.when, &piece.title]),
        Kind::Budget => has(&[&piece.title, &piece.value, &piece.limit]),
        Kind::Calendar | Kind::Countdown => has(&[&piece.when]),
        Kind::Facts => true,
        Kind::Quote => has(&[&piece.detail]),
        Kind::Log | Kind::Kanban => true,
        Kind::Button => piece.run.is_some(),
        Kind::Status => has(&[&piece.title, &piece.value]),
    }
}

/// Fills in what only the records themselves can tell.
fn looked_up(mut piece: Piece, records: &[Record], fields: &[String]) -> Piece {
    match piece.kind {
        Kind::Kanban if piece.by.is_empty() => {
            piece.by = live::lane_field(records, fields, &piece.title).unwrap_or_default();
        }
        Kind::Status if piece.value.is_empty() => {
            piece.value = live::state_field(records, fields).unwrap_or_default();
        }
        _ => {}
    }
    piece
}

/// The recipe's pieces with their names matched to the data, or ones that
/// suit it. Also the names that fit nothing. Only of the first source.
pub fn fitted(item: &Item, records: &[Record]) -> (Vec<Piece>, Vec<String>) {
    let fields = data::fields(records);
    let of_first = || item.pieces.iter().filter(|piece| !piece.second);
    let unknown = of_first()
        .filter(|piece| !matches!(piece.kind, Kind::Log | Kind::Button))
        .flat_map(Piece::fields)
        .filter(|name| *name != NOTHING && data::field(&fields, name).is_none())
        .map(str::to_string)
        .collect();
    let mut pieces = whole(of_first().cloned().enumerate(), records)
        .into_iter()
        .map(|(_, piece)| piece)
        .collect::<Vec<_>>();
    if pieces.is_empty() && item.second.is_none() {
        pieces = design(records);
    }
    (pieces, unknown)
}

/// The pieces that have what they need, matched to the records they show.
fn whole(pieces: impl Iterator<Item = (usize, Piece)>, records: &[Record]) -> Vec<(usize, Piece)> {
    let fields = data::fields(records);
    let roles = roles(records, &fields);
    pieces
        .map(|(at, piece)| {
            let piece = looked_up(filled_by(piece, records, &fields), records, &fields);
            (at, filled(piece, &fields, &roles))
        })
        .filter(|(_, piece)| is_whole(piece))
        .collect()
}

/// A board's columns and a light's state are found before other words are
/// given out as details.
fn filled_by(mut piece: Piece, records: &[Record], fields: &[String]) -> Piece {
    piece.by = data::field(fields, &piece.by).unwrap_or_default();
    if piece.kind == Kind::Status {
        piece.value = data::field(fields, &piece.value).unwrap_or_default();
    }
    looked_up(piece, records, fields)
}

// --- Drawing -----------------------------------------------------------------------

/// What there is to draw an item from.
#[derive(Debug, Clone, Copy, Default)]
pub struct Seen<'a> {
    pub answer: Option<&'a Value>,
    /// What the second source answered, or why it did not.
    pub second: Option<Result<&'a Value, &'a str>>,
    pub found: Option<&'a Found>,
    pub alerts: &'a [Marked],
}

/// A value an alert is on that is past its limit: its field, and the name
/// of its record when there are several.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marked {
    pub field: String,
    pub name: String,
}

/// The sheet's parts for what the source answered.
pub fn draw(item: &Item, answer: &Value, now: DateTime<Local>) -> Vec<(String, Slot)> {
    let seen = Seen {
        answer: Some(answer),
        ..Seen::default()
    };
    draw_all(item, seen, now)
}

/// The records a source gave, and the ones of them that are shown.
fn chosen(
    mut records: Vec<Record>,
    (by, order, show): (&str, &str, usize),
) -> (Vec<Record>, Vec<Record>) {
    sort(&mut records, by);
    let mut shown: Vec<Record> = records
        .iter()
        .take(if show == 0 {
            MAX_SHOWN
        } else {
            show.min(MAX_SHOWN)
        })
        .cloned()
        .collect();
    sort(&mut shown, order);
    // What adds up counts all of them, unless the user asked for a few.
    let all = if show == 0 { records } else { shown.clone() };
    (shown, all)
}

/// Whether a piece is made of all the records at once.
fn adds_up(piece: &Piece) -> bool {
    match piece.kind {
        Kind::Number => piece.how != How::First,
        Kind::Bars | Kind::Pie | Kind::Line | Kind::Budget | Kind::Calendar => true,
        Kind::Log | Kind::Kanban => true,
        _ => false,
    }
}

pub fn draw_all(item: &Item, seen: Seen, now: DateTime<Local>) -> Vec<(String, Slot)> {
    let none = Value::Null;
    let mut records = data::records(seen.answer.unwrap_or(&none), &item.list);
    let had = !records.is_empty();
    // A column stays while the search leaves it empty.
    let lanes: Vec<(usize, Vec<String>)> = item
        .pieces
        .iter()
        .enumerate()
        .filter(|(_, piece)| piece.kind == Kind::Kanban && !piece.second)
        .map(|(at, piece)| {
            let piece = filled_by(piece.clone(), &records, &data::fields(&records));
            (at, live::lanes(item, &piece, &records, now))
        })
        .collect();
    let usual = Found::default();
    let finder = live::find(item, &mut records, seen.found.unwrap_or(&usual), now);
    let first = chosen(records, (&item.sort, &item.order, item.show));
    let second = match (&item.second, seen.second) {
        (Some(second), Some(Ok(answer))) => Some(chosen(
            data::records(answer, &second.list),
            (&second.sort, "", second.show),
        )),
        _ => None,
    };
    let of = |on_second: bool| {
        let all = item.pieces.iter().cloned().enumerate();
        all.filter(move |(_, piece)| piece.second == on_second)
    };
    let mut pieces = whole(of(false), &first.0);
    match &second {
        Some((shown, _)) => pieces.extend(whole(of(true), shown)),
        None => pieces.extend(of(true)),
    }
    pieces.sort_by_key(|(at, _)| *at);
    if pieces.is_empty() {
        pieces = design(&first.0).into_iter().enumerate().collect();
    }
    let mut parts = Vec::new();
    if let Some(finder) = finder {
        parts.push((String::new(), Slot::Piece { piece: finder }));
    }
    let stands = item.pieces.iter().any(|piece| piece.kind.stands_alone());
    if first.0.is_empty() && (had || !stands) {
        let text = match had {
            true => "Nothing here fits that.",
            false => "Nothing right now.",
        };
        let text = text.to_string();
        parts.push((item.name.clone(), Slot::Text { text }));
    }
    let single = pieces.len() == 1;
    for (at, piece) in &pieces {
        let label = match piece.label.trim() {
            "" if piece.kind == Kind::Button => "Button".to_string(),
            "" if single => item.name.clone(),
            "" => usual_label(piece),
            label => label.to_string(),
        };
        // The bars and slices themselves write only dollars.
        let label = match (piece.kind, piece.money.as_str()) {
            (_, "" | "USD") => label,
            (Kind::Bars | Kind::Pie, money) => format!("{label} ({money})"),
            _ => label,
        };
        let (shown, all) = match (&second, piece.second) {
            (Some(second), true) => second,
            (None, true) => {
                let text = match seen.second {
                    Some(Err(why)) => why.to_string(),
                    _ => "One moment…".to_string(),
                };
                parts.push((label, Slot::Text { text }));
                continue;
            }
            _ => &first,
        };
        let records = if adds_up(piece) { all } else { shown };
        let slot = match piece.kind {
            Kind::Log => Some(live::log(piece, *at, records, now)),
            Kind::Kanban if !had || !records.is_empty() => {
                let mut piece = piece.clone();
                if let Some((_, all)) = lanes.iter().find(|(n, _)| n == at) {
                    piece.lanes.clone_from(all);
                }
                Some(live::kanban(item, &piece, *at, records, now))
            }
            Kind::Kanban => None,
            Kind::Button => piece.run.as_ref().map(|run| Drawn::Button {
                at: *at,
                label: match piece.label.trim() {
                    "" => cut(&crate::canvas::feeds::capital(&run.says()), 60),
                    label => label.to_string(),
                },
                detail: run.says(),
            }),
            _ => {
                let slot = one(piece, records, now);
                parts.extend(slot.map(|slot| (label, marked(slot, piece, records, seen, now))));
                continue;
            }
        };
        parts.extend(slot.map(|piece| (label, Slot::Piece { piece })));
    }
    if parts.is_empty() {
        let text = "The data has nothing these pieces can show.".to_string();
        parts.push((item.name.clone(), Slot::Text { text }));
    }
    parts
}

/// Marks the values that an alert is on.
fn marked(
    mut slot: Slot,
    piece: &Piece,
    records: &[Record],
    seen: Seen,
    now: DateTime<Local>,
) -> Slot {
    let on = |name: &str| {
        let mut alerts = seen.alerts.iter();
        alerts.any(|a| a.field == piece.value && (a.name.is_empty() || a.name == name))
    };
    match &mut slot {
        Slot::Piece {
            piece: Drawn::Cards { items, .. },
        } => items
            .iter_mut()
            .for_each(|line| line.alert = on(&line.title)),
        Slot::Piece {
            piece: Drawn::Number { alert, .. },
        } => {
            let name = records.first().map(|r| words(r, &piece.title, now));
            *alert = on(&name.unwrap_or_default());
        }
        _ => {}
    }
    slot
}

fn usual_label(piece: &Piece) -> String {
    let name = |field: &str| heading(field.rsplit('.').next().unwrap_or(field));
    match (piece.kind, piece.how) {
        (Kind::Number, How::Count) => "How many".to_string(),
        (Kind::Number, How::Sum) => format!("{}, all together", name(&piece.value)),
        (Kind::Number, How::Average) => format!("{} on average", name(&piece.value)),
        (Kind::Number, How::Highest) => format!("Highest {}", name(&piece.value).to_lowercase()),
        (Kind::Number, How::Lowest) => format!("Lowest {}", name(&piece.value).to_lowercase()),
        (Kind::Number | Kind::Dial | Kind::Bars | Kind::Pie, _) => name(&piece.value),
        (Kind::Line, _) if !piece.value.is_empty() => name(&piece.value),
        // These say themselves what they are.
        (Kind::Log | Kind::Button | Kind::Kanban | Kind::Status, _) => String::new(),
        (kind, _) => crate::canvas::feeds::capital(kind.name()),
    }
}

fn sort(records: &mut [Record], by: &str) {
    let (down, name) = match by.strip_prefix('-') {
        Some(name) => (true, name),
        None => (false, by),
    };
    let Some(name) = data::field(&data::fields(records), name) else {
        return;
    };
    let key = |record: &Record| data::at(record, &name).cloned().unwrap_or_default();
    let compare = |a: &Record, b: &Record| {
        let (a, b) = (key(a), key(b));
        // What has none comes last either way.
        let none = |v: &Value| v.is_null() || *v == "";
        if none(&a) || none(&b) {
            return none(&a).cmp(&none(&b));
        }
        let order = match (data::number(&a), data::number(&b)) {
            (Some(a), Some(b)) => a.total_cmp(&b),
            _ => match (data::moment(&a), data::moment(&b)) {
                (Some(a), Some(b)) => a.cmp(&b),
                _ => {
                    let words = |v: &Value| v.as_str().unwrap_or_default().to_lowercase();
                    words(&a).cmp(&words(&b))
                }
            },
        };
        if down {
            order.reverse()
        } else {
            order
        }
    };
    records.sort_by(compare);
}

/// What a record has at `name`, in words.
pub(super) fn words(record: &Record, name: &str, now: DateTime<Local>) -> String {
    let Some(value) = data::at(record, name) else {
        return String::new();
    };
    let written = match value {
        // "1959" is a year, not one thousand nine hundred and fifty nine.
        Value::Number(n) if !is_mark(name) => n.as_f64().map(plain),
        Value::String(_) => data::moment(value).map(|(at, timed)| match timed {
            true => when(at, now),
            false => day(at, now),
        }),
        _ => None,
    };
    let written = written.or_else(|| cell(value, now)).unwrap_or_default();
    line(&written, MAX_WORDS)
}

fn day(at: DateTime<Local>, now: DateTime<Local>) -> String {
    let form = if at.year() == now.year() {
        "%b %-d"
    } else {
        "%b %-d, %Y"
    };
    at.format(form).to_string()
}

pub(super) fn details(record: &Record, names: &str, now: DateTime<Local>) -> String {
    let said: Vec<String> = names
        .split(',')
        .filter(|name| !name.is_empty())
        .map(|name| words(record, name, now))
        .filter(|text| !text.is_empty())
        .collect();
    line(&said.join(" · "), MAX_WORDS)
}

/// The currency of a record's money: the piece's own, or what the record
/// says.
fn money<'a>(piece: &'a Piece, record: &'a Record) -> &'a str {
    if !piece.money.is_empty() {
        return &piece.money;
    }
    let code = record.get("currency").and_then(Value::as_str);
    let priced = has_word(
        &piece.value,
        &["price", "value", "worth", "amount", "total", "spent"],
    );
    code.filter(|code| code.len() == 3 && priced.is_some())
        .unwrap_or_default()
}

/// A record's value as it is shown.
pub(super) fn value(piece: &Piece, record: &Record, now: DateTime<Local>) -> String {
    let Some(found) = data::at(record, &piece.value) else {
        return String::new();
    };
    match data::number(found) {
        Some(n) if has_word(&piece.value, &["percent", "pct"]).is_some() => {
            format!("{}%", plain((n * 10.0).round() / 10.0))
        }
        Some(n) if found.is_number() || !money(piece, record).is_empty() => {
            said(n, money(piece, record))
        }
        _ => words(record, &piece.value, now),
    }
}

fn amount(record: &Record, name: &str) -> Option<f64> {
    data::number(data::at(record, name)?)
}

fn address(record: &Record, name: &str) -> String {
    data::at(record, name)
        .filter(|value| is_address(value))
        .and_then(Value::as_str)
        .filter(|text| text.len() <= MAX_ADDRESS)
        .unwrap_or_default()
        .to_string()
}

/// Times with numbers, or numbers alone, which get times in order.
fn points(value: &Value) -> Vec<(i64, f64)> {
    let mut found: Vec<(i64, f64)> = value
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(at, entry)| match entry {
            Value::Array(pair) => {
                let (time, _) = data::moment(pair.first()?)?;
                Some((time.timestamp(), data::number(pair.get(1)?)?))
            }
            entry => Some((at as i64, data::number(entry)?)),
        })
        .collect();
    found.sort_by_key(|(at, _)| *at);
    found
}

/// Every so many of `points`, always with the last.
fn thinned<T: Copy>(points: &[T], most: usize) -> Vec<T> {
    if points.len() <= most {
        return points.to_vec();
    }
    let last = points.len() - 1;
    (0..most).map(|n| points[n * last / (most - 1)]).collect()
}

fn trend(record: &Record, name: &str) -> Vec<f64> {
    let Some(value) = data::at(record, name).filter(|_| !name.is_empty()) else {
        return Vec::new();
    };
    let values: Vec<f64> = points(value).into_iter().map(|(_, v)| v).collect();
    if values.len() < 2 {
        return Vec::new();
    }
    thinned(&values, MAX_TREND)
}

fn one(piece: &Piece, records: &[Record], now: DateTime<Local>) -> Option<Slot> {
    let first = records.first()?;
    let title = |record: &Record| words(record, &piece.title, now);
    let drawn = match piece.kind {
        Kind::Pictures => Drawn::Pictures {
            size: piece.size,
            items: records
                .iter()
                .map(|record| Tile {
                    picture: address(record, &piece.picture),
                    title: title(record),
                    detail: details(record, &piece.detail, now),
                    badge: value(piece, record, now),
                })
                .collect(),
        },
        Kind::Cards => Drawn::Cards {
            size: piece.size,
            items: records
                .iter()
                .map(|record| Line {
                    picture: address(record, &piece.picture),
                    title: title(record),
                    detail: details(record, &piece.detail, now),
                    value: value(piece, record, now),
                    change: amount(record, &piece.change),
                    trend: trend(record, &piece.trend),
                    alert: false,
                })
                .collect(),
        },
        Kind::Number => number(piece, records, now)?,
        Kind::Dial => {
            let n = amount(first, &piece.value)?;
            let of = amount(first, &piece.limit);
            // Without a limit it is a percentage.
            let whole = of.filter(|of| *of > 0.0).unwrap_or(100.0);
            let said_of = of.map(|of| format!("of {}", said(of, money(piece, first))));
            let detail = [
                said_of.unwrap_or_default(),
                details(first, &piece.detail, now),
            ];
            Drawn::Dial {
                share: (n / whole).clamp(0.0, 10.0),
                value: match of {
                    Some(_) => value(piece, first, now),
                    None => format!("{}%", plain((n * 10.0).round() / 10.0)),
                },
                detail: detail.join(" ").trim().to_string(),
            }
        }
        Kind::Bars | Kind::Pie => return chart(piece, records, now),
        Kind::Line => {
            let mut all = match piece.trend.is_empty() {
                false => points(data::at(first, &piece.trend)?),
                true => records
                    .iter()
                    .filter_map(|record| {
                        let (at, _) = data::moment(data::at(record, &piece.when)?)?;
                        Some((at.timestamp(), amount(record, &piece.value)?))
                    })
                    .collect(),
            };
            all.sort_by_key(|(at, _)| *at);
            all.dedup_by_key(|(at, _)| *at);
            if all.len() < 2 {
                return None;
            }
            Drawn::Line {
                points: thinned(&all, MAX_LINE),
                money: money(piece, first).to_string(),
            }
        }
        Kind::Timeline => Drawn::Timeline {
            items: records
                .iter()
                .map(|record| Event {
                    when: words(record, &piece.when, now),
                    title: title(record),
                    detail: details(record, &piece.detail, now),
                    ahead: data::at(record, &piece.when)
                        .and_then(data::moment)
                        .is_some_and(|(at, _)| at > now),
                })
                .collect(),
        },
        Kind::Budget => budget(piece, records, now)?,
        Kind::Converter => Drawn::Converter {
            base: first
                .get("base")
                .and_then(Value::as_str)
                .unwrap_or("1")
                .to_string(),
            date: first
                .get("date")
                .map(|_| words(first, "date", now))
                .unwrap_or_default(),
            rates: records
                .iter()
                .filter_map(|record| {
                    let rate = amount(record, &piece.value).filter(|rate| *rate > 0.0)?;
                    Some((title(record), rate))
                })
                .collect(),
        },
        Kind::Calendar => calendar(piece, records, now)?,
        Kind::Countdown => {
            // The next one to come, or the last that was.
            let moments: Vec<(DateTime<Local>, bool, &Record)> = records
                .iter()
                .filter_map(|record| {
                    let (at, timed) = data::moment(data::at(record, &piece.when)?)?;
                    Some((at, timed, record))
                })
                .collect();
            let next = moments.iter().filter(|(at, _, _)| *at > now);
            let (at, timed, record) = next
                .min_by_key(|(at, _, _)| *at)
                .or_else(|| moments.iter().max_by_key(|(at, _, _)| *at))?;
            let date = at.format("%A, %b %-d, %Y").to_string();
            Drawn::Countdown {
                at: at.timestamp(),
                title: title(record),
                date: match timed {
                    true => format!("{date}, {}", crate::hours::time(at)),
                    false => date,
                },
            }
        }
        Kind::Table => {
            let mut columns: Vec<String> = Vec::new();
            for name in &piece.columns {
                let mut label = cut(
                    &heading(name.rsplit('.').next().unwrap_or(name)),
                    MAX_COLUMN,
                );
                if columns.contains(&label) {
                    label = cut(&heading(name), MAX_COLUMN);
                }
                while columns.contains(&label) {
                    label.push('\'');
                }
                columns.push(label);
            }
            let rows = records
                .iter()
                .map(|record| {
                    let cells = piece.columns.iter().map(|name| {
                        let of = Piece {
                            value: name.clone(),
                            ..piece.clone()
                        };
                        let as_money = has_word(name, NUMBERS).is_some();
                        let text = match as_money {
                            true => value(&of, record, now),
                            false => words(record, name, now),
                        };
                        cut(&text, MAX_CELL)
                    });
                    cells.collect()
                })
                .collect();
            return Some(Slot::Table { columns, rows });
        }
        Kind::Facts => {
            let names: Vec<String> = match piece.columns.is_empty() {
                true => data::fields(&records[..1]),
                false => piece.columns.clone(),
            };
            let items: Vec<Row> = names
                .iter()
                .map(|name| Row {
                    label: cut(&heading(name), MAX_ROW_LABEL),
                    value: cut(&words(first, name, now), MAX_ROW_VALUE),
                })
                .filter(|row| !row.value.is_empty() && !row.label.is_empty())
                .take(MAX_ROWS)
                .collect();
            return (!items.is_empty()).then_some(Slot::Rows { items });
        }
        Kind::Status => live::status(piece, records, now),
        // Drawn before, also without records.
        Kind::Log | Kind::Button | Kind::Kanban => return None,
        Kind::Quote => {
            let texts = piece.detail.split(',').filter_map(|name| {
                let text = data::at(first, name)?.as_str()?;
                Some(crate::text::clean_controls(text).into_owned())
            });
            let text = texts.collect::<Vec<_>>().join("\n\n");
            return (!text.is_empty()).then(|| Slot::Text {
                text: cut(&text, MAX_TEXT),
            });
        }
    };
    Some(Slot::Piece { piece: drawn })
}

fn number(piece: &Piece, records: &[Record], now: DateTime<Local>) -> Option<Drawn> {
    let first = records.first()?;
    if piece.how == How::Count {
        return Some(Drawn::Number {
            value: plain(records.len() as f64),
            change: None,
            detail: details(first, &piece.detail, now),
            trend: Vec::new(),
            alert: false,
        });
    }
    if piece.how == How::First {
        return Some(Drawn::Number {
            value: value(piece, first, now),
            change: amount(first, &piece.change),
            detail: details(first, &piece.detail, now),
            trend: trend(first, &piece.trend),
            alert: false,
        });
    }
    // Sums of dollars and euros mean nothing.
    let code = money(piece, first);
    let all: Vec<(f64, Option<f64>)> = records
        .iter()
        .filter(|record| money(piece, record) == code)
        .filter_map(|record| Some((amount(record, &piece.value)?, amount(record, &piece.change))))
        .collect();
    let values = || all.iter().map(|(n, _)| *n);
    let sum: f64 = values().sum();
    let n = match piece.how {
        How::Average => sum / all.len().max(1) as f64,
        How::Highest => values().max_by(f64::total_cmp)?,
        How::Lowest => values().min_by(f64::total_cmp)?,
        _ => sum,
    };
    // How the whole changed, from what each part was before.
    let before: Option<f64> = all
        .iter()
        .map(|(n, change)| {
            change
                .filter(|c| *c > -100.0)
                .map(|c| n / (1.0 + c / 100.0))
        })
        .sum();
    let change = before
        .filter(|before| *before > 0.0 && piece.how == How::Sum && !piece.change.is_empty())
        .map(|before| (sum / before - 1.0) * 100.0);
    let rounded = if n.abs() >= 1.0 {
        (n * 100.0).round() / 100.0
    } else {
        n
    };
    Some(Drawn::Number {
        value: said(rounded, code),
        change,
        detail: String::new(),
        trend: Vec::new(),
        alert: false,
    })
}

fn chart(piece: &Piece, records: &[Record], now: DateTime<Local>) -> Option<Slot> {
    let mut points: Vec<Point> = Vec::new();
    for record in records {
        let Some(value) = amount(record, &piece.value).filter(|v| (0.0..=1e12).contains(v)) else {
            continue;
        };
        let label = cut(&words(record, &piece.title, now), MAX_ROW_LABEL);
        if label.is_empty() {
            continue;
        }
        // Records of the same name are one slice.
        match points.iter_mut().find(|point| point.label == label) {
            Some(point) => point.value += value,
            None => points.push(Point { label, value }),
        }
    }
    let dollars = money(piece, records.first()?) == "USD";
    for point in &mut points {
        point.value = (point.value * 100.0).round() / 100.0;
    }
    // Days stand in order, the newest ones when there are too many.
    let by_day = |record: &Record| {
        let (at, timed) = data::moment(data::at(record, &piece.title)?)?;
        (!timed).then_some(at)
    };
    let days: Option<Vec<DateTime<Local>>> = records.iter().map(by_day).collect();
    if let Some(mut days) = days {
        days.sort();
        let place = |label: &str| {
            let mut all = days.iter();
            all.position(|at| cut(&day(*at, now), MAX_ROW_LABEL) == label)
        };
        points.sort_by_key(|point| place(&point.label));
        points.drain(..points.len().saturating_sub(MAX_SLICES));
    }
    points.truncate(MAX_SLICES);
    (!points.is_empty()).then_some(Slot::Chart {
        shape: match piece.kind {
            Kind::Pie => Shape::Pie,
            _ => Shape::Bars,
        },
        unit: match dollars {
            true => Unit::Usd,
            false => Unit::Count,
        },
        points,
    })
}

fn budget(piece: &Piece, records: &[Record], now: DateTime<Local>) -> Option<Drawn> {
    // Spending of the same category is one line, against its highest limit.
    let mut lines: Vec<(String, f64, f64)> = Vec::new();
    for record in records {
        let label = words(record, &piece.title, now);
        let spent = amount(record, &piece.value).unwrap_or(0.0);
        let limit = amount(record, &piece.limit).unwrap_or(0.0);
        match lines.iter_mut().find(|(l, _, _)| *l == label) {
            Some(line) => {
                line.1 += spent;
                line.2 = line.2.max(limit);
            }
            None => lines.push((label, spent, limit)),
        }
    }
    let code = money(piece, records.first()?);
    let spent = |(label, spent, limit): (String, f64, f64)| {
        let left = limit - spent;
        Spent {
            label,
            said: format!("{} of {}", said(spent, code), said(limit, code)),
            left: match left < -0.005 {
                true => format!("{} over", said(-left, code)),
                false => format!("{} left", said(left.max(0.0), code)),
            },
            share: match limit > 0.0 {
                true => (spent / limit).clamp(0.0, 10.0),
                false => f64::from(u8::from(spent > 0.0)) * 10.0,
            },
        }
    };
    lines.truncate(MAX_SHOWN);
    let whole = lines
        .iter()
        .fold((0.0, 0.0), |(a, b), (_, s, l)| (a + s, b + l));
    Some(Drawn::Budget {
        total: spent(("All together".to_string(), whole.0, whole.1)),
        items: lines.into_iter().map(spent).collect(),
    })
}

fn calendar(piece: &Piece, records: &[Record], now: DateTime<Local>) -> Option<Drawn> {
    let today = now.date_naive();
    // Whole weeks, from a Sunday.
    let start = today.checked_sub_days(Days::new(CALENDAR_DAYS))?;
    let from =
        start.checked_sub_days(Days::new(u64::from(start.weekday().num_days_from_sunday())))?;
    let mut days = vec![0.0; (today - from).num_days() as usize + 1];
    for record in records {
        let Some((at, _)) = data::at(record, &piece.when).and_then(data::moment) else {
            continue;
        };
        let since = (at.date_naive() - from).num_days();
        if let Some(day) = usize::try_from(since).ok().and_then(|n| days.get_mut(n)) {
            *day += match piece.value.is_empty() {
                true => 1.0,
                false => amount(record, &piece.value).unwrap_or(0.0),
            };
        }
    }
    Some(Drawn::Calendar { from, days })
}
