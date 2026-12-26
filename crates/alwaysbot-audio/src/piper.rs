//! Speech synthesis with the Piper command line program.
//!
//! Piper is started once per sentence with `--output-raw`: it reads the text
//! from standard input and writes 16-bit mono PCM to standard output.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use alwaysbot_core::paths::Paths;
use alwaysbot_core::Config;

use crate::speech::{Pcm, Synth};
use crate::AudioError;

/// Sample rate of Piper voices that do not say otherwise.
const DEFAULT_SAMPLE_RATE: u32 = 22_050;

pub struct PiperSynth {
    program: String,
    voice: PathBuf,
    /// Settings to use instead of those next to the voice.
    settings: Option<PathBuf>,
    sample_rate: u32,
}

/// Reads the sample rate from the voice's `.onnx.json` description.
fn voice_sample_rate(voice: &Path) -> Option<u32> {
    let mut description = voice.as_os_str().to_owned();
    description.push(".json");
    let text = std::fs::read_to_string(description).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    u32::try_from(json["audio"]["sample_rate"].as_u64()?).ok()
}

impl PiperSynth {
    /// The voice at `voice`, spoken by the Piper there is: the user's own
    /// or the one AlwaysBot set up.
    pub fn open(paths: &Paths, config: &Config, voice: &Path) -> Result<Self, AudioError> {
        let program = crate::piper_app::program(paths, config);
        let mut synth = Self::new(&program, voice)?;
        synth.settings = crate::piper_app::settings_for(paths, &program, voice);
        Ok(synth)
    }

    pub fn new(program: &str, voice: &Path) -> Result<Self, AudioError> {
        if !voice.exists() {
            return Err(AudioError::Speak(format!(
                "the voice file {} does not exist",
                voice.display()
            )));
        }
        Ok(Self {
            program: program.to_string(),
            voice: voice.to_path_buf(),
            settings: None,
            sample_rate: voice_sample_rate(voice).unwrap_or(DEFAULT_SAMPLE_RATE),
        })
    }
}

impl Synth for PiperSynth {
    fn synthesise(&mut self, text: &str) -> Result<Pcm, AudioError> {
        let mut command = Command::new(&self.program);
        command.arg("--model").arg(&self.voice);
        if let Some(settings) = &self.settings {
            command.arg("--config").arg(settings);
        }
        crate::system::no_window(&mut command);
        let mut child = command
            .arg("--output-raw")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| AudioError::Speak(format!("could not start `{}`: {e}", self.program)))?;

        // Piper speaks one line of input; newlines would split the sentence.
        let line = text.replace(['\n', '\r'], " ");
        let mut stdin = child.stdin.take().expect("stdin is piped");
        stdin.write_all(line.as_bytes())?;
        stdin.write_all(b"\n")?;
        drop(stdin);

        let output = child.wait_with_output()?;
        if !output.status.success() {
            return Err(AudioError::Speak(format!(
                "`{}` exited with {}",
                self.program, output.status
            )));
        }
        let samples = output
            .stdout
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| i16::from_le_bytes(*pair))
            .collect();
        Ok(Pcm {
            samples,
            sample_rate: self.sample_rate,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_sample_rate_next_to_the_voice() {
        let dir = std::env::temp_dir().join(format!("alwaysbot-piper-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let voice = dir.join("voice.onnx");
        std::fs::write(&voice, b"model").unwrap();
        assert_eq!(voice_sample_rate(&voice), None);
        assert_eq!(
            PiperSynth::new("piper", &voice).unwrap().sample_rate,
            DEFAULT_SAMPLE_RATE
        );

        std::fs::write(
            dir.join("voice.onnx.json"),
            r#"{"audio": {"sample_rate": 16000}}"#,
        )
        .unwrap();
        assert_eq!(
            PiperSynth::new("piper", &voice).unwrap().sample_rate,
            16_000
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_voice_is_an_error() {
        assert!(PiperSynth::new("piper", Path::new("/no/such/voice.onnx")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn decodes_the_program_output_as_pcm() {
        // `cat` stands in for Piper: it echoes the text bytes, which decode
        // as 16-bit samples.
        let dir = std::env::temp_dir().join(format!("alwaysbot-piper-cat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("fake-piper.sh");
        std::fs::write(&script, "#!/bin/sh\nexec cat\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let voice = dir.join("voice.onnx");
        std::fs::write(&voice, b"model").unwrap();

        let mut synth = PiperSynth::new(script.to_str().unwrap(), &voice).unwrap();
        let audio = synth.synthesise("abc").unwrap();
        // "abc\n" is four bytes: two samples.
        assert_eq!(audio.samples.len(), 2);
        assert_eq!(audio.samples[0], i16::from_le_bytes(*b"ab"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
