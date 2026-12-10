//! Quiet exit when the reader of our output goes away.
//!
//! `alwaysbot doctor | head -3` closes the pipe after three lines. Rust
//! ignores SIGPIPE, so the next `println!` fails with a broken pipe and
//! panics. Nothing more can be shown once the reader is gone, so the
//! process ends quietly instead, as other command-line tools do. The
//! same goes for a write that returns the broken pipe as an error.

use std::io;

/// Makes a broken pipe on standard output or standard error end the
/// process quietly instead of panicking. Any other panic is reported as
/// before.
pub fn exit_quietly_on_broken_pipe() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload();
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or("");
        if is_broken_pipe_panic(message) {
            std::process::exit(0);
        }
        previous(info);
    }));
}

/// Whether an error ended a command because the reader of its output
/// went away, as a `flush()?` on a closed pipe does.
pub fn is_broken_pipe(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<io::Error>()
            .is_some_and(|e| e.kind() == io::ErrorKind::BrokenPipe)
    })
}

/// Whether a panic message is the one `println!` or `eprintln!` give when
/// the other end of the pipe has been closed.
fn is_broken_pipe_panic(message: &str) -> bool {
    let printing = message.starts_with("failed printing to stdout")
        || message.starts_with("failed printing to stderr");
    printing && broken_pipe_errors().iter().any(|e| message.ends_with(e))
}

/// How the system words a closed pipe, as `io::Error` shows it.
fn broken_pipe_errors() -> Vec<String> {
    // EPIPE on Linux and macOS; ERROR_BROKEN_PIPE and ERROR_NO_DATA on
    // Windows.
    let codes: &[i32] = if cfg!(windows) { &[109, 232] } else { &[32] };
    codes
        .iter()
        .map(|&code| io::Error::from_raw_os_error(code).to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_pipe_is_recognized() {
        for error in broken_pipe_errors() {
            assert!(is_broken_pipe_panic(&format!(
                "failed printing to stdout: {error}"
            )));
            assert!(is_broken_pipe_panic(&format!(
                "failed printing to stderr: {error}"
            )));
        }
    }

    #[test]
    fn other_panics_are_not_swallowed() {
        let disk_full = io::Error::from_raw_os_error(28).to_string();
        assert!(!is_broken_pipe_panic(&format!(
            "failed printing to stdout: {disk_full}"
        )));
        let error = &broken_pipe_errors()[0];
        assert!(!is_broken_pipe_panic(&format!("writing a file: {error}")));
        assert!(!is_broken_pipe_panic("index out of bounds"));
    }

    #[test]
    fn a_closed_pipe_error_is_recognized() {
        let closed = anyhow::Error::from(io::Error::from(io::ErrorKind::BrokenPipe));
        assert!(is_broken_pipe(&closed));
        assert!(is_broken_pipe(&closed.context("showing the list")));
        let missing = anyhow::Error::from(io::Error::from(io::ErrorKind::NotFound));
        assert!(!is_broken_pipe(&missing));
        assert!(!is_broken_pipe(&anyhow::anyhow!("no brain answered")));
    }
}
