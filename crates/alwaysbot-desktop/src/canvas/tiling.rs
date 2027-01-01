//! Letting a tiling desktop (Hyprland, Sway and others) tile the canvas:
//! a setting, off by default.
//!
//! Desktops float a window whose smallest and largest size are the same,
//! which is how the canvas floats otherwise. With the setting on it only
//! has a small smallest size. While it is tiled its size is the desktop's
//! to choose, and the size it has when it floats is remembered for later.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use alwaysbot_core::paths::Paths;
use alwaysbot_core::Config;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow, WindowSizeConstraints};

#[cfg(target_os = "linux")]
use super::TITLE;
use super::{WindowSize, LABEL};

/// Small enough for any tile: a window that may not be as small as its
/// tile is cut off or lies over its neighbors.
pub const SMALLEST: (f64, f64) = (240.0, 160.0);
/// How long a desktop gets to give the window the size asked for.
const SETTLE: Duration = Duration::from_millis(300);

/// The desktop may tile the canvas.
static ON: AtomicBool = AtomicBool::new(false);
/// Pinning took the canvas out of its tile, so unpinning puts it back.
static LIFTED: AtomicBool = AtomicBool::new(false);

pub fn is_on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Reads the setting for a window about to open.
pub fn on_opening() -> bool {
    let on = Paths::discover()
        .is_ok_and(|paths| Config::load(&paths.config()).is_ok_and(|config| wanted(&config)));
    ON.store(on, Ordering::Relaxed);
    LIFTED.store(false, Ordering::Relaxed);
    on
}

/// Only Linux has desktops that tile.
fn wanted(config: &Config) -> bool {
    cfg!(target_os = "linux") && config.bot.canvas_tiling
}

/// The setting may have changed. An open canvas is taken off the screen
/// and put back, because desktops only decide whether to tile a window when
/// it appears.
pub fn changed(app: &AppHandle, config: &Config) {
    let on = wanted(config);
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    if ON.swap(on, Ordering::Relaxed) == on {
        return;
    }
    LIFTED.store(false, Ordering::Relaxed);
    let _ = window.hide();
    let sized = if on {
        loosen(&window)
    } else {
        let size = remembered(&window);
        crate::fix_size(&window, (size.width, size.height))
    };
    if let Err(e) = sized {
        eprintln!("The canvas could not change its size: {e}");
    }
    let _ = window.show();
    let _ = app.emit_to(LABEL, "canvas-window", ());
}

/// Lets the desktop give the window any size.
fn loosen(window: &WebviewWindow) -> tauri::Result<()> {
    let side = |length: f64| Some(tauri::LogicalUnit::new(length).into());
    window.set_size_constraints(WindowSizeConstraints {
        min_width: side(SMALLEST.0),
        min_height: side(SMALLEST.1),
        max_width: None,
        max_height: None,
    })
}

fn remembered(window: &WebviewWindow) -> WindowSize {
    Paths::discover()
        .map(|paths| WindowSize::load(&paths.home))
        .unwrap_or_default()
        .clamped(crate::work_height(window))
}

/// Whether the canvas lies in a tile now. Hyprland and Sway say; elsewhere
/// the toolkit does, if the desktop told it.
pub fn is_tiled(window: &WebviewWindow) -> bool {
    #[cfg(target_os = "linux")]
    if is_on() {
        return crate::desk::own_window_tiled(TITLE).unwrap_or_else(|| {
            use gtk::prelude::WidgetExt;
            let shown = window.gtk_window().ok().and_then(|window| window.window());
            shown.is_some_and(|shown| shown.state().contains(gtk::gdk::WindowState::TILED))
        });
    }
    let _ = window;
    false
}

/// The window was given `size` for good. Once it really has it, that size
/// is remembered if the user chose it (`keep`), and the window may be tiled
/// again. A desktop that kept its own size leaves the remembered one alone.
pub fn settle(window: &WebviewWindow, size: WindowSize, keep: bool) {
    let window = window.clone();
    std::thread::spawn(move || {
        std::thread::sleep(SETTLE);
        if !is_on() {
            return;
        }
        let took = window
            .inner_size()
            .ok()
            .zip(window.scale_factor().ok())
            .is_some_and(|(now, scale)| {
                let now = now.to_logical::<f64>(scale);
                size.is_about(now.width, now.height)
            });
        if keep && took {
            size.remember();
        }
        if let Err(e) = loosen(&window) {
            eprintln!("The canvas could not be let go of: {e}");
        }
    });
}

/// The canvas was pinned or let go; `from_tile` says it lay in a tile
/// before. A pinned window floats, so it gets the size it has when it
/// floats, and goes back to its tile afterwards.
pub fn pinned(window: &WebviewWindow, on: bool, from_tile: bool) -> Result<(), String> {
    if on {
        LIFTED.store(from_tile, Ordering::Relaxed);
        if from_tile {
            let size = remembered(window);
            crate::fix_size(window, (size.width, size.height)).map_err(|e| e.to_string())?;
            settle(window, size, false);
        }
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    if LIFTED.swap(false, Ordering::Relaxed) && is_on() {
        return crate::desk::tile_own_window(TITLE);
    }
    Ok(())
}

/// What the page needs to know about its window.
#[derive(Serialize)]
pub struct Tile {
    tiled: bool,
}

/// Asked by the page whenever its size changes: in a tile it fills the
/// window and has no handles of its own.
#[tauri::command]
pub fn canvas_tile(window: WebviewWindow) -> Tile {
    Tile {
        tiled: is_tiled(&window),
    }
}
