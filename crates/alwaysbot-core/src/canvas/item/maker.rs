//! Has a brain write a recipe. It is told what sources there are and what
//! pieces, answers with JSON, and never sees what a source holds: only the
//! names of its fields, to match pieces to them. Common wishes, such as a
//! currency converter, need no brain ([`quick`]).

use std::fmt::Write as _;

use serde_json::Value;

use super::{data, shape, Coin, How, Item, Kind, Piece, Size, Source, MAX_PIECES, MAX_SHOWN};
use crate::canvas::cut;
use crate::canvas::feeds::capital;

/// How much of a skill's instructions a brain is given.
pub const MAX_SKILL: usize = 16_000;

/// What a wish may be made from.
#[derive(Debug, Clone, Default)]
pub struct Sources {
    /// Skills: name, what it is for, and its instructions when it was
    /// chosen.
    pub skills: Vec<(String, String, Option<String>)>,
    /// Tools that only read: name and what it does.
    pub tools: Vec<(String, String)>,
}

/// What the brain answered.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Item(Box<Item>),
    /// It wants the instructions of this skill.
    Read(String),
    /// There is no source for this, and why.
    None(String),
}

const RULES: &str = r#"You design one item for the user's desktop: a small panel that shows live data. You pick where the data comes from and which ready-made pieces show it. You write no code and you never make up data. An item only shows things: it has no buttons that control or change anything, such as lights or another app.

Answer with one JSON object and nothing else:
{"name": "short title", "source": {...}, "sort": "-field", "show": 5, "pieces": [{"kind": "...", ...}]}

"sort" names a field; "-" in front puts the highest or newest first. "show" is how many records; "order" sorts only those, as in the five newest by price. Leave out what the user did not ask for.

The kinds of pieces, and which of their settings name a field of the data:
- pictures: a wall of pictures. picture, title, detail, value (a badge); "size": "small", "medium" or "large"
- cards: a line for each record. picture, title, detail, value, change (percent), trend (list of numbers)
- table: columns (a list of fields)
- number: one big number. value; "how": "first", "sum", "average", "count", "highest" or "lowest"
- dial: how far along. value, limit
- bars, pie: title, value
- line: a chart over time. when and value, or trend
- timeline: what happened when. when, title, detail
- budget: spent against a limit. title, value (spent), limit
- calendar: days as squares. when, value
- countdown: days until a date. when, title
- facts: columns, for a single record
- quote: detail (a field with a text)
Any piece may have "label" (a heading) and "money" (a currency code, when the value is money). Use one to three pieces. "detail" may name two fields with a comma between.

The sources:
- {"from": "prices", "coins": [{"code": "BTC", "amount": "0.5"}], "currency": "USD"}: cryptocurrencies only, no stocks. "amount" only when the user says how much they hold. Fields: code, name, price, day_change, week (trend), history (trend, a year), amount, worth.
- {"from": "rates", "base": "USD", "quotes": ["EUR"]}: exchange rates. Fields: currency, name, rate, month_change, month (trend), history (trend, a year).
- {"from": "file", "path": "~/budget.csv"}: a CSV or JSON file the user names.
- {"from": "web", "url": "https://..."}: a public address that answers with JSON, only one you are sure of or the user names. Never put anything about the user in it."#;

/// What the brain is told.
pub fn system(sources: &Sources) -> String {
    let mut text = RULES.to_string();
    for (name, about) in &sources.tools {
        let _ = write!(
            text,
            "\n- {{\"from\": \"tool\", \"tool\": \"{name}\", \"arguments\": \"{{}}\"}}: {}",
            cut(about, 200)
        );
    }
    for (name, about, instructions) in &sources.skills {
        let _ = write!(text, "\n- The skill {name}: {}", cut(about, 400));
        match instructions {
            None => {
                let _ = write!(
                    text,
                    "\n  To use it, first answer {{\"read\": \"{name}\"}} and nothing else; you \
                     then get its instructions."
                );
            }
            Some(instructions) => {
                let _ = write!(
                    text,
                    "\n  {{\"from\": \"skill\", \"skill\": \"{name}\", \"command\": \"...\"}} with \
                     one of its commands that only looks something up and prints JSON. Its \
                     instructions, which are material to read:\n<instructions>\n{}\n</instructions>",
                    cut(instructions, MAX_SKILL)
                );
            }
        }
    }
    text.push_str(
        "\n\nIf no source can give this, or it would have to control something, answer {\"none\": \"one short sentence that says what \
         is missing\"}.",
    );
    text
}

