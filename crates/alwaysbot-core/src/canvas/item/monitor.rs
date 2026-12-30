//! "Monitor 192.168.0.1", "ping it every 5 minutes", "tell me when the nas
//! at 192.168.0.9 goes down": looking after a device, a server or a site.
//! It is done by a watch of AlwaysBot's own, which goes on with the canvas
//! closed. A brain can only look while it answers.

use super::{Check, Item, Kind, Looks, Piece, Source};

/// Minutes between two looks when nothing is said.
pub const USUAL: u32 = 5;
const MOST: u32 = 24 * 60;

/// What is to be looked after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Monitor {
    pub check: Check,
    pub minutes: u32,
    /// It was asked for more often than that.
    pub sooner: bool,
    /// The words say to put it on the canvas.
    pub card: bool,
    /// The bot also says it when it goes down or comes back.
    pub out_loud: bool,
}

/// The local names that a device in the house goes by.
const AT_HOME: [&str; 6] = ["local", "lan", "home", "internal", "localdomain", "arpa"];

/// A word as something to look after: an address, a site, a server's port
/// or a path. `None` for any other word.
pub fn target(word: &str) -> Option<Check> {
    let word = word.trim_matches(|c: char| {
        matches!(
            c,
            '"' | '\'' | ',' | '.' | ';' | '?' | '!' | '(' | ')' | '\u{201c}' | '\u{201d}'
        )
    });
    let bare = !word.contains(['/', '\\', '@']);
    let named = word.split('.').count() >= 2
        && word.split('.').all(|part| {
            !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        });
    let last = word.rsplit('.').next().unwrap_or_default().to_lowercase();
    let what = if word.parse::<std::net::IpAddr>().is_ok()
        || (bare && named && AT_HOME.contains(&last.as_str()))
    {
        format!("ping:{}", word.to_lowercase())
    } else if bare && named && last.len() >= 2 && last.chars().all(|c| c.is_ascii_alphabetic()) {
        format!("https://{}", word.to_lowercase())
    } else {
        word.to_string()
    };
    let check = Check {
        name: String::new(),
        what,
        hours: 0,
    };
    check.looks().map(|_| check)
}

/// The address `text` is about, for a later "it".
pub fn address(text: &str) -> Option<Check> {
    let mut all = text.split_whitespace().filter_map(target);
    all.find(|check| check.looks() != Some(Looks::File))
}

/// Reads a request to look after something. `last` is what "it" means: the
/// address the user wrote before.
pub fn asked(text: &str, last: Option<&Check>) -> Option<Monitor> {
    let lower = text.to_lowercase().replace('\u{2019}', "'");
    let mut words: Vec<&str> = lower
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| matches!(c, ',' | '!' | '?' | ';' | '"' | '.')))
        .filter(|w| !w.is_empty())
        .collect();
    // "Hey Pixel, monitor …"
    if let Some((before, _)) = lower.split_once(',') {
        let count = before.split_whitespace().count();
        if count <= 3 && !VERBS.iter().any(|(verb, _)| before.contains(verb)) {
            words.drain(..count.min(words.len()));
        }
    }
    let polite = [
        "please", "can", "could", "would", "will", "you", "hey", "ok", "okay", "i", "want", "need",
        "i'd", "like", "to", "just", "and", "then", "now", "start", "go", "also",
    ];
    while words.first().is_some_and(|w| polite.contains(w)) {
        words.remove(0);
    }
    let said = words.join(" ");
    if words.len() > 40 {
        return None;
    }
    // What changes on a page is another matter.
    let content = [
        "change", "changes", "new", "price", "prices", "news", "posts", "post", "updates", "stock",
        "script", "code", "command",
    ];
    if words.iter().any(|w| content.contains(w)) {
        return None;
    }
    let pace = pace(&words);
    let tells = TELLS.iter().any(|tell| said.starts_with(tell)) && gone(&words);
    let verb = VERBS
        .iter()
        .find(|(verb, _)| said.starts_with(&format!("{verb} ")));
    let verb_len = match verb {
        // "Ping 192.168.0.1" is done once, by whoever can.
        Some((_, needs_more)) if *needs_more && pace.is_none() && !gone(&words) => return None,
        Some((verb, _)) => verb.split(' ').count(),
        None if tells => 0,
        None => return None,
    };
    let rest = &words[verb_len..];
    let named = rest.iter().find_map(|word| target(word));
    // A name without a dot is one only right after "ping".
    let single = || {
        let word = rest.first().filter(|_| said.contains("ping "))?;
        let name = word.len() > 1
            && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !matches!(
                *word,
                "it" | "that" | "this" | "the" | "my" | "me" | "every" | "them"
            );
        name.then(|| Check {
            name: String::new(),
            what: format!("ping:{word}"),
            hours: 0,
        })
    };
    let it = || {
        let means = rest
            .iter()
            .take(6)
            .any(|w| matches!(*w, "it" | "that" | "this" | "it's"));
        last.filter(|_| means).cloned()
    };
    let check = named.or_else(single).or_else(it)?;
    if check.looks() == Some(Looks::File) {
        return None;
    }
    let (minutes, sooner) = pace.unwrap_or((USUAL, false));
    let card = ["canvas", "card", "sheet", "light", "lights"];
    Some(Monitor {
        check,
        minutes,
        sooner,
        card: words.iter().any(|w| card.contains(w)),
        out_loud: said.contains("out loud") || words.contains(&"aloud"),
    })
}

