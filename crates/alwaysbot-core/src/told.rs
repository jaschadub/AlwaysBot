//! Facts the user plainly asked the bot to keep, read from their own words.
//!
//! Saving a fact normally takes a `[remember: …]` tag from the brain, and a
//! small local model often says "I will remember that" and leaves the tag
//! out, so nothing is saved. These rules are the safety net: when the reply
//! carried no such tag, what the user said is checked here. Pure text rules
//! for English that would rather miss a fact than save something nobody
//! asked for; the journal still picks up what they miss.

/// Longest fact kept, in characters; more is cut.
const MAX_FACT: usize = 300;
/// In a message longer than this, probably a pasted text, only the first
/// and the last sentence can ask for something.
const LONG_MESSAGE: usize = 400;

/// What a message asks to keep.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Told {
    /// The facts, worded for the list of remembered facts.
    pub facts: Vec<String>,
    /// "Remember that" with nothing before it: what they said last time is
    /// meant.
    pub earlier: bool,
}

/// Words that may come before the request itself.
const LEADS: &[&str] = &[
    "hey",
    "hi",
    "hello",
    "ok",
    "okay",
    "so",
    "and",
    "also",
    "oh",
    "well",
    "now",
    "just",
    "please",
    "kindly",
    "by the way",
    "btw",
];
/// Ways to turn the request into a question or a wish.
const WISHES: &[&str] = &[
    "can you",
    "could you",
    "would you",
    "will you",
    "i want you to",
    "i need you to",
    "i would like you to",
    "i'd like you to",
    "you should",
    "try to",
];
const ASKS: &[&str] = &[
    "remember",
    "don't forget",
    "do not forget",
    "never forget",
    "keep in mind",
    "make a note",
    "take note",
    "note",
    "memorize",
];
/// What follows "remember" when it is a question, a task or a memory shared
/// rather than a fact to keep.
const NOT_A_FACT: &[&str] = &[
    "to",
    "when",
    "how",
    "what",
    "why",
    "who",
    "where",
    "which",
    "if",
    "whether",
    "me",
    "us",
    "you",
    "last",
    "about",
    "anything",
    "everything",
    "i told",
    "i said",
    "i asked",
    "i mentioned",
    "we talked",
    "we said",
    "we discussed",
];
/// Endings that add nothing to a fact.
const TAILS: &[&str] = &[
    "please",
    "for me",
    "for later",
    "for next time",
    "for the future",
    "from now on",
    "forever",
    "by the way",
    "okay",
    "ok",
    "thanks",
    "thank you",
];
/// Words that show "my name is …" or "call me …" is not about a name.
const NOT_A_NAME: &[&str] = &[
    "a",
    "an",
    "the",
    "not",
    "on",
    "in",
    "at",
    "if",
    "when",
    "back",
    "later",
    "tomorrow",
    "tonight",
    "today",
    "again",
    "spelled",
    "misspelled",
    "missing",
    "wrong",
    "listed",
    "hard",
    "too",
    "very",
    "never",
    "what",
    "whatever",
    "anything",
    "crazy",
    "old",
    "maybe",
    "by",
    "for",
    "after",
    "before",
    "once",
    "as",
    "from",
    "also",
    "always",
    "still",
    "only",
    "about",
    "with",
    "soon",
    "asap",
    "now",
    "sometime",
    "anytime",
    "and",
    "or",
    "so",
    "to",
];

/// `text` without `prefix` when it starts with it as whole words, whatever
/// the case.
fn after<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    let rest = &text[prefix.len()..];
    let whole = !rest.starts_with(|c: char| c.is_alphanumeric() || c == '\'');
    (head.eq_ignore_ascii_case(prefix) && whole).then_some(rest)
}

/// [`after`], from the end.
fn before<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let at = text.len().checked_sub(suffix.len())?;
    let tail = text.get(at..)?;
    let rest = &text[..at];
    let whole = !rest.ends_with(|c: char| c.is_alphanumeric() || c == '\'');
    (tail.eq_ignore_ascii_case(suffix) && whole).then_some(rest)
}

