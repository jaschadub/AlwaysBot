//! What a sheet holds, as data: a tree of known parts and the values they
//! show. The format is a closed profile of the A2UI 1.0 messages (create a
//! surface, replace a part, replace a value, delete), so programs that
//! speak it can put a sheet on the canvas. It has no place for markup,
//! styles, scripts or commands, and the only addresses are of pictures,
//! which load as in the chat: a message with anything this version does not
//! know is refused whole.
//!
//! Everything from outside goes through [`decode`] (size, nesting, repeated
//! or reserved keys, unknown fields) and [`Surface::check`] (the tree and
//! its values fit together). [`Surface::apply`] works on a copy, so a
//! refused change leaves the sheet as it was.

use std::collections::{BTreeMap, BTreeSet};

use serde::de::{DeserializeSeed, Error as _, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::item::draw::Drawn;
use super::logs::{self, Event};
use super::music;
use super::panel;
use super::weather;

/// The set of parts a sheet may use. A name, never fetched.
pub const CATALOG: &str = "https://alwaysbot.org/schemas/canvas/v1/catalog.json";
/// The protocol version on every message.
pub const VERSION: &str = "1.0";
/// The part every sheet starts from.
pub const ROOT: &str = "root";

/// The largest message, and the largest sheet from outside, in bytes.
pub const MAX_BYTES: usize = 65_536;
const MAX_NESTING: usize = 20;
pub const MAX_PARTS: usize = 48;
/// The most parts directly inside another.
pub const MAX_CHILDREN: usize = 16;
/// How deep parts may sit in each other, the root included.
const MAX_DEPTH: usize = 6;
pub const MAX_TEXT: usize = 4096;
pub const MAX_TITLE: usize = 96;
pub const MAX_LABEL: usize = 96;
pub const MAX_ROWS: usize = 32;
pub const MAX_POINTS: usize = 180;
pub const MAX_METERS: usize = 24;
/// The most entries of a pie or of bars.
pub const MAX_SLICES: usize = 24;
pub const MAX_COLUMNS: usize = 10;
pub const MAX_TABLE_ROWS: usize = 100;
pub const MAX_COLUMN: usize = 48;
pub const MAX_CELL: usize = 180;
pub const MAX_CHECKS: usize = 40;
pub const MAX_CHECK: usize = 200;
pub const MAX_ROW_LABEL: usize = 64;
pub const MAX_ROW_VALUE: usize = 160;
const MAX_NOTE: usize = 2048;
const MAX_VALUE: f64 = 1e12;

/// Why a message was refused. `at` names the place, never the value, so
/// it can be logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: &'static str,
    pub at: String,
    pub why: String,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.why)?;
        if !self.at.is_empty() {
            write!(f, " ({})", self.at)?;
        }
        Ok(())
    }
}

impl std::error::Error for Refusal {}

fn refuse<T>(code: &'static str, at: &str, why: impl Into<String>) -> Result<T, Refusal> {
    Err(Refusal {
        code,
        at: at.to_string(),
        why: why.into(),
    })
}

/// A value in a sheet's data, by the name of the part that shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    #[serde(rename = "@path")]
    pub path: String,
}

impl Binding {
    fn to(id: &str) -> Self {
        Self {
            path: format!("/slots/{id}"),
        }
    }
}

/// What a button asks for. The host words the button itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Intent {
    Refresh,
    Explain,
    Compare,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventName {
    pub name: Intent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub event: EventName,
}

/// One part of a sheet. Those with `data` show the value of the same name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "component", deny_unknown_fields)]
pub enum Part {
    InfoSheet {
        id: String,
        title: String,
        children: Vec<String>,
    },
    Stack {
        id: String,
        children: Vec<String>,
    },
    Columns {
        id: String,
        children: Vec<String>,
        columns: u8,
    },
    Text {
        id: String,
        label: String,
        data: Binding,
    },
    Metric {
        id: String,
        label: String,
        data: Binding,
    },
    Rows {
        id: String,
        label: String,
        data: Binding,
    },
    Trend {
        id: String,
        label: String,
        data: Binding,
    },
    Meters {
        id: String,
        label: String,
        data: Binding,
    },
    Chart {
        id: String,
        label: String,
        data: Binding,
    },
    Table {
        id: String,
        label: String,
        data: Binding,
    },
    Checklist {
        id: String,
        label: String,
        data: Binding,
    },
    Notes {
        id: String,
        label: String,
        data: Binding,
    },
    Playlist {
        id: String,
        label: String,
        data: Binding,
    },
    Evidence {
        id: String,
        label: String,
        data: Binding,
    },
    Choice {
        id: String,
        label: String,
        data: Binding,
    },
    Log {
        id: String,
        label: String,
        data: Binding,
    },
    Weather {
        id: String,
        label: String,
        data: Binding,
    },
    Music {
        id: String,
        label: String,
        data: Binding,
    },
    Panel {
        id: String,
        label: String,
        data: Binding,
    },
    Piece {
        id: String,
        label: String,
        data: Binding,
    },
    Request {
        id: String,
        action: Action,
    },
}

