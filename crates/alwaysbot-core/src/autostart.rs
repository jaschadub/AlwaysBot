//! Starting at login, as an opt-in: an XDG autostart entry
//! (`$XDG_CONFIG_HOME/autostart/alwaysbot.desktop`, by default under
//! `~/.config`) that desktops following the XDG autostart specification
//! (GNOME, KDE Plasma, Xfce, Cinnamon, MATE, LXQt and others) start at
//! login. Hyprland and Sway do not read these entries; in their sessions
//! AlwaysBot adds a marked start line to the compositor's own configuration
//! file instead ([`Compositor`]): `hl.on("hyprland.start", …)` in Hyprland's
//! `hyprland.lua`, `exec-once = …` in the older `hyprland.conf`, `exec …`
//! for Sway.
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

/// The session's own way to start programs at login, where the desktop
/// does not read XDG autostart entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compositor {
    /// `hl.on("hyprland.start", …)` in `hypr/hyprland.lua`, or, up to
    /// Hyprland 0.56 and without that file, `exec-once = …` in
    /// `hypr/hyprland.conf`.
    Hyprland,
    /// `exec …` in `sway/config`.
    Sway,
}

impl Compositor {
    /// The compositor named in `XDG_CURRENT_DESKTOP`, when it is one that
    /// ignores XDG autostart entries.
    pub fn from_desktop(current_desktop: &str) -> Option<Self> {
        current_desktop
            .split(':')
            .find_map(|name| match name.to_ascii_lowercase().as_str() {
                "hyprland" => Some(Compositor::Hyprland),
                "sway" => Some(Compositor::Sway),
                _ => None,
            })
    }

    /// The compositor of this session, from the environment. Only on Linux.
    pub fn of_session() -> Option<Self> {
        if !cfg!(target_os = "linux") {
            return None;
        }
        Self::from_desktop(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default())
    }

    /// Its name, for messages.
    pub fn name(self) -> &'static str {
        match self {
            Compositor::Hyprland => "Hyprland",
            Compositor::Sway => "Sway",
        }
    }

    /// The line that starts `command` (as a shell reads it) once, when the
    /// session starts, in the language of the configuration file.
    fn start_line(self, lua: bool, command: &str) -> String {
        match self {
            Compositor::Hyprland if lua => {
                let command = command.replace('\\', r"\\").replace('"', r#"\""#);
                format!(r#"hl.on("hyprland.start", function() hl.exec_cmd("{command}") end)"#)
            }
            Compositor::Hyprland => format!("exec-once = {command}"),
            Compositor::Sway => format!("exec {command}"),
        }
    }

    /// Its configuration file under the configuration folder (as for
    /// [`folder_from`]: `$XDG_CONFIG_HOME`, else `~/.config`).
    pub fn config_from(self, config_home: Option<&str>, home: Option<&Path>) -> Option<PathBuf> {
        let base = match config_home.map(Path::new).filter(|p| p.is_absolute()) {
            Some(dir) => dir.to_path_buf(),
            None => home?.join(".config"),
        };
        Some(match self {
            Compositor::Hyprland => base.join("hypr").join("hyprland.conf"),
            Compositor::Sway => base.join("sway").join("config"),
        })
    }

    /// Its configuration file for this user, from the environment. Hyprland
    /// reads `hyprland.lua` rather than `hyprland.conf` when both are there,
    /// and from 0.57 on only `hyprland.lua`.
    pub fn config(self) -> Option<PathBuf> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|home| home.is_absolute());
        let config_home = std::env::var("XDG_CONFIG_HOME").ok();
        self.config_from(config_home.as_deref(), home.as_deref())
            .map(|path| self.in_use(path))
    }

    /// The file Hyprland reads, given where its `hyprland.conf` would be.
    fn in_use(self, conf: PathBuf) -> PathBuf {
        let lua = conf.with_extension("lua");
        if self == Compositor::Hyprland && (lua.exists() || !conf.exists()) {
            return lua;
        }
        conf
    }
}

/// Whether the configuration file at `path` is written in Lua.
fn is_lua(path: &Path) -> bool {
    path.extension().is_some_and(|kind| kind == "lua")
}

/// The comment line above the line AlwaysBot adds to a compositor's
/// configuration; only a line under it is ever changed or removed.
const COMPOSITOR_MARK: &str =
    "# AlwaysBot: start at login (added by AlwaysBot; its Start at login switch removes it)";
/// The same as a Lua comment.
const LUA_MARK: &str =
    "-- AlwaysBot: start at login (added by AlwaysBot; its Start at login switch removes it)";

fn is_mark(line: &str) -> bool {
    [COMPOSITOR_MARK, LUA_MARK].contains(&line.trim())
}

/// `program` as one word for the shell the compositor runs the line with.
fn shell_word(program: &Path) -> Result<String, String> {
    let text = program.to_string_lossy();
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err(format!(
            "the program's path {text:?} cannot go in a start line"
        ));
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+".contains(c);
    if text.chars().all(plain) {
        return Ok(text.into_owned());
    }
    Ok(format!("'{}'", text.replace('\'', r"'\''")))
}

