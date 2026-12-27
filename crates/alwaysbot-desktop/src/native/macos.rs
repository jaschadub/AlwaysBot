//! macOS: a window cannot have an input region there, so clicks are shaped
//! by watching the pointer (`watched.rs`). The app also keeps out of the
//! Dock and the app switcher, like other menu bar helpers.

use std::time::Duration;

use tauri::WebviewWindow;

pub use super::watched::set_click_areas;

/// Why the pet would look wrong here though its window would open. Never on
/// this system: see-through windows always work.
pub fn unfit_for_pet() -> Option<String> {
    None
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
