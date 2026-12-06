//! The interaction state machine.
//!
//! Front ends (voice loop, window, tray) feed [`Event`]s in and carry out the
//! returned [`Effect`]s. Do-not-disturb and mic-off are flags on the machine,
//! so every front end gets the same rules.

use crate::mood::Mood;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Waiting for the wake word.
    Idle,
    /// Recording what the user says.
    Listening,
    /// Waiting for the brain.
    Thinking,
    /// Delivering a reply.
    Speaking,
    /// Idle for a long time; still wakes on the wake word.
    Sleeping,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// The wake word was heard.
    WakeWord,
    /// The user asked to talk by hand (double-click, hotkey, tray).
    PushToTalk,
    /// The user started talking while the bot's voice was playing. That
    /// can be while the rest of the reply is still coming (thinking), or
    /// the answer to a typed question (idle).
    TalkOver,
    /// The user finished an utterance and it was transcribed.
    SpeechCaptured,
    /// Nothing was said while listening.
    SilenceTimeout,
    /// The brain produced the first part of its reply.
    ReplyStarted,
    /// The reply has been fully delivered.
    ReplyFinished,
    /// The brain failed.
    ReplyFailed,
    /// Nothing happened for the configured idle period.
    IdleTimeout,
    /// The user cancelled whatever is going on.
    Cancel,
    /// The user clicked the bot or typed to it: a sleeping bot wakes up.
    Touched,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Play the short "I'm listening" sound.
    Chime,
    /// Start recording the user's speech.
    StartCapture,
    /// Stop recording.
    StopCapture,
    /// Cut off speech that is playing.
    StopSpeaking,
}

#[derive(Debug, Clone)]
pub struct Machine {
    state: State,
    dnd: bool,
    mic_off: bool,
    follow_up: bool,
}