/// Whether the configuration `text` has AlwaysBot's start line.
pub fn compositor_line_in(text: &str) -> bool {
    text.lines().any(is_mark)
}

/// `text` with AlwaysBot's start line for `program` added at the end (or
/// put in place of the one there).
pub fn with_compositor_line(
    text: &str,
    compositor: Compositor,
    lua: bool,
    program: &Path,
) -> Result<String, String> {
    let mut text = without_compositor_line(text);
    let line = compositor.start_line(lua, &shell_word(program)?);
    // Nothing may follow a closing `return` in a Lua file.
    let last = text
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty() && !line.starts_with("--"));
    if lua && last.is_some_and(|last| last.starts_with("return")) {
        return Err(format!(
            "the configuration ends with `return`, so nothing can be added after it; put this line above it by hand: {line}"
        ));
    }
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!(
        "\n{}\n{line}\n",
        if lua { LUA_MARK } else { COMPOSITOR_MARK }
    ));
    Ok(text)
}

/// `text` without AlwaysBot's start line: the mark, the line under it when
/// it starts a program, and the blank line AlwaysBot put above the mark.
pub fn without_compositor_line(text: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut kept: Vec<&str> = Vec::with_capacity(lines.len());
    let mut skip_exec = false;
    for line in lines {
        let trimmed = line.trim();
        if is_mark(trimmed) {
            if kept.last().is_some_and(|last| last.trim().is_empty()) {
                kept.pop();
            }
            skip_exec = true;
            continue;
        }
        if skip_exec {
            skip_exec = false;
            if trimmed.starts_with("exec") || trimmed.starts_with("hl.on(\"hyprland.start\"") {
                continue;
            }
        }
        kept.push(line);
    }
    kept.concat()
}

/// Whether the compositor's configuration at `path` starts AlwaysBot.
pub fn compositor_status(path: &Path) -> bool {
    fs::read_to_string(path).is_ok_and(|text| compositor_line_in(&text))
}

/// Adds or removes AlwaysBot's start line in the compositor's
/// configuration at `path`. Returns whether the file changed. A missing
/// file is never created: without one, the compositor uses its own
/// defaults, which a new file would replace. A link to the file (a dotfiles
/// folder) is followed and kept.
pub fn set_compositor_line(
    path: &Path,
    compositor: Compositor,
    wanted: bool,
    program: &Path,
) -> io::Result<bool> {
    let real = match fs::canonicalize(path) {
        Ok(real) => real,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(io::Error::other(format!(
                "{} has no configuration file at {}; add `{}` to yours by hand",
                compositor.name(),
                path.display(),
                compositor.start_line(is_lua(path), DESKTOP_PROGRAM)
            )))
        }
        Err(e) => return Err(e),
    };
    let text = fs::read_to_string(&real)?;
    let has = compositor_line_in(&text);
    if has == wanted {
        return Ok(false);
    }
    let program = resolved(program);
    let new = if wanted {
        with_compositor_line(&text, compositor, is_lua(path), &program).map_err(io::Error::other)?
    } else {
        without_compositor_line(&text)
    };
    let name = real
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let fresh = real.with_file_name(format!(".{name}.alwaysbot-new"));
    fs::write(&fresh, new)?;
    if let Ok(meta) = fs::metadata(&real) {
        let _ = fs::set_permissions(&fresh, meta.permissions());
    }
    fs::rename(&fresh, &real)?;
    Ok(true)
}

/// A bare program name as the full path `PATH` finds now: a compositor
/// may start programs before the user's own folders are on its `PATH`.
fn resolved(program: &Path) -> PathBuf {
    if program.is_absolute() {
        return program.to_path_buf();
    }
    on_path(&program.to_string_lossy()).unwrap_or_else(|| program.to_path_buf())
}

