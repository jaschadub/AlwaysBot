//! A way to reach the running face from outside: `alwaysbot-desktop --talk`
//! and friends hand a one-word request to the instance that is already up.
//!
//! This is what makes a key in the desktop's own shortcut settings work
//! where an app may not register global hotkeys itself, as on Wayland.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use alwaysbot_core::paths::Paths;

/// What the running face can be asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// Listen now, or stop talking and listen.
    Talk,
    ToggleMute,
    ToggleDnd,
    /// Bring the face back when it is hidden.
    Show,
    /// Show the face with the chat open.
    Chat,
    /// Switch between the face in its window and the pet that roams.
    TogglePet,
    /// Text-only chat: no microphone, no spoken replies.
    TextOnlyOn,
    /// Voice again after text-only chat.
    TextOnlyOff,
    ToggleTextOnly,
    /// Ask about a part of the screen the user picks (it asks first).
    AskScreen,
    /// Quit, the pet vanishing in a puff of smoke first.
    Quit,
    /// Hand the selected text (the primary selection) to the bot.
    AskSelection,
}

impl Signal {
    pub const ALL: [Signal; 12] = [
        Signal::Talk,
        Signal::ToggleMute,
        Signal::ToggleDnd,
        Signal::Show,
        Signal::Chat,
        Signal::TogglePet,
        Signal::TextOnlyOn,
        Signal::TextOnlyOff,
        Signal::ToggleTextOnly,
        Signal::AskScreen,
        Signal::Quit,
        Signal::AskSelection,
    ];

    /// The word on the wire, and the flag without its dashes.
    pub fn word(self) -> &'static str {
        match self {
            Signal::Talk => "talk",
            Signal::ToggleMute => "toggle-mute",
            Signal::ToggleDnd => "toggle-dnd",
            Signal::Show => "show",
            Signal::Chat => "chat",
            Signal::TogglePet => "toggle-pet",
            Signal::TextOnlyOn => "text-only-on",
            Signal::TextOnlyOff => "text-only-off",
            Signal::ToggleTextOnly => "toggle-text-only",
            Signal::AskScreen => "ask-screen",
            Signal::Quit => "quit",
            Signal::AskSelection => "ask-selection",
        }
    }

    fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|signal| signal.word() == word)
    }
}

/// What the command line asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Invocation {
    /// Start the face.
    Run {
        voice: bool,
        /// Run through XWayland (`--x11`), where pet mode works on a
        /// Wayland desktop without layer-shell, such as GNOME.
        x11: bool,
    },
    /// Tell the face that is already running to do something.
    Tell(Signal),
    Help,
    /// Print the version and build.
    Version,
}

pub const USAGE: &str = "\
AlwaysBot's face as a small desktop window.

Usage: alwaysbot-desktop [--no-voice] [--x11]
       alwaysbot-desktop --version
       alwaysbot-desktop --talk | --toggle-mute | --toggle-dnd | --show | --chat
                         | --toggle-pet | --toggle-text-only | --text-only-on
                         | --text-only-off | --ask-screen | --ask-selection
                         | --quit

  --no-voice     start without the microphone and the voice, this time only
                 (text-only chat in the settings keeps them off for good)
  --x11          run through XWayland, so the pet can roam on a Wayland
                 desktop without layer-shell, such as GNOME; while pet mode
                 is on, later starts do this by themselves
  --talk         make the running face listen now (or stop talking and listen)
  --toggle-mute  switch the running face's microphone off or on
  --toggle-dnd   switch do not disturb on or off
  --show         bring the running face back when it is hidden
  --chat         show the running face with its chat open
  --toggle-pet   switch between the face's window and the pet that roams the screen
  --toggle-text-only, --text-only-on, --text-only-off
                 typing only: close the microphone and stop speaking replies,
                 or bring voice back; kept for the next start
  --ask-screen   ask about a part of the screen you pick (asks first)
  --ask-selection
                 hand the text selected in any window to the bot, which
                 catches it and asks what to do with it
  --quit         quit the running face, as Quit in its tray menu does

The second form talks to a face that is already running. Bind a key to
`alwaysbot-desktop --talk` in your desktop's shortcut settings to get a
talk key that works everywhere, also on Wayland.";

