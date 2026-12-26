//! The voice loop's brain stem: microphone frames in, state-machine effects
//! and finished utterances out. No devices, no threads, no clocks: time is
//! counted in samples.

use alwaysbot_core::config::VoiceConfig;
use alwaysbot_core::state::{Effect, Event, Machine, State};

use crate::room::RoomVoices;
use crate::talkover::TalkOverDetector;
use crate::vad::{Recorder, RecorderSettings, RecorderStatus};
use crate::{WakeDetector, SAMPLE_RATE};

#[derive(Debug, Clone, PartialEq)]
pub enum CoreOutput {
    /// Something the front end has to do (chime, stop speaking).
    Effect(Effect),
    /// The user finished saying something; transcribe it and ask the brain.
    Utterance(Vec<f32>),
    /// The user paused briefly: what they said so far, to recognize ahead
    /// while the pause goes on, and the recorder's speech count to hand to
    /// [`VoiceCore::finish_early`].
    Paused(Vec<f32>, u64),
    /// The wake word detector heard the wake word: here is its audio, to
    /// check with speech recognition. Answer with
    /// [`VoiceCore::wake_checked`] and this number.
    CheckWake(Vec<f32>, u64),
}

/// How long a wake word check may take before the bot wakes anyway, so a
/// busy or slow speech recognition never makes it deaf.
pub const WAKE_CHECK_SECONDS: f32 = 2.5;

/// The most audio from after the wake word handed to the recording.
const AFTER_WAKE_SECONDS: f32 = 4.0;

/// A wake word waiting for its check, and the audio since it.
struct PendingWake {
    id: u64,
    after: Vec<f32>,
    waited: usize,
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
    /// Hears the user talking while the bot's voice plays.
    detector: TalkOverDetector,
    /// Print what the detector hears (`ALWAYSBOT_VOICE_DEBUG=1`).
    debug: bool,
    /// How long the next recording waits for speech, once, in place of the
    /// usual time.
    next_wait: Option<f32>,
    /// Recordings ask a voice detector, not only loudness.
    voice_detector: bool,
    /// Pause after which what was said so far is handed out, if any.
    quick_pause: Option<f32>,
    /// The speech count of the recording that ended last.
    last_mark: Option<u64>,
    /// The loudness speech has to reach to start the next recording, once,
    /// when that is above the usual `speech_level`.
    next_level: Option<f32>,
    /// Check each wake word with speech recognition before waking.
    wake_check: bool,
    pending: Option<PendingWake>,
    checks: u64,
    /// The recording was opened without the chime (the follow-up window,
    /// a listening window, going on after an unfinished request): until
    /// the user starts talking, the wake word still wakes the bot.
    quiet_window: bool,
    /// The recording running now, or the one that ended last, was asked
    /// for: the wake word or push-to-talk opened it. False for one the bot
    /// opened by itself (the follow-up window after a reply) or that
    /// talking over it started, which can be someone else in the room.
    asked: bool,
    /// Music or a video plays on this computer.
    media: bool,
    /// The surer match asked for while it does (see
    /// [`VoiceCore::set_wake_bar`]).
    wake_bar: Option<f32>,
    /// Whether the microphone picks up its singing or dialogue.
    room: RoomVoices,
}

/// The short pause after which a clearly whole request is recognized
/// ahead, while the user's full pause runs.
pub const QUICK_PAUSE_SECONDS: f32 = 0.3;

/// Whether `ALWAYSBOT_VOICE_DEBUG` asks for the talk-over readout.
fn debug_wanted() -> bool {
    std::env::var_os("ALWAYSBOT_VOICE_DEBUG").is_some_and(|v| !v.is_empty() && v != "0")
}