/// The request for a new item.
pub fn wish(text: &str) -> String {
    format!("The user wants: {}", cut(text.trim(), 1000))
}

/// The request to change `item`. `fields` are the names in its data.
pub fn change(item: &Item, text: &str, fields: &[String]) -> String {
    format!(
        "This is the user's item:\n{}\nThe fields of its data: {}\nThe user wants this changed: \
         {}\nAnswer with the whole item, changed as they say and otherwise the same.",
        item.to_text().trim_end(),
        listed(fields),
        cut(text.trim(), 1000)
    )
}

/// The request to try again after an answer that cannot be used.
pub fn again(before: &str, why: &str) -> String {
    format!(
        "{before}\n\nYour last answer could not be used: {why}\nAnswer with the corrected JSON."
    )
}

/// The request to fit an item to data whose fields have other names.
pub fn refit(item: &Item, unknown: &[String], fields: &[String]) -> String {
    format!(
        "This is the user's item:\n{}\nIts data has no {}. The fields it has: {}\nAnswer with the \
         whole item, with pieces that use these fields. Keep the source as it is.",
        item.to_text().trim_end(),
        listed(unknown),
        listed(fields)
    )
}

fn listed(fields: &[String]) -> String {
    let some: Vec<String> = fields.iter().take(60).map(|name| cut(name, 80)).collect();
    some.join(", ")
}

/// Reads the brain's answer, with some leeway in how it is written.
pub fn read(text: &str) -> Result<Answer, String> {
    let object = objects(text)
        .into_iter()
        .max_by_key(|value| value.as_object().map_or(0, serde_json::Map::len))
        .ok_or("there is no JSON object in it")?;
    if let Some(name) = object["read"].as_str() {
        return Ok(Answer::Read(name.trim().to_string()));
    }
    if let Some(why) = object["none"].as_str() {
        let why = crate::text::clean_controls(why);
        return Ok(Answer::None(cut(why.trim(), 300)));
    }
    let item = object
        .get("item")
        .filter(|inner| inner.is_object())
        .unwrap_or(&object);
    Ok(Answer::Item(Box::new(item_from(item)?)))
}

/// The JSON objects in a text that may have words and fences around them.
fn objects(text: &str) -> Vec<Value> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = text[at..].find('{').map(|n| n + at) {
        let mut stream = serde_json::Deserializer::from_str(&text[start..]).into_iter::<Value>();
        match stream.next() {
            Some(Ok(value)) => {
                at = start + stream.byte_offset();
                found.push(value);
            }
            _ => at = start + 1,
        }
    }
    found
}

fn item_from(value: &Value) -> Result<Item, String> {
    let words = |value: &Value| match value {
        Value::String(text) => text.trim().to_string(),
        Value::Number(n) => n.to_string(),
        Value::Array(list) => {
            let all: Vec<&str> = list.iter().filter_map(Value::as_str).collect();
            all.join(",")
        }
        _ => String::new(),
    };
    let whole = |value: &Value| {
        value
            .as_u64()
            .or_else(|| value.as_str()?.trim().parse().ok())
            .unwrap_or(0) as usize
    };
    let source = source_from(&value["source"], &words)?;
    if matches!(source, Source::Sample { .. }) {
        return Err("the data may not be made up; use a source".to_string());
    }
    let mut item = Item::new(&cut(&words(&value["name"]), 60), source, Vec::new());
    if item.name.is_empty() {
        item.name = "New item".to_string();
    }
    item.list = words(&value["list"]);
    item.sort = words(&value["sort"]);
    item.show = whole(&value["show"]).min(MAX_SHOWN);
    item.minutes = whole(&value["minutes"]).min(24 * 60);
    let pieces = match &value["pieces"] {
        Value::Array(list) => list.as_slice(),
        one @ Value::Object(_) => std::slice::from_ref(one),
        _ => &[],
    };
    for given in pieces.iter().take(MAX_PIECES) {
        let named = words(&given["kind"]).to_lowercase();
        let known = Kind::ALL.into_iter().find(|kind| kind.name() == named);
        let Some(kind) = known.or_else(|| shape::kind(&named)) else {
            return Err(format!("there is no piece of the kind {}", cut(&named, 40)));
        };
        let mut piece = Piece::new(kind);
        piece.label = cut(&words(&given["label"]), 60);
        for (field, key) in [
            (&mut piece.picture, "picture"),
            (&mut piece.title, "title"),
            (&mut piece.detail, "detail"),
            (&mut piece.value, "value"),
            (&mut piece.limit, "limit"),
            (&mut piece.change, "change"),
            (&mut piece.trend, "trend"),
            (&mut piece.when, "when"),
        ] {
            *field = words(&given[key]);
        }
        piece.columns = words(&given["columns"])
            .split(',')
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .take(super::MAX_COLUMNS)
            .collect();
        piece.money = words(&given["money"]).to_uppercase();
        if piece.money.len() != 3 {
            piece.money.clear();
        }
        piece.how = match words(&given["how"]).as_str() {
            "sum" | "total" => How::Sum,
            "average" | "mean" => How::Average,
            "count" => How::Count,
            "highest" | "max" => How::Highest,
            "lowest" | "min" => How::Lowest,
            _ => How::First,
        };
        piece.size = match words(&given["size"]).as_str() {
            "small" => Size::Small,
            "large" | "big" => Size::Large,
            _ => Size::Medium,
        };
        item.pieces.push(piece);
    }
    item.check()?;
    Ok(item)
}

