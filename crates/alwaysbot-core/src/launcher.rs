//! AlwaysBot in the desktop's app menu, for copies that no package
//! installed (a release tarball or a build of one's own): a desktop entry
//! in `$XDG_DATA_HOME/applications` (by default `~/.local/share`) and its
//! icon in the user's icon theme folder. The `.deb` and `.rpm` packages
//! bring their own entry, so this is only for the rest. `install.sh` writes
//! the same entry, mark included, for the AppImage, which has no command
//! line program; keep the two in step.
//!
//! Like the autostart entry, the file carries a mark, so only an entry
//! AlwaysBot wrote is replaced or removed.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The entry's file name inside the applications folder.
pub const FILE_NAME: &str = "alwaysbot.desktop";
/// The icon's name in the icon theme.
pub const ICON_NAME: &str = "alwaysbot";
/// The line that marks an entry AlwaysBot wrote.
const MARK: &str = "X-AlwaysBot-Launcher=true";

/// The user's data folder: `$XDG_DATA_HOME`, or `~/.local/share` when that
/// is unset, empty or not absolute.
pub fn data_home_from(data_home: Option<&str>, home: Option<&Path>) -> Option<PathBuf> {
    match data_home.map(Path::new).filter(|p| p.is_absolute()) {
        Some(dir) => Some(dir.to_path_buf()),
        None => home.map(|home| home.join(".local").join("share")),
    }
}

/// The user's data folder, from the environment.
pub fn data_home() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute());
    let data_home = std::env::var("XDG_DATA_HOME").ok();
    data_home_from(data_home.as_deref(), home.as_deref())
}

/// Where the entry goes under `data_home`.
pub fn entry_path(data_home: &Path) -> PathBuf {
    data_home.join("applications").join(FILE_NAME)
}

/// Where the icon goes under `data_home`.
pub fn icon_path(data_home: &Path) -> PathBuf {
    data_home
        .join("icons")
        .join("hicolor")
        .join("128x128")
        .join("apps")
        .join(format!("{ICON_NAME}.png"))
}

/// Whether a package already put AlwaysBot in the app menu: an entry in a
/// system applications folder that starts the desktop program.
pub fn installed_by_package(system_folders: &[PathBuf]) -> Option<PathBuf> {
    system_folders.iter().find_map(|folder| {
        let entries = fs::read_dir(folder).ok()?;
        entries.flatten().map(|e| e.path()).find(|path| {
            path.extension().is_some_and(|ext| ext == "desktop")
                && fs::read_to_string(path).is_ok_and(|text| {
                    text.lines()
                        .any(|line| line.starts_with("Exec=") && line.contains("alwaysbot-desktop"))
                })
        })
    })
}

/// The system applications folders from `$XDG_DATA_DIRS`.
pub fn system_folders() -> Vec<PathBuf> {
    let dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    std::env::split_paths(&dirs)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("applications"))
        .collect()
}

/// The entry's text for starting `program`.
pub fn entry(program: &Path) -> Result<String, String> {
    let path = program.to_string_lossy();
    if path.is_empty() || path.chars().any(char::is_control) {
        return Err(format!(
            "the program's path {path:?} cannot go in an app menu entry"
        ));
    }
    let reserved = |c: char| " \t'\"\\><~|&;$*?#()`%".contains(c);
    if path.chars().any(reserved) {
        return Err(format!(
            "the program's path {path:?} has characters an app menu entry cannot hold; \
             move it somewhere simpler, such as ~/.local/bin"
        ));
    }
    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=AlwaysBot\n\
         Comment=A local, always-on desktop AI buddy\n\
         Exec={path}\n\
         Icon={ICON_NAME}\n\
         Terminal=false\n\
         Categories=Utility;\n\
         StartupWMClass=alwaysbot-desktop\n\
         {MARK}\n"
    ))
}

/// Whether AlwaysBot wrote the entry at `path`; `None` when there is none.
pub fn ours(path: &Path) -> Option<bool> {
    let text = fs::read_to_string(path).ok()?;
    Some(text.lines().any(|line| line.trim() == MARK))
}

/// Writes the entry for `program` and its icon. An entry AlwaysBot did not
/// write is not replaced.
pub fn enable(data_home: &Path, program: &Path, icon: &[u8]) -> io::Result<()> {
    let path = entry_path(data_home);
    if ours(&path) == Some(false) {
        return Err(io::Error::other(format!(
            "{} was not written by AlwaysBot; remove it or edit it by hand",
            path.display()
        )));
    }
    let text = entry(program).map_err(io::Error::other)?;
    let icon_file = icon_path(data_home);
    if let Some(folder) = icon_file.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(&icon_file, icon)?;
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let fresh = path.with_extension("desktop.new");
    fs::write(&fresh, text)?;
    fs::rename(&fresh, &path)
}

/// Removes AlwaysBot's entry and icon. Returns whether there was an entry.
pub fn disable(data_home: &Path) -> io::Result<bool> {
    let path = entry_path(data_home);
    match ours(&path) {
        None => Ok(false),
        Some(true) => {
            fs::remove_file(&path)?;
            let _ = fs::remove_file(icon_path(data_home));
            Ok(true)
        }
        Some(false) => Err(io::Error::other(format!(
            "{} was not written by AlwaysBot; remove it by hand",
            path.display()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_removes_only_its_own_entry() {
        let dir = tempfile::tempdir().unwrap();
        let program = Path::new("/home/pat/.local/bin/alwaysbot-desktop");
        enable(dir.path(), program, b"png").unwrap();
        let text = fs::read_to_string(entry_path(dir.path())).unwrap();
        assert!(text.contains("Exec=/home/pat/.local/bin/alwaysbot-desktop\n"));
        assert!(text.contains("Icon=alwaysbot\n"));
        assert_eq!(fs::read(icon_path(dir.path())).unwrap(), b"png");
        assert!(disable(dir.path()).unwrap());
        assert!(!icon_path(dir.path()).exists());
        assert!(!disable(dir.path()).unwrap());

        fs::create_dir_all(entry_path(dir.path()).parent().unwrap()).unwrap();
        fs::write(entry_path(dir.path()), "[Desktop Entry]\nName=Mine\n").unwrap();
        assert!(enable(dir.path(), program, b"png").is_err());
        assert!(disable(dir.path()).is_err());
    }

    #[test]
    fn odd_paths_are_refused() {
        assert!(entry(Path::new("/home/pat/my apps/alwaysbot-desktop")).is_err());
        assert!(entry(Path::new("alwaysbot-desktop")).is_ok());
    }

    #[test]
    fn a_package_entry_is_found() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(installed_by_package(&[dir.path().to_path_buf()]), None);
        fs::write(
            dir.path().join("AlwaysBot.desktop"),
            "[Desktop Entry]\nExec=alwaysbot-desktop\n",
        )
        .unwrap();
        assert!(installed_by_package(&[dir.path().to_path_buf()]).is_some());
    }

    #[cfg(unix)]
    #[test]
    fn the_data_folder_follows_xdg_data_home() {
        let home = Path::new("/home/pat");
        assert_eq!(
            data_home_from(Some("/tmp/data"), Some(home)),
            Some(PathBuf::from("/tmp/data"))
        );
        assert_eq!(
            data_home_from(Some("rel"), Some(home)),
            Some(PathBuf::from("/home/pat/.local/share"))
        );
    }
}