fn starts_with_any(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| after(text, word).is_some())
}

fn trim_start(text: &str) -> &str {
    text.trim_start_matches(|c: char| c.is_whitespace() || ",;:-–—".contains(c))
}

fn trim_end(text: &str) -> &str {
    text.trim_end_matches(|c: char| c.is_whitespace() || ".,;:!?-–—".contains(c))
}

/// Takes `LEADS` and the bot's name off the start.
fn without_leads<'a>(mut text: &'a str, bot_name: &str) -> &'a str {
    text = trim_start(text);
    while let Some(rest) = LEADS
        .iter()
        .copied()
        .chain([bot_name.trim()])
        .filter(|lead| !lead.is_empty())
        .find_map(|lead| after(text, lead))
    {
        text = trim_start(rest);
    }
    text
}

/// Takes `TAILS`, the bot's name and closing punctuation off the end.
fn without_tails<'a>(mut text: &'a str, bot_name: &str) -> &'a str {
    text = trim_end(text);
    while let Some(rest) = TAILS
        .iter()
        .copied()
        // The name only after a comma: "the dog is called Pixel" keeps it.
        .find_map(|tail| before(text, tail))
        .or_else(|| {
            let name = bot_name.trim();
            (!name.is_empty())
                .then(|| before(text, name))
                .flatten()
                .filter(|rest| rest.trim_end().ends_with(','))
        })
    {
        text = trim_end(rest);
    }
    text
}

/// The sentences of `text`, each with its closing mark.
fn sentences(text: &str) -> Vec<&str> {
    const SHORT: &[&str] = &[
        "dr", "mr", "mrs", "ms", "st", "prof", "jr", "sr", "vs", "etc",
    ];
    let mut found = Vec::new();
    let mut start = 0;
    let mut marks = text.char_indices().peekable();
    while let Some((at, c)) = marks.next() {
        let ends = c == '\n'
            || (matches!(c, '.' | '!' | '?')
                && marks.peek().is_none_or(|(_, next)| next.is_whitespace()));
        if !ends {
            continue;
        }
        // "Dr. Silva" and "J. Doe" go on.
        let word = text[start..at]
            .rsplit(|c: char| !c.is_alphanumeric())
            .next()
            .unwrap_or_default();
        let shortened = c == '.'
            && marks.peek().is_some()
            && ((word.chars().count() == 1 && word.chars().all(char::is_uppercase) && word != "I")
                || SHORT.iter().any(|s| word.eq_ignore_ascii_case(s)));
        if !shortened {
            found.push(&text[start..at + c.len_utf8()]);
            start = at + c.len_utf8();
        }
    }
    found.push(&text[start..]);
    found
        .into_iter()
        .map(str::trim)
        .filter(|s| s.chars().any(char::is_alphanumeric))
        .collect()
}

/// Straight apostrophes, as the rules expect them.
fn plain(text: &str) -> String {
    text.replace(['’', '‘'], "'")
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|word| !word.is_empty())
}

/// Whether the words speak of the one who says them.
fn first_person(text: &str) -> bool {
    const OWN: &[&str] = &[
        "i", "i'm", "i've", "i'll", "i'd", "my", "mine", "me", "myself", "we", "we're", "we've",
        "our", "ours", "us",
    ];
    words(text).any(|word| OWN.iter().any(|own| word.eq_ignore_ascii_case(own)))
}

/// Whether a clause says something about its subject, unlike "my name".
fn says_something(clause: &str) -> bool {
    const LINKS: &[&str] = &["is", "are", "was", "were", "has", "have", "it's", "means"];
    let own = ["i", "i'm", "i've", "i'll", "i'd", "we", "we're", "we've"];
    let many = words(clause).count() >= 2;
    many && (starts_with_any(clause, &own)
        || clause.contains([',', ':', '='])
        || words(clause)
            .skip(1)
            .any(|word| LINKS.iter().any(|link| word.eq_ignore_ascii_case(link))))
}