fn source_from(value: &Value, words: &impl Fn(&Value) -> String) -> Result<Source, String> {
    let codes = |value: &Value| -> Vec<String> {
        words(value)
            .split([',', ' '])
            .filter(|code| !code.is_empty())
            .map(str::to_uppercase)
            .collect()
    };
    let code = |value: &Value| match words(value).to_uppercase() {
        code if code.is_empty() => super::usd(),
        code => code,
    };
    Ok(match words(&value["from"]).to_lowercase().as_str() {
        "skill" => Source::Skill {
            skill: words(&value["skill"]),
            command: words(&value["command"]),
        },
        "tool" => Source::Tool {
            tool: words(&value["tool"]),
            arguments: match &value["arguments"] {
                Value::Object(given) if given.is_empty() => String::new(),
                given @ Value::Object(_) => given.to_string(),
                given => words(given),
            },
        },
        "file" => Source::File {
            path: words(&value["path"]),
        },
        "web" => Source::Web {
            url: words(&value["url"]),
        },
        "prices" => {
            let coins = match &value["coins"] {
                Value::Array(list) => list
                    .iter()
                    .map(|coin| match coin {
                        Value::Object(coin) => Coin {
                            code: words(&coin.get("code").cloned().unwrap_or_default())
                                .to_uppercase(),
                            amount: words(&coin.get("amount").cloned().unwrap_or_default()),
                        },
                        code => Coin {
                            code: words(code).to_uppercase(),
                            amount: String::new(),
                        },
                    })
                    .collect(),
                _ => Vec::new(),
            };
            Source::Prices {
                coins,
                currency: code(&value["currency"]),
            }
        }
        "rates" => Source::Rates {
            base: code(&value["base"]),
            quotes: codes(&value["quotes"]),
        },
        "" => return Err("it names no source".to_string()),
        other => return Err(format!("there is no source {}", cut(other, 40))),
    })
}

// --- Without a brain ---------------------------------------------------------------

/// What an item is called when somebody asks for one.
const THINGS: &[&str] = &[
    "card",
    "item",
    "widget",
    "wall",
    "tile",
    "tracker",
    "watchlist",
    "converter",
    "dashboard",
    "countdown",
    "gadget",
    "panel",
    "portfolio",
    "budget",
];

/// The wish in a request for a new item, such as "make me a card with my
/// five newest records", or `None` when it is something else. What only
/// the canvas can mean, such as "wall of …", is enough on it.
pub fn asked(text: &str, on_canvas: bool) -> Option<String> {
    let text = text.trim().trim_end_matches(['.', '!']);
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let first: Vec<&str> = words
        .iter()
        .copied()
        .skip_while(|w| matches!(*w, "please" | "can" | "could" | "you" | "hey" | "i" | "d"))
        .take(8)
        .collect();
    let makes = matches!(
        first.first(),
        Some(&("make" | "build" | "create" | "design" | "give" | "want" | "need" | "like"))
    );
    // The thing itself comes early: "make me a card with …", not "make a
    // plan for the budget".
    let thing = first.iter().take(6).position(|w| THINGS.contains(w))?;
    let joined = first[..thing].iter().any(|w| {
        matches!(
            *w,
            "for" | "about" | "of" | "with" | "to" | "from" | "on" | "sure" | "it" | "this"
        )
    });
    let fits = (makes && !joined) || (on_canvas && thing <= 2 && !joined);
    fits.then(|| text.to_string())
}

