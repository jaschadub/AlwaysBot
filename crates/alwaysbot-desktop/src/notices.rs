//! Watches desktop notifications for notification awareness
//! (`alwaysbot_core::notices`): `dbus-monitor` on the session bus, matching
//! only `Notify` calls, run as a child process on its own thread while the
//! engine runs (as the call and media watchers do). It works with any
//! notification server (mako, dunst, swaync, GNOME's). Off unless
//! `notifications.enabled`; nothing it sees is written anywhere.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use alwaysbot_core::notices::{Monitor, Notice, MONITOR_ARGS, MONITOR_PROGRAM};
use alwaysbot_core::Config;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

/// The watcher; dropping it ends `dbus-monitor`.
pub struct NoticeWatcher {
    child: Arc<Mutex<Option<Child>>>,
    pub notices: UnboundedReceiver<Result<Notice, String>>,
}

impl NoticeWatcher {
    /// A watcher when notifications are to be watched.
    pub fn wanted(config: &Config) -> Option<Self> {
        if cfg!(test) || !config.notifications.enabled {
            // Tests send notifications themselves; never watch the machine.
            return None;
        }
        Some(Self::start())
    }

    fn start() -> Self {
        let (send, notices) = unbounded_channel();
        let child = Arc::new(Mutex::new(None));
        let held = Arc::clone(&child);
        std::thread::spawn(move || {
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
                    // activity: notification seen (kept in memory only)
                    if send.send(Ok(notice)).is_err() {
                        break;
                    }
                }
            }
        });
        Self { child, notices }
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
