//! Alert rules: "tell me when bitcoin drops below 80,000", and which
//! number of an item such a rule means.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::data::{self, Record};
use super::{draw, own, Coin, Item, Source};

/// A limit one number is watched for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    /// The name of the record the number is in; empty for the first one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub field: String,
    #[serde(default)]
    pub below: bool,
    /// The limit, as a plain number.
    pub limit: String,
    /// What the number is in, such as USD.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
}

/// What the user asked to be told about, before it is known which number
/// that is.
#[derive(Debug, Clone, PartialEq)]
pub struct Wish {
    /// "bitcoin", "groceries".
    pub about: String,
    pub below: bool,
    pub limit: f64,
    /// A currency named with the limit.
    pub currency: Option<&'static str>,
}

/// A rule and where its number is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aim {
    pub source: Source,
    pub list: String,
    pub rule: Rule,
}

const ASKS: [&str; 8] = [
    "tell me",
    "alert me",
    "let me know",
    "warn me",
    "notify me",
    "ping me",
    "alert",
    "say so",
];
const WHENS: [&str; 6] = ["as soon as ", "when ", "if ", "once ", "whenever ", "that "];
const BELOW: [&str; 8] = [
    " below ",
    " under ",
    " less than ",
    " lower than ",
    " down to ",
    " drops to ",
    " falls to ",
    " fewer than ",
];
const ABOVE: [&str; 11] = [
    " above ",
    " over ",
    " more than ",
    " higher than ",
    " greater than ",
    " past ",
    " reaches ",
    " hits ",
    " rises to ",
    " climbs to ",
    " gets to ",
];
/// Words between what it is about and the limit that say nothing more.
const MOVES: [&str; 28] = [
    "is", "are", "gets", "get", "goes", "go", "drops", "drop", "falls", "fall", "dips", "sinks",
    "rises", "rise", "climbs", "climb", "jumps", "moves", "crosses", "runs", "it", "ever", "again",
    "price", "prices", "costs", "cost", "breaks",
];

/// Reads "tell me when bitcoin drops below 80,000".
pub fn wish(text: &str) -> Option<Wish> {
    let lower = format!(" {} ", text.trim().trim_end_matches(['.', '!', '?']))
        .to_lowercase()
        .replace('\u{2019}', "'");
    let after = |text: &str, words: &[&str]| {
        let found = words
            .iter()
            .filter_map(|w| Some((text.find(&format!(" {w}"))?, w.len() + 1)));
        found
            .min_by_key(|(at, len)| (*at, std::cmp::Reverse(*len)))
            .map(|(at, len)| text[at + len..].to_string())
    };
    let rest = after(&after(&lower, &ASKS)?, &WHENS)?;
    let rest = format!(" {rest}");
    let found = |words: &[&str]| {
        let found = words.iter().filter_map(|w| Some((rest.find(w)?, w.len())));
        found.min()
    };
    let (below, (at, len)) = match (found(&BELOW), found(&ABOVE)) {
        (Some(low), Some(high)) if high < low => (false, high),
        (Some(low), _) => (true, low),
        (None, Some(high)) => (false, high),
        (None, None) => return None,
    };
    let mut words = rest[at + len..].split_whitespace();
    let first = words.next()?;
    let (limit, sign) = limit(first)?;
    let named = words.next().and_then(data::currency);
    let mut about: Vec<&str> = rest[..at].split_whitespace().collect();
    while about.last().is_some_and(|w| MOVES.contains(w)) {
        about.pop();
    }
    if about.starts_with(&["the", "price", "of"]) {
        about.drain(..3);
    } else if about.first().is_some_and(|w| matches!(*w, "the" | "my")) {
        about.remove(0);
    }
    let about = about.join(" ");
    let about = about.trim_end_matches("'s").to_string();
    if about.chars().count() > 60 {
        return None;
    }
    Some(Wish {
        about,
        below,
        limit,
        currency: named.or(sign),
    })
}

/// "80,000", "$80k" or "90%".
fn limit(word: &str) -> Option<(f64, Option<&'static str>)> {
    let sign = match word.chars().next()? {
        '$' => Some("USD"),
        '€' => Some("EUR"),
        '£' => Some("GBP"),
        '¥' => Some("JPY"),
        _ => None,
    };
    let word = word.trim_end_matches([',', ';']);
    let (bare, times) = match word.strip_suffix('k') {
        Some(bare) => (bare, 1e3),
        None => match word.strip_suffix('m') {
            Some(bare) => (bare, 1e6),
            None => (word, 1.0),
        },
    };
    let limit = data::number_in(bare)? * times;
    limit.is_finite().then_some((limit, sign))
}

impl Wish {
    fn rule(&self, name: String, field: &str, unit: &str) -> Rule {
        Rule {
            name,
            field: field.to_string(),
            below: self.below,
            limit: self.limit.to_string(),
            unit: unit.to_string(),
        }
    }

