//! macOS: a window cannot have an input region there, so a watcher looks
//! where the pointer is a few dozen times a second and lets the whole
//! window ignore the mouse while the pointer is outside the areas that take
//! clicks. The app also keeps out of the Dock and the app switcher, like
//! other menu bar helpers.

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

/// Keeps the pet's window above the others, the Dock included, and on
/// every desktop space. Above the Dock because with the Dock hidden the
/// pet walks on the screen's bottom edge, where the Dock slides up over it.
pub fn make_overlay(window: &WebviewWindow, _wayland: bool) -> Result<(), String> {
    window
        .set_visible_on_all_workspaces(true)
        .map_err(|e| e.to_string())?;
    let ns_window = window.ns_window().map_err(|e| e.to_string())?;
    alwaysbot_layer::macos::float_above_dock(ns_window)
}

/// Keeps the app out of the Dock and the app switcher: it lives in the menu
/// bar and in its own floating window.
pub fn prepare_app(app: &mut tauri::App) {
    app.set_activation_policy(tauri::ActivationPolicy::Accessory);
}

/// Gives the app the `PATH` the user's terminal has.
///
/// An app opened from Finder or the Dock starts with only the system's
/// folders on its `PATH`, so Ollama, Piper and the coding agents, which
/// Homebrew, npm and the like put elsewhere, would not be found. The login
/// shell is asked for its `PATH`, and the usual places are added in case it
/// does not answer. Call it first thing, before any other thread starts.
pub fn adopt_login_path() {
    let current = std::env::var_os("PATH").unwrap_or_default();
    let mut folders: Vec<std::path::PathBuf> = login_path()
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    folders.extend(std::env::split_paths(&current));
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    for usual in ["/opt/homebrew/bin", "/usr/local/bin"] {
        folders.push(usual.into());
    }
    if let Some(home) = home {
        for usual in [".local/bin", ".cargo/bin", ".npm-global/bin", ".bun/bin"] {
            folders.push(home.join(usual));
        }
    }
    let mut seen = std::collections::HashSet::new();
    folders.retain(|folder| !folder.as_os_str().is_empty() && seen.insert(folder.clone()));
    if let Ok(path) = std::env::join_paths(folders) {
        std::env::set_var("PATH", path);
    }
}

/// What the user's login shell has on its `PATH`, if it answers within a
/// few seconds.
fn login_path() -> Option<String> {
    use std::process::{Command, Stdio};
    use std::time::Instant;

    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
    let mut child = Command::new(shell)
        .args(["-l", "-c", "printf %s \"$PATH\""])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < Duration::from_secs(3) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let output = child.wait_with_output().ok()?;
    let path = String::from_utf8(output.stdout).ok()?;
    (!path.trim().is_empty()).then(|| path.trim().to_string())
}
