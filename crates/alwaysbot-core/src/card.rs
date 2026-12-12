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

    /// The card on one line, for the terminal and the chat log.
    pub fn line(&self) -> String {
        if self.small.is_empty() {
            format!("{} {}", self.icon.symbol(), self.big)
        } else {
            format!("{} {} · {}", self.icon.symbol(), self.big, self.small)
        }
    }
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
    fn one_line_for_the_terminal() {
        assert_eq!(
            Card::parse("sun | 21° | Clear").unwrap().line(),
            "☀ 21° · Clear"
        );
    }
}