    /// The rule for a coin's price.
    pub fn coin(&self) -> Option<Aim> {
        let code = data::coin(&self.about)?;
        Some(self.price(code, self.currency.unwrap_or("USD")))
    }

    fn price(&self, code: &str, currency: &str) -> Aim {
        // How much of it the user has is nobody's business here.
        let coin = Coin {
            code: code.to_string(),
            amount: String::new(),
        };
        let name = data::coin_name(code).unwrap_or(code).to_string();
        Aim {
            source: Source::Prices {
                coins: vec![coin],
                currency: currency.to_string(),
            },
            list: String::new(),
            rule: self.rule(name, "price", currency),
        }
    }

    /// The rule for a number this item shows.
    pub fn on(&self, item: &Item, answer: &Value) -> Result<Aim, String> {
        let records = data::records(answer, &item.list);
        let fields = data::fields(&records);
        let shown: Vec<String> = draw::fitted(item, &records)
            .0
            .iter()
            .filter(|piece| !piece.second && !piece.value.is_empty())
            .map(|piece| piece.value.clone())
            .collect();
        let numeric = |record: &Record, field: &str| amount(record, field).is_some();
        let best = |record: &Record| {
            let mut all = shown.iter().chain(&fields);
            all.find(|field| numeric(record, field)).cloned()
        };
        let about = self.about.as_str();
        let named = records.iter().find_map(|record| {
            let name = names(record).find(|name| same(name, about))?;
            Some((record, name.to_string()))
        });
        let single = match records.as_slice() {
            [only] => Some(only),
            _ => None,
        };
        let by_field = single.and_then(|record| {
            let field = data::field(&fields, about)?;
            numeric(record, &field).then_some((record, field))
        });
        let it = matches!(about, "" | "it" | "this" | "that" | "price") || same(&item.name, about);
        let (record, name, field) = if let Some((record, name)) = named {
            let field = best(record).ok_or("There is no number to watch there.")?;
            (record, name, field)
        } else if let Some((record, field)) = by_field {
            (record, String::new(), field)
        } else if let Some(record) = single.filter(|_| it) {
            let field = best(record).ok_or("There is no number to watch there.")?;
            (record, String::new(), field)
        } else {
            let some: Vec<&str> = records.iter().filter_map(|r| names(r).next()).collect();
            return Err(match some.as_slice() {
                [] => "I can't tell which number you mean.".to_string(),
                some => format!(
                    "I can't tell which number you mean. Name one of these: {}.",
                    some[..some.len().min(5)].join(", ")
                ),
            });
        };
        if let (Source::Prices { currency, .. }, "price", Some(code)) = (
            &item.source,
            field.as_str(),
            record.get("code").and_then(Value::as_str),
        ) {
            return Ok(self.price(code, currency));
        }
        let unit = record.get("currency").and_then(Value::as_str);
        Ok(Aim {
            source: item.source.clone(),
            list: item.list.clone(),
            rule: self.rule(name, &field, unit.unwrap_or_default()),
        })
    }
}

fn names(record: &Record) -> impl Iterator<Item = &str> {
    record.values().filter_map(Value::as_str)
}

/// The names in an item's data a rule could be about.
pub fn known(answer: &Value, list: &str) -> Vec<String> {
    let records = data::records(answer, list);
    let all = records.iter().take(100).flat_map(names);
    all.filter(|name| name.chars().count() <= 60)
        .map(str::to_string)
        .collect()
}

/// Whether two names are the same, whatever their capitals.
pub fn same(a: &str, b: &str) -> bool {
    !a.trim().is_empty() && a.trim().to_lowercase() == b.trim().to_lowercase()
}

fn amount(record: &Record, field: &str) -> Option<f64> {
    data::number(data::at(record, field)?).filter(|n| n.is_finite())
}

impl Rule {
    pub fn limit(&self) -> f64 {
        self.limit.parse().unwrap_or_default()
    }

    /// The number it watches, in what its source answered.
    pub fn number(&self, answer: &Value, list: &str) -> Option<f64> {
        let records = data::records(answer, list);
        let record = match self.name.as_str() {
            "" => records.first(),
            name => records
                .iter()
                .find(|record| names(record).any(|found| same(found, name))),
        }?;
        amount(record, &self.field)
    }

    pub fn passed(&self, number: f64) -> bool {
        if self.below {
            number < self.limit()
        } else {
            number > self.limit()
        }
    }

    /// Whether the number is clearly back on the other side, so that one
    /// going up and down around the limit is not told over and over.
    pub fn back(&self, number: f64) -> bool {
        let margin = self.limit().abs() * 0.005;
        if self.below {
            number >= self.limit() + margin
        } else {
            number <= self.limit() - margin
        }
    }

