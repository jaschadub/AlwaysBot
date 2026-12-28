//! Reads the clipboard's text, for clipboard help
//! (`alwaysbot_core::clipboard`). Only after the user said yes; only text;
//! only up to `MAX_BYTES`. On Linux through `wl-paste` (wl-clipboard) on
//! Wayland, else `xclip`; other systems get a "not available" answer from
//! `read_text` until they have their own. Programs get fixed arguments,
//! never anything the user or a model wrote.

use std::time::Duration;

use alwaysbot_core::activity::{self, AllowedBy};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use alwaysbot_core::clipboard;
use alwaysbot_core::clipboard::Copied;
#[cfg(target_os = "linux")]
use alwaysbot_core::clipboard::Holds;
use alwaysbot_core::paths::Paths;
use tokio::io::AsyncReadExt;

/// How long the clipboard program may take. A clipboard whose owner hangs
/// would otherwise hold the reply up for ever.
#[cfg(any(test, target_os = "linux", target_os = "macos"))]
const WAIT: Duration = Duration::from_secs(4);

/// What a program printed, cut to `max` bytes, and whether it ended well.
pub(crate) struct Ran {
    // Read where the clipboard and screenshots are (Linux).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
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

#[cfg(target_os = "linux")]
fn on_path(program: &str) -> bool {
    alwaysbot_brain::discover::on_path(program)
}

/// The clipboard's text. Every read of the clipboard passes here, and
/// each read is noted in the activity log (how many characters, never
/// which), with the permission that allowed it.
pub async fn read(paths: &Paths, allowed: &AllowedBy) -> Result<Copied, String> {
    let copied = read_text().await?;
    activity::record(
        paths,
        crate::peek::logged::clipboard_read(copied.chars(), allowed),
    );
    Ok(copied)
}

/// Reads the pasteboard's text with `pbpaste`, which comes with macOS.
#[cfg(target_os = "macos")]
async fn read_text() -> Result<Copied, String> {
    let text = run("/usr/bin/pbpaste", &[], clipboard::MAX_BYTES, WAIT).await?;
    // A cut may land inside a character; that one is dropped.
    let words = String::from_utf8_lossy(&text.out);
    let words = words.trim_end_matches('\u{FFFD}');
    if words.trim().is_empty() {
        return Err("Your clipboard holds no text.".to_string());
    }
    Copied::new(words).map_err(|e| {
        let mut why = e.to_string();
        if let Some(first) = why.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        format!("{why}.")
    })
}

/// Elsewhere there is no clipboard reader yet.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
async fn read_text() -> Result<Copied, String> {
    Err("Reading the clipboard is not available on this system yet.".to_string())
}

/// The package to install before the clipboard can be read, when the
/// program that reads it is missing; for Settings.
#[tauri::command]
pub fn clipboard_missing() -> Option<&'static str> {
    #[cfg(target_os = "linux")]
    {
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty());
        if wayland && !on_path("wl-paste") && !on_path("xclip") {
            return Some("wl-clipboard");
        }
        if !wayland && !on_path("xclip") {
            return Some("xclip");
        }
    }
    None
}

/// Puts what is on the clipboard on the canvas's card of copies: its text,
/// or `None` when it holds none, a secret or too much. It is not noted in the
/// activity log each time; putting the card up is.
pub async fn look() -> Result<Option<String>, String> {
    #[cfg(target_os = "linux")]
    {
        let (program, list, take) = reader()?;
        let types = run(program, list, 16 * 1024, WAIT).await?;
        let types = String::from_utf8_lossy(&types.out).into_owned();
        if clipboard::marked_secret(&types) || clipboard::holds(&types) != Holds::Text {
            return Ok(None);
        }
        let text = run(program, take, clipboard::MAX_BYTES, WAIT).await?;
        let whole = text.ok && text.out.len() < clipboard::MAX_BYTES;
        Ok(String::from_utf8(text.out).ok().filter(|_| whole))
    }
    // `pbpaste` cannot tell what a password manager marked as a secret,
    // and Windows has no reader here yet.
    #[cfg(not(target_os = "linux"))]
    Err("Copies can be listed on Linux only for now.".to_string())
}

/// The program that reads the clipboard here, and what to pass it to list
/// the types and to get the text.
#[cfg(target_os = "linux")]
fn reader() -> Result<
    (
        &'static str,
        &'static [&'static str],
        &'static [&'static str],
    ),
    String,
> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty());
    if wayland && on_path("wl-paste") {
        Ok((
            "wl-paste",
            &["--list-types"],
            &["--no-newline", "--type", "text"],
        ))
    } else if on_path("xclip") {
        Ok((
            "xclip",
            &["-o", "-selection", "clipboard", "-t", "TARGETS"],
            &["-o", "-selection", "clipboard"],
        ))
    } else if wayland {
        Err(
            "I need wl-clipboard to read your clipboard. Install it with: sudo apt install \
             wl-clipboard"
                .to_string(),
        )
    } else {
        Err(
            "I need xclip to read your clipboard. Install it with: sudo apt install xclip"
                .to_string(),
        )
    }
}

/// Reads the clipboard with `wl-paste` on Wayland, else `xclip`.
#[cfg(target_os = "linux")]
async fn read_text() -> Result<Copied, String> {
    let (program, list, take) = reader()?;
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

/// The most text the Info Sheet hands to the clipboard at once.
const MAX_COPY: usize = 1024 * 1024;

/// Puts text on the clipboard, for the Info Sheet's Copy buttons where the
/// web view's own clipboard is kept from the page. The text goes to the
/// clipboard program on its input, never as an argument; on Windows to the
/// system itself.
#[tauri::command]
pub async fn copy_text(window: tauri::WebviewWindow, text: String) -> Result<(), String> {
    if text.len() > MAX_COPY {
        return Err("That is too much text to copy at once.".to_string());
    }
    copy(&window, &text).await
}

#[cfg(not(windows))]
async fn copy(_window: &tauri::WebviewWindow, text: &str) -> Result<(), String> {
    alwaysbot_brain::copy::to_clipboard(text).await
}

/// Another program may hold the clipboard for a moment, so it is tried a
/// few times.
#[cfg(windows)]
async fn copy(window: &tauri::WebviewWindow, text: &str) -> Result<(), String> {
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    for _ in 0..10 {
        if alwaysbot_layer::windows::copy_text(owner, text) {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Err("Another program is using the clipboard. Try again in a moment.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_program::program;

    #[tokio::test]
    async fn output_is_capped_and_slow_programs_are_given_up() {
        let ran = run(program(), &["print", "hello world"], 5, WAIT)
            .await
            .unwrap();
        assert_eq!(ran.out, b"hello");
        assert!(ran.ok);
        let ran = run(program(), &["print", "hi"], 64, WAIT).await.unwrap();
        assert_eq!(ran.out, b"hi");
        let slow = run(program(), &["sleep"], 64, Duration::from_millis(200)).await;
        assert!(slow.err().unwrap().contains("too long"));
        let missing = run("no-such-program-here", &[], 64, WAIT).await;
        assert!(missing.err().unwrap().contains("not installed"));
    }
}
