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

/// Words too common to tie a line to the bot's last answer.
const COMMON: &[&str] = &[
    "about",
    "after",
    "again",
    "also",
    "because",
    "been",
    "before",
    "being",
    "could",
    "does",
    "doing",
    "done",
    "even",
    "every",
    "from",
    "going",
    "gonna",
    "have",
    "here",
    "into",
    "just",
    "know",
    "like",
    "make",
    "maybe",
    "more",
    "much",
    "need",
    "only",
    "really",
    "right",
    "should",
    "some",
    "something",
    "sure",
    "take",
    "tell",
    "than",
    "that",
    "their",
    "them",
    "then",
    "there",
    "these",
    "they",
    "thing",
    "think",
    "this",
    "those",
    "time",
    "very",
    "want",
    "well",
    "were",
    "what",
    "when",
    "where",
    "which",
    "while",
    "will",
    "with",
    "would",
    "yeah",
    "your",
    "you're",
    "it's",
    "that's",
    "what's",
    "there's",
    "don't",
    "can't",
    "okay",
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
    let asked = last_reply.is_some_and(|reply| reply.trim_end().ends_with('?'));
    if asked && said.len() <= SHORT_ANSWER_WORDS {
        return Verdict::ForMe("a short answer to the bot's question");
    }
    Verdict::Unsure
}

/// Decides what [`quick`] could not, without a model: a line counts as for
/// the bot when it asks the bot for something ("can you", "what about"),
/// or picks up a word from what the bot just said. Talk with someone else
/// in the room seldom does either.
pub fn by_rule(heard: &str, last_reply: Option<&str>) -> Verdict {
    let said = words(heard);
    for opener in ASKING_OPENERS {
        let opener = words(opener);
        if said.starts_with(&opener) {
            return Verdict::ForMe("asks the bot for something");
        }
    }
    if let Some(reply) = last_reply {
        let reply = words(reply);
        let picked_up = said.iter().any(|word| {
            word.chars().count() >= 4
                && !COMMON.contains(&word.as_str())
                && reply.iter().any(|r| r == word)
        });
        if picked_up {
            return Verdict::ForMe("picks up what the bot said");
        }
    }
    Verdict::NotForMe("not asked of the bot and not about its answer")
}

/// Longest part of the bot's last reply put in the question, in characters:
/// its end is what the user answers.
const MAX_REPLY_CHARS: usize = 400;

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
         a call (\"I was muted\", \"share my screen\"), comments on {name} or its answer to \
         someone else, or is a remark not meant for it. Short commands about what it is doing \
         (\"skip this\", \"louder\", \"make it 6\") are for it. Answer with one word: yes or no."
    );
    let reply = last_reply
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
        });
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
            "Is that degrees Celsius in Lisbon?",
        ] {
            assert!(by_rule(heard, Some(WEATHER)).for_me(), "{heard}");
        }
        for heard in [
            "Did you pick up the kids already?",
            "I think we should leave at six, the traffic is bad.",
            "Honey, where did you put my keys?",
            "Yeah, I know, it's just that he never called back.",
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
