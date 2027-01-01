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
    /// The page the sheet's content came from, when the tool that fetched
    /// it declares one: the sheet offers "Open in {label}".
    pub source: Option<Source>,
}

/// A page to open in the browser, from a tool's own declaration
/// (`alwaysbot_core::source_page`), never from the model's text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Source {
    pub label: String,
    pub url: String,
}

/// The last sheet, kept so it can be opened again from the chat, and the
/// window's size.
#[derive(Default)]
pub struct Sheet(Mutex<Doc>, Mutex<Frame>);

/// The window's size as it stands.
#[derive(Default)]
struct Frame {
    /// The size the user chose (read from its file on first use).
    chosen: Option<SheetSize>,
    /// The sheet whose height the user set by hand; it keeps that height
    /// instead of following its text.
    held: u64,
    /// The height the window has now.
    height: f64,
    /// The height it opened with. Where it opened tall (see [`show`]), it
    /// never grows past that, so it stays where the desktop put it whole.
    opened: f64,
}

fn frame(app: &AppHandle) -> std::sync::MutexGuard<'_, Frame> {
    app.state::<Sheet>()
        .inner()
        .1
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// The size the user chose, loaded once.
fn chosen(frame: &mut Frame) -> SheetSize {
    *frame.chosen.get_or_insert_with(|| {
        alwaysbot_core::paths::Paths::discover()
            .map(|paths| SheetSize::load(&paths.home))
            .unwrap_or_default()
    })
}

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
            source: None,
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

/// The page the sheet still filling came from. A finished sheet (an
/// earlier reply's) keeps what it had.
pub fn source(app: &AppHandle, label: &str, url: &str) {
    let now = {
        let mut doc = doc(app);
        if doc.done || doc.number == 0 || !openable(url) {
            return;
        }
        doc.source = Some(Source {
            label: label.to_string(),
            url: url.to_string(),
        });
        doc.clone()
    };
    let _ = app.emit_to(LABEL, "sheet", now);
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
    // Where the app cannot place the sheet itself (GNOME on Wayland), it
    // opens as tall as it may grow, so the desktop puts all of it on the
    // screen; then it shrinks to its text, keeping its top. Opened short,
    // it could be put low on the screen and then grow past its bottom.
    let open_tall =
        crate::control::on_wayland() && alwaysbot_core::screenshot::Desktop::from_env().gnome();
    let work = app
        .get_webview_window("main")
        .and_then(|window| crate::work_height(&window));
    let (width, height, cap) = {
        let mut frame = frame(app);
        let size = chosen(&mut frame);
        let height = if open_tall {
            fit_height(f64::NAN, size.height, work)
        } else {
            MIN_HEIGHT
        };
        frame.height = height;
        frame.opened = height;
        frame.held = 0;
        (size.width, height, size.height)
    };
    // The page sets the height to fit its text as soon as it draws.
    let built = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("sheet.html".into()))
        .title("Info Sheet")
        .inner_size(width, height)
        // Its smallest and largest size are always the size it has (see
        // `crate::fix_size`): tiling desktops such as Hyprland then float
        // it instead of tiling it, so the sheet keeps its shape with no
        // rule in their settings. The user resizes it from the page.
        .min_inner_size(width, height)
        .max_inner_size(width, height)
        .resizable(true)
        .maximizable(false)
        .decorations(false)
        .transparent(true)
        .build();
    match built {
        Ok(window) => {
            if let Some(place) = beside_the_bot(app, width, cap) {
                // Desktops that place windows themselves (Wayland) ignore this.
                let _ = window.set_position(place);
            }
        }
        Err(e) => eprintln!("The Info Sheet could not open: {e}"),
    }
}

