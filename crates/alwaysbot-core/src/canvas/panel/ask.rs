//! Which card a request is about: "world clock for Tokyo and London",
//! "builds from owner/name", "news from lwn.net". Only for words said on
//! the canvas or naming it.

use super::{clock, news};
use crate::canvas::feeds::{repository, Feed};

/// Words around the name of a card.
const AROUND: &[&str] = &[
    "a",
    "an",
    "the",
    "my",
    "me",
    "i",
    "please",
    "can",
    "you",
    "want",
    "need",
    "like",
    "show",
    "put",
    "up",
    "add",
    "open",
    "give",
    "make",
    "build",
    "create",
    "design",
    "card",
    "sheet",
    "widget",
    "panel",
    "new",
    "that",
    "which",
    "with",
    "to",
    "for",
    "of",
    "and",
    "some",
    "all",
    "control",
    "controls",
    "controlling",
    "controller",
    "live",
    "recent",
    "latest",
    "quick",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    Card(Feed),
    /// Asked for builds without saying whose.
    WhichBuilds,
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('\u{2019}', "'")
        .split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '/'))
                .to_string()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

/// `text` is one of `names` with only small words around it.
fn is(words: &[String], names: &[&str]) -> bool {
    let left: Vec<&str> = words
        .iter()
        .map(String::as_str)
        .filter(|w| !AROUND.contains(w))
        .collect();
    let left = left.join(" ");
    names.contains(&left.as_str())
}

/// What stands after the first of `marks`, as it was written.
fn after<'a>(text: &'a str, marks: &[&str]) -> Option<(&'a str, &'a str)> {
    let lower = text.to_ascii_lowercase();
    let (at, mark) = marks
        .iter()
        .filter_map(|mark| Some((lower.find(mark)?, mark)))
        .min()?;
    Some((&text[..at], text[at + mark.len()..].trim()))
}

fn parts(list: &str) -> Vec<String> {
    list.trim_end_matches(['.', '!', '?'])
        .replace(" and ", ",")
        .replace('&', ",")
        .split(',')
        .map(str::trim)
        .map(|part| part.trim_start_matches("and ").to_string())
        .filter(|part| !part.is_empty())
        .collect()
}

pub fn asked(text: &str) -> Option<Said> {
    let text = text.trim();
    let whole = words(text);
    let about = |names: &[&str]| is(&whole, names);
    let head = |names: &[&str]| {
        let (head, rest) = after(text, &[" from ", " for ", " of ", " with ", " in "])?;
        (is(&words(head), names) && !rest.is_empty()).then(|| rest.to_string())
    };

    if about(&[
        "timer",
        "focus timer",
        "timer focus",
        "focus",
        "pomodoro",
        "pomodoro timer",
        "countdown",
        "kitchen timer",
        "egg timer",
    ]) {
        return Some(Said::Card(Feed::Timer));
    }
    if whole
        .first()
        .is_some_and(|w| matches!(w.as_str(), "turn" | "mute" | "unmute" | "set"))
    {
        // A command, for the bot itself.
        return None;
    }
    if about(&[
        "",
        "volume",
        "sound",
        "bluetooth",
        "volume bluetooth",
        "do not disturb",
        "microphone",
        "this computer",
        "settings",
        "volume microphone",
    ]) && whole.iter().any(|w| {
        matches!(
            w.as_str(),
            "controls" | "volume" | "bluetooth" | "sound" | "microphone"
        )
    }) {
        return Some(Said::Card(Feed::Controls));
    }
    if about(&[
        "clipboard",
        "copies",
        "downloads",
        "clipboard downloads",
        "clipboard files",
        "clipboard history",
        "downloaded files",
        "copies downloads",
        "things i copied",
        "copied",
    ]) {
        return Some(Said::Card(Feed::Clips));
    }
    if about(&[
        "home",
        "house",
        "lights",
        "light",
        "home assistant",
        "smart home",
        "home lights",
        "lights home",
        "house lights",
        "thermostat",
        "heating",
        "lights thermostat",
        "devices",
        "home devices",
        "lamps",
        "lights plugs",
        "plugs",
    ]) {
        return Some(Said::Card(Feed::Home));
    }

    const CLOCK: &[&str] = &[
        "world clock",
        "world clocks",
        "time zones",
        "timezones",
        "world time",
    ];
    if about(CLOCK) {
        return Some(Said::Card(Feed::Clock { cities: Vec::new() }));
    }
    if let Some(list) = head(&[
        "world clock",
        "world clocks",
        "clock",
        "clocks",
        "time zones",
    ]) {
        let mut cities: Vec<String> = parts(&list).iter().map(|c| city(c)).collect();
        cities.truncate(clock::MAX_CITIES);
        return Some(Said::Card(Feed::Clock { cities }));
    }

    const NEWS: &[&str] = &[
        "news",
        "headlines",
        "news feed",
        "news feeds",
        "rss",
        "rss feed",
        "news headlines",
    ];
    if about(NEWS) {
        return Some(Said::Card(Feed::News { sites: Vec::new() }));
    }
    if let Some(list) = head(NEWS) {
        let sites: Option<Vec<String>> = parts(&list).iter().map(|s| news::site(s)).collect();
        // "News about the election" is for the brain.
        let mut sites = sites?;
        sites.truncate(news::MAX_SITES);
        return Some(Said::Card(Feed::News { sites }));
    }

    const BUILDS: &[&str] = &[
        "builds",
        "releases",
        "builds releases",
        "github builds",
        "github actions",
        "build status",
        "status",
        "actions",
        "ci",
    ];
    if let Some(repo) =
        head(BUILDS).and_then(|rest| repository(rest.trim_end_matches(['.', '?', '!'])))
    {
        return Some(Said::Card(Feed::Builds { repo }));
    }
    // "status" and "actions" alone say too little.
    about(&[
        "builds",
        "releases",
        "builds releases",
        "github builds",
        "github actions",
        "build status",
    ])
    .then_some(Said::WhichBuilds)
}

