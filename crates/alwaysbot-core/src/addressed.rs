//! Whether something the microphone heard without the wake word was said to
//! the bot, or to someone else in the room.
//!
//! After a spoken reply the bot listens for a few seconds without the wake
//! word (`voice.follow_up_seconds`), and talking over it stops it and is
//! recorded. Both catch whatever is said nearby, so a conversation with
//! someone else reached the brain, which then asked about it. Clear cases
//! are decided here by rule ([`quick`]); the rest go to a small model with
//! [`question`] and its answer is read by [`read_answer`]. Without a model,
//! [`by_rule`] decides.

/// Whether a line was meant for the bot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Said to the bot, and why.
    ForMe(&'static str),
    /// Said to someone else, and why.
    NotForMe(&'static str),
    /// The rules cannot tell; a model, or [`by_rule`], decides.
    Unsure,
}

impl Verdict {
    pub fn for_me(self) -> bool {
        matches!(self, Verdict::ForMe(_))
    }
}

/// Most words a line may have to count as a short answer to a question the
/// bot just asked ("yes", "the second one", "no, tomorrow").
const SHORT_ANSWER_WORDS: usize = 5;

/// Whole lines that are said to the bot: stopping it, thanking it, asking
/// it to say that again.
const TO_THE_BOT: &[&str] = &[
    "stop",
    "stop it",
    "stop talking",
    "be quiet",
    "quiet",
    "shush",
    "shut up",
    "cancel",
    "never mind",
    "nevermind",
    "forget it",
    "thanks",
    "thank you",
    "thanks a lot",
    "thank you very much",
    "got it",
    "say that again",
    "say it again",
    "repeat that",
    "come again",
    "louder",
    "slower",
    "go on",
    "continue",
    "keep going",
    "tell me more",
    "more",
    "another one",
    "one more",
    "again",
    "next",
    "skip",
    "skip it",
    "skip this",
    "skip this one",
    "pause",
    "resume",
];

/// Words that join or fill but ask nothing. A line of only these ("And...",
/// "So, um") is someone starting a sentence, never a request.
const ONLY_JOINING: &[&str] = &[
    "and", "but", "so", "or", "then", "because", "cause", "um", "uh", "er", "erm", "hmm", "mm",
    "well", "like", "also", "anyway", "oh", "and then", "the", "a", "i", "i'm", "it's", "you",
];

/// How a line that goes on with the bot's last answer starts: asking it for
/// something ("can you", "tell me") or building on what it said ("what
/// about", "and how").
const ASKING_OPENERS: &[&str] = &[
    "can you",
    "could you",
    "would you",
    "will you",
    "please",
    "tell me",
    "show me",
    "give me",
    "remind me",
    "what about",
    "how about",
    "and",
    "what else",
    "also",
    "make it",
    "do that",
    "do it",
    "try again",
    "one more",
    "another one",
];

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .map(|w| w.trim_matches('\'').to_lowercase())
        .filter(|w| !w.is_empty())
        .collect()
}

/// Whether `words` holds `phrase`'s words in a row.
fn holds(words: &[String], phrase: &[String]) -> bool {
    !phrase.is_empty() && words.windows(phrase.len()).any(|w| w == phrase)
}