impl VoiceCore {
    pub fn new(wake: Box<dyn WakeDetector>, settings: VoiceConfig, follow_up: bool) -> Self {
        let follow_up = follow_up && settings.follow_up_seconds > 0.0;
        let level = settings.talk_over_level;
        Self {
            machine: Machine::new(follow_up),
            wake,
            talk_over: settings.talk_over,
            playing: false,
            settings,
            recorder: None,
            idle_samples: 0,
            detector: TalkOverDetector::new(level),
            debug: debug_wanted(),
            next_wait: None,
            voice_detector: false,
            quick_pause: None,
            last_mark: None,
            next_level: None,
            wake_check: false,
            pending: None,
            checks: 0,
            quiet_window: false,
            asked: false,
            media: false,
            wake_bar: None,
            room: RoomVoices::default(),
        }
    }

    /// Whether the last recording was asked for with the wake word or
    /// push-to-talk; false when the bot listened on its own after a reply,
    /// or someone talked over it. Going on after an unfinished request
    /// keeps what the first part was.
    pub fn asked(&self) -> bool {
        self.asked
    }

    /// Checks each wake word with speech recognition before waking (see
    /// [`CoreOutput::CheckWake`]).
    pub fn set_wake_check(&mut self, on: bool) {
        self.wake_check = on;
        if !on {
            self.pending = None;
        }
    }

    /// Whether a wake word is waiting for its check.
    pub fn checking_wake(&self) -> bool {
        self.pending.is_some()
    }

    /// The answer to [`CoreOutput::CheckWake`] number `id`: wakes with what
    /// was said since, or goes back to listening for the wake word.
    pub fn wake_checked(&mut self, id: u64, confirmed: bool) -> Vec<CoreOutput> {
        if self.pending.as_ref().is_none_or(|p| p.id != id) {
            return Vec::new();
        }
        let pending = self.pending.take().unwrap_or_else(|| unreachable!());
        if self.debug {
            eprintln!(
                "wake word check: {}",
                if confirmed {
                    "heard the name"
                } else {
                    "not the name, ignored"
                }
            );
        }
        if confirmed {
            self.wake(&pending.after)
        } else {
            Vec::new()
        }
    }

    /// Whether the recording that is running already holds speech, such
    /// as words said right after the wake word.
    pub fn speech_started(&self) -> bool {
        self.recorder.as_ref().is_some_and(Recorder::heard_speech)
    }

    /// Wakes, and hands what was said after the wake word to the recording.
    fn wake(&mut self, after: &[f32]) -> Vec<CoreOutput> {
        let out = self.event(Event::WakeWord);
        let keep = (AFTER_WAKE_SECONDS * SAMPLE_RATE as f32) as usize;
        let mut after = &after[after.len().saturating_sub(keep)..];
        if let Some(pause) = self.pause_after_wake_word(after) {
            // Only the end of the wake word was heard, then a pause: the
            // request has not started. Counted as speech, that end would
            // start the recording and the pause would end it before the
            // request came.
            after = &after[pause..];
        }
        let talking = self.talking(after);
        if let Some(recorder) = self.recorder.as_mut() {
            if talking {
                recorder.begin_with_speech(after);
            } else {
                for chunk in after.chunks(1600) {
                    recorder.push(chunk);
                }
            }
        }
        out
    }

    /// Where the pause starts in `after` (the audio from the end of the
    /// wake word on) when it opens with a little voice, the end of the wake
    /// word itself, and then a pause of a third of a second or more. `None`
    /// when the user goes straight on talking.
    fn pause_after_wake_word(&self, after: &[f32]) -> Option<usize> {
        const CHUNK: usize = 1600; // 0.1 s
        let voiced: Vec<bool> = if self.voice_detector {
            let mut detector = crate::vad::VoiceDetector::default();
            after
                .chunks(CHUNK)
                .map(|chunk| detector.push(chunk) >= 0.5)
                .collect()
        } else {
            after
                .chunks(CHUNK)
                .map(|chunk| crate::vad::rms(chunk) >= self.settings.speech_level)
                .collect()
        };
        // The end of the wake word: voice within the first half second.
        let first = voiced.iter().position(|v| *v)?;
        if first >= 5 {
            return None;
        }
        // The first pause after it, if it starts within that half second.
        let pause = (first..voiced.len().min(6))
            .find(|&at| voiced.len() >= at + 3 && voiced[at..at + 3].iter().all(|v| !v))?;
        Some(pause * CHUNK)
    }

