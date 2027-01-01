//! Moods the bot can show on its face, and the little tricks it can do.

use std::fmt;
use std::str::FromStr;

/// An expression for the bot's face. The brain picks one per reply by starting
/// its answer with a tag such as `[happy]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Mood {
    #[default]
    Neutral,
    Listening,
    Thinking,
    Happy,
    Excited,
    Sad,
    Angry,
    Surprised,
    Confused,
    Sleepy,
    Asleep,
}

impl Mood {
    /// Moods a brain may choose for a reply. `Listening`, `Thinking` and
    /// `Asleep` are driven by the state machine instead.
    pub const REPLY_MOODS: [Mood; 8] = [
        Mood::Neutral,
        Mood::Happy,
        Mood::Excited,
        Mood::Sad,
        Mood::Angry,
        Mood::Surprised,
        Mood::Confused,
        Mood::Sleepy,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Mood::Neutral => "neutral",
            Mood::Listening => "listening",
            Mood::Thinking => "thinking",
            Mood::Happy => "happy",
            Mood::Excited => "excited",
            Mood::Sad => "sad",
            Mood::Angry => "angry",
            Mood::Surprised => "surprised",
            Mood::Confused => "confused",
            Mood::Sleepy => "sleepy",
            Mood::Asleep => "asleep",
        }
    }
}

impl fmt::Display for Mood {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Mood {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let wanted = s.trim().to_ascii_lowercase();
        [
            Mood::Neutral,
            Mood::Listening,
            Mood::Thinking,
            Mood::Happy,
            Mood::Excited,
            Mood::Sad,
            Mood::Angry,
            Mood::Surprised,
            Mood::Confused,
            Mood::Sleepy,
            Mood::Asleep,
        ]
        .into_iter()
        .find(|m| m.as_str() == wanted)
        .ok_or(())
    }
}

/// A short animation the bot performs, asked for with a tag such as
/// `[trick: spin]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Trick {
    Spin,
    Wiggle,
    Wink,
    Dance,
    Bounce,
    /// The pet's rope stunt. Only an easter egg asks for it: the brain is
    /// not offered it, so it stays a surprise.
    Swing,
    /// The pet wobbles about with swirly eyes, as when shaken. Easter egg
    /// only, like the swing.
    Dizzy,
    /// The pet knocks on the screen's glass with its head. Easter egg only.
    Knock,
    /// The pet shows how it sweats when the computer works hard. Easter
    /// egg only.
    Sweat,
    /// The pet's big stunts (`roam::big`), easter eggs only like the swing:
    /// hopping up windows that form steps to plant a flag,
    Stairs,
    /// firing itself out of a cannon,
    Cannon,
    /// sliding down a zip line between two windows,
    Zipline,
    /// floating up on a balloon,
    Balloon,
    /// flying about under a helicopter backpack until it crashes,
    Copter,
    /// a shower of ones and zeros, then the hair dryer,
    Shower,
    /// throwing a grappling hook at a window out of reach and climbing up,
    Grapple,
    /// and a visit from another of the user's characters.
    Visit,
}

impl Trick {
    pub const ALL: [Trick; 17] = [
        Trick::Spin,
        Trick::Wiggle,
        Trick::Wink,
        Trick::Dance,
        Trick::Bounce,
        Trick::Swing,
        Trick::Dizzy,
        Trick::Knock,
        Trick::Sweat,
        Trick::Stairs,
        Trick::Cannon,
        Trick::Zipline,
        Trick::Balloon,
        Trick::Copter,
        Trick::Shower,
        Trick::Grapple,
        Trick::Visit,
    ];

    /// The tricks a brain may ask for.
    pub const OFFERED: [Trick; 5] = [
        Trick::Spin,
        Trick::Wiggle,
        Trick::Wink,
        Trick::Dance,
        Trick::Bounce,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Trick::Spin => "spin",
            Trick::Wiggle => "wiggle",
            Trick::Wink => "wink",
            Trick::Dance => "dance",
            Trick::Bounce => "bounce",
            Trick::Swing => "swing",
            Trick::Dizzy => "dizzy",
            Trick::Knock => "knock",
            Trick::Sweat => "sweat",
            Trick::Stairs => "stairs",
            Trick::Cannon => "cannon",
            Trick::Zipline => "zipline",
            Trick::Balloon => "balloon",
            Trick::Shower => "shower",
            Trick::Copter => "copter",
            Trick::Grapple => "grapple",
            Trick::Visit => "visit",
        }
    }
}

impl fmt::Display for Trick {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Trick {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let wanted = s.trim().to_ascii_lowercase();
        Trick::ALL
            .into_iter()
            .find(|t| t.as_str() == wanted)
            .ok_or(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tricks_parse_by_name() {
        assert_eq!("Spin".parse::<Trick>(), Ok(Trick::Spin));
        assert!("backflip".parse::<Trick>().is_err());
    }

    #[test]
    fn parses_case_insensitively() {
        assert_eq!(" Happy ".parse::<Mood>(), Ok(Mood::Happy));
        assert!("grumpy".parse::<Mood>().is_err());
    }
}
