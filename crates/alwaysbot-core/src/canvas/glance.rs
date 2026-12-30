//! The small form of a sheet: the one thing to know on it, or the one thing
//! to press, taken from what the whole sheet shows. No brain is asked, and
//! nothing that has to stay in sight is left to it: a question that waits,
//! and where a sheet's words went, are drawn beside it at any size.

use serde::Serialize;

use super::board::Edits;
use super::compose::written;
use super::cut;
use super::item::draw::{self, Drawn};
use super::item::live::Lit;
use super::panel::Block;
use super::surface::{Slot, Surface, Tone};

const MAX_BIG: usize = 48;
const MAX_SMALL: usize = 90;
/// Points of the line in the corner.
const MAX_LINE: usize = 40;

/// What the small form shows.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Glance {
    pub big: String,
    pub small: String,
    /// Percent up or down.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<f64>,
    pub tone: Tone,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub line: Vec<f64>,
    /// The sky, for the weather's picture.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sky: Option<(super::weather::Look, bool)>,
    /// When a countdown ends, in seconds since 1970; the page counts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub press: Option<Press>,
}

/// The one button of a small form.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "do", rename_all = "lowercase")]
pub enum Press {
    /// A tap of the log at this place among the item's pieces.
    Tap {
        label: String,
        at: usize,
        tap: usize,
    },
    /// A button of the item, which the bot asks about first.
    Run {
        label: String,
        at: usize,
    },
    /// A button on a card such as the timer.
    Press {
        label: String,
        key: String,
    },
    Music {
        label: String,
        button: String,
    },
}

impl Glance {
    fn of(big: impl AsRef<str>, small: impl AsRef<str>) -> Self {
        let line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        Glance {
            big: cut(&line(big.as_ref()), MAX_BIG),
            small: cut(&line(small.as_ref()), MAX_SMALL),
            ..Glance::default()
        }
    }

    fn drawn(mut self, points: impl IntoIterator<Item = f64>) -> Self {
        let all: Vec<f64> = points.into_iter().filter(|n| n.is_finite()).collect();
        let step = all.len().div_ceil(MAX_LINE).max(1);
        // The newest point is always one of them.
        self.line = all.iter().rev().step_by(step).rev().copied().collect();
        if self.line.len() < 3 {
            self.line.clear();
        }
        self
    }
}

/// The small form of what `surface` shows with the user's `edits`.
pub fn glance(surface: &Surface, edits: &Edits) -> Glance {
    let reading = surface.reading();
    let mut best: Option<(u8, Glance)> = None;
    for (id, label, slot) in reading {
        let Some((worth, glance)) = part(id, label, slot, edits) else {
            continue;
        };
        if best.as_ref().is_none_or(|(most, _)| worth > *most) {
            best = Some((worth, glance));
        }
    }
    best.map(|(_, glance)| glance).unwrap_or_default()
}