/// The rules: what is clearly for the bot, what clearly is not, and
/// [`Verdict::Unsure`] for the rest. `last_reply` is what the bot said
/// last, when there is one.
pub fn quick(heard: &str, bot_name: &str, last_reply: Option<&str>) -> Verdict {
    let said = words(heard);
    if said.is_empty() {
        return Verdict::NotForMe("no words in it");
    }
    let name = words(bot_name);
    if holds(&said, &name) {
        // "Nova, and tomorrow?" is for the bot; "Nova told me it rains" is
        // about it. Named at the start or the end, it is spoken to.
        let at_start = said.starts_with(&name);
        let at_end = said.ends_with(&name);
        return if at_start || at_end || said.len() <= SHORT_ANSWER_WORDS + name.len() {
            Verdict::ForMe("says the bot's name")
        } else {
            Verdict::Unsure
        };
    }
    if told_off(heard) {
        // Answered with a word of sorry, never by the brain.
        return Verdict::ForMe("tells the bot that was not for it");
    }
    if said
        .iter()
        .all(|word| ONLY_JOINING.contains(&word.as_str()))
    {
        return Verdict::NotForMe("only joining words");
    }
    let joined = said.join(" ");
    if TO_THE_BOT.contains(&joined.as_str()) {
        return Verdict::ForMe("a word for the bot");
    }
    let thanks = ["thanks", "thank"].contains(&said[0].as_str());
    if thanks && said.len() <= SHORT_ANSWER_WORDS {
        return Verdict::ForMe("thanks the bot");
    }
    // Yes or no to its question. Any other short line is left to the
    // model: the bot's replies often end on a question, and "Yeah, I
    // really." from a phone call would otherwise always pass.
    if asked_something(last_reply) && plain_yes_or_no(&said) {
        return Verdict::ForMe("yes or no to the bot's question");
    }
    Verdict::Unsure
}

fn asked_something(last_reply: Option<&str>) -> bool {
    last_reply.is_some_and(|reply| reply.trim_end().ends_with('?'))
}

/// "Yes", "no thanks", "sure, go ahead": an answer and nothing more.
fn plain_yes_or_no(said: &[String]) -> bool {
    const ANSWERS: &[&str] = &[
        "yes", "yeah", "yep", "yup", "no", "nope", "nah", "sure", "okay", "ok", "please",
    ];
    const MORE: &[&str] = &[
        "yes", "no", "please", "thanks", "thank", "you", "go", "ahead", "do", "it", "sure", "okay",
        "ok", "not", "now",
    ];
    said.len() <= 4
        && said.first().is_some_and(|w| ANSWERS.contains(&w.as_str()))
        && said.iter().skip(1).all(|w| MORE.contains(&w.as_str()))
}

/// Decides what [`quick`] could not, without a model: a line counts as for
/// the bot only when it asks the bot for something ("can you", "what
/// about"). Talk with someone else in the room seldom starts that way.
pub fn by_rule(heard: &str, last_reply: Option<&str>) -> Verdict {
    let said = words(heard);
    if asked_something(last_reply) && said.len() <= SHORT_ANSWER_WORDS {
        return Verdict::ForMe("a short answer to the bot's question");
    }
    for opener in ASKING_OPENERS {
        let opener = words(opener);
        if said.starts_with(&opener) {
            return Verdict::ForMe("asks the bot for something");
        }
    }
    // Sharing a word with the last answer is no sign: people in the room
    // talk about what the bot just said ("The weakness."). Without a model
    // the bot would rather miss a follow-up, which its name brings back,
    // than answer a conversation.
    Verdict::NotForMe("not asked of the bot")
}

/// What people say when the bot answered talk that was not for it.
const TOLD_OFF: &[&str] = &[
    "not talking to you",
    "wasn't talking to you",
    "was not talking to you",
    "weren't talking to you",
    "not talking to u",
    "talking to someone else",
    "talking to somebody else",
    "wasn't for you",
    "was not for you",
    "not for you",
    "that wasn't to you",
    "that was not to you",
    "not you",
    "not meant for you",
    "wasn't meant for you",
    "stop listening",
    "nobody asked you",
    "no one asked you",
    "nobody was talking to you",
    "no one was talking to you",
];

/// Whether `heard` tells the bot it answered talk that was not meant for
/// it ("I was not talking to you"). The bot then says sorry in a word,
/// asks no brain, and leaves the follow-up window shut for a while.
pub fn told_off(heard: &str) -> bool {
    let said = words(heard).join(" ");
    let said = format!(" {said} ");
    TOLD_OFF.iter().any(|phrase| {
        let phrase = format!(" {} ", words(phrase).join(" "));
        said.contains(&phrase)
    })
}

