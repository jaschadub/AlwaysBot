//! Windows: like on a Mac, a window has no input region that a web view
//! keeps, so clicks are shaped by watching the pointer (`watched.rs`). The
//! pet floats above other windows as a tool window with no taskbar button.

use tauri::WebviewWindow;

pub use super::watched::set_click_areas;

/// Why the pet would look wrong here though its window would open. Never on
/// this system: see-through windows always work.
pub fn unfit_for_pet() -> Option<String> {
    None
}

/// Keeps the pet's window above the others and out of the taskbar and the
/// Alt+Tab list.
pub fn make_overlay(window: &WebviewWindow, _wayland: bool) -> Result<(), String> {
    window.set_skip_taskbar(true).map_err(|e| e.to_string())?;
    window.set_always_on_top(true).map_err(|e| e.to_string())
}

/// Nothing to prepare: the face's window already keeps out of the taskbar
/// (`skipTaskbar`), and the app lives in the notification area's tray.
pub fn prepare_app(_app: &mut tauri::App) {}

/// Adds the places where Ollama, Piper and the coding agents usually
/// install themselves for one user, in case the user's `PATH` lacks them
/// (an installer that changed `PATH` reaches only programs started after
/// the next sign-in). Call it first thing, before any other thread starts.
pub fn adopt_login_path() {
    let current = std::env::var_os("PATH").unwrap_or_default();
    let mut folders: Vec<std::path::PathBuf> = std::env::split_paths(&current).collect();
    let env = |name: &str| std::env::var_os(name).map(std::path::PathBuf::from);
    if let Some(local) = env("LOCALAPPDATA") {
        folders.push(local.join("Programs").join("Ollama"));
        folders.push(local.join("Programs").join("Piper"));
    }
    if let Some(roaming) = env("APPDATA") {
        folders.push(roaming.join("npm"));
    }
    if let Some(home) = env("USERPROFILE") {
        folders.push(home.join(".local").join("bin"));
        folders.push(home.join(".cargo").join("bin"));
        folders.push(home.join(".bun").join("bin"));
    }
    let mut seen = std::collections::HashSet::new();
    folders.retain(|folder| {
        !folder.as_os_str().is_empty() && seen.insert(folder.to_string_lossy().to_lowercase())
    });
    if let Ok(path) = std::env::join_paths(folders) {
        std::env::set_var("PATH", path);
    }
}
