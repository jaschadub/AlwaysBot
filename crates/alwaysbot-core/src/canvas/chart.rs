//! Pies and bars: asked for in words, and drawn from the numbers in an
//! answer. The brain only writes names and numbers; AlwaysBot draws.

use super::compose::number;
use super::surface::{Meter, Point, Row, Shape, Slot, Unit, MAX_ROW_LABEL, MAX_SLICES};

/// Sent along with a request for a chart.
pub const HINT: &str = "(AlwaysBot draws the chart itself from the numbers in your answer. Give \
    every entry on a line of its own, like \"- Name: 12.3%\" or \"- Name: 1234\", all in the same \
    unit, and at most a short sentence besides. Use only numbers you know or looked up; without \
    them, say so. Do not say that you cannot draw.)";

const PIES: &[&str] = &[
    "pie chart",
    "pie graph",
    "pie diagram",
    "donut chart",
    "donut graph",
    "doughnut chart",
];
const BARS: &[&str] = &[
    "bar chart",
    "bar graph",
    "bar diagram",
    "column chart",
    "column graph",
];
const LINES: &[&str] = &["line chart", "line graph", "trend line"];

/// Whether `text` has these words in it, as words.
fn says(text: &str, kinds: &[&str]) -> bool {
    let text = format!(" {text} ");
    kinds
        .iter()
        .any(|kind| text.contains(&format!(" {kind} ")) || text.contains(&format!(" {kind}s ")))
}

/// Small letters and single spaces, with nothing but words.
fn words(text: &str) -> String {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Shares that add up to more percent than this are not of one whole.
const MOST_SHARES: f64 = 105.0;

impl Shape {
    /// What a sheet with this chart is called.
    pub fn name(self) -> &'static str {
        match self {
            Shape::Pie => "Pie chart",
            Shape::Bars => "Bar chart",
        }
    }
}

/// A fuller title for a sheet that is only called "Bar chart": the heading
/// its answer starts with.
pub fn headed(title: &str, markdown: &str) -> Option<String> {
    let shape = named(title).filter(|shape| shape.name() == title)?;
    let first = markdown
        .lines()
        .find(|line| !line.trim().is_empty())?
        .trim();
    let heading = first
        .strip_prefix('#')
        .map(|rest| rest.trim_start_matches('#'))
        .or_else(|| first.strip_prefix("**")?.strip_suffix("**"))?
        .replace(['*', '`'], "");
    let heading = heading.trim().trim_end_matches(':');
    if heading.is_empty() {
        return None;
    }
    let full = match named(heading) == Some(shape) {
        true => heading.to_string(),
        false => format!("{}: {heading}", shape.name()),
    };
    Some(super::cut(&full, 60))
}

/// The chart a title or a request names.
pub fn named(text: &str) -> Option<Shape> {
    let text = words(text);
    let starts = |word: &str| text.starts_with(&format!("{word} "));
    if says(&text, PIES) {
        Some(Shape::Pie)
    } else if says(&text, BARS) || starts("chart of") || starts("graph of") {
        Some(Shape::Bars)
    } else {
        None
    }
}

/// Whether a message asks for a chart to be drawn: "pie graph of the
/// votes", "show that as a bar chart", "graph my spending". A question
/// about charts does not.
pub fn wanted(text: &str) -> bool {
    let text = words(text);
    let mut rest = text.as_str();
    while let Some(start) = [
        "please ",
        "can you ",
        "could you ",
        "would you ",
        "i want ",
        "i'd like ",
        "now ",
        "ok ",
        "show ",
        "draw ",
        "make ",
        "create ",
        "give ",
        "build ",
        "generate ",
        "put up ",
        "me ",
        "us ",
        "a ",
        "an ",
        "the ",
    ]
    .iter()
    .find(|start| rest.starts_with(**start))
    {
        rest = &rest[start.len()..];
    }
    let kinds = || PIES.iter().chain(BARS).chain(LINES);
    let first = rest.split(' ').next().unwrap_or_default();
    let question = [
        "what", "what's", "how", "why", "is", "are", "do", "does", "did", "who", "when", "which",
        "where", "should", "don't", "no", "not", "remove", "close", "delete",
    ]
    .contains(&first);
    if question {
        return false;
    }
    // "pie graph showing …", "simple bar chart of …"
    let leads = |kind: &str| {
        rest.strip_prefix(kind)
            .is_some_and(|r| r.is_empty() || r.starts_with(' '))
            || rest
                .split_once(' ')
                .and_then(|(_, r)| r.strip_prefix(kind))
                .is_some_and(|r| r.is_empty() || r.starts_with(' '))
    };
    if kinds().any(|kind| leads(kind)) {
        return true;
    }
    // "… as a pie chart"
    let as_one = |kind: &&str| {
        ["as", "in", "into", "with", "using", "it", "that", "this"]
            .iter()
            .any(|word| says(rest, &[&format!("{word} a {kind}")]))
    };
    if kinds().any(as_one) {
        return true;
    }
    // "graph of …", "chart the …"
    ["chart", "graph"].iter().any(|word| {
        rest.strip_prefix(word).is_some_and(|r| {
            [
                " of ",
                " showing ",
                " comparing ",
                " with ",
                " for ",
                " the ",
                " my ",
                " our ",
                " these ",
                " those ",
            ]
            .iter()
            .any(|next| r.starts_with(next))
        })
    }) || ["plot the ", "plot my ", "plot these ", "plot those "]
        .iter()
        .any(|start| rest.starts_with(start) && !rest.contains(" of the movie"))
}

