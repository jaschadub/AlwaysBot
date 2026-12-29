//! Answer cards: a short answer the pet holds up instead of a line of text,
//! such as the weather as a picture and a number.
//!
//! A brain asks for one with a tag like `[card: rain | 12° | Rain in Berlin
//! until four]`: a picture from a fixed set, a big value and a short line
//! under it. Everything in it comes from the model, so the front ends show
//! it as plain text only, cut to a size that fits on the card.

use std::fmt;
use std::str::FromStr;

use serde::Serialize;

/// The big value on the card is cut to this many characters.
pub const MAX_BIG: usize = 16;
/// The line under it is cut to this many characters.
pub const MAX_SMALL: usize = 60;

/// Words that make a card a weather report, whatever its picture.
const WEATHER_WORDS: &[&str] = &[
    "weather",
    "sunny",
    "cloudy",
    "overcast",
    "rain",
    "rainy",
    "raining",
    "showers",
    "drizzle",
    "snow",
    "snowy",
    "snowing",
    "storm",
    "stormy",
    "thunder",
    "thunderstorm",
    "fog",
    "foggy",
    "mist",
    "misty",
    "windy",
    "humid",
    "humidity",
    "forecast",
];

/// The line on a card whose value no tool looked up.
pub const NOT_AVAILABLE: &str = "not available: no tool looked it up";

/// AlwaysBot's own tools that cannot give a value such as the weather:
/// files and places. Any other tool that ran (the weather, a web lookup, a
/// tool the user added) may have.
const NO_VALUE_TOOLS: &[&str] = &["list_files", "read_file", "grep_files", "find_place"];

/// The picture on a card. Only these exist, so a model cannot put anything
/// else on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CardIcon {
    Sun,
    Partly,
    Cloud,
    Rain,
    Snow,
    Storm,
    Fog,
    Wind,
    Clock,
    Calendar,
    Note,
    Star,
    Check,
    Info,
}

impl CardIcon {
    pub const ALL: [CardIcon; 14] = [
        CardIcon::Sun,
        CardIcon::Partly,
        CardIcon::Cloud,
        CardIcon::Rain,
        CardIcon::Snow,
        CardIcon::Storm,
        CardIcon::Fog,
        CardIcon::Wind,
        CardIcon::Clock,
        CardIcon::Calendar,
        CardIcon::Note,
        CardIcon::Star,
        CardIcon::Check,
        CardIcon::Info,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            CardIcon::Sun => "sun",
            CardIcon::Partly => "partly",
            CardIcon::Cloud => "cloud",
            CardIcon::Rain => "rain",
            CardIcon::Snow => "snow",
            CardIcon::Storm => "storm",
            CardIcon::Fog => "fog",
            CardIcon::Wind => "wind",
            CardIcon::Clock => "clock",
            CardIcon::Calendar => "calendar",
            CardIcon::Note => "note",
            CardIcon::Star => "star",
            CardIcon::Check => "check",
            CardIcon::Info => "info",
        }
    }

    /// Pictures that stand for a value from outside, such as the weather,
    /// which a model can only know from a tool that ran.
    pub fn needs_a_lookup(self) -> bool {
        matches!(
            self,
            CardIcon::Sun
                | CardIcon::Partly
                | CardIcon::Cloud
                | CardIcon::Rain
                | CardIcon::Snow
                | CardIcon::Storm
                | CardIcon::Fog
                | CardIcon::Wind
        )
    }

    /// Words the picture alone says.
    fn pictured(self) -> &'static [&'static str] {
        match self {
            CardIcon::Sun => &["sunny"],
            CardIcon::Partly => &["partly", "cloudy"],
            CardIcon::Cloud => &["cloudy"],
            CardIcon::Rain => &["rain", "rainy", "raining"],
            CardIcon::Snow => &["snow", "snowy", "snowing"],
            CardIcon::Storm => &["stormy"],
            CardIcon::Fog => &["fog", "foggy"],
            CardIcon::Wind => &["windy"],
            _ => &[],
        }
    }

    /// The picture as one character, for the terminal.
    pub fn symbol(self) -> &'static str {
        match self {
            CardIcon::Sun => "☀",
            CardIcon::Partly => "⛅",
            CardIcon::Cloud => "☁",
            CardIcon::Rain => "☂",
            CardIcon::Snow => "❄",
            CardIcon::Storm => "⚡",
            CardIcon::Fog => "≋",
            CardIcon::Wind => "≈",
            CardIcon::Clock => "◷",
            CardIcon::Calendar => "▦",
            CardIcon::Note => "✎",
            CardIcon::Star => "★",
            CardIcon::Check => "✓",
            CardIcon::Info => "i",
        }
    }
}