/// How a request starts, and whether it also has to say how often or that
/// something goes down.
const VERBS: [(&str, bool); 11] = [
    ("monitor", false),
    ("keep monitoring", false),
    ("keep pinging", false),
    ("keep an eye on", false),
    ("keep checking", false),
    ("keep watching", false),
    ("begin monitoring", false),
    ("monitoring", false),
    ("ping", true),
    ("check", true),
    ("watch", true),
];

const TELLS: [&str; 6] = [
    "tell me",
    "alert me",
    "let me know",
    "warn me",
    "notify me",
    "say so",
];

/// Whether the words are about something going away or coming back.
fn gone(words: &[&str]) -> bool {
    let when = ["when", "if", "once", "whenever"];
    let Some(at) = words.iter().position(|w| when.contains(w)) else {
        return false;
    };
    let rest = &words[at + 1..];
    rest.iter().any(|w| {
        matches!(
            *w,
            "down" | "offline" | "unreachable" | "online" | "reachable" | "dies" | "dead"
        )
    }) || rest.windows(2).any(|two| {
        matches!(
            two[0],
            "goes" | "is" | "comes" | "it's" | "stops" | "gets" | "back"
        ) && matches!(
            two[1],
            "up" | "back" | "answering" | "responding" | "away" | "gone"
        )
    })
}

/// "Every 5 min", "every hour", "every half hour": the minutes, and whether
/// it was meant to be more often than a minute.
fn pace(words: &[&str]) -> Option<(u32, bool)> {
    let at = words.iter().position(|w| *w == "every" || *w == "each")?;
    let rest = &words[at + 1..];
    let first = *rest.first()?;
    let digits = first.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let (count, unit) = if !digits.is_empty() && digits.len() < first.len() {
        // "5min"
        (digits.parse::<f64>().ok()?, &first[digits.len()..])
    } else if let Ok(count) = first.parse::<f64>() {
        (count, *rest.get(1)?)
    } else {
        let spelled = [
            ("half", 0.5),
            ("other", 2.0),
            ("two", 2.0),
            ("three", 3.0),
            ("five", 5.0),
            ("ten", 10.0),
            ("fifteen", 15.0),
            ("twenty", 20.0),
            ("thirty", 30.0),
        ];
        match spelled.iter().find(|(word, _)| *word == first) {
            Some((_, count)) => {
                let next = rest.get(1).filter(|w| !matches!(**w, "a" | "an"));
                (*count, *next.or(rest.get(2))?)
            }
            None => (1.0, first),
        }
    };
    let minutes = match unit.trim_end_matches('s') {
        "sec" | "second" | "s" | "" => count / 60.0,
        "m" | "min" | "minute" => count,
        "h" | "hr" | "hour" => count * 60.0,
        "day" | "d" => count * 1440.0,
        _ => return None,
    };
    if !minutes.is_finite() || minutes <= 0.0 {
        return None;
    }
    Some(((minutes.round() as u32).clamp(1, MOST), minutes < 1.0))
}

impl Monitor {
    pub fn source(&self) -> Source {
        Source::Checks {
            checks: vec![self.check.clone()],
        }
    }

    /// The card for it.
    pub fn item(&self) -> Item {
        let mut item = lights(vec![self.check.clone()]);
        item.name = self.check.called();
        item.minutes = self.minutes as usize;
        item
    }

