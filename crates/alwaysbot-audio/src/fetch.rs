//! Downloads the files voice needs, so nobody has to open a terminal for
//! them: the Whisper model that lets the bot hear, and a Piper voice that
//! lets it speak.
//!
//! Every file comes from a fixed address with a fixed size and SHA-256, so
//! nothing but the expected bytes ends up where the bot loads models from.
//! A download goes to a `.part` file next to its place and is moved there
//! only once it is complete and checked.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use alwaysbot_core::paths::Paths;
use alwaysbot_core::Config;
use sha2::{Digest, Sha256};

use crate::{piper_app, AudioError};

/// One file to download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Remote {
    pub url: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
}

/// Whisper's small English model: the one the docs and the defaults name.
pub const WHISPER_BASE_EN: Remote = Remote {
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin",
    sha256: "a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002",
    bytes: 147_964_211,
};

/// Piper's Amy voice (US English, medium quality), as in the docs.
pub const PIPER_AMY: Remote = Remote {
    url: "https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US/amy/medium/en_US-amy-medium.onnx",
    sha256: "cf9ccdec59f05adee47173f6fb4d89e8b0c5f30c178748d2572fe4efd1d2724c",
    bytes: 63_221_984,
};

/// The settings that go with [`PIPER_AMY`]; Piper reads them from the file
/// next to the voice.
pub const PIPER_AMY_SETTINGS: Remote = Remote {
    url: "https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US/amy/medium/en_US-amy-medium.onnx.json",
    sha256: "27490c2197e3e7b566b051fc0b1dae21200e72b44c209731419effdbbe0789e5",
    bytes: 6_289,
};

/// The same voice as it was before the vowel pairs came in, for the Piper
/// that AlwaysBot sets up, which does not know them.
pub const PIPER_AMY_PLAIN: Remote = Remote {
    url: "https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0/en/en_US/amy/medium/en_US-amy-medium.onnx",
    sha256: "b3a6e47b57b8c7fbe6a0ce2518161a50f59a9cdd8a50835c02cb02bdd6206c18",
    bytes: 63_201_294,
};

/// The settings that go with [`PIPER_AMY_PLAIN`].
pub const PIPER_AMY_PLAIN_SETTINGS: Remote = Remote {
    url: "https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0/en/en_US/amy/medium/en_US-amy-medium.onnx.json",
    sha256: "95a23eb4d42909d38df73bb9ac7f45f597dbfcde2d1bf9526fdeaf5466977d77",
    bytes: 4_882,
};

/// What can be downloaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// Speech recognition: push-to-talk, the microphone test's words and
    /// (with a wake word) hands-free listening.
    Hearing,
    /// A Piper voice for spoken replies, and Piper itself where it is
    /// missing and there is one for this computer (see
    /// [`crate::piper_app`]).
    Voice,
}

impl Part {
    /// The files this part needs and where each one goes: where the bot
    /// looks for it, which is the configured path when one is set.
    pub fn files(self, paths: &Paths, config: &Config) -> Vec<(Remote, PathBuf)> {
        match self {
            Part::Hearing => vec![(WHISPER_BASE_EN, paths.stt_model(config))],
            Part::Voice => {
                let voice = paths.voice_model(config);
                let settings = PathBuf::from(format!("{}.json", voice.display()));
                if piper_app::uses_own(paths, config) {
                    vec![
                        (PIPER_AMY_PLAIN, voice),
                        (PIPER_AMY_PLAIN_SETTINGS, settings),
                    ]
                } else {
                    vec![(PIPER_AMY, voice), (PIPER_AMY_SETTINGS, settings)]
                }
            }
        }
    }

    /// The files still to download. The newer Amy, downloaded before for a
    /// Piper that is gone, is replaced by the one the Piper here knows.
    fn missing(self, paths: &Paths, config: &Config) -> Vec<(Remote, PathBuf)> {
        let newer = |path: &Path, bytes: u64| {
            std::fs::metadata(path).is_ok_and(|found| found.len() == bytes)
        };
        let mut files = self.files(paths, config);
        files.retain(|(remote, path)| {
            !path.exists()
                || (*remote == PIPER_AMY_PLAIN && newer(path, PIPER_AMY.bytes))
                || (*remote == PIPER_AMY_PLAIN_SETTINGS && newer(path, PIPER_AMY_SETTINGS.bytes))
        });
        if self == Part::Voice && piper_app::can_set_up(paths, config) {
            // Last: until it is there nothing speaks with the voice.
            files.extend(piper_app::release().map(|remote| (remote, piper_app::archive(paths))));
        }
        files
    }

    /// Bytes still to download: files already in place are skipped.
    pub fn missing_bytes(self, paths: &Paths, config: &Config) -> u64 {
        self.missing(paths, config)
            .iter()
            .map(|(remote, _)| remote.bytes)
            .sum()
    }
}

/// Size in megabytes, for labels.
pub fn megabytes(bytes: u64) -> u64 {
    (bytes + 500_000) / 1_000_000
}

