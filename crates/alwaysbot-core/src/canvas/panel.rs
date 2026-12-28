//! Cards with something to press: a timer, builds, this computer's
//! controls, the news, copies and downloads, a world clock and the house.
//! Each is a list of blocks from one small set, so the page draws all of
//! them the same way. Pressing sends back a block's key and never what is
//! behind it: an address, a file or a device is looked up here again.
//!
//! None of them asks a brain, and none is ever handed to one.

use serde::{Deserialize, Serialize};

use super::feeds::Fetched;
use super::surface::{Slot, Tone};

pub mod ask;
pub mod builds;
pub mod clock;
pub mod house;
pub mod news;
pub mod timer;

const MAX_BLOCKS: usize = 120;
const MAX_BUTTONS: usize = 6;
const MAX_KEY: usize = 200;
const MAX_WORDS: usize = 400;
const MAX_ADDRESS: usize = 2048;
/// The most text that can be dragged out of a card.
pub const MAX_CARRIED: usize = 16_000;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "lowercase", deny_unknown_fields)]
pub enum Block {
    Heading {
        text: String,
    },
    /// Small print, or what to do when there is nothing to show.
    Note {
        text: String,
    },
    /// A countdown as a ring.
    Dial {
        key: String,
        name: String,
        /// Seconds from start to end.
        total: i64,
        /// When it ends, in seconds since 1970; 0 while it stands still.
        until: i64,
        /// Seconds left while it stands still.
        left: i64,
        /// It ran out.
        over: bool,
        buttons: Vec<Button>,
    },
    Buttons {
        buttons: Vec<Button>,
    },
    Switch {
        key: String,
        label: String,
        detail: String,
        on: bool,
    },
    Slider {
        key: String,
        label: String,
        detail: String,
        value: f64,
        min: f64,
        max: f64,
        step: f64,
        unit: String,
    },
    /// A value changed by − and +, such as a thermostat.
    Stepper {
        key: String,
        label: String,
        detail: String,
        value: f64,
        min: f64,
        max: f64,
        step: f64,
        unit: String,
    },
    Line(Line),
    /// One city's day, for the world clock.
    Zone {
        key: String,
        name: String,
        /// The time there, as the user's clock writes it.
        time: String,
        /// "tomorrow", "9 h ahead".
        detail: String,
        /// Minutes ahead of the user's own time.
        ahead: i64,
        /// It is a working hour there.
        working: bool,
        /// The user's own; it cannot be taken off.
        here: bool,
    },
    /// A box to type something into.
    Entry {
        key: String,
        hint: String,
        button: String,
    },
}

/// One thing in a list: a build, a headline, a file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub key: String,
    pub title: String,
    #[serde(default)]
    pub detail: String,
    /// When, in seconds since 1970, or 0.
    #[serde(default)]
    pub at: i64,
    /// What the tone means, such as "failed", or empty.
    #[serde(default)]
    pub state: String,
    pub tone: Tone,
    /// Clicking the title opens it: the address, or empty.
    #[serde(default)]
    pub page: String,
    /// What can be dragged out into another program.
    #[serde(default)]
    pub carry: Option<Carry>,
    #[serde(default)]
    pub buttons: Vec<Button>,
}