/// Longest part of the bot's last reply put in the question, in characters:
/// its end is what the user answers.
const MAX_REPLY_CHARS: usize = 400;

/// The bot's last answer as a checking model gets it: trimmed, and only
/// its end when it is long. `None` when there is none.
pub fn shortened(last_reply: Option<&str>) -> Option<String> {
    last_reply
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map(|reply| {
            let count = reply.chars().count();
            if count > MAX_REPLY_CHARS {
                let tail: String = reply.chars().skip(count - MAX_REPLY_CHARS).collect();
                format!("...{tail}")
            } else {
                reply.to_string()
            }
        })
}

/// The question for a model: its instructions and the case. The model is
/// to answer one word, yes or no (see [`read_answer`]).
pub fn question(bot_name: &str, last_reply: Option<&str>, heard: &str) -> (String, String) {
    let name = if bot_name.trim().is_empty() {
        "the assistant"
    } else {
        bot_name.trim()
    };
    let system = format!(
        "A voice assistant named {name} runs on a desktop computer. It has no body: it \
         cannot fetch, carry or open anything in the room. After it speaks, its microphone \
         listens for a few seconds without its wake word and picks up whatever is said \
         nearby, including people talking to each other and one side of phone or video \
         calls. Decide whether the line it heard was said TO {name}: a follow-up question \
         about what it said, an answer to it, or a new request it could carry out. Answer \
         no when the line speaks to another person (a name, \"hey\", \"honey\", asking \
         someone to do something by hand, asking if they are coming or joining), belongs to \
         a call (\"I was muted\", \"share my screen\"), talks about {name}, \"the AI\", \
         \"the computer\" or \"it\" in the third person, comments on its answer to someone \
         else, is a bare phrase that asks nothing (\"The weakness.\") unless it answers a \
         question {name} just asked, or is a remark not meant for it. Short commands about what it is doing \
         (\"skip this\", \"louder\", \"make it 6\") are for it. Answer with one word: yes or no."
    );
    let reply = shortened(last_reply);
    let user = match reply {
        Some(reply) => format!(
            "{name} last said: \"{reply}\"\nThen the microphone heard: \"{}\"\nWas that said to \
             {name}? Answer yes or no.",
            heard.trim()
        ),
        None => format!(
            "The microphone heard: \"{}\"\nWas that said to {name}? Answer yes or no.",
            heard.trim()
        ),
    };
    (system, user)
}

