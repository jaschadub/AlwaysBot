//! Turns an ordinary answer into a sheet, and a sheet back into text.
//!
//! Brains write Markdown; none has to learn a format. A table becomes a
//! table that sorts, a table of names and numbers over time a line, a list
//! of `- [ ]` a checklist to tick, "label: 42%" lines meters, and other
//! "label: value" lists rows. Everything else stays the text it was. The
//! sheet can be made again from the text so far while an answer streams
//! in: parts already complete keep their names.

use super::board::Edits;
use super::chart;
use super::cut;
use super::surface::{
    Check, Meter, Point, Row, Slot, Surface, Tone, Unit, MAX_CELL, MAX_CHECK, MAX_CHECKS,
    MAX_COLUMN, MAX_COLUMNS, MAX_LABEL, MAX_METERS, MAX_PARTS, MAX_POINTS, MAX_ROWS, MAX_ROW_LABEL,
    MAX_ROW_VALUE, MAX_TABLE_ROWS, MAX_TEXT,
};

/// What a brain is told while the canvas is open, so its answers make
/// good sheets.
pub const PROMPT_NOTE: &str = "The user has the canvas open: what follows a [sheet: ...] tag \
    becomes a sheet they can work with. There, use a Markdown table for things to compare, \
    \"- [ ] step\" lines for things to do, \"- Name: 42%\" lines for shares, and \"- Name: \
    value\" lines for facts. Under a \"## Pie chart of ...\" or \"## Bar chart of ...\" \
    heading such lines are drawn as that chart. Never make up numbers to fill one.";

/// Parts past this many are left as text, so that the parts and what is
/// left of the longest answer fit on one sheet.
const MOST_PARTS: usize = 22;
/// Charts can come on top of the numbers they are drawn from.
const MOST_CHARTS: usize = 4;

/// A sheet named `id` from an answer in Markdown.
pub fn sheet(id: &str, title: &str, markdown: &str) -> Surface {
    let mut items: Vec<(String, String, Slot)> = Vec::new();
    let mut add = |label: &str, slot: Slot| {
        let id = format!("{}_{}", slot.kind().to_ascii_lowercase(), items.len());
        let label = if label.is_empty() { title } else { label };
        let label = if label.trim().is_empty() {
            "Answer"
        } else {
            label
        };
        items.push((id, cut(label.trim(), MAX_LABEL), slot));
    };
    // A sheet called "Pie chart of ..." gets its first numbers drawn as one.
    let asked = chart::named(title);
    let mut charted = 0;
    let blocks = blocks(markdown);
    let (kept, rest) = blocks.split_at(blocks.len().min(MOST_PARTS));
    for block in kept {
        match &block.slot {
            Some(slot) => {
                let shape = chart::named(&block.label).or(asked.filter(|_| charted == 0));
                let drawn = shape
                    .filter(|_| charted < MOST_CHARTS)
                    .and_then(|shape| chart::drawn(slot, shape));
                charted += usize::from(drawn.is_some());
                let whole = drawn.as_ref().is_some_and(|(_, whole)| *whole);
                let mut label = block.label.as_str();
                if let Some((chart, _)) = drawn {
                    add(label, chart);
                    label = "The numbers";
                }
                if !whole {
                    add(label, slot.clone());
                }
            }
            None => {
                for text in pieces(&block.text) {
                    add(&block.label, Slot::Text { text });
                }
            }
        }
    }
    let rest: Vec<&str> = rest.iter().map(|block| block.source.as_str()).collect();
    for text in pieces(&rest.join("\n\n")) {
        add("", Slot::Text { text });
    }
    if items.is_empty() {
        let label = if title.trim().is_empty() {
            "Answer"
        } else {
            title
        };
        items.push((
            "text_0".to_string(),
            cut(label, MAX_LABEL),
            Slot::Text {
                text: String::new(),
            },
        ));
    }
    items.truncate(MAX_PARTS - 4);
    Surface::new(id, title, items)
}

/// A stretch of the answer: one part, or text.
#[derive(Debug, Default)]
struct Block {
    /// The heading it is under, when that heading became its label.
    label: String,
    slot: Option<Slot>,
    text: String,
    /// As it was written, heading and all.
    source: String,
}

