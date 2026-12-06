//! Moods the bot can show on its face.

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_case_insensitively() {
        assert_eq!(" Happy ".parse::<Mood>(), Ok(Mood::Happy));
        assert!("grumpy".parse::<Mood>().is_err());
    }
}
