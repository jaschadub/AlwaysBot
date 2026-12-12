//! Speech with the voice the system brings, for when neither a speech
//! server nor Piper can speak: `say` on a Mac, which every Mac has, and
//! `espeak-ng` on Linux when it is installed.
//!
//! Both are asked for audio instead of playing it themselves, so the voice
//! goes through AlwaysBot's own playback like any other: the face's mouth
//! moves, echo canceling knows what plays and the user can talk over it.
//! `say` writes a WAV file; `espeak-ng` writes WAV to standard output.

use std::io::Write;
use std::process::{Command, Stdio};

use crate::speech::{Pcm, Synth};
use crate::AudioError;

/// Where every Mac has its speech program.
const SAY: &str = "/usr/bin/say";

/// Sample rate asked of `say`, the same as most Piper voices.
const SAY_SAMPLE_RATE: u32 = 22_050;

/// A voice the system brings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemVoice {
    /// The macOS `say` program.
    MacSay,
    /// The `espeak-ng` program, on Linux.
    Espeak,
}

impl SystemVoice {
    /// The system voice this computer has, if any.
    pub fn find() -> Option<SystemVoice> {
        Self::find_with(cfg!(target_os = "macos"), &|program| {
            crate::link::program_found(program)
        })
    }

    /// [`SystemVoice::find`] with the system and the programs given, for
    /// tests.
    fn find_with(mac: bool, found: &dyn Fn(&str) -> bool) -> Option<SystemVoice> {
        if mac {
            found(SAY).then_some(SystemVoice::MacSay)
        } else {
            found(SystemVoice::Espeak.program()).then_some(SystemVoice::Espeak)
        }
    }

    /// The program that speaks.
    pub fn program(self) -> &'static str {
        match self {
            SystemVoice::MacSay => SAY,
            SystemVoice::Espeak => "espeak-ng",
        }
    }

    /// What the user is told speaks.
    pub fn name(self) -> &'static str {
        match self {
            SystemVoice::MacSay => "the macOS system voice",
            SystemVoice::Espeak => "espeak-ng",
        }
    }
}

pub struct SystemSynth {
    voice: SystemVoice,
    program: String,
    language: String,
}

impl SystemSynth {
    /// Speaks with `voice`, in `language` (a two-letter code) where the
    /// program picks voices by language.
    pub fn new(voice: SystemVoice, language: &str) -> Self {
        Self::with_program(voice, voice.program(), language)
    }

    /// Like [`SystemSynth::new`] with another program in place of the
    /// usual one, for tests.
    fn with_program(voice: SystemVoice, program: &str, language: &str) -> Self {
        Self {
            voice,
            program: program.to_string(),
            language: language.to_string(),
        }
    }

    /// Runs the program with the text on standard input, never as an
    /// argument, and returns what it wrote to standard output.
    fn run(&self, command: &mut Command, text: &str) -> Result<Vec<u8>, AudioError> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| AudioError::Speak(format!("could not start `{}`: {e}", self.program)))?;
        let mut stdin = child.stdin.take().expect("stdin is piped");
        stdin.write_all(text.as_bytes())?;
        stdin.write_all(b"\n")?;
        drop(stdin);
        let output = child.wait_with_output()?;
        if !output.status.success() {
            return Err(AudioError::Speak(format!(
                "`{}` exited with {}",
                self.program, output.status
            )));
        }
        Ok(output.stdout)
    }

    fn say(&self, text: &str) -> Result<Vec<u8>, AudioError> {
        // `say` cannot write a WAV file to a pipe, so it gets a private
        // file that is removed again when this returns.
        let file = tempfile::Builder::new()
            .prefix("alwaysbot-say-")
            .suffix(".wav")
            .tempfile()?;
        let mut command = Command::new(&self.program);
        command
            .arg("-o")
            .arg(file.path())
            .arg("--file-format=WAVE")
            .arg(format!("--data-format=LEI16@{SAY_SAMPLE_RATE}"))
            .arg("-f")
            .arg("-");
        self.run(&mut command, text)?;
        Ok(std::fs::read(file.path())?)
    }

    fn espeak(&self, text: &str) -> Result<Vec<u8>, AudioError> {
        let mut command = Command::new(&self.program);
        command.arg("--stdout");
        if let Some(language) = espeak_language(&self.language) {
            command.arg("-v").arg(language);
        }
        command.arg("--stdin");
        self.run(&mut command, text)
    }
}

