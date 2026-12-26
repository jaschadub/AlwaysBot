//! Speech with the voice the system brings, for when neither a speech
//! server nor Piper can speak: `say` on a Mac, which every Mac has,
//! Windows' own speech voices, which every Windows has, and `espeak-ng` on
//! Linux when it is installed.
//!
//! All are asked for audio instead of playing it themselves, so the voice
//! goes through AlwaysBot's own playback like any other: the face's mouth
//! moves, echo canceling knows what plays and the user can talk over it.
//! `say` and Windows write a WAV file; `espeak-ng` writes WAV to standard
//! output. The text always goes in on standard input, never as an argument.

use std::io::Write;
use std::process::{Command, Stdio};

use crate::speech::{Pcm, Synth};
use crate::AudioError;

/// Where every Mac has its speech program.
const SAY: &str = "/usr/bin/say";

/// Sample rate asked of `say` and Windows, the same as most Piper voices.
const SAY_SAMPLE_RATE: u32 = 22_050;

/// Windows PowerShell, which every Windows 10 and 11 has, under the
/// Windows folder.
const POWERSHELL: &str = r"System32\WindowsPowerShell\v1.0\powershell.exe";

/// The fixed script that has Windows' speech synthesizer write the text
/// from standard input to the WAV file named in `ALWAYSBOT_WAV`, with a
/// voice for the language in `ALWAYSBOT_LANG` when one is installed.
/// Nothing from the text or the user ever becomes part of the script.
const WINDOWS_SCRIPT: &str = "\
$ErrorActionPreference = 'Stop'; \
[Console]::InputEncoding = [Text.Encoding]::UTF8; \
Add-Type -AssemblyName System.Speech; \
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
$v = $s.GetInstalledVoices() | Where-Object { $_.Enabled -and \
  $_.VoiceInfo.Culture.TwoLetterISOLanguageName -eq $env:ALWAYSBOT_LANG } | \
  Select-Object -First 1; \
if ($v) { $s.SelectVoice($v.VoiceInfo.Name) }; \
$f = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(\
  [int]$env:ALWAYSBOT_RATE, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, \
  [System.Speech.AudioFormat.AudioChannel]::Mono); \
$s.SetOutputToWaveFile($env:ALWAYSBOT_WAV, $f); \
$s.Speak([Console]::In.ReadToEnd()); \
$s.Dispose()";

/// A voice the system brings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemVoice {
    /// The macOS `say` program.
    MacSay,
    /// The `espeak-ng` program, on Linux.
    Espeak,
    /// Windows' own speech synthesizer, through Windows PowerShell.
    Windows,
}

impl SystemVoice {
    /// The system voice this computer has, if any.
    pub fn find() -> Option<SystemVoice> {
        Self::find_with(std::env::consts::OS, &|program| {
            crate::link::program_found(program)
        })
    }

    /// [`SystemVoice::find`] with the system (as `std::env::consts::OS`
    /// names it) and the programs given, for tests.
    fn find_with(system: &str, found: &dyn Fn(&str) -> bool) -> Option<SystemVoice> {
        let voice = match system {
            "macos" => SystemVoice::MacSay,
            "windows" => SystemVoice::Windows,
            _ => SystemVoice::Espeak,
        };
        found(&voice.program()).then_some(voice)
    }

    /// The program that speaks.
    pub fn program(self) -> String {
        match self {
            SystemVoice::MacSay => SAY.to_string(),
            SystemVoice::Espeak => "espeak-ng".to_string(),
            SystemVoice::Windows => {
                let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
                std::path::Path::new(&windows)
                    .join(POWERSHELL)
                    .display()
                    .to_string()
            }
        }
    }

    /// What the user is told speaks.
    pub fn name(self) -> &'static str {
        match self {
            SystemVoice::MacSay => "the macOS system voice",
            SystemVoice::Espeak => "espeak-ng",
            SystemVoice::Windows => "the Windows system voice",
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
        Self::with_program(voice, &voice.program(), language)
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

    fn windows(&self, text: &str) -> Result<Vec<u8>, AudioError> {
        // SetOutputToWaveFile opens the file exclusively. Close our handle
        // first, keeping the TempPath so the file is removed on return.
        let file = tempfile::Builder::new()
            .prefix("alwaysbot-say-")
            .suffix(".wav")
            .tempfile()?
            .into_temp_path();
        let mut command = Command::new(&self.program);
        command
            .args(["-NoLogo", "-NoProfile", "-NonInteractive"])
            .args(["-ExecutionPolicy", "Bypass", "-Command", WINDOWS_SCRIPT])
            .env("ALWAYSBOT_WAV", &file)
            .env("ALWAYSBOT_RATE", SAY_SAMPLE_RATE.to_string())
            .env(
                "ALWAYSBOT_LANG",
                espeak_language(&self.language).unwrap_or("en"),
            );
        no_window(&mut command);
        self.run(&mut command, text)?;
        Ok(std::fs::read(&file)?)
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

/// Keeps a console window from flashing up for the program on Windows.
#[cfg(windows)]
pub(crate) fn no_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub(crate) fn no_window(_command: &mut Command) {}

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
            SystemVoice::Windows => self.windows(&line)?,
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
    #[cfg(unix)]
    use std::path::Path;

    #[test]
    fn each_system_speaks_with_its_own_voice() {
        let all = |_: &str| true;
        let none = |_: &str| false;
        assert_eq!(
            SystemVoice::find_with("macos", &all),
            Some(SystemVoice::MacSay)
        );
        assert_eq!(
            SystemVoice::find_with("linux", &all),
            Some(SystemVoice::Espeak)
        );
        assert_eq!(
            SystemVoice::find_with("windows", &all),
            Some(SystemVoice::Windows)
        );
        for system in ["macos", "linux", "windows"] {
            assert_eq!(SystemVoice::find_with(system, &none), None);
        }
        // espeak-ng on a Mac or Windows is not used: theirs sound better.
        let only_espeak = |program: &str| program == "espeak-ng";
        assert_eq!(SystemVoice::find_with("macos", &only_espeak), None);
        assert_eq!(SystemVoice::find_with("windows", &only_espeak), None);
    }

    #[test]
    fn windows_speaks_through_its_own_powershell() {
        let program = SystemVoice::Windows.program();
        assert!(program.ends_with("powershell.exe"), "{program}");
        // The script reads the text from standard input and takes nothing
        // else from outside but the file, rate and language variables.
        assert!(WINDOWS_SCRIPT.contains("[Console]::In.ReadToEnd()"));
        assert!(WINDOWS_SCRIPT.contains("$env:ALWAYSBOT_WAV"));
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires an installed Windows speech voice"]
    fn windows_voice_returns_audio_without_playing_it() {
        let voice = SystemVoice::Windows;
        let mut synth = SystemSynth::with_program(voice, &voice.program(), "en");
        let audio = synth.synthesise("Hello from Windows.").unwrap();
        assert!(audio.samples.iter().any(|&sample| sample != 0));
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