/// Downloads every missing file of `part`. `progress` gets the bytes done
/// and the bytes in all. Setting `stop` ends it; what was half done is
/// removed.
pub fn download(
    part: Part,
    paths: &Paths,
    config: &Config,
    stop: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> Result<(), AudioError> {
    let files = part.missing(paths, config);
    let archive = piper_app::archive(paths);
    let total: u64 = files.iter().map(|(remote, _)| remote.bytes).sum();
    let client = reqwest::blocking::Client::builder()
        .timeout(None)
        .connect_timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| AudioError::Missing(format!("could not start the download: {e}")))?;
    let mut done = 0;
    for (remote, path) in files {
        let response = client
            .get(remote.url)
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| AudioError::Missing(format!("the download could not start: {e}")))?;
        let before = done;
        fetch_into(response, &remote, &path, stop, |got| {
            progress(before + got, total);
        })?;
        done += remote.bytes;
        if path == archive {
            piper_app::unpack(paths)?;
        }
    }
    progress(total, total);
    Ok(())
}

/// Copies `source` into `path` through a `.part` file, checking size and
/// SHA-256 on the way.
fn fetch_into(
    mut source: impl Read,
    remote: &Remote,
    path: &Path,
    stop: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<(), AudioError> {
    if let Some(folder) = path.parent() {
        alwaysbot_core::private::create_folder(folder)?;
    }
    let part = PathBuf::from(format!("{}.part", path.display()));
    let result = (|| {
        let mut open = std::fs::OpenOptions::new();
        open.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open.mode(0o600);
        }
        let mut file = open.open(&part)?;
        let mut hash = Sha256::new();
        let mut got: u64 = 0;
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            if stop.load(Ordering::SeqCst) {
                return Err(AudioError::Missing("the download was stopped".to_string()));
            }
            let read = source
                .read(&mut buffer)
                .map_err(|e| AudioError::Missing(format!("the download broke off: {e}")))?;
            if read == 0 {
                break;
            }
            got += read as u64;
            if got > remote.bytes {
                return Err(AudioError::Missing(
                    "the download is larger than expected, so it was not used".to_string(),
                ));
            }
            hash.update(&buffer[..read]);
            file.write_all(&buffer[..read])?;
            progress(got);
        }
        let digest: String = hash
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if got != remote.bytes || digest != remote.sha256 {
            return Err(AudioError::Missing(
                "the downloaded file is not the expected one, so it was not used; try again"
                    .to_string(),
            ));
        }
        file.sync_all()?;
        drop(file);
        std::fs::rename(&part, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote_for(bytes: &[u8]) -> Remote {
        let digest: String = Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Remote {
            url: "https://example.invalid/file",
            sha256: Box::leak(digest.into_boxed_str()),
            bytes: bytes.len() as u64,
        }
    }

    #[test]
    fn a_good_file_lands_in_its_place() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("models/model.bin");
        let bytes = b"the expected bytes".repeat(10_000);
        let mut seen = 0;
        fetch_into(
            &bytes[..],
            &remote_for(&bytes),
            &path,
            &AtomicBool::new(false),
            |got| seen = got,
        )
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(seen, bytes.len() as u64);
        assert!(!dir.path().join("models/model.bin.part").exists());
    }

    #[test]
    fn a_wrong_file_is_thrown_away() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model.bin");
        let remote = remote_for(b"expected");
        for wrong in [&b"tampered"[..], b"short", b"far too long for it"] {
            let error = fetch_into(wrong, &remote, &path, &AtomicBool::new(false), |_| {})
                .unwrap_err()
                .to_string();
            assert!(error.contains("not used"), "{error}");
            assert!(!path.exists());
            assert!(!dir.path().join("model.bin.part").exists());
        }
    }

    #[test]
    fn stop_ends_it_and_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model.bin");
        let error = fetch_into(
            &b"bytes"[..],
            &remote_for(b"bytes"),
            &path,
            &AtomicBool::new(true),
            |_| {},
        )
        .unwrap_err();
        assert!(error.to_string().contains("stopped"));
        assert!(!path.exists());
    }

    #[test]
    fn files_go_where_the_bot_looks() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        let mut config = Config::default();
        let hearing = Part::Hearing.files(&paths, &config);
        assert_eq!(hearing[0].1, paths.stt_model(&config));
        config.voice.voice_model = Some(dir.path().join("elsewhere/amy.onnx"));
        // A Piper of the user's own, so that this does not depend on what
        // is installed here.
        config.voice.piper = "/opt/my-piper".to_string();
        let voice = Part::Voice.files(&paths, &config);
        assert_eq!(voice[0].1, dir.path().join("elsewhere/amy.onnx"));
        assert_eq!(voice[1].1, dir.path().join("elsewhere/amy.onnx.json"));
        assert_eq!(
            Part::Voice.missing_bytes(&paths, &config),
            PIPER_AMY.bytes + PIPER_AMY_SETTINGS.bytes
        );
        assert_eq!(megabytes(WHISPER_BASE_EN.bytes), 148);
    }
}
