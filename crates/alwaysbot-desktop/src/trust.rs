//! The window that shows what the bot did on the user's behalf (the
//! activity log, `alwaysbot_core::activity`) and everything it remembers
//! about them. It opens from the tray, from the chat's tools and by asking
//! "what have you done today?" or "what do you know about me?", which the
//! engine answers without a brain.
//!
//! Everything here is read and changed in Rust; the page only draws rows
//! and sends back which button was pressed.

use alwaysbot_core::activity::{self, Record};
use alwaysbot_core::commands::{self, Command};
use alwaysbot_core::paths::Paths;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

const LABEL: &str = "trust";
/// The most entries the window lists.
const MOST_SHOWN: usize = 500;

/// Which part of the window to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum View {
    Activity,
    Known,
}

impl View {
    /// What the bot says as the window opens.
    pub fn line(self) -> &'static str {
        match self {
            View::Activity => "Here is what I did for you.",
            View::Known => "Here is everything I remember about you.",
        }
    }

    fn name(self) -> &'static str {
        match self {
            View::Activity => "activity",
            View::Known => "known",
        }
    }
}

/// The view a chat message asks for: `/activity`, `/known`, or the same in
/// plain words.
pub fn wanted(text: &str, bot_name: &str) -> Option<View> {
    match commands::parse(text).or_else(|| commands::asked_for(text, bot_name)) {
        Some(Command::Activity) => Some(View::Activity),
        Some(Command::Known) => Some(View::Known),
        _ => None,
    }
}

/// Opens the window on `view`, or brings it forward and switches to it.
pub fn open(app: &AppHandle, view: View) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        let _ = app.emit_to(LABEL, "trust-view", view);
        return;
    }
    let page = format!("trust.html?view={}", view.name());
    let built = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(page.into()))
        .title("What AlwaysBot did and knows")
        .inner_size(560.0, 640.0)
        .min_inner_size(380.0, 360.0)
        .build();
    if let Err(e) = built {
        eprintln!("The activity window could not open: {e}");
    }
}

#[tauri::command]
pub fn open_trust(app: AppHandle, view: String) {
    let view = if view == "known" {
        View::Known
    } else {
        View::Activity
    };
    open(&app, view);
}

fn paths() -> Result<Paths, String> {
    Paths::discover().map_err(|e| e.to_string())
}

/// One entry as the page draws it.
#[derive(Debug, Clone, Serialize)]
pub struct Row {
    /// Local time, such as "2026-12-10 14:02".
    pub at: String,
    pub day: String,
    pub kind: &'static str,
    pub what: String,
    pub target: Option<String>,
    /// "this computer", "my server" or "cloud".
    pub reach: &'static str,
    pub left: bool,
    pub brain: Option<String>,
    pub allowed_by: String,
    pub private: bool,
}

fn row(record: &Record) -> Row {
    let at = record.at.with_timezone(&chrono::Local);
    let entry = &record.entry;
    Row {
        at: at.format("%H:%M").to_string(),
        day: at.format("%A %-d %B %Y").to_string(),
        kind: entry.kind.label(),
        what: entry.what.clone(),
        target: entry.target.clone(),
        reach: entry.reach.label(),
        left: entry.reach != alwaysbot_core::reach::Reach::ThisComputer,
        brain: entry.brain.clone(),
        allowed_by: entry.allowed_by.words(),
        private: record.private,
    }
}

/// The log, newest first: today's entries only, or the most recent ones.
#[tauri::command]
pub fn activity_list(today: bool) -> Result<Vec<Row>, String> {
    let paths = paths()?;
    let records = if today {
        activity::today(&paths)
    } else {
        activity::recent(&paths, MOST_SHOWN)
    };
    Ok(records.iter().take(MOST_SHOWN).map(row).collect())
}

/// Empties the log. Returns how many entries went.
#[tauri::command]
pub fn activity_clear() -> Result<usize, String> {
    activity::clear(&paths()?).map_err(|e| format!("the log could not be emptied: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_and_commands_pick_the_view() {
        assert_eq!(wanted("/activity", "Pixel"), Some(View::Activity));
        assert_eq!(
            wanted("What have you done today?", "Pixel"),
            Some(View::Activity)
        );
        assert_eq!(wanted("/known", "Pixel"), Some(View::Known));
        assert_eq!(
            wanted("Pixel, what do you know about me?", "Pixel"),
            Some(View::Known)
        );
        assert_eq!(wanted("what's the weather", "Pixel"), None);
        assert_eq!(wanted("/clear", "Pixel"), None);
    }
}