/// The user's words as a fact about them: "my sister is Ana" becomes "the
/// user's sister is Ana". Where that would take grammar, their words are
/// quoted instead, so nothing is bent.
fn as_fact(clause: &str) -> String {
    let clause = clause.split_whitespace().collect::<Vec<_>>().join(" ");
    let clause = trim_end(trim_start(&clause));
    const SWAPS: &[(&str, &str)] = &[
        ("my", "the user's"),
        ("i'm", "the user is"),
        ("i am", "the user is"),
        ("i was", "the user was"),
        ("i've", "the user has"),
        ("i have", "the user has"),
        ("i can", "the user can"),
        ("i can't", "the user can't"),
        ("i don't", "the user doesn't"),
        ("i do not", "the user does not"),
        ("i'll", "the user will"),
        ("i will", "the user will"),
    ];
    let swapped = SWAPS.iter().find_map(|(own, theirs)| {
        let mut rest = after(clause, own)?.to_string();
        // "my nickname, it's Ziggy"
        for joint in [", it's ", ", it is ", ", which is "] {
            rest = rest.replacen(joint, " is ", 1);
        }
        (rest.starts_with(' ') && !first_person(&rest)).then(|| format!("{theirs}{rest}"))
    });
    let mut fact = match swapped {
        Some(fact) => fact,
        None if first_person(clause) => {
            format!("the user said: \"{}\"", clause.replace('"', "'"))
        }
        None => clause.to_string(),
    };
    if fact.chars().count() > MAX_FACT {
        fact = fact.chars().take(MAX_FACT - 1).collect();
        fact.push('…');
    }
    fact
}

/// What the user is called, when the sentence says just that.
fn naming(sentence: &str, bot_name: &str) -> Option<String> {
    if sentence.ends_with('?') {
        return None;
    }
    const NAMINGS: &[(&str, &str)] = &[
        ("my name is", "the user's name is"),
        ("my name's", "the user's name is"),
        ("my full name is", "the user's full name is"),
        ("my first name is", "the user's first name is"),
        ("my last name is", "the user's last name is"),
        ("my nickname is", "the user's nickname is"),
        ("my nickname's", "the user's nickname is"),
        ("my pronouns are", "the user's pronouns are"),
        ("call me", "call the user"),
        ("you can call me", "call the user"),
        ("you may call me", "call the user"),
        ("i go by", "the user goes by"),
        ("i want to be called", "call the user"),
        ("i'd like to be called", "call the user"),
    ];
    let text = without_leads(sentence, bot_name);
    let (rest, theirs) = NAMINGS
        .iter()
        .find_map(|(own, theirs)| Some((after(text, own)?, theirs)))?;
    let mut name = trim_start(rest);
    for joint in [",", ";", " and ", " but ", " so ", " - ", " – ", " — "] {
        name = name.split(joint).next().unwrap_or_default();
    }
    let name = without_tails(name, "");
    let fits = (1..=4).contains(&name.split_whitespace().count())
        && name.chars().count() <= 60
        && !starts_with_any(name, NOT_A_NAME)
        && !first_person(name);
    fits.then(|| format!("{theirs} {name}"))
}

/// What a sentence asks to keep.
enum Ask {
    /// This clause.
    Clause(String),
    /// "Remember that": what was said just before.
    Before,
}