impl Part {
    pub fn id(&self) -> &str {
        match self {
            Part::InfoSheet { id, .. }
            | Part::Stack { id, .. }
            | Part::Columns { id, .. }
            | Part::Text { id, .. }
            | Part::Metric { id, .. }
            | Part::Rows { id, .. }
            | Part::Trend { id, .. }
            | Part::Meters { id, .. }
            | Part::Chart { id, .. }
            | Part::Table { id, .. }
            | Part::Checklist { id, .. }
            | Part::Notes { id, .. }
            | Part::Playlist { id, .. }
            | Part::Evidence { id, .. }
            | Part::Choice { id, .. }
            | Part::Log { id, .. }
            | Part::Weather { id, .. }
            | Part::Music { id, .. }
            | Part::Panel { id, .. }
            | Part::Piece { id, .. }
            | Part::Request { id, .. } => id,
        }
    }

    /// Its name in the format, such as "Table".
    pub fn kind(&self) -> &'static str {
        match self {
            Part::InfoSheet { .. } => "InfoSheet",
            Part::Stack { .. } => "Stack",
            Part::Columns { .. } => "Columns",
            Part::Text { .. } => "Text",
            Part::Metric { .. } => "Metric",
            Part::Rows { .. } => "Rows",
            Part::Trend { .. } => "Trend",
            Part::Meters { .. } => "Meters",
            Part::Chart { .. } => "Chart",
            Part::Table { .. } => "Table",
            Part::Checklist { .. } => "Checklist",
            Part::Notes { .. } => "Notes",
            Part::Playlist { .. } => "Playlist",
            Part::Evidence { .. } => "Evidence",
            Part::Choice { .. } => "Choice",
            Part::Log { .. } => "Log",
            Part::Weather { .. } => "Weather",
            Part::Music { .. } => "Music",
            Part::Panel { .. } => "Panel",
            Part::Piece { .. } => "Piece",
            Part::Request { .. } => "Request",
        }
    }

    pub fn children(&self) -> &[String] {
        match self {
            Part::InfoSheet { children, .. }
            | Part::Stack { children, .. }
            | Part::Columns { children, .. } => children,
            _ => &[],
        }
    }

    /// The label and the value's place, for a part that shows a value.
    pub fn shows(&self) -> Option<(&str, &Binding)> {
        match self {
            Part::Text { label, data, .. }
            | Part::Metric { label, data, .. }
            | Part::Rows { label, data, .. }
            | Part::Trend { label, data, .. }
            | Part::Meters { label, data, .. }
            | Part::Chart { label, data, .. }
            | Part::Table { label, data, .. }
            | Part::Checklist { label, data, .. }
            | Part::Notes { label, data, .. }
            | Part::Playlist { label, data, .. }
            | Part::Evidence { label, data, .. }
            | Part::Choice { label, data, .. }
            | Part::Log { label, data, .. }
            | Part::Weather { label, data, .. }
            | Part::Music { label, data, .. }
            | Part::Panel { label, data, .. }
            | Part::Piece { label, data, .. } => Some((label, data)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    Usd,
    Count,
    Pct,
    Ms,
    Gib,
    Seconds,
}

/// How a chart is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    Pie,
    Bars,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    #[default]
    Neutral,
    Positive,
    Caution,
    Negative,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub label: String,
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Meter {
    pub label: String,
    pub percent: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub key: String,
    pub label: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub key: String,
    pub title: String,
    pub artist: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    #[serde(rename = "ref")]
    pub reference: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opt {
    pub key: String,
    pub label: String,
}

/// The value a part shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum Slot {
    Text {
        text: String,
    },
    Metric {
        value: f64,
        unit: Unit,
        tone: Tone,
    },
    Rows {
        items: Vec<Row>,
    },
    Trend {
        unit: Unit,
        points: Vec<Point>,
    },
    Meters {
        items: Vec<Meter>,
    },
    Chart {
        shape: Shape,
        unit: Unit,
        points: Vec<Point>,
    },
    Table {
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Checklist {
        items: Vec<Check>,
    },
    Notes {
        initial: String,
    },
    Playlist {
        tracks: Vec<Track>,
    },
    Evidence {
        items: Vec<Source>,
    },
    Choice {
        items: Vec<Opt>,
        selected: String,
    },
    Log {
        events: Vec<Event>,
    },
    Weather {
        card: Box<weather::Card>,
    },
    Music {
        card: music::Card,
    },
    /// Something to press: a timer, the house, the news.
    Panel {
        card: panel::Card,
    },
    /// A ready-made piece of an item the user designed.
    Piece {
        piece: Drawn,
    },
}

impl Slot {
    pub fn kind(&self) -> &'static str {
        match self {
            Slot::Text { .. } => "Text",
            Slot::Metric { .. } => "Metric",
            Slot::Rows { .. } => "Rows",
            Slot::Trend { .. } => "Trend",
            Slot::Meters { .. } => "Meters",
            Slot::Chart { .. } => "Chart",
            Slot::Table { .. } => "Table",
            Slot::Checklist { .. } => "Checklist",
            Slot::Notes { .. } => "Notes",
            Slot::Playlist { .. } => "Playlist",
            Slot::Evidence { .. } => "Evidence",
            Slot::Choice { .. } => "Choice",
            Slot::Log { .. } => "Log",
            Slot::Weather { .. } => "Weather",
            Slot::Music { .. } => "Music",
            Slot::Panel { .. } => "Panel",
            Slot::Piece { .. } => "Piece",
        }
    }

    /// The part that shows this value.
    pub fn part(&self, id: &str, label: &str) -> Part {
        let id = id.to_string();
        let label = super::cut(label, MAX_LABEL);
        let data = Binding::to(&id);
        match self {
            Slot::Text { .. } => Part::Text { id, label, data },
            Slot::Metric { .. } => Part::Metric { id, label, data },
            Slot::Rows { .. } => Part::Rows { id, label, data },
            Slot::Trend { .. } => Part::Trend { id, label, data },
            Slot::Meters { .. } => Part::Meters { id, label, data },
            Slot::Chart { .. } => Part::Chart { id, label, data },
            Slot::Table { .. } => Part::Table { id, label, data },
            Slot::Checklist { .. } => Part::Checklist { id, label, data },
            Slot::Notes { .. } => Part::Notes { id, label, data },
            Slot::Playlist { .. } => Part::Playlist { id, label, data },
            Slot::Evidence { .. } => Part::Evidence { id, label, data },
            Slot::Choice { .. } => Part::Choice { id, label, data },
            Slot::Log { .. } => Part::Log { id, label, data },
            Slot::Weather { .. } => Part::Weather { id, label, data },
            Slot::Music { .. } => Part::Music { id, label, data },
            Slot::Panel { .. } => Part::Panel { id, label, data },
            Slot::Piece { .. } => Part::Piece { id, label, data },
        }
    }

    fn check(&self, at: &str) -> Result<(), Refusal> {
        let value = |n: f64| -> Result<(), Refusal> {
            if n.is_finite() && n.abs() <= MAX_VALUE {
                Ok(())
            } else {
                refuse("invalid_schema", at, "a number is out of range")
            }
        };
        match self {
            Slot::Text { text } => length(text, 0, MAX_TEXT, at),
            Slot::Metric { value: n, .. } => value(*n),
            Slot::Rows { items } => {
                count(items.len(), 1, MAX_ROWS, at)?;
                items.iter().try_for_each(|row| {
                    length(&row.label, 1, MAX_ROW_LABEL, at)?;
                    length(&row.value, 0, MAX_ROW_VALUE, at)
                })
            }
            Slot::Trend { points, .. } => {
                count(points.len(), 2, MAX_POINTS, at)?;
                points.iter().try_for_each(|point| {
                    length(&point.label, 1, 32, at)?;
                    value(point.value)
                })
            }
            Slot::Meters { items } => {
                count(items.len(), 1, MAX_METERS, at)?;
                items.iter().try_for_each(|meter| {
                    length(&meter.label, 1, MAX_ROW_LABEL, at)?;
                    if (0.0..=100.0).contains(&meter.percent) {
                        Ok(())
                    } else {
                        refuse("invalid_schema", at, "a percentage is not from 0 to 100")
                    }
                })
            }
            Slot::Chart { points, .. } => {
                count(points.len(), 1, MAX_SLICES, at)?;
                points.iter().try_for_each(|point| {
                    length(&point.label, 1, MAX_ROW_LABEL, at)?;
                    value(point.value)?;
                    if point.value < 0.0 {
                        return refuse("invalid_schema", at, "a chart has no negative numbers");
                    }
                    Ok(())
                })
            }
            Slot::Table { columns, rows } => {
                count(columns.len(), 1, MAX_COLUMNS, at)?;
                count(rows.len(), 0, MAX_TABLE_ROWS, at)?;
                for column in columns {
                    length(column, 1, MAX_COLUMN, at)?;
                }
                distinct(columns.iter(), at, "two columns have the same name")?;
                for row in rows {
                    if row.len() != columns.len() {
                        return refuse(
                            "invalid_graph",
                            at,
                            "a row does not have one cell for each column",
                        );
                    }
                    for cell in row {
                        length(cell, 0, MAX_CELL, at)?;
                    }
                }
                Ok(())
            }
            Slot::Checklist { items } => {
                count(items.len(), 1, MAX_CHECKS, at)?;
                for item in items {
                    name(&item.key, at)?;
                    length(&item.label, 1, MAX_CHECK, at)?;
                }
                keys(items.iter().map(|item| &item.key), at)
            }
            Slot::Notes { initial } => length(initial, 0, MAX_NOTE, at),
            Slot::Playlist { tracks } => {
                count(tracks.len(), 1, 50, at)?;
                for track in tracks {
                    name(&track.key, at)?;
                    length(&track.title, 1, 120, at)?;
                    length(&track.artist, 1, 120, at)?;
                }
                keys(tracks.iter().map(|track| &track.key), at)
            }
            Slot::Evidence { items } => {
                count(items.len(), 1, 16, at)?;
                items.iter().try_for_each(|item| {
                    name(&item.reference, at)?;
                    length(&item.label, 1, MAX_LABEL, at)
                })
            }
            Slot::Log { events } => {
                count(events.len(), 1, logs::MAX_EVENTS, at)?;
                events.iter().try_for_each(|event| {
                    length(&event.day, 0, logs::MAX_WHEN, at)?;
                    length(&event.time, 0, logs::MAX_WHEN, at)?;
                    length(&event.source, 0, logs::MAX_EVENT_SOURCE, at)?;
                    length(&event.text, 1, logs::MAX_EVENT, at)?;
                    count(event.times as usize, 1, logs::MAX_TIMES as usize, at)
                })
            }
            Slot::Piece { piece } => piece
                .check()
                .or_else(|why| refuse("invalid_schema", at, why)),
            Slot::Weather { card } => card
                .check()
                .or_else(|why| refuse("invalid_schema", at, why)),
            Slot::Music { card } => card
                .check()
                .or_else(|why| refuse("invalid_schema", at, why)),
            Slot::Panel { card } => card
                .check()
                .or_else(|why| refuse("invalid_schema", at, why)),
            Slot::Choice { items, selected } => {
                count(items.len(), 2, 8, at)?;
                for item in items {
                    name(&item.key, at)?;
                    length(&item.label, 1, 72, at)?;
                }
                keys(items.iter().map(|item| &item.key), at)?;
                if items.iter().any(|item| item.key == *selected) {
                    Ok(())
                } else {
                    refuse("invalid_graph", at, "the selected choice is not offered")
                }
            }
        }
    }
}

fn length(text: &str, least: usize, most: usize, at: &str) -> Result<(), Refusal> {
    let n = text.chars().count();
    if n < least {
        refuse("invalid_schema", at, "a text is empty")
    } else if n > most {
        refuse(
            "quota_exceeded",
            at,
            format!("a text is longer than {most} characters"),
        )
    } else {
        Ok(())
    }
}

fn count(n: usize, least: usize, most: usize, at: &str) -> Result<(), Refusal> {
    if (least..=most).contains(&n) {
        Ok(())
    } else {
        refuse(
            "quota_exceeded",
            at,
            format!("there must be {least} to {most} entries, not {n}"),
        )
    }
}

fn distinct<'a>(
    items: impl Iterator<Item = &'a String>,
    at: &str,
    why: &str,
) -> Result<(), Refusal> {
    let mut seen = BTreeSet::new();
    for item in items {
        if !seen.insert(item) {
            return refuse("invalid_graph", at, why);
        }
    }
    Ok(())
}

fn keys<'a>(items: impl Iterator<Item = &'a String>, at: &str) -> Result<(), Refusal> {
    distinct(items, at, "two entries have the same key")
}