    /// Whether `audio` holds the user talking: a voice to the voice
    /// detector, or loud enough when recordings go by loudness alone.
    fn talking(&self, audio: &[f32]) -> bool {
        if audio.len() < 1600 {
            return false;
        }
        if self.voice_detector {
            let mut detector = crate::vad::VoiceDetector::default();
            let voiced = audio
                .chunks(256)
                .filter(|chunk| detector.push(chunk) >= 0.5)
                .count();
            // A tenth of a second of voice, past the detector's first
            // guesses.
            voiced >= 6
        } else {
            audio
                .chunks(1600)
                .any(|chunk| crate::vad::rms(chunk) >= self.settings.speech_level)
        }
    }

    /// Recordings ask a neural voice detector whether sound is a voice, so
    /// noise neither starts nor prolongs them. Off for tests that feed
    /// made-up sound.
    pub fn set_voice_detector(&mut self, on: bool) {
        self.voice_detector = on;
    }

    /// Hands out what was said after a short pause
    /// ([`CoreOutput::Paused`]); `None` turns it off.
    pub fn set_quick_pause(&mut self, seconds: Option<f32>) {
        self.quick_pause = seconds;
    }

    /// Ends the recording now, as if the full pause had passed, when the
    /// user has not gone on talking since the short pause `mark` came from.
    pub fn finish_early(&mut self, mark: u64) -> Vec<CoreOutput> {
        if self.machine.state() != State::Listening {
            return Vec::new();
        }
        let Some(recorder) = self.recorder.as_mut() else {
            return Vec::new();
        };
        if recorder.speech_frames() != mark {
            return Vec::new();
        }
        let Some(samples) = recorder.finish() else {
            return Vec::new();
        };
        self.last_mark = Some(mark);
        let mut out = self.event(Event::SpeechCaptured);
        out.push(CoreOutput::Utterance(samples));
        out
    }

    /// The speech count ([`crate::Recorder::speech_frames`]) of the
    /// recording that ended last.
    pub fn last_mark(&self) -> Option<u64> {
        self.last_mark
    }

    /// The speech count of the recording running now: when it is the one a
    /// short pause came with, the user has not gone on since.
    pub fn current_mark(&self) -> Option<u64> {
        self.recorder.as_ref().map(Recorder::speech_frames)
    }

    /// The voice settings the core works with.
    pub fn settings(&self) -> &VoiceConfig {
        &self.settings
    }

    /// Prints what the detector hears twice a second, for tuning.
    pub fn set_debug(&mut self, on: bool) {
        self.debug = on;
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

    /// Tells the core whether the bot's voice is playing. Talking over the
    /// bot only counts while it is: also while the rest of a spoken reply
    /// is still coming from the brain, and for a typed question answered
    /// out loud.
    pub fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
        if !self.listens_for_talk_over() {
            self.forget_talk_over();
        }
    }

    fn listens_for_talk_over(&self) -> bool {
        self.talk_over
            && self.playing
            && matches!(
                self.machine.state(),
                State::Speaking | State::Thinking | State::Idle
            )
    }

    fn forget_talk_over(&mut self) {
        self.detector.reset();
    }

    /// Listens for the user talking over the bot while it speaks.
    fn hear_talk_over(&mut self, frame: &[f32]) -> Option<Vec<CoreOutput>> {
        let heard = self.detector.push(frame);
        if self.debug {
            if let Some(report) = self.detector.report() {
                eprintln!(
                    "talk-over: loudest {:.3}, echo left {:.3}, needs {:.3}, talking {:.1} s of 0.3",
                    report.peak, report.leftover, report.threshold, report.talk_seconds
                );
            }
        }
        let heard = heard?;
        if self.debug {
            eprintln!("talk-over: heard you, stopping");
        }
        let out = self.event(Event::TalkOver);
        self.asked = false;
        if let Some(recorder) = self.recorder.as_mut() {
            // What the user already said starts the recording.
            recorder.push(&heard);
        }
        Some(out)
    }

