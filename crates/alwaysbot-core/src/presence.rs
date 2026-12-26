//! How the bot comes across from moment to moment: which mood its face
//! shows, whether its mouth moves, when it gets drowsy. Every face, in the
//! terminal or in a window, keeps one [`Presence`] and draws what it says.
//!
//! Time is counted in ticks. A front end calls [`Presence::tick`]
//! [`TICKS_PER_SECOND`] times a second.

use crate::face::{Pose, TRICK_TICKS};
use crate::media_looks;
use crate::mood::{Mood, Trick};
use crate::reply::ReplyEvent;
use crate::state::State;

pub const TICKS_PER_SECOND: u64 = 10;
/// How long a reply's mood stays on the face after the reply.
pub const MOOD_TICKS: u32 = 8 * TICKS_PER_SECOND as u32;
/// Left alone, the bot gets drowsy and then nods off.
pub const SLEEPY_AFTER: u64 = 2 * 60 * TICKS_PER_SECOND;
pub const ASLEEP_AFTER: u64 = 5 * 60 * TICKS_PER_SECOND;
/// How long the bot looks startled when it is woken.
const STARTLE_TICKS: u32 = 8;

/// During music the face sways along this long, once in this long; during
/// a video it moves (reaches for the popcorn) this long, once in this long.
/// It rests in between, so a window nobody looks at draws little.
const SWAY_TICKS: (u64, u64) = (7 * TICKS_PER_SECOND, 24 * TICKS_PER_SECOND);
const MUNCH_TICKS: (u64, u64) = (4 * TICKS_PER_SECOND, 16 * TICKS_PER_SECOND);

/// How a face joins in with what plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Joining {
    /// "music" or "video", as in [`crate::media_looks`].
    pub what: &'static str,
    /// Whether it moves right now.
    pub moves: bool,
}

/// What the bot is busy with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Activity {
    #[default]
    Idle,
    /// A question was asked and no answer has arrived yet.
    Thinking,
    /// An answer is coming in.
    Speaking,
}

/// What a face shows about the voice side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceView {
    pub state: State,
    /// The microphone is off and replies are not spoken.
    pub muted: bool,
    /// Whether replies are spoken at the moment (not muted, no do-not-disturb).
    pub speaks: bool,
    /// Whether the bot is saying something right now.
    pub speaking: bool,
}

#[derive(Debug, Clone)]
pub struct Presence {
    activity: Activity,
    reply_mood: Mood,
    mood_ticks: u32,
    talk_ticks: u32,
    startle_ticks: u32,
    trick: Option<(Trick, u32)>,
    dnd: bool,
    composing: bool,
    voice: Option<VoiceView>,
    /// What plays that the face may join in with, and since which tick.
    media: Option<(&'static str, u64)>,
    idle_ticks: u64,
    tick: u64,
}

impl Default for Presence {
    fn default() -> Self {
        Self::new()
    }
}

impl Presence {
    pub fn new() -> Self {
        Self {
            activity: Activity::Idle,
            reply_mood: Mood::Neutral,
            mood_ticks: 0,
            talk_ticks: 0,
            startle_ticks: 0,
            trick: None,
            dnd: false,
            composing: false,
            voice: None,
            media: None,
            idle_ticks: 0,
            // Start between blinks so the first frame has open eyes.
            tick: 10,
        }
    }

    pub fn activity(&self) -> Activity {
        self.activity
    }

    pub fn voice(&self) -> Option<VoiceView> {
        self.voice
    }

    pub fn ticks(&self) -> u64 {
        self.tick
    }

    /// The user did something: a key, a click. Wakes the bot with a start if
    /// it had nodded off.
    pub fn touch(&mut self) {
        let asleep = self.idle_ticks >= ASLEEP_AFTER || self.voice_state() == Some(State::Sleeping);
        if self.activity == Activity::Idle && asleep {
            self.startle_ticks = STARTLE_TICKS;
        }
        self.idle_ticks = 0;
    }