/// The number a value starts with: "512,340 votes", "54.9% (512,340)" and
/// "$1.2 million" too. "3 of 5" is none.
fn amount(text: &str) -> Option<(f64, Unit)> {
    let text = text.trim().trim_start_matches(['~', '≈']).trim_start();
    if let Some(found) = number(text) {
        return Some(found);
    }
    let (first, rest) = text.split_once(char::is_whitespace)?;
    let (value, unit) = number(first)?;
    let next = rest.trim_start().to_lowercase();
    let word = next.split(|c: char| !c.is_alphabetic()).next()?;
    let times = match word {
        "of" | "to" | "out" | "or" | "and" => return None,
        "" if !next.starts_with(['(', ',', ';']) => return None,
        "thousand" => 1e3,
        "million" => 1e6,
        "billion" => 1e9,
        _ => 1.0,
    };
    Some((value * times, unit))
}

/// The entries that are a name and a number, all in the unit of the first.
/// A line for the total is no entry.
fn points<'a>(rows: impl Iterator<Item = (&'a str, &'a str)>) -> (Vec<Point>, Unit) {
    let mut unit = None;
    let mut out = Vec::new();
    for (label, value) in rows {
        let name = label.trim();
        let whole = words(name);
        if whole.starts_with("total") || name.is_empty() || name.chars().count() > MAX_ROW_LABEL {
            continue;
        }
        let Some((value, its)) = amount(value) else {
            continue;
        };
        if *unit.get_or_insert(its) == its {
            out.push(Point {
                label: name.to_string(),
                value,
            });
        }
    }
    (out, unit.unwrap_or(Unit::Count))
}

