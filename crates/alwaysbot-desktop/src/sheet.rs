//! The Info Sheet: a window of formatted text next to the bot, for long
//! answers such as a summary. The bot says one line; the rest of the reply
//! streams onto the sheet (see `ReplyEvent::Sheet`).
//!
//! The sheet's text comes from the model, so the page draws it as text
//! only: no markup, no scripts, no pictures from anywhere. A link opens in
//! the browser only after the user said yes on the sheet, and only for web
//! addresses.

use std::sync::Mutex;

use serde::Serialize;
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, State, WebviewUrl, WebviewWindowBuilder,
};

const LABEL: &str = "sheet";
const WIDTH: f64 = 440.0;
const HEIGHT: f64 = 560.0;
/// Space between the bot's window and the sheet, in logical pixels.
const GAP: f64 = 12.0;

/// The sheet as it stands: what the page draws when it opens.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Doc {
    pub title: String,
    /// Markdown, as the brain wrote it.
    pub text: String,
    /// The whole reply is in.
    pub done: bool,
    /// Counts sheets, so the page knows a new one from more of the same.
    pub number: u64,
}

/// The last sheet, kept so it can be opened again from the chat.
#[derive(Default)]
pub struct Sheet(Mutex<Doc>);

fn doc(app: &AppHandle) -> std::sync::MutexGuard<'_, Doc> {
    app.state::<Sheet>()
        .inner()
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// A new sheet with this title: the window opens (or comes forward) and
/// starts empty.
pub fn start(app: &AppHandle, title: &str) {
    let now = {
        let mut doc = doc(app);
        *doc = Doc {
            title: title.to_string(),
            text: String::new(),
            done: false,
            number: doc.number + 1,
        };
        doc.clone()
    };
    show(app);
    let _ = app.emit_to(LABEL, "sheet", now);
}

/// More of the sheet's text.
pub fn append(app: &AppHandle, text: &str) {
    let number = {
        let mut doc = doc(app);
        if doc.done || doc.number == 0 {
            return;
        }
        doc.text.push_str(text);
        doc.number
    };
    let _ = app.emit_to(LABEL, "sheet-text", (number, text));
}

/// The reply is over; a sheet that was still filling is complete.
pub fn finish(app: &AppHandle) {
    let now = {
        let mut doc = doc(app);
        if doc.done || doc.number == 0 {
            return;
        }
        doc.done = true;
        doc.clone()
    };
    let _ = app.emit_to(LABEL, "sheet", now);
}

/// Opens the sheet's window next to the bot, or brings it forward.
fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        return;
    }
    let built = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("sheet.html".into()))
        .title("Info Sheet")
        .inner_size(WIDTH, HEIGHT)
        // A fixed size: tiling desktops such as Hyprland float a window
        // that cannot be resized instead of tiling it, so the sheet
        // keeps its shape with no rule in their settings.
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .build();
    match built {
        Ok(window) => {
            if let Some(place) = beside_the_bot(app) {
                // Desktops that place windows themselves (Wayland) ignore this.
                let _ = window.set_position(place);
            }
        }
        Err(e) => eprintln!("The Info Sheet could not open: {e}"),
    }
}

/// Where the sheet goes: to the right of the pet or the face, or to its
/// left when there is no room on the right.
fn beside_the_bot(app: &AppHandle) -> Option<PhysicalPosition<i32>> {
    let bot = ["pet", "main"]
        .iter()
        .filter_map(|label| app.get_webview_window(label))
        .find(|window| window.is_visible().unwrap_or(false))?;
    let at = bot.outer_position().ok()?;
    let size = bot.outer_size().ok()?;
    let scale = bot.scale_factor().unwrap_or(1.0);
    let monitor = bot.current_monitor().ok().flatten()?;
    let (left, top) = (monitor.position().x, monitor.position().y);
    let (screen_w, screen_h) = (monitor.size().width as i32, monitor.size().height as i32);
    let (width, height) = ((WIDTH * scale) as i32, (HEIGHT * scale) as i32);
    let gap = (GAP * scale) as i32;
    let right = at.x + size.width as i32 + gap;
    let x = if right + width <= left + screen_w {
        right
    } else {
        at.x - gap - width
    };
    let x = x.clamp(left, (left + screen_w - width).max(left));
    let y = (at.y + size.height as i32 - height).clamp(top, (top + screen_h - height).max(top));
    Some(PhysicalPosition::new(x, y))
}

/// What the page draws when it opens.
#[tauri::command]
pub fn sheet_now(sheet: State<'_, Sheet>) -> Doc {
    sheet.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Opens the last sheet again, from the chat.
#[tauri::command]
pub fn show_sheet(app: AppHandle) {
    let now = doc(&app).clone();
    if now.number > 0 {
        show(&app);
        // The page unrolls it again; it may have been rolled up.
        let _ = app.emit_to(LABEL, "sheet", now);
    }
}

/// Rolled up: the window goes away until the next sheet.
#[tauri::command]
pub fn sheet_close(app: AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.hide();
    }
}