    /// Whether the user is in the middle of writing a message.
    pub fn set_composing(&mut self, composing: bool) {
        self.composing = composing;
    }

    pub fn set_dnd(&mut self, on: bool) {
        self.dnd = on;
    }

    /// Tells the face what plays, as far as the user wants it to notice. A
    /// video wins over music.
    pub fn set_media(&mut self, music: bool, video: bool) {
        let what = match (music, video) {
            (_, true) => Some(media_looks::VIDEO),
            (true, false) => Some(media_looks::MUSIC),
            _ => None,
        };
        if what != self.media.map(|(what, _)| what) {
            self.media = what.map(|what| (what, self.tick));
        }
    }

    /// How the face joins in with what plays, if it does right now: it
    /// sways to music now and then, and watches a video all through. A
    /// drowsy or sleeping face wakes for it, but never in do-not-disturb,
    /// and whatever the bot is doing or feeling comes first.
    pub fn joining(&self) -> Option<Joining> {
        let (what, since) = self.media?;
        let free = !self.dnd
            && self.trick.is_none()
            && !self.talking()
            && self.activity == Activity::Idle
            && matches!(self.mood(), Mood::Neutral | Mood::Sleepy | Mood::Asleep);
        if !free {
            return None;
        }
        let (moving, every) = if what == media_looks::MUSIC {
            SWAY_TICKS
        } else {
            MUNCH_TICKS
        };
        let moves = (self.tick - since) % every < moving;
        (moves || what == media_looks::VIDEO).then_some(Joining { what, moves })
    }

    /// Shows what the voice side is doing. `None` means text only.
    pub fn set_voice(&mut self, voice: Option<VoiceView>) {
        if voice.is_some_and(|v| !matches!(v.state, State::Idle | State::Sleeping)) {
            // Talking keeps the bot awake just like typing does.
            self.idle_ticks = 0;
        }
        self.voice = voice;
    }

    /// A question went to the brain.
    pub fn asked(&mut self) {
        self.activity = Activity::Thinking;
    }

    /// One piece of the reply arrived.
    pub fn on_reply(&mut self, event: &ReplyEvent) {
        match event {
            ReplyEvent::Mood(mood) => {
                self.reply_mood = *mood;
                self.mood_ticks = MOOD_TICKS;
            }
            ReplyEvent::Sentence(sentence) => {
                self.activity = Activity::Speaking;
                self.mood_ticks = MOOD_TICKS;
                let words = sentence.split_whitespace().count() as u32;
                self.talk_ticks = (self.talk_ticks + words * 2).clamp(6, 80);
            }
            ReplyEvent::Trick(trick) => self.trick = Some((*trick, 0)),
            // Only the pet does a character's own moves.
            ReplyEvent::Remember(_)
            | ReplyEvent::Forget(_)
            | ReplyEvent::Note(_)
            | ReplyEvent::Shown(_)
            | ReplyEvent::Card(_)
            | ReplyEvent::Remind { .. }
            | ReplyEvent::Sheet(_)
            | ReplyEvent::SheetText(_)
            | ReplyEvent::Move(_) => {}
        }
    }

    /// The reply is complete (`ok`) or it failed.
    pub fn finished(&mut self, ok: bool) {
        self.activity = Activity::Idle;
        if !ok {
            self.reply_mood = Mood::Sad;
            self.mood_ticks = MOOD_TICKS;
        }
    }

    /// The user stopped the reply.
    pub fn cancelled(&mut self) {
        self.activity = Activity::Idle;
    }

    pub fn tick(&mut self) {
        self.tick += 1;
        if self.activity == Activity::Idle {
            self.idle_ticks += 1;
        }
        self.mood_ticks = self.mood_ticks.saturating_sub(1);
        self.talk_ticks = self.talk_ticks.saturating_sub(1);
        self.startle_ticks = self.startle_ticks.saturating_sub(1);
        self.trick = self
            .trick
            .map(|(trick, at)| (trick, at + 1))
            .filter(|(_, at)| *at < TRICK_TICKS);
    }

