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
//! * [`weather`] is the weather card, out of the forecast, and [`alerts`]
//!   the official warnings on it.
//! * [`item`] is what the user designs themselves: a recipe of ready-made
//!   pieces and where their data comes from.
//! * [`logs`] reads logs into events: when, how bad, who, and what.
//! * [`look`] is how the canvas looks, changed by saying so: a change is
//!   shown first, then kept or taken back, and can be undone.
//! * [`board`] is what is on the canvas: the sheets, where they lie, the
//!   user's own edits, and the file they are kept in.
//! * [`boards`] reads what the user wants of their boards.
//! * [`layout`] finds room for a sheet.
//! * [`ask`] reads what the user wants of the canvas from their words.

pub mod agents;
pub mod alerts;
pub mod arrange;
pub mod ask;
pub mod board;
pub mod boards;
pub mod chart;
pub mod compose;
pub mod facts;
pub mod feeds;
pub mod glance;
pub mod item;
pub mod layout;
pub mod logs;
pub mod look;
pub mod means;
pub mod music;
pub mod named;
pub mod panel;
pub mod since;
pub mod surface;
pub mod weather;

/// The canvas's file in AlwaysBot's folder.
pub const FILE: &str = "canvas.json";

/// Text from a file or a pipe, by its byte order mark: Windows' own
/// PowerShell writes UTF-16, or UTF-8 with a mark in front. Bytes that are
/// not text become the replacement character.
pub fn text_of(bytes: &[u8]) -> String {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest.as_chunks().0.iter().copied().map(unit).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// A short name for `text` that is the same in every run and version
/// (FNV-1a).
pub fn short_hash(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_read_by_its_mark() {
        let wide: Vec<u8> = "\u{feff}a\u{e9}\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(text_of(&wide), "a\u{e9}\r\n");
        assert_eq!(text_of(b"\xef\xbb\xbf{}"), "{}");
        assert_eq!(text_of(b"plain"), "plain");
    }
}