/// Where the sheet goes: to the right of the pet or the face, or to its
/// left when there is no room on the right.
/// The sheet grows downwards from its top left corner, so it is placed as
/// if it had the largest height it may take.
pub fn beside_the_bot(app: &AppHandle, width: f64, height: f64) -> Option<PhysicalPosition<i32>> {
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
    let (width, height) = ((width * scale) as i32, (height * scale) as i32);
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

/// Opens the last sheet again, from the chat: the canvas when it is there.
// Async, as it may build the window: see `trust::open_trust`.
#[tauri::command]
pub async fn show_sheet(app: AppHandle, canvas: Option<bool>) {
    if canvas == Some(true) {
        crate::canvas::open(&app);
        return;
    }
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

/// What pinning does on this desktop: "top" (in front of other windows),
/// "workspaces" (in front and on every workspace: Hyprland, Sway) or
/// "none" (other Wayland desktops, where an app cannot ask to stay in
/// front; the page hides the button).
#[tauri::command]
pub fn sheet_pin_kind() -> &'static str {
    match crate::desk::pinning(crate::control::on_wayland()) {
        crate::desk::Pinning::OnTop => "top",
        crate::desk::Pinning::Hyprland | crate::desk::Pinning::Sway => "workspaces",
        crate::desk::Pinning::Unavailable => "none",
    }
}

/// Pinned: the sheet stays in front of other windows. On Wayland an app
/// cannot ask for that itself (GTK's "keep above" does nothing there), so
/// Hyprland and Sway are asked through their own sockets to pin it, which
/// also keeps it on every workspace.
#[tauri::command]
pub fn sheet_pin(app: AppHandle, on: bool) -> Result<(), String> {
    let window = app
        .get_webview_window(LABEL)
        .ok_or("The Info Sheet is not open.")?;
    match crate::desk::pinning(crate::control::on_wayland()) {
        crate::desk::Pinning::OnTop => window.set_always_on_top(on).map_err(|e| e.to_string()),
        crate::desk::Pinning::Unavailable => {
            Err("This desktop does not let apps keep a window in front.".to_string())
        }
        kind => crate::desk::pin_own_window(kind, "Info Sheet", on),
    }
}

/// The page's text needs this height (logical pixels): the window takes
/// it, within the bounds and up to the height the user chose, unless the
/// user set this sheet's height by hand.
#[tauri::command]
pub fn sheet_fit(app: AppHandle, window: tauri::WebviewWindow, height: f64) -> Result<f64, String> {
    let number = doc(&app).number;
    let work = crate::work_height(&window);
    let (width, fitted) = {
        let mut frame = frame(&app);
        let size = chosen(&mut frame);
        if frame.held == number && number > 0 {
            return Ok(frame.height);
        }
        let mut fitted = fit_height(height, size.height, work);
        if frame.opened > MIN_HEIGHT {
            fitted = fitted.min(frame.opened);
        }
        if (fitted - frame.height).abs() < 1.0 {
            return Ok(fitted);
        }
        frame.height = fitted;
        (size.width, fitted)
    };
    crate::fix_size(&window, (width, fitted)).map_err(|e| e.to_string())?;
    Ok(fitted)
}

/// The corner handle: the size wanted (logical pixels), or none for the
/// usual size. Once `done`, the size is remembered: its width for every
/// sheet, its height as the most any sheet takes.
#[tauri::command]
pub fn sheet_resize(
    app: AppHandle,
    window: tauri::WebviewWindow,
    width: Option<f64>,
    height: Option<f64>,
    done: bool,
) -> Result<SheetSize, String> {
    let work = crate::work_height(&window);
    let number = doc(&app).number;
    let size = match width.zip(height) {
        Some((width, height)) => SheetSize::new(width, height).clamped(work),
        None => SheetSize::default().clamped(work),
    };
    {
        let mut frame = frame(&app);
        frame.height = size.height;
        if width.is_some() {
            frame.held = number;
        } else {
            frame.held = 0;
        }
        if done {
            frame.chosen = Some(size);
        }
    }
    crate::fix_size(&window, (size.width, size.height)).map_err(|e| e.to_string())?;
    if done {
        if let Ok(paths) = alwaysbot_core::paths::Paths::discover() {
            if let Err(e) = size.save(&paths.home) {
                eprintln!("could not remember the Info Sheet's size: {e}");
            }
        }
    }
    Ok(size)
}

/// Saves the sheet as a note in the first notes folder AlwaysBot may write
/// to. Returns where it went.
#[tauri::command]
pub fn sheet_save(app: AppHandle) -> Result<String, String> {
    let (title, text) = {
        let doc = doc(&app);
        (doc.title.clone(), doc.text.clone())
    };
    save_note(&title, &text)
}

/// Writes a sheet as a note in the first notes folder AlwaysBot may write
/// to. Returns where it went.
pub fn save_note(title: &str, text: &str) -> Result<String, String> {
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
    let path = alwaysbot_core::notes::write_sheet(vault, title, text, today)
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

/// Opens the page the sheet came from in the default browser. The address
/// is the one kept with the sheet, never one sent by the page.
#[tauri::command]
pub fn sheet_open_source(sheet: State<'_, Sheet>) -> Result<(), String> {
    let url = sheet
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .source
        .as_ref()
        .map(|source| source.url.clone())
        .ok_or("This sheet has no page to open.")?;
    sheet_open_link(url)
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
#[cfg(not(windows))]
pub(crate) fn hand_to_opener(target: &str) -> std::io::Result<()> {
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

/// The same on Windows, which has no such program but a call.
#[cfg(windows)]
pub(crate) fn hand_to_opener(target: &str) -> std::io::Result<()> {
    alwaysbot_layer::windows::open(target)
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

/// The usual size: its width, and the most height a sheet takes.
const WIDTH: f64 = 440.0;
const HEIGHT: f64 = 600.0;
/// The smallest sheet: the bar and a few lines.
const MIN_WIDTH: f64 = 320.0;
const MIN_HEIGHT: f64 = 180.0;
const MAX_WIDTH: f64 = 1600.0;
/// Room left above and below the sheet on the screen.
const SCREEN_MARGIN: f64 = 48.0;
/// The file the size is kept in. A window size is not configuration.
const SIZE_FILE: &str = "sheet-size";

/// The size the user chose for the sheet, in logical pixels: its width,
/// and the most height it takes (shorter answers open shorter).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SheetSize {
    pub width: f64,
    pub height: f64,
}

impl Default for SheetSize {
    fn default() -> Self {
        Self::new(WIDTH, HEIGHT)
    }
}

impl SheetSize {
    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }

    /// Within the bounds, and within the screen's height when known.
    fn clamped(self, work_height: Option<f64>) -> Self {
        let tallest = tallest(work_height);
        let fine = |n: f64, fallback: f64| if n.is_finite() { n } else { fallback };
        Self::new(
            fine(self.width, WIDTH).clamp(MIN_WIDTH, MAX_WIDTH).round(),
            fine(self.height, HEIGHT).clamp(MIN_HEIGHT, tallest).round(),
        )
    }

    fn load(home: &std::path::Path) -> Self {
        std::fs::read_to_string(home.join(SIZE_FILE))
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    fn save(&self, home: &std::path::Path) -> std::io::Result<()> {
        std::fs::write(
            home.join(SIZE_FILE),
            format!("{} {}\n", self.width, self.height),
        )
    }

    /// "width height"; anything else is the usual size.
    fn parse(text: &str) -> Self {
        let numbers: Vec<f64> = text
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .filter(|n: &f64| n.is_finite())
            .collect();
        match numbers[..] {
            [width, height] => Self::new(width, height).clamped(None),
            _ => Self::default(),
        }
    }
}

/// The tallest the sheet may be on a screen this high.
fn tallest(work_height: Option<f64>) -> f64 {
    work_height
        .map(|work| (work - SCREEN_MARGIN).max(MIN_HEIGHT))
        .unwrap_or(f64::MAX)
}

/// The height for text that needs `wanted`: no less than the smallest
/// sheet, no more than the user's height or the screen.
fn fit_height(wanted: f64, chosen: f64, work_height: Option<f64>) -> f64 {
    let most = chosen.min(tallest(work_height)).max(MIN_HEIGHT);
    let wanted = if wanted.is_finite() { wanted } else { most };
    wanted.clamp(MIN_HEIGHT, most).round()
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

    #[test]
    fn the_sheet_is_as_tall_as_its_text_needs() {
        // A short answer opens short, a long one stops at the chosen height.
        assert_eq!(fit_height(320.4, 600.0, Some(1040.0)), 320.0);
        assert_eq!(fit_height(5000.0, 600.0, Some(1040.0)), 600.0);
        assert_eq!(fit_height(40.0, 600.0, Some(1040.0)), MIN_HEIGHT);
        // A small screen limits it, whatever was chosen.
        assert_eq!(
            fit_height(5000.0, 900.0, Some(700.0)),
            700.0 - SCREEN_MARGIN
        );
        assert_eq!(fit_height(f64::NAN, 600.0, None), 600.0);
    }

    #[test]
    fn a_chosen_size_stays_in_bounds() {
        let size = SheetSize::new(100.0, 9000.0).clamped(Some(1000.0));
        assert_eq!(size, SheetSize::new(MIN_WIDTH, 1000.0 - SCREEN_MARGIN));
        let size = SheetSize::new(f64::INFINITY, 400.4).clamped(None);
        assert_eq!(size, SheetSize::new(WIDTH, 400.0));
    }

    #[test]
    fn the_size_is_remembered() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(SheetSize::load(home.path()), SheetSize::default());
        SheetSize::new(620.0, 800.0).save(home.path()).unwrap();
        assert_eq!(SheetSize::load(home.path()), SheetSize::new(620.0, 800.0));
        std::fs::write(home.path().join(SIZE_FILE), "wide tall").unwrap();
        assert_eq!(SheetSize::load(home.path()), SheetSize::default());
        assert_eq!(
            SheetSize::parse("10 10"),
            SheetSize::new(MIN_WIDTH, MIN_HEIGHT)
        );
    }
}
