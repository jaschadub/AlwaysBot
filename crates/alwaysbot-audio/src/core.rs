//! The voice loop's brain stem: microphone frames in, state-machine effects
//! and finished utterances out. No devices, no threads, no clocks: time is
//! counted in samples.

use alwaysbot_core::config::VoiceConfig;
use alwaysbot_core::state::{Effect, Event, Machine, State};

use crate::vad::{Recorder, RecorderSettings, RecorderStatus};
use crate::{WakeDetector, SAMPLE_RATE};

#[derive(Debug, Clone, PartialEq)]
pub enum CoreOutput {
    /// Something the front end has to do (chime, stop speaking).
    Effect(Effect),
    /// The user finished saying something; transcribe it and ask the brain.
    Utterance(Vec<f32>),
}

pub struct VoiceCore {
    machine: Machine,
    wake: Box<dyn WakeDetector>,
    settings: VoiceConfig,
    recorder: Option<Recorder>,
    /// Samples spent idle since the last activity.
    idle_samples: u64,
}

impl VoiceCore {
    pub fn new(wake: Box<dyn WakeDetector>, settings: VoiceConfig, follow_up: bool) -> Self {
        let follow_up = follow_up && settings.follow_up_seconds > 0.0;
        Self {
            machine: Machine::new(follow_up),
            wake,
            settings,
            recorder: None,
            idle_samples: 0,
        }
    }

    pub fn machine(&self) -> &Machine {
        &self.machine
    }

    /// Feeds the next microphone frame.
    pub fn feed(&mut self, frame: &[f32]) -> Vec<CoreOutput> {
        match self.machine.state() {
            State::Listening => {
                let Some(recorder) = self.recorder.as_mut() else {
                    return Vec::new();
                };
                match recorder.push(frame) {
                    RecorderStatus::Recording => Vec::new(),
                    RecorderStatus::Silence => self.event(Event::SilenceTimeout),
                    RecorderStatus::Done(samples) => {
                        let mut out = self.event(Event::SpeechCaptured);
                        out.push(CoreOutput::Utterance(samples));
                        out
                    }
                }
            }
            // While the brain is busy or the bot talks, only the wake word
            // gets through: it interrupts.
            State::Idle | State::Sleeping | State::Thinking | State::Speaking => {
                let heard = self.wake.process(frame);
                if heard {
                    return self.event(Event::WakeWord);
                }
                if self.machine.state() == State::Idle {
                    self.idle_samples += frame.len() as u64;
                    let limit = f64::from(self.settings.sleep_after_minutes)
                        * 60.0
                        * f64::from(SAMPLE_RATE);
                    if limit > 0.0 && self.idle_samples as f64 >= limit {
                        return self.event(Event::IdleTimeout);
                    }
                }
                Vec::new()
            }
        }
    }

    /// Applies an event from outside the microphone: push-to-talk, the brain
    /// starting or finishing its reply, a cancel.
    pub fn event(&mut self, event: Event) -> Vec<CoreOutput> {
        let effects = self.machine.on(event);
        self.idle_samples = 0;
        // After the bot's own reply the user gets a shorter window to go on.
        let follow_up = event == Event::ReplyFinished;
        self.apply(effects, follow_up)
    }

    pub fn set_dnd(&mut self, on: bool) -> Vec<CoreOutput> {
        if self.machine.dnd() == on {
            return Vec::new();
        }
        let effects = self.machine.set_dnd(on);
        self.apply(effects, false)
    }

    pub fn set_mic_off(&mut self, off: bool) -> Vec<CoreOutput> {
        let effects = self.machine.set_mic_off(off);
        self.apply(effects, false)
    }

