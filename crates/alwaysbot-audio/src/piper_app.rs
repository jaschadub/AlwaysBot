//! The Piper program, set up by AlwaysBot itself, so a natural voice does
//! not need a terminal.
//!
//! What is downloaded is Piper's own last stand-alone release: a folder
//! with the program and what it needs, which runs without Python. It goes
//! to `programs/piper` in AlwaysBot's folder and is used only when no
//! `piper` is installed on the computer. Mac releases of it do not run as
//! they come, so there Piper stays something to install in a terminal
//! (and the Mac's own voice speaks until then).
//!
//! That release is older than some voices: newer ones name vowel pairs
//! ("aɪ") that it refuses to load. For those it gets a copy of the voice's
//! settings without the pairs, which it does not need: it asks for the two
//! sounds one after the other.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use alwaysbot_core::paths::Paths;
use alwaysbot_core::Config;

use crate::fetch::Remote;
use crate::AudioError;

/// The name in `voice.piper` when the user did not change it.
const USUAL_NAME: &str = "piper";

/// The release for this computer, or `None` where there is none that runs.
pub fn release() -> Option<Remote> {
    release_for(std::env::consts::OS, std::env::consts::ARCH)
}

fn release_for(os: &str, arch: &str) -> Option<Remote> {
    Some(match (os, arch) {
        ("linux", "x86_64") => Remote {
            url: "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_linux_x86_64.tar.gz",
            sha256: "a50cb45f355b7af1f6d758c1b360717877ba0a398cc8cbe6d2a7a3a26e225992",
            bytes: 26_460_462,
        },
        ("linux", "aarch64") => Remote {
            url: "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_linux_aarch64.tar.gz",
            sha256: "fea0fd2d87c54dbc7078d0f878289f404bd4d6eea6e7444a77835d1537ab88eb",
            bytes: 26_004_717,
        },
        ("windows", "x86_64") => Remote {
            url: "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_windows_amd64.zip",
            sha256: "f3c58906402b24f3a96d92145f58acba6d86c9b5db896d207f78dc80811efcea",
            bytes: 22_477_236,
        },
        _ => return None,
    })
}

/// The folder it lives in.
fn folder(paths: &Paths) -> PathBuf {
    paths.home.join("programs").join("piper")
}

/// Where the downloaded archive goes until it is unpacked.
pub fn archive(paths: &Paths) -> PathBuf {
    paths.home.join("programs").join("piper-download")
}

fn own_program(paths: &Paths) -> PathBuf {
    folder(paths).join(format!("piper{}", std::env::consts::EXE_SUFFIX))
}

/// The Piper to run: the one `voice.piper` names when it is installed,
/// else the one AlwaysBot set up, unless the user named another. The name
/// itself when there is neither.
pub fn program(paths: &Paths, config: &Config) -> String {
    let named = &config.voice.piper;
    if named == USUAL_NAME && !crate::program_found(named) {
        let own = own_program(paths);
        if own.is_file() {
            return own.to_string_lossy().into_owned();
        }
    }
    named.clone()
}

/// Whether there is a Piper to run.
pub fn installed(paths: &Paths, config: &Config) -> bool {
    crate::program_found(&program(paths, config))
}

/// Whether AlwaysBot can set Piper up here: it is missing, there is a
/// release for this computer, and the user did not name a program of
/// their own.
pub fn can_set_up(paths: &Paths, config: &Config) -> bool {
    config.voice.piper == USUAL_NAME && release().is_some() && !installed(paths, config)
}

/// Whether the Piper that speaks is, or is about to be, the one AlwaysBot
/// sets up.
pub fn uses_own(paths: &Paths, config: &Config) -> bool {
    can_set_up(paths, config) || is_own(paths, &program(paths, config))
}

fn is_own(paths: &Paths, program: &str) -> bool {
    Path::new(program) == own_program(paths)
}

/// Unpacks the downloaded (and checked) archive, sees that the program
/// starts, and puts it in its place. The archive is removed either way.
pub fn unpack(paths: &Paths) -> Result<(), AudioError> {
    let archive = archive(paths);
    let new = paths.home.join("programs").join("piper-new");
    let result = unpack_into(&archive, &new).and_then(|()| {
        let there = folder(paths);
        if there.exists() {
            std::fs::remove_dir_all(&there)?;
        }
        // The archive holds one folder, `piper`.
        std::fs::rename(new.join("piper"), &there)?;
        Ok(())
    });
    let _ = std::fs::remove_file(&archive);
    let _ = std::fs::remove_dir_all(&new);
    result
}