impl fmt::Display for CardIcon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for CardIcon {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, ()> {
        let wanted = s.trim().to_ascii_lowercase();
        let alias = match wanted.as_str() {
            "sunny" | "clear" => "sun",
            "partly cloudy" | "partly_cloudy" => "partly",
            "cloudy" | "overcast" => "cloud",
            "rainy" | "showers" | "drizzle" => "rain",
            "snowy" => "snow",
            "thunder" | "thunderstorm" => "storm",
            "mist" | "haze" => "fog",
            "windy" => "wind",
            "time" | "timer" => "clock",
            "date" => "calendar",
            "fact" | "memory" => "star",
            "done" | "ok" => "check",
            other => other,
        };
        CardIcon::ALL
            .into_iter()
            .find(|icon| icon.as_str() == alias)
            .ok_or(())
    }
}

/// A short answer to hold up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Card {
    pub icon: CardIcon,
    /// The value in large type, such as "12°" or "3:40".
    pub big: String,
    /// One short line under it; may be empty.
    pub small: String,
}

impl Card {
    /// Reads a tag body after `card:`, such as `rain | 12° | Rain until 4`.
    /// The picture may be left out (`12° | Rain until 4`), and an unknown
    /// picture becomes [`CardIcon::Info`]. `None` when there is no value.
    pub fn parse(body: &str) -> Option<Card> {
        let parts: Vec<&str> = body.split('|').map(str::trim).collect();
        let (icon, big, small) = match parts.as_slice() {
            [big] => (CardIcon::Info, *big, ""),
            [first, second] => match first.parse::<CardIcon>() {
                Ok(icon) => (icon, *second, ""),
                Err(()) => (CardIcon::Info, *first, *second),
            },
            [icon, big, rest @ ..] => (
                icon.parse().unwrap_or(CardIcon::Info),
                *big,
                // A `|` in the line itself stays part of the line.
                rest.first().copied().unwrap_or(""),
            ),
            [] => return None,
        };
        let small = if parts.len() > 3 {
            parts[2..].join(" | ")
        } else {
            small.to_string()
        };
        let big = plain(big, MAX_BIG);
        if big.is_empty() {
            return None;
        }
        Some(Card {
            icon,
            big,
            small: plain(&small, MAX_SMALL),
        })
    }

    /// The card that stands in for a value no tool looked up: the model's
    /// guess is not shown at all.
    pub fn not_available(icon: CardIcon) -> Card {
        Card {
            icon,
            big: "n/a".to_string(),
            small: NOT_AVAILABLE.to_string(),
        }
    }

    /// Whether the card holds a value from outside that only a lookup can
    /// give: a weather picture, or the weather in words or degrees under
    /// any picture ("15°C · Cloudy" on an info card).
    pub fn needs_a_lookup(&self) -> bool {
        if self.icon.needs_a_lookup() {
            return true;
        }
        let text = format!("{} {}", self.big, self.small).to_lowercase();
        text.contains('°')
            || text
                .split(|c: char| !c.is_alphabetic())
                .any(|word| WEATHER_WORDS.contains(&word))
    }

    /// Whether a card of this kind may be shown as it is, given the tools
    /// that really ran for the reply (`None`: the brain does not say). A
    /// weather value needs a tool that could have looked it up.
    pub fn backed_by(&self, tools_ran: Option<&[String]>) -> bool {
        if !self.needs_a_lookup() {
            return true;
        }
        match tools_ran {
            None => true,
            Some(tools) => tools
                .iter()
                .any(|tool| !NO_VALUE_TOOLS.contains(&tool.as_str())),
        }
    }

    /// The card with its clock times written the `hours` way, whatever way
    /// the model wrote them. `now` (hour, minute) settles a bare "3:40" on
    /// a clock card, which shows the time.
    pub fn in_hours(mut self, hours: crate::hours::Hours, now: (u32, u32)) -> Card {
        let near = (self.icon == CardIcon::Clock).then_some(now);
        self.big = plain(&crate::hours::rewrite(&self.big, hours, near), MAX_BIG);
        self.small = plain(&crate::hours::rewrite(&self.small, hours, None), MAX_SMALL);
        self
    }

    /// Whether the card already shows all that `sentence` says, so that
    /// writing it next to the card would only repeat it. Any word or number
    /// that is not on the card means no.
    pub fn repeats(&self, sentence: &str) -> bool {
        if sentence.contains('?') {
            return false;
        }
        let shown = words(&format!("{} {}", self.big, self.small));
        let pictured = self.icon.pictured();
        let mut said = words(sentence);
        said.retain(|word| !FILLER.contains(&word.as_str()));
        !said.is_empty()
            && said
                .iter()
                .all(|word| shown.contains(word) || pictured.contains(&word.as_str()))
    }