fn ask(sentence: &str, bot_name: &str) -> Option<Ask> {
    let question = sentence.ends_with('?');
    let mut text = without_leads(sentence, bot_name);
    let mut wished = false;
    if let Some(rest) = WISHES.iter().find_map(|wish| after(text, wish)) {
        wished = true;
        text = without_leads(rest, bot_name);
    }
    // "Remember my name?" asks; only "can you remember that …?" tells.
    if question && !wished {
        return None;
    }
    if let Some(rest) = ASKS.iter().find_map(|ask| after(text, ask)) {
        let mut rest = without_leads(without_tails(rest, bot_name), "");
        if let Some(more) = after(rest, "the following").or_else(|| after(rest, "of")) {
            rest = trim_start(more);
        }
        if ["that", "this", "it"]
            .iter()
            .any(|word| rest.eq_ignore_ascii_case(word))
            || rest.is_empty()
        {
            // "Note." or "Remember!" alone points at nothing.
            return (!rest.is_empty()).then_some(Ask::Before);
        }
        let mut told = false;
        if let Some(more) = after(rest, "that") {
            // "Remember that is my seat" keeps its subject.
            if !starts_with_any(trim_start(more), &["is", "was", "one"]) {
                rest = trim_start(more);
                told = !question;
            }
        } else if let Some(more) = after(rest, "this").filter(|more| more.starts_with([':', ','])) {
            rest = trim_start(more);
            told = true;
        }
        let kept = !starts_with_any(rest, NOT_A_FACT)
            && (says_something(rest) || (told && words(rest).count() >= 2));
        return kept.then(|| Ask::Clause(rest.to_string()));
    }
    // "My nickname is Ziggy, please remember that."
    let end = without_tails(sentence, bot_name);
    let clause = ["that", "this", "it"].iter().find_map(|word| {
        let rest = before(end, word)?.trim_end();
        ["remember", "don't forget", "do not forget"]
            .iter()
            .find_map(|ask| before(rest, ask))
    })?;
    let mut clause = clause.trim_end();
    while let Some(rest) = ["please", "and", "so", "can you", "could you", "will you"]
        .iter()
        .find_map(|word| before(clause, word))
    {
        clause = rest.trim_end();
    }
    let clause = clause.strip_suffix([',', ';', ':', '-', '–', '—'])?;
    let clause = without_leads(clause, bot_name);
    says_something(clause).then(|| Ask::Clause(clause.to_string()))
}

/// What `said` plainly asks the bot to keep: "remember that …", "don't
/// forget that …", "… Please remember that.", and what the user is called.
pub fn asked(said: &str, bot_name: &str) -> Told {
    let said = plain(said);
    let all = sentences(&said);
    let long = said.chars().count() > LONG_MESSAGE;
    let mut told = Told::default();
    let mut add = |fact: String| {
        if !told.facts.contains(&fact) {
            told.facts.push(fact);
        }
    };
    let mut earlier = false;
    for (i, sentence) in all.iter().copied().enumerate() {
        if long && i != 0 && i + 1 != all.len() {
            continue;
        }
        match ask(sentence, bot_name) {
            Some(Ask::Clause(clause)) => {
                // "Remember that my name is Robin" reads as a name does.
                add(naming(&clause, bot_name).unwrap_or_else(|| as_fact(&clause)));
            }
            Some(Ask::Before) => match i.checked_sub(1).map(|before| all[before]) {
                Some(before) if !before.ends_with('?') => {
                    let before = without_leads(before, bot_name);
                    add(naming(before, bot_name).unwrap_or_else(|| as_fact(before)));
                }
                Some(_) => {}
                None => earlier = true,
            },
            None if !long => {
                if let Some(fact) = naming(sentence, bot_name) {
                    add(fact);
                }
            }
            None => {}
        }
    }
    told.earlier = earlier && told.facts.is_empty();
    told
}

/// The user's own words for a fact the brain tagged too briefly. A tag whose
/// words are all inside one of the facts the user asked to keep, and fewer
/// of them, has lost what the fact is about: "oolong" for "my favorite tea
/// is oolong". `None` keeps the tag as it is.
pub fn fuller(tagged: &str, asked: &[String]) -> Option<String> {
    let lower = |text: &str| -> Vec<String> {
        words(&plain(text))
            .map(|word| word.to_lowercase())
            .collect()
    };
    let tag = lower(tagged);
    if tag.is_empty() {
        return None;
    }
    asked
        .iter()
        .find(|fact| {
            let fact = lower(fact);
            fact.len() > tag.len() && tag.iter().all(|word| fact.contains(word))
        })
        .cloned()
}

