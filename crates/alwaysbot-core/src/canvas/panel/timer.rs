//! The timer card. A running timer is one of the bot's reminders, so it
//! rings as always (the pet brings an envelope) also when the canvas is
//! closed, and one set in the chat shows up here. Kept beside it, in
//! `canvas-timer.json`: how long each was set for, paused ones, and those
//! that ran out, for "5 more minutes".

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{Block, Button, Card, Value};
use crate::reminders::{Kind, Reminders};

pub const FILE: &str = "canvas-timer.json";
const FOCUS: &str = "Focus";
const BREAK: &str = "Break";
const FOCUS_MINUTES: i64 = 25;
const BREAK_MINUTES: i64 = 5;
/// Longest timer, in minutes.
const LONGEST: i64 = 24 * 60;
/// How long one that ran out stays on the card.
const OVER_SECONDS: i64 = 3600;
const MOST: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    /// Its reminder's id while it runs, and its key on the card.
    id: u64,
    name: String,
    total: i64,
    /// When it rings or rang.
    due: i64,
    /// Seconds left while it is paused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    paused: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Store {
    #[serde(default)]
    timers: Vec<Kept>,
}

impl Store {
    fn load(folder: &Path) -> Store {
        std::fs::read_to_string(folder.join(FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn save(&self, folder: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        crate::private::write(&folder.join(FILE), text)
            .map_err(|e| format!("The timer could not be saved: {e}."))
    }

    /// Takes over what happened to the reminders meanwhile: timers set
    /// elsewhere come in, canceled ones leave, old ones that rang too.
    fn follow(&mut self, reminders: &Reminders, now: i64) {
        let running = |kept: &Kept| {
            reminders
                .waiting
                .iter()
                .any(|r| r.id == kept.id && r.due == kept.due)
        };
        self.timers.retain(|kept| {
            kept.paused.is_some()
                || (kept.due > now && running(kept))
                || (kept.due <= now && now - kept.due < OVER_SECONDS)
        });
        for timer in reminders.timers(now) {
            let known = |kept: &Kept| kept.id == timer.id && kept.due == timer.due;
            if !self.timers.iter().any(known) {
                self.timers.push(Kept {
                    id: timer.id,
                    name: named(&timer.text),
                    total: timer.due - now,
                    due: timer.due,
                    paused: None,
                });
            }
        }
    }
}

fn named(text: &str) -> String {
    match text.trim() {
        "" => "Timer".to_string(),
        text if text == crate::reminders::NO_TEXT => "Timer".to_string(),
        text => super::short(&super::super::feeds::capital(text), 80),
    }
}

/// The card, from the reminders at `reminders` and what is kept in `folder`.
pub fn card(folder: &Path, reminders: &Path, now: i64) -> Card {
    let mut store = Store::load(folder);
    let before = store.clone();
    store.follow(&Reminders::load(reminders), now);
    if store != before {
        if let Err(why) = store.save(folder) {
            eprintln!("{why}");
        }
    }
    let mut blocks: Vec<Block> = store
        .timers
        .iter()
        .rev()
        .take(MOST)
        .map(|kept| dial(kept, now))
        .collect();
    let running = !blocks.is_empty();
    if !running {
        // The card has its full size before the first timer starts.
        blocks.push(Block::Dial {
            key: "ready".to_string(),
            name: "Ready when you are".to_string(),
            total: FOCUS_MINUTES * 60,
            until: 0,
            left: FOCUS_MINUTES * 60,
            over: false,
            buttons: vec![Button::main("focus", "Focus")],
        });
    }
    let minutes = |minutes: i64| Button::new(format!("start:{minutes}"), format!("{minutes} min"));
    blocks.push(Block::Buttons {
        buttons: running
            .then(|| Button::new("focus", format!("Focus {FOCUS_MINUTES} min")))
            .into_iter()
            .chain([5, 10, 15, 30].map(minutes))
            .collect(),
    });
    blocks.push(Block::Entry {
        key: "set".to_string(),
        hint: "Minutes, and what for: 4 tea".to_string(),
        button: "Start".to_string(),
    });
    Card::new(blocks)
}

fn dial(kept: &Kept, now: i64) -> Block {
    let over = kept.paused.is_none() && kept.due <= now;
    let key = |what: &str| format!("{what}:{}", kept.id);
    let buttons = if over {
        let next = match kept.name.as_str() {
            FOCUS => Some(Button::main(
                key("break"),
                format!("{BREAK_MINUTES} minute break"),
            )),
            BREAK => Some(Button::main(key("refocus"), "Focus again")),
            _ => None,
        };
        let more = Button {
            main: next.is_none(),
            ..Button::new(key("more"), "5 more minutes")
        };
        next.into_iter()
            .chain([more, Button::new(key("stop"), "Done")])
            .collect()
    } else {
        let hold = match kept.paused {
            Some(_) => Button::main(key("go"), "Go on"),
            None => Button::main(key("pause"), "Pause"),
        };
        vec![
            hold,
            Button::new(key("more"), "5 more minutes"),
            Button::new(key("stop"), "Stop"),
        ]
    };
    Block::Dial {
        key: kept.id.to_string(),
        name: kept.name.clone(),
        total: kept.total.max(1),
        until: if kept.paused.is_some() { 0 } else { kept.due },
        left: kept.paused.unwrap_or_default(),
        over,
        buttons,
    }
}

/// Does what a button or the box says.
pub fn press(
    folder: &Path,
    reminders: &Path,
    key: &str,
    value: &Value,
    now: i64,
) -> Result<(), String> {
    let mut held = Reminders::load(reminders);
    let mut store = Store::load(folder);
    store.follow(&held, now);
    let (what, which) = key.split_once(':').unwrap_or((key, ""));
    let start = |held: &mut Reminders, name: &str, total: i64, left: i64| {
        let set = |held: &mut Reminders| held.add_with(now + left, name, Kind::Timer, None);
        let timer = held.change(reminders, set).map_err(unsaved)??;
        Ok::<_, String>(Kept {
            id: timer.id,
            name: name.to_string(),
            total,
            due: timer.due,
            paused: None,
        })
    };
    let fresh = match (what, value) {
        ("focus", _) => Some((FOCUS.to_string(), FOCUS_MINUTES)),
        ("start", _) => which.parse().ok().map(|m| ("Timer".to_string(), m)),
        ("set", Value::Text(text)) => Some(typed(text)?),
        ("set", _) => return Err("How many minutes?".to_string()),
        _ => None,
    };
    if let Some((name, minutes)) = fresh {
        if !(1..=LONGEST).contains(&minutes) {
            return Err("A timer runs from a minute to a day.".to_string());
        }
        let kept = start(&mut held, &name, minutes * 60, minutes * 60)?;
        store.timers.push(kept);
        return store.save(folder);
    }
    let gone = "That timer is gone.";
    let id: u64 = which.parse().map_err(|_| gone)?;
    let at = store
        .timers
        .iter()
        .position(|kept| kept.id == id)
        .ok_or(gone)?;
    let old = store.timers[at].clone();
    let left = old.paused.unwrap_or((old.due - now).max(0));
    // The new one is there before the old one leaves, so that the two
    // never share an id.
    let next = match what {
        "pause" if old.paused.is_none() && left > 0 => Some(Kept {
            paused: Some(left),
            ..old.clone()
        }),
        "go" if old.paused.is_some() => Some(start(&mut held, &old.name, old.total, left)?),
        "more" if old.paused.is_some() => Some(Kept {
            paused: Some(left + 300),
            total: old.total + 300,
            ..old.clone()
        }),
        "more" if left == 0 => Some(start(&mut held, &old.name, 300, 300)?),
        "more" => Some(start(&mut held, &old.name, old.total + 300, left + 300)?),
        "break" => Some(start(
            &mut held,
            BREAK,
            BREAK_MINUTES * 60,
            BREAK_MINUTES * 60,
        )?),
        "refocus" => Some(start(
            &mut held,
            FOCUS,
            FOCUS_MINUTES * 60,
            FOCUS_MINUTES * 60,
        )?),
        "stop" => None,
        _ => return Ok(()),
    };
    if old.paused.is_none() {
        // Also takes back the envelope when it rang already.
        held.change(reminders, |held| {
            let same = |r: &crate::reminders::Reminder| r.id == old.id && r.due == old.due;
            held.waiting.retain(|r| !same(r));
        })
        .map_err(unsaved)?;
    }
    match next {
        Some(next) => store.timers[at] = next,
        None => {
            store.timers.remove(at);
        }
    }
    store.save(folder)
}

fn unsaved(e: std::io::Error) -> String {
    format!("The timer could not be saved: {e}.")
}

/// "4 tea", "tea 4", "90 minutes laundry", "1 hour".
fn typed(text: &str) -> Result<(String, i64), String> {
    let mut minutes = None;
    let mut name: Vec<&str> = Vec::new();
    for word in text.split_whitespace() {
        let lower = word.to_lowercase();
        let digits = lower.trim_end_matches(|c: char| c.is_alphabetic());
        let unit = &lower[digits.len()..];
        if minutes.is_none() && !digits.is_empty() {
            if let Ok(number) = digits.parse::<f64>() {
                match unit {
                    "" | "m" | "min" | "mins" | "minutes" => minutes = Some(number),
                    "h" | "hour" | "hours" => minutes = Some(number * 60.0),
                    _ => name.push(word),
                }
                continue;
            }
        }
        match lower.as_str() {
            "m" | "min" | "mins" | "minute" | "minutes" | "for" => {}
            "h" | "hour" | "hours" => minutes = minutes.map(|m| m * 60.0),
            _ => name.push(word),
        }
    }
    let minutes = minutes.ok_or("How many minutes? Write it like “4 tea”.")?;
    Ok((named(&name.join(" ")), minutes.round() as i64))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Desk(tempfile::TempDir);

    impl Desk {
        fn press(&self, key: &str, value: Value, now: i64) -> Result<(), String> {
            press(self.0.path(), &self.reminders(), key, &value, now)
        }
        fn reminders(&self) -> std::path::PathBuf {
            self.0.path().join("reminders.json")
        }
        fn waiting(&self) -> Vec<(String, i64)> {
            let held = Reminders::load(&self.reminders());
            held.waiting.into_iter().map(|r| (r.text, r.due)).collect()
        }
        fn dials(&self, now: i64) -> Vec<(String, String, i64, i64, bool)> {
            card(self.0.path(), &self.reminders(), now)
                .blocks
                .into_iter()
                .filter_map(|block| match block {
                    Block::Dial {
                        key,
                        name,
                        until,
                        left,
                        over,
                        ..
                    } if key != "ready" => Some((key, name, until, left, over)),
                    _ => None,
                })
                .collect()
        }
    }

    #[test]
    fn a_timer_starts_pauses_goes_on_and_is_made_longer() {
        let desk = Desk(tempfile::tempdir().unwrap());
        desk.press("set", Value::Text("4 tea".to_string()), 1000)
            .unwrap();
        assert_eq!(desk.waiting(), [("Tea".to_string(), 1240)]);
        let key = desk.dials(1000)[0].0.clone();

        // Paused, it cannot ring.
        desk.press(&format!("pause:{key}"), Value::None, 1100)
            .unwrap();
        assert!(desk.waiting().is_empty());
        assert_eq!(
            desk.dials(5000),
            [(key.clone(), "Tea".to_string(), 0, 140, false)]
        );
        desk.press(&format!("go:{key}"), Value::None, 5000).unwrap();
        assert_eq!(desk.waiting(), [("Tea".to_string(), 5140)]);

        let key = desk.dials(5000)[0].0.clone();
        desk.press(&format!("more:{key}"), Value::None, 5040)
            .unwrap();
        assert_eq!(desk.waiting(), [("Tea".to_string(), 5440)]);

        // It rang: five more minutes start over, without the old one.
        let key = desk.dials(5500)[0].0.clone();
        assert!(desk.dials(5500)[0].4);
        desk.press(&format!("more:{key}"), Value::None, 5500)
            .unwrap();
        assert_eq!(desk.waiting(), [("Tea".to_string(), 5800)]);
        let key = desk.dials(5500)[0].0.clone();
        desk.press(&format!("stop:{key}"), Value::None, 5510)
            .unwrap();
        assert!(desk.waiting().is_empty() && desk.dials(5510).is_empty());
    }

    #[test]
    fn focus_is_followed_by_a_break() {
        let desk = Desk(tempfile::tempdir().unwrap());
        desk.press("focus", Value::None, 0).unwrap();
        let key = desk.dials(1500)[0].0.clone();
        desk.press(&format!("break:{key}"), Value::None, 1500)
            .unwrap();
        assert_eq!(desk.waiting(), [("Break".to_string(), 1800)]);
        assert_eq!(desk.dials(1500).len(), 1);
    }

    #[test]
    fn timers_set_in_the_chat_come_and_go() {
        let desk = Desk(tempfile::tempdir().unwrap());
        let mut held = Reminders::default();
        held.add_with(700, "the eggs", Kind::Timer, None).unwrap();
        held.add(800, "call Sam").unwrap();
        held.save(&desk.reminders()).unwrap();
        assert_eq!(desk.dials(100)[0].1, "The eggs");
        assert_eq!(desk.dials(100).len(), 1);
        Reminders::default().save(&desk.reminders()).unwrap();
        assert!(desk.dials(110).is_empty());
    }

    #[test]
    fn what_is_typed_is_read() {
        let read = |text: &str| typed(text).unwrap();
        assert_eq!(read("4 tea"), ("Tea".to_string(), 4));
        assert_eq!(read("laundry 1.5 hours"), ("Laundry".to_string(), 90));
        assert_eq!(read("90min"), ("Timer".to_string(), 90));
        assert_eq!(read("10 minutes for a walk"), ("A walk".to_string(), 10));
        assert!(typed("tea").is_err());
        let desk = Desk(tempfile::tempdir().unwrap());
        assert!(desk.press("set", Value::Text("0".to_string()), 0).is_err());
        assert!(desk.press("pause:9", Value::None, 0).is_err());
    }
}
