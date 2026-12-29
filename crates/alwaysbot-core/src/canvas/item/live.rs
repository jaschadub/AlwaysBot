//! The pieces that do something: a log to tap, a kanban board whose cards
//! move, a button, status lights, and the tabs and the search box on top.

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, Local};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::data::{self, Record};
use super::draw::{details, plain, said, value, words, Drawn};
use super::{Item, Piece, MAX_SHOWN};
use crate::canvas::cut;
use crate::canvas::feeds::{line, spaced};

/// The most tabs, and columns of a kanban board.
const MAX_TABS: usize = 12;
/// Where a card stands that says nothing about it.
const NO_LANE: &str = "Other";
/// The columns of a board without any of its own.
pub const USUAL_LANES: [&str; 3] = ["To do", "Doing", "Done"];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lane {
    pub name: String,
    pub cards: Vec<Card>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    pub key: String,
    pub title: String,
    pub detail: String,
    pub value: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Light {
    pub label: String,
    /// How it is, in its own word.
    pub state: String,
    pub detail: String,
    pub tone: Lit,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lit {
    Good,
    Warn,
    Bad,
    #[default]
    Unknown,
}

/// What the user picked on top of an item, kept while it is up.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// A value of the item's `tabs` field; all when empty.
    pub tab: String,
    pub text: String,
}

// --- Tabs and search ---------------------------------------------------------------

/// Leaves the records that fit the tab and the words, and draws both. A
/// tab that is gone counts as none.
pub(super) fn find(
    item: &Item,
    records: &mut Vec<Record>,
    found: &Found,
    now: DateTime<Local>,
) -> Option<Drawn> {
    let field = data::field(&data::fields(records), &item.tabs);
    if field.is_none() && !item.search {
        return None;
    }
    let mut counts: Vec<(String, usize)> = Vec::new();
    if let Some(field) = &field {
        for record in records.iter() {
            let name = words(record, field, now);
            match counts.iter_mut().find(|(there, _)| *there == name) {
                Some((_, n)) => *n += 1,
                None if !name.is_empty() => counts.push((name, 1)),
                None => {}
            }
        }
        // The usual ones first; the rest is found by searching.
        counts.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        counts.truncate(MAX_TABS);
    }
    let tab = counts
        .iter()
        .find(|(name, _)| *name == found.tab)
        .map(|(name, _)| name.clone())
        .unwrap_or_default();
    if let Some(field) = field.filter(|_| !tab.is_empty()) {
        records.retain(|record| words(record, &field, now) == tab);
    }
    let text = if item.search { found.text.trim() } else { "" };
    let wanted: Vec<String> = text
        .to_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect();
    if !wanted.is_empty() {
        records.retain(|record| {
            let all = record.values().map(told).collect::<Vec<_>>().join(" ");
            let all = all.to_lowercase();
            wanted.iter().all(|word| all.contains(word))
        });
    }
    Some(Drawn::Finder {
        tabs: counts.into_iter().map(|(name, _)| name).collect(),
        tab,
        search: item.search,
        text: text.to_string(),
        found: records.len(),
    })
}

/// The words in a value; an address is not something to search in.
fn told(value: &Value) -> String {
    match value {
        Value::String(text) if !text.starts_with("https://") => text.clone(),
        Value::Number(n) => n.to_string(),
        Value::Array(list) if list.len() <= 20 => {
            list.iter().map(told).collect::<Vec<_>>().join(" ")
        }
        Value::Object(record) => record.values().map(told).collect::<Vec<_>>().join(" "),
        _ => String::new(),
    }
}

// --- A log -------------------------------------------------------------------------

pub(super) fn log(piece: &Piece, at: usize, records: &[Record], now: DateTime<Local>) -> Drawn {
    let when = |record: &Record| Some(data::moment(record.get("when")?)?.0);
    let number = |record: &Record| data::number(record.get("amount")?);
    let of = |fits: &dyn Fn(DateTime<Local>) -> bool| {
        let all = records.iter().filter(|r| when(r).is_some_and(fits));
        let some: Vec<&Record> = all.collect();
        let numbers: Vec<f64> = some.iter().filter_map(|r| number(r)).collect();
        // Without amounts, how often counts.
        match numbers.is_empty() && !some.is_empty() {
            true => some.len() as f64,
            false => (numbers.iter().sum::<f64>() * 100.0).round() / 100.0,
        }
    };
    let today = of(&|at| at.date_naive() == now.date_naive());
    // "USD" is written as money, wherever the design put it.
    let is_money = data::currency(&piece.unit.to_lowercase()).is_some();
    let (unit, money) = match piece.unit.as_str() {
        unit if is_money && piece.money.is_empty() => (String::new(), unit.to_uppercase()),
        "" => (String::new(), piece.money.clone()),
        unit => (format!(" {unit}"), piece.money.clone()),
    };
    let write = |n: f64| match money.is_empty() {
        true => plain(n),
        false => said(n, &money),
    };
    let detail = match piece.goal {
        0 => {
            let month = of(&|at| (at.year(), at.month()) == (now.year(), now.month()));
            format!("today{unit} · {} this month", write(month))
        }
        goal => format!("of {}{unit} today", write(goal as f64)),
    };
    let last = records
        .iter()
        .filter_map(|record| Some((when(record)?, record)))
        .max_by_key(|(at, _)| *at)
        .map(|(at, record)| {
            let what = words(record, "what", now);
            let much = number(record).map(write).unwrap_or_default();
            let parts = [what, much, crate::canvas::feeds::when(at, now)];
            let parts: Vec<String> = parts.into_iter().filter(|p| !p.is_empty()).collect();
            line(&parts.join(", "), 160)
        });
    let hint = match (money.is_empty(), piece.taps.is_empty()) {
        (false, _) => "What and how much: lunch 12.50",
        (true, _) => "Something else: what, and how much",
    };
    Drawn::Log {
        at,
        taps: piece.taps.iter().map(|tap| tap.label.clone()).collect(),
        hint: hint.to_string(),
        total: write(today),
        detail,
        share: (piece.goal > 0).then(|| (today / piece.goal as f64).clamp(0.0, 10.0)),
        last: last.unwrap_or_default(),
    }
}

/// What was typed into a log's box: words, and one number among them.
pub fn typed(text: &str) -> Option<(String, String)> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let number = |word: &&str| data::number_in(word).is_some_and(|n| n.abs() < 1e9);
    // "lunch 12.50" and "12.50 lunch", rather than "2 coffees 7.40".
    let at = match words.iter().rposition(&number) {
        Some(last) if last + 1 == words.len() => Some(last),
        _ => words.iter().position(number),
    };
    let amount = at.and_then(|at| data::number_in(words[at]));
    let what: Vec<&str> = words
        .iter()
        .enumerate()
        .filter(|(n, _)| Some(*n) != at)
        .map(|(_, word)| *word)
        .collect();
    let what = cut(&what.join(" "), 80);
    (!what.is_empty() || amount.is_some())
        .then(|| (what, amount.map(|n| n.to_string()).unwrap_or_default()))
}

