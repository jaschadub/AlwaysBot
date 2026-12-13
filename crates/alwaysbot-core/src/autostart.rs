//! Starting at login, as an opt-in: an XDG autostart entry
//! (`$XDG_CONFIG_HOME/autostart/alwaysbot.desktop`, by default under
//! `~/.config`) that desktops following the XDG autostart specification
//! (GNOME, KDE Plasma, Xfce, Cinnamon, MATE, LXQt and others) start at
//! login. Hyprland and Sway do not read these entries; there the user adds
//! `exec-once = alwaysbot-desktop` (Hyprland) or `exec alwaysbot-desktop`
//! (Sway) to their configuration, or runs a helper such as `dex -a` or
//! uwsm's autostart.
//!
//! On a Mac the entry is a LaunchAgent instead
//! (`~/Library/LaunchAgents/org.alwaysbot.desktop.plist`), which launchd
//! starts at login.
//!
//! The entry carries a mark of its own, so only a file AlwaysBot wrote is
//! ever replaced or removed; a file the user made by hand is left alone.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The entry's file name inside the autostart folder.
#[cfg(not(target_os = "macos"))]
pub const FILE_NAME: &str = "alwaysbot.desktop";
#[cfg(target_os = "macos")]
pub const FILE_NAME: &str = "org.alwaysbot.desktop.plist";
/// The desktop program's name as installed by the packages.
pub const DESKTOP_PROGRAM: &str = "alwaysbot-desktop";
/// The line that marks an entry AlwaysBot wrote.
const MARK: &str = "X-AlwaysBot-Autostart=true";
/// What to put in a Hyprland configuration instead.
pub const HYPRLAND_LINE: &str = "exec-once = alwaysbot-desktop";

/// Whether AlwaysBot starts at login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// No entry.
    Off,
    /// AlwaysBot's entry, starting this command line.
    On { exec: String },
    /// An entry AlwaysBot did not write, or one turned off with `Hidden`.
    /// It is left alone.
    Other,
}

impl Status {
    pub fn is_on(&self) -> bool {
        matches!(self, Status::On { .. })
    }
}

/// The autostart folder: `$XDG_CONFIG_HOME/autostart`, or
/// `~/.config/autostart` when that is unset, empty or not absolute (as the
/// specification says).
pub fn folder_from(config_home: Option<&str>, home: Option<&Path>) -> Option<PathBuf> {
    match config_home.map(Path::new).filter(|p| p.is_absolute()) {
        Some(dir) => Some(dir.join("autostart")),
        None => home.map(|home| home.join(".config").join("autostart")),
    }
}

/// Why start at login is not offered on this system, when it is not.
/// Linux desktops read XDG autostart entries and a Mac LaunchAgents.
pub fn unsupported() -> Option<&'static str> {
    (!cfg!(any(target_os = "linux", target_os = "macos")))
        .then_some("start at login works on Linux and macOS only for now")
}

/// The autostart folder for this user, from the environment. `None` on
/// systems that do not read XDG autostart entries.
pub fn folder() -> Option<PathBuf> {
    if unsupported().is_some() {
        return None;
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute());
    if cfg!(target_os = "macos") {
        return home.map(|home| home.join("Library").join("LaunchAgents"));
    }
    let config_home = std::env::var("XDG_CONFIG_HOME").ok();
    folder_from(config_home.as_deref(), home.as_deref())
}

/// Picks the program the entry starts. An AppImage is started through its
/// own file (`$APPIMAGE`), since the program inside it lives in a folder
/// that is gone once it stops. A program that is the one found on `PATH`
/// is named without its folder, so the entry still works after an update
/// moves it; anything else (a build of one's own) by its full path.
pub fn pick_program(appimage: Option<&str>, exe: &Path, found_on_path: bool) -> PathBuf {
    if let Some(image) = appimage.map(Path::new).filter(|p| p.is_absolute()) {
        return image.to_path_buf();
    }
    if found_on_path {
        if let Some(name) = exe.file_name() {
            return PathBuf::from(name);
        }
    }
    exe.to_path_buf()
}

/// Where `name` is found on `PATH`, if anywhere.
/// Folders given relative to the current one are skipped. On Windows the
/// name is tried with `.exe` and the other `PATHEXT` endings.
pub fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let absolute: Vec<PathBuf> = std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .collect();
    let path = std::env::join_paths(absolute).ok()?;
    let pathext = std::env::var("PATHEXT").ok();
    let endings = crate::program::endings_for(cfg!(windows), pathext.as_deref());
    crate::program::find_in(name, &path, &endings)
}