fn blocks(markdown: &str) -> Vec<Block> {
    let lines: Vec<&str> = markdown.lines().collect();
    let mut out: Vec<Block> = Vec::new();
    let mut text: Vec<&str> = Vec::new();
    let mut at = 0;
    let mut fence: Option<&str> = None;
    while at < lines.len() {
        let line = lines[at];
        if let Some(mark) = fence {
            text.push(line);
            if line.trim_start().starts_with(mark) {
                fence = None;
            }
            at += 1;
            continue;
        }
        if let Some(mark) = fence_mark(line) {
            fence = Some(mark);
            text.push(line);
            at += 1;
            continue;
        }
        let starts_block = at == 0 || !indented(line);
        let found = starts_block.then(|| part_at(&lines[at..])).flatten();
        let Some((slot, used)) = found else {
            text.push(line);
            at += 1;
            continue;
        };
        // A heading, or a line that introduces it, right above a part
        // names the part. A number on its own line has its own name.
        while text.last().is_some_and(|line| line.trim().is_empty()) {
            text.pop();
        }
        let named = text.last().and_then(|line| heading(line));
        let mut source = String::new();
        if let Some(name) = &named {
            source = format!("{}\n\n", text.pop().unwrap_or_default());
            let _ = name;
        }
        push_text(&mut out, &mut text);
        source.push_str(&lines[at..at + used].join("\n"));
        let own = match slot {
            Slot::Metric { .. } => pair(line).map(|row| row.label),
            _ => None,
        };
        out.push(Block {
            label: own.or(named).unwrap_or_default(),
            slot: Some(slot),
            text: String::new(),
            source,
        });
        at += used;
    }
    push_text(&mut out, &mut text);
    out
}

fn push_text(out: &mut Vec<Block>, lines: &mut Vec<&str>) {
    let whole = lines.join("\n");
    let whole = whole.trim_matches('\n').trim_end();
    lines.clear();
    if !whole.trim().is_empty() {
        out.push(Block {
            text: whole.to_string(),
            source: whole.to_string(),
            ..Block::default()
        });
    }
}

fn indented(line: &str) -> bool {
    line.starts_with("  ") || line.starts_with('\t')
}

fn fence_mark(line: &str) -> Option<&'static str> {
    let line = line.trim_start();
    ["```", "~~~"]
        .into_iter()
        .find(|mark| line.starts_with(mark))
}

/// The words of a heading, or of a short line that ends in a colon.
fn heading(line: &str) -> Option<String> {
    let line = line.trim();
    let words = if line.starts_with('#') {
        let rest = line.trim_start_matches('#');
        if !rest.starts_with(' ') {
            return None;
        }
        rest
    } else {
        let short = line.chars().count() <= 60 && item(line).is_none();
        if !short || !plain(line).ends_with(':') {
            return None;
        }
        line
    };
    let words = plain(words).trim_end_matches(':').trim().to_string();
    (!words.is_empty()).then_some(words)
}

/// The part that starts on the first of `lines`, and how many lines it
/// takes.
fn part_at(lines: &[&str]) -> Option<(Slot, usize)> {
    table(lines)
        .or_else(|| checklist(lines))
        .or_else(|| pairs(lines))
        .or_else(|| metric(lines))
}

/// A table with a header line and a line of dashes.
fn table(lines: &[&str]) -> Option<(Slot, usize)> {
    let header = lines.first().filter(|line| line.contains('|'))?;
    let ruler = lines.get(1)?;
    let ruled = cells(ruler);
    let dashes =
        |cell: &String| cell.contains('-') && cell.chars().all(|c| matches!(c, '-' | ':' | ' '));
    let names = cells(header);
    if !ruler.contains('-') || ruled.len() != names.len() || !ruled.iter().all(dashes) {
        return None;
    }
    let mut columns: Vec<String> = Vec::new();
    for (n, name) in names.iter().enumerate() {
        let mut name = cut(&plain(name), MAX_COLUMN - 4);
        if name.is_empty() {
            name = if n == 0 {
                "Item".to_string()
            } else {
                format!("Column {}", n + 1)
            };
        }
        while columns.contains(&name) {
            name.push('*');
        }
        columns.push(name);
    }
    let body: Vec<&&str> = lines[2..]
        .iter()
        .take_while(|line| line.contains('|') && !line.trim().is_empty())
        .collect();
    let used = 2 + body.len();
    let rows: Vec<Vec<String>> = body
        .iter()
        .map(|line| {
            let mut row = cells(line);
            row.resize(columns.len().max(row.len()), String::new());
            // More cells than columns: a bar inside the last one.
            if row.len() > columns.len() {
                let rest = row.split_off(columns.len() - 1).join(" | ");
                row.push(rest);
            }
            row
        })
        .collect();
    // Nothing is dropped or cut: a table too large, or with links to
    // open, stays the text it was.
    let too_long = rows.iter().flatten().any(|c| c.chars().count() > MAX_CELL);
    let links = rows.iter().flatten().any(|cell| has_link(cell));
    if columns.len() > MAX_COLUMNS || rows.len() > MAX_TABLE_ROWS || too_long || links {
        return None;
    }
    let rows: Vec<Vec<String>> = rows
        .into_iter()
        .map(|row| row.iter().map(|cell| plain(cell)).collect())
        .collect();
    Some((
        trend(&columns, &rows)
            .or_else(|| shares(&rows))
            .unwrap_or(Slot::Table { columns, rows }),
        used,
    ))
}

