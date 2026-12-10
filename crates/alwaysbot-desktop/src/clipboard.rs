//! Reads the clipboard's text, for clipboard help
//! (`alwaysbot_core::clipboard`). Only after the user said yes; only text;
//! only up to `MAX_BYTES`. On Wayland through `wl-paste` (wl-clipboard),
//! else `xclip`. Programs get fixed arguments, never anything the user or a
//! model wrote.

use std::time::Duration;

use alwaysbot_core::clipboard::{self, Copied, Holds};
use tokio::io::AsyncReadExt;

/// How long the clipboard program may take. A clipboard whose owner hangs
/// would otherwise hold the reply up for ever.
const WAIT: Duration = Duration::from_secs(4);

/// What a program printed, cut to `max` bytes, and whether it ended well.
pub(crate) struct Ran {
    pub ok: bool,
    pub out: Vec<u8>,
}

/// Runs `program` with `args`, keeps at most `max` bytes of what it prints
/// and gives up after `wait` (the program is killed). `Err` with the
/// program's name when it is not installed.
pub(crate) async fn run(
    program: &str,
    args: &[&str],
    max: usize,
    wait: Duration,
) -> Result<Ran, String> {
    let mut child = tokio::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                format!("{program} is not installed")
            } else {
                format!("{program} could not start: {e}")
            }
        })?;
    let mut stdout = child.stdout.take().ok_or("no output")?;
    let ran = async {
        let mut out = Vec::new();
        (&mut stdout)
            .take(max as u64)
            .read_to_end(&mut out)
            .await
            .map_err(|e| e.to_string())?;
        drop(stdout);
        // A program with more to say than wanted is not waited for.
        if out.len() >= max {
            let _ = child.start_kill();
        }
        let status = child.wait().await.map_err(|e| e.to_string())?;
        Ok::<Ran, String>(Ran {
            ok: status.success() || out.len() >= max,
            out,
        })
    };
    tokio::time::timeout(wait, ran)
        .await
        .map_err(|_| format!("{program} took too long"))?
}

fn on_path(program: &str) -> bool {
    alwaysbot_brain::discover::on_path(program)
}

/// The clipboard's text. Every read of the clipboard passes here.
pub async fn read() -> Result<Copied, String> {
    // activity: clipboard read
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty());
    let (program, list, take): (&str, &[&str], &[&str]) = if wayland && on_path("wl-paste") {
        (
            "wl-paste",
            &["--list-types"],
            &["--no-newline", "--type", "text"],
        )
    } else if on_path("xclip") {
        (
            "xclip",
            &["-o", "-selection", "clipboard", "-t", "TARGETS"],
            &["-o", "-selection", "clipboard"],
        )
    } else if wayland {
        return Err(
            "I need wl-clipboard to read your clipboard. Install it with: sudo apt install \
             wl-clipboard"
                .to_string(),
        );
    } else {
        return Err(
            "I need xclip to read your clipboard. Install it with: sudo apt install xclip"
                .to_string(),
        );
    };
    let types = run(program, list, 16 * 1024, WAIT).await?;
    match clipboard::holds(&String::from_utf8_lossy(&types.out)) {
        Holds::Picture => return Err(clipboard::PICTURE.to_string()),
        Holds::Nothing if types.ok => return Err("Your clipboard is empty.".to_string()),
        // Some clipboards list nothing yet still hand out text.
        Holds::Nothing | Holds::Text => {}
    }
    let text = run(program, take, clipboard::MAX_BYTES, WAIT).await?;
    if !text.ok && text.out.is_empty() {
        return Err("Your clipboard is empty.".to_string());
    }
    // A cut may land inside a character; that one is dropped.
    let words = String::from_utf8_lossy(&text.out);
    let words = words.trim_end_matches('\u{FFFD}');
    Copied::new(words).map_err(|e| {
        let mut why = e.to_string();
        if let Some(first) = why.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        format!("{why}.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn output_is_capped_and_slow_programs_are_given_up() {
        let ran = run("printf", &["hello world"], 5, WAIT).await.unwrap();
        assert_eq!(ran.out, b"hello");
        assert!(ran.ok);
        let ran = run("printf", &["hi"], 64, WAIT).await.unwrap();
        assert_eq!(ran.out, b"hi");
        let slow = run("sleep", &["5"], 64, Duration::from_millis(200)).await;
        assert!(slow.err().unwrap().contains("too long"));
        let missing = run("no-such-program-here", &[], 64, WAIT).await;
        assert!(missing.err().unwrap().contains("not installed"));
    }
}
