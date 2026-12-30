//! Has a brain write a recipe. It is told what sources there are and what
//! pieces, answers with JSON, and never sees what a source holds: only the
//! names of its fields, to match pieces to them. Common wishes, such as a
//! currency converter, need no brain ([`quick`]).

use std::fmt::Write as _;

use serde_json::Value;

use super::{
    data, own, shape, Action, Check, Coin, How, Item, Kind, Piece, Second, Size, Source, Tap,
    MAX_PIECES, MAX_SHOWN,
};
use crate::canvas::cut;
use crate::canvas::feeds::capital;
use crate::home::Home;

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
    /// Tools that do something, for buttons.
    pub acts: Vec<(String, String)>,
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

const RULES: &str = r#"You design one item for the user's desktop: a small panel that shows live data. You pick where the data comes from and which ready-made pieces show it. You write no code and you never make up data. An item shows things. The only things it can do are add to the user's own list and offer buttons, which ask the user before they run.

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
- log: taps that add to a list of the user's own, for tracking what they do. Only with the source "mine". "taps": [{"label": "Glass", "what": "water", "amount": "1"}], "unit": "glasses", "goal": 8 (a day)
- kanban: cards in columns that the user drags. by (the field with the columns), title, detail, value; "lanes": ["To do", "Doing", "Done"]
- status: a light for each record. title, value (a state such as "up" or "failed"), detail
- button: "label" and "run", one of {"do": "skill", "skill": "...", "command": "..."}, {"do": "tool", "tool": "...", "arguments": "{}"} or {"do": "home", "device": "the device as the user calls it", "act": "on"} (or off, start, open, close, lock, set with "value")
Any piece may have "label" (a heading) and "money" (a currency code, when the value is money). Use one to three pieces. "detail" may name two fields with a comma between.
"tabs" in the object names a field whose values become tabs to pick from, and "search": true adds a search box. Both only when the user asks for them.
For two kinds of data in one item, add "second": {"source": {...}, "sort": "-field", "show": 5} and put "second": true on each piece that shows it.

The sources:
- {"from": "prices", "coins": [{"code": "BTC", "amount": "0.5"}], "currency": "USD"}: cryptocurrencies only, no stocks. "amount" only when the user says how much they hold. Fields: code, name, price, day_change, week (trend), history (trend, a year), amount, worth.
- {"from": "rates", "base": "USD", "quotes": ["EUR"]}: exchange rates. Fields: currency, name, rate, month_change, month (trend), history (trend, a year).
- {"from": "file", "path": "~/budget.csv"}: a CSV or JSON file the user names.
- {"from": "web", "url": "https://..."}: a public address that answers with JSON, only one you are sure of or the user names. Never put anything about the user in it.
- {"from": "mine", "list": "water"}: a list the user fills by tapping or as kanban cards. Fields: when, day, what, amount for a log (amount adds up in bars, pie, calendar); card, lane, added for a kanban board.
- {"from": "calendar"}: the next days in the user's calendar. Fields: title, when, ends, place, calendar.
- {"from": "checks", "checks": [{"name": "Blog", "what": "https://example.com"}, {"what": "nas:22"}, {"name": "Backup", "what": "~/Backups", "hours": 24}]}: whether sites, servers and files are there, and changed within the hours. Only ones the user names. Fields: name, state, detail.
- {"from": "nothing"}: for an item that only has buttons."#;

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
    if !sources.acts.is_empty() {
        text.push_str("\n\nTools only a button may run:");
        for (name, about) in &sources.acts {
            let _ = write!(text, "\n- {name}: {}", cut(about, 200));
        }
        text.push_str("\n\nMore sources:");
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
        "\n\nIf no source can give this and no button can do it, answer {\"none\": \"one short sentence that says what \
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
    item.tabs = words(&value["tabs"]);
    item.search = value["search"].as_bool().unwrap_or(false);
    let second = &value["second"];
    if second["source"].is_object() {
        item.second = Some(Second {
            source: source_from(&second["source"], &words)?,
            list: words(&second["list"]),
            sort: words(&second["sort"]),
            show: whole(&second["show"]).min(MAX_SHOWN),
        });
    }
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
            (&mut piece.by, "by"),
            (&mut piece.unit, "unit"),
        ] {
            *field = words(&given[key]);
        }
        piece.columns = words(&given["columns"])
            .split(',')
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .take(super::MAX_COLUMNS)
            .collect();
        piece.goal = whole(&given["goal"]);
        piece.second = item.second.is_some() && given["second"].as_bool().unwrap_or(false);
        let few = |value: &Value| {
            let all = value.as_array().into_iter().flatten();
            all.take(super::MAX_COLUMNS).cloned().collect::<Vec<_>>()
        };
        piece.lanes = few(&given["lanes"])
            .iter()
            .map(|lane| cut(&words(lane), 40))
            .collect();
        piece.taps = few(&given["taps"])
            .iter()
            .map(|tap| match tap {
                Value::Object(_) => Tap {
                    label: cut(&words(&tap["label"]), 40),
                    what: cut(&words(&tap["what"]), 80),
                    amount: words(&tap["amount"]),
                },
                label => Tap {
                    label: cut(&words(label), 40),
                    ..Tap::default()
                },
            })
            .collect();
        if kind == Kind::Button {
            piece.run = Some(action_from(&given["run"], &words)?);
        }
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
        "mine" => Source::Mine {
            list: own::named(&words(&value["list"])),
        },
        "calendar" => Source::Calendar {},
        "nothing" | "none" => Source::Nothing {},
        "checks" => Source::Checks {
            checks: value["checks"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|check| Check {
                    name: cut(&words(&check["name"]), 60),
                    what: match check {
                        Value::String(what) => what.clone(),
                        check => words(&check["what"]),
                    },
                    hours: check["hours"].as_u64().unwrap_or(0) as usize,
                })
                .collect(),
        },
        "" => return Err("it names no source".to_string()),
        other => return Err(format!("there is no source {}", cut(other, 40))),
    })
}