/// Whether AlwaysBot starts at login in this session: the compositor's own
/// start line on Hyprland and Sway, the autostart entry elsewhere.
pub fn is_on() -> bool {
    match Compositor::of_session() {
        Some(compositor) => compositor
            .config()
            .is_some_and(|path| compositor_status(&path)),
        None => folder().is_some_and(|folder| status(&folder).is_on()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hyprland_and_sway_are_told_apart() {
        assert_eq!(
            Compositor::from_desktop("Hyprland"),
            Some(Compositor::Hyprland)
        );
        assert_eq!(Compositor::from_desktop("sway"), Some(Compositor::Sway));
        assert_eq!(Compositor::from_desktop("ubuntu:GNOME"), None);
    }

    /// Hyprland and Sway run only where these are absolute paths.
    #[cfg(unix)]
    #[test]
    fn compositor_files_are_found_under_the_config_folder() {
        assert_eq!(
            Compositor::Hyprland.config_from(None, Some(Path::new("/home/pat"))),
            Some(PathBuf::from("/home/pat/.config/hypr/hyprland.conf"))
        );
        assert_eq!(
            Compositor::Sway.config_from(Some("/c"), None),
            Some(PathBuf::from("/c/sway/config"))
        );
    }

    #[test]
    fn the_compositor_line_is_added_and_removed_cleanly() {
        let before = "monitor=,preferred,auto,1\nexec-once = waybar";
        let program = Path::new("/usr/bin/alwaysbot-desktop");
        let with = with_compositor_line(before, Compositor::Hyprland, false, program).unwrap();
        assert!(compositor_line_in(&with));
        assert!(with.ends_with(&format!(
            "exec-once = waybar\n\n{COMPOSITOR_MARK}\nexec-once = /usr/bin/alwaysbot-desktop\n"
        )));
        // Adding again replaces, never doubles.
        let again = with_compositor_line(&with, Compositor::Hyprland, false, program).unwrap();
        assert_eq!(again, with);
        let without = without_compositor_line(&with);
        assert_eq!(without, format!("{before}\n"));
        assert!(!compositor_line_in(&without));
        // Lines around it stay as they were.
        let middle = format!("a\n{COMPOSITOR_MARK}\nexec alwaysbot-desktop\nb\n");
        assert_eq!(without_compositor_line(&middle), "a\nb\n");
        // A line the user put under the mark that starts nothing stays.
        let odd = format!("{COMPOSITOR_MARK}\nbindsym x y\n");
        assert_eq!(without_compositor_line(&odd), "bindsym x y\n");
    }

    #[test]
    fn hyprlands_lua_file_gets_a_lua_line() {
        let dir = tempfile::tempdir().unwrap();
        let conf = dir.path().join("hyprland.conf");
        let lua = dir.path().join("hyprland.lua");
        let program = Path::new("/usr/bin/alwaysbot-desktop");
        let in_use = || Compositor::Hyprland.in_use(conf.clone());
        // Neither file: the one new versions read. Then only the old one,
        // then both, where Hyprland takes the Lua one.
        assert_eq!(in_use(), lua);
        fs::write(&conf, "input {\n}\n").unwrap();
        assert_eq!(in_use(), conf);
        fs::write(&lua, "hl.config({})\n").unwrap();
        assert_eq!(in_use(), lua);
        let sway = dir.path().join("config");
        assert_eq!(Compositor::Sway.in_use(sway.clone()), sway);

        assert!(set_compositor_line(&lua, Compositor::Hyprland, true, program).unwrap());
        assert!(compositor_status(&lua));
        assert_eq!(
            fs::read_to_string(&lua).unwrap(),
            format!(
                "hl.config({{}})\n\n{LUA_MARK}\nhl.on(\"hyprland.start\", function() \
                 hl.exec_cmd(\"/usr/bin/alwaysbot-desktop\") end)\n"
            )
        );
        assert!(set_compositor_line(&lua, Compositor::Hyprland, false, program).unwrap());
        assert_eq!(fs::read_to_string(&lua).unwrap(), "hl.config({})\n");

        // The shell's quotes survive inside a Lua string.
        let odd = with_compositor_line("", Compositor::Hyprland, true, Path::new(r#"/a"b/it's"#));
        assert!(odd.unwrap().contains(r#"hl.exec_cmd("'/a\"b/it'\\''s'")"#));
        // A line after `return` would break the whole file.
        let module = "local a = {}\nreturn a\n-- end\n";
        assert!(with_compositor_line(module, Compositor::Hyprland, true, program).is_err());
    }

    #[test]
    fn odd_paths_are_quoted_for_the_shell() {
        assert_eq!(
            shell_word(Path::new("/opt/AlwaysBot/alwaysbot-desktop")).unwrap(),
            "/opt/AlwaysBot/alwaysbot-desktop"
        );
        assert_eq!(
            shell_word(Path::new("/home/pat/My Apps/it's.AppImage")).unwrap(),
            r"'/home/pat/My Apps/it'\''s.AppImage'"
        );
        assert!(shell_word(Path::new("/a\nb")).is_err());
    }

    #[test]
    fn the_compositor_file_is_edited_through_a_link_and_never_created() {
        let dir = tempfile::tempdir().unwrap();
        let program = Path::new("/usr/bin/alwaysbot-desktop");
        let missing = dir.path().join("hypr/hyprland.conf");
        assert!(set_compositor_line(&missing, Compositor::Hyprland, true, program).is_err());
        assert!(!missing.exists());

        let real = dir.path().join("dotfiles-hyprland.conf");
        fs::write(&real, "input {\n}\n").unwrap();
        let link = dir.path().join("hyprland.conf");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, &link).unwrap();
        #[cfg(not(unix))]
        fs::copy(&real, &link).unwrap();
        assert!(set_compositor_line(&link, Compositor::Hyprland, true, program).unwrap());
        assert!(!set_compositor_line(&link, Compositor::Hyprland, true, program).unwrap());
        assert!(compositor_status(&link));
        #[cfg(unix)]
        {
            assert!(fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink());
            assert!(compositor_status(&real));
        }
        assert!(set_compositor_line(&link, Compositor::Hyprland, false, program).unwrap());
        assert_eq!(fs::read_to_string(&link).unwrap(), "input {\n}\n");
    }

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
}