    fn voice_state(&self) -> Option<State> {
        self.voice.map(|v| v.state)
    }

    pub fn mood(&self) -> Mood {
        if self.startle_ticks > 0 {
            Mood::Surprised
        } else if self.voice_state() == Some(State::Listening) {
            Mood::Listening
        } else if self.activity == Activity::Thinking || self.voice_state() == Some(State::Thinking)
        {
            Mood::Thinking
        } else if self.activity == Activity::Speaking || self.mood_ticks > 0 {
            self.reply_mood
        } else if self.composing {
            Mood::Listening
        } else if self.dnd
            || self.idle_ticks >= ASLEEP_AFTER
            || self.voice_state() == Some(State::Sleeping)
        {
            Mood::Asleep
        } else if self.idle_ticks >= SLEEPY_AFTER {
            Mood::Sleepy
        } else {
            Mood::Neutral
        }
    }

    /// Whether the mouth moves.
    pub fn talking(&self) -> bool {
        match self.voice {
            // With a voice, the mouth moves exactly while it speaks.
            Some(voice) if voice.speaks => voice.speaking,
            _ => self.talk_ticks > 0,
        }
    }

    pub fn trick(&self) -> Option<(Trick, u32)> {
        self.trick
    }

    pub fn pose(&self) -> Pose {
        Pose {
            mood: self.mood(),
            trick: self.trick,
            talking: self.talking(),
            tick: self.tick,
        }
    }

    /// One word for what the bot is doing, for a caption under the face.
    pub fn doing(&self) -> &'static str {
        match self.activity {
            Activity::Thinking => "thinking",
            Activity::Speaking => "talking",
            Activity::Idle if self.talking() => "talking",
            Activity::Idle => self.mood().as_str(),
        }
    }