fn counted(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

/// The first line of Markdown with words in it, without its marks.
fn first_words(text: &str) -> String {
    text.lines()
        .map(|line| {
            line.trim_start_matches(|c: char| {
                c.is_whitespace() || matches!(c, '#' | '*' | '-' | '>' | '|')
            })
            .replace(['*', '`', '_'], "")
        })
        .find(|line| line.chars().any(char::is_alphanumeric))
        .unwrap_or_default()
}

/// What one part has to say, and how well it speaks for the whole sheet.
fn part(id: &str, label: &str, slot: &Slot, edits: &Edits) -> Option<(u8, Glance)> {
    Some(match slot {
        Slot::Text { text } => {
            let words = first_words(text);
            if words.is_empty() {
                return None;
            }
            (1, Glance::of("", words))
        }
        Slot::Metric { value, unit, tone } => (
            7,
            Glance {
                tone: *tone,
                ..Glance::of(written(*value, *unit), label)
            },
        ),
        Slot::Rows { items } => {
            let first = items.first()?;
            (4, Glance::of(&first.value, &first.label))
        }
        Slot::Trend { unit, points } => {
            let last = points.last()?;
            let glance = Glance::of(written(last.value, *unit), label);
            (6, glance.drawn(points.iter().map(|point| point.value)))
        }
        Slot::Meters { items } => {
            let first = items.first()?;
            let rest = items.iter().skip(1).take(2);
            let rest: Vec<String> = rest
                .map(|m| format!("{} {}%", m.label, m.percent.round()))
                .collect();
            let big = format!("{} {}%", first.label, first.percent.round());
            (5, Glance::of(big, rest.join(", ")))
        }
        Slot::Chart { unit, points, .. } => {
            let most = points.iter().max_by(|a, b| a.value.total_cmp(&b.value))?;
            (5, Glance::of(&most.label, written(most.value, *unit)))
        }
        Slot::Table { rows, .. } => {
            let first = rows.first().and_then(|row| row.first());
            let first = first.map(String::as_str).unwrap_or_default();
            (3, Glance::of(counted(rows.len(), "row", "rows"), first))
        }
        Slot::Checklist { items } => {
            let all: Vec<_> = items.iter().chain(edits.added(id)).collect();
            let open: Vec<&str> = all
                .iter()
                .filter(|item| !edits.ticked(id, &item.key).unwrap_or(item.done))
                .map(|item| item.label.as_str())
                .collect();
            let big = match (all.len(), open.len()) {
                (0, _) => "Empty".to_string(),
                (_, 0) => "All done".to_string(),
                (_, n) => format!("{n} to do"),
            };
            (6, Glance::of(big, open.join(", ")))
        }
        Slot::Notes { initial } => {
            let words = first_words(edits.note(id).unwrap_or(initial));
            let words = if words.is_empty() { "Empty" } else { &words };
            (2, Glance::of("", words))
        }
        Slot::Playlist { tracks } => {
            let first = tracks.first()?;
            (
                3,
                Glance::of(counted(tracks.len(), "song", "songs"), &first.title),
            )
        }
        Slot::Evidence { items } => (1, Glance::of("", counted(items.len(), "source", "sources"))),
        Slot::Choice { items, selected } => {
            let picked = edits.picked(id).unwrap_or(selected);
            let picked = items.iter().find(|item| item.key == picked)?;
            (3, Glance::of(&picked.label, label))
        }
        Slot::Log { events } => {
            let newest = events.first()?;
            (
                3,
                Glance::of(counted(events.len(), "event", "events"), &newest.text),
            )
        }
        Slot::Weather { card } => {
            let alert = card.alerts.first();
            let small = match (alert, card.high, card.low) {
                (Some(alert), ..) => alert.name.clone(),
                (None, Some(high), Some(low)) => {
                    format!("{}, {}° to {}°", card.sky, low.round(), high.round())
                }
                _ => card.sky.clone(),
            };
            let glance = Glance {
                sky: Some((card.look, card.night)),
                tone: match alert {
                    Some(_) => Tone::Caution,
                    None => Tone::Neutral,
                },
                ..Glance::of(format!("{}°", card.temperature.round()), small)
            };
            (9, glance)
        }
        Slot::Music { card } => {
            let label = if card.playing { "Pause" } else { "Play" };
            let press = Press::Music {
                label: label.to_string(),
                button: "play_pause".to_string(),
            };
            let glance = Glance {
                press: (!card.title.is_empty()).then_some(press),
                ..Glance::of(&card.title, &card.artist)
            };
            (9, glance)
        }
        Slot::Panel { card } => (8, panel(&card.blocks)?),
        Slot::Piece { piece } => drawn(label, piece)?,
    })
}

/// The first block that says something, and the button people want most.
fn panel(blocks: &[Block]) -> Option<Glance> {
    let mut glance = None;
    let mut press = None;
    let mut on = 0;
    let mut switches = 0;
    let mut note = None;
    let mut bad = None;
    let mut home = None;
    for block in blocks {
        let (seen, buttons) = match block {
            Block::Dial {
                name,
                until,
                left,
                buttons,
                over,
                ..
            } => {
                let still = format!("{}:{:02}", left / 60, left % 60);
                let said = if *over { "Done".to_string() } else { still };
                let seen = Glance {
                    until: (*until > 0 && !over).then_some(*until),
                    ..Glance::of(said, name)
                };
                (Some(seen), buttons.as_slice())
            }
            Block::Buttons { buttons } => (None, buttons.as_slice()),
            Block::Line(line) => {
                let small = match (line.state.as_str(), line.detail.as_str()) {
                    ("", detail) => detail.to_string(),
                    (state, "") => state.to_string(),
                    (state, detail) => format!("{state} · {detail}"),
                };
                let seen = Glance {
                    tone: line.tone,
                    ..Glance::of(&line.title, small)
                };
                if line.tone == Tone::Negative && bad.is_none() {
                    bad = Some(seen.clone());
                }
                (Some(seen), [].as_slice())
            }
            Block::Zone {
                name, time, here, ..
            } => {
                let seen = Glance::of(time, name);
                if *here {
                    home = Some(seen.clone());
                }
                ((!here).then_some(seen), [].as_slice())
            }
            Block::Switch { on: is_on, .. } => {
                switches += 1;
                on += usize::from(*is_on);
                (None, [].as_slice())
            }
            Block::Slider {
                label, value, unit, ..
            }
            | Block::Stepper {
                label, value, unit, ..
            } => (
                Some(Glance::of(format!("{label} {value}{unit}"), "")),
                [].as_slice(),
            ),
            Block::Note { text } => {
                note.get_or_insert_with(|| text.clone());
                (None, [].as_slice())
            }
            Block::Heading { .. } | Block::Entry { .. } => (None, [].as_slice()),
        };
        glance = glance.or(seen);
        if press.is_none() {
            let main = buttons.iter().find(|button| button.main);
            press = main.or(buttons.first()).map(|button| Press::Press {
                label: button.label.clone(),
                key: button.key.clone(),
            });
        }
    }
    let switched = (switches > 0).then(|| {
        let big = match on {
            0 => "All off".to_string(),
            n => format!("{n} on"),
        };
        Glance::of(
            big,
            format!("of {}", counted(switches, "switch", "switches")),
        )
    });
    // What went wrong is what to know.
    let mut found = bad
        .or(glance)
        .or(switched)
        .or(home)
        .or(note.map(|note| Glance::of("", note)));
    if found.is_none() && press.is_some() {
        found = Some(Glance::default());
    }
    let mut found = found?;
    found.press = press;
    Some(found)
}

fn drawn(label: &str, piece: &Drawn) -> Option<(u8, Glance)> {
    Some(match piece {
        Drawn::Number {
            value,
            change,
            detail,
            trend,
            alert,
        } => {
            let small = if label.is_empty() { detail } else { label };
            let glance = Glance {
                change: *change,
                tone: if *alert { Tone::Caution } else { Tone::Neutral },
                ..Glance::of(value, small)
            };
            (8, glance.drawn(trend.iter().copied()))
        }
        Drawn::Line { points, money } => {
            let (_, last) = points.last()?;
            let day = points.last()?.0 - 24 * 3600;
            let before = points.iter().rev().find(|(at, _)| *at <= day);
            let change = before
                .filter(|(_, value)| *value != 0.0)
                .map(|(_, value)| (last - value) / value.abs() * 100.0);
            let values: Vec<f64> = points.iter().map(|point| point.1).collect();
            // A month of it says enough.
            let from = points
                .iter()
                .position(|(at, _)| *at > points[points.len() - 1].0 - 31 * 24 * 3600);
            let recent = &values[from.unwrap_or(0)..];
            let glance = Glance {
                change,
                ..Glance::of(
                    draw::said(*last, money),
                    if change.is_some() { "in a day" } else { "" },
                )
            };
            (8, glance.drawn(recent.iter().copied()))
        }
        Drawn::Cards { items, .. } => {
            let hot = items.iter().find(|line| line.alert);
            let first = hot.or(items.first())?;
            let rest = items.len() - 1;
            let small = match rest {
                0 => first.detail.clone(),
                n => format!("and {n} more"),
            };
            let big = match first.value.is_empty() {
                true => first.title.clone(),
                false => format!("{} {}", first.title, first.value),
            };
            let glance = Glance {
                change: first.change,
                tone: if hot.is_some() {
                    Tone::Caution
                } else {
                    Tone::Neutral
                },
                ..Glance::of(big, small)
            };
            (6, glance.drawn(first.trend.iter().copied()))
        }
        Drawn::Pictures { items, .. } => {
            let first = items.first()?;
            let glance = Glance::of(
                &first.title,
                match items.len() - 1 {
                    0 => first.detail.clone(),
                    n => format!("and {n} more"),
                },
            );
            (5, glance)
        }
        Drawn::Dial { value, detail, .. } => (7, Glance::of(value, detail)),
        Drawn::Timeline { items } => {
            let next = items.iter().find(|event| event.ahead).or(items.first())?;
            (6, Glance::of(&next.title, &next.when))
        }
        Drawn::Budget { total, .. } => (
            7,
            Glance {
                tone: if total.share > 1.0 {
                    Tone::Caution
                } else {
                    Tone::Neutral
                },
                ..Glance::of(&total.left, &total.said)
            },
        ),
        Drawn::Converter { base, rates, .. } => {
            let (code, rate) = rates.first()?;
            let rate = if *rate >= 10.0 {
                format!("{rate:.1}")
            } else {
                format!("{rate:.3}")
            };
            (
                7,
                Glance::of(format!("{rate} {code}"), format!("for 1 {base}")),
            )
        }
        Drawn::Calendar { days, .. } => (2, Glance::of("", label).drawn(days.iter().copied())),
        Drawn::Countdown { at, title, date } => (
            8,
            Glance {
                until: Some(*at),
                ..Glance::of(date, title)
            },
        ),
        Drawn::Log {
            at,
            taps,
            total,
            detail,
            last,
            ..
        } => {
            let press = taps.first().map(|label| Press::Tap {
                label: label.clone(),
                at: *at,
                tap: 0,
            });
            let small = if detail.is_empty() { last } else { detail };
            let glance = Glance {
                press,
                ..Glance::of(total, small)
            };
            (9, glance)
        }
        Drawn::Button { at, label, detail } => (
            4,
            Glance {
                press: Some(Press::Run {
                    label: label.clone(),
                    at: *at,
                }),
                ..Glance::of("", detail)
            },
        ),
        Drawn::Kanban { lanes, .. } => {
            let all: usize = lanes.iter().map(|lane| lane.cards.len()).sum();
            let each: Vec<String> = lanes
                .iter()
                .filter(|lane| !lane.cards.is_empty())
                .map(|lane| format!("{} {}", lane.cards.len(), lane.name))
                .collect();
            (
                7,
                Glance::of(
                    match all {
                        0 => "Empty".to_string(),
                        n => counted(n, "card", "cards"),
                    },
                    each.join(", "),
                ),
            )
        }
        Drawn::Status { items } => {
            let all = |tone: Lit| -> Vec<&str> {
                let such = items.iter().filter(|light| light.tone == tone);
                such.map(|light| light.label.as_str()).collect()
            };
            let (bad, good) = (all(Lit::Bad), all(Lit::Good).len());
            // One that nobody knows of is not called fine.
            let odd = items.iter().find(|light| light.tone != Lit::Good);
            let (big, tone) = match (bad.as_slice(), odd) {
                ([], None) if items.len() == 1 => ("Fine".to_string(), Tone::Positive),
                ([], None) => (format!("All {} fine", items.len()), Tone::Positive),
                ([], Some(light)) => {
                    let tone = match light.tone {
                        Lit::Warn => Tone::Caution,
                        _ => Tone::Neutral,
                    };
                    (format!("{}: {}", light.label, light.state), tone)
                }
                ([one], _) => (format!("{one} is down"), Tone::Negative),
                (many, _) => (format!("{} down", many.len()), Tone::Negative),
            };
            let small = match (bad.len(), odd) {
                (0, None) => all(Lit::Good).join(", "),
                (0 | 1, _) if items.len() == 1 => items[0].detail.clone(),
                (0 | 1, _) => format!("{good} of {} fine", items.len()),
                _ => bad.join(", "),
            };
            (
                9,
                Glance {
                    tone,
                    ..Glance::of(big, small)
                },
            )
        }
        Drawn::Finder { .. } => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::super::item::live::Light;
    use super::*;

    fn of(piece: Drawn) -> Glance {
        drawn("", &piece).unwrap().1
    }

    fn light(label: &str, tone: Lit) -> Light {
        Light {
            label: label.to_string(),
            tone,
            ..Light::default()
        }
    }

    #[test]
    fn a_light_that_is_out_comes_first() {
        let items = vec![light("nas", Lit::Good), light("router", Lit::Good)];
        let fine = of(Drawn::Status { items });
        assert_eq!(
            (fine.big.as_str(), fine.tone),
            ("All 2 fine", Tone::Positive)
        );
        assert_eq!(fine.small, "nas, router");
        let items = vec![light("nas", Lit::Good), light("router", Lit::Bad)];
        let down = of(Drawn::Status { items });
        assert_eq!(
            (down.big.as_str(), down.tone),
            ("router is down", Tone::Negative)
        );
        assert_eq!(down.small, "1 of 2 fine");
        let items = vec![light("nas", Lit::Good), light("router", Lit::Unknown)];
        assert_eq!(of(Drawn::Status { items }).tone, Tone::Neutral);
    }

    #[test]
    fn a_price_says_its_change_in_a_day() {
        let day = 24 * 3600;
        let points = vec![(0, 50.0), (day, 100.0), (2 * day, 110.0)];
        let glance = of(Drawn::Line {
            points,
            money: "USD".into(),
        });
        assert_eq!(glance.change.map(f64::round), Some(10.0));
        assert_eq!(glance.small, "in a day");
        assert_eq!(glance.line, [50.0, 100.0, 110.0]);
    }

    #[test]
    fn long_contents_are_cut_to_what_fits() {
        let glance = Glance::of("a ".repeat(200), "b\n".repeat(200));
        assert!(glance.big.chars().count() <= MAX_BIG + 1);
        assert!(!glance.small.contains('\n'));
        let many = Glance::default().drawn((0..500).map(f64::from));
        assert!(many.line.len() <= MAX_LINE);
        assert_eq!(many.line.last(), Some(&499.0));
        assert!(Glance::default().drawn([1.0, f64::NAN]).line.is_empty());
    }

    #[test]
    fn a_text_gives_its_first_words() {
        assert_eq!(first_words("\n## **Trip** plan\n- pack"), "Trip plan");
        assert_eq!(first_words("---\n"), "");
    }
}