fn cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = line
        .strip_suffix('|')
        .filter(|_| !line.ends_with("\\|"))
        .unwrap_or(line);
    let mut out = vec![String::new()];
    let mut escaped = false;
    for c in line.chars() {
        let cell = out.last_mut().expect("one cell");
        match c {
            '\\' if !escaped => {
                escaped = true;
                continue;
            }
            '|' if !escaped => out.push(String::new()),
            c => {
                if escaped && c != '|' {
                    cell.push('\\');
                }
                cell.push(c);
            }
        }
        escaped = false;
    }
    out.iter().map(|cell| cell.trim().to_string()).collect()
}

/// Two columns, times down the first and numbers of one kind down the
/// second: a line over time.
fn trend(columns: &[String], rows: &[Vec<String>]) -> Option<Slot> {
    if columns.len() != 2 || !(3..=MAX_POINTS).contains(&rows.len()) {
        return None;
    }
    let mut unit = None;
    let mut points = Vec::new();
    for row in rows {
        let (value, of) = number(&row[1])?;
        if *unit.get_or_insert(of) != of || !is_time(&row[0]) {
            return None;
        }
        points.push(Point {
            label: cut(&row[0], 32),
            value,
        });
    }
    let mut unit = unit?;
    // "Load (ms)" over plain numbers says what they are.
    if unit == Unit::Count {
        let name = columns[1].to_lowercase();
        let says = |mark: &str| name.contains(&format!("({mark})"));
        if says("ms") {
            unit = Unit::Ms;
        } else if says("%") {
            unit = Unit::Pct;
        } else if says("$") || says("usd") {
            unit = Unit::Usd;
        } else if says("gib") {
            unit = Unit::Gib;
        } else if says("s") {
            unit = Unit::Seconds;
        }
    }
    Some(Slot::Trend { unit, points })
}

