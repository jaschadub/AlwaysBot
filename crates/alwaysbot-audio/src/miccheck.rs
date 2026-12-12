//! The microphone check: a level meter, and one utterance to show the user
//! what the bot heard. Pure: microphone frames in, levels and the utterance
//! out, so front ends only draw it.

use alwaysbot_core::config::VoiceConfig;

use crate::vad::{rms, Recorder, RecorderSettings, RecorderStatus};

/// The quietest level the meter shows, in decibels below full scale.
const FLOOR_DB: f32 = -60.0;

/// Turns a loudness (root mean square, 0 to 1) into a meter position from
/// 0 to 1 on a decibel scale, so quiet speech still moves it.
pub fn meter_level(rms: f32) -> f32 {
    if rms <= 0.0 {
        return 0.0;
    }
    let db = 20.0 * rms.log10();
    ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0)
}

/// What the check has found so far.
#[derive(Debug, Clone, PartialEq)]
pub enum MicCheckStatus {
    /// Waiting for the user to start, or recording them.
    Going,
    /// The user said something; transcribe it to show what was heard.
    Heard(Vec<f32>),
    /// Nothing loud enough to count as speech came in time.
    NothingHeard,
}

/// What a microphone check run inside a [`crate::VoiceLink`] reports.
#[derive(Debug, Clone, PartialEq)]
pub enum CheckEvent {
    /// The meter's position and where speech starts, both from 0 to 1.
    Level {
        level: f32,
        mark: f32,
        hearing: bool,
    },
    /// The user said something; transcribe it to show what was heard.
    Heard(Vec<f32>),
    /// Nobody spoke; the text says what to check.
    Nothing(String),
}

/// For a Mac where AlwaysBot was updated: test builds are not signed with a
/// Developer ID, so macOS may not recognize the new build as the app it
/// gave the microphone to, and keeps it silent without asking again.
pub const MAC_MIC_RESET: &str = "If you updated AlwaysBot, macOS may not recognize the new \
     build (test builds are not signed with a Developer ID): run `tccutil reset Microphone \
     dev.alwaysbot.desktop` in Terminal, then restart AlwaysBot so macOS asks again.";

/// What to check when a microphone sends only silence. macOS hands an app
/// silence, not an error, while its microphone access is off, so on a Mac
/// the advice follows what macOS has decided for this app.
#[cfg(target_os = "macos")]
pub fn silence_hint() -> String {
    use alwaysbot_layer::macos::{microphone_access, MicAccess};
    const SOUND: &str = "Check that the microphone is not muted and that it is the input in \
         System Settings > Sound.";
    match microphone_access() {
        Some(MicAccess::Denied) => format!(
            "macOS has microphone access turned off for AlwaysBot. Turn it on in System \
             Settings > Privacy & Security > Microphone, then quit and restart AlwaysBot. \
             {MAC_MIC_RESET}"
        ),
        Some(MicAccess::Restricted) => "Microphone access is blocked on this Mac by a device \
             policy, such as Screen Time or a management profile."
            .to_string(),
        Some(MicAccess::NotAsked) => format!(
            "macOS has not asked yet whether AlwaysBot may use the microphone. Quit AlwaysBot \
             and start it again; macOS asks when the microphone opens. If it still does not \
             ask, and AlwaysBot is not listed under System Settings > Privacy & Security > \
             Microphone, this build cannot ask for the microphone: install a newer one. \
             {MAC_MIC_RESET}"
        ),
        Some(MicAccess::Allowed) => format!("AlwaysBot may use the microphone. {SOUND}"),
        None => format!(
            "Check that AlwaysBot is allowed in System Settings > Privacy & Security > \
             Microphone (quit and restart it after allowing). {SOUND} {MAC_MIC_RESET}"
        ),
    }
}
#[cfg(not(target_os = "macos"))]
pub fn silence_hint() -> String {
    "Check that it is not muted and that it is the default input in your sound settings."
        .to_string()
}

pub struct MicCheck {
    recorder: Recorder,
    /// Meter position of the last frame.
    level: f32,
    /// Loudest frame so far, as a loudness.
    peak: f32,
    done: bool,
}

impl MicCheck {
    /// Waits `wait_seconds` for the user to start and records until they
    /// pause, with the same settings the bot listens with.
    pub fn new(voice: &VoiceConfig, wait_seconds: f32) -> Self {
        Self {
            recorder: Recorder::new(RecorderSettings {
                speech_level: voice.speech_level,
                silence_seconds: voice.silence_seconds,
                max_seconds: voice.max_listen_seconds,
                wait_seconds,
            }),
            level: 0.0,
            peak: 0.0,
            done: false,
        }
    }