pub fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Invocation, String> {
    let mut voice = true;
    let mut x11 = false;
    let mut signal = None;
    for arg in args {
        match arg.as_str() {
            "--no-voice" => voice = false,
            "--x11" => x11 = true,
            "--help" | "-h" => return Ok(Invocation::Help),
            "--version" | "-V" => return Ok(Invocation::Version),
            other => {
                let word = other.strip_prefix("--").and_then(Signal::from_word);
                match (word, signal) {
                    (Some(word), None) => signal = Some(word),
                    (Some(_), Some(_)) => return Err("give one request at a time".to_string()),
                    (None, _) => return Err(format!("unknown option '{other}'")),
                }
            }
        }
    }
    Ok(match signal {
        Some(signal) => Invocation::Tell(signal),
        None => Invocation::Run { voice, x11 },
    })
}

/// Where the running face listens for requests.
pub fn socket_path(paths: &Paths) -> PathBuf {
    paths.home.join("desktop.sock")
}

/// Hands `signal` to the running face. An error means no face is running.
pub fn send(socket: &Path, signal: Signal) -> std::io::Result<()> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    writeln!(stream, "{}", signal.word())
}

/// Starts listening for requests and calls `on_signal` for each, on a
/// thread of its own. A socket left behind by a face that has gone is
/// replaced; one that still answers is an error, since two faces would both
/// listen to the microphone. Faces of this version are already kept to one
/// by `alwaysbot_core::instance` before they get here; this check still
/// catches an older AlwaysBot, which does not take that lock.
pub fn serve(socket: &Path, on_signal: impl Fn(Signal) + Send + 'static) -> std::io::Result<()> {
    if UnixStream::connect(socket).is_ok() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AddrInUse,
            "AlwaysBot's face is already running",
        ));
    }
    let _ = std::fs::remove_file(socket);
    if let Some(folder) = socket.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let listener = UnixListener::bind(socket)?;
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            // A caller that sends nothing must not hold up the next one.
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut line = String::new();
            if BufReader::new(stream).read_line(&mut line).is_ok() {
                if let Some(signal) = Signal::from_word(line.trim()) {
                    on_signal(signal);
                }
            }
        }
    });
    Ok(())
}

/// Removes the socket when the face quits, so no stale file is left in
/// AlwaysBot's folder. Only a socket is removed, never another kind of
/// file that happens to have its name.
pub fn remove(socket: &Path) {
    use std::os::unix::fs::FileTypeExt;
    let is_socket = std::fs::symlink_metadata(socket).is_ok_and(|m| m.file_type().is_socket());
    if is_socket {
        let _ = std::fs::remove_file(socket);
    }
}

/// Quits the app the normal way when the system asks it to stop (SIGTERM,
/// SIGINT, SIGHUP), so that what runs on exit, such as removing the
/// socket, runs then too.
pub fn quit_on_signals(app: tauri::AppHandle) {
    use tokio::signal::unix::{signal, SignalKind};
    tauri::async_runtime::spawn(async move {
        let (Ok(mut term), Ok(mut interrupt), Ok(mut hangup)) = (
            signal(SignalKind::terminate()),
            signal(SignalKind::interrupt()),
            signal(SignalKind::hangup()),
        ) else {
            eprintln!("Could not listen for quit requests from the system.");
            return;
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = interrupt.recv() => {}
            _ = hangup.recv() => {}
        }
        app.exit(0);
    });
}

/// Whether this is a Wayland session, where an app can neither register
/// global hotkeys nor keep itself above other windows.
pub fn on_wayland() -> bool {
    is_wayland(
        std::env::var("XDG_SESSION_TYPE").ok().as_deref(),
        std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()),
        std::env::var("GDK_BACKEND").ok().as_deref(),
    )
}

/// `GDK_BACKEND=x11` puts GTK, and so every window, on XWayland even in a
/// Wayland session, and then the X11 ways of placing windows apply.
fn is_wayland(
    session_type: Option<&str>,
    wayland_display: bool,
    gdk_backend: Option<&str>,
) -> bool {
    if gdk_backend.is_some_and(|backend| backend.trim().eq_ignore_ascii_case("x11")) {
        return false;
    }
    wayland_display || session_type.is_some_and(|kind| kind.eq_ignore_ascii_case("wayland"))
}