/// Reads a model's answer to [`question`]: `Some(true)` for yes,
/// `Some(false)` for no, `None` when it said neither.
pub fn read_answer(answer: &str) -> Option<bool> {
    // A thinking model's reasoning is not the answer.
    let answer = match answer.rfind("</think>") {
        Some(end) => &answer[end + "</think>".len()..],
        None => answer,
    };
    let first = words(answer).into_iter().next()?;
    match first.as_str() {
        "yes" | "y" | "true" => Some(true),
        "no" | "n" | "false" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WEATHER: &str = "It will be sunny tomorrow, about 18 degrees in Lisbon.";
    const ASKED: &str = "Do you want me to set a reminder for that?";

    #[test]
    fn naming_the_bot_is_talking_to_it() {
        assert!(quick("Nova, what about Saturday?", "Nova", Some(WEATHER)).for_me());
        assert!(quick("and tomorrow, Nova?", "Nova", None).for_me());
        // Talking about it is not clear either way.
        assert_eq!(
            quick(
                "I asked Nova about the weather earlier and it was wrong",
                "Nova",
                None
            ),
            Verdict::Unsure
        );
    }

    #[test]
    fn short_answers_to_its_question_and_words_for_it_pass() {
        assert!(quick("Yes, please.", "Nova", Some(ASKED)).for_me());
        assert!(quick("No thanks", "Nova", Some(ASKED)).for_me());
        assert!(quick("Stop.", "Nova", Some(WEATHER)).for_me());
        assert!(quick("Thank you!", "Nova", None).for_me());
        assert!(quick("Another one.", "Nova", Some(WEATHER)).for_me());
        assert!(quick("Thanks, that is all.", "Nova", Some(WEATHER)).for_me());
        // Not a question: a short line is not an answer to anything.
        assert_eq!(
            quick("Yeah, totally.", "Nova", Some(WEATHER)),
            Verdict::Unsure
        );
    }

    #[test]
    fn a_lone_joining_word_is_not_a_request() {
        for heard in [
            "And...",
            "And",
            "So, um...",
            "But-",
            "Well, I...",
            "And then",
        ] {
            assert_eq!(
                quick(heard, "Nova", Some(ASKED)),
                Verdict::NotForMe("only joining words"),
                "{heard}"
            );
        }
        assert!(quick("Nova, and...", "Nova", Some(WEATHER)).for_me());
    }

    #[test]
    fn other_talk_is_left_to_the_model() {
        for heard in [
            "Did you pick up the kids already?",
            "I think we should leave at six, the traffic is bad.",
            "Honey, where did you put my keys?",
        ] {
            assert_eq!(
                quick(heard, "Nova", Some(WEATHER)),
                Verdict::Unsure,
                "{heard}"
            );
        }
    }

    #[test]
    fn without_a_model_rules_keep_requests_and_drop_chatter() {
        for heard in [
            "What about Saturday?",
            "Can you check Porto too?",
            "And how windy will it be?",
            "And tomorrow?",
        ] {
            assert!(by_rule(heard, Some(WEATHER)).for_me(), "{heard}");
        }
        // Talk about the answer is not taken for a question to the bot.
        assert!(!by_rule("The weakness.", Some("Helicopters have a weak spot.")).for_me());
        assert!(!by_rule("Is that degrees Celsius in Lisbon?", Some(WEATHER)).for_me());
        for heard in [
            "Did you pick up the kids already?",
            "I think we should leave at six, the traffic is bad.",
            "Honey, where did you put my keys?",
            "Yeah, I know, it's just that he never called back.",
            "You know what the AI in this house.",
        ] {
            assert!(!by_rule(heard, Some(WEATHER)).for_me(), "{heard}");
        }
    }

    #[test]
    fn the_question_holds_the_last_reply_and_the_line() {
        let (system, user) = question("Nova", Some(WEATHER), "What about Saturday?");
        assert!(system.contains("Nova"));
        assert!(user.contains("sunny tomorrow"));
        assert!(user.contains("What about Saturday?"));
        let long = "word ".repeat(400);
        let (_, user) = question("Nova", Some(&long), "hi");
        assert!(user.chars().count() < MAX_REPLY_CHARS + 200);
        let (system, _) = question("", None, "hi");
        assert!(system.contains("the assistant"));
    }

    #[test]
    fn being_told_it_was_not_meant_is_noticed() {
        for heard in [
            "i was not talking to you",
            "I wasn't talking to you!",
            "Not you, Nova.",
            "Sorry, I was talking to someone else.",
            "That wasn't for you.",
            "Nobody asked you.",
        ] {
            assert!(told_off(heard), "{heard}");
        }
        for heard in [
            "Are you talking to me?",
            "Can you tell me about yourself?",
            "Not yet.",
            "Is it for you or for me?",
        ] {
            assert!(!told_off(heard), "{heard}");
        }
    }

    #[test]
    fn being_told_off_reaches_the_bot_without_a_model() {
        assert!(quick("i was not talking to you", "Nova", Some(WEATHER)).for_me());
    }

    #[test]
    fn answers_are_read_as_yes_or_no() {
        assert_eq!(read_answer("Yes"), Some(true));
        assert_eq!(read_answer(" no."), Some(false));
        assert_eq!(
            read_answer("<think>hmm, yes maybe</think>\nNo"),
            Some(false)
        );
        assert_eq!(read_answer("Maybe"), None);
        assert_eq!(read_answer(""), None);
    }
}