    /// Feeds the next microphone frame. Once the check is over it reports
    /// [`MicCheckStatus::Going`] no more and ignores further frames.
    pub fn push(&mut self, frame: &[f32]) -> MicCheckStatus {
        if self.done {
            return MicCheckStatus::NothingHeard;
        }
        let loudness = rms(frame);
        self.level = meter_level(loudness);
        self.peak = self.peak.max(loudness);
        let status = match self.recorder.push(frame) {
            RecorderStatus::Recording => MicCheckStatus::Going,
            RecorderStatus::Done(samples) => MicCheckStatus::Heard(samples),
            RecorderStatus::Silence => MicCheckStatus::NothingHeard,
        };
        self.done = status != MicCheckStatus::Going;
        status
    }

    /// Whether the user has started talking: the test now waits for a
    /// pause, or for Stop.
    pub fn hearing(&self) -> bool {
        self.recorder.heard_speech()
    }

    /// Ends the test now. What was said so far, if anything was; with
    /// nothing said, what to check.
    pub fn finish(&mut self) -> Result<Vec<f32>, String> {
        self.done = true;
        match self.recorder.finish() {
            Some(samples) => Ok(samples),
            None if self.peak < 0.0005 => Err(self.advice()),
            None => Err(format!(
                "Stopped before anything loud enough to count as speech came in (loudest \
                 {:.3}, needs {:.3}). If you were talking, turn the microphone up in your sound \
                 settings or move closer.",
                self.peak,
                self.recorder.threshold()
            )),
        }
    }

    /// Meter position of the last frame, 0 to 1.
    pub fn level(&self) -> f32 {
        self.level
    }

    /// Where on the meter sound starts to count as speech. In a quiet room
    /// it sinks below the configured level (see [`Recorder::threshold`]).
    pub fn speech_mark(&self) -> f32 {
        meter_level(self.recorder.threshold())
    }

    /// Advice for when nothing was heard, from how loud it got.
    pub fn advice(&self) -> String {
        if self.peak < 0.0005 {
            format!("The microphone sent only silence. {}", silence_hint())
        } else if self.peak < self.recorder.threshold() {
            format!(
                "Sound came in but never loud enough to count as speech (loudest {:.3}, \
                 needs {:.3}). Turn the microphone up in your sound settings, move closer, \
                 or lower voice.speech_level.",
                self.peak,
                self.recorder.threshold()
            )
        } else {
            "Nothing was said in time. Try again and start speaking right away.".to_string()
        }
    }
}

/// How a microphone check with the real devices ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    /// What the bot understood; empty when it could not make out words.
    Text(String),
    /// Nobody spoke; the text says what to check.
    Nothing(String),
}

/// How a recording with the real devices ended, before any recognition.
#[derive(Debug, Clone, PartialEq)]
pub enum Recorded {
    /// What was said, as sound.
    Speech(Vec<f32>),
    /// Nobody spoke; the text says what to check.
    Nothing(String),
}

/// Records one utterance with the configured microphone, without speech
/// recognition, so the meter works before any model is there and the wake
/// word can be taught from it. Calls `on_level` with the meter position,
/// the speech mark and whether the user is being heard for every frame.
/// Once `stop` is set it ends, with what was said so far.
#[cfg(feature = "devices")]
pub fn record_once(
    config: &alwaysbot_core::Config,
    wait_seconds: f32,
    stop: &std::sync::atomic::AtomicBool,
    mut on_level: impl FnMut(f32, f32, bool),
) -> Result<Recorded, crate::AudioError> {
    use std::sync::atomic::Ordering;
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use std::time::Duration;

    let voice = &config.voice;
    let (frames_tx, frames_rx) = channel();
    let microphone =
        crate::devices::Microphone::open(voice.input_device.as_deref(), frames_tx, None)?;
    let mut check = MicCheck::new(voice, wait_seconds);
    let samples = loop {
        if stop.load(Ordering::SeqCst) {
            // Stop means "I am done": what was said so far is used.
            match check.finish() {
                Ok(samples) => break samples,
                Err(advice) => return Ok(Recorded::Nothing(advice)),
            }
        }
        let frame = match frames_rx.recv_timeout(Duration::from_millis(200)) {
            Ok(frame) => frame,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => {
                return Err(crate::AudioError::Device(
                    "the microphone stopped sending sound".to_string(),
                ))
            }
        };
        let status = check.push(&frame);
        on_level(check.level(), check.speech_mark(), check.hearing());
        match status {
            MicCheckStatus::Going => {}
            MicCheckStatus::Heard(samples) => break samples,
            MicCheckStatus::NothingHeard => return Ok(Recorded::Nothing(check.advice())),
        }
    };
    drop(microphone);
    on_level(0.0, check.speech_mark(), false);
    Ok(Recorded::Speech(samples))
}