impl Line {
    pub fn new(key: impl Into<String>, title: impl Into<String>) -> Self {
        Line {
            key: key.into(),
            title: title.into(),
            detail: String::new(),
            at: 0,
            state: String::new(),
            tone: Tone::Neutral,
            page: String::new(),
            carry: None,
            buttons: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Carry {
    Text(String),
    /// The address of a file on this computer (`file://`).
    File(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Button {
    pub key: String,
    pub label: String,
    /// The one most people want.
    pub main: bool,
}

impl Button {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Button {
            key: key.into(),
            label: label.into(),
            main: false,
        }
    }

    pub fn main(key: impl Into<String>, label: impl Into<String>) -> Self {
        Button {
            main: true,
            ..Button::new(key, label)
        }
    }
}

/// What came with a press.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Value {
    #[default]
    None,
    On(bool),
    Number(f64),
    Text(String),
}

impl Card {
    pub fn new(blocks: Vec<Block>) -> Self {
        Card { blocks }
    }

    pub fn check(&self) -> Result<(), &'static str> {
        if self.blocks.len() > MAX_BLOCKS {
            return Err("the card has too many parts");
        }
        self.blocks.iter().try_for_each(Block::check)
    }

    pub fn fetched(self, title: Option<String>) -> Fetched {
        Fetched {
            title,
            items: vec![("Card".to_string(), Slot::Panel { card: self })],
        }
    }

    /// The line with this key.
    pub fn line(&self, key: &str) -> Option<&Line> {
        self.blocks.iter().find_map(|block| match block {
            Block::Line(line) if line.key == key => Some(line),
            _ => None,
        })
    }

    pub(super) fn lines(&self) -> Vec<String> {
        self.blocks.iter().filter_map(Block::written).collect()
    }
}

/// The card on a sheet, if it is one of these.
pub fn on(fetched: &Fetched) -> Option<&Card> {
    fetched.items.iter().find_map(|(_, slot)| match slot {
        Slot::Panel { card } => Some(card),
        _ => None,
    })
}

impl Block {
    fn check(&self) -> Result<(), &'static str> {
        let words = |texts: &[&String]| match texts.iter().any(|t| t.chars().count() > MAX_WORDS) {
            true => Err("a text of the card is too long"),
            false => Ok(()),
        };
        let key = |key: &String| match key.is_empty() || key.len() > MAX_KEY {
            true => Err("a key of the card is missing or too long"),
            false => Ok(()),
        };
        let press = |buttons: &[Button]| {
            if buttons.len() > MAX_BUTTONS {
                return Err("a line of the card has too many buttons");
            }
            buttons.iter().try_for_each(|button| {
                key(&button.key)?;
                words(&[&button.label])
            })
        };
        match self {
            Block::Heading { text } | Block::Note { text } => words(&[text]),
            Block::Dial {
                key: k,
                name,
                total,
                until,
                left,
                buttons,
                ..
            } => {
                key(k)?;
                words(&[name])?;
                if *total < 1 || *until < 0 || *left < 0 {
                    return Err("a time of the card is out of range");
                }
                press(buttons)
            }
            Block::Buttons { buttons } => press(buttons),
            Block::Switch {
                key: k,
                label,
                detail,
                ..
            } => {
                key(k)?;
                words(&[label, detail])
            }
            Block::Slider {
                key: k,
                label,
                detail,
                value,
                min,
                max,
                step,
                unit,
            }
            | Block::Stepper {
                key: k,
                label,
                detail,
                value,
                min,
                max,
                step,
                unit,
            } => {
                key(k)?;
                words(&[label, detail, unit])?;
                let real = [value, min, max, step].iter().all(|n| n.is_finite());
                if !real || min >= max || *step <= 0.0 {
                    return Err("a value of the card is out of range");
                }
                Ok(())
            }
            Block::Line(line) => {
                key(&line.key)?;
                words(&[&line.title, &line.detail, &line.state])?;
                let carried = match &line.carry {
                    Some(Carry::Text(text)) => text.chars().count() <= MAX_CARRIED,
                    Some(Carry::File(address)) => address.starts_with("file://"),
                    None => true,
                };
                if !carried || line.page.len() > MAX_ADDRESS {
                    return Err("a line of the card is too long");
                }
                press(&line.buttons)
            }
            Block::Zone {
                key: k,
                name,
                time,
                detail,
                ..
            } => {
                key(k)?;
                words(&[name, time, detail])
            }
            Block::Entry {
                key: k,
                hint,
                button,
            } => {
                key(k)?;
                words(&[hint, button])
            }
        }
    }

    /// As text, for copying the sheet.
    fn written(&self) -> Option<String> {
        let with = |title: &str, detail: &str| match detail {
            "" => title.to_string(),
            detail => format!("{title}: {detail}"),
        };
        Some(match self {
            Block::Heading { text } => format!("**{text}**"),
            Block::Note { text } => text.clone(),
            Block::Dial { name, over, .. } => {
                let state = if *over { "time is up" } else { "running" };
                format!("- {name}: {state}")
            }
            Block::Buttons { .. } | Block::Entry { .. } => return None,
            Block::Switch { label, on, .. } => {
                format!("- {label}: {}", if *on { "on" } else { "off" })
            }
            Block::Slider {
                label, value, unit, ..
            }
            | Block::Stepper {
                label, value, unit, ..
            } => format!("- {label}: {value}{unit}"),
            Block::Line(line) => {
                let title = match line.page.as_str() {
                    "" => line.title.clone(),
                    page => format!("{} <{page}>", line.title),
                };
                let said: Vec<&str> = [line.state.as_str(), line.detail.as_str()]
                    .into_iter()
                    .filter(|text| !text.is_empty())
                    .collect();
                format!("- {}", with(&title, &said.join(", ")))
            }
            Block::Zone {
                name, time, detail, ..
            } => format!("- {name}: {time} ({detail})"),
        })
    }
}

/// At most `max` characters of `text`, on one line.
pub fn short(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    super::cut(&line, max)
}

/// Whether `text` looks like a password or an access key: one word without
/// a space that mixes kinds of characters as no name, address or number
/// does. It is a guess, on the careful side.
pub fn secret(text: &str) -> bool {
    let word = text.trim();
    let long = word.chars().count();
    if !(8..=512).contains(&long) || word.chars().any(char::is_whitespace) {
        return false;
    }
    let has = |kind: fn(char) -> bool| word.chars().any(kind);
    let (lower, upper) = (has(|c| c.is_lowercase()), has(|c| c.is_uppercase()));
    let digit = has(|c| c.is_ascii_digit());
    let odd = has(|c| "!#$%^&*+=?~|<>{}[]\\`".contains(c));
    let address = word.contains("://") || word.starts_with(['/', '~']) || word.contains('@');
    let known = [
        "ghp_",
        "gho_",
        "github_pat_",
        "sk-",
        "xoxb-",
        "xoxp-",
        "AKIA",
        "eyJ",
        "glpat-",
    ];
    if known.iter().any(|start| word.starts_with(start)) {
        return true;
    }
    // "README_v2.md" and "camelCase2" have words in them; a key has not.
    let changes = word
        .chars()
        .zip(word.chars().skip(1))
        .filter(|(a, b)| kind(*a) != kind(*b))
        .count();
    let mixed = lower && upper && digit;
    !address && ((mixed && changes * 2 >= long) || (odd && digit && (lower || upper)))
}

fn kind(c: char) -> u8 {
    match c {
        c if c.is_lowercase() => 0,
        c if c.is_uppercase() => 1,
        c if c.is_numeric() => 2,
        _ => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_is_checked_and_written_out() {
        let mut line = Line::new("run:1", "Tests");
        line.page = "https://github.com/a/b/actions/runs/1".to_string();
        line.state = "failed".to_string();
        let card = Card::new(vec![
            Block::Heading {
                text: "Builds".to_string(),
            },
            Block::Line(line.clone()),
            Block::Switch {
                key: "dnd".to_string(),
                label: "Do not disturb".to_string(),
                detail: String::new(),
                on: true,
            },
        ]);
        assert_eq!(card.check(), Ok(()));
        assert_eq!(
            card.lines(),
            [
                "**Builds**",
                "- Tests <https://github.com/a/b/actions/runs/1>: failed",
                "- Do not disturb: on"
            ]
        );
        assert_eq!(card.line("run:1"), Some(&line));
        assert_eq!(card.line("run:2"), None);

        line.carry = Some(Carry::File("https://example.com".to_string()));
        assert!(Card::new(vec![Block::Line(line)]).check().is_err());
        let no_key = Block::Buttons {
            buttons: vec![Button::new("", "Go")],
        };
        assert!(Card::new(vec![no_key]).check().is_err());
    }

    #[test]
    fn passwords_and_keys_are_told_from_words() {
        for text in [
            "xK9$mPq2vL7!",
            "ghp_abcdefghijklmnop",
            "aB3dE5fG7hJ9kL2m",
            "hunter2!x",
        ] {
            assert!(secret(text), "{text}");
        }
        for text in [
            "Hello there, 2 of us!",
            "https://example.com/a?b=C3",
            "README_v2.md",
            "MacBookPro2026",
            "3f2a9c1be8d7",
            "me@example.com",
            "/home/me/File1.txt",
            "short1!",
        ] {
            assert!(!secret(text), "{text}");
        }
    }

    #[test]
    fn what_comes_with_a_press_is_told_apart() {
        let read = |json: &str| serde_json::from_str::<Value>(json).unwrap();
        assert_eq!(read("null"), Value::None);
        assert_eq!(read("true"), Value::On(true));
        assert_eq!(read("40"), Value::Number(40.0));
        assert_eq!(read("\"Tokyo\""), Value::Text("Tokyo".to_string()));
    }
}