// --- A kanban board ----------------------------------------------------------------

const LANES: &[&str] = &[
    "lane", "status", "state", "stage", "phase", "progress", "column", "priority",
];

/// The field a board's columns come from when nobody said: one that sounds
/// like it, or one with a few values many records share.
pub(super) fn lane_field(records: &[Record], fields: &[String], title: &str) -> Option<String> {
    let known = LANES.iter().find_map(|word| {
        let mut named = fields.iter();
        named.find(|name| spaced(name).split(' ').any(|part| part == *word))
    });
    known.cloned().or_else(|| {
        let few = |name: &&String| {
            let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
            for record in records {
                match data::at(record, name) {
                    Some(Value::String(text)) => *counts.entry(text).or_default() += 1,
                    _ => return false,
                }
            }
            (2..=6).contains(&counts.len()) && records.len() >= counts.len() * 2
        };
        fields
            .iter()
            .filter(|name| *name != title)
            .find(few)
            .cloned()
    })
}

/// How a board tells its cards apart.
pub fn key(record: &Record, title: &str) -> String {
    let id = record.get("id").map(told).filter(|id| !id.is_empty());
    cut(
        &id.unwrap_or_else(|| told(record.get(title).unwrap_or(&Value::Null))),
        120,
    )
}

/// The columns of a board, whatever the search leaves of its cards.
pub(super) fn lanes(
    item: &Item,
    piece: &Piece,
    records: &[Record],
    now: DateTime<Local>,
) -> Vec<String> {
    match kanban(item, piece, 0, records, now) {
        Drawn::Kanban { lanes, .. } if !records.is_empty() => {
            lanes.into_iter().map(|lane| lane.name).collect()
        }
        _ => piece.lanes.clone(),
    }
}

/// How far along the work in a column is.
fn stage(lane: &str) -> u8 {
    match spaced(lane).as_str() {
        "backlog" | "ideas" | "later" => 0,
        "to do" | "todo" | "open" | "new" | "planned" | "next" => 1,
        "done" | "closed" | "finished" | "complete" | "completed" | "shipped" => 4,
        "blocked" | "waiting" | "on hold" | "review" | "in review" => 3,
        _ => 2,
    }
}

