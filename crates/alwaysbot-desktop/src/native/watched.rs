//! Click-through by watching the pointer, for systems where a window has
//! no input region (macOS, Windows): a few dozen times a second the
//! pointer's place is checked, and the whole window ignores the mouse while
//! the pointer is outside the areas that take clicks.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use tauri::WebviewWindow;

use crate::Area;

/// How often the pointer is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(40);

/// A window whose clicks are shaped, and what it does now.
struct Shaped {
    window: WebviewWindow,
    /// `None` means the whole window takes clicks.
    areas: Option<Vec<Area>>,
    /// Whether the window lets clicks through at the moment.
    ignoring: bool,
}

fn shaped() -> &'static Mutex<HashMap<String, Shaped>> {
    static SHAPED: OnceLock<Mutex<HashMap<String, Shaped>>> = OnceLock::new();
    SHAPED.get_or_init(|| {
        std::thread::Builder::new()
            .name("click-through".into())
            .spawn(watch)
            .expect("a thread for the click-through watcher");
        Mutex::new(HashMap::new())
    })
}

/// Lets clicks through the window everywhere except in `areas`; `None`
/// makes the whole window take them again.
///
/// No window is asked anything while the list is locked: asking waits for
/// the main thread, which may itself be waiting here.
pub fn set_click_areas(window: &WebviewWindow, areas: Option<Vec<Area>>) -> tauri::Result<()> {
    let release = {
        let mut all = shaped().lock().unwrap_or_else(|e| e.into_inner());
        let entry = all
            .entry(window.label().to_string())
            .or_insert_with(|| Shaped {
                window: window.clone(),
                areas: None,
                ignoring: false,
            });
        entry.areas = areas;
        let release = entry.areas.is_none() && entry.ignoring;
        if release {
            entry.ignoring = false;
        }
        release
    };
    if release {
        window.set_ignore_cursor_events(false)?;
    }
    Ok(())
}

/// Whether the pointer is over a part of the window that takes clicks.
fn pointer_inside(window: &WebviewWindow, areas: &[Area]) -> Option<bool> {
    if !window.is_visible().ok()? {
        return None;
    }
    let pointer = window.cursor_position().ok()?;
    let corner = window.inner_position().ok()?;
    let scale = window.scale_factor().ok()?;
    let x = (pointer.x - f64::from(corner.x)) / scale;
    let y = (pointer.y - f64::from(corner.y)) / scale;
    Some(super::takes_click(Some(areas), x, y))
}

fn watch() {
    loop {
        std::thread::sleep(LOOK_EVERY);
        let windows: Vec<(String, WebviewWindow, Vec<Area>, bool)> = {
            let all = shaped().lock().unwrap_or_else(|e| e.into_inner());
            all.iter()
                .filter_map(|(label, entry)| {
                    let areas = entry.areas.clone()?;
                    Some((label.clone(), entry.window.clone(), areas, entry.ignoring))
                })
                .collect()
        };
        for (label, window, areas, ignoring) in windows {
            let Some(inside) = pointer_inside(&window, &areas) else {
                continue;
            };
            if ignoring != inside || window.set_ignore_cursor_events(!inside).is_err() {
                continue;
            }
            let mut all = shaped().lock().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = all.get_mut(&label) {
                // The areas may have been dropped meanwhile; then the window
                // takes clicks everywhere again on the next look.
                entry.ignoring = !inside;
                if entry.areas.is_none() && !inside {
                    drop(all);
                    let _ = window.set_ignore_cursor_events(false);
                    if let Some(entry) = shaped()
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .get_mut(&label)
                    {
                        entry.ignoring = false;
                    }
                }
            }
        }
    }
}