/// Runs the check with the configured microphone and speech recognition
/// model: [`record_once`], then what the bot understood.
#[cfg(all(feature = "devices", feature = "stt-whisper"))]
pub fn listen_once(
    paths: &alwaysbot_core::paths::Paths,
    config: &alwaysbot_core::Config,
    wait_seconds: f32,
    stop: &std::sync::atomic::AtomicBool,
    on_level: impl FnMut(f32, f32, bool),
) -> Result<Heard, crate::AudioError> {
    use crate::Transcriber;

    let readiness = crate::VoiceReadiness::from_parts(paths, config, Err(String::new()));
    if let Err(missing) = readiness.hearing {
        return Err(crate::AudioError::Missing(missing));
    }
    let mut transcriber = crate::whisper::WhisperTranscriber::for_config(paths, config)?;
    match record_once(config, wait_seconds, stop, on_level)? {
        Recorded::Speech(samples) => Ok(Heard::Text(
            transcriber.transcribe(&samples)?.trim().to_string(),
        )),
        Recorded::Nothing(advice) => Ok(Heard::Nothing(advice)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mac_reset_names_the_apps_own_identifier() {
        let conf = include_str!("../../alwaysbot-desktop/tauri.conf.json");
        assert!(conf.contains("\"identifier\": \"dev.alwaysbot.desktop\""));
        assert!(MAC_MIC_RESET.contains("`tccutil reset Microphone dev.alwaysbot.desktop`"));
    }

    const FRAME: usize = 1600;

    fn voice() -> VoiceConfig {
        VoiceConfig {
            silence_seconds: 0.3,
            ..VoiceConfig::default()
        }
    }

    #[test]
    fn the_meter_follows_loudness_in_decibels() {
        assert_eq!(meter_level(0.0), 0.0);
        assert_eq!(meter_level(1.0), 1.0);
        assert_eq!(meter_level(2.0), 1.0);
        assert!((meter_level(0.001) - 0.0).abs() < 1e-6);
        let quiet = meter_level(0.01);
        let loud = meter_level(0.1);
        assert!(quiet > 0.2 && quiet < loud && loud < 1.0);
    }

    #[test]
    fn hands_back_what_was_said() {
        let mut check = MicCheck::new(&voice(), 3.0);
        assert_eq!(check.push(&[0.0; FRAME]), MicCheckStatus::Going);
        assert_eq!(check.level(), 0.0);
        for _ in 0..5 {
            assert_eq!(check.push(&[0.3; FRAME]), MicCheckStatus::Going);
        }
        assert!(check.level() > check.speech_mark());
        let mut status = MicCheckStatus::Going;
        for _ in 0..5 {
            status = check.push(&[0.0; FRAME]);
            if status != MicCheckStatus::Going {
                break;
            }
        }
        match status {
            MicCheckStatus::Heard(samples) => assert!(samples.len() >= 5 * FRAME),
            other => panic!("expected an utterance, got {other:?}"),
        }
        // It is over: more sound changes nothing.
        assert_eq!(check.push(&[0.3; FRAME]), MicCheckStatus::NothingHeard);
    }

    #[test]
    fn stopping_keeps_what_was_said_and_explains_silence() {
        let mut check = MicCheck::new(&voice(), 8.0);
        check.push(&[0.0; FRAME]);
        assert!(!check.hearing());
        let advice = check.finish().unwrap_err();
        assert!(advice.contains("only silence"), "{advice}");

        let mut check = MicCheck::new(&voice(), 8.0);
        check.push(&[0.001; FRAME]);
        check.push(&[0.002; FRAME]);
        let advice = check.finish().unwrap_err();
        assert!(advice.contains("Stopped before"), "{advice}");

        let mut check = MicCheck::new(&voice(), 8.0);
        check.push(&[0.0; FRAME]);
        check.push(&[0.3; FRAME]);
        assert!(check.hearing());
        assert!(check.finish().unwrap().len() >= FRAME);
        assert_eq!(check.push(&[0.3; FRAME]), MicCheckStatus::NothingHeard);
    }

    #[test]
    fn says_why_nothing_was_heard() {
        let silent = |frame: f32| {
            let mut check = MicCheck::new(&voice(), 0.5);
            let mut status = MicCheckStatus::Going;
            while status == MicCheckStatus::Going {
                status = check.push(&[frame; FRAME]);
            }
            assert_eq!(status, MicCheckStatus::NothingHeard);
            check.advice()
        };
        assert!(silent(0.0).contains("only silence"));
        assert!(silent(0.005).contains("never loud enough"));
    }
}