pub(super) fn kanban(
    item: &Item,
    piece: &Piece,
    at: usize,
    records: &[Record],
    now: DateTime<Local>,
) -> Drawn {
    let list = item.list_of(piece);
    let mut lanes: Vec<Lane> = piece
        .lanes
        .iter()
        .map(|name| Lane {
            name: name.trim().to_string(),
            cards: Vec::new(),
        })
        .collect();
    if lanes.is_empty() && (list.is_some() || piece.by.is_empty()) {
        lanes.extend(USUAL_LANES.map(|name| Lane {
            name: name.to_string(),
            cards: Vec::new(),
        }));
    }
    for record in records {
        let name = match piece.by.as_str() {
            "" => lanes[0].name.clone(),
            by => cut(&words(record, by, now), 40),
        };
        let name = match name.is_empty() {
            true if list.is_some() => lanes[0].name.clone(),
            true => NO_LANE.to_string(),
            false => name,
        };
        let same = |lane: &Lane| spaced(&lane.name) == spaced(&name);
        let to = lanes.iter().position(same).unwrap_or_else(|| {
            if lanes.len() < MAX_TABS {
                let cards = Vec::new();
                lanes.push(Lane { name, cards });
            }
            lanes.len() - 1
        });
        let title = words(record, &piece.title, now);
        let mut card = Card {
            key: key(record, &piece.title),
            title: if title.is_empty() {
                "…".to_string()
            } else {
                title
            },
            detail: details(record, &piece.detail, now),
            value: value(piece, record, now),
        };
        // Two of the same name are still two cards.
        let there = |key: &str| lanes.iter().flat_map(|l| &l.cards).any(|c| c.key == key);
        let first = card.key.clone();
        for n in 2..=records.len() + 1 {
            if !there(&card.key) {
                break;
            }
            card.key = format!("{first}~{n}");
        }
        if lanes[to].cards.len() < MAX_SHOWN {
            lanes[to].cards.push(card);
        }
    }
    // Columns named by the data come in the order work goes through them.
    if piece.lanes.is_empty() {
        lanes.sort_by_key(|lane| stage(&lane.name));
    }
    Drawn::Kanban {
        at,
        own: list.is_some(),
        source: item.source_of(piece).who(),
        lanes,
    }
}

// --- Lights ------------------------------------------------------------------------

const GOOD: &[&str] = &[
    "up",
    "ok",
    "okay",
    "online",
    "healthy",
    "passing",
    "passed",
    "success",
    "successful",
    "succeeded",
    "done",
    "running",
    "active",
    "good",
    "fresh",
    "operational",
    "available",
    "connected",
    "open",
    "true",
    "yes",
    "completed",
    "green",
];
const WARN: &[&str] = &[
    "slow",
    "warning",
    "warn",
    "degraded",
    "stale",
    "old",
    "pending",
    "waiting",
    "queued",
    "paused",
    "starting",
    "maintenance",
    "partial",
    "yellow",
    "unstable",
];
const BAD: &[&str] = &[
    "down",
    "failed",
    "failing",
    "failure",
    "error",
    "offline",
    "missing",
    "critical",
    "crashed",
    "stopped",
    "dead",
    "unhealthy",
    "outage",
    "unavailable",
    "unreachable",
    "disconnected",
    "false",
    "no",
    "expired",
    "red",
    "broken",
];

/// How a word or a web server's number is meant.
pub fn lit(state: &str) -> Lit {
    let state = state.trim().to_lowercase();
    if let Ok(code) = state.parse::<u16>() {
        return match code {
            200..=399 => Lit::Good,
            400..=599 => Lit::Bad,
            _ => Lit::Unknown,
        };
    }
    let words: Vec<&str> = state.split(|c: char| !c.is_alphanumeric()).collect();
    let has = |list: &[&str]| words.iter().any(|w| list.contains(w));
    let not = words.iter().any(|w| matches!(*w, "not" | "non" | "un"));
    match (has(BAD), has(WARN), has(GOOD)) {
        (true, _, _) => Lit::Bad,
        (_, true, _) => Lit::Warn,
        (_, _, true) if not => Lit::Bad,
        (_, _, true) => Lit::Good,
        _ => Lit::Unknown,
    }
}

pub(super) fn status(piece: &Piece, records: &[Record], now: DateTime<Local>) -> Drawn {
    let lights = records.iter().map(|record| {
        let state = data::at(record, &piece.value)
            .map(told_state)
            .unwrap_or_default();
        Light {
            label: words(record, &piece.title, now),
            detail: details(record, &piece.detail, now),
            tone: lit(&state),
            state: match state.is_empty() {
                true => "unknown".to_string(),
                false => line(&state, 40),
            },
        }
    });
    Drawn::Status {
        items: lights.collect(),
    }
}

fn told_state(value: &Value) -> String {
    match value {
        Value::Bool(true) => "ok".to_string(),
        Value::Bool(false) => "down".to_string(),
        value => told(value),
    }
}

/// The field with a state in it.
pub(super) fn state_field(records: &[Record], fields: &[String]) -> Option<String> {
    let known = ["state", "status", "health", "conclusion", "up", "online"];
    let named = known.iter().find_map(|word| {
        let mut all = fields.iter();
        all.find(|name| spaced(name).split(' ').any(|part| part == *word))
    });
    let reads = |name: &&String| {
        records.iter().all(|record| {
            let state = data::at(record, name).map(told_state).unwrap_or_default();
            state.parse::<f64>().is_err() && lit(&state) != Lit::Unknown
        })
    };
    named.or_else(|| fields.iter().find(reads)).cloned()
}