    pub fn machine(&self) -> &Machine {
        &self.machine
    }

    /// The surer match the wake word needs while music or a video can be
    /// heard in the microphone (see [`WakeDetector::set_bar`]); `None` for
    /// the usual threshold. With headphones on nothing of it reaches the
    /// microphone, and the threshold stays as it is.
    pub fn set_wake_bar(&mut self, bar: Option<f32>) {
        self.wake_bar = bar;
        self.sync_wake_bar();
    }

    /// Tells the core whether music or a video plays, so it listens for
    /// whether the microphone picks it up. What was found last is kept when
    /// it stops, for a player that is only paused.
    pub fn set_media_playing(&mut self, on: bool) {
        self.media = on;
        self.sync_wake_bar();
    }

    /// Whether music or a video plays and its singing or dialogue reaches
    /// the microphone: from speakers, not from headphones.
    pub fn hears_media(&self) -> bool {
        self.media && self.room.voices()
    }

    fn sync_wake_bar(&mut self) {
        let bar = self.wake_bar.filter(|_| self.hears_media());
        self.wake.set_bar(bar);
    }

    /// As if singing had been in the room for a while, for tests.
    #[cfg(test)]
    pub fn room_hears_voices(&mut self) {
        self.room.fill();
        self.sync_wake_bar();
    }

    /// Follows what the microphone picks up while music or a video plays.
    fn hear_room(&mut self, frame: &[f32]) {
        if !self.media || !self.room.push(frame) {
            return;
        }
        if self.debug {
            eprintln!(
                "media: {}",
                if self.room.voices() {
                    "the microphone hears it, harder to wake"
                } else {
                    "the microphone does not hear it"
                }
            );
        }
        self.sync_wake_bar();
    }