/// The program the entry should start for the desktop program at `exe`,
/// from this process's environment (`$APPIMAGE`, `PATH`).
pub fn program_for(exe: &Path) -> PathBuf {
    let appimage = std::env::var("APPIMAGE").ok();
    let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    let found_on_path = exe
        .file_name()
        .and_then(|name| on_path(&name.to_string_lossy()))
        .is_some_and(|found| same(&found, exe));
    pick_program(appimage.as_deref(), exe, found_on_path)
}

/// One argument of an `Exec` line, quoted as the desktop entry
/// specification asks, with the string escape for backslashes applied.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn exec_argument(arg: &str) -> Result<String, String> {
    if arg.is_empty() || arg.chars().any(char::is_control) {
        return Err(format!(
            "the program's path {arg:?} cannot go in an autostart entry"
        ));
    }
    let reserved = |c: char| " \t'\"\\><~|&;$*?#()`".contains(c);
    let arg = arg.replace('%', "%%");
    if !arg.chars().any(reserved) {
        return Ok(arg);
    }
    let mut quoted = String::from("\"");
    for c in arg.chars() {
        match c {
            // Escaped for the quoting, then the backslash for the string.
            '"' | '`' | '$' => {
                quoted.push_str("\\\\");
                quoted.push(c);
            }
            '\\' => quoted.push_str("\\\\\\\\"),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    Ok(quoted)
}

/// The entry's text for starting `program`: a LaunchAgent on a Mac.
#[cfg(target_os = "macos")]
pub fn entry(program: &Path) -> Result<String, String> {
    launch_agent(program)
}

/// A LaunchAgent that starts `program` at login. Its mark and the program
/// are also kept in comments, so [`status`] reads it like a desktop entry.
pub fn launch_agent(program: &Path) -> Result<String, String> {
    let path = program.to_string_lossy();
    if path.is_empty() || path.chars().any(char::is_control) || path.contains("--") {
        return Err(format!(
            "the program's path {path:?} cannot go in a LaunchAgent"
        ));
    }
    let xml = path
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <!-- {MARK} -->\n\
         <!-- Exec={path} -->\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         <key>Label</key>\n\
         <string>org.alwaysbot.desktop</string>\n\
         <key>ProgramArguments</key>\n\
         <array>\n\
         <string>{xml}</string>\n\
         </array>\n\
         <key>RunAtLoad</key>\n\
         <true/>\n\
         <key>ProcessType</key>\n\
         <string>Interactive</string>\n\
         </dict>\n\
         </plist>\n"
    ))
}

/// The entry's text for starting `program`.
#[cfg(not(target_os = "macos"))]
pub fn entry(program: &Path) -> Result<String, String> {
    let exec = exec_argument(&program.to_string_lossy())?;
    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=AlwaysBot\n\
         Comment=A local, always-on desktop AI buddy\n\
         Exec={exec}\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n\
         {MARK}\n"
    ))
}

/// Whether AlwaysBot starts at login, from the entry in `folder`.
pub fn status(folder: &Path) -> Status {
    let Ok(text) = fs::read_to_string(folder.join(FILE_NAME)) else {
        return Status::Off;
    };
    // A LaunchAgent keeps its mark and program in comments.
    let lines: Vec<&str> = text
        .lines()
        .map(|line| {
            let line = line.trim();
            line.strip_prefix("<!-- ")
                .and_then(|l| l.strip_suffix(" -->"))
                .unwrap_or(line)
        })
        .collect();
    let hidden = lines.contains(&"Hidden=true");
    if !lines.contains(&MARK) || hidden {
        return Status::Other;
    }
    let exec = lines
        .iter()
        .find_map(|line| line.strip_prefix("Exec="))
        .unwrap_or_default()
        .to_string();
    Status::On { exec }
}

/// Writes the entry that starts `program` at login. An entry AlwaysBot did
/// not write is not replaced.
pub fn enable(folder: &Path, program: &Path) -> io::Result<()> {
    if status(folder) == Status::Other {
        return Err(io::Error::other(format!(
            "{} was not written by AlwaysBot; remove it or edit it by hand",
            folder.join(FILE_NAME).display()
        )));
    }
    let text = entry(program).map_err(io::Error::other)?;
    fs::create_dir_all(folder)?;
    let path = folder.join(FILE_NAME);
    let fresh = folder.join(format!(".{FILE_NAME}.new"));
    fs::write(&fresh, text)?;
    fs::rename(&fresh, &path)
}