/// `slot` as a chart, and whether that shows all there was in it.
pub fn drawn(slot: &Slot, shape: Shape) -> Option<(Slot, bool)> {
    let (points, unit, whole) = match slot {
        Slot::Meters { items } if shape == Shape::Pie => {
            let point = |m: &Meter| Point {
                label: m.label.clone(),
                value: m.percent,
            };
            (items.iter().map(point).collect(), Unit::Pct, true)
        }
        Slot::Rows { items } => {
            let row = |row: &'_ Row| (row.label.clone(), row.value.clone());
            let rows: Vec<(String, String)> = items.iter().map(row).collect();
            let (found, unit) = points(rows.iter().map(|(l, v)| (l.as_str(), v.as_str())));
            let whole =
                found.len() == items.len() && items.iter().all(|row| number(&row.value).is_some());
            (found, unit, whole)
        }
        Slot::Table { columns, rows } => {
            // The first column of numbers, beside the names.
            let (found, unit) = (1..columns.len())
                .map(|c| points(rows.iter().map(|row| (row[0].as_str(), row[c].as_str()))))
                .find(|(found, _)| found.len() >= 2 && found.len() + 1 >= rows.len())?;
            let whole = columns.len() == 2 && found.len() == rows.len();
            (found, unit, whole)
        }
        Slot::Trend { unit, points } if shape == Shape::Pie => (points.clone(), *unit, true),
        _ => return None,
    };
    let sum: f64 = points.iter().map(|point| point.value).sum();
    if !(2..=MAX_SLICES).contains(&points.len())
        || points.iter().any(|p| p.value < 0.0)
        || sum <= 0.0
    {
        return None;
    }
    // Shares that make more than one whole are no pie. Rounded and guessed
    // ones may come out a little above it.
    let shape = if shape == Shape::Pie && unit == Unit::Pct && sum > MOST_SHARES {
        Shape::Bars
    } else {
        shape
    };
    Some((
        Slot::Chart {
            shape,
            unit,
            points,
        },
        whole,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::compose;

    #[test]
    fn a_chart_is_asked_for_in_many_ways() {
        for text in [
            "pie graph showing thw two candidates for LA mayir vote tallies from 2026",
            "Show me a pie chart of my spending",
            "can you draw a simple bar chart of the votes?",
            "show that as a pie chart",
            "make it a bar graph",
            "graph of the population of Spain",
            "chart the results",
            "plot my expenses",
            "line graph of temperatures this week",
        ] {
            assert!(wanted(text), "{text}");
        }
        for text in [
            "what is a pie chart?",
            "how do I read a bar chart",
            "who invented the line graph?",
            "tell me a story about a chart",
            "the plot of the movie",
            "plot of Hamlet",
            "bake an apple pie",
            "close the pie chart",
            "chart",
            "",
        ] {
            assert!(!wanted(text), "{text}");
        }
    }

    fn slots(title: &str, markdown: &str) -> Vec<Slot> {
        let surface = compose::sheet("s_a", title, markdown);
        surface.check().unwrap();
        let slots = surface.reading().into_iter();
        slots.map(|(_, _, slot)| slot.clone()).collect()
    }

    fn pie(slot: &Slot) -> Vec<(String, f64)> {
        match slot {
            Slot::Chart {
                shape: Shape::Pie,
                points,
                ..
            } => points.iter().map(|p| (p.label.clone(), p.value)).collect(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_chart_without_a_name_takes_the_heading_of_its_answer() {
        let headed = |title, text| headed(title, text);
        assert_eq!(
            headed("Bar chart", "\n## Sales by *month*:\n\n- May: 4").as_deref(),
            Some("Bar chart: Sales by month")
        );
        assert_eq!(
            headed("Pie chart", "**Pie chart of pets**\n- Cats: 7").as_deref(),
            Some("Pie chart of pets")
        );
        assert_eq!(headed("Pie chart", "Here it is.\n## Pets"), None);
        assert_eq!(headed("Pie chart of pets", "## Animals"), None);
    }

    #[test]
    fn an_answer_with_shares_or_counts_becomes_a_pie() {
        let title = "Pie graph showing the two candidates";
        let shares = slots(
            title,
            "Raman won.\n\n- Nithya Raman: 54.9%\n- Karen Bass: 45.1%",
        );
        assert_eq!(shares.len(), 2);
        let both = [
            ("Nithya Raman".to_string(), 54.9),
            ("Karen Bass".to_string(), 45.1),
        ];
        assert_eq!(pie(&shares[1]), both);
        // Counts with words behind them, and a total, which is no slice.
        // What the pie does not show stays below it.
        let counts = slots(
            title,
            "- Raman: 512,340 votes\n- Bass: 420,100 votes\n- Total: 932,440 votes",
        );
        assert_eq!(pie(&counts[0]).len(), 2);
        assert!(matches!(counts[1], Slot::Rows { .. }));
        let table = "| Candidate | Votes | Share |\n|---|---|---|\n| Raman | 512,340 | 54.9% |\n\
            | Bass | 420,100 | 45.1% |";
        let table = slots(title, table);
        assert_eq!(pie(&table[0])[0].1, 512_340.0);
        assert!(matches!(table[1], Slot::Table { .. }));
    }

    #[test]
    fn what_makes_no_pie_is_left_or_drawn_as_bars() {
        let over = slots("Pie chart of pets", "- Cats: 70%\n- Dogs: 60%");
        assert!(matches!(
            over[0],
            Slot::Chart {
                shape: Shape::Bars,
                ..
            }
        ));
        let none = slots("Pie chart of pets", "- Cats: many\n- Dogs: a few");
        assert!(matches!(none[0], Slot::Rows { .. }));
        let near =
            "- Russia: 31.6%\n- Canada: 18.5%\n- China: 17.8%\n- USA: 18.2%\n- Brazil: 15.7%";
        assert_eq!(pie(&slots("Pie chart of areas", near)[0]).len(), 5);
        // Nobody asked for a chart here.
        let facts = slots("Pets", "- Cats: 12\n- Dogs: 9");
        assert!(matches!(facts[0], Slot::Rows { .. }));
        let bars = slots("Bar chart of pets", "- Cats: 12\n- Dogs: 9");
        assert!(matches!(
            bars[0],
            Slot::Chart {
                shape: Shape::Bars,
                ..
            }
        ));
    }

    #[test]
    fn a_value_is_read_by_its_first_number() {
        assert_eq!(amount("54.9% (512,340)"), Some((54.9, Unit::Pct)));
        assert_eq!(amount("$1.5 million"), Some((1.5e6, Unit::Usd)));
        assert_eq!(amount("3 of 5"), None);
        assert_eq!(amount("many"), None);
    }
}
