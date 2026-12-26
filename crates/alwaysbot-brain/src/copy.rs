//! Puts text on the clipboard, for `/copy` and the Info Sheet's Copy
//! buttons. The text goes to the system's clipboard program on its input,
//! never as an argument.

use std::time::Duration;

#[cfg(target_os = "linux")]
use crate::discover::on_path;

/// How long the clipboard program may take.
const WAIT: Duration = Duration::from_secs(4);

/// Puts `text` on the clipboard, or says why it could not.
pub async fn to_clipboard(text: &str) -> Result<(), String> {
    let (program, args) = copy_program()?;
    write_to(program, args, text.as_bytes(), WAIT).await
}

/// `wl-copy` on Wayland, else `xclip`.
#[cfg(target_os = "linux")]
fn copy_program() -> Result<(&'static str, &'static [&'static str]), String> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty());
    if wayland && on_path("wl-copy") {
        Ok(("wl-copy", &["--type", "text/plain;charset=utf-8"]))
    } else if on_path("xclip") {
        Ok(("xclip", &["-selection", "clipboard", "-in"]))
    } else if wayland {
        Err(
            "Copying needs wl-clipboard here. Install it with: sudo apt install wl-clipboard"
                .to_string(),
        )
    } else {
        Err("Copying needs xclip here. Install it with: sudo apt install xclip".to_string())
    }
}

#[cfg(target_os = "macos")]
fn copy_program() -> Result<(&'static str, &'static [&'static str]), String> {
    Ok(("/usr/bin/pbcopy", &[]))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn copy_program() -> Result<(&'static str, &'static [&'static str]), String> {
    Err("Copying is not available on this system yet.".to_string())
}

/// Runs `program` with `args`, hands it `input` and waits for it to end
/// (clipboard programs leave a helper behind that keeps the text and exit
/// themselves), giving up after `wait`.
async fn write_to(
    program: &str,
    args: &[&str],
    input: &[u8],
    wait: Duration,
) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    let mut child = tokio::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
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
    let mut stdin = child.stdin.take().ok_or("no input")?;
    let ran = async {
        stdin.write_all(input).await.map_err(|e| e.to_string())?;
        stdin.shutdown().await.map_err(|e| e.to_string())?;
        drop(stdin);
        child.wait().await.map_err(|e| e.to_string())
    };
    let status = tokio::time::timeout(wait, ran)
        .await
        .map_err(|_| format!("{program} took too long"))??;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} could not copy"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_program::program;

    #[tokio::test]
    async fn text_goes_to_the_program_on_its_input() {
        let folder = tempfile::tempdir().unwrap();
        let out = folder.path().join("out");
        write_to(
            program(),
            &["copy", out.to_str().unwrap()],
            "fn main() {}\n  $HOME `x`".as_bytes(),
            WAIT,
        )
        .await
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(&out).unwrap(),
            "fn main() {}\n  $HOME `x`"
        );
        assert!(write_to(program(), &["fail"], b"x", WAIT).await.is_err());
        let missing = write_to("no-such-program-here", &[], b"x", WAIT).await;
        assert!(missing.err().unwrap().contains("not installed"));
    }
}