/// Whether the bot's reply says it will remember something.
pub fn promised(reply: &str) -> bool {
    const PROMISES: &[&str] = &[
        "i won't forget",
        "i will not forget",
        "i'll never forget",
        "i will never forget",
        "i'll make a note",
        "i will make a note",
        "i've made a note",
        "i have made a note",
        "i've remembered",
        "i have remembered",
        "i've saved",
        "i have saved",
        "committed to memory",
        "i'll keep that in my memory",
    ];
    let reply = plain(reply).to_lowercase();
    // "I'll remember", "I will absolutely remember", "I'll be sure to remember".
    let will = ["i'll ", "i will "].iter().any(|will| {
        reply.split(will).skip(1).any(|rest| {
            words(rest)
                .take(5)
                .take_while(|word| !matches!(*word, "not" | "never"))
                .any(|word| word == "remember")
        })
    });
    will || PROMISES.iter().any(|promise| reply.contains(promise))
}

/// A short message in which the user tells something of their own, as a
/// fact: what a promise to remember must have been about. Questions and
/// messages about nothing of theirs give nothing.
pub fn statement(said: &str, bot_name: &str) -> Option<String> {
    let said = plain(said);
    let said = without_leads(&said, bot_name);
    let telling = !said.contains(['?', '\n'])
        && said.chars().count() <= LONG_MESSAGE / 2
        && first_person(said)
        && says_something(said)
        && !starts_with_any(said, ASKING);
    telling.then(|| naming(said, bot_name).unwrap_or_else(|| as_fact(said)))
}

/// Openings of questions and requests, for speech written down without a
/// question mark.
const ASKING: &[&str] = &[
    "what", "when", "where", "who", "why", "how", "which", "do", "does", "did", "can", "could",
    "would", "will", "should", "is", "are", "am", "tell", "show", "give", "remind", "set", "read",
    "find", "search", "look", "open", "play", "write", "remember", "forget", "don't",
];