/// Removes AlwaysBot's entry. Returns whether there was one. An entry
/// AlwaysBot did not write is not removed.
pub fn disable(folder: &Path) -> io::Result<bool> {
    match status(folder) {
        Status::Off => Ok(false),
        Status::On { .. } => {
            fs::remove_file(folder.join(FILE_NAME))?;
            Ok(true)
        }
        Status::Other => Err(io::Error::other(format!(
            "{} was not written by AlwaysBot; remove it by hand",
            folder.join(FILE_NAME).display()
        ))),
    }
}

/// Whether the desktop in this session reads XDG autostart entries. Only
/// the window managers known not to are named; anything else is assumed to.
pub fn desktop_reads_entries(current_desktop: &str) -> bool {
    !current_desktop
        .split(':')
        .any(|name| matches!(name.to_ascii_lowercase().as_str(), "hyprland" | "sway"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launch_agent_is_read_back_as_on() {
        let dir = tempfile::tempdir().unwrap();
        let program = Path::new("/Applications/AlwaysBot.app/Contents/MacOS/alwaysbot-desktop");
        let text = launch_agent(program).unwrap();
        assert!(text.contains("<key>RunAtLoad</key>"));
        fs::write(dir.path().join(FILE_NAME), text).unwrap();
        assert_eq!(
            status(dir.path()),
            Status::On {
                exec: program.to_string_lossy().into_owned()
            }
        );
        assert!(launch_agent(Path::new("/a--b")).is_err());
        assert!(launch_agent(Path::new("/a/b&c"))
            .unwrap()
            .contains("/a/b&amp;c"));
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_follows_xdg_config_home() {
        let home = Path::new("/home/pat");
        assert_eq!(
            folder_from(Some("/tmp/conf"), Some(home)),
            Some(PathBuf::from("/tmp/conf/autostart"))
        );
        for unset in [None, Some(""), Some("relative/conf")] {
            assert_eq!(
                folder_from(unset, Some(home)),
                Some(PathBuf::from("/home/pat/.config/autostart"))
            );
        }
        assert_eq!(folder_from(None, None), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_program_is_the_appimage_the_name_on_path_or_the_full_path() {
        let exe = Path::new("/usr/bin/alwaysbot-desktop");
        assert_eq!(
            pick_program(Some("/home/pat/Apps/AlwaysBot.AppImage"), exe, true),
            PathBuf::from("/home/pat/Apps/AlwaysBot.AppImage")
        );
        assert_eq!(
            pick_program(None, exe, true),
            PathBuf::from("alwaysbot-desktop")
        );
        assert_eq!(pick_program(Some(""), exe, false), exe.to_path_buf());
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn the_entry_quotes_paths_as_the_specification_asks() {
        let text = entry(Path::new("alwaysbot-desktop")).unwrap();
        assert!(text.starts_with("[Desktop Entry]\nType=Application\n"));
        assert!(text.contains("\nExec=alwaysbot-desktop\n"), "{text}");
        assert!(text.contains(MARK));
        let text = entry(Path::new("/home/pat/My Apps/50%/AlwaysBot$1.AppImage")).unwrap();
        assert!(
            text.contains("\nExec=\"/home/pat/My Apps/50%%/AlwaysBot\\\\$1.AppImage\"\n"),
            "{text}"
        );
        assert!(entry(Path::new("/tmp/a\nb")).is_err());
    }

    #[test]
    fn on_off_and_status_touch_only_our_own_entry() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("autostart");
        assert_eq!(status(&folder), Status::Off);
        assert!(!disable(&folder).unwrap());

        enable(&folder, Path::new("alwaysbot-desktop")).unwrap();
        assert_eq!(
            status(&folder),
            Status::On {
                exec: "alwaysbot-desktop".to_string()
            }
        );
        // Turning it on again replaces our own entry.
        enable(&folder, Path::new("/opt/alwaysbot-desktop")).unwrap();
        assert!(status(&folder).is_on());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        assert!(disable(&folder).unwrap());
        assert_eq!(status(&folder), Status::Off);

        // A hand-made entry is neither replaced nor removed.
        fs::write(
            folder.join(FILE_NAME),
            "[Desktop Entry]\nExec=alwaysbot-desktop --pet\n",
        )
        .unwrap();
        assert_eq!(status(&folder), Status::Other);
        assert!(enable(&folder, Path::new("alwaysbot-desktop")).is_err());
        assert!(disable(&folder).is_err());
        assert!(folder.join(FILE_NAME).exists());
    }

    #[test]
    fn hyprland_and_sway_do_not_read_entries() {
        assert!(!desktop_reads_entries("Hyprland"));
        assert!(!desktop_reads_entries("sway"));
        assert!(desktop_reads_entries("GNOME"));
        assert!(desktop_reads_entries("ubuntu:GNOME"));
        assert!(desktop_reads_entries("KDE"));
    }
}