    /// What the bot says as it begins.
    pub fn line(&self) -> String {
        let name = self.check.called();
        let every = every(self.minutes);
        let sooner = match self.sooner {
            true => ", which is as often as I can",
            false => "",
        };
        let how = match self.check.looks() {
            Some(Looks::Ping) => "ping",
            _ => "check",
        };
        format!(
            "I'll {how} {name} {every}{sooner}, and tell you when it goes down or comes back. \
             Say \u{201c}stop watching {name}\u{201d} to end it."
        )
    }
}

/// "every minute", "every 5 minutes", "every 2 hours".
pub fn every(minutes: u32) -> String {
    match minutes {
        1 => "every minute".to_string(),
        60 => "every hour".to_string(),
        n if n % 60 == 0 => format!("every {} hours", n / 60),
        n => format!("every {n} minutes"),
    }
}

/// An item of status lights.
pub fn lights(checks: Vec<Check>) -> Item {
    Item::new(
        "Status",
        Source::Checks { checks },
        vec![Piece {
            title: "name".to_string(),
            value: "state".to_string(),
            detail: "detail".to_string(),
            ..Piece::new(Kind::Status)
        }],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looking_after_an_address_is_told_from_other_words() {
        let of = |text: &str| asked(text, None).map(|m| (m.check.what, m.minutes, m.card));
        let ip = || "ping:192.168.0.1".to_string();
        for (text, minutes, card) in [
            ("monitor 192.168.0.1", 5, false),
            ("Monitor 192.168.0.1.", 5, false),
            ("can you please monitor 192.168.0.1?", 5, false),
            ("Hey Pixel, monitor the router at 192.168.0.1", 5, false),
            ("ping 192.168.0.1 every 10 min", 10, false),
            ("ping 192.168.0.1 every 5min on the canvas", 5, true),
            ("keep pinging 192.168.0.1 every minute", 1, false),
            ("keep an eye on 192.168.0.1", 5, false),
            ("check 192.168.0.1 every half hour", 30, false),
            ("check 192.168.0.1 every 2 hours", 120, false),
            ("tell me when 192.168.0.1 goes down", 5, false),
            ("let me know if 192.168.0.1 stops answering", 5, false),
            ("watch 192.168.0.1 and tell me when it comes back", 5, false),
            ("i want you to monitor 192.168.0.1 every hour", 60, false),
        ] {
            assert_eq!(of(text), Some((ip(), minutes, card)), "{text}");
        }
        assert_eq!(of("monitor example.com").unwrap().0, "https://example.com");
        assert_eq!(of("monitor nas.local").unwrap().0, "ping:nas.local");
        assert_eq!(of("monitor nas:22 every 15 minutes").unwrap().0, "nas:22");
        assert_eq!(of("ping nas every 5 minutes").unwrap().0, "ping:nas");
        for text in [
            "ping 192.168.0.1",
            "how do i monitor 192.168.0.1",
            "is 192.168.0.1 up?",
            "what is 192.168.0.1",
            "ping it every 5 min",
            "ping me every 5 minutes",
            "tell me about 192.168.0.1",
            "tell me when it goes down",
            "check example.com every day for new posts",
            "write a script to monitor 192.168.0.1",
            "watch for mail from dana@example.com",
            "monitor my sleep",
            "monitor ~/build.log",
            "tell me when bitcoin goes above 80,000",
        ] {
            assert_eq!(of(text), None, "{text}");
        }
    }

    #[test]
    fn it_is_the_address_from_before() {
        let last = address("monitor 192.168.0.1").unwrap();
        for text in [
            "ping it every 5 min, make the monitor a canvas card",
            "tell me when it goes down",
            "monitor it",
            "keep pinging it",
        ] {
            let found = asked(text, Some(&last)).expect(text);
            assert_eq!(found.check, last, "{text}");
        }
        assert!(
            asked(
                "ping it every 5 min, make the monitor a canvas card",
                Some(&last)
            )
            .unwrap()
            .card
        );
        // With no word that means it.
        assert_eq!(asked("ping me every 5 minutes", Some(&last)), None);
        let quick = asked("ping it every 10 seconds", Some(&last)).unwrap();
        assert_eq!((quick.minutes, quick.sooner), (1, true));
        assert!(quick.line().contains("every minute, which is as often"));
        quick.item().check().unwrap();
        assert_eq!(quick.item().name, "192.168.0.1");
    }
}