/// "new york" as "New York".
pub fn city(text: &str) -> String {
    let text = super::short(text.trim_end_matches(['.', '!', '?']), 60);
    if text.chars().any(char::is_uppercase) {
        return text;
    }
    text.split(' ')
        .map(crate::canvas::feeds::capital)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(text: &str) -> Option<Feed> {
        match asked(text)? {
            Said::Card(feed) => Some(feed),
            Said::WhichBuilds => None,
        }
    }

    #[test]
    fn cards_are_asked_for_by_name() {
        for (text, feed) in [
            ("timer", Feed::Timer),
            ("show me a focus timer", Feed::Timer),
            ("quick controls", Feed::Controls),
            ("make me a card to control the volume", Feed::Controls),
            ("clipboard", Feed::Clips),
            ("my recent downloads", Feed::Clips),
            ("make me a card that controls my lights", Feed::Home),
            ("home controls", Feed::Home),
            ("world clock", Feed::Clock { cities: vec![] }),
            (
                "World clock for tokyo, New York and London",
                Feed::Clock {
                    cities: ["Tokyo", "New York", "London"].map(str::to_string).to_vec(),
                },
            ),
            ("news", Feed::News { sites: vec![] }),
            (
                "headlines from lwn.net and https://a.example/rss",
                Feed::News {
                    sites: ["https://lwn.net/", "https://a.example/rss"]
                        .map(str::to_string)
                        .to_vec(),
                },
            ),
            (
                "builds from owner/name",
                Feed::Builds {
                    repo: "owner/name".to_string(),
                },
            ),
            (
                "show the builds and releases of https://github.com/owner/name",
                Feed::Builds {
                    repo: "owner/name".to_string(),
                },
            ),
        ] {
            assert_eq!(card(text), Some(feed), "{text}");
        }
        assert_eq!(asked("my builds"), Some(Said::WhichBuilds));
    }

    #[test]
    fn other_requests_are_left_alone() {
        for text in [
            "news about the election",
            "turn the lights off",
            "mute the microphone",
            "how do I build a home",
            "a card",
            "status",
            "the history of the clipboard",
            "a list for the house",
            "set a timer for 10 minutes",
            "compare three tents",
        ] {
            assert_eq!(asked(text), None, "{text}");
        }
    }
}
