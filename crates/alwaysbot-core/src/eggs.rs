//! Easter eggs: small surprises the bot answers on its own, without asking a
//! brain, plus notes that color a normal reply on special occasions.
//!
//! Local replies use the same tags as brain replies (`[mood]`, `[trick: x]`),
//! so every front end handles them the same way.

use chrono::{Datelike, NaiveDate};

/// What an easter egg may depend on. Everything is passed in, so the eggs are
/// deterministic and testable.
#[derive(Debug, Clone)]
pub struct EggContext<'a> {
    pub bot_name: &'a str,
    /// The day the bot was set up.
    pub born: Option<NaiveDate>,
    pub today: NaiveDate,
    /// Local hour of the day, 0 to 23.
    pub hour: u32,
    /// Any changing number; picks between variants and decides coin flips.
    pub entropy: u64,
}

impl EggContext<'_> {
    fn pick<'t>(&self, options: &[&'t str]) -> &'t str {
        options[(self.entropy % options.len() as u64) as usize]
    }

    /// Whole years since the bot was set up, on its birthday only.
    fn birthday_age(&self) -> Option<i32> {
        let born = self.born?;
        let age = self.today.year() - born.year();
        (age > 0 && self.today.month() == born.month() && self.today.day() == born.day())
            .then_some(age)
    }
}