impl Machine {
    /// `follow_up` keeps listening after each reply so the user can continue
    /// without repeating the wake word.
    pub fn new(follow_up: bool) -> Self {
        Self {
            state: State::Idle,
            dnd: false,
            mic_off: false,
            follow_up,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn dnd(&self) -> bool {
        self.dnd
    }

    pub fn mic_off(&self) -> bool {
        self.mic_off
    }

    /// Turns do-not-disturb on or off. While it is on the wake word is ignored
    /// and replies are not spoken; push-to-talk still works.
    pub fn set_dnd(&mut self, on: bool) -> Vec<Effect> {
        self.dnd = on;
        if on && self.state == State::Speaking {
            return vec![Effect::StopSpeaking];
        }
        Vec::new()
    }

    /// Turns the microphone off or on. While it is off nothing is captured.
    pub fn set_mic_off(&mut self, off: bool) -> Vec<Effect> {
        self.mic_off = off;
        if off && self.state == State::Listening {
            self.state = State::Idle;
            return vec![Effect::StopCapture];
        }
        Vec::new()
    }

    /// Whether replies may be spoken aloud right now.
    pub fn may_speak(&self) -> bool {
        !self.dnd
    }

    /// The expression the state itself calls for, if any. A reply's own mood
    /// applies while speaking.
    pub fn mood(&self) -> Option<Mood> {
        match self.state {
            State::Listening => Some(Mood::Listening),
            State::Thinking => Some(Mood::Thinking),
            State::Sleeping => Some(Mood::Asleep),
            State::Idle if self.dnd => Some(Mood::Sleepy),
            State::Idle | State::Speaking => None,
        }
    }

    /// Applies an event and returns what the front end has to do.
    pub fn on(&mut self, event: Event) -> Vec<Effect> {
        use Event as E;
        use State as S;

        match (self.state, event) {
            (_, E::WakeWord) if self.dnd || self.mic_off => Vec::new(),
            (_, E::PushToTalk) if self.mic_off => Vec::new(),

            (S::Idle | S::Sleeping, E::WakeWord | E::PushToTalk) => {
                self.state = S::Listening;
                vec![Effect::Chime, Effect::StartCapture]
            }
            // Barge-in: talking over the bot interrupts it, also while the
            // reply is still being worked out. The front end drops that
            // reply when it sees the bot listening again.
            (S::Thinking | S::Speaking, E::WakeWord | E::PushToTalk) => {
                self.state = S::Listening;
                vec![Effect::StopSpeaking, Effect::Chime, Effect::StartCapture]
            }

            // Talking over the bot: it stops and records what the user is
            // already saying. No chime, it would land in the recording.
            (S::Speaking | S::Thinking | S::Idle, E::TalkOver) if !self.dnd && !self.mic_off => {
                self.state = S::Listening;
                vec![Effect::StopSpeaking, Effect::StartCapture]
            }

            (S::Listening, E::SpeechCaptured) => {
                self.state = S::Thinking;
                vec![Effect::StopCapture]
            }
            (S::Listening, E::SilenceTimeout) => {
                self.state = S::Idle;
                vec![Effect::StopCapture]
            }

            (S::Thinking, E::ReplyStarted) => {
                self.state = S::Speaking;
                Vec::new()
            }
            (S::Thinking | S::Speaking, E::ReplyFinished) => {
                if self.follow_up && !self.dnd && !self.mic_off {
                    self.state = S::Listening;
                    vec![Effect::StartCapture]
                } else {
                    self.state = S::Idle;
                    Vec::new()
                }
            }
            (S::Thinking | S::Speaking, E::ReplyFailed) => {
                self.state = S::Idle;
                Vec::new()
            }

            (S::Idle, E::IdleTimeout) => {
                self.state = S::Sleeping;
                Vec::new()
            }
            (S::Sleeping, E::Touched) => {
                self.state = S::Idle;
                Vec::new()
            }

            (S::Listening, E::Cancel) => {
                self.state = S::Idle;
                vec![Effect::StopCapture]
            }
            (S::Speaking, E::Cancel) => {
                self.state = S::Idle;
                vec![Effect::StopSpeaking]
            }
            (S::Thinking, E::Cancel) => {
                self.state = S::Idle;
                Vec::new()
            }

            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wake_word_interrupts_thinking_and_speaking() {
        for started in [false, true] {
            let mut m = Machine::new(false);
            m.on(Event::PushToTalk);
            m.on(Event::SpeechCaptured);
            if started {
                m.on(Event::ReplyStarted);
            }
            assert_eq!(
                m.on(Event::WakeWord),
                vec![Effect::StopSpeaking, Effect::Chime, Effect::StartCapture]
            );
            assert_eq!(m.state(), State::Listening);
        }
    }

    #[test]
    fn talking_over_the_bot_stops_it_but_not_while_listening() {
        let mut m = Machine::new(false);
        m.on(Event::PushToTalk);
        assert!(m.on(Event::TalkOver).is_empty());
        assert_eq!(m.state(), State::Listening);
        m.on(Event::SpeechCaptured);
        // The first sentences play while the rest of the reply is coming.
        assert_eq!(
            m.on(Event::TalkOver),
            [Effect::StopSpeaking, Effect::StartCapture]
        );
        assert_eq!(m.state(), State::Listening);
        m.on(Event::SpeechCaptured);
        m.on(Event::ReplyStarted);
        assert_eq!(
            m.on(Event::TalkOver),
            [Effect::StopSpeaking, Effect::StartCapture]
        );
        assert_eq!(m.state(), State::Listening);

        let mut m = Machine::new(false);
        m.on(Event::PushToTalk);
        m.on(Event::SpeechCaptured);
        m.on(Event::ReplyStarted);
        m.set_mic_off(true);
        assert!(m.on(Event::TalkOver).is_empty());
        assert_eq!(m.state(), State::Speaking);
    }

    #[test]
    fn full_turn_with_follow_up() {
        let mut m = Machine::new(true);
        assert_eq!(m.on(Event::WakeWord), [Effect::Chime, Effect::StartCapture]);
        assert_eq!(m.on(Event::SpeechCaptured), [Effect::StopCapture]);
        assert_eq!(m.state(), State::Thinking);
        m.on(Event::ReplyStarted);
        assert_eq!(m.state(), State::Speaking);
        assert_eq!(m.on(Event::ReplyFinished), [Effect::StartCapture]);
        assert_eq!(m.state(), State::Listening);
        m.on(Event::SilenceTimeout);
        assert_eq!(m.state(), State::Idle);
    }

    #[test]
    fn dnd_ignores_wake_word_but_allows_push_to_talk() {
        let mut m = Machine::new(true);
        m.set_dnd(true);
        assert!(m.on(Event::WakeWord).is_empty());
        assert_eq!(m.state(), State::Idle);
        assert!(!m.may_speak());

        m.on(Event::PushToTalk);
        assert_eq!(m.state(), State::Listening);
        m.on(Event::SpeechCaptured);
        m.on(Event::ReplyStarted);
        // No follow-up window while do-not-disturb is on.
        assert!(m.on(Event::ReplyFinished).is_empty());
        assert_eq!(m.state(), State::Idle);
    }

    #[test]
    fn turning_dnd_on_cuts_speech() {
        let mut m = Machine::new(false);
        m.on(Event::WakeWord);
        m.on(Event::SpeechCaptured);
        m.on(Event::ReplyStarted);
        assert_eq!(m.set_dnd(true), [Effect::StopSpeaking]);
    }

    #[test]
    fn mic_off_blocks_all_capture() {
        let mut m = Machine::new(true);
        m.on(Event::WakeWord);
        assert_eq!(m.set_mic_off(true), [Effect::StopCapture]);
        assert_eq!(m.state(), State::Idle);
        assert!(m.on(Event::WakeWord).is_empty());
        assert!(m.on(Event::PushToTalk).is_empty());
    }

    #[test]
    fn barge_in_interrupts_speech() {
        let mut m = Machine::new(false);
        m.on(Event::WakeWord);
        m.on(Event::SpeechCaptured);
        m.on(Event::ReplyStarted);
        assert_eq!(
            m.on(Event::WakeWord),
            [Effect::StopSpeaking, Effect::Chime, Effect::StartCapture]
        );
    }

    #[test]
    fn sleeps_when_idle_and_wakes_again() {
        let mut m = Machine::new(false);
        m.on(Event::IdleTimeout);
        assert_eq!(m.state(), State::Sleeping);
        assert_eq!(m.mood(), Some(Mood::Asleep));
        m.on(Event::WakeWord);
        assert_eq!(m.state(), State::Listening);
    }

    #[test]
    fn a_touch_wakes_a_sleeping_bot_and_nothing_else() {
        let mut m = Machine::new(false);
        m.on(Event::IdleTimeout);
        assert!(m.on(Event::Touched).is_empty());
        assert_eq!(m.state(), State::Idle);
        m.on(Event::WakeWord);
        assert!(m.on(Event::Touched).is_empty());
        assert_eq!(m.state(), State::Listening);
    }
}
