//! The voice loop's brain stem: microphone frames in, state-machine effects
//! and finished utterances out. No devices, no threads, no clocks: time is
//! counted in samples.

use alwaysbot_core::config::VoiceConfig;
use alwaysbot_core::state::{Effect, Event, Machine, State};

use crate::vad::{rms, Recorder, RecorderSettings, RecorderStatus};
use crate::{WakeDetector, SAMPLE_RATE};

/// How long the user has to talk over the bot before it stops. Shorter
/// would stop it for a cough or a door.
const TALK_OVER_SECONDS: f32 = 0.3;
/// Time after the reply starts in which talking over it does not count yet,
/// so the echo canceller can settle on the first words.
const TALK_OVER_HOLD_SECONDS: f32 = 0.3;
/// Audio kept while the bot speaks, so the start of what the user said
/// when they talked over it is part of the recording.
const TALK_OVER_KEEP_SECONDS: f32 = 0.8;

fn samples(seconds: f32) -> usize {
    (seconds * SAMPLE_RATE as f32) as usize
}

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
    /// Whether talking over the bot interrupts it.
    talk_over: bool,
    /// Whether the bot's voice is coming out of the speakers.
    playing: bool,
    /// Samples heard since the bot started speaking.
    speaking_samples: usize,
    /// How much of the recent sound was the user talking; loud frames add,
    /// quiet ones take away, so short pauses between words do not reset it.
    talk_samples: usize,
    /// The last moments of sound while the bot speaks.
    recent: Vec<f32>,
}

impl VoiceCore {
    pub fn new(wake: Box<dyn WakeDetector>, settings: VoiceConfig, follow_up: bool) -> Self {
        let follow_up = follow_up && settings.follow_up_seconds > 0.0;
        Self {
            machine: Machine::new(follow_up),
            wake,
            talk_over: settings.talk_over,
            playing: false,
            settings,
            recorder: None,
            idle_samples: 0,
            speaking_samples: 0,
            talk_samples: 0,
            recent: Vec::new(),
        }
    }

    /// Turns interrupting by talking over the bot on or off, for example
    /// because there is no echo canceller to keep the bot from hearing
    /// itself.
    pub fn set_talk_over(&mut self, on: bool) {
        self.talk_over = on;
    }

    pub fn talk_over(&self) -> bool {
        self.talk_over
    }

    /// Tells the core whether a reply is being spoken. Talking over the
    /// bot only counts while it is; a typed question answered out loud
    /// counts too.
    pub fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
        if !self.listens_for_talk_over() {
            self.forget_talk_over();
        }
    }

    fn listens_for_talk_over(&self) -> bool {
        self.talk_over
            && self.playing
            && matches!(self.machine.state(), State::Speaking | State::Idle)
    }

    fn forget_talk_over(&mut self) {
        self.speaking_samples = 0;
        self.talk_samples = 0;
        self.recent.clear();
    }

    /// Listens for the user talking over the bot while it speaks.
    fn hear_talk_over(&mut self, frame: &[f32]) -> Option<Vec<CoreOutput>> {
        self.speaking_samples += frame.len();
        self.recent.extend_from_slice(frame);
        let keep = samples(TALK_OVER_KEEP_SECONDS);
        if self.recent.len() > keep {
            let extra = self.recent.len() - keep;
            self.recent.drain(..extra);
        }
        if self.speaking_samples < samples(TALK_OVER_HOLD_SECONDS) {
            return None;
        }
        if rms(frame) >= self.settings.talk_over_level {
            self.talk_samples += frame.len();
        } else {
            self.talk_samples = self.talk_samples.saturating_sub(frame.len());
        }
        if self.talk_samples < samples(TALK_OVER_SECONDS) {
            return None;
        }
        let heard = std::mem::take(&mut self.recent);
        let out = self.event(Event::TalkOver);
        if let Some(recorder) = self.recorder.as_mut() {
            // What the user already said starts the recording.
            recorder.push(&heard);
        }
        Some(out)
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
            // While the brain is busy or the bot talks, the wake word gets
            // through and interrupts; while it talks, so does the user
            // talking over it.
            State::Idle | State::Sleeping | State::Thinking | State::Speaking => {
                let heard = self.wake.process(frame);
                if heard {
                    return self.event(Event::WakeWord);
                }
                if self.listens_for_talk_over() {
                    if let Some(out) = self.hear_talk_over(frame) {
                        return out;
                    }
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
        if !self.listens_for_talk_over() {
            self.forget_talk_over();
        }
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

    /// A core whose bot is in the middle of a spoken reply.
    fn speaking(talk_over: bool) -> VoiceCore {
        let mut core = core(false);
        core.set_talk_over(talk_over);
        core.feed(&wake_word());
        speak(&mut core);
        core.event(Event::ReplyStarted);
        assert_eq!(core.machine().state(), State::Speaking);
        core.set_playing(true);
        core
    }

    #[test]
    fn talking_over_the_bot_stops_it_and_records_from_the_first_word() {
        let mut core = speaking(true);
        // The hold after the reply starts.
        for _ in 0..3 {
            assert!(core.feed(&quiet()).is_empty());
        }
        // 0.3 s of the user talking.
        assert!(core.feed(&loud()).is_empty());
        assert!(core.feed(&loud()).is_empty());
        assert_eq!(
            core.feed(&loud()),
            [
                CoreOutput::Effect(Effect::StopSpeaking),
                CoreOutput::Effect(Effect::StartCapture)
            ]
        );
        assert_eq!(core.machine().state(), State::Listening);

        // The words before the bot stopped are part of what was said.
        let mut out = Vec::new();
        for _ in 0..3 {
            out = core.feed(&quiet());
        }
        let Some(CoreOutput::Utterance(samples)) = out.pop() else {
            panic!("expected an utterance, got {out:?}");
        };
        let loud_samples = samples.iter().filter(|s| s.abs() > 0.2).count();
        assert_eq!(loud_samples, 3 * FRAME);
        assert_eq!(core.machine().state(), State::Thinking);
    }

    #[test]
    fn a_short_noise_or_the_first_moments_do_not_stop_the_bot() {
        let mut core = speaking(true);
        // Loud right at the start: the hold ignores it.
        for _ in 0..3 {
            assert!(core.feed(&loud()).is_empty());
        }
        // A cough, then quiet, then another: never 0.3 s in a row.
        for _ in 0..5 {
            assert!(core.feed(&loud()).is_empty());
            assert!(core.feed(&quiet()).is_empty());
        }
        assert_eq!(core.machine().state(), State::Speaking);
    }

    #[test]
    fn only_counts_while_the_voice_plays() {
        let mut quiet_bot = speaking(true);
        quiet_bot.set_playing(false);
        for _ in 0..20 {
            assert!(quiet_bot.feed(&loud()).is_empty());
        }
        assert_eq!(quiet_bot.machine().state(), State::Speaking);

        // A typed question answered out loud: the machine is idle, but the
        // voice plays.
        let mut idle = core(false);
        idle.set_playing(true);
        for _ in 0..5 {
            idle.feed(&loud());
        }
        assert_eq!(idle.machine().state(), State::Listening);
    }

    #[test]
    fn talking_over_can_be_turned_off_but_the_wake_word_still_works() {
        let mut core = speaking(false);
        for _ in 0..20 {
            assert!(core.feed(&loud()).is_empty());
        }
        assert_eq!(core.machine().state(), State::Speaking);
        assert_eq!(
            core.feed(&wake_word())[0],
            CoreOutput::Effect(Effect::StopSpeaking)
        );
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
