//! "Ask about selected text": the text selected in any window (the primary
//! selection) is read with a small clipboard program and handed to the bot
//! like text dropped on it, so it catches it and offers what it can do.
//!
//! The program gets fixed arguments, never text, and no shell. Only the
//! selection is read; the clipboard proper is left alone. What comes back
//! is cut at [`MAX_BYTES`] and the program is stopped after [`TIMEOUT`].

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// The most of a selection that is read. `Handed` keeps fewer characters
/// still; this only bounds what is taken from the program.
pub const MAX_BYTES: usize = 256 * 1024;
/// How long the program may take.
pub const TIMEOUT: Duration = Duration::from_secs(2);

/// A program that prints the primary selection, with its arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reader {
    pub program: &'static str,
    pub args: &'static [&'static str],
}

const WL_PASTE: Reader = Reader {
    program: "wl-paste",
    args: &["--primary", "--no-newline"],
};
const XCLIP: Reader = Reader {
    program: "xclip",
    args: &["-o", "-selection", "primary"],
};
const XSEL: Reader = Reader {
    program: "xsel",
    args: &["--primary", "--output"],
};

/// The programs to try, in order: `wl-paste` on Wayland, `xclip` or
/// `xsel` on X11 (and for X11 programs on Wayland).
pub fn readers(wayland: bool) -> Vec<Reader> {
    // Only Linux desktops have a primary selection these programs read; a
    // Mac counterpart (the selection through the accessibility API) is not
    // built yet.
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    if wayland {
        vec![WL_PASTE, XCLIP, XSEL]
    } else {
        vec![XCLIP, XSEL]
    }
}

/// Why no selection could be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failed {
    /// None of the programs is installed.
    NoProgram,
    /// Nothing is selected.
    Empty,
    /// The selection is not text.
    NotText,
    /// The program did not answer in time.
    TimedOut,
    Other(String),
}

impl Failed {
    /// What the user is told, with what to do.
    pub fn explain(&self, wayland: bool) -> String {
        match self {
            Failed::NoProgram if !cfg!(target_os = "linux") => {
                "Asking about selected text works on Linux only for now.".to_string()
            }
            Failed::NoProgram if wayland => "To read selected text I need wl-paste: install \
                 it with `sudo apt install wl-clipboard`."
                .to_string(),
            Failed::NoProgram => "To read selected text I need xclip: install it with \
                 `sudo apt install xclip`."
                .to_string(),
            Failed::Empty => "Nothing is selected. Select some text first, then press the \
                 key again."
                .to_string(),
            Failed::NotText => "What is selected is not text, so I cannot read it.".to_string(),
            Failed::TimedOut => "Reading the selected text took too long; try again.".to_string(),
            Failed::Other(why) => format!("I could not read the selected text: {why}"),
        }
    }
}

/// The text in what a program printed: at most `limit` bytes were read,
/// and `cut` says there was more. A cut in the middle of a character drops
/// that character; anything else that is not UTF-8 is not text.
pub fn text_of(mut bytes: Vec<u8>, cut: bool) -> Result<String, Failed> {
    if cut {
        if let Err(e) = std::str::from_utf8(&bytes) {
            if e.error_len().is_none() {
                bytes.truncate(e.valid_up_to());
            }
        }
    }
    let text = String::from_utf8(bytes).map_err(|_| Failed::NotText)?;
    if text.contains('\0') {
        return Err(Failed::NotText);
    }
    if text.trim().is_empty() {
        return Err(Failed::Empty);
    }
    Ok(text)
}

/// Runs `program` with `args` and returns at most `limit` bytes of what it
/// prints, and whether there was more. Stops it after `timeout`.
fn run(
    program: &str,
    args: &[&str],
    limit: usize,
    timeout: Duration,
) -> Result<(Vec<u8>, bool, bool), Failed> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Failed::NoProgram
            } else {
                Failed::Other(e.to_string())
            }
        })?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(Failed::Other("no output".to_string()));
    };
    let (sent, got) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = stdout
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes);
        let _ = sent.send(read);
    });
    let read = got.recv_timeout(timeout);
    // Over the limit or too slow: it has said enough.
    let _ = child.kill();
    let status = child.wait().ok();
    match read {
        Ok(Ok(mut bytes)) => {
            let cut = bytes.len() > limit;
            bytes.truncate(limit);
            // Killed after printing everything still counts as success.
            let ok = cut || status.is_some_and(|s| s.success());
            Ok((bytes, cut, ok))
        }
        Ok(Err(e)) => Err(Failed::Other(e.to_string())),
        Err(_) => Err(Failed::TimedOut),
    }
}