/// Whether this process runs on XWayland inside a Wayland session.
pub fn on_xwayland() -> bool {
    !on_wayland()
        && is_wayland(
            std::env::var("XDG_SESSION_TYPE").ok().as_deref(),
            std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()),
            None,
        )
}

/// Whether XWayland is there to run on: an X display in a Wayland session.
pub fn xwayland_available() -> bool {
    std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty())
}

/// Puts this process's windows on XWayland. `WAYLAND_DISPLAY` stays, so
/// programs it starts (such as wl-paste) still reach the desktop. Call it
/// first thing, before GTK or any other thread starts.
pub fn use_xwayland() {
    std::env::set_var("GDK_BACKEND", "x11");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn args(list: &[&str]) -> Result<Invocation, String> {
        parse_args(list.iter().map(|arg| arg.to_string()))
    }

    #[test]
    fn only_a_socket_is_removed() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("desktop.sock");
        let _listener = UnixListener::bind(&socket).unwrap();
        remove(&socket);
        assert!(!socket.exists());
        let file = folder.path().join("other");
        std::fs::write(&file, "keep").unwrap();
        remove(&file);
        assert!(file.exists());
    }

    #[test]
    fn reads_the_command_line() {
        assert_eq!(
            args(&[]),
            Ok(Invocation::Run {
                voice: true,
                x11: false
            })
        );
        assert_eq!(
            args(&["--no-voice"]),
            Ok(Invocation::Run {
                voice: false,
                x11: false
            })
        );
        assert_eq!(
            args(&["--x11"]),
            Ok(Invocation::Run {
                voice: true,
                x11: true
            })
        );
        assert_eq!(args(&["--talk"]), Ok(Invocation::Tell(Signal::Talk)));
        assert_eq!(
            args(&["--toggle-dnd"]),
            Ok(Invocation::Tell(Signal::ToggleDnd))
        );
        assert_eq!(args(&["-h"]), Ok(Invocation::Help));
        assert_eq!(args(&["--version"]), Ok(Invocation::Version));
        assert!(args(&["--talk", "--chat"]).is_err());
        assert!(args(&["--sing"]).unwrap_err().contains("--sing"));
        for signal in Signal::ALL {
            assert!(USAGE.contains(&format!("--{}", signal.word())));
        }
    }

    #[test]
    fn a_request_reaches_the_running_face() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("desktop.sock");
        assert!(send(&socket, Signal::Talk).is_err());

        let (seen, signals) = channel();
        serve(&socket, move |signal| {
            let _ = seen.send(signal);
        })
        .unwrap();
        send(&socket, Signal::Talk).unwrap();
        send(&socket, Signal::Chat).unwrap();
        let wait = Duration::from_secs(5);
        assert_eq!(signals.recv_timeout(wait), Ok(Signal::Talk));
        assert_eq!(signals.recv_timeout(wait), Ok(Signal::Chat));

        // A second face is turned away while the first one answers.
        let error = serve(&socket, |_| {}).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AddrInUse);
    }

    #[test]
    fn a_socket_left_behind_is_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("desktop.sock");
        drop(UnixListener::bind(&socket).unwrap());
        assert!(socket.exists());
        // Another test that starts a program at this moment can hold a copy
        // of the listener until that program starts, so the socket may still
        // answer for a moment. A face left behind by a crash has no such copy.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while UnixStream::connect(&socket).is_ok() {
            assert!(
                std::time::Instant::now() < deadline,
                "socket kept answering"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        serve(&socket, |_| {}).unwrap();
        send(&socket, Signal::Show).unwrap();
    }

    #[test]
    fn knows_a_wayland_session() {
        assert!(is_wayland(Some("wayland"), false, None));
        assert!(is_wayland(None, true, None));
        assert!(is_wayland(None, true, Some("wayland,x11")));
        assert!(!is_wayland(Some("x11"), false, None));
        assert!(!is_wayland(None, false, None));
        // GTK on XWayland in a Wayland session.
        assert!(!is_wayland(Some("wayland"), true, Some("x11")));
    }
}