/// What the last message told, for a "remember that" on its own.
pub fn earlier(said: &str, bot_name: &str) -> Option<String> {
    let said = plain(said);
    let last = without_leads(sentences(&said).last().copied()?, bot_name);
    let telling = !last.ends_with('?')
        && says_something(last)
        && (first_person(last) || !starts_with_any(last, ASKING));
    telling.then(|| naming(last, bot_name).unwrap_or_else(|| as_fact(last)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(said: &str) -> Vec<String> {
        asked(said, "Pixel").facts
    }

    #[test]
    fn what_the_user_asks_to_remember_is_kept() {
        for (said, fact) in [
            // The words of the bug report.
            (
                "My nickname is Ziggy. Please remember that.",
                "the user's nickname is Ziggy",
            ),
            (
                "My nickname is Ziggy, please remember that!",
                "the user's nickname is Ziggy",
            ),
            (
                "Please remember my nickname, it's Ziggy.",
                "the user's nickname is Ziggy",
            ),
            (
                "Remember my nickname is Ziggy",
                "the user's nickname is Ziggy",
            ),
            (
                "hey pixel, can you remember that my sister's birthday is on March 3?",
                "the user's sister's birthday is on March 3",
            ),
            (
                "Don’t forget that I’m allergic to peanuts, please.",
                "the user is allergic to peanuts",
            ),
            (
                "Remember that I take my coffee black",
                "the user said: \"I take my coffee black\"",
            ),
            (
                "remember: the spare key is under the blue pot",
                "the spare key is under the blue pot",
            ),
            (
                "Remember that Ana hates onions. What's the weather?",
                "Ana hates onions",
            ),
            (
                "Remember this: the gate code is 4417.",
                "the gate code is 4417",
            ),
            (
                "Remember that my doctor is Dr. Silva.",
                "the user's doctor is Dr. Silva",
            ),
            (
                "I live in Porto. Remember that for next time.",
                "the user said: \"I live in Porto\"",
            ),
        ] {
            assert_eq!(facts(said), [fact], "{said}");
        }
    }

    #[test]
    fn what_the_user_is_called_is_kept_without_asking() {
        for (said, fact) in [
            ("My name is Robin.", "the user's name is Robin"),
            ("hi, my name's Robin", "the user's name is Robin"),
            (
                "My name is Robin and I live in Porto",
                "the user's name is Robin",
            ),
            ("Call me Ziggy from now on.", "call the user Ziggy"),
            ("you can call me Zig", "call the user Zig"),
            ("I go by Max.", "the user goes by Max"),
            (
                "my pronouns are they/them",
                "the user's pronouns are they/them",
            ),
        ] {
            assert_eq!(facts(said), [fact], "{said}");
        }
    }

    #[test]
    fn questions_tasks_and_small_talk_keep_nothing() {
        for said in [
            "Do you remember my nickname?",
            "Do you remember that?",
            "I don't remember that",
            "I remember when phones had cords.",
            "Remember my name?",
            "Can you remember my name?",
            "Can you remember what I told you?",
            "remember when we talked about boats",
            "Remember I told you about the boat",
            "Remember to buy milk",
            "don't forget to call mom",
            "Don't forget me",
            "remember the milk",
            "Note",
            "What is my name?",
            "What does it mean to remember that something is gone?",
            "call me a taxi",
            "Call me back later",
            "my name is on the list",
            "my name is not Bob",
            "Translate \"my name is Robin\" into French",
            "What is five plus six?",
            "",
            "...",
            "é",
        ] {
            assert_eq!(asked(said, "Pixel"), Told::default(), "{said}");
        }
    }

    #[test]
    fn remember_that_alone_means_the_message_before() {
        for said in [
            "Remember that.",
            "please remember it",
            "Pixel, remember this!",
        ] {
            assert!(asked(said, "Pixel").earlier, "{said}");
        }
        assert_eq!(
            earlier("Hello. The wifi is called Attic.", "Pixel").as_deref(),
            Some("The wifi is called Attic")
        );
        assert_eq!(earlier("What is the wifi called?", "Pixel"), None);
    }

    #[test]
    fn a_pasted_text_does_not_name_the_user() {
        let letter = format!(
            "{} My name is Bob. {}",
            "Dear all. ".repeat(30),
            "Bye. ".repeat(40)
        );
        assert_eq!(asked(&letter, "Pixel"), Told::default());
    }

    #[test]
    fn promises_and_what_they_were_about() {
        assert!(promised(
            "Hello! I will remember that your nickname is Ziggy."
        ));
        assert!(promised("Got it, I’ll remember."));
        assert!(promised("I will absolutely remember that."));
        assert!(!promised("I will not remember that."));
        assert!(!promised("I remember you said that."));
        assert!(!promised("Your nickname is Ziggy."));
        assert_eq!(
            statement("I'm vegetarian, by the way", "Pixel").as_deref(),
            Some("the user is vegetarian, by the way")
        );
        for said in [
            "What's my name?",
            "tell me about my horoscope",
            "nice weather today",
            "do you know my sister",
        ] {
            assert_eq!(statement(said, "Pixel"), None, "{said}");
        }
    }

    #[test]
    fn long_facts_are_cut() {
        let said = format!("Remember that the list is {}", "é".repeat(500));
        assert_eq!(facts(&said)[0].chars().count(), MAX_FACT);
    }

    #[test]
    fn a_tag_that_lost_its_subject_gives_way_to_the_users_words() {
        let asked = asked("Please remember that my favorite tea is oolong.", "Nova").facts;
        assert_eq!(asked, vec!["the user's favorite tea is oolong".to_string()]);
        assert_eq!(fuller("oolong", &asked), Some(asked[0].clone()));
        assert_eq!(fuller("Oolong tea", &asked), Some(asked[0].clone()));
        // A tag in its own words, or one that says more, is kept.
        assert_eq!(fuller("likes oolong", &asked), None);
        assert_eq!(fuller("the user's favorite tea is oolong", &asked), None);
        assert_eq!(fuller("oolong", &[]), None);
    }
}