fn unpack_into(archive: &Path, new: &Path) -> Result<(), AudioError> {
    let failed = |why: String| {
        AudioError::Missing(format!(
            "Piper was downloaded but could not be set up: {why}. You can install it yourself \
             with `{}`",
            crate::piper_install()
        ))
    };
    if new.exists() {
        std::fs::remove_dir_all(new)?;
    }
    alwaysbot_core::private::create_folder(new)?;
    let mut tar = Command::new(tar_program());
    tar.arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(new)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    crate::system::no_window(&mut tar);
    match tar.status() {
        Ok(status) if status.success() => {}
        Ok(status) => return Err(failed(format!("unpacking it ended with {status}"))),
        Err(e) => {
            return Err(failed(format!(
                "`tar`, which unpacks it, did not run ({e})"
            )))
        }
    }
    let program = new
        .join("piper")
        .join(format!("piper{}", std::env::consts::EXE_SUFFIX));
    let mut version = Command::new(&program);
    version
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    crate::system::no_window(&mut version);
    match version.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(failed(format!(
            "it does not run on this computer ({status})"
        ))),
        Err(e) => Err(failed(format!("it does not run on this computer ({e})"))),
    }
}

/// Windows brings a `tar` that also reads zip files; one from elsewhere on
/// the PATH may not.
fn tar_program() -> PathBuf {
    if cfg!(windows) {
        if let Some(root) = std::env::var_os("SystemRoot") {
            return PathBuf::from(root).join("System32").join("tar.exe");
        }
    }
    PathBuf::from("tar")
}

/// The settings `program` needs for `voice` when the ones next to it will
/// not do: see the top of this file. `None` when they will.
pub fn settings_for(paths: &Paths, program: &str, voice: &Path) -> Option<PathBuf> {
    if !is_own(paths, program) {
        return None;
    }
    let beside = PathBuf::from(format!("{}.json", voice.display()));
    let plain = without_pairs(&std::fs::read_to_string(beside).ok()?)?;
    let name = format!("{}.json", voice.file_stem()?.to_string_lossy());
    let at = folder(paths).join("voice-settings");
    std::fs::create_dir_all(&at).ok()?;
    let at = at.join(name);
    std::fs::write(&at, plain).ok()?;
    Some(at)
}

/// The voice's settings without sounds of more than one character, or
/// `None` when there are none to leave out.
fn without_pairs(settings: &str) -> Option<String> {
    let mut settings: serde_json::Value = serde_json::from_str(settings).ok()?;
    let ids = settings.get_mut("phoneme_id_map")?.as_object_mut()?;
    let before = ids.len();
    ids.retain(|sound, _| sound.chars().count() == 1);
    (ids.len() < before).then(|| settings.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        (dir, paths)
    }

    #[test]
    fn there_is_a_release_for_the_usual_computers_but_not_for_a_mac() {
        for (os, arch) in [
            ("linux", "x86_64"),
            ("linux", "aarch64"),
            ("windows", "x86_64"),
        ] {
            let release = release_for(os, arch).unwrap();
            assert_eq!(release.sha256.len(), 64);
            assert!(release.url.contains("2023.11.14-2"));
        }
        assert_eq!(release_for("macos", "aarch64"), None);
        assert_eq!(release_for("linux", "riscv64"), None);
    }

    #[test]
    fn a_program_the_user_named_is_never_replaced() {
        let (_dir, paths) = home();
        std::fs::create_dir_all(folder(&paths)).unwrap();
        std::fs::write(own_program(&paths), b"").unwrap();
        let mut config = Config::default();
        config.voice.piper = "/opt/my-piper".to_string();
        assert_eq!(program(&paths, &config), "/opt/my-piper");
        assert!(!installed(&paths, &config));
        assert!(!can_set_up(&paths, &config));
        assert!(!uses_own(&paths, &config));
    }

    #[test]
    fn vowel_pairs_are_left_out_of_newer_voices() {
        let newer = r#"{"audio":{"sample_rate":22050},"phoneme_id_map":{"a":[14],"aɪ":[161]}}"#;
        let plain = without_pairs(newer).unwrap();
        assert!(plain.contains("22050") && plain.contains("\"a\"") && !plain.contains("aɪ"));
        assert_eq!(without_pairs(&plain), None);
        assert_eq!(without_pairs("not json"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_release_is_unpacked_tried_and_put_in_place() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, paths) = home();
        let pack = |script: &str| {
            let made = dir.path().join("made/piper");
            std::fs::create_dir_all(&made).unwrap();
            let program = made.join("piper");
            std::fs::write(&program, script).unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::create_dir_all(paths.home.join("programs")).unwrap();
            assert!(Command::new("tar")
                .arg("-czf")
                .arg(archive(&paths))
                .arg("-C")
                .arg(dir.path().join("made"))
                .arg("piper")
                .status()
                .unwrap()
                .success());
        };
        pack("#!/bin/sh\nexit 0\n");
        unpack(&paths).unwrap();
        assert!(own_program(&paths).is_file());
        assert!(!archive(&paths).exists());

        // One that does not start leaves the working one alone.
        pack("#!/bin/sh\nexit 3\n");
        let error = unpack(&paths).unwrap_err().to_string();
        assert!(error.contains("does not run on this computer"), "{error}");
        assert!(error.contains("pipx install piper-tts"), "{error}");
        assert!(own_program(&paths).is_file());
        assert!(!archive(&paths).exists());
    }
}