/// Pinned: the sheet stays on top of other windows.
#[tauri::command]
pub fn sheet_pin(app: AppHandle, on: bool) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.set_always_on_top(on);
    }
}

/// Saves the sheet as a note in the first notes folder AlwaysBot may write
/// to. Returns where it went.
#[tauri::command]
pub fn sheet_save(app: AppHandle) -> Result<String, String> {
    let (title, text) = {
        let doc = doc(&app);
        (doc.title.clone(), doc.text.clone())
    };
    if text.trim().is_empty() {
        return Err("The sheet is empty.".to_string());
    }
    let paths = alwaysbot_core::paths::Paths::discover().map_err(|e| e.to_string())?;
    let config = alwaysbot_core::Config::load(&paths.config()).map_err(|e| e.to_string())?;
    let vault = config
        .memory
        .vaults
        .iter()
        .find(|vault| vault.write)
        .ok_or_else(|| {
            "No notes folder lets AlwaysBot write. Turn on `write = true` for one under \
             [[memory.vaults]] in the configuration."
                .to_string()
        })?;
    let today = chrono::Local::now().date_naive();
    let path = alwaysbot_core::notes::write_sheet(vault, &title, &text, today)
        .map_err(|e| format!("Could not save the note: {e}"))?;
    Ok(path.display().to_string())
}

/// Whether `url` may be handed to the browser: a web address, nothing else.
pub fn openable(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://"))
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
        && url.len() <= 2048
}

/// Opens a web link in the default browser: from the sheet (which asked
/// the user first), from the chat and from the brief's notes.
#[tauri::command]
pub fn sheet_open_link(url: String) -> Result<(), String> {
    if !openable(&url) {
        return Err("Only web addresses open in the browser.".to_string());
    }
    hand_to_opener(&url).map_err(|e| format!("Could not open the browser: {e}"))
}

/// What an AppImage sets for its own libraries. Handed down to the
/// opener, they load the AppImage's libraries into the user's browser,
/// which then fails to start; the opener gets the desktop's own.
pub(crate) const APPIMAGE_ONLY: &[&str] = &[
    "LD_LIBRARY_PATH",
    "LD_PRELOAD",
    "GTK_PATH",
    "GTK_EXE_PREFIX",
    "GTK_DATA_PREFIX",
    "GTK_IM_MODULE_FILE",
    "GDK_PIXBUF_MODULE_FILE",
    "GDK_PIXBUF_MODULEDIR",
    "GIO_MODULE_DIR",
    "GIO_EXTRA_MODULES",
    "GSETTINGS_SCHEMA_DIR",
    "GST_PLUGIN_PATH",
    "GST_PLUGIN_SYSTEM_PATH",
    "GST_PLUGIN_SYSTEM_PATH_1_0",
    "GST_PLUGIN_SCANNER",
    "PYTHONHOME",
    "PYTHONPATH",
    "PERLLIB",
    "QT_PLUGIN_PATH",
];

/// Hands a checked address or path to the desktop's opener (`xdg-open`,
/// or `open` on a Mac), which starts the default browser or program; as
/// one argument, never through a shell. Nothing is ever shown in one of
/// AlwaysBot's own windows.
fn hand_to_opener(target: &str) -> std::io::Result<()> {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut command = std::process::Command::new(opener);
    command
        .arg(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if cfg!(target_os = "linux") && std::env::var_os("APPIMAGE").is_some() {
        for name in APPIMAGE_ONLY {
            command.env_remove(name);
        }
    }
    let mut child = command.spawn()?;
    // The opener hands over and ends; waiting for it keeps it from
    // lingering as a finished process.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Opens a source line's link to one of the user's notes, from the chat:
/// in Obsidian for an `obsidian://open` link, otherwise the note itself
/// with its usual program. Only links that lead to a note file inside a
/// connected folder open (`notes::sources::open_target`).
#[tauri::command]
pub fn open_note_link(url: String) -> Result<(), String> {
    let paths = alwaysbot_core::paths::Paths::discover().map_err(|e| e.to_string())?;
    let config = alwaysbot_core::Config::load(&paths.config()).map_err(|e| e.to_string())?;
    let target = alwaysbot_core::notes::sources::open_target(&url, &config.memory.vaults)?;
    hand_to_opener(&target).map_err(|e| format!("Could not open the note: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_open() {
        assert!(openable("https://example.com/a?b=c"));
        assert!(openable("HTTP://example.com"));
        assert!(!openable("file:///etc/passwd"));
        assert!(!openable("javascript:alert(1)"));
        assert!(!openable("https://example.com/ --flag"));
        assert!(!openable("ftp://example.com"));
        assert!(!openable(&format!("https://{}", "a".repeat(3000))));
    }
}