    /// Feeds the next microphone frame.
    pub fn feed(&mut self, frame: &[f32]) -> Vec<CoreOutput> {
        match self.machine.state() {
            State::Listening => {
                // A quiet window only starts a recording on speech as loud
                // as talking over the bot, which a wake word said from
                // across the room may not reach: the wake word is heard
                // there as it is when idle, and starts over with the chime.
                let waiting = self
                    .recorder
                    .as_ref()
                    .is_some_and(|recorder| !recorder.heard_speech());
                if self.quiet_window && waiting && self.wake.process(frame) {
                    if self.debug {
                        eprintln!("wake word during the listening window: starting over");
                    }
                    let mut out = self.event(Event::Cancel);
                    out.extend(self.woke());
                    return out;
                }
                let Some(recorder) = self.recorder.as_mut() else {
                    return Vec::new();
                };
                match recorder.push(frame) {
                    RecorderStatus::Recording => match recorder.take_quick() {
                        Some((samples, mark)) => vec![CoreOutput::Paused(samples, mark)],
                        None => Vec::new(),
                    },
                    RecorderStatus::Silence => self.event(Event::SilenceTimeout),
                    RecorderStatus::Done(samples) => {
                        self.last_mark = Some(recorder.speech_frames());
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
                // Not while the user is answered: the music is paused then,
                // and the voice in the room is the bot's.
                if matches!(self.machine.state(), State::Idle | State::Sleeping) {
                    self.hear_room(frame);
                }
                if let Some(pending) = self.pending.as_mut() {
                    pending.after.extend_from_slice(frame);
                    pending.waited += frame.len();
                    if pending.waited as f32 >= WAKE_CHECK_SECONDS * SAMPLE_RATE as f32 {
                        if self.debug {
                            eprintln!("wake word check: too slow, waking anyway");
                        }
                        let id = pending.id;
                        let out = self.wake_checked(id, true);
                        // Its name was never heard: what is said next is
                        // checked like talk heard without the wake word.
                        self.asked = false;
                        return out;
                    }
                    return Vec::new();
                }
                if self.wake.process(frame) {
                    return self.woke();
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

    /// The wake word was just heard: checks it first when asked to, or
    /// wakes.
    fn woke(&mut self) -> Vec<CoreOutput> {
        match self.wake.take_heard() {
            Some(heard) if self.wake_check && !heard.word.is_empty() => {
                self.checks += 1;
                self.pending = Some(PendingWake {
                    id: self.checks,
                    after: heard.after,
                    waited: 0,
                });
                vec![CoreOutput::CheckWake(heard.word, self.checks)]
            }
            Some(heard) => self.wake(&heard.after),
            None => self.event(Event::WakeWord),
        }
    }

    /// Applies an event from outside the microphone: push-to-talk, the brain
    /// starting or finishing its reply, a cancel.
    pub fn event(&mut self, event: Event) -> Vec<CoreOutput> {
        // Anything else that happens settles a wake word waiting for its
        // check: push-to-talk listens anyway, a cancel means no.
        self.pending = None;
        let effects = self.machine.on(event);
        self.idle_samples = 0;
        if effects.contains(&Effect::StartCapture) {
            match event {
                Event::WakeWord | Event::PushToTalk => self.asked = true,
                Event::ReplyFinished => self.asked = false,
                _ => {}
            }
        }
        // After the bot's own reply the user gets a shorter window to go on.
        let follow_up = event == Event::ReplyFinished;
        self.apply(effects, follow_up)
    }

    /// Goes on recording after an utterance that sounded unfinished: back
    /// to listening, without the chime, waiting `wait_seconds` for the
    /// user to go on.
    pub fn listen_on(&mut self, wait_seconds: f32) -> Vec<CoreOutput> {
        if self.machine.state() != State::Thinking {
            return Vec::new();
        }
        self.next_wait = Some(wait_seconds);
        let out = self.event(Event::TalkOver);
        self.next_wait = None;
        out
    }

    /// Opens a listening window right after the bot's voice stopped, so
    /// the user can go on without the wake word: quietly (no chime), waiting
    /// `wait_seconds` for speech before going back to the wake word. Only
    /// from idle, and never under do-not-disturb or with the microphone
    /// off. Speech has to be as loud as talking over the bot would need
    /// (the talk-over detector's bar, which follows the echo left over), so
    /// the tail of the bot's own voice does not start a recording.
    pub fn listen_window(&mut self, wait_seconds: f32) -> Vec<CoreOutput> {
        if self.machine.state() != State::Idle {
            return Vec::new();
        }
        self.next_wait = Some(wait_seconds);
        self.next_level = Some(self.detector.threshold());
        let out = self.event(Event::TalkOver);
        self.next_wait = None;
        self.next_level = None;
        if !out.is_empty() {
            self.asked = false;
        }
        out
    }

    pub fn set_dnd(&mut self, on: bool) -> Vec<CoreOutput> {
        self.pending = None;
        if self.machine.dnd() == on {
            return Vec::new();
        }
        let effects = self.machine.set_dnd(on);
        self.apply(effects, false)
    }

    pub fn set_mic_off(&mut self, off: bool) -> Vec<CoreOutput> {
        self.pending = None;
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
                    self.quiet_window = !effects.contains(&Effect::Chime);
                    let wait_seconds = if let Some(wait) = self.next_wait.take() {
                        wait
                    } else if follow_up {
                        self.settings.follow_up_seconds
                    } else {
                        self.settings.wait_seconds
                    };
                    let speech_level = self
                        .next_level
                        .take()
                        .map_or(self.settings.speech_level, |level| {
                            level.max(self.settings.speech_level)
                        });
                    let settings = RecorderSettings {
                        speech_level,
                        silence_seconds: self.settings.silence_seconds,
                        max_seconds: self.settings.max_listen_seconds,
                        wait_seconds,
                    };
                    let mut recorder = if self.voice_detector {
                        Recorder::listening(settings)
                    } else {
                        Recorder::new(settings)
                    };
                    if let Some(seconds) = self.quick_pause {
                        recorder.set_quick_pause(seconds);
                    }
                    self.recorder = Some(recorder);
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

    /// Keeps the bar it was given last.
    struct BarWake(std::sync::Arc<std::sync::Mutex<Option<f32>>>);

    impl WakeDetector for BarWake {
        fn process(&mut self, _: &[f32]) -> bool {
            false
        }

        fn set_bar(&mut self, bar: Option<f32>) {
            *self.0.lock().unwrap() = bar;
        }
    }

    #[test]
    fn music_only_makes_waking_harder_when_the_microphone_hears_it() {
        let bar = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut core = VoiceCore::new(
            Box::new(BarWake(bar.clone())),
            VoiceConfig::default(),
            false,
        );
        let now = || *bar.lock().unwrap();
        // Music in headphones: a quiet microphone.
        core.set_media_playing(true);
        core.set_wake_bar(Some(0.65));
        for _ in 0..300 {
            core.feed(&quiet());
        }
        assert_eq!(now(), None);
        // From speakers, with singing.
        core.room_hears_voices();
        assert_eq!(now(), Some(0.65));
        // Headphones plugged in: back to the threshold within 20 seconds.
        for _ in 0..200 {
            core.feed(&quiet());
        }
        assert_eq!(now(), None);
        // Nothing plays: never raised.
        core.room_hears_voices();
        core.set_media_playing(false);
        assert_eq!(now(), None);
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

    /// Like [`MarkerWake`], and keeps what it heard: the marked frame as
    /// the word and loud speech as what came after it.
    struct KeepingWake {
        heard: Option<crate::WakeHeard>,
    }

    impl WakeDetector for KeepingWake {
        fn process(&mut self, samples: &[f32]) -> bool {
            let found = samples.first() == Some(&9.0);
            if found {
                self.heard = Some(crate::WakeHeard {
                    word: samples.to_vec(),
                    after: [loud(), loud(), loud()].concat(),
                    score: 0.7,
                });
            }
            found
        }

        fn take_heard(&mut self) -> Option<crate::WakeHeard> {
            self.heard.take()
        }
    }

    fn keeping_core(check: bool) -> VoiceCore {
        let settings = VoiceConfig {
            silence_seconds: 0.3,
            wait_seconds: 1.0,
            ..VoiceConfig::default()
        };
        let mut core = VoiceCore::new(Box::new(KeepingWake { heard: None }), settings, false);
        core.set_wake_check(check);
        core
    }

    #[test]
    fn words_said_right_after_the_wake_word_start_the_recording() {
        let mut core = keeping_core(false);
        assert_eq!(
            core.feed(&wake_word()),
            [
                CoreOutput::Effect(Effect::Chime),
                CoreOutput::Effect(Effect::StartCapture)
            ]
        );
        assert!(core.speech_started());
        for _ in 0..2 {
            assert!(core.feed(&loud()).is_empty());
        }
        let mut out = Vec::new();
        for _ in 0..4 {
            out = core.feed(&quiet());
            if !out.is_empty() {
                break;
            }
        }
        match out.pop() {
            // Three frames from before the chime plus two after.
            Some(CoreOutput::Utterance(samples)) => assert!(samples.len() >= 5 * FRAME),
            other => panic!("expected an utterance, got {other:?}"),
        }
    }

    #[test]
    fn a_checked_wake_word_wakes_with_what_was_said_meanwhile() {
        let mut core = keeping_core(true);
        let out = core.feed(&wake_word());
        let id = match out.as_slice() {
            [CoreOutput::CheckWake(word, id)] => {
                assert_eq!(word[0], 9.0);
                *id
            }
            other => panic!("expected a check, got {other:?}"),
        };
        assert!(core.checking_wake());
        assert_eq!(core.machine().state(), State::Idle);
        // The user goes on talking while the check runs.
        assert!(core.feed(&loud()).is_empty());
        assert_eq!(
            core.wake_checked(id, true),
            [
                CoreOutput::Effect(Effect::Chime),
                CoreOutput::Effect(Effect::StartCapture)
            ]
        );
        assert_eq!(core.machine().state(), State::Listening);
        assert!(core.speech_started());
    }

    #[test]
    fn a_wake_word_that_fails_its_check_is_ignored() {
        let mut core = keeping_core(true);
        let id = match core.feed(&wake_word()).as_slice() {
            [CoreOutput::CheckWake(_, id)] => *id,
            other => panic!("expected a check, got {other:?}"),
        };
        assert!(core.wake_checked(id, false).is_empty());
        assert!(!core.checking_wake());
        assert_eq!(core.machine().state(), State::Idle);
        // A late answer for an old check changes nothing.
        assert!(core.wake_checked(id, true).is_empty());
        // And the wake word works again.
        assert!(matches!(
            core.feed(&wake_word()).as_slice(),
            [CoreOutput::CheckWake(..)]
        ));
    }

    #[test]
    fn a_slow_check_wakes_anyway() {
        let mut core = keeping_core(true);
        core.feed(&wake_word());
        let frames = (WAKE_CHECK_SECONDS * SAMPLE_RATE as f32) as usize / FRAME;
        for _ in 0..frames - 1 {
            assert!(core.feed(&quiet()).is_empty());
        }
        assert_eq!(
            core.feed(&quiet()),
            [
                CoreOutput::Effect(Effect::Chime),
                CoreOutput::Effect(Effect::StartCapture)
            ]
        );
        // Unconfirmed, so what follows is not taken as asked for.
        assert!(!core.asked());
    }

    #[test]
    fn a_confirmed_wake_word_counts_as_asked() {
        let mut core = keeping_core(true);
        let id = match core.feed(&wake_word()).as_slice() {
            [CoreOutput::CheckWake(_, id)] => *id,
            other => panic!("{other:?}"),
        };
        core.wake_checked(id, true);
        assert!(core.asked());
    }

    #[test]
    fn push_to_talk_during_a_check_just_listens() {
        let mut core = keeping_core(true);
        core.feed(&wake_word());
        core.event(Event::PushToTalk);
        assert!(!core.checking_wake());
        assert_eq!(core.machine().state(), State::Listening);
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
    fn the_wake_word_still_wakes_during_the_follow_up_window() {
        let mut core = core(true);
        core.feed(&wake_word());
        speak(&mut core);
        core.event(Event::ReplyStarted);
        core.event(Event::ReplyFinished);
        assert_eq!(core.machine().state(), State::Listening);
        assert!(core.feed(&quiet()).is_empty());
        // Said before the window gave up: starts over, with the chime.
        assert_eq!(
            core.feed(&wake_word()),
            [
                CoreOutput::Effect(Effect::StopCapture),
                CoreOutput::Effect(Effect::Chime),
                CoreOutput::Effect(Effect::StartCapture)
            ]
        );
        assert_eq!(core.machine().state(), State::Listening);
        // A recording that the chime opened does not start over on it.
        for _ in 0..3 {
            assert!(core.feed(&quiet()).is_empty());
        }
        assert!(core
            .feed(&wake_word())
            .iter()
            .all(|out| !matches!(out, CoreOutput::Effect(Effect::Chime))));
    }

    #[test]
    fn only_the_wake_word_and_push_to_talk_count_as_asked() {
        let mut core = core(false);
        core.feed(&wake_word());
        assert!(core.asked());
        speak(&mut core);
        core.event(Event::ReplyStarted);
        core.event(Event::ReplyFinished);
        // The bot opens the window itself: whoever talks may not mean it.
        core.listen_window(0.5);
        assert!(!core.asked());
        speak(&mut core);
        // Going on after an unfinished part keeps how the part came.
        core.listen_on(0.5);
        assert!(!core.asked());
        core.event(Event::Cancel);
        core.event(Event::PushToTalk);
        assert!(core.asked());
        // The wake word during a follow-up window counts as asked.
        let mut core = core_with_follow_up();
        assert!(!core.asked());
        assert_eq!(core.machine().state(), State::Listening);
        core.feed(&wake_word());
        assert!(core.asked());
    }

    /// A core in the follow-up window after a spoken reply.
    fn core_with_follow_up() -> VoiceCore {
        let mut core = core(true);
        core.feed(&wake_word());
        speak(&mut core);
        core.event(Event::ReplyStarted);
        core.event(Event::ReplyFinished);
        core
    }

    #[test]
    fn a_listening_window_waits_quietly_and_gives_up() {
        let mut core = core(false);
        core.feed(&wake_word());
        speak(&mut core);
        core.event(Event::ReplyStarted);
        assert!(core.event(Event::ReplyFinished).is_empty());
        assert_eq!(core.machine().state(), State::Idle);
        // No chime: it would land in the recording.
        assert_eq!(
            core.listen_window(0.5),
            [
                CoreOutput::Effect(Effect::StopSpeaking),
                CoreOutput::Effect(Effect::StartCapture)
            ]
        );
        assert_eq!(core.machine().state(), State::Listening);
        for _ in 0..4 {
            assert!(core.feed(&quiet()).is_empty());
        }
        assert_eq!(
            core.feed(&quiet()),
            [CoreOutput::Effect(Effect::StopCapture)]
        );
        assert_eq!(core.machine().state(), State::Idle);

        // Speech in the window is an utterance like any other.
        core.listen_window(0.5);
        assert!(!speak(&mut core).is_empty());
        assert_eq!(core.machine().state(), State::Thinking);
    }

    #[test]
    fn no_listening_window_under_do_not_disturb_muted_or_busy() {
        let mut core = core(false);
        core.set_dnd(true);
        assert!(core.listen_window(0.5).is_empty());
        core.set_dnd(false);
        core.set_mic_off(true);
        assert!(core.listen_window(0.5).is_empty());
        core.set_mic_off(false);
        core.event(Event::PushToTalk);
        assert!(core.listen_window(0.5).is_empty());
        assert_eq!(core.machine().state(), State::Listening);
    }

    #[test]
    fn the_window_needs_speech_as_loud_as_talking_over() {
        // A room where talking over the bot needs 0.2 (`echo-test`).
        let settings = VoiceConfig {
            silence_seconds: 0.3,
            wait_seconds: 1.0,
            talk_over_level: 0.2,
            ..VoiceConfig::default()
        };
        let mut core = VoiceCore::new(Box::new(MarkerWake), settings, false);
        core.listen_window(0.5);
        // Echo of the bot's voice at 0.1 does not start a recording.
        for _ in 0..4 {
            assert!(core.feed(&vec![0.1; FRAME]).is_empty());
        }
        assert_eq!(
            core.feed(&vec![0.1; FRAME]),
            [CoreOutput::Effect(Effect::StopCapture)]
        );
        // After the talk key the usual bar holds: 0.1 is speech.
        core.event(Event::PushToTalk);
        for _ in 0..5 {
            assert!(core.feed(&vec![0.1; FRAME]).is_empty());
        }
        let out = (0..3).flat_map(|_| core.feed(&quiet())).collect::<Vec<_>>();
        assert!(
            matches!(out.last(), Some(CoreOutput::Utterance(_))),
            "{out:?}"
        );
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
    fn the_wake_word_s_own_end_and_a_pause_do_not_start_the_request() {
        let core = core(false);
        // The end of the word, then a pause: the request has not begun.
        let tail: Vec<f32> = [loud(), loud(), quiet(), quiet(), quiet(), quiet()].concat();
        assert_eq!(core.pause_after_wake_word(&tail), Some(2 * FRAME));
        // Straight on talking, in one breath.
        let on: Vec<f32> = [loud(), loud(), loud(), quiet(), loud(), loud()].concat();
        assert_eq!(core.pause_after_wake_word(&on), None);
        // Quiet from the start: nothing to take off.
        let silent: Vec<f32> = [quiet(), quiet(), quiet(), quiet()].concat();
        assert_eq!(core.pause_after_wake_word(&silent), None);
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
        for _ in 0..3 {
            idle.feed(&quiet());
        }
        for _ in 0..3 {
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