/// Reads the primary selection with the first of `readers` that is
/// installed. A program that fails with nothing printed counts as nothing
/// selected (`wl-paste` and `xclip` do that when there is no selection).
pub fn read_with(readers: &[Reader], limit: usize, timeout: Duration) -> Result<String, Failed> {
    let mut failed = Failed::NoProgram;
    for reader in readers {
        match run(reader.program, reader.args, limit, timeout) {
            Ok((bytes, cut, ok)) => {
                if !ok && bytes.is_empty() {
                    return Err(Failed::Empty);
                }
                return text_of(bytes, cut);
            }
            Err(Failed::NoProgram) => continue,
            Err(other) => failed = other,
        }
        break;
    }
    Err(failed)
}

/// Reads the primary selection of this desktop.
pub fn read(wayland: bool) -> Result<String, Failed> {
    read_with(&readers(wayland), MAX_BYTES, TIMEOUT)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SH: &str = "sh";

    fn reader(args: &'static [&'static str]) -> Reader {
        Reader { program: SH, args }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn wayland_reads_with_wl_paste_and_x11_with_xclip() {
        assert_eq!(readers(true)[0].program, "wl-paste");
        assert_eq!(readers(true)[0].args, ["--primary", "--no-newline"]);
        assert_eq!(readers(false)[0].program, "xclip");
        assert_eq!(readers(false)[0].args, ["-o", "-selection", "primary"]);
        assert!(!readers(false).iter().any(|r| r.program == "wl-paste"));
    }

    #[test]
    fn text_is_cut_on_a_character_and_other_bytes_are_refused() {
        assert_eq!(text_of(b"hello".to_vec(), false), Ok("hello".to_string()));
        // "é" is two bytes; cut after the first one.
        assert_eq!(text_of(b"caf\xc3".to_vec(), true), Ok("caf".to_string()));
        assert_eq!(text_of(b"caf\xc3".to_vec(), false), Err(Failed::NotText));
        assert_eq!(text_of(b"\xff\xfe".to_vec(), true), Err(Failed::NotText));
        assert_eq!(text_of(b"a\0b".to_vec(), false), Err(Failed::NotText));
        assert_eq!(text_of(b"  \n".to_vec(), false), Err(Failed::Empty));
    }

    #[test]
    fn a_long_selection_is_cut_at_the_limit() {
        let found = read_with(
            &[reader(&["-c", "yes selected | head -c 100000"])],
            1000,
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(found.len(), 1000);
        assert!(found.starts_with("selected\n"));
    }

    #[test]
    fn a_program_that_hangs_is_stopped() {
        let started = std::time::Instant::now();
        let found = read_with(
            &[reader(&["-c", "sleep 30"])],
            1000,
            Duration::from_millis(200),
        );
        assert_eq!(found, Err(Failed::TimedOut));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_missing_program_tries_the_next_and_none_says_what_to_install() {
        let missing = Reader {
            program: "alwaysbot-no-such-program",
            args: &[],
        };
        let found = read_with(
            &[missing, reader(&["-c", "printf 'the gate code'"])],
            1000,
            Duration::from_secs(5),
        );
        assert_eq!(found, Ok("the gate code".to_string()));
        let none = read_with(&[missing], 1000, Duration::from_secs(5));
        assert_eq!(none, Err(Failed::NoProgram));
        assert!(Failed::NoProgram
            .explain(true)
            .contains("sudo apt install wl-clipboard"));
    }

    #[test]
    fn a_failing_program_with_nothing_printed_means_nothing_selected() {
        let found = read_with(&[reader(&["-c", "exit 1"])], 1000, Duration::from_secs(5));
        assert_eq!(found, Err(Failed::Empty));
    }
}
