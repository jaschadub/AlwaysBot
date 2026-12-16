//! The user's own program folders on `PATH`.
//!
//! A Linux desktop hands programs the `PATH` of the login. On Debian and
//! Ubuntu, `~/.profile` adds `~/.local/bin` only when it was already there
//! at login, so Piper installed with `pipx` (or Symbiont with `cargo
//! install`) stays unfound until the next login, by the desktop app and
//! by terminals opened before. Both programs add those folders at start.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Adds `~/.local/bin` and `~/.cargo/bin` to this process's `PATH` where
/// missing. Call it first thing, before any other thread starts.
pub fn adopt() {
    let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) else {
        return;
    };
    let current = std::env::var_os("PATH").unwrap_or_default();
    if let Some(path) = with_user_folders(&current, Path::new(&home)) {
        std::env::set_var("PATH", path);
    }
}

/// `current` with `~/.local/bin` and `~/.cargo/bin` added at the end where
/// they are missing; `None` when nothing needs adding.
pub fn with_user_folders(current: &OsStr, home: &Path) -> Option<OsString> {
    let mut folders: Vec<PathBuf> = std::env::split_paths(current)
        .filter(|folder| !folder.as_os_str().is_empty())
        .collect();
    let before = folders.len();
    for usual in [".local/bin", ".cargo/bin"] {
        let folder = home.join(usual);
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    if folders.len() == before {
        return None;
    }
    std::env::join_paths(folders).ok()
}

// The test uses Unix paths.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn user_folders_are_added_once_at_the_end() {
        let home = Path::new("/home/sam");
        let added = with_user_folders("/usr/bin:/bin".as_ref(), home).unwrap();
        assert_eq!(
            added,
            OsString::from("/usr/bin:/bin:/home/sam/.local/bin:/home/sam/.cargo/bin")
        );
        assert_eq!(with_user_folders(&added, home), None);
    }
}
