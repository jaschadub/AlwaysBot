//! The records in what a source answered: JSON of any shape, or CSV.
//! Fields are found by name with some leeway, since the brain that wrote
//! the recipe may not have seen the data.

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone};
use serde_json::{Map, Value};

/// How deep a list may be wrapped.
const MAX_DEPTH: usize = 5;
/// The most rows read from a CSV file.
const MAX_CSV: usize = 5000;

pub type Record = Map<String, Value>;

/// What was printed or read, as JSON when it is JSON or CSV. Other text is
/// one record with a `text`.
pub fn read(text: &str) -> Value {
    let text = text.trim_start_matches('\u{feff}').trim();
    if let Ok(value @ (Value::Array(_) | Value::Object(_))) = serde_json::from_str(text) {
        return value;
    }
    csv(text).map_or_else(|| serde_json::json!({ "text": text }), Value::Array)
}

/// Rows with a header line, separated by commas, semicolons or tabs.
fn csv(text: &str) -> Option<Vec<Value>> {
    let head = text.lines().next()?;
    let by = [',', ';', '\t']
        .into_iter()
        .max_by_key(|by| head.matches(*by).count())?;
    if !head.contains(by) {
        return None;
    }
    let mut rows = split(text, by).into_iter();
    let names: Vec<String> = rows.next()?.iter().map(|n| n.trim().to_string()).collect();
    if names.iter().any(String::is_empty) {
        return None;
    }
    let records: Vec<Value> = rows
        .filter(|row| row.iter().any(|cell| !cell.trim().is_empty()))
        .take(MAX_CSV)
        .map(|row| {
            let cells = row.into_iter().map(|cell| cell.trim().to_string().into());
            Value::Object(names.iter().cloned().zip(cells).collect())
        })
        .collect();
    (!records.is_empty()).then_some(records)
}

pub(super) fn split(text: &str, by: char) -> Vec<Vec<String>> {
    let mut rows = vec![vec![String::new()]];
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let row = rows.last_mut().expect("there is always a row");
        let cell = row.last_mut().expect("there is always a cell");
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' if quoted || cell.trim().is_empty() => quoted = !quoted,
            '\n' if !quoted => rows.push(vec![String::new()]),
            '\r' if !quoted => {}
            c if c == by && !quoted => row.push(String::new()),
            c => cell.push(c),
        }
    }
    rows
}

/// The records of an answer: the list at `path`, or else the longest list
/// of records in it, or else the answer itself as one record.
pub fn records(answer: &Value, path: &str) -> Vec<Record> {
    let named = (!path.is_empty())
        .then(|| {
            path.split('.').try_fold(answer, |at, key| match at {
                Value::Array(list) => list.get(key.parse::<usize>().ok()?),
                at => at.get(key),
            })
        })
        .flatten();
    let list = match named {
        Some(value) => value.as_array().or_else(|| longest(value, 1)),
        None => longest(answer, 0),
    };
    match list {
        Some(list) => list
            .iter()
            .filter_map(|value| match value {
                Value::Object(record) => Some(record.clone()),
                Value::Null | Value::Array(_) => None,
                plain => Some(Map::from_iter([("value".to_string(), plain.clone())])),
            })
            .collect(),
        None => named
            .unwrap_or(answer)
            .as_object()
            .cloned()
            .into_iter()
            .collect(),
    }
}

fn longest(value: &Value, depth: usize) -> Option<&Vec<Value>> {
    if depth > MAX_DEPTH {
        return None;
    }
    match value {
        Value::Array(list) if depth == 0 || list.iter().any(Value::is_object) => Some(list),
        // A record's own lists belong to it; only the lists beside each
        // other count.
        Value::Object(record) => record
            .values()
            .filter_map(|value| longest(value, depth + 1))
            .max_by_key(|list| list.len()),
        _ => None,
    }
}

/// The names of the fields most records have, those of a record inside
/// each written `outer.inner`.
pub fn fields(records: &[Record]) -> Vec<String> {
    let few = &records[..records.len().min(30)];
    let mut names: Vec<String> = Vec::new();
    for record in few {
        for (key, value) in record {
            let inner = match value {
                Value::Object(inner) => Some(inner),
                Value::Array(list) => list.first().and_then(Value::as_object),
                _ => None,
            };
            let all = match inner {
                Some(inner) => inner.keys().map(|k| format!("{key}.{k}")).collect(),
                None => vec![key.clone()],
            };
            for name in all {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
    }
    names.retain(|name| {
        let with = few
            .iter()
            .filter(|r| at(r, name).is_some_and(|v| !v.is_null() && v != ""))
            .count();
        with * 2 >= few.len()
    });
    names
}

/// The value at `path`; the first entry of a list on the way.
pub fn at<'a>(record: &'a Record, path: &str) -> Option<&'a Value> {
    if let Some(value) = record.get(path) {
        return Some(value);
    }
    let (key, rest) = path.split_once('.')?;
    let mut value = record.get(key)?;
    for key in rest.split('.') {
        if let Value::Array(list) = value {
            if let Some(entry) = key.parse::<usize>().ok().and_then(|n| list.get(n)) {
                value = entry;
                continue;
            }
            value = list.first()?;
        }
        value = value.get(key)?;
    }
    Some(value)
}