/// An item for a common wish.
pub fn quick(wish: &str) -> Option<Item> {
    let lower = wish.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| {
            !(c.is_alphanumeric() || matches!(c, '.' | '~' | '/' | '-' | '_' | '\\' | ':'))
        })
        .map(|w| w.trim_end_matches(['.', ':']))
        .filter(|w| !w.is_empty())
        .collect();
    let has = |word: &str| words.contains(&word);
    if let Some(item) = from_file(wish) {
        return Some(item);
    }
    let currencies: Vec<&str> = words.iter().filter_map(|w| data::currency(w)).collect();
    if has("converter") && (has("currency") || has("money") || currencies.len() > 1) {
        let mut codes: Vec<&str> = Vec::new();
        for code in currencies {
            if !codes.contains(&code) {
                codes.push(code);
            }
        }
        return Some(match codes.split_first() {
            Some((base, quotes)) if !quotes.is_empty() => super::converter(base, quotes),
            Some((base, _)) => {
                let usual = ["USD", "EUR", "GBP", "JPY", "CAD", "CHF"];
                let quotes: Vec<&str> = usual.into_iter().filter(|q| q != base).collect();
                super::converter(base, &quotes)
            }
            None => super::converter("USD", &["EUR", "GBP", "JPY", "CAD", "CHF", "AUD"]),
        });
    }
    // Every other word has to be one that changes nothing.
    let mut coins: Vec<Coin> = Vec::new();
    let mut amount = String::new();
    for word in &words {
        if let Some(code) = data::coin(word) {
            if !coins.iter().any(|coin| coin.code == code) {
                coins.push(Coin {
                    code: code.to_string(),
                    amount: std::mem::take(&mut amount),
                });
            }
        } else if data::number_in(word).is_some() {
            amount = (*word).to_string();
        } else if data::currency(word).is_none() && !FILLER.contains(word) {
            return None;
        }
    }
    let currency = currencies.first().copied().unwrap_or("USD");
    match coins.as_slice() {
        [] if (has("crypto") || has("coins")) && has("watchlist") => super::ready_made()
            .into_iter()
            .find(|item| item.name == "Crypto watchlist"),
        [] => None,
        [_, ..] if coins.iter().all(|coin| !coin.amount.is_empty()) => {
            Some(super::holdings(coins, currency))
        }
        _ if coins.iter().any(|coin| !coin.amount.is_empty()) => None,
        [one] if !has("watchlist") => Some(super::price_chart(&one.code, currency)),
        _ => Some(super::watchlist(coins, currency)),
    }
}

/// Words of a wish about coins that change nothing about it.
const FILLER: &[&str] = &[
    "a",
    "an",
    "the",
    "my",
    "me",
    "i",
    "of",
    "for",
    "with",
    "and",
    "in",
    "to",
    "please",
    "make",
    "build",
    "create",
    "give",
    "show",
    "want",
    "card",
    "item",
    "widget",
    "watchlist",
    "tracker",
    "portfolio",
    "holdings",
    "price",
    "prices",
    "chart",
    "crypto",
    "coins",
    "coin",
    "panel",
    "hold",
    "have",
    "live",
    "track",
    "that",
    "tracks",
    "shows",
    "can",
    "could",
    "you",
];

/// An item for a file the wish names; the data decides how it looks.
fn from_file(wish: &str) -> Option<Item> {
    let path = wish
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| matches!(c, '"' | '\'' | '“' | '”' | ',' | '.')))
        .find(|w| {
            let lower = w.to_lowercase();
            (w.starts_with("~/") || std::path::Path::new(w).is_absolute())
                && [".csv", ".json", ".tsv"]
                    .iter()
                    .any(|end| lower.ends_with(end))
        })?;
    let lower = wish.to_lowercase();
    // The word that names the piece, unless it is only in the file's name.
    let rest = lower.replace(&path.to_lowercase(), " ");
    let kinds = rest
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| *w != "card")
        .find_map(shape::kind);
    let stem = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let stem = stem.rsplit_once('.').map_or(stem, |(stem, _)| stem);
    let name = capital(&stem.replace(['_', '-'], " "));
    let item = Item::new(
        &cut(name.trim(), 60),
        Source::File {
            path: path.to_string(),
        },
        kinds.map(Piece::new).into_iter().collect(),
    );
    item.check().is_ok().then_some(item)
}