/// Whether `text` names a time: a date, a weekday, a month, a year, a
/// week or a clock time.
fn is_time(text: &str) -> bool {
    const NAMES: [&str; 19] = [
        "mon", "tue", "wed", "thu", "fri", "sat", "sun", "jan", "feb", "mar", "apr", "may", "jun",
        "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    const LONG: [&str; 19] = [
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
        "sunday",
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let Some(first) = words.first() else {
        return false;
    };
    let number = |w: &str| w.chars().all(|c| c.is_ascii_digit());
    let all_numbers = words.iter().all(|w| number(w));
    let named = words.iter().any(|w| {
        NAMES.contains(w) || LONG.contains(w) || *w == "tues" || *w == "thurs" || *w == "sept"
    });
    (named && words.len() <= 4)
        || (["week", "day", "month", "year", "hour", "quarter"].contains(first)
            && words.len() == 2
            && number(words[1]))
        || (words.len() <= 2 && first.len() == 2 && first.starts_with('q') && number(&first[1..]))
        || (all_numbers
            && (words.len() > 1
                && (text.contains(':') || text.contains('-') || text.contains('/'))
                || words.len() == 1
                    && first.len() == 4
                    && (first.starts_with("19") || first.starts_with("20"))))
        || (words.len() <= 2 && (lower.ends_with("am") || lower.ends_with("pm")) && {
            first.chars().next().is_some_and(|c| c.is_ascii_digit())
        })
}

/// Rows of a name and a percentage: meters.
fn shares(rows: &[Vec<String>]) -> Option<Slot> {
    if !(2..=MAX_METERS).contains(&rows.len()) || rows.iter().any(|row| row.len() != 2) {
        return None;
    }
    let items: Vec<Meter> = rows
        .iter()
        .map(|row| meter(&row[0], &row[1]))
        .collect::<Option<_>>()?;
    Some(Slot::Meters { items })
}

fn meter(label: &str, value: &str) -> Option<Meter> {
    let fits = (1..=MAX_ROW_LABEL).contains(&label.chars().count());
    let (percent, unit) = number(value)?;
    (fits && unit == Unit::Pct && (0.0..=100.0).contains(&percent)).then(|| Meter {
        label: label.to_string(),
        percent,
    })
}

/// The text of a list item, without its mark.
fn item(line: &str) -> Option<&str> {
    let line = line.trim_start();
    ["- ", "* ", "+ "]
        .iter()
        .find_map(|mark| line.strip_prefix(mark))
}

/// Consecutive items at the left edge that `read` takes, one line each.
/// An item with more below it ends the list, and with it the part.
fn items<T>(lines: &[&str], read: impl Fn(&str) -> Option<T>) -> Option<(Vec<T>, usize)> {
    let mut out = Vec::new();
    let mut used = 0;
    for line in lines {
        if line.trim().is_empty() {
            break;
        }
        // Anything under or beside an item that is not one of these: the
        // whole list stays text, rather than half of it.
        if indented(line) {
            return None;
        }
        let Some(text) = item(line) else {
            if out.is_empty() {
                return None;
            }
            break;
        };
        out.push(read(text)?);
        used += 1;
    }
    (!out.is_empty()).then_some((out, used))
}

fn checklist(lines: &[&str]) -> Option<(Slot, usize)> {
    let (found, used) = items(lines, |text| {
        let (done, words) = match text.trim_start().get(..3)? {
            "[ ]" => (false, &text.trim_start()[3..]),
            "[x]" | "[X]" => (true, &text.trim_start()[3..]),
            _ => return None,
        };
        let label = plain(words.trim());
        let fits = (1..=MAX_CHECK).contains(&label.chars().count());
        (fits && !has_link(words)).then_some((label, done))
    })?;
    if found.len() > MAX_CHECKS {
        return None;
    }
    // Named after their words, so that a tick stays with its line when the
    // list is written again with a line more or less.
    let mut items: Vec<Check> = Vec::new();
    for (label, done) in found {
        let mut key = format!("item_{}", super::short_hash(&label));
        while items.iter().any(|item| item.key == key) {
            key.push('x');
        }
        items.push(Check { key, label, done });
    }
    Some((Slot::Checklist { items }, used))
}

/// "- Name: value" lines: meters when every value is a percentage.
fn pairs(lines: &[&str]) -> Option<(Slot, usize)> {
    let (rows, used) = items(lines, pair)?;
    if !(2..=MAX_ROWS).contains(&rows.len()) {
        return None;
    }
    let shares: Option<Vec<Meter>> = rows
        .iter()
        .map(|row| meter(&row.label, &row.value))
        .collect();
    Some((
        match shares.filter(|items| items.len() <= MAX_METERS) {
            Some(items) => Slot::Meters { items },
            None => Slot::Rows { items: rows },
        },
        used,
    ))
}

/// A short "Name: value", not a sentence that happens to have a colon.
fn pair(text: &str) -> Option<Row> {
    if has_link(text) || text.contains('`') {
        return None;
    }
    let text = plain(text);
    let (label, value) = text.split_once(':')?;
    let (label, value) = (label.trim().to_string(), value.trim().to_string());
    let words = label.split_whitespace().count();
    let clock = label.ends_with(|c: char| c.is_ascii_digit())
        && value.starts_with(|c: char| c.is_ascii_digit())
        && !text.contains(": ");
    let sentence = value.ends_with('.') && value.split_whitespace().count() > 6;
    (words > 0
        && words <= 5
        && !clock
        && !sentence
        && !value.is_empty()
        && label.chars().count() <= 40
        && value.chars().count() <= 80.min(MAX_ROW_VALUE))
    .then_some(Row { label, value })
}

/// A line of its own that is only "Name: number" with a known unit.
fn metric(lines: &[&str]) -> Option<(Slot, usize)> {
    let alone = lines.get(1).is_none_or(|next| next.trim().is_empty());
    let line = lines.first().filter(|line| alone && item(line).is_none())?;
    // Only a line set in bold: an ordinary sentence stays one.
    let line = line.trim();
    let bold = line.starts_with("**") && (line.ends_with("**") || line.contains(":**"));
    let row = pair(line).filter(|_| bold)?;
    let (value, unit) = number(&row.value)?;
    Some((
        Slot::Metric {
            value,
            unit,
            tone: Tone::Neutral,
        },
        1,
    ))
}

/// A number with a unit the canvas can draw. "€40", "3 of 5" and "about
/// 7" are not.
pub(super) fn number(text: &str) -> Option<(f64, Unit)> {
    let text = text.trim();
    let (sign, text) = match text.strip_prefix('-').or_else(|| text.strip_prefix('−')) {
        Some(rest) => (-1.0, rest),
        None => (1.0, text),
    };
    let (text, dollars) = match text.strip_prefix('$') {
        Some(rest) => (rest, true),
        None => (text, false),
    };
    let end = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
        .unwrap_or(text.len());
    let (digits, unit) = text.split_at(end);
    let grouped = digits.contains(',')
        && digits
            .split('.')
            .next()?
            .split(',')
            .skip(1)
            .all(|group| group.len() == 3);
    if digits.contains(',') && !grouped {
        return None;
    }
    let value: f64 = digits.replace(',', "").parse().ok()?;
    let unit = match (dollars, unit.trim().to_lowercase().as_str()) {
        (true, "") => Unit::Usd,
        (true, _) => return None,
        (false, "") => Unit::Count,
        (false, "%") => Unit::Pct,
        (false, "usd") => Unit::Usd,
        (false, "ms") => Unit::Ms,
        (false, "s" | "sec" | "seconds") => Unit::Seconds,
        (false, "gib") => Unit::Gib,
        _ => return None,
    };
    Some((sign * value, unit))
}

fn has_link(text: &str) -> bool {
    text.contains("](") || text.contains("://")
}

/// `text` without the marks for bold, italics and code. Only marks in
/// pairs, where Markdown has them: "2**10", "*.rs" and "__init__.py" stay
/// as they are, and so does everything in code.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.trim();
    while let Some(at) = rest.find(['`', '*', '_']) {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let mark = &from[..1];
        let run = from.len() - from.trim_start_matches(mark).len();
        let (marks, after) = from.split_at(run);
        let inner = match mark {
            "`" => after.find(marks).map(|end| (&after[..end], true)),
            // One "_" is part of a name far more often than a mark.
            "_" if run != 2 => None,
            _ if out.ends_with(char::is_alphanumeric) => None,
            _ => marked(after, marks).map(|end| (&after[..end], false)),
        };
        let Some((inner, code)) = inner else {
            out.push_str(marks);
            rest = after;
            continue;
        };
        if code {
            out.push_str(inner.trim());
        } else {
            out.push_str(&plain(inner));
        }
        rest = &after[inner.len() + run..];
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// Where the stretch that `marks` opened ends in `text`.
fn marked(text: &str, marks: &str) -> Option<usize> {
    if text.starts_with(char::is_whitespace) {
        return None;
    }
    let ends = |at: &usize| {
        let (inner, after) = (&text[..*at], &text[at + marks.len()..]);
        let next = after.chars().next();
        !inner.is_empty()
            && !inner.ends_with(char::is_whitespace)
            && !inner.ends_with(&marks[..1])
            && !after.starts_with(&marks[..1])
            && match &marks[..1] {
                // "__init__.py"
                "_" => next.is_none_or(|c| c.is_whitespace() || ",;:!?)|".contains(c)),
                // "*.rs and *.toml"
                _ => marks.len() > 1 || next.is_none_or(|c| !c.is_alphanumeric() && c != '.'),
            }
    };
    text.match_indices(marks).map(|(at, _)| at).find(ends)
}

/// `text` in pieces that fit one text part each, cut between paragraphs
/// or lines where possible. A code block cut in two is closed and opened
/// again, so both halves still read as code.
fn pieces(text: &str) -> Vec<String> {
    const ROOM: usize = MAX_TEXT - 96;
    let mut out = Vec::new();
    let mut now = String::new();
    let mut size = 0;
    let mut fence: Option<String> = None;
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let chars: Vec<char> = line.chars().collect();
        if chars.len() <= ROOM {
            lines.push(line.to_string());
        } else {
            lines.extend(chars.chunks(ROOM).map(|part| part.iter().collect()));
        }
    }
    for line in lines {
        let long = line.chars().count() + 1;
        if size + long > ROOM && !now.trim().is_empty() {
            if let Some(mark) = fence.as_deref().and_then(fence_mark) {
                now.push_str(mark);
            }
            out.push(std::mem::take(&mut now).trim_end().to_string());
            size = 0;
            if let Some(open) = &fence {
                now = format!("{}\n", cut(open, 60));
                size = now.chars().count();
            }
        }
        if let Some(mark) = fence_mark(&line) {
            fence = match fence {
                Some(open) if open.trim_start().starts_with(mark) => None,
                Some(open) => Some(open),
                None => Some(line.clone()),
            };
        }
        now.push_str(&line);
        now.push('\n');
        size += long;
    }
    if !now.trim().is_empty() {
        out.push(now.trim_end().to_string());
    }
    out
}

/// A number as the sheet and its text copy show it.
pub fn written(value: f64, unit: Unit) -> String {
    let sign = if value < 0.0 { "-" } else { "" };
    let n = value.abs();
    let grouped = |n: f64, decimals: usize| {
        let text = format!("{n:.decimals$}");
        let (whole, rest) = match text.split_once('.') {
            Some((whole, rest)) => (whole, format!(".{rest}")),
            None => (text.as_str(), String::new()),
        };
        let mut out = String::new();
        for (i, c) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(c);
        }
        out + &rest
    };
    let free = |n: f64| {
        let text = grouped(n, 2);
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    match unit {
        Unit::Usd => format!("{sign}${}", grouped(n, 2)),
        Unit::Count => format!("{sign}{}", free(n)),
        Unit::Pct => format!("{sign}{}%", free(n)),
        Unit::Ms => format!("{sign}{} ms", free(n)),
        Unit::Gib => format!("{sign}{} GiB", free(n)),
        Unit::Seconds => format!("{sign}{} s", free(n)),
    }
}

/// The sheet as Markdown, with the user's edits in it: for copying,
/// saving as a note and asking the bot about it.
pub fn markdown(surface: &Surface, edits: &Edits) -> String {
    let title = surface.title();
    let mut out: Vec<String> = Vec::new();
    for (id, label, slot) in surface.reading() {
        let bare = |label: &str| label == title;
        let mut lines: Vec<String> = Vec::new();
        let cell = |text: &str| text.replace('|', "\\|").replace('\n', " ");
        match slot {
            Slot::Text { text } => lines.push(text.clone()),
            Slot::Metric { value, unit, .. } => {
                out.push(format!("**{label}: {}**", written(*value, *unit)));
                continue;
            }
            Slot::Rows { items } => {
                lines.extend(items.iter().map(|r| format!("- {}: {}", r.label, r.value)));
            }
            Slot::Meters { items } => lines.extend(
                items
                    .iter()
                    .map(|m| format!("- {}: {}", m.label, written(m.percent, Unit::Pct))),
            ),
            Slot::Chart { unit, points, .. } => lines.extend(
                points
                    .iter()
                    .map(|p| format!("- {}: {}", p.label, written(p.value, *unit))),
            ),
            Slot::Trend { unit, points } => {
                lines.push(format!("| When | {} |\n|---|---|", cell(label)));
                lines.extend(
                    points
                        .iter()
                        .map(|p| format!("| {} | {} |", cell(&p.label), written(p.value, *unit))),
                );
            }
            Slot::Table { columns, rows } => {
                let line = |row: &[String]| {
                    let cells: Vec<String> = row.iter().map(|c| cell(c)).collect();
                    format!("| {} |", cells.join(" | "))
                };
                lines.push(line(columns));
                lines.push(format!("|{}", "---|".repeat(columns.len())));
                lines.extend(rows.iter().map(|row| line(row)));
            }
            Slot::Checklist { items } => {
                let mark = |done: bool| if done { "x" } else { " " };
                lines.extend(items.iter().map(|item| {
                    let done = edits.ticked(id, &item.key).unwrap_or(item.done);
                    format!("- [{}] {}", mark(done), item.label)
                }));
                lines.extend(edits.added(id).iter().map(|item| {
                    let done = edits.ticked(id, &item.key).unwrap_or(item.done);
                    format!("- [{}] {}", mark(done), item.label)
                }));
            }
            Slot::Notes { initial } => {
                lines.push(edits.note(id).unwrap_or(initial).trim().to_string());
            }
            Slot::Playlist { tracks } => {
                lines.extend(
                    tracks
                        .iter()
                        .map(|t| format!("- {} · {}", t.title, t.artist)),
                );
            }
            Slot::Evidence { items } => {
                lines.extend(items.iter().map(|s| format!("- {}", s.label)));
            }
            Slot::Weather { card } => lines.extend(card.lines()),
            Slot::Music { card } => lines.extend(card.lines()),
            Slot::Panel { card } => lines.extend(card.lines()),
            Slot::Piece { piece } => lines.extend(piece.lines()),
            Slot::Log { events } => lines.extend(events.iter().map(|e| {
                let times = if e.times > 1 {
                    format!(" (×{})", e.times)
                } else {
                    String::new()
                };
                let when = [e.day.as_str(), &e.time, e.level.word(), &e.source]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("- {when}: {}{times}", e.text.replace('\n', "\n  "))
            })),
            Slot::Choice { items, selected } => {
                let picked = edits.picked(id).unwrap_or(selected);
                lines.extend(
                    items
                        .iter()
                        .filter(|o| o.key == picked)
                        .map(|o| o.label.clone()),
                );
            }
        }
        let body = lines.join("\n");
        if body.trim().is_empty() {
            continue;
        }
        if bare(label) {
            out.push(body);
        } else {
            out.push(format!("## {label}\n\n{body}"));
        }
    }
    out.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(markdown: &str) -> Vec<(String, Slot)> {
        let surface = sheet("s_a", "Answer sheet", markdown);
        surface.check().unwrap();
        surface
            .reading()
            .into_iter()
            .map(|(_, label, slot)| (label.to_string(), slot.clone()))
            .collect()
    }

    fn kinds(markdown: &str) -> Vec<&'static str> {
        made(markdown).iter().map(|(_, slot)| slot.kind()).collect()
    }

    #[test]
    fn an_answer_becomes_parts_in_its_order() {
        let parts = made(
            "Here is the plan.\n\n## Steps\n\n- [x] Write notes\n- [ ] Tag it\n\n\
             ## Builds\n| Target | Tests |\n|---|:--:|\n| Linux | **Passed** |\n| Mac | Pending |\n\n\
             **Total: $1,428.60**\n\nDisks:\n- Root: 71%\n- Home: 40 %\n",
        );
        let kinds: Vec<_> = parts.iter().map(|p| p.1.kind()).collect();
        assert_eq!(kinds, ["Text", "Checklist", "Table", "Metric", "Meters"]);
        assert_eq!(parts[0].0, "Answer sheet");
        assert_eq!(parts[1].0, "Steps");
        assert_eq!(parts[3].0, "Total");
        assert_eq!(parts[4].0, "Disks");
        match &parts[2].1 {
            Slot::Table { rows, .. } => assert_eq!(rows[0], ["Linux", "Passed"]),
            other => panic!("{other:?}"),
        }
        match &parts[3].1 {
            Slot::Metric { value, unit, .. } => assert_eq!((*value, *unit), (1428.6, Unit::Usd)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn numbers_over_time_become_a_line_and_other_tables_do_not() {
        let days = "| Day | Spend |\n|---|---|\n| Dec 16 | $47.10 |\n| Dec 17 | $54.30 |\n| Dec 18 | $51.20 |";
        assert_eq!(kinds(days), ["Trend"]);
        let people = "| Name | Age |\n|---|---|\n| Dana | 41 |\n| Lee | 37 |\n| Kim | 29 |";
        assert_eq!(kinds(people), ["Table"]);
        let mixed = "| Day | Cost |\n|---|---|\n| Mon | $4 |\n| Tue | 5 ms |\n| Wed | $6 |";
        assert_eq!(kinds(mixed), ["Table"]);
        for time in [
            "Monday",
            "Dec 16",
            "2026-12-16",
            "9:30",
            "3 PM",
            "2024",
            "Week 3",
            "Q2 2025",
        ] {
            assert!(is_time(time), "{time}");
        }
        for not in [
            "Marketing",
            "12",
            "Summary",
            "Room 12",
            "May I ask you something now",
        ] {
            assert!(!is_time(not), "{not}");
        }
    }

    #[test]
    fn prose_stays_prose() {
        for text in [
            "The cost: about four dollars.",
            "- Open the lid: turn it slowly until it clicks and then lift it off.\n- Wait",
            "- one\n- two",
            "- Docs: https://example.com\n- Repo: https://example.org",
            "- Fruit: apples\n  - green\n- Nuts: almonds",
            "```\n- [ ] not a task\n| a | b |\n|---|---|\n```",
        ] {
            assert_eq!(kinds(text), ["Text"], "{text}");
        }
    }

    #[test]
    fn nothing_is_lost_from_a_long_answer() {
        let long: String = (0..60)
            .map(|n| format!("## Part {n}\n\n- [ ] step {n}\n- [ ] more {n}\n\n"))
            .collect();
        let surface = sheet("s_a", "Long", &long);
        surface.check().unwrap();
        let text = markdown(&surface, &Edits::default());
        for n in 0..60 {
            assert!(text.contains(&format!("step {n}\n")), "step {n}");
        }
        // The longest answer the reader passes on, all one paragraph.
        let words = "wörd ".repeat(crate::reply::MAX_SHEET_CHARS / 5);
        let surface = sheet("s_a", "Long", &words);
        surface.check().unwrap();
        let kept: usize = markdown(&surface, &Edits::default())
            .matches("wörd")
            .count();
        assert_eq!(kept, words.matches("wörd").count());
    }

    #[test]
    fn a_code_block_cut_in_two_stays_code() {
        let code = format!("```rust\n{}```", "let a = 1;\n".repeat(800));
        let parts = pieces(&code);
        assert!(parts.len() > 1);
        for part in &parts {
            assert!(part.starts_with("```rust"), "{}", &part[..20]);
            assert!(part.ends_with("```"));
            assert!(part.chars().count() <= MAX_TEXT);
        }
    }

    #[test]
    fn parts_keep_their_names_while_the_answer_streams() {
        let whole =
            "Hello.\n\n- [ ] a\n- [ ] b\n\nMore text here.\n\n- Size: big\n- Shape: round\n";
        let end = sheet("s_a", "T", whole);
        let early = sheet("s_a", "T", &whole[..30]);
        let names =
            |s: &Surface| -> Vec<String> { s.reading().iter().map(|r| r.0.to_string()).collect() };
        assert_eq!(names(&early)[..2], names(&end)[..2]);
        // Any cut of it still makes a sheet.
        for (at, _) in whole.char_indices() {
            sheet("s_a", "T", &whole[..at]).check().unwrap();
        }
    }

    #[test]
    fn the_text_copy_holds_the_users_edits() {
        let surface = sheet("s_a", "Plan", "- [ ] pack\n- [x] book");
        let id = surface.reading()[0].0.to_string();
        let mut edits = Edits::default();
        let Slot::Checklist { items } = surface.slot(&id).unwrap() else {
            panic!()
        };
        edits.tick(&id, &items[0].key, true);
        edits.add_check(&id, "call | Sam").unwrap();
        assert_eq!(
            markdown(&surface, &edits),
            "- [x] pack\n- [x] book\n- [ ] call | Sam"
        );
    }

    #[test]
    fn a_table_survives_the_trip() {
        let text = "| A | B |\n|---|---|\n| x \\| y | 2 |\n| z | 3 |";
        let surface = sheet("s_a", "T", text);
        let again = sheet("s_a", "T", &markdown(&surface, &Edits::default()));
        assert_eq!(surface, again);
        assert_eq!(written(-1234567.5, Unit::Usd), "-$1,234,567.50");
        assert_eq!(written(42.0, Unit::Pct), "42%");
    }

    #[test]
    fn only_marks_in_pairs_are_taken_off() {
        for (text, left) in [
            ("**Total:** 5", "Total: 5"),
            ("a **big** and *small* one", "a big and small one"),
            ("__loud__, ***both***", "loud, both"),
            ("`**kwargs`", "**kwargs"),
            ("2**10 is 1024, 3**2 is 9", "2**10 is 1024, 3**2 is 9"),
            ("*.rs and *.toml", "*.rs and *.toml"),
            ("__init__.py", "__init__.py"),
            ("5 * 3 * 2 \u{e9}*", "5 * 3 * 2 \u{e9}*"),
            ("**open", "**open"),
            ("``", "``"),
        ] {
            assert_eq!(plain(text), left, "{text}");
        }
        let told = sheet(
            "s_a",
            "T",
            "**Costs:**\n\n- **Tent:** big\n- **Shape:** round",
        );
        assert_eq!(told.reading()[0].1, "Costs");
        assert_eq!(
            markdown(&told, &Edits::default()),
            "## Costs\n\n- Tent: big\n- Shape: round"
        );
    }

    #[test]
    fn a_tick_stays_with_its_line() {
        let list = |text: &str| match sheet("s_a", "T", text).reading()[0].2 {
            Slot::Checklist { items } => items.clone(),
            _ => panic!(),
        };
        let before = list("- [ ] pack\n- [ ] book\n- [ ] book");
        let after = list("- [ ] call\n- [ ] pack\n- [ ] book");
        assert_eq!(before[0].key, after[1].key);
        assert_ne!(before[0].key, after[0].key);
        assert_ne!(before[1].key, before[2].key);
        sheet("s_a", "T", "- [ ] a\n- [ ] a\n- [ ] a")
            .check()
            .unwrap();
    }
}
