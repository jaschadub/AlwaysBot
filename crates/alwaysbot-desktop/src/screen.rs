//! Takes a picture of a part of the screen the user picks, for screenshot
//! questions (`alwaysbot_core::screenshot`), and reads the words in it when
//! the brain cannot see pictures. Runs only after the user said yes on the
//! ask-first card. The picture lives in a file of its own in a folder only
//! the user can open, and the file is deleted as soon as the [`Shot`] is
//! dropped: after the turn, or when it is cancelled.
//!
//! Picking the region and taking the picture (`slurp` and `grim`,
//! `gnome-screenshot` or `maim`) is Linux only, in [`take_region`]; other
//! systems hear that it is not available yet until they have their own.

use std::path::PathBuf;
use std::time::Duration;

use alwaysbot_core::activity::{self, AllowedBy};
use alwaysbot_core::paths::Paths;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use alwaysbot_core::screenshot;
use alwaysbot_core::screenshot::Geometry;
#[cfg(target_os = "linux")]
use alwaysbot_core::screenshot::{Desktop, Taker};

use crate::clipboard::run;

/// How long the user has to pick a part of the screen.
#[cfg(any(target_os = "linux", target_os = "macos"))]
const PICK: Duration = Duration::from_secs(120);
/// How long taking the picture and reading its words may take.
#[cfg(target_os = "linux")]
const TAKE: Duration = Duration::from_secs(20);
const READ: Duration = Duration::from_secs(60);

/// A picture of part of the screen, deleted when dropped.
// Made on Linux and macOS so far.
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
pub struct Shot {
    path: PathBuf,
    pub geometry: Option<Geometry>,
}

impl Drop for Shot {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Whether a picture can be taken here at all; `Err` says what to
/// install, ready to be said. Checked before the bot asks to look.
pub fn ready() -> Result<(), String> {
    #[cfg(test)]
    {
        TAKER_MISSING.with(|missing| match missing.get() {
            true => Err("I need gnome-screenshot (test)".to_string()),
            false => Ok(()),
        })
    }
    #[cfg(all(not(test), target_os = "linux"))]
    {
        screenshot::pick_taker(&Desktop::from_env(), on_path).map(|_| ())
    }
    #[cfg(all(not(test), target_os = "macos"))]
    {
        Ok(())
    }
    #[cfg(all(not(test), not(any(target_os = "linux", target_os = "macos"))))]
    {
        Err("Screenshots are not available on this system yet.".to_string())
    }
}

#[cfg(test)]
thread_local! {
    /// Tests: whether [`ready`] finds no screenshot program.
    pub static TAKER_MISSING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A folder for the picture that only this user can open: under
/// `XDG_RUNTIME_DIR` (memory, gone at logout) when there is one.
#[cfg(target_os = "linux")]
fn private_folder() -> Result<PathBuf, String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let uid = std::fs::metadata("/proc/self")
        .map(|m| std::os::unix::fs::MetadataExt::uid(&m))
        .unwrap_or(0);
    let folder = base.join(format!("alwaysbot-{uid}"));
    let made = std::fs::DirBuilder::new().mode(0o700).create(&folder);
    if let Err(e) = made {
        if e.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(format!("no place for the picture: {e}"));
        }
    }
    let meta = std::fs::symlink_metadata(&folder).map_err(|e| e.to_string())?;
    // Someone else's folder, or a link, is not used.
    if !meta.is_dir() || std::os::unix::fs::MetadataExt::uid(&meta) != uid {
        return Err("no safe place for the picture".to_string());
    }
    if meta.permissions().mode() & 0o077 != 0 {
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
    }
    Ok(folder)
}

fn on_path(program: &str) -> bool {
    alwaysbot_brain::discover::on_path(program)
}

/// Lets the user pick a part of the screen and takes a picture of it.
/// Every screenshot passes here, and each one taken is noted in the
/// activity log (its size, never what it shows), with the permission that
/// allowed it. `Err` says why there is none, ready to be said: cancelled,
/// or what to install.
pub async fn take(paths: &Paths, allowed: &AllowedBy) -> Result<Shot, String> {
    let shot = take_region().await?;
    activity::record(
        paths,
        crate::peek::logged::screen_taken(&shot.label(), allowed),
    );
    Ok(shot)
}

/// A folder for the picture that only this user can open, in the user's
/// own temporary folder (on a Mac a private one per user).
#[cfg(target_os = "macos")]
fn private_folder() -> Result<PathBuf, String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let folder = std::env::temp_dir().join("alwaysbot-shots");
    let made = std::fs::DirBuilder::new().mode(0o700).create(&folder);
    if let Err(e) = made {
        if e.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(format!("no place for the picture: {e}"));
        }
    }
    let meta = std::fs::symlink_metadata(&folder).map_err(|e| e.to_string())?;
    if !meta.is_dir() {
        return Err("no safe place for the picture".to_string());
    }
    if meta.permissions().mode() & 0o077 != 0 {
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
    }
    Ok(folder)
}