/// The field that `wanted` names: that one, one written a little
/// differently, or the only one with that word in it.
pub fn field(fields: &[String], wanted: &str) -> Option<String> {
    let wanted = wanted.trim();
    if wanted.is_empty() {
        return None;
    }
    if let Some(same) = fields.iter().find(|name| *name == wanted) {
        return Some(same.clone());
    }
    let plain = |name: &str| super::super::feeds::spaced(name);
    let wanted = plain(wanted);
    if wanted.is_empty() {
        return None;
    }
    let one = |fits: &dyn Fn(&str) -> bool| {
        let mut found = fields.iter().filter(|name| fits(name));
        let first = found.next()?;
        found.next().is_none().then(|| first.clone())
    };
    one(&|name| plain(name) == wanted)
        .or_else(|| one(&|name| plain(name.rsplit('.').next().unwrap_or(name)) == wanted))
        .or_else(|| one(&|name| plain(name).split(' ').any(|word| word == wanted)))
        // "covers" for "cover".
        .or_else(|| one(&|name| Some(plain(name).as_str()) == wanted.strip_suffix('s')))
}

pub fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(text) => number_in(text),
        _ => None,
    }
    .filter(|n| n.is_finite())
}

/// The number in "$1,234.50", "42 %" or "-3.1"; `None` for other words
/// around it, so that no name with a digit counts as one.
pub fn number_in(text: &str) -> Option<f64> {
    let text = text.trim();
    let bare: String = text
        .trim_start_matches(['$', '€', '£', '¥', '+'])
        .trim_end_matches(['%', '€', '$', '£', ' '])
        .replace(',', "");
    let bare = bare.trim().replace('\u{2212}', "-");
    let digits = bare.strip_prefix('-').unwrap_or(&bare);
    let is_number = digits.starts_with(|c: char| c.is_ascii_digit() || c == '.')
        && digits.contains(|c: char| c.is_ascii_digit());
    is_number.then(|| bare.parse().ok())?
}

/// The moment a value names, and whether it has a time of day.
pub fn moment(value: &Value) -> Option<(DateTime<Local>, bool)> {
    match value {
        Value::Number(n) => {
            let n = n.as_i64()?;
            // Seconds or milliseconds since 1970, from 1990 on.
            let seconds = if n > 100_000_000_000 { n / 1000 } else { n };
            (seconds > 631_152_000)
                .then(|| Local.timestamp_opt(seconds, 0).single())
                .flatten()
                .map(|at| (at, true))
        }
        Value::String(text) => moment_in(text.trim()),
        _ => None,
    }
}

fn moment_in(text: &str) -> Option<(DateTime<Local>, bool)> {
    if let Ok(at) = DateTime::parse_from_rfc3339(text) {
        return Some((at.with_timezone(&Local), true));
    }
    for form in ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M"] {
        if let Ok(at) = NaiveDateTime::parse_from_str(text, form) {
            return Some((Local.from_local_datetime(&at).earliest()?, true));
        }
    }
    for form in ["%Y-%m-%d", "%m/%d/%Y", "%b %d, %Y", "%B %d, %Y"] {
        if let Ok(day) = NaiveDate::parse_from_str(text, form) {
            let start = day.and_hms_opt(0, 0, 0)?;
            return Some((Local.from_local_datetime(&start).earliest()?, false));
        }
    }
    None
}

/// What common codes stand for.
const COINS: [(&str, &str); 14] = [
    ("BTC", "Bitcoin"),
    ("ETH", "Ethereum"),
    ("SOL", "Solana"),
    ("XRP", "XRP"),
    ("ADA", "Cardano"),
    ("DOGE", "Dogecoin"),
    ("LTC", "Litecoin"),
    ("DOT", "Polkadot"),
    ("LINK", "Chainlink"),
    ("AVAX", "Avalanche"),
    ("XMR", "Monero"),
    ("BCH", "Bitcoin Cash"),
    ("XLM", "Stellar"),
    ("TRX", "Tron"),
];

pub fn coin_name(code: &str) -> Option<&'static str> {
    COINS
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, name)| *name)
}

/// The code of a coin by its code or name.
pub fn coin(word: &str) -> Option<&'static str> {
    COINS
        .iter()
        .find(|(code, name)| code.eq_ignore_ascii_case(word) || name.eq_ignore_ascii_case(word))
        .map(|(code, _)| *code)
}

const CURRENCIES: [(&str, &str, &[&str]); 20] = [
    ("USD", "US dollar", &["dollar", "dollars", "usd"]),
    ("EUR", "Euro", &["euro", "euros"]),
    ("GBP", "British pound", &["pound", "pounds", "sterling"]),
    ("JPY", "Japanese yen", &["yen"]),
    ("CAD", "Canadian dollar", &[]),
    ("AUD", "Australian dollar", &[]),
    ("CHF", "Swiss franc", &["franc", "francs"]),
    ("CNY", "Chinese yuan", &["yuan"]),
    ("INR", "Indian rupee", &["rupee", "rupees"]),
    ("MXN", "Mexican peso", &["peso", "pesos"]),
    ("BRL", "Brazilian real", &["reais"]),
    ("SEK", "Swedish krona", &["krona", "kronor"]),
    ("NOK", "Norwegian krone", &[]),
    ("DKK", "Danish krone", &[]),
    ("PLN", "Polish zloty", &["zloty"]),
    ("CZK", "Czech koruna", &["koruna"]),
    ("NZD", "New Zealand dollar", &[]),
    ("SGD", "Singapore dollar", &[]),
    ("KRW", "South Korean won", &[]),
    ("ZAR", "South African rand", &["rand"]),
];

pub fn currency_name(code: &str) -> Option<&'static str> {
    CURRENCIES
        .iter()
        .find(|(c, _, _)| *c == code)
        .map(|(_, name, _)| *name)
}

/// The codes of all currencies.
pub fn currencies() -> impl Iterator<Item = &'static str> {
    CURRENCIES.iter().map(|(code, _, _)| *code)
}

/// The code of a currency by its code or everyday name.
pub fn currency(word: &str) -> Option<&'static str> {
    CURRENCIES
        .iter()
        .find(|(code, _, words)| code.eq_ignore_ascii_case(word) || words.contains(&word))
        .map(|(code, _, _)| *code)
}