    fn what(&self) -> &str {
        if self.name.is_empty() {
            &self.field
        } else {
            &self.name
        }
    }

    /// "Bitcoin below 80,000 USD".
    pub fn label(&self) -> String {
        let side = if self.below { "below" } else { "above" };
        let limit = draw::said(self.limit(), &self.unit);
        format!("{} {side} {limit}", self.what())
    }

    /// "Bitcoin is at 79,812 USD, below 80,000 USD."
    pub fn sentence(&self, number: f64) -> String {
        let side = if self.below { "below" } else { "above" };
        format!(
            "{} is at {}, {side} {}.",
            self.what(),
            draw::said(number, &self.unit),
            draw::said(self.limit(), &self.unit)
        )
    }
}

impl Aim {
    /// Whether an item that reads `source` shows this number too.
    pub fn shown_by(source: &Source, list: &str, item: &Item) -> bool {
        match (source, &item.source) {
            (Source::Prices { currency: a, .. }, Source::Prices { currency: b, .. }) => a == b,
            (a, b) => a == b && list == item.list,
        }
    }

    /// Whether the user's own list `name` is what it reads.
    pub fn reads_own(source: &Source, name: &str) -> bool {
        matches!(source, Source::Mine { list } if own::valid(list) && list == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn limits_are_read_from_words() {
        let read = |text: &str| wish(text).map(|w| (w.about, w.below, w.limit, w.currency));
        let some =
            |about: &str, below, limit, money| Some((about.to_string(), below, limit, money));
        for (text, want) in [
            (
                "tell me when bitcoin drops below 80,000",
                some("bitcoin", true, 80_000.0, None),
            ),
            (
                "Hey Bolt, let me know if the price of ETH goes above $3.5k.",
                some("eth", false, 3500.0, Some("USD")),
            ),
            (
                "alert me once my groceries are over 600 euros",
                some("groceries", false, 600.0, Some("EUR")),
            ),
            ("warn me when it falls to 12", some("", true, 12.0, None)),
            (
                "ping me as soon as bitcoin's price hits 100k",
                some("bitcoin", false, 100_000.0, None),
            ),
            ("tell me when Dana writes", None),
            ("tell me when the meeting is over", None),
            ("tell me when we are over the hill", None),
            ("is bitcoin below 80,000?", None),
        ] {
            assert_eq!(read(text), want, "{text}");
        }
    }

    #[test]
    fn a_coin_needs_no_item_and_says_nothing_about_holdings() {
        let aim = wish("tell me when bitcoin drops below 80,000").unwrap();
        let aim = aim.coin().unwrap();
        assert_eq!(aim.rule.label(), "Bitcoin below $80,000");
        let answer = json!([{"code": "BTC", "name": "Bitcoin", "price": 79812.0}]);
        let number = aim.rule.number(&answer, "").unwrap();
        assert!(aim.rule.passed(number));
        assert!(!aim.rule.back(80_100.0) && aim.rule.back(80_400.0));
        assert_eq!(
            aim.rule.sentence(number),
            "Bitcoin is at $79,812, below $80,000."
        );
        assert!(wish("tell me when tulips drop below 3")
            .unwrap()
            .coin()
            .is_none());

        let held = crate::canvas::item::holdings(
            vec![Coin {
                code: "ETH".to_string(),
                amount: "7".to_string(),
            }],
            "EUR",
        );
        let answer = json!([{"code": "ETH", "name": "Ethereum", "price": 3000.0, "amount": 7}]);
        let mut wish = wish("tell me when ethereum goes above 4000").unwrap();
        wish.about = "ethereum".to_string();
        let aim = wish.on(&held, &answer).unwrap();
        let text = serde_json::to_string(&aim.source).unwrap();
        assert!(!text.contains('7'), "{text}");
    }

    #[test]
    fn a_number_of_an_item_is_found_by_its_name() {
        let item: Item = serde_json::from_value(json!({
            "item": 1,
            "name": "Budget",
            "source": {"from": "sample", "rows": [
                {"category": "Groceries", "spent": 412, "limit": 600},
                {"category": "Fun", "spent": 121, "limit": 180},
            ]},
            "pieces": [{"kind": "budget", "title": "category", "value": "spent"}],
        }))
        .unwrap();
        let Source::Sample { rows } = &item.source else {
            panic!()
        };
        let answer = json!(rows);
        let ask = |text: &str| wish(text).unwrap().on(&item, &answer);
        let aim = ask("tell me when groceries goes over 500").unwrap();
        assert_eq!(
            (aim.rule.name.as_str(), aim.rule.field.as_str()),
            ("Groceries", "spent")
        );
        assert_eq!(aim.rule.number(&answer, ""), Some(412.0));
        let why = ask("tell me when rent goes over 500").unwrap_err();
        assert!(why.contains("Groceries, Fun"), "{why}");
    }
}
