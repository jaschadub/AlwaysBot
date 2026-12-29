//! Runs a small helper program (`pw-dump`, `pactl`, `busctl`) and reads
//! what it prints, but gives up after a time limit.
//!
//! The watchers for calls and media look every few seconds on their own
//! thread. A helper that never finishes (`pw-dump` waits on a sound server
//! that is busy coming back after the computer slept) would stop that
//! thread for good, and with it the last thing it saw, such as a call
//! that has long ended, would hold. With a limit the look fails instead,
//! and a failed look counts as nothing seen.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long a look at the sound system may take. They take a few dozen
/// milliseconds when all is well.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) const LOOK_LIMIT: Duration = Duration::from_secs(4);

/// Runs `program` with `args` and returns what it printed when it
/// finishes in time and succeeds; `None` otherwise, after stopping it.
pub(crate) fn run(program: &str, args: &[&str], limit: Duration) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // Read on another thread, so a helper that prints more than the pipe
    // holds is not stuck waiting for us while we wait for it.
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        stdout.read_to_end(&mut out).map(|_| out)
    });
    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    // The pipe closes once the program has gone, so this ends.
    let out = reader.join().ok()?.ok()?;
    status
        .filter(|status| status.success())
        .map(|_| String::from_utf8_lossy(&out).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_program_prints_comes_back() {
        let out = run("echo", &["hello"], LOOK_LIMIT).unwrap();
        assert_eq!(out, "hello\n");
    }

    #[test]
    fn long_output_is_read_whole() {
        let out = run("seq", &["1", "200000"], LOOK_LIMIT).unwrap();
        assert_eq!(out.lines().count(), 200_000);
        assert!(out.ends_with("200000\n"));
    }

    #[test]
    fn a_program_that_hangs_is_stopped_at_the_limit() {
        let started = Instant::now();
        assert_eq!(run("sleep", &["30"], Duration::from_millis(200)), None);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn failure_and_missing_programs_give_nothing() {
        assert_eq!(run("false", &[], LOOK_LIMIT), None);
        assert_eq!(run("no-such-program-alwaysbot", &[], LOOK_LIMIT), None);
    }
}