/// The language as `espeak-ng` names its voices, when it is a plain
/// language code.
fn espeak_language(language: &str) -> Option<&str> {
    let plain =
        (2..=3).contains(&language.len()) && language.bytes().all(|b| b.is_ascii_lowercase());
    plain.then_some(language)
}

impl Synth for SystemSynth {
    fn synthesise(&mut self, text: &str) -> Result<Pcm, AudioError> {
        // One sentence at a time, like Piper.
        let line = text.replace(['\n', '\r'], " ");
        let wav = match self.voice {
            SystemVoice::MacSay => self.say(&line)?,
            SystemVoice::Espeak => self.espeak(&line)?,
        };
        let (samples, sample_rate) = crate::wav::read(wav.as_slice()).map_err(|e| {
            AudioError::Speak(format!(
                "`{}` gave audio that could not be read: {e}",
                self.program
            ))
        })?;
        Ok(Pcm {
            samples: samples
                .iter()
                .map(|sample| (sample * 32768.0).clamp(-32768.0, 32767.0) as i16)
                .collect(),
            sample_rate,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_mac_speaks_with_say_and_linux_with_espeak_ng() {
        let all = |_: &str| true;
        let none = |_: &str| false;
        assert_eq!(
            SystemVoice::find_with(true, &all),
            Some(SystemVoice::MacSay)
        );
        assert_eq!(
            SystemVoice::find_with(false, &all),
            Some(SystemVoice::Espeak)
        );
        assert_eq!(SystemVoice::find_with(true, &none), None);
        assert_eq!(SystemVoice::find_with(false, &none), None);
        // espeak-ng on a Mac is not used: `say` sounds better.
        let only_espeak = |program: &str| program == "espeak-ng";
        assert_eq!(SystemVoice::find_with(true, &only_espeak), None);
    }

    #[test]
    fn only_plain_language_codes_pick_an_espeak_voice() {
        assert_eq!(espeak_language("en"), Some("en"));
        assert_eq!(espeak_language("de"), Some("de"));
        assert_eq!(espeak_language(""), None);
        assert_eq!(espeak_language("--help"), None);
        assert_eq!(espeak_language("EN"), None);
    }

    #[cfg(unix)]
    fn script(dir: &Path, body: &str) -> String {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("fake-voice.sh");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path.display().to_string()
    }

    #[cfg(unix)]
    #[test]
    fn reads_what_say_writes_to_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("speech.wav");
        std::fs::write(&wav, crate::wav::encode(&[0.5, -0.5, 0.0], 22_050)).unwrap();
        // Stands in for `say -o FILE ...`: copies the audio to FILE and
        // checks that the text came on standard input.
        let program = script(
            dir.path(),
            &format!(
                "[ \"$1\" = -o ] || exit 2\n\
                 read line; [ \"$line\" = 'Hello there' ] || exit 3\n\
                 cp '{}' \"$2\"",
                wav.display()
            ),
        );
        let mut synth = SystemSynth::with_program(SystemVoice::MacSay, &program, "en");
        let audio = synth.synthesise("Hello\nthere").unwrap();
        assert_eq!(audio.sample_rate, 22_050);
        assert_eq!(audio.samples.len(), 3);
        assert!((i32::from(audio.samples[0]) - 16_383).abs() <= 1);
    }

    #[cfg(unix)]
    #[test]
    fn reads_what_espeak_writes_to_standard_output() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("speech.wav");
        let mut bytes = crate::wav::encode(&[0.25; 4], 22_050);
        // A pipe: the sizes are not filled in.
        bytes[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        std::fs::write(&wav, bytes).unwrap();
        let program = script(
            dir.path(),
            &format!(
                "[ \"$1 $2 $3 $4\" = '--stdout -v de --stdin' ] || exit 2\n\
                 cat > /dev/null; cat '{}'",
                wav.display()
            ),
        );
        let mut synth = SystemSynth::with_program(SystemVoice::Espeak, &program, "de");
        let audio = synth.synthesise("Hallo").unwrap();
        assert_eq!(audio.samples.len(), 4);
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_program_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let program = script(dir.path(), "cat > /dev/null; exit 1");
        let mut synth = SystemSynth::with_program(SystemVoice::Espeak, &program, "en");
        let error = synth.synthesise("Hello").unwrap_err().to_string();
        assert!(error.contains("exited"), "{error}");
        let mut synth = SystemSynth::with_program(SystemVoice::MacSay, &program, "en");
        assert!(synth.synthesise("Hello").is_err());
    }
}
