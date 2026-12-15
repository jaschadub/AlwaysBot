//! Watches desktop notifications for notification awareness
//! (`alwaysbot_core::notices`): `dbus-monitor` on the session bus, matching
//! only `Notify` calls, run as a child process on its own thread while the
//! engine runs (as the call and media watchers do). It works with any
//! notification server (mako, dunst, swaync, GNOME's). Off unless
//! `notifications.enabled`; nothing it sees is written anywhere. The
//! watching itself (`watch`) is Linux only; elsewhere the setting does
//! nothing, and the chat says so once (not on every start), and `doctor`
//! says so every time.

use std::process::Child;
use std::sync::{Arc, Mutex};

use alwaysbot_core::notices::Notice;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::Config;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

/// The watcher; dropping it ends `dbus-monitor`.
pub struct NoticeWatcher {
    child: Arc<Mutex<Option<Child>>>,
    pub notices: UnboundedReceiver<Result<Notice, String>>,
}

impl NoticeWatcher {
    /// A watcher when notifications are to be watched. Where they cannot
    /// be, the first start with the setting on gets a watcher that only
    /// says so; later starts get none.
    pub fn wanted(config: &Config, paths: &Paths) -> Option<Self> {
        if cfg!(test) || !config.notifications.enabled {
            // Tests send notifications themselves; never watch the machine.
            return None;
        }
        if !alwaysbot_core::notices::WATCHABLE && !first_time_unavailable(paths) {
            return None;
        }
        Some(Self::start())
    }

    fn start() -> Self {
        let (send, notices) = unbounded_channel();
        let child = Arc::new(Mutex::new(None));
        let held = Arc::clone(&child);
        std::thread::spawn(move || watch(send, held));
        Self { child, notices }
    }
}

/// Whether the chat has yet to be told that notifications cannot be
/// watched here; marks it told.
fn first_time_unavailable(paths: &Paths) -> bool {
    let told = paths.home.join(UNAVAILABLE_TOLD);
    if told.exists() {
        return false;
    }
    // Not marked (a read-only folder): telling again next time is better
    // than never.
    let _ = std::fs::write(&told, b"");
    true
}

/// The file that says the chat was told once.
const UNAVAILABLE_TOLD: &str = "notifications-unavailable-told";

/// Not on Linux: the Mac port watches here, if its system lets it.
#[cfg(not(target_os = "linux"))]
fn watch(send: UnboundedSender<Result<Notice, String>>, _held: Arc<Mutex<Option<Child>>>) {
    let _ = send.send(Err(
        "notifications are not watched: macOS does not let AlwaysBot see \
         them yet, so the setting does nothing here (Settings, Privacy tab)"
            .to_string(),
    ));
}

/// Runs `dbus-monitor` and hands out each notification it shows, until the
/// watcher is dropped. `held` keeps the process so the watcher can end it.
#[cfg(target_os = "linux")]
fn watch(send: UnboundedSender<Result<Notice, String>>, held: Arc<Mutex<Option<Child>>>) {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    use alwaysbot_core::notices::{Monitor, MONITOR_ARGS, MONITOR_PROGRAM};

    let spawned = Command::new(MONITOR_PROGRAM)
        .args(MONITOR_ARGS)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut process = match spawned {
        Ok(process) => process,
        Err(e) => {
            let why = if e.kind() == std::io::ErrorKind::NotFound {
                "notifications are not watched: dbus-monitor is missing; install it \
                 with: sudo apt install dbus-bin"
                    .to_string()
            } else {
                format!("notifications are not watched: {e}")
            };
            let _ = send.send(Err(why));
            return;
        }
    };
    let Some(stdout) = process.stdout.take() else {
        return;
    };
    if let Ok(mut slot) = held.lock() {
        *slot = Some(process);
    }
    let mut monitor = Monitor::default();
    for line in BufReader::new(stdout).lines() {
        let Ok(line) = line else { break };
        if let Some(notice) = monitor.feed(&line) {
            // A notification's arrival is not logged: most are never
            // looked at, and a line for each would bury what the bot did.
            // Reading them out and sharing them with a brain are
            // (`peek::logged`).
            if send.send(Ok(notice)).is_err() {
                break;
            }
        }
    }
}

impl Drop for NoticeWatcher {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.child.lock() {
            if let Some(mut child) = slot.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

/// The next notification, or never without a watcher.
pub async fn next(watcher: &mut Option<NoticeWatcher>) -> Result<Notice, String> {
    let Some(watcher) = watcher else {
        return std::future::pending().await;
    };
    match watcher.notices.recv().await {
        Some(found) => found,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_is_told_once() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        assert!(first_time_unavailable(&paths));
        assert!(!first_time_unavailable(&paths));
    }
}
