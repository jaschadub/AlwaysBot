//! The window that shows what the bot did on the user's behalf (the
//! activity log, `alwaysbot_core::activity`) and everything it remembers
//! about them. It opens from Settings (Privacy), from the chat's tools and by asking
//! "what have you done today?" or "what do you know about me?", which the
//! engine answers without a brain.
//!
//! Everything here is read and changed in Rust; the page only draws rows
//! and sends back which button was pressed.

use alwaysbot_core::activity::{self, Record};
use alwaysbot_core::commands::{self, Command};
use alwaysbot_core::config::Config;
use alwaysbot_core::known;
use alwaysbot_core::memory::Memory;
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
/// Says why when it could not.
pub fn open(app: &AppHandle, view: View) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.unminimize();
        window
            .show()
            .map_err(|e| format!("The activity window could not be shown: {e}"))?;
        let _ = window.set_focus();
        let _ = app.emit_to(LABEL, "trust-view", view);
        return Ok(());
    }
    let page = format!("trust.html?view={}", view.name());
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(page.into()))
        .title("What AlwaysBot did and knows")
        .theme(crate::frame_theme(app))
        .inner_size(560.0, 640.0)
        .min_inner_size(380.0, 360.0)
        .build()
        .map(|_| ())
        .map_err(|e| format!("The activity window could not open: {e}"))
}

// Async: building a WebView2 window from a synchronous command can
// deadlock the Windows UI thread, which leaves the new window blank.
#[tauri::command]
pub async fn open_trust(app: AppHandle, view: String) -> Result<(), String> {
    let view = if view == "known" {
        View::Known
    } else {
        View::Activity
    };
    let opened = open(&app, view);
    if let Err(e) = &opened {
        eprintln!("{e}");
    }
    opened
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
        at: alwaysbot_core::hours::time(&at),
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

/// Everything remembered about the user, with where each item came from.
#[tauri::command]
pub fn known_list() -> Result<Vec<known::Item>, String> {
    let (paths, config, memory) = known_parts()?;
    known::gather(&memory, &paths, &config).map_err(|e| e.to_string())
}

/// Changes an item's words. Returns a line saying what changed.
#[tauri::command]
pub fn known_edit(app: AppHandle, id: String, text: String) -> Result<String, String> {
    let (paths, config, memory) = known_parts()?;
    let said = known::edit(&memory, &paths, &config, &id, &text).map_err(|e| e.to_string())?;
    settings_changed(&app, &id);
    Ok(said)
}

/// Deletes an item and every copy of it. Returns a line saying what went.
#[tauri::command]
pub fn known_delete(app: AppHandle, id: String) -> Result<String, String> {
    let (paths, config, memory) = known_parts()?;
    let said = known::delete(&memory, &paths, &config, &id).map_err(|e| e.to_string())?;
    settings_changed(&app, &id);
    Ok(said)
}

/// Pins a fact so it goes with every message, or unpins it.
#[tauri::command]
pub fn known_pin(id: String, pinned: bool) -> Result<String, String> {
    let (paths, _, memory) = known_parts()?;
    known::pin(&memory, &paths, &id, pinned).map_err(|e| e.to_string())
}

/// Puts back something a tidy-up took out, or keeps a fact it suggested
/// taking out.
#[tauri::command]
pub fn known_restore(id: String) -> Result<String, String> {
    let (paths, config, memory) = known_parts()?;
    known::restore(&memory, &paths, &config, &id).map_err(|e| e.to_string())
}

/// Takes out what a tidy-up suggested.
#[tauri::command]
pub fn known_accept(id: String) -> Result<String, String> {
    let (paths, config, memory) = known_parts()?;
    known::accept(&memory, &paths, &config, &id).map_err(|e| e.to_string())
}

/// The location lives in the configuration: the bot starts again with it,
/// and an open settings window shows it.
fn settings_changed(app: &AppHandle, id: &str) {
    if id.trim() == "location" {
        app.state::<crate::Link>()
            .tell(crate::engine::Command::Reload);
        let _ = app.emit_to("settings", "config-changed", ());
    }
}

fn known_parts() -> Result<(Paths, Config, Memory), String> {
    let paths = paths()?;
    let config = Config::load(&paths.config()).map_err(|e| e.to_string())?;
    let memory = Memory::open(&paths.memory()).map_err(|e| e.to_string())?;
    Ok((paths, config, memory))
}

/// A backup made from the settings window.
#[derive(Debug, Clone, Serialize)]
pub struct BackedUp {
    pub path: String,
    pub files: usize,
    /// Secret files that were left out.
    pub left_out: Vec<String>,
}

/// Writes a backup to `~/AlwaysBot-backup-<date>.zip` (or `-2`, `-3` … when
/// taken), without secrets. There is no file picker in the app, so the
/// window says where it went.
#[tauri::command]
pub fn backup_now(activity_log: bool) -> Result<BackedUp, String> {
    let paths = paths()?;
    let folder = std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(std::path::PathBuf::from)
        .ok_or("no home folder to put the backup in; use `alwaysbot backup <file>`")?;
    let out = alwaysbot_core::backup::free_name(&folder, chrono::Local::now().date_naive());
    let made = alwaysbot_core::backup::create(
        &paths,
        &out,
        alwaysbot_core::backup::Options {
            activity: activity_log,
            secrets: false,
        },
    )
    .map_err(|e| e.to_string())?;
    activity::record(
        &paths,
        activity::Entry::new(activity::Kind::Backup, "made a backup")
            .target(made.path.display().to_string())
            .allowed_by(activity::AllowedBy::YouAsked),
    );
    Ok(BackedUp {
        path: made.path.display().to_string(),
        files: made.manifest.files.len(),
        left_out: made.secrets_left_out,
    })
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