fn action_from(value: &Value, words: &impl Fn(&Value) -> String) -> Result<Action, String> {
    let arguments = || match &value["arguments"] {
        Value::Object(given) if given.is_empty() => String::new(),
        given @ Value::Object(_) => given.to_string(),
        given => words(given),
    };
    Ok(match words(&value["do"]).to_lowercase().as_str() {
        "skill" => Action::Skill {
            skill: words(&value["skill"]),
            command: words(&value["command"]),
        },
        "tool" => Action::Tool {
            tool: words(&value["tool"]),
            arguments: arguments(),
        },
        "home" => Action::Home {
            device: words(&value["device"]),
            act: words(&value["act"]).to_lowercase(),
            value: value["value"].as_u64().and_then(|n| u16::try_from(n).ok()),
        },
        _ => return Err("the button does not say what it runs".to_string()),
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
    "kanban",
    "button",
    "buttons",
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
    // "As a kanban board" changes the item in front, and a card for a board
    // there is, is not a new item.
    if first.first() == Some(&"as")
        || (words.contains(&"kanban")
            && ["to my kanban", "to the kanban"]
                .iter()
                .any(|to| lower.contains(to)))
    {
        return None;
    }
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
    if let Some(item) = kanban(wish)
        .or_else(|| logged(wish))
        .or_else(|| lights(wish))
    {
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

/// The words in small letters, without what stands around them.
fn bare(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

const SMALL: &[&str] = &[
    "a", "an", "the", "my", "me", "i", "please", "can", "could", "you", "want", "need", "like",
    "to", "make", "build", "create", "give", "add", "show", "new", "empty", "for", "of", "card",
    "sheet", "item", "daily", "simple", "quick",
];

/// Ways "kanban" is written, and heard.
const SPELLINGS: &[&str] = &[
    "kan ban",
    "kan-ban",
    "canban",
    "can-ban",
    "can ban board",
    "kaban board",
    "kamban",
    "kanbon",
    "trello style",
    "trello-style",
    "trello like",
    "trello-like",
];

/// Words before "kanban" that ask for one.
const MAKING: &[&str] = &[
    "make", "build", "create", "design", "give", "want", "need", "like", "add", "start", "set",
    "open", "show", "put", "generate", "get", "have", "let's", "lets", "new", "draw", "pin",
    "bring",
];

/// Words before "kanban" that change nothing.
const AROUND_KANBAN: &[&str] = &[
    "a", "an", "the", "my", "me", "i", "i'd", "id", "please", "can", "could", "would", "will",
    "you", "we", "us", "to", "up", "just", "also", "now", "another", "empty", "simple", "basic",
    "quick", "blank", "little", "small", "nice", "daily", "hey", "hi", "ok", "okay", "one", "of",
    "those", "own", "fresh", "out",
];

/// The text with "kanban" spelled one way, without the "please" and the
/// punctuation around it, and with nothing said before the request, such
/// as the bot's name. `None` when it is not about a kanban board.
fn about_kanban(text: &str) -> Option<String> {
    let mut text = text.replace('\u{2019}', "'").trim().to_string();
    // Letters that change length in small ones would shift what is cut.
    if text.to_lowercase().len() != text.len() {
        text = text.to_lowercase();
    }
    for odd in SPELLINGS {
        while let Some(at) = text.to_lowercase().find(odd) {
            let board = if odd.ends_with(" board") {
                " board"
            } else {
                ""
            };
            text.replace_range(at..at + odd.len(), &format!("kanban{board}"));
        }
    }
    loop {
        let cut = text.trim_end_matches(|c: char| c.is_whitespace() || ".!?,;".contains(c));
        let small = cut.to_lowercase();
        let ends = [" please", " thanks", " for me", " now", " here"];
        let ends = ends.iter().chain(crate::canvas::ask::ENDS);
        let end = ends
            .filter(|end| small.ends_with(**end))
            .map(|end| end.len());
        let len = cut.len() - end.max().unwrap_or(0);
        if len == text.len() {
            break;
        }
        text.truncate(len);
    }
    let small = text.to_lowercase();
    let at = small.find("kanban")?;
    // "Hey Pixel, make me …"
    if let Some(comma) = small[..at].find(',') {
        if small[..comma].split_whitespace().count() <= 3 {
            text.replace_range(..=comma, "");
        }
    }
    Some(text.trim().to_string())
}

/// Whether the words before "kanban" ask for one, and what they call it:
/// "make me a personal kanban board".
fn kanban_named(before: &str) -> Option<String> {
    let words: Vec<&str> = before.split_whitespace().collect();
    let small: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    let known = |w: &String| MAKING.contains(&w.as_str()) || AROUND_KANBAN.contains(&w.as_str());
    // "Add a card to my kanban board" is about one there is, and "do I
    // need a kanban board" is a question.
    let to_one = small.windows(2).any(|two| {
        matches!(two[0].as_str(), "to" | "of")
            && !MAKING.contains(&two[1].as_str())
            && two[1] != "those"
    }) || small.last().is_some_and(|w| w == "to" || w == "of");
    let made = small.iter().position(|w| MAKING.contains(&w.as_str()));
    let own = small.iter().rposition(known).map_or(0, |at| at + 1);
    let plain = small[..own].iter().all(known);
    let odd = small[own..].iter().any(|w| {
        !w.chars().all(|c| c.is_alphanumeric() || c == '-')
            || matches!(
                w.as_str(),
                "as" | "is"
                    | "how"
                    | "what"
                    | "why"
                    | "on"
                    | "in"
                    | "for"
                    | "from"
                    | "with"
                    | "about"
                    | "called"
                    | "named"
                    | "and"
                    | "or"
                    | "not"
                    | "no"
                    | "some"
                    | "this"
                    | "that"
                    | "it"
                    | "use"
                    | "using"
                    | "python"
                    | "trello"
                    | "jira"
                    | "github"
                    | "notion"
            )
    });
    let long = small.len() - own > if made.is_some() { 3 } else { 0 };
    (!to_one && plain && !odd && !long).then(|| words[own..].join(" "))
}

/// The wish in a request for a kanban board, wherever it is said: nothing
/// else of the bot's is called that. A question about kanban, or one for
/// some other program, is `None`.
pub fn kanban_asked(text: &str) -> Option<String> {
    let text = about_kanban(text)?;
    if kanban(&text).is_some() {
        return Some(text);
    }
    // One with cards from somewhere, which a brain has to find.
    let small = text.to_lowercase();
    let at = small.find("kanban")?;
    let elsewhere = bare(&small[at..]).iter().any(|w| {
        matches!(
            w.as_str(),
            "app"
                | "apps"
                | "website"
                | "site"
                | "page"
                | "component"
                | "software"
                | "program"
                | "script"
                | "code"
                | "method"
                | "system"
                | "template"
                | "react"
                | "vue"
                | "python"
                | "rust"
                | "javascript"
                | "html"
                | "css"
                | "excel"
                | "markdown"
                | "trello"
                | "notion"
                | "obsidian"
                | "jira"
        )
    });
    let first = bare(&small[..at]);
    let asks = first.iter().any(|w| MAKING.contains(&w.as_str()));
    (asks && !elsewhere && kanban_named(&small[..at]).is_some()).then_some(text)
}

/// What follows "columns", without the words that only lead to the names.
/// The number is how many there are to be, when only that is said.
fn columns(said: &str) -> (&str, Option<usize>) {
    let numbers = ["two", "three", "four", "five", "six"];
    let count = |w: &str| {
        let named = numbers.iter().position(|n| *n == w).map(|at| at + 2);
        named.or_else(|| w.parse().ok().filter(|n| (2..=6).contains(n)))
    };
    let mut rest = said.trim();
    let (mut number, mut column) = (None, false);
    while let Some(word) = rest.split_whitespace().next() {
        let small = word.trim_end_matches([':', ',']).to_lowercase();
        let lead = match small.as_str() {
            "columns" | "lanes" | "stages" | "lists" => {
                column = true;
                true
            }
            "the" | "these" | "my" => !column,
            "for" | "called" | "named" | "like" | "of" | "are" | "being" => column,
            _ if !column && number.is_none() => {
                number = count(&small);
                number.is_some()
            }
            _ => false,
        };
        if !lead {
            break;
        }
        rest = rest[word.len()..].trim_start();
    }
    // "3 blue ones" was no number of columns.
    if number.is_some() && !column {
        return (said.trim(), None);
    }
    (rest, number.filter(|_| rest.is_empty()))
}

/// "A kanban board", "kanban board for the house with To do, Paint, Done".
fn kanban(wish: &str) -> Option<Item> {
    let wish = about_kanban(wish)?;
    let at = wish.to_lowercase().find("kanban")?;
    let called = kanban_named(&wish[..at])?;
    let mut rest = wish[at + "kanban".len()..].trim_start();
    let first = |text: &str| {
        let word = text.split_whitespace().next().unwrap_or_default();
        (word.trim_end_matches(':').to_lowercase(), word.len())
    };
    for _ in 0..2 {
        let (word, len) = first(rest);
        if !matches!(
            word.as_str(),
            "board" | "boards" | "card" | "sheet" | "view" | "item" | "style"
        ) {
            break;
        }
        rest = rest[len.min(rest.len())..].trim_start();
    }
    let small = rest.to_lowercase();
    let starts = [
        "with ",
        "that has ",
        "which has ",
        "having ",
        "that have ",
        "where ",
        "columns ",
    ];
    let lanes_at = starts.iter().filter_map(|start| {
        if small.starts_with(start) {
            return Some((0, start.len()));
        }
        // "for things that have to go" names no columns.
        let inner = ["with ", "that has ", "which has ", "having "].contains(start);
        let at = small.find(&format!(" {start}")).filter(|_| inner)?;
        Some((at, start.len() + 1))
    });
    let (about, lanes) = match lanes_at.min() {
        Some((at, len)) => (&rest[..at], &rest[at + len..]),
        None => match rest.strip_prefix(':') {
            Some(lanes) => ("", lanes),
            None => (rest, ""),
        },
    };
    let lead = |word: &str| {
        matches!(
            word,
            "track" | "manage" | "plan" | "organize" | "follow" | "sort" | "handle"
        )
    };
    // What it is for has to be said as such: "kanban is a method" is not.
    let (word, len) = first(about);
    let after = about[len..].trim_start();
    let about = match word.as_str() {
        "" => "",
        "for" | "about" | "called" | "named" => after,
        "to" => {
            let (verb, len) = first(after);
            let after = if verb == "keep" {
                let of = after.to_lowercase().find("track of ")?;
                &after[of + "track of ".len()..]
            } else if lead(&verb) {
                &after[len..]
            } else {
                after
            };
            let after = after.trim();
            after.strip_prefix("my ").unwrap_or(after)
        }
        // Where other cards are to come from, a brain has to find.
        "of" => {
            let what = after.strip_prefix("my ").unwrap_or(after);
            let own = [
                "tasks", "task", "todos", "to-dos", "to dos", "work", "projects", "chores",
                "ideas", "goals", "things", "stuff", "day", "week",
            ];
            if !own.contains(&what.to_lowercase().as_str()) {
                return None;
            }
            what
        }
        _ => return None,
    };
    let about =
        about.trim_matches(|c: char| matches!(c, '"' | '.' | '\u{201c}' | '\u{201d}' | ' '));
    let about = if about.is_empty() { &called } else { about };
    if about.split_whitespace().count() > 6
        || format!(" {} ", about.to_lowercase()).contains(" from ")
        || lanes.to_lowercase().contains(" from ")
    {
        return None;
    }
    let (lanes, number) = columns(lanes);
    let lanes: Vec<String> = match number {
        Some(2) => vec!["To do".into(), "Done".into()],
        Some(3) => Vec::new(),
        Some(number) => ["Ideas", "To do", "Doing", "Review", "Done", "Later"]
            .iter()
            .skip(usize::from(number == 4))
            .take(number)
            .map(|lane| (*lane).to_string())
            .collect(),
        None => lanes
            .replace(" and ", ",")
            .split([',', '/', ';'])
            .map(|lane| lane.trim().strip_prefix("and ").unwrap_or(lane.trim()))
            .map(|lane| capital(lane.trim_matches(['"', '.', '\u{201c}', '\u{201d}'])))
            .filter(|lane| !lane.is_empty())
            .collect(),
    };
    if lanes.len() == 1 || lanes.len() > super::MAX_COLUMNS {
        return None;
    }
    let mut about = capital(about);
    if ["Me", "The", "My", "It"].contains(&about.as_str()) {
        about.clear();
    }
    let name = match about.is_empty() {
        true => "Kanban board".to_string(),
        false => cut(about.trim_start_matches("The "), 60),
    };
    let item = Item::new(
        &capital(&name),
        Source::Mine {
            list: own::named(&name),
        },
        vec![Piece {
            title: "card".to_string(),
            by: "lane".to_string(),
            detail: super::draw::NOTHING.to_string(),
            lanes,
            ..Piece::new(Kind::Kanban)
        }],
    );
    item.check().is_ok().then_some(item)
}

/// A log to tap, for what people often keep count of: "water tracker",
/// "log my workouts", "track expenses".
pub fn logged(wish: &str) -> Option<Item> {
    let words = bare(wish);
    let left: Vec<&str> = words
        .iter()
        .map(String::as_str)
        .filter(|w| !SMALL.contains(w))
        .collect();
    let says = |w: &&str| {
        matches!(
            *w,
            "log"
                | "logger"
                | "logging"
                | "track"
                | "tracker"
                | "tracking"
                | "count"
                | "counter"
                | "tally"
                | "diary"
        )
    };
    if !left.iter().any(says) {
        return None;
    }
    let about: Vec<&str> = left.into_iter().filter(|w| !says(w)).collect();
    let tap = |label: &str, what: &str, amount: &str| Tap {
        label: label.to_string(),
        what: what.to_string(),
        amount: amount.to_string(),
    };
    let piece = Piece::new(Kind::Log);
    let squares = || Piece {
        label: "By day".to_string(),
        when: "when".to_string(),
        value: "amount".to_string(),
        ..Piece::new(Kind::Calendar)
    };
    let days = |money: &str| Piece {
        label: "The last days".to_string(),
        title: "day".to_string(),
        value: "amount".to_string(),
        money: money.to_string(),
        ..Piece::new(Kind::Bars)
    };
    let (name, pieces) = match about.as_slice() {
        ["water" | "drinking"] | ["water", "intake" | "glasses"] => (
            "Water",
            vec![
                Piece {
                    taps: vec![
                        tap("A glass", "water", "1"),
                        tap("Two glasses", "water", "2"),
                    ],
                    unit: "glasses".to_string(),
                    goal: 8,
                    ..piece
                },
                days(""),
            ],
        ),
        ["coffee" | "coffees"] => (
            "Coffee",
            vec![
                Piece {
                    taps: vec![tap("A cup", "coffee", "1")],
                    unit: "cups".to_string(),
                    ..piece
                },
                days(""),
            ],
        ),
        ["workout" | "workouts" | "exercise" | "exercises" | "training"] => (
            "Workouts",
            vec![
                Piece {
                    taps: vec![
                        tap("Walk, 30 min", "Walk", "30"),
                        tap("Run, 30 min", "Run", "30"),
                        tap("Strength, 45 min", "Strength", "45"),
                        tap("Bike, 60 min", "Bike", "60"),
                    ],
                    unit: "minutes".to_string(),
                    ..piece
                },
                squares(),
            ],
        ),
        ["expense" | "expenses" | "spending" | "money" | "costs"] => (
            "Expenses",
            vec![
                Piece {
                    money: "USD".to_string(),
                    ..piece
                },
                Piece {
                    label: "What it went on".to_string(),
                    title: "what".to_string(),
                    value: "amount".to_string(),
                    money: "USD".to_string(),
                    ..Piece::new(Kind::Bars)
                },
            ],
        ),
        [what @ ("pushups" | "steps" | "reading" | "pages" | "pills" | "medicine" | "habit"
        | "habits" | "cigarettes" | "tea" | "sleep" | "meditation" | "practice")] => {
            let label = match *what {
                "reading" | "sleep" | "meditation" | "practice" | "habit" | "habits" => "Done",
                "pushups" => "Ten",
                "steps" => "A thousand",
                "pages" => "Ten pages",
                _ => "One",
            };
            let amount = match *what {
                "pushups" | "pages" => "10",
                "steps" => "1000",
                _ => "1",
            };
            let piece = Piece {
                taps: vec![tap(label, what, amount)],
                ..piece
            };
            (*what, vec![piece, squares()])
        }
        _ => return None,
    };
    let name = capital(name);
    Some(Item::new(
        &name,
        Source::Mine {
            list: own::named(&name),
        },
        pieces,
    ))
}

/// "Status lights for example.com, nas:22 and ~/Backups".
fn lights(wish: &str) -> Option<Item> {
    let words = bare(wish);
    let says = |all: &[&str]| words.iter().any(|w| all.contains(&w.as_str()));
    if !(says(&["status", "check", "checks", "watch"])
        && says(&["light", "lights", "card", "status", "up"]))
    {
        return None;
    }
    let checks: Vec<Check> = wish
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | '.' | ';' | '“' | '”')))
        .filter_map(|word| {
            let site = !word.contains([':', '/', '\\'])
                && word.split('.').count() >= 2
                && word.split('.').all(|part| !part.is_empty())
                && word
                    .rsplit('.')
                    .next()?
                    .chars()
                    .all(|c| c.is_ascii_alphabetic());
            let what = match site {
                true => format!("https://{}", word.to_lowercase()),
                false => word.to_string(),
            };
            let check = Check {
                name: String::new(),
                hours: 0,
                what,
            };
            let looks = check.looks()?;
            // A backup is only good when it is new.
            let backup = looks == super::Looks::File && word.to_lowercase().contains("backup");
            Some(Check {
                hours: if backup { 26 } else { 0 },
                ..check
            })
        })
        .collect();
    let item = Item::new(
        "Status",
        Source::Checks { checks },
        vec![Piece {
            title: "name".to_string(),
            value: "state".to_string(),
            detail: "detail".to_string(),
            ..Piece::new(Kind::Status)
        }],
    );
    item.check().is_ok().then_some(item)
}

/// "A button that turns off the desk lamp", for a device the user picked.
pub fn home_button(wish: &str, home: &Home) -> Option<Item> {
    let words = bare(wish);
    let at = words.iter().position(|w| w == "button")?;
    let small = |w: &String| SMALL.contains(&w.as_str()) || w == "button";
    if !words[..at].iter().all(small) {
        return None;
    }
    let rest = &words[at + 1..];
    let has = |all: &[&str]| rest.iter().any(|w| all.contains(&w.as_str()));
    let act = if has(&["turn", "turns", "switch", "switches"]) {
        match (has(&["on"]), has(&["off"])) {
            (true, false) => "on",
            (false, true) => "off",
            _ => return None,
        }
    } else {
        ["open", "close", "lock", "unlock", "start", "stop"]
            .into_iter()
            .find(|act| has(&[act, &format!("{act}s"), &format!("{act}es")]))?
    };
    let said = rest.join(" ");
    let named = home.devices.iter().filter(|device| {
        let name = bare(&device.name).join(" ");
        !name.is_empty() && format!(" {said} ").contains(&format!(" {name} "))
    });
    // "Desk lamp" rather than "lamp".
    let device = named.max_by_key(|device| device.name.len())?;
    let label = match act {
        "on" | "off" => format!("{} {act}", device.name),
        act => format!("{} {}", capital(act), device.name),
    };
    let item = Item::new(
        &cut(&label, 60),
        Source::Nothing {},
        vec![Piece {
            label: cut(&label, 60),
            run: Some(Action::Home {
                device: device.id.clone(),
                act: act.to_string(),
                value: None,
            }),
            ..Piece::new(Kind::Button)
        }],
    );
    item.check().is_ok().then_some(item)
}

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