    fn apply(&mut self, effects: Vec<Effect>, follow_up: bool) -> Vec<CoreOutput> {
        for effect in &effects {
            match effect {
                Effect::StartCapture => {
                    let wait_seconds = if follow_up {
                        self.settings.follow_up_seconds
                    } else {
                        self.settings.wait_seconds
                    };
                    self.recorder = Some(Recorder::new(RecorderSettings {
                        speech_level: self.settings.speech_level,
                        silence_seconds: self.settings.silence_seconds,
                        max_seconds: self.settings.max_listen_seconds,
                        wait_seconds,
                    }));
                }
                Effect::StopCapture => self.recorder = None,
                Effect::Chime | Effect::StopSpeaking => {}
            }
        }
        effects.into_iter().map(CoreOutput::Effect).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: usize = 1600; // 0.1 s

    /// Hears the wake word in any frame whose first sample is exactly 9.0.
    struct MarkerWake;

    impl WakeDetector for MarkerWake {
        fn process(&mut self, samples: &[f32]) -> bool {
            samples.first() == Some(&9.0)
        }
    }

    fn core(follow_up: bool) -> VoiceCore {
        let settings = VoiceConfig {
            silence_seconds: 0.3,
            wait_seconds: 1.0,
            follow_up_seconds: 0.5,
            sleep_after_minutes: 0.01, // 0.6 s
            ..VoiceConfig::default()
        };
        VoiceCore::new(Box::new(MarkerWake), settings, follow_up)
    }

    fn quiet() -> Vec<f32> {
        vec![0.0; FRAME]
    }

    fn loud() -> Vec<f32> {
        (0..FRAME)
            .map(|i| if i % 2 == 0 { 0.3 } else { -0.3 })
            .collect()
    }

    fn wake_word() -> Vec<f32> {
        let mut frame = quiet();
        frame[0] = 9.0;
        frame
    }

    /// Feeds speech followed by a pause and returns the utterance.
    fn speak(core: &mut VoiceCore) -> Vec<f32> {
        for _ in 0..5 {
            assert!(core.feed(&loud()).is_empty());
        }
        for _ in 0..2 {
            assert!(core.feed(&quiet()).is_empty());
        }
        let mut out = core.feed(&quiet());
        assert_eq!(out[0], CoreOutput::Effect(Effect::StopCapture));
        match out.pop() {
            Some(CoreOutput::Utterance(samples)) => samples,
            other => panic!("expected an utterance, got {other:?}"),
        }
    }

    #[test]
    fn wake_word_then_speech_yields_an_utterance() {
        let mut core = core(false);
        assert!(core.feed(&quiet()).is_empty());
        assert_eq!(
            core.feed(&wake_word()),
            [
                CoreOutput::Effect(Effect::Chime),
                CoreOutput::Effect(Effect::StartCapture)
            ]
        );
        let utterance = speak(&mut core);
        assert!(utterance.len() >= 5 * FRAME);
        assert_eq!(core.machine().state(), State::Thinking);

        // While thinking, ordinary sound is ignored.
        assert!(core.feed(&vec![0.5; FRAME]).is_empty());
        core.event(Event::ReplyStarted);
        assert!(core.event(Event::ReplyFinished).is_empty());
        assert_eq!(core.machine().state(), State::Idle);
    }

    #[test]
    fn the_wake_word_interrupts_thinking() {
        let mut core = core(false);
        core.feed(&wake_word());
        speak(&mut core);
        assert_eq!(core.machine().state(), State::Thinking);
        assert_eq!(
            core.feed(&wake_word()),
            [
                CoreOutput::Effect(Effect::StopSpeaking),
                CoreOutput::Effect(Effect::Chime),
                CoreOutput::Effect(Effect::StartCapture)
            ]
        );
        assert_eq!(core.machine().state(), State::Listening);
    }

    #[test]
    fn follow_up_window_listens_again_and_times_out_sooner() {
        let mut core = core(true);
        core.feed(&wake_word());
        speak(&mut core);
        core.event(Event::ReplyStarted);
        assert_eq!(
            core.event(Event::ReplyFinished),
            [CoreOutput::Effect(Effect::StartCapture)]
        );
        // The follow-up window is 0.5 s, shorter than the 1 s first wait.
        for _ in 0..4 {
            assert!(core.feed(&quiet()).is_empty());
        }
        assert_eq!(
            core.feed(&quiet()),
            [CoreOutput::Effect(Effect::StopCapture)]
        );
        assert_eq!(core.machine().state(), State::Idle);
    }

    #[test]
    fn do_not_disturb_ignores_the_wake_word() {
        let mut core = core(true);
        core.set_dnd(true);
        assert!(core.feed(&wake_word()).is_empty());
        assert_eq!(core.machine().state(), State::Idle);

        // Push-to-talk still works.
        assert!(!core.event(Event::PushToTalk).is_empty());
        assert_eq!(core.machine().state(), State::Listening);
    }

    #[test]
    fn wake_word_interrupts_speech() {
        let mut core = core(false);
        core.feed(&wake_word());
        speak(&mut core);
        core.event(Event::ReplyStarted);
        let out = core.feed(&wake_word());
        assert_eq!(out[0], CoreOutput::Effect(Effect::StopSpeaking));
        assert_eq!(core.machine().state(), State::Listening);
    }

    #[test]
    fn falls_asleep_after_the_idle_period_and_wakes_again() {
        let mut core = core(false);
        for _ in 0..5 {
            assert!(core.feed(&quiet()).is_empty());
        }
        core.feed(&quiet());
        assert_eq!(core.machine().state(), State::Sleeping);
        core.feed(&wake_word());
        assert_eq!(core.machine().state(), State::Listening);
    }

    #[test]
    fn mic_off_drops_a_recording_in_progress() {
        let mut core = core(false);
        core.feed(&wake_word());
        core.feed(&loud());
        assert_eq!(
            core.set_mic_off(true),
            [CoreOutput::Effect(Effect::StopCapture)]
        );
        assert!(core.feed(&loud()).is_empty());
        assert!(core.feed(&wake_word()).is_empty());
    }
}