/// Whether `text` may name a part, a value or an entry.
fn is_name(text: &str) -> bool {
    let mut bytes = text.bytes();
    text.len() <= 48
        && bytes
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !RESERVED.contains(&text)
}

fn name(text: &str, at: &str) -> Result<(), Refusal> {
    if is_name(text) {
        Ok(())
    } else {
        refuse(
            "invalid_schema",
            at,
            "a name must be 1 to 48 letters, digits or underscores, not starting with a digit",
        )
    }
}

/// Whether `id` may name a sheet: `s_` and lowercase letters, digits or
/// underscores.
pub fn is_surface_id(id: &str) -> bool {
    id.len() <= 64
        && id.strip_prefix("s_").is_some_and(|rest| {
            !rest.is_empty()
                && rest
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub slots: BTreeMap<String, Slot>,
}

/// A whole sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Surface {
    pub surface_id: String,
    pub catalog_id: String,
    pub send_data_model: bool,
    pub components: Vec<Part>,
    pub data_model: Model,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PartsUpdate {
    surface_id: String,
    components: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DataUpdate {
    surface_id: String,
    path: String,
    value: Slot,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Deletion {
    surface_id: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Envelope {
    version: String,
    create_surface: Option<Surface>,
    update_components: Option<PartsUpdate>,
    update_data_model: Option<DataUpdate>,
    delete_surface: Option<Deletion>,
}

/// What a message asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Create(Surface),
    /// Replace these parts, by name; their kind stays.
    Parts {
        surface: String,
        parts: Vec<Part>,
    },
    /// Replace one value by another of the same kind.
    Value {
        surface: String,
        slot: String,
        value: Slot,
    },
    Delete {
        surface: String,
    },
}

impl Message {
    pub fn surface_id(&self) -> &str {
        match self {
            Message::Create(surface) => &surface.surface_id,
            Message::Parts { surface, .. }
            | Message::Value { surface, .. }
            | Message::Delete { surface } => surface,
        }
    }
}

/// Reads one message, strictly.
pub fn decode(bytes: &[u8]) -> Result<Message, Refusal> {
    let value = parse(bytes)?;
    let Some(object) = value.as_object() else {
        return refuse("invalid_schema", "", "the message is not a JSON object");
    };
    if object.values().any(Value::is_null) {
        return refuse("invalid_schema", "", "a field is null");
    }
    let envelope: Envelope = serde_json::from_value(value).map_err(|e| Refusal {
        code: "invalid_schema",
        at: String::new(),
        why: format!("the message is not one the canvas knows: {e}"),
    })?;
    if envelope.version != VERSION {
        return refuse(
            "invalid_schema",
            "/version",
            format!("the version must be \"{VERSION}\""),
        );
    }
    let message = match (
        envelope.create_surface,
        envelope.update_components,
        envelope.update_data_model,
        envelope.delete_surface,
    ) {
        (Some(surface), None, None, None) => {
            surface.check()?;
            surface.fits()?;
            Message::Create(surface)
        }
        (None, Some(update), None, None) => {
            count(update.components.len(), 1, MAX_PARTS, "/updateComponents")?;
            Message::Parts {
                surface: update.surface_id,
                parts: update.components,
            }
        }
        (None, None, Some(update), None) => {
            let at = "/updateDataModel";
            let Some(slot) = update.path.strip_prefix("/slots/").filter(|s| is_name(s)) else {
                return refuse("invalid_schema", at, "the path must be /slots/<name>");
            };
            update.value.check(at)?;
            Message::Value {
                surface: update.surface_id,
                slot: slot.to_string(),
                value: update.value,
            }
        }
        (None, None, None, Some(deletion)) => Message::Delete {
            surface: deletion.surface_id,
        },
        _ => {
            return refuse(
                "invalid_schema",
                "",
                "a message holds exactly one of createSurface, updateComponents, \
                 updateDataModel and deleteSurface",
            )
        }
    };
    if !is_surface_id(message.surface_id()) {
        return refuse(
            "invalid_schema",
            "/surfaceId",
            "a sheet's id is s_ and up to 62 lowercase letters, digits or underscores",
        );
    }
    Ok(message)
}

impl Surface {
    /// A sheet from values in reading order. Many parts are grouped, so
    /// none has more children than allowed.
    pub fn new(id: &str, title: &str, items: Vec<(String, String, Slot)>) -> Self {
        let mut parts = Vec::new();
        let mut slots = BTreeMap::new();
        let mut names = Vec::new();
        for (id, label, slot) in items {
            parts.push(slot.part(&id, &label));
            names.push(id.clone());
            slots.insert(id, slot);
        }
        let mut groups = Vec::new();
        let children = if names.len() <= MAX_CHILDREN {
            names
        } else {
            let groups_needed = names.chunks(MAX_CHILDREN);
            groups_needed
                .enumerate()
                .map(|(n, chunk)| {
                    let id = format!("group_{n}");
                    groups.push(Part::Stack {
                        id: id.clone(),
                        children: chunk.to_vec(),
                    });
                    id
                })
                .collect()
        };
        let title = super::cut(title.trim(), MAX_TITLE);
        let mut components = vec![Part::InfoSheet {
            id: ROOT.to_string(),
            title: if title.is_empty() {
                "Sheet".to_string()
            } else {
                title
            },
            children,
        }];
        components.extend(groups);
        components.extend(parts);
        Self {
            surface_id: id.to_string(),
            catalog_id: CATALOG.to_string(),
            send_data_model: false,
            components,
            data_model: Model { slots },
        }
    }

    pub fn title(&self) -> &str {
        self.components
            .iter()
            .find_map(|part| match part {
                Part::InfoSheet { title, .. } => Some(title.as_str()),
                _ => None,
            })
            .unwrap_or("Sheet")
    }

    pub fn part(&self, id: &str) -> Option<&Part> {
        self.components.iter().find(|part| part.id() == id)
    }

    pub fn slot(&self, id: &str) -> Option<&Slot> {
        self.data_model.slots.get(id)
    }

    /// The parts with a value, in reading order, with their label.
    pub fn reading(&self) -> Vec<(&str, &str, &Slot)> {
        let mut out = Vec::new();
        self.read_from(ROOT, 1, &mut out);
        out
    }

    fn read_from<'a>(
        &'a self,
        id: &str,
        depth: usize,
        out: &mut Vec<(&'a str, &'a str, &'a Slot)>,
    ) {
        let Some(part) = self.part(id).filter(|_| depth <= MAX_DEPTH) else {
            return;
        };
        if let (Some((label, _)), Some(slot)) = (part.shows(), self.slot(id)) {
            out.push((part.id(), label, slot));
        }
        for child in part.children() {
            self.read_from(child, depth + 1, out);
        }
    }

    /// Whether the parts and their values fit together: one root, every
    /// part reachable once, no loops, and each value used by the one part
    /// of its kind.
    pub fn check(&self) -> Result<(), Refusal> {
        if self.catalog_id != CATALOG {
            return refuse(
                "unsupported_catalog",
                "/catalogId",
                format!("the catalog must be {CATALOG}"),
            );
        }
        if self.send_data_model {
            return refuse(
                "invalid_schema",
                "/sendDataModel",
                "a sheet never sends its data back",
            );
        }
        count(self.components.len(), 1, MAX_PARTS, "/components")?;
        let mut parts: BTreeMap<&str, &Part> = BTreeMap::new();
        for part in &self.components {
            let at = format!("/components/{}", part.id());
            name(part.id(), "/components")?;
            if parts.insert(part.id(), part).is_some() {
                return refuse("invalid_graph", &at, "two parts have the same name");
            }
            if matches!(part, Part::InfoSheet { .. }) != (part.id() == ROOT) {
                return refuse(
                    "invalid_graph",
                    &at,
                    "InfoSheet is the one part named root, and nothing else",
                );
            }
            match part {
                Part::InfoSheet { title, .. } => length(title, 1, MAX_TITLE, &at)?,
                Part::Columns { columns, .. } if !(2..=3).contains(columns) => {
                    return refuse("invalid_schema", &at, "there are 2 or 3 columns")
                }
                _ => {}
            }
            if matches!(
                part,
                Part::InfoSheet { .. } | Part::Stack { .. } | Part::Columns { .. }
            ) {
                count(part.children().len(), 1, MAX_CHILDREN, &at)?;
            }
            if let Some((label, data)) = part.shows() {
                length(label, 1, MAX_LABEL, &at)?;
                if data != &Binding::to(part.id()) {
                    return refuse(
                        "invalid_graph",
                        &at,
                        "a part shows the value of its own name",
                    );
                }
                match self.slot(part.id()) {
                    Some(slot) if slot.kind() == part.kind() => {}
                    Some(_) => return refuse("invalid_graph", &at, "the value is of another kind"),
                    None => return refuse("invalid_graph", &at, "the part has no value"),
                }
            }
        }
        for (id, slot) in &self.data_model.slots {
            let at = format!("/slots/{id}");
            if parts.get(id.as_str()).and_then(|p| p.shows()).is_none() {
                return refuse("invalid_graph", "/slots", "no part shows this value");
            }
            slot.check(&at)?;
        }
        let mut seen = BTreeSet::new();
        reach(ROOT, 1, &parts, &mut seen)?;
        if seen.len() != parts.len() {
            return refuse("invalid_graph", "/components", "a part is not on the sheet");
        }
        Ok(())
    }

    /// Whether a sheet from outside is within its size.
    fn fits(&self) -> Result<(), Refusal> {
        let size = serde_json::to_vec(self).map_or(usize::MAX, |bytes| bytes.len());
        if size <= MAX_BYTES {
            Ok(())
        } else {
            refuse("quota_exceeded", "", "the sheet is over 64 KiB")
        }
    }

    /// The sheet after `message`, or why not; `self` is never changed.
    /// Creating and deleting are the board's to do.
    pub fn apply(&self, message: &Message) -> Result<Surface, Refusal> {
        if message.surface_id() != self.surface_id {
            return refuse(
                "wrong_owner",
                "/surfaceId",
                "this is another sheet's message",
            );
        }
        let mut next = self.clone();
        match message {
            Message::Parts { parts, .. } => {
                distinct(
                    parts
                        .iter()
                        .map(|part| part.id().to_string())
                        .collect::<Vec<_>>()
                        .iter(),
                    "/updateComponents",
                    "a part is replaced twice",
                )?;
                for part in parts {
                    let Some(old) = next.components.iter_mut().find(|p| p.id() == part.id()) else {
                        return refuse(
                            "unknown_component",
                            "/updateComponents",
                            "only parts already on the sheet can be replaced",
                        );
                    };
                    if old.kind() != part.kind() {
                        return refuse(
                            "invalid_graph",
                            "/updateComponents",
                            "a part keeps its kind",
                        );
                    }
                    *old = part.clone();
                }
            }
            Message::Value { slot, value, .. } => {
                let Some(old) = next.data_model.slots.get_mut(slot) else {
                    return refuse("unknown_component", "/path", "the sheet has no such value");
                };
                if old.kind() != value.kind() {
                    return refuse("invalid_graph", "/value", "a value keeps its kind");
                }
                *old = value.clone();
            }
            Message::Create(_) => {
                return refuse("invalid_graph", "", "this sheet is on the canvas already")
            }
            Message::Delete { .. } => {}
        }
        next.check()?;
        next.fits()?;
        Ok(next)
    }
}

fn reach<'a>(
    id: &'a str,
    depth: usize,
    parts: &BTreeMap<&'a str, &'a Part>,
    seen: &mut BTreeSet<&'a str>,
) -> Result<(), Refusal> {
    if depth > MAX_DEPTH {
        return refuse(
            "invalid_graph",
            "/components",
            format!("parts sit more than {MAX_DEPTH} deep"),
        );
    }
    let Some(part) = parts.get(id) else {
        return refuse("invalid_graph", "/components", "a child does not exist");
    };
    if !seen.insert(part.id()) {
        return refuse(
            "invalid_graph",
            "/components",
            "a part is used twice or holds itself",
        );
    }
    for child in part.children() {
        reach(child, depth + 1, parts, seen)?;
    }
    Ok(())
}

/// Keys a careless reader of JSON could trip over.
const RESERVED: [&str; 3] = ["__proto__", "constructor", "prototype"];

/// Parses JSON with the rules the ordinary parser leaves out: at most
/// [`MAX_BYTES`], limited nesting, no key twice in an object, no
/// [`RESERVED`] keys. Numbers too large to hold are refused by the parser.
pub fn parse(bytes: &[u8]) -> Result<Value, Refusal> {
    if bytes.len() > MAX_BYTES {
        return refuse("quota_exceeded", "", "the message is over 64 KiB");
    }
    let mut reader = serde_json::Deserializer::from_slice(bytes);
    let value = Strict(0)
        .deserialize(&mut reader)
        .and_then(|value| reader.end().map(|()| value));
    value.map_err(|e| Refusal {
        code: "invalid_schema",
        at: format!("line {}", e.line()),
        why: format!("the message is not strict JSON: {e}"),
    })
}

struct Strict(usize);

impl<'de> DeserializeSeed<'de> for Strict {
    type Value = Value;

    fn deserialize<D: serde::Deserializer<'de>>(self, reader: D) -> Result<Value, D::Error> {
        if self.0 > MAX_NESTING {
            return Err(D::Error::custom("nested too deep"));
        }
        reader.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Strict {
    type Value = Value;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JSON")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Value, E> {
        serde_json::Number::from_f64(v)
            .map(Value::Number)
            .ok_or_else(|| E::custom("a number is not finite"))
    }

    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut out = Vec::new();
        while let Some(item) = seq.next_element_seed(Strict(self.0 + 1))? {
            out.push(item);
        }
        Ok(Value::Array(out))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut out = serde_json::Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if RESERVED.contains(&key.as_str()) {
                return Err(A::Error::custom("a reserved key"));
            }
            let value = map.next_value_seed(Strict(self.0 + 1))?;
            if out.insert(key, value).is_some() {
                return Err(A::Error::custom("a key appears twice"));
            }
        }
        Ok(Value::Object(out))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The messages of the format's own examples and refusals, kept as
    /// files so other programs can test against them too.
    pub(crate) const OPS: &[u8] = include_bytes!("fixtures/01-ops.json");
    const REFRESH: &[u8] = include_bytes!("fixtures/02-refresh.json");
    const REFLOW: &[u8] = include_bytes!("fixtures/03-reflow.json");
    const CLOSE: &[u8] = include_bytes!("fixtures/05-close.json");
    const RELEASE: &[u8] = include_bytes!("fixtures/06-release.json");
    const JAZZ: &[u8] = include_bytes!("fixtures/07-jazz.json");
    const MINIMAL: &[u8] = include_bytes!("fixtures/10-minimal.json");

    pub(crate) fn created(bytes: &[u8]) -> Surface {
        match decode(bytes).unwrap() {
            Message::Create(surface) => surface,
            other => panic!("not a sheet: {other:?}"),
        }
    }

    #[test]
    fn the_examples_are_taken_and_cover_every_part() {
        let mut kinds = BTreeSet::new();
        for bytes in [OPS, RELEASE, JAZZ, MINIMAL] {
            kinds.extend(created(bytes).components.iter().map(Part::kind));
        }
        assert_eq!(kinds.len(), 15, "{kinds:?}");
    }

    #[test]
    fn an_update_changes_only_what_it_names() {
        let ops = created(OPS);
        let fresh = ops.apply(&decode(REFRESH).unwrap()).unwrap();
        assert_ne!(fresh.slot("hosts"), ops.slot("hosts"));
        assert_eq!(fresh.components, ops.components);
        for (id, slot) in &ops.data_model.slots {
            if id != "hosts" {
                assert_eq!(fresh.slot(id), Some(slot));
            }
        }
        let moved = fresh.apply(&decode(REFLOW).unwrap()).unwrap();
        assert_eq!(moved.data_model, fresh.data_model);
        assert_eq!(
            moved.reading()[..2].iter().map(|r| r.0).collect::<Vec<_>>(),
            ["summary", "total"]
        );
        assert_eq!(
            decode(CLOSE).unwrap(),
            Message::Delete {
                surface: "s_ops".to_string()
            }
        );
    }

    #[test]
    fn a_sheet_reads_back_the_same() {
        let ops = created(OPS);
        let value = serde_json::json!({ "version": "1.0", "createSurface": ops });
        assert_eq!(created(value.to_string().as_bytes()), ops);
        let original: Value = serde_json::from_slice(OPS).unwrap();
        assert_eq!(
            value["createSurface"]["components"],
            original["createSurface"]["components"]
        );
    }

    #[test]
    fn every_refusal_example_is_refused_and_changes_nothing() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/src/canvas/fixtures/reject");
        let ops = created(OPS);
        let mut tried = 0;
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let case: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            let payload = case["payload"].to_string();
            let refused = match case["case"].as_str().unwrap() {
                "appearance" => super::super::look::Proposal::decode(payload.as_bytes()).is_err(),
                // These name a source AlwaysBot never handed out. A program's
                // sheet may name its own sources; they are shown as its word.
                "graph" if path.ends_with("evidence.json") => continue,
                _ => match decode(payload.as_bytes()) {
                    Err(_) => true,
                    Ok(message) => ops.apply(&message).is_err(),
                },
            };
            assert!(refused, "{path:?} was taken");
            tried += 1;
        }
        assert!(tried > 20, "only {tried} examples");
        assert_eq!(ops, created(OPS));
    }

    #[test]
    fn json_is_read_strictly() {
        for (bad, why) in [
            (r#"{"a":1,"a":2}"#, "twice"),
            (r#"{"a":{"__proto__":1}}"#, "reserved"),
            (r#"{"a":1e999}"#, "range"),
            (r#"{"a":1} {}"#, "trailing"),
        ] {
            let refusal = parse(bad.as_bytes()).unwrap_err();
            assert!(refusal.why.contains(why), "{bad}: {refusal}");
        }
        let deep = format!("{}{}", "[".repeat(40), "]".repeat(40));
        assert!(parse(deep.as_bytes()).is_err());
        assert!(parse(&vec![b' '; MAX_BYTES + 1]).is_err());
        assert!(parse(b"\"\xff\"").is_err());
        // A field left out by mistake is not the same as one set to null.
        assert!(decode(
            br#"{"version":"1.0","deleteSurface":{"surfaceId":"s_a"},"createSurface":null}"#
        )
        .is_err());
    }

    #[test]
    fn a_long_sheet_is_grouped_within_the_limits() {
        let items = (0..40)
            .map(|n| {
                (
                    format!("t_{n}"),
                    "Part".to_string(),
                    Slot::Text {
                        text: n.to_string(),
                    },
                )
            })
            .collect();
        let surface = Surface::new("s_long", "Long", items);
        surface.check().unwrap();
        let order: Vec<&str> = surface.reading().iter().map(|r| r.0).collect();
        assert_eq!(order.len(), 40);
        assert_eq!(order[17], "t_17");
    }

    #[test]
    fn names_are_plain() {
        assert!(is_name("cpu_1") && is_name("_x"));
        for bad in ["", "1a", "a b", "a\n", "é", "constructor", &"a".repeat(49)] {
            assert!(!is_name(bad), "{bad:?}");
        }
        assert!(is_surface_id("s_ops"));
        for bad in ["s_", "ops", "s_Ops", "s_a\n"] {
            assert!(!is_surface_id(bad), "{bad:?}");
        }
    }
}