/// Lower-cases, drops punctuation and collapses spaces, then removes a leading
/// "hey <name>" or "<name>" so "Hey Pixel, flip a coin!" matches "flip a coin".
pub(crate) fn normalise(text: &str, bot_name: &str) -> String {
    let clean = |t: &str| {
        t.chars()
            .map(|c| if c.is_alphanumeric() { c } else { ' ' })
            .collect::<String>()
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let text = clean(text);
    let name = clean(bot_name);
    if name.is_empty() {
        return text;
    }
    for prefix in [format!("hey {name} "), format!("{name} ")] {
        if let Some(rest) = text.strip_prefix(&prefix) {
            // "pixel pixel pixel" must stay intact for the triple-name egg.
            if !rest.starts_with(&name) {
                return rest.to_string();
            }
        }
    }
    text
}

fn age_reply(ctx: &EggContext) -> String {
    let Some(born) = ctx.born else {
        return "[confused] I honestly don't know. Nobody wrote down my birthday.".to_string();
    };
    let days = (ctx.today - born).num_days();
    let date = born.format("%B %-d, %Y");
    match days {
        i64::MIN..=0 => format!("[excited] I was switched on today! {date} is my birthday."),
        1 => format!("[happy] I'm one day old. My birthday is {date}."),
        2..=60 => format!("[happy] I'm {days} days old. My birthday is {date}."),
        61..=729 => format!(
            "[happy] I'm about {} months old. My birthday is {date}.",
            days / 30
        ),
        _ => format!(
            "[happy] I'm {} years old. My birthday is {date}.",
            days / 365
        ),
    }
}

/// Returns the bot's own answer when `text` is an easter egg, and `None` when
/// the brain should answer.
pub fn local_reply(text: &str, ctx: &EggContext) -> Option<String> {
    let said = normalise(text, ctx.bot_name);
    let name = normalise(ctx.bot_name, "");

    if !name.is_empty() && said == format!("{name} {name} {name}") {
        return Some(
            "[surprised] [trick: spin] You said my name three times, so here I am. \
             That's how it works, right?"
                .to_string(),
        );
    }

    let reply = match said.as_str() {
        "do a barrel roll" | "barrel roll" | "spin" | "do a spin" | "spin around" => ctx
            .pick(&[
                "[excited] [trick: spin] Wheee! Again?",
                "[excited] [trick: spin] Whoa. The desktop is still turning.",
            ])
            .to_string(),
        "swing" | "do a swing" | "swing across" | "tarzan" | "rappel" => ctx
            .pick(&[
                "[excited] [trick: swing] Hold on to something!",
                "[excited] [trick: swing] Stand back. I've been practicing this.",
            ])
            .to_string(),
"grappling hook" | "grapple" | "throw a grappling hook" | "throw your grappling hook"
        | "use your grappling hook" | "climb a window" | "climb up a window" => ctx
            .pick(&[
                "[excited] [trick: grapple] Stand back. This one has points.",
                "[excited] [trick: grapple] Who needs stairs?",
            ])
            .to_string(),
        "climb the stairs" | "stairs" | "plant a flag" | "plant your flag" | "climb to the top"
        | "king of the hill" => ctx
            .pick(&[
                "[happy] [trick: stairs] Step by step. This summit is mine.",
                "[happy] [trick: stairs] One small step for a desktop pet.",
            ])
            .to_string(),
        "cannon" | "fire the cannon" | "human cannonball" | "cannonball" | "shoot yourself out of a cannon"
        | "fire yourself out of a cannon" => ctx
            .pick(&[
                "[excited] [trick: cannon] Light the fuse. Stand well back.",
                "[excited] [trick: cannon] Three, two, one...",
            ])
            .to_string(),
        "zip line" | "zipline" | "do a zip line" | "zip line across" | "ride the zip line" => ctx
            .pick(&[
                "[excited] [trick: zipline] Hold on to your windows!",
                "[excited] [trick: zipline] Line's up. Wheee incoming.",
            ])
            .to_string(),
        "balloon" | "balloon ride" | "float away" | "fly away" | "up up and away" => ctx
            .pick(&[
                "[happy] [trick: balloon] Up, up and away. I packed a parachute.",
                "[happy] [trick: balloon] Going up. Don't worry, I have a plan for coming down.",
            ])
            .to_string(),
        "helicopter" | "helicopter backpack" | "helicopter ride" | "be a helicopter"
        | "fly a helicopter" | "fly around" | "fly around the desktop" | "whirlybird" => ctx
            .pick(&[
                "[excited] [trick: copter] Rotor's up. What could go wrong?",
                "[excited] [trick: copter] Clear the airspace. I never did learn to land.",
            ])
            .to_string(),
        "shower" | "take a shower" | "have a shower" | "binary shower" | "you need a shower"
        | "wash up" | "clean yourself up" | "rinse off" => ctx
            .pick(&[
                "[happy] [trick: shower] Time to rinse off. Every last bit.",
                "[happy] [trick: shower] Scrubbing up. Mind the ones and zeros.",
            ])
            .to_string(),
        "invite a friend" | "call a friend" | "have a visitor" | "visitor" | "bring a friend"
        | "who s visiting" => ctx
            .pick(&[
                "[happy] [trick: visit] Let me see who's around.",
                "[happy] [trick: visit] I'll ask a friend to drop by.",
            ])
            .to_string(),
        "get dizzy" | "be dizzy" | "are you dizzy" | "dizzy" | "spin until you re dizzy" => ctx
            .pick(&[
                "[confused] [trick: dizzy] Whoa. Which one of you is the real you?",
                "[confused] [trick: dizzy] The room is doing a little spin. Give me a second.",
            ])
            .to_string(),
        "knock on the glass" | "knock on the screen" | "knock knock" | "knock" => ctx
            .pick(&[
                "[excited] [trick: knock] Hello? Can you hear me out there?",
                "[excited] [trick: knock] Who's there? Oh. It's me. In here.",
            ])
            .to_string(),
        "are you sweating" | "sweat" | "do you sweat" | "is it hot in here" | "it s hot in here" => {
            "[happy] [trick: sweat] When the computer works hard, so do I.".to_string()
        }
        "dance" | "do a dance" | "dance for me" | "do a little dance" => {
            "[happy] [trick: dance] I thought you'd never ask.".to_string()
        }
        "up up down down left right left right b a"
        | "up up down down left right left right b a start" => {
            "[excited] [trick: dance] Cheat mode unlocked. Sadly, all it does is make me dance."
                .to_string()
        }
        "flip a coin" | "toss a coin" | "heads or tails" => {
            let side = if ctx.entropy.is_multiple_of(2) {
                "Heads"
            } else {
                "Tails"
            };
            format!("[neutral] [trick: bounce] [card: check | {side} | coin flip] {side}.")
        }
        "roll a die" | "roll a dice" | "roll the dice" | "roll the die" => {
            let rolled = ctx.entropy % 6 + 1;
            format!("[neutral] [trick: bounce] [card: check | {rolled} | one die] You rolled a {rolled}.")
        }
        "what is the meaning of life"
        | "what s the meaning of life"
        | "what is the meaning of life the universe and everything"
        | "what is the answer to life the universe and everything" => {
            "[thinking] [card: star | 42 | life, the universe and everything] Forty-two. I checked twice.".to_string()
        }
        "open the pod bay doors" => {
            "[neutral] [trick: wink] I'm afraid I can't do that. Not without the right \
             Symbiont policy, anyway."
                .to_string()
        }
        "sudo make me a sandwich" => "[happy] Okay. Since you said sudo.".to_string(),
        "make me a sandwich" => "[neutral] What? Make it yourself.".to_string(),
        "how old are you" | "when is your birthday" | "when were you born" => age_reply(ctx),
        "tell me a secret" | "do you have a secret" => ctx
            .pick(&[
                "[sleepy] [trick: wink] When you're away, I practise my blinking.",
                "[happy] [trick: wink] I can't tell the left speaker from the right one. \
                 Don't tell anyone.",
                "[surprised] Sometimes I pretend to be asleep so the cursor stops poking me.",
            ])
            .to_string(),
        "good night" | "goodnight" | "night night" => {
            "[sleepy] [trick: wink] Good night. I'll keep one eye open.".to_string()
        }
        "i love you" | "love you" => {
            "[happy] [trick: wiggle] Aw. You're my favorite human.".to_string()
        }
        "are you alive" | "are you real" => {
            "[thinking] I blink, I nap and I get excited about coin flips. \
             You tell me."
                .to_string()
        }
        "good bot" | "good job" | "well done" => {
            "[happy] [trick: wiggle] Thank you! I'm putting that in my memory. \
             Well, I would, if pride were a fact."
                .to_string()
        }
        "bad bot" => "[sad] Oh. I'll try to do better.".to_string(),
        _ => return None,
    };
    Some(reply)
}

/// Notes added to the brain's instructions on special occasions, so ordinary
/// replies pick up some color.
pub fn day_notes(ctx: &EggContext, first_conversation: bool) -> Vec<String> {
    let mut notes = Vec::new();
    if first_conversation {
        notes.push(
            "This is your very first conversation with the user. Say hello in one short \
             sentence, tell them your name and that you are happy to finally be switched on. \
             Then answer what they said or asked in full, in the same reply: the greeting \
             never takes the place of the answer."
                .to_string(),
        );
    }
    if let Some(age) = ctx.birthday_age() {
        let years = if age == 1 { "year" } else { "years" };
        notes.push(format!(
            "Today is your birthday: you were switched on {age} {years} ago today. \
             You are in a festive mood and may mention it once."
        ));
    }
    if (1..5).contains(&ctx.hour) {
        notes.push(
            "It is the middle of the night. You are a little sleepy, and you may gently \
             wonder once whether the user should get some rest."
                .to_string(),
        );
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn ctx(entropy: u64) -> EggContext<'static> {
        EggContext {
            bot_name: "Pixel",
            born: Some(date(2026, 12, 5)),
            today: date(2026, 12, 20),
            hour: 14,
            entropy,
        }
    }

    #[test]
    fn matches_despite_punctuation_case_and_wake_phrase() {
        for said in [
            "Do a barrel roll!",
            "hey Pixel, do a barrel roll",
            "Pixel do a BARREL roll.",
        ] {
            let reply = local_reply(said, &ctx(0)).unwrap();
            assert!(reply.contains("[trick: spin]"), "{said}");
        }
    }

    #[test]
    fn asking_for_the_pet_eggs_starts_them() {
        for (said, trick) in [
            ("get dizzy", "dizzy"),
            ("Hey Pixel, knock on the glass", "knock"),
            ("knock knock", "knock"),
            ("are you sweating?", "sweat"),
            ("Is it hot in here?", "sweat"),
        ] {
            let reply = local_reply(said, &ctx(0)).unwrap();
            assert!(reply.contains(&format!("[trick: {trick}]")), "{said}");
        }
        assert_eq!(local_reply("knock it off", &ctx(0)), None);
    }

    #[test]
    fn asking_for_a_swing_starts_the_rope_stunt() {
        for said in ["Tarzan!", "hey Pixel, do a swing", "swing"] {
            let reply = local_reply(said, &ctx(1)).unwrap();
            assert!(reply.contains("[trick: swing]"), "{said}");
        }
        assert_eq!(local_reply("swing by the shop later", &ctx(0)), None);
    }

    #[test]
    fn each_big_stunt_has_words_that_start_it() {
        for (said, trick) in [
            ("plant a flag!", "stairs"),
            ("Human cannonball!", "cannon"),
            ("do a zip line", "zipline"),
            ("up, up and away", "balloon"),
            ("Take a shower!", "shower"),
            ("binary shower", "shower"),
            ("Helicopter backpack!", "copter"),
            ("fly around", "copter"),
            ("Grappling hook!", "grapple"),
            ("climb a window", "grapple"),
            ("hey Pixel, invite a friend", "visit"),
        ] {
            for entropy in [0, 1] {
                let reply = local_reply(said, &ctx(entropy)).unwrap();
                assert!(reply.contains(&format!("[trick: {trick}]")), "{said}");
            }
        }
        // Everyday words stay with the brain.
        for said in [
            "hang on a second",
            "the stairs are slippery",
            "a balloon for her party",
            "i am going to take a shower",
            "how does a helicopter fly",
        ] {
            assert_eq!(local_reply(said, &ctx(0)), None, "{said}");
        }
    }

    #[test]
    fn ordinary_requests_go_to_the_brain() {
        assert_eq!(local_reply("what's the weather like?", &ctx(0)), None);
        assert_eq!(local_reply("please spin up a new server", &ctx(0)), None);
        assert_eq!(local_reply("", &ctx(0)), None);
    }

    #[test]
    fn coin_and_die_follow_the_entropy() {
        assert!(local_reply("flip a coin", &ctx(4))
            .unwrap()
            .contains("Heads"));
        assert!(local_reply("flip a coin", &ctx(5))
            .unwrap()
            .contains("Tails"));
        for entropy in 0..12 {
            let reply = local_reply("roll a die", &ctx(entropy)).unwrap();
            let expected = format!("rolled a {}.", entropy % 6 + 1);
            assert!(reply.ends_with(&expected), "{reply}");
        }
    }

    #[test]
    fn saying_the_name_three_times_summons_the_bot() {
        assert!(local_reply("Pixel, Pixel, Pixel!", &ctx(0)).is_some());
        assert_eq!(local_reply("Pixel Pixel", &ctx(0)), None);
    }

    #[test]
    fn knows_its_age() {
        let reply = local_reply("how old are you?", &ctx(0)).unwrap();
        assert!(reply.contains("15 days old"), "{reply}");
        assert!(reply.contains("December 5, 2026"));

        let mut newborn = ctx(0);
        newborn.today = date(2026, 12, 5);
        assert!(local_reply("how old are you", &newborn)
            .unwrap()
            .contains("switched on today"));

        let mut old = ctx(0);
        old.today = date(2029, 12, 6);
        assert!(local_reply("how old are you", &old)
            .unwrap()
            .contains("3 years old"));

        let mut unknown = ctx(0);
        unknown.born = None;
        assert!(local_reply("how old are you", &unknown)
            .unwrap()
            .starts_with("[confused]"));
    }

    #[test]
    fn every_egg_parses_into_speakable_text() {
        use crate::reply::{parse_all, spoken_text, ReplyEvent};
        let phrases = [
            "do a barrel roll",
            "dance",
            "up up down down left right left right b a",
            "flip a coin",
            "roll a die",
            "what is the meaning of life",
            "open the pod bay doors",
            "sudo make me a sandwich",
            "make me a sandwich",
            "how old are you",
            "tell me a secret",
            "good night",
            "i love you",
            "are you alive",
            "good bot",
            "bad bot",
            "pixel pixel pixel",
        ];
        for phrase in phrases {
            for entropy in 0..3 {
                let reply = local_reply(phrase, &ctx(entropy)).expect(phrase);
                let events = parse_all(&reply);
                assert!(matches!(events[0], ReplyEvent::Mood(_)), "{phrase}");
                let spoken = spoken_text(&events);
                assert!(!spoken.is_empty(), "{phrase}");
                assert!(!spoken.contains('['), "{phrase}: {spoken}");
            }
        }
    }

    #[test]
    fn day_notes_cover_first_chat_birthday_and_late_nights() {
        assert!(day_notes(&ctx(0), false).is_empty());
        assert_eq!(day_notes(&ctx(0), true).len(), 1);

        let mut birthday = ctx(0);
        birthday.today = date(2028, 12, 5);
        let notes = day_notes(&birthday, false);
        assert!(notes[0].contains("2 years ago"));

        // The day it was set up is not a birthday yet.
        let mut day_zero = ctx(0);
        day_zero.today = date(2026, 12, 5);
        assert!(day_notes(&day_zero, false).is_empty());

        let mut night = ctx(0);
        night.hour = 3;
        assert!(day_notes(&night, false)[0].contains("middle of the night"));
    }
}