    /// The card on one line, for the terminal and the chat log.
    pub fn line(&self) -> String {
        if self.small.is_empty() {
            format!("{} {}", self.icon.symbol(), self.big)
        } else {
            format!("{} {} · {}", self.icon.symbol(), self.big, self.small)
        }
    }
}

/// Words that carry nothing of an answer, so a sentence may have them when
/// a card does not. Words that change what is said, such as "not", "about"
/// or "tomorrow", must never be here.
const FILLER: &[&str] = &[
    "a",
    "an",
    "and",
    "are",
    "at",
    "currently",
    "date",
    "day",
    "degrees",
    "in",
    "is",
    "it",
    "now",
    "of",
    "on",
    "right",
    "rolled",
    "s",
    "the",
    "there",
    "time",
    "today",
    "with",
    "you",
];

/// The words of `text`, in small letters: numbers whole, with their sign
/// ("12:33", "-5"), and months in short.
fn words(text: &str) -> Vec<String> {
    let text = text
        .to_lowercase()
        .replace("a.m.", "am")
        .replace("p.m.", "pm")
        .replace('\u{2212}', "-");
    let chars: Vec<char> = text.chars().collect();
    let digit = |at: usize| chars.get(at).is_some_and(char::is_ascii_digit);
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    for (at, &c) in chars.iter().enumerate() {
        let before = at.checked_sub(1);
        let inside = before.is_some_and(digit) && digit(at + 1) && matches!(c, ':' | '.' | ',');
        let sign = c == '-' && digit(at + 1) && !before.is_some_and(|b| chars[b].is_alphanumeric());
        // "33pm" is a number and a word.
        let turns = before.is_some_and(|b| chars[b].is_ascii_digit() != c.is_ascii_digit())
            && c.is_alphanumeric()
            && !word.ends_with(['-', ':', '.', ',']);
        if turns {
            words.push(std::mem::take(&mut word));
        }
        if c.is_alphanumeric() || inside || sign || matches!(c, '%' | '$' | '€' | '£') {
            word.push(c);
        } else {
            words.push(std::mem::take(&mut word));
        }
    }
    words.push(word);
    words.retain(|word| !word.is_empty());
    for word in &mut words {
        const MONTHS: [&str; 11] = [
            "january",
            "february",
            "march",
            "april",
            "june",
            "july",
            "august",
            "september",
            "october",
            "november",
            "december",
        ];
        if MONTHS.contains(&word.as_str()) {
            word.truncate(3);
        }
    }
    words
}

