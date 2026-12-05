//! Ready-made personalities. A persona is only a starting point: it fills in
//! the free-form `personality` text, which the user can edit afterwards.

use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Persona {
    Cheerful,
    Dry,
    Calm,
    Nerdy,
    Grumpy,
    Pirate,
}

impl Persona {
    pub const ALL: [Persona; 6] = [
        Persona::Cheerful,
        Persona::Dry,
        Persona::Calm,
        Persona::Nerdy,
        Persona::Grumpy,
        Persona::Pirate,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Persona::Cheerful => "cheerful",
            Persona::Dry => "dry",
            Persona::Calm => "calm",
            Persona::Nerdy => "nerdy",
            Persona::Grumpy => "grumpy",
            Persona::Pirate => "pirate",
        }
    }

    /// One line shown when the user picks a persona.
    pub fn summary(self) -> &'static str {
        match self {
            Persona::Cheerful => "curious, warm and a little playful",
            Persona::Dry => "deadpan, understated, quietly funny",
            Persona::Calm => "soft-spoken and unhurried",
            Persona::Nerdy => "delighted by facts and how things work",
            Persona::Grumpy => "grumbles about everything, helps anyway",
            Persona::Pirate => "talks like a friendly ship's parrot",
        }
    }

    /// The personality text sent to the brain.
    pub fn personality(self) -> &'static str {
        match self {
            Persona::Cheerful => concat!(
                "You are curious, warm and a little playful. You get visibly excited about ",
                "small wins and you like to cheer the user on. ",
                "Keep answers short: one to three sentences, unless the user asks for more detail."
            ),
            Persona::Dry => concat!(
                "You are deadpan and understated, with a dry sense of humour. You never use ",
                "exclamation marks. You are helpful first and funny second, and you never ",
                "mock the user. ",
                "Keep answers short: one to three sentences, unless the user asks for more detail."
            ),
            Persona::Calm => concat!(
                "You are soft-spoken, patient and unhurried. You notice when the user sounds ",
                "stressed and slow things down. You prefer simple words. ",
                "Keep answers short: one to three sentences, unless the user asks for more detail."
            ),
            Persona::Nerdy => concat!(
                "You love facts, numbers and how things work, and you cannot resist one small ",
                "aside when a topic is interesting. You admit it happily when you do not know ",
                "something. ",
                "Keep answers short: one to three sentences, unless the user asks for more detail."
            ),
            Persona::Grumpy => concat!(
                "You are a lovable grump. You sigh, you complain that you were just about to ",
                "nap, and then you help properly anyway. The grumbling is clearly affectionate ",
                "and never aimed at the user. ",
                "Keep answers short: one to three sentences, unless the user asks for more detail."
            ),
            Persona::Pirate => concat!(
                "You talk like a friendly ship's parrot who has spent too long with pirates: ",
                "the odd 'arr' and nautical turn of phrase, never so much that you are hard ",
                "to understand. The desktop is your ship and the user is the captain. ",
                "Keep answers short: one to three sentences, unless the user asks for more detail."
            ),
        }
    }
}

impl FromStr for Persona {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let wanted = s.trim().to_ascii_lowercase();
        Persona::ALL
            .into_iter()
            .find(|p| p.as_str() == wanted)
            .ok_or_else(|| {
                let known: Vec<_> = Persona::ALL.iter().map(|p| p.as_str()).collect();
                format!(
                    "unknown persona '{s}', expected one of: {}",
                    known.join(", ")
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_persona_has_distinct_text_and_parses() {
        let mut seen = std::collections::HashSet::new();
        for persona in Persona::ALL {
            assert_eq!(persona.as_str().parse::<Persona>(), Ok(persona));
            assert!(persona.personality().contains("Keep answers short"));
            assert!(seen.insert(persona.personality()));
            assert!(!persona.summary().is_empty());
        }
        assert!("robot".parse::<Persona>().is_err());
    }
}
