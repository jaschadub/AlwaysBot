//! Starting AlwaysBot again on XWayland as a pet, from the face.
//!
//! On a Wayland desktop without layer-shell (stock GNOME) the pet can only
//! roam through XWayland, which a process has to choose before GTK starts.
//! So the face offers to restart: it remembers pet mode on XWayland, starts
//! a new copy with `--x11` and quits. The new copy waits for this one to end
//! before it takes the one-AlwaysBot lock, so it does not just show the old
//! face and leave.

use std::path::Path;
use std::time::{Duration, Instant};

/// Holds the process id the new copy waits for. Taken out of the
/// environment at once, so nothing the new copy starts inherits it.
const AFTER: &str = "ALWAYSBOT_RESTART_AFTER";

/// How long the new copy waits for the old one to save and quit. Saving
/// the conversation's summary with a local model on a CPU can take a minute
/// or more, and giving up early leaves the new copy to find the old one
/// still running and step aside, so that nothing is left once the old one
/// is done. Only a copy that is stuck runs this out.
const WAIT: Duration = Duration::from_secs(10 * 60);

/// The arguments for the new copy: the ones this copy got, with `--x11`
/// once at the end.
pub fn arguments(current: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut args: Vec<String> = current.into_iter().filter(|a| a != "--x11").collect();
    args.push("--x11".to_string());
    args
}

/// Reads the process id to wait for from the variable's value.
fn parse_pid(value: &str) -> Option<u32> {
    value.trim().parse().ok().filter(|pid| *pid > 1)
}

/// Starts the new copy of this program, waiting for this process. The
/// caller quits right after.
pub fn spawn_as_pet() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let program = alwaysbot_core::autostart::program_for(&exe);
    let mut command = std::process::Command::new(program);
    command
        .args(arguments(std::env::args().skip(1)))
        .env(AFTER, std::process::id().to_string())
        .env_remove("GDK_BACKEND")
        .stdin(std::process::Stdio::null());
    if std::env::var_os("APPIMAGE").is_some() {
        // The libraries of this AppImage's mount, which goes away with
        // this process; the new one sets its own.
        for name in crate::sheet::APPIMAGE_ONLY {
            command.env_remove(name);
        }
    }
    let child = command
        .spawn()
        .map_err(|e| format!("could not start AlwaysBot again: {e}"))?;
    // It outlives this process; nothing waits for it here.
    drop(child);
    Ok(())
}

/// In a copy started by [`spawn_as_pet`]: waits until the copy that started
/// it has ended, for at most ten minutes. Call first thing in `main`,
/// before any other thread starts.
pub fn wait_for_previous() {
    let Some(value) = std::env::var_os(AFTER) else {
        return;
    };
    std::env::remove_var(AFTER);
    let Some(pid) = value.to_str().and_then(parse_pid) else {
        return;
    };
    let start = Instant::now();
    while alive(pid) && start.elapsed() < WAIT {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether the process still runs. One that has ended but that its parent
/// has not collected yet (a zombie) has let go of the lock, so it counts as
/// ended.
fn alive(pid: u32) -> bool {
    let stat = Path::new("/proc").join(pid.to_string()).join("stat");
    match std::fs::read_to_string(stat) {
        Ok(stat) => !ended(&stat),
        Err(_) => false,
    }
}

/// Reads a `/proc/<pid>/stat` line: the state follows the command name,
/// which is in parentheses and may itself hold spaces and parentheses.
fn ended(stat: &str) -> bool {
    let state = stat
        .rfind(')')
        .and_then(|end| stat[end + 1..].split_whitespace().next());
    matches!(state, Some("Z" | "X" | "x"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn x11_is_added_once_and_other_arguments_stay() {
        assert_eq!(arguments(owned(&[])), owned(&["--x11"]));
        assert_eq!(
            arguments(owned(&["--no-voice"])),
            owned(&["--no-voice", "--x11"])
        );
        assert_eq!(
            arguments(owned(&["--x11", "--no-voice"])),
            owned(&["--no-voice", "--x11"])
        );
    }

    #[test]
    fn a_zombie_has_ended() {
        assert!(ended("4242 (alwaysbot-deskt) Z 1 4242 4242 0 -1"));
        assert!(ended("4242 (odd) name)) X 1"));
        assert!(!ended("4242 (alwaysbot-deskt) S 1 4242 4242 0 -1"));
        assert!(!ended("4242 (a (b) c) R 1"));
    }

    // Read from /proc, which only Linux has; restarting as a pet is a
    // Linux-only offer (XWayland).
    #[cfg(target_os = "linux")]
    #[test]
    fn this_process_is_alive() {
        assert!(alive(std::process::id()));
        assert!(!alive(u32::MAX - 1));
    }

    #[test]
    fn only_a_real_process_id_is_waited_for() {
        assert_eq!(parse_pid("4242"), Some(4242));
        assert_eq!(parse_pid(" 4242\n"), Some(4242));
        assert_eq!(parse_pid("1"), None);
        assert_eq!(parse_pid("0"), None);
        assert_eq!(parse_pid("-3"), None);
        assert_eq!(parse_pid("abc"), None);
    }
}