/// Printable text on one line, cut to `max` characters.
pub fn plain(text: &str, max: usize) -> String {
    let flat: String = crate::text::clean_controls(text)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let mut cut: String = flat.chars().take(max.saturating_sub(1)).collect();
    cut = cut.trim_end().to_string();
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_weather_value_needs_a_tool_that_could_look_it_up() {
        let card = Card::parse("sun | 18° | Clear in Lisbon").unwrap();
        let tools = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert!(card.backed_by(None));
        assert!(!card.backed_by(Some(&[])));
        assert!(!card.backed_by(Some(&tools(&["find_place"]))));
        assert!(card.backed_by(Some(&tools(&["find_place", "weather"]))));
        assert!(card.backed_by(Some(&tools(&["my_api"]))));
        let clock = Card::parse("clock | 3:40 | in Lisbon").unwrap();
        assert!(clock.backed_by(Some(&[])));
        let info = Card::parse("15°C | Cloudy").unwrap();
        assert_eq!(info.icon, CardIcon::Info);
        assert!(!info.backed_by(Some(&[])));
        let words = Card::parse("info | Light rain | until four").unwrap();
        assert!(!words.backed_by(Some(&[])));
        let answer = Card::parse("info | 42 | the answer").unwrap();
        assert!(answer.backed_by(Some(&[])));
        let stand_in = Card::not_available(card.icon);
        assert_eq!(stand_in.big, "n/a");
        assert!(!stand_in.line().contains("18"));
    }

    #[test]
    fn knows_when_a_sentence_only_repeats_the_card() {
        let card = |body: &str| Card::parse(body).unwrap();
        for (body, sentence) in [
            ("clock | 12:33 PM | Tuesday, December 29", "It's 12:33 PM."),
            (
                "clock | 12:33 PM | Tuesday, December 29",
                "It\u{2019}s 12:33pm right now.",
            ),
            ("clock | 14:05 | Tokyo", "The time in Tokyo is 14:05."),
            (
                "calendar | Dec 29 | Tuesday, 2026",
                "It's Tuesday, December 29.",
            ),
            (
                "rain | 12° | Berlin until four",
                "It is 12 degrees and raining in Berlin until four.",
            ),
            ("snow | -5° | Oslo", "It's -5° in Oslo."),
            ("check | Heads | coin flip", "Heads."),
            ("check | 4 | one die", "You rolled a 4."),
        ] {
            assert!(card(body).repeats(sentence), "{body}: {sentence}");
        }
        for (body, sentence) in [
            ("clock | 12:33 PM | Tuesday, December 29", "It's 12:34 PM."),
            (
                "clock | 12:33 PM | Tuesday, December 29",
                "It's 12:33 PM, time for lunch.",
            ),
            (
                "clock | 12:33 PM | Tuesday, December 29",
                "It's 12:33 PM in Tokyo.",
            ),
            ("calendar | Dec 29 | Tuesday, 2026", "It's December 2."),
            ("rain | 12° | Rain until four", "Take an umbrella."),
            ("rain | 12° | Berlin", "It's not raining in Berlin."),
            ("snow | -5° | Oslo", "It's 5° in Oslo."),
            ("sun | 21° | Sunday", "It is 21° tomorrow."),
            ("star | 42 | everything", "42?"),
            ("star | 42 | everything", "Here it is:"),
            ("star | 42 | everything", ""),
        ] {
            assert!(!card(body).repeats(sentence), "{body}: {sentence}");
        }
    }

    fn card(icon: CardIcon, big: &str, small: &str) -> Option<Card> {
        Some(Card {
            icon,
            big: big.to_string(),
            small: small.to_string(),
        })
    }

    #[test]
    fn reads_all_three_parts() {
        assert_eq!(
            Card::parse("rain | 12° | Rain in Berlin until four"),
            card(CardIcon::Rain, "12°", "Rain in Berlin until four")
        );
    }

    #[test]
    fn the_picture_may_be_left_out_or_unknown() {
        assert_eq!(
            Card::parse("12° | Mild for December"),
            card(CardIcon::Info, "12°", "Mild for December")
        );
        assert_eq!(Card::parse("sunny | 21°"), card(CardIcon::Sun, "21°", ""));
        assert_eq!(
            Card::parse("unicorn | 7 | lucky number"),
            card(CardIcon::Info, "7", "lucky number")
        );
        assert_eq!(Card::parse("42"), card(CardIcon::Info, "42", ""));
    }

    #[test]
    fn needs_a_value() {
        assert_eq!(Card::parse(""), None);
        assert_eq!(Card::parse("rain |  | wet"), None);
    }

    #[test]
    fn text_is_flattened_and_cut() {
        let long = "x".repeat(200);
        let parsed = Card::parse(&format!("note | {long} | {long}")).unwrap();
        assert_eq!(parsed.big.chars().count(), MAX_BIG);
        assert!(parsed.big.ends_with('…'));
        assert_eq!(parsed.small.chars().count(), MAX_SMALL);
        let flat = Card::parse("clock | 3:40\u{7} | in\n twenty\tminutes").unwrap();
        assert_eq!(flat.big, "3:40");
        assert_eq!(flat.small, "in twenty minutes");
    }

    #[test]
    fn a_bar_in_the_line_stays() {
        assert_eq!(
            Card::parse("info | A | b | c").unwrap().small,
            "b | c".to_string()
        );
    }

    #[test]
    fn times_on_a_card_follow_the_clock_setting() {
        use crate::hours::Hours;
        let card = Card::parse("clock | 15:40 | in Lisbon").unwrap();
        assert_eq!(
            card.clone().in_hours(Hours::Twelve, (15, 40)).big,
            "3:40 PM"
        );
        assert_eq!(card.in_hours(Hours::TwentyFour, (15, 40)).big, "15:40");
        let bare = Card::parse("clock | 3:40 | right now").unwrap();
        assert_eq!(
            bare.clone().in_hours(Hours::TwentyFour, (15, 39)).big,
            "15:40"
        );
        assert_eq!(bare.in_hours(Hours::Twelve, (15, 39)).big, "3:40 PM");
        let event = Card::parse("calendar | Tue | Dentist at 9:30 am").unwrap();
        assert_eq!(
            event.in_hours(Hours::TwentyFour, (15, 0)).small,
            "Dentist at 09:30"
        );
        let score = Card::parse("info | 3:40 | a guess").unwrap();
        assert_eq!(score.in_hours(Hours::TwentyFour, (15, 39)).big, "3:40");
    }

    #[test]
    fn one_line_for_the_terminal() {
        assert_eq!(
            Card::parse("sun | 21° | Clear").unwrap().line(),
            "☀ 21° · Clear"
        );
    }
}
