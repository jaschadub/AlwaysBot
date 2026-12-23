//! The canvas: a window where answers stay as sheets the user can work
//! with, beside the bot, instead of scrolling away in a chat.
//!
//! * [`surface`] is what a sheet holds: a small set of parts (a table, a
//!   checklist, meters, notes ...) described as data, never as markup or
//!   code, and the strict check every sheet from outside goes through.
//! * [`compose`] makes a sheet out of an ordinary answer: tables, task
//!   lists and "label: value" lists in the brain's Markdown become parts,
//!   so any brain can write one without learning a format.
//! * [`facts`] makes sheets from what this computer knows itself, such as
//!   its load, the calendar or the reminders, with no brain involved.
//! * [`feeds`] makes sheets that keep fetching: the weather, a GitHub
//!   repository's issues, and what a read-only MCP tool answers.
//! * [`logs`] reads logs into events: when, how bad, who, and what.
//! * [`look`] is how the canvas looks, changed by saying so: a change is
//!   shown first, then kept or taken back, and can be undone.
//! * [`board`] is what is on the canvas: the sheets, where they lie, the
//!   user's own edits, and the file they are kept in.
//! * [`layout`] finds room for a sheet.
//! * [`ask`] reads what the user wants of the canvas from their words.

pub mod agents;
pub mod ask;
pub mod board;
pub mod compose;
pub mod facts;
pub mod feeds;
pub mod layout;
pub mod logs;
pub mod look;
pub mod surface;

/// The canvas's file in AlwaysBot's folder.
pub const FILE: &str = "canvas.json";

/// `text` cut to `most` characters, with an ellipsis when something went.
pub(crate) fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_string();
    }
    let mut out: String = text.chars().take(most.saturating_sub(1)).collect();
    out.truncate(out.trim_end().len());
    out.push('…');
    out
}