    /// What the caption beside the name says: what the bot is doing
    /// ("thinking", "talking", "listening", "asleep"), or nothing when it is
    /// only showing a mood. The face already shows a mood, so it is never
    /// spelled out as a word such as "neutral" or "happy".
    pub fn caption(&self) -> &'static str {
        match self.doing() {
            doing @ ("thinking" | "talking" | "listening" | "asleep") => doing,
            _ => "",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(state: State) -> VoiceView {
        VoiceView {
            state,
            muted: false,
            speaks: true,
            speaking: false,
        }
    }

    #[test]
    fn a_reply_sets_the_mood_and_moves_the_mouth() {
        let mut bot = Presence::new();
        bot.asked();
        assert_eq!(bot.mood(), Mood::Thinking);
        assert_eq!(bot.doing(), "thinking");
        assert_eq!(bot.caption(), "thinking");
        bot.on_reply(&ReplyEvent::Mood(Mood::Happy));
        bot.on_reply(&ReplyEvent::Sentence("Hello there!".to_string()));
        bot.on_reply(&ReplyEvent::Trick(Trick::Spin));
        assert_eq!(bot.activity(), Activity::Speaking);
        bot.finished(true);
        assert_eq!(bot.mood(), Mood::Happy);
        assert!(bot.talking());
        assert_eq!(bot.doing(), "talking");
        assert!(bot.pose().trick.is_some());
    }

    #[test]
    fn moods_fade_and_tricks_end() {
        let mut bot = Presence::new();
        bot.on_reply(&ReplyEvent::Mood(Mood::Angry));
        bot.on_reply(&ReplyEvent::Trick(Trick::Wink));
        bot.finished(true);
        assert_eq!(bot.mood(), Mood::Angry);
        for _ in 0..MOOD_TICKS {
            bot.tick();
        }
        assert_eq!(bot.mood(), Mood::Neutral);
        assert_eq!(bot.trick(), None);
    }

    #[test]
    fn the_caption_never_spells_out_a_mood() {
        let mut bot = Presence::new();
        assert_eq!(bot.mood(), Mood::Neutral);
        assert_eq!(bot.caption(), "");
        bot.on_reply(&ReplyEvent::Mood(Mood::Happy));
        bot.finished(true);
        assert_eq!(bot.mood(), Mood::Happy);
        assert!(!bot.talking());
        assert_eq!(bot.doing(), "happy");
        assert_eq!(bot.caption(), "");
        let mut resting = Presence::new();
        resting.set_dnd(true);
        assert_eq!(resting.caption(), "asleep");
    }

    #[test]
    fn it_joins_in_with_music_and_films_when_it_has_nothing_else_to_do() {
        let mut bot = Presence::new();
        assert_eq!(bot.joining(), None);
        bot.set_media(true, false);
        assert_eq!(
            bot.joining(),
            Some(Joining {
                what: "music",
                moves: true
            })
        );
        for _ in 0..SWAY_TICKS.0 {
            bot.tick();
        }
        assert_eq!(bot.joining(), None, "rests between bouts");
        // Asleep, it still wakes for a film, and the answer comes first.
        for _ in 0..ASLEEP_AFTER {
            bot.tick();
        }
        assert_eq!(bot.mood(), Mood::Asleep);
        bot.set_media(true, true);
        assert_eq!(bot.joining().map(|j| j.what), Some("video"));
        bot.asked();
        assert_eq!(bot.joining(), None);
        bot.cancelled();
        bot.set_dnd(true);
        assert_eq!(bot.joining(), None);
        bot.set_dnd(false);
        bot.set_media(false, false);
        assert_eq!(bot.joining(), None);
    }

    #[test]
    fn a_failure_makes_it_sad() {
        let mut bot = Presence::new();
        bot.asked();
        bot.finished(false);
        assert_eq!(bot.mood(), Mood::Sad);
    }

    #[test]
    fn nods_off_when_left_alone_and_startles_awake() {
        let mut bot = Presence::new();
        for _ in 0..SLEEPY_AFTER {
            bot.tick();
        }
        assert_eq!(bot.mood(), Mood::Sleepy);
        for _ in SLEEPY_AFTER..ASLEEP_AFTER {
            bot.tick();
        }
        assert_eq!(bot.mood(), Mood::Asleep);
        bot.touch();
        assert_eq!(bot.mood(), Mood::Surprised);
        for _ in 0..STARTLE_TICKS {
            bot.tick();
        }
        assert_eq!(bot.mood(), Mood::Neutral);
    }

    #[test]
    fn listens_while_the_user_writes_and_sleeps_through_do_not_disturb() {
        let mut bot = Presence::new();
        bot.set_dnd(true);
        assert_eq!(bot.mood(), Mood::Asleep);
        bot.set_composing(true);
        assert_eq!(bot.mood(), Mood::Listening);
    }

    #[test]
    fn a_touch_startles_a_bot_whose_voice_side_sleeps() {
        let mut bot = Presence::new();
        bot.set_voice(Some(view(State::Sleeping)));
        bot.touch();
        assert_eq!(bot.mood(), Mood::Surprised);
    }

    #[test]
    fn follows_the_voice() {
        let mut bot = Presence::new();
        bot.set_voice(Some(view(State::Listening)));
        assert_eq!(bot.mood(), Mood::Listening);
        bot.set_voice(Some(view(State::Thinking)));
        assert_eq!(bot.mood(), Mood::Thinking);
        bot.set_voice(Some(view(State::Sleeping)));
        assert_eq!(bot.mood(), Mood::Asleep);

        // With a voice the mouth follows the speech, not the text.
        bot.set_voice(Some(view(State::Idle)));
        bot.on_reply(&ReplyEvent::Sentence("Hello.".to_string()));
        assert!(!bot.talking());
        bot.set_voice(Some(VoiceView {
            speaking: true,
            ..view(State::Speaking)
        }));
        assert!(bot.talking());
    }
}