/// Lets the user drag over a part of the screen with macOS's own
/// `screencapture`. The first time, macOS asks to allow AlwaysBot under
/// Screen Recording; until then the picture shows only the desktop.
#[cfg(target_os = "macos")]
async fn take_region() -> Result<Shot, String> {
    let path = private_folder()?.join(format!("shot-{}.png", uuid::Uuid::new_v4()));
    let file = path.to_string_lossy().into_owned();
    let shot = Shot {
        path,
        geometry: None,
    };
    run(
        "/usr/sbin/screencapture",
        &["-i", "-x", "-t", "png", &file],
        256,
        PICK,
    )
    .await?;
    let size = std::fs::metadata(&shot.path).map(|m| m.len()).unwrap_or(0);
    if size == 0 {
        return Err("Okay, no screenshot.".to_string());
    }
    if size > screenshot::MAX_IMAGE_BYTES {
        return Err("That part of the screen is too big to send; pick a smaller one.".to_string());
    }
    Ok(shot)
}

/// Elsewhere there is no screenshot taker yet.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
async fn take_region() -> Result<Shot, String> {
    Err("Screenshots are not available on this system yet.".to_string())
}

/// Picks a region and takes its picture with the desktop's own programs.
#[cfg(target_os = "linux")]
async fn take_region() -> Result<Shot, String> {
    let taker = screenshot::pick_taker(&Desktop::from_env(), on_path)?;
    let path = private_folder()?.join(format!("shot-{}.png", uuid::Uuid::new_v4()));
    let file = path.to_string_lossy().into_owned();
    let mut shot = Shot {
        path,
        geometry: None,
    };
    let cancelled = || "Okay, no screenshot.".to_string();
    match taker {
        Taker::GrimSlurp => {
            let picked = run("slurp", &[], 256, PICK).await?;
            if !picked.ok {
                return Err(cancelled());
            }
            let geometry =
                Geometry::parse(&String::from_utf8_lossy(&picked.out)).ok_or_else(cancelled)?;
            let arg = geometry.arg();
            let took = run("grim", &["-g", &arg, "-t", "png", &file], 256, TAKE).await?;
            if !took.ok {
                return Err("grim could not take the picture.".to_string());
            }
            shot.geometry = Some(geometry);
        }
        Taker::Gnome => {
            run("gnome-screenshot", &["-a", "-f", &file], 256, PICK).await?;
        }
        Taker::Maim => {
            run("maim", &["-s", "-f", "png", &file], 256, PICK).await?;
        }
    }
    let size = std::fs::metadata(&shot.path).map(|m| m.len()).unwrap_or(0);
    if size == 0 {
        return Err(cancelled());
    }
    if size > screenshot::MAX_IMAGE_BYTES {
        return Err("That part of the screen is too big to send; pick a smaller one.".to_string());
    }
    Ok(shot)
}

impl Shot {
    /// The picture's bytes.
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.path).map_err(|e| format!("could not read the picture: {e}"))
    }

    /// The words in the picture, read with `tesseract`.
    pub async fn words(&self) -> Result<String, String> {
        let file = self.path.to_string_lossy().into_owned();
        let read = run("tesseract", &[&file, "stdout"], 256 * 1024, READ).await?;
        let text = String::from_utf8_lossy(&read.out).trim().to_string();
        if text.is_empty() {
            return Err("I could not make out any words in that part of the screen.".to_string());
        }
        Ok(text)
    }

    /// A short line for the card the bot holds up.
    pub fn label(&self) -> String {
        match self.geometry {
            Some(g) => format!("{} x {} pixels", g.width, g.height),
            None => "a part of your screen".to_string(),
        }
    }
}

/// Whether `tesseract` is installed, for reading words from pictures.
pub fn can_read_words() -> bool {
    on_path("tesseract")
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn the_picture_is_gone_when_the_shot_is() {
        let folder = private_folder().unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&folder).unwrap().permissions().mode() & 0o077,
            0
        );
        let path = folder.join(format!("shot-test-{}.png", uuid::Uuid::new_v4()));
        std::fs::write(&path, b"png").unwrap();
        let shot = Shot {
            path: path.clone(),
            geometry: None,
        };
        assert_eq!(shot.bytes().unwrap(), b"png");
        drop(shot);
        assert!(!path.exists());
    }
}
