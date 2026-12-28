//! Items the user designs: a small recipe that says where its data comes
//! from ([`Source`]), which ready-made pieces show it ([`Piece`]), and how
//! often it is read again. The brain may write a recipe from the user's
//! words ([`maker`]), but no brain is needed to draw or refresh one, and a
//! recipe holds no code, markup or styles, so one from somebody else can do
//! no more than read what the user agrees to ([`Allowed`]).
//!
//! * [`data`] finds the records in whatever a source answers.
//! * [`draw`] turns records and pieces into what the page draws, and picks
//!   pieces by itself when the recipe names none.
//! * [`shape`] changes a recipe by words such as "bigger covers".

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::cut;

pub mod data;
pub mod draw;
pub mod maker;
pub mod shape;

/// The version of the format, in every recipe.
pub const VERSION: u8 = 1;
/// The longest recipe, in bytes.
pub const MAX_BYTES: usize = 65_536;
pub const MAX_PIECES: usize = 8;
const MAX_NAME: usize = 60;
const MAX_FIELD: usize = 120;
const MAX_COLUMNS: usize = 8;
const MAX_COMMAND: usize = 2000;
/// The most currencies or coins in one item.
const MAX_CODES: usize = 12;
/// The most records shown.
pub const MAX_SHOWN: usize = 60;
/// The folder of kept items in AlwaysBot's folder.
pub const FOLDER: &str = "items";
/// What the user agreed to have read.
const ALLOWED: &str = "item-sources.json";

/// A recipe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    /// The format's version.
    pub item: u8,
    pub name: String,
    pub source: Source,
    /// Which list in the answer, such as `items`; the longest when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub list: String,
    /// The field to sort by, with a `-` in front for the highest first.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sort: String,
    /// The order the ones that are shown stand in, when it is another: the
    /// five newest, by what they are worth.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub order: String,
    /// How many records; all when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub show: usize,
    /// Minutes until it is read again; the source's own pace when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub minutes: usize,
    /// Chosen by what the data looks like when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pieces: Vec<Piece>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// Where an item's data comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "from", rename_all = "lowercase", deny_unknown_fields)]
pub enum Source {
    /// A command of one of the bot's skills that only looks things up.
    Skill { skill: String, command: String },
    /// A turned-on MCP tool that only reads.
    Tool {
        tool: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        arguments: String,
    },
    /// A CSV or JSON file on this computer.
    File { path: String },
    /// JSON or CSV at a public https address.
    Web { url: String },
    /// Prices of cryptocurrencies, from Kraken.
    Prices {
        coins: Vec<Coin>,
        #[serde(default = "usd")]
        currency: String,
    },
    /// Reference exchange rates, from Frankfurter.
    Rates {
        #[serde(default = "usd")]
        base: String,
        quotes: Vec<String>,
    },
    /// Made-up records, for showing what an item can look like.
    Sample { rows: Vec<Value> },
}

fn usd() -> String {
    "USD".to_string()
}

/// A cryptocurrency, and how much of it the user holds, if they say so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coin {
    pub code: String,
    /// A number as text, so that it stays as the user wrote it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub amount: String,
}

impl Source {
    /// How often it is read when the item does not say, in minutes.
    pub fn minutes(&self) -> usize {
        match self {
            Source::Prices { .. } | Source::File { .. } => 5,
            Source::Tool { .. } => 15,
            Source::Skill { .. } | Source::Web { .. } => 30,
            Source::Rates { .. } => 180,
            Source::Sample { .. } => 1440,
        }
    }

    /// Whom it is read from, for the sheet's last line.
    pub fn who(&self) -> String {
        match self {
            Source::Skill { skill, .. } => format!("the skill {skill}"),
            Source::Tool { tool, .. } => tool.clone(),
            Source::File { path } => cut(path.rsplit(['/', '\\']).next().unwrap_or(path), MAX_NAME),
            Source::Web { url } => host(url).unwrap_or_else(|| "the web".to_string()),
            Source::Prices { .. } => "Kraken".to_string(),
            Source::Rates { .. } => "Frankfurter".to_string(),
            Source::Sample { .. } => "made-up sample data".to_string(),
        }
    }

    /// What the user is asked before it is read for the first time, and
    /// exactly what would be read.
    pub fn question(&self) -> (String, String) {
        match self {
            Source::Skill { skill, command } => {
                (format!("Let items use the skill {skill}?"), command.clone())
            }
            Source::Tool { tool, arguments } => {
                (format!("Let items read from {tool}?"), arguments.clone())
            }
            Source::File { path } => ("Let items read this file?".to_string(), path.clone()),
            Source::Web { url } => (format!("Let items read from {}?", self.who()), url.clone()),
            Source::Prices { .. } => (
                "Let items get prices from Kraken?".to_string(),
                "api.kraken.com hears which coins you look at, never how much you hold."
                    .to_string(),
            ),
            Source::Rates { .. } => (
                "Let items get exchange rates from Frankfurter?".to_string(),
                "api.frankfurter.dev hears which currencies you look at.".to_string(),
            ),
            Source::Sample { .. } => (String::new(), String::new()),
        }
    }

    /// What a yes covers: a skill or a tool, one file, one address. `None`
    /// when there is nothing to agree to.
    fn covered(&self) -> Option<String> {
        Some(match self {
            Source::Skill { skill, .. } => format!("skill {skill}"),
            Source::Tool { tool, .. } => format!("tool {tool}"),
            Source::File { path } => format!("file {path}"),
            // The whole address: one that is changed could carry words along.
            Source::Web { url } => format!("web {url}"),
            Source::Prices { .. } => "prices".to_string(),
            Source::Rates { .. } => "rates".to_string(),
            Source::Sample { .. } => return None,
        })
    }

    /// Whether the user may hand what it shows to a brain with "Ask about
    /// this". What is theirs stays on this computer, as for live sheets.
    pub fn may_be_asked_about(&self) -> bool {
        match self {
            Source::Web { .. } | Source::Rates { .. } | Source::Sample { .. } => true,
            Source::Prices { coins, .. } => coins.iter().all(|coin| coin.amount.is_empty()),
            _ => false,
        }
    }

    fn check(&self) -> Result<(), String> {
        let plain = |text: &str, most: usize| {
            !text.trim().is_empty()
                && text.chars().count() <= most
                && !text.chars().any(char::is_control)
        };
        let code = |text: &str, least: usize, most: usize| {
            (least..=most).contains(&text.len())
                && text
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        };
        let few = |n: usize| (1..=MAX_CODES).contains(&n);
        match self {
            Source::Skill { skill, command } => {
                if !plain(skill, 64) {
                    return Err("The skill has no name.".to_string());
                }
                crate::skills::words(command)
                    .map_err(|why| format!("The skill's command: {why}."))?;
                if !plain(command, MAX_COMMAND) {
                    return Err("The skill's command is empty.".to_string());
                }
            }
            Source::Tool { tool, arguments } => {
                if !plain(tool, 200) {
                    return Err("The tool has no name.".to_string());
                }
                crate::brief::fixed_arguments(arguments)
                    .map_err(|e| format!("The arguments: {e}"))?;
            }
            Source::File { path } => {
                let whole = path.starts_with("~/") || Path::new(path).is_absolute();
                if !plain(path, 4096) || !whole {
                    return Err("Name the file by its whole path, or from ~/.".to_string());
                }
            }
            Source::Web { url } => {
                let ok = url::Url::parse(url).is_ok_and(|url| {
                    url.scheme() == "https" && url.username().is_empty() && url.password().is_none()
                });
                if !ok || !plain(url, 2048) {
                    return Err("Only https addresses are read.".to_string());
                }
            }
            Source::Prices { coins, currency } => {
                if !few(coins.len()) || !coins.iter().all(|coin| code(&coin.code, 1, 10)) {
                    return Err(format!("Name 1 to {MAX_CODES} coins, such as BTC."));
                }
                if !coins.iter().all(|coin| {
                    coin.amount.is_empty()
                        || data::number_in(&coin.amount).is_some_and(|n| (0.0..1e12).contains(&n))
                }) {
                    return Err("An amount of a coin is not a number.".to_string());
                }
                if !code(currency, 3, 4) {
                    return Err("Name the currency by its code, such as USD.".to_string());
                }
            }
            Source::Rates { base, quotes } => {
                if !code(base, 3, 3) || !few(quotes.len()) || !quotes.iter().all(|q| code(q, 3, 3))
                {
                    return Err("Name currencies by their codes, such as EUR.".to_string());
                }
            }
            Source::Sample { rows } => {
                if rows.is_empty() || rows.len() > MAX_SHOWN {
                    return Err(format!("A sample has 1 to {MAX_SHOWN} records."));
                }
            }
        }
        Ok(())
    }
}

fn host(url: &str) -> Option<String> {
    url::Url::parse(url).ok()?.host_str().map(str::to_string)
}

/// The kinds of ready-made pieces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A wall of pictures.
    Pictures,
    /// Lines with a picture, a value, how it changed and a small line.
    Cards,
    Table,
    /// One big number.
    Number,
    /// How far along something is.
    Dial,
    Bars,
    Pie,
    /// A line over time, with ranges to pick.
    Line,
    /// What happened when.
    Timeline,
    /// Spent against a limit, by category.
    Budget,
    /// A currency converter.
    Converter,
    /// Days as squares, darker with more.
    Calendar,
    /// Days left until a date.
    Countdown,
    /// The first record's fields, a line each.
    Facts,
    /// A text of the first record.
    Quote,
}

impl Kind {
    pub const ALL: [Kind; 15] = [
        Kind::Pictures,
        Kind::Cards,
        Kind::Table,
        Kind::Number,
        Kind::Dial,
        Kind::Bars,
        Kind::Pie,
        Kind::Line,
        Kind::Timeline,
        Kind::Budget,
        Kind::Converter,
        Kind::Calendar,
        Kind::Countdown,
        Kind::Facts,
        Kind::Quote,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Pictures => "pictures",
            Kind::Cards => "cards",
            Kind::Table => "table",
            Kind::Number => "number",
            Kind::Dial => "dial",
            Kind::Bars => "bars",
            Kind::Pie => "pie",
            Kind::Line => "line",
            Kind::Timeline => "timeline",
            Kind::Budget => "budget",
            Kind::Converter => "converter",
            Kind::Calendar => "calendar",
            Kind::Countdown => "countdown",
            Kind::Facts => "facts",
            Kind::Quote => "quote",
        }
    }

    /// Whether it shows the records one by one, so that an item has one of
    /// these at most and "as a table" swaps it.
    pub fn lists(self) -> bool {
        !matches!(
            self,
            Kind::Number | Kind::Dial | Kind::Countdown | Kind::Quote | Kind::Facts
        )
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Size {
    Small,
    #[default]
    Medium,
    Large,
}

/// How a big number is made of all the records.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    #[default]
    First,
    Sum,
    Average,
    Count,
    Highest,
    Lowest,
}

/// One ready-made piece, and the names of the fields it shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Piece {
    pub kind: Kind,
    /// Its heading.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub picture: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// One field, or several with commas between.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value: String,
    /// What the value is measured against, for a dial or a budget.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub limit: String,
    /// Percent up or down.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub change: String,
    /// A list of numbers, or of times with numbers, inside each record.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub trend: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub when: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<String>,
    #[serde(default, skip_serializing_if = "is_usual")]
    pub how: How,
    #[serde(default, skip_serializing_if = "is_usual")]
    pub size: Size,
    /// The currency's code, when the value is money.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub money: String,
}

fn is_usual<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

impl Piece {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            label: String::new(),
            picture: String::new(),
            title: String::new(),
            detail: String::new(),
            value: String::new(),
            limit: String::new(),
            change: String::new(),
            trend: String::new(),
            when: String::new(),
            columns: Vec::new(),
            how: How::default(),
            size: Size::default(),
            money: String::new(),
        }
    }

    /// The names of the fields it shows.
    pub fn fields(&self) -> Vec<&str> {
        [
            &self.picture,
            &self.title,
            &self.value,
            &self.limit,
            &self.change,
            &self.trend,
            &self.when,
        ]
        .into_iter()
        .map(String::as_str)
        .chain(self.detail.split(','))
        .chain(self.columns.iter().map(String::as_str))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect()
    }
}

impl Item {
    pub fn new(name: &str, source: Source, pieces: Vec<Piece>) -> Self {
        Self {
            item: VERSION,
            name: name.to_string(),
            source,
            list: String::new(),
            sort: String::new(),
            order: String::new(),
            show: 0,
            minutes: 0,
            pieces,
        }
    }

    /// Reads a recipe from a file, strictly.
    pub fn read(text: &str) -> Result<Self, String> {
        if text.len() > MAX_BYTES {
            return Err("That file is too long for an item.".to_string());
        }
        let value: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|_| "That file is not an item.".to_string())?;
        match value["item"].as_u64() {
            None => return Err("That file is not an item.".to_string()),
            Some(n) if n > u64::from(VERSION) => {
                return Err("That item is for a newer AlwaysBot.".to_string())
            }
            Some(_) => {}
        }
        let item: Item =
            serde_json::from_value(value).map_err(|e| format!("That item cannot be used: {e}."))?;
        item.check()?;
        Ok(item)
    }

    pub fn check(&self) -> Result<(), String> {
        if self.item != VERSION {
            return Err("That item is for another AlwaysBot.".to_string());
        }
        let plain = |text: &str, most: usize| {
            text.chars().count() <= most && !text.contains(char::is_control)
        };
        if self.name.trim().is_empty() || !plain(&self.name, MAX_NAME) {
            return Err(format!("An item's name has 1 to {MAX_NAME} characters."));
        }
        if self.pieces.len() > MAX_PIECES {
            return Err(format!("An item has at most {MAX_PIECES} pieces."));
        }
        if self.show > MAX_SHOWN || self.minutes > 7 * 24 * 60 {
            return Err("A number in the item is too high.".to_string());
        }
        let names = [&self.list, &self.sort, &self.order];
        let all_plain = names.into_iter().all(|name| plain(name, MAX_FIELD))
            && self.pieces.iter().all(|piece| {
                piece.columns.len() <= MAX_COLUMNS
                    && plain(&piece.label, MAX_FIELD)
                    && plain(&piece.money, 8)
                    && plain(&piece.detail, MAX_FIELD * 3)
                    && piece.fields().iter().all(|name| plain(name, MAX_FIELD))
            });
        if !all_plain {
            return Err("A name in the item is too long.".to_string());
        }
        self.source.check()
    }

    /// The field the shown records are in order of.
    pub fn sorted_by(&self) -> &str {
        match self.order.as_str() {
            "" => &self.sort,
            order => order,
        }
    }

    /// Puts the records in another order. Which ones are shown stays, when
    /// it is not all of them.
    pub fn sort_by(&mut self, by: &str) {
        if self.show == 0 {
            self.sort = by.to_string();
            self.order.clear();
        } else {
            self.order = if by == self.sort { "" } else { by }.to_string();
        }
    }

    /// Shows only `n` records, or all when 0.
    pub fn show_only(&mut self, n: usize) {
        if self.show == 0 || n == 0 {
            self.sort = self.sorted_by().to_string();
            self.order.clear();
        }
        self.show = n;
    }

    /// Seconds until it is read again.
    pub fn every(&self) -> i64 {
        let minutes = match self.minutes {
            0 => self.source.minutes(),
            n => n,
        };
        minutes as i64 * 60
    }

    /// The recipe as text, to hand to somebody: how much the user holds is
    /// left out, and so is the name of their home folder.
    pub fn to_share(&self, home: Option<&Path>) -> String {
        let mut item = self.clone();
        match &mut item.source {
            Source::Prices { coins, .. } => {
                coins.iter_mut().for_each(|coin| coin.amount.clear());
            }
            Source::File { path } => {
                let inside = home.and_then(|home| Path::new(path).strip_prefix(home).ok());
                if let Some(inside) = inside.and_then(Path::to_str) {
                    *path = format!("~/{}", inside.replace('\\', "/"));
                }
            }
            _ => {}
        }
        item.to_text()
    }

    pub fn to_text(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default() + "\n"
    }

    /// A file's name for it.
    pub fn slug(&self) -> String {
        let mut slug = String::new();
        for c in self.name.to_lowercase().chars() {
            if c.is_alphanumeric() {
                slug.push(c);
            } else if !slug.ends_with('-') && !slug.is_empty() {
                slug.push('-');
            }
        }
        let slug: String = slug.chars().take(40).collect();
        match slug.trim_end_matches('-') {
            "" => "item".to_string(),
            slug => slug.to_string(),
        }
    }
}

// --- What the user keeps, and what they agreed to --------------------------------

/// The items the user kept, by name.
pub fn kept(home: &Path) -> Vec<Item> {
    let mut items: Vec<Item> = files(home)
        .iter()
        .filter_map(|path| Item::read(&std::fs::read_to_string(path).ok()?).ok())
        .collect();
    items.sort_by_key(|item| item.name.to_lowercase());
    items
}

fn files(home: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(home.join(FOLDER))
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .collect()
}

/// Keeps `item`, in place of `old` or of one with the same name.
pub fn keep(home: &Path, item: &Item, old: Option<&Item>) -> Result<(), String> {
    item.check()?;
    let failed = |e: std::io::Error| format!("The item could not be saved: {e}");
    let folder = home.join(FOLDER);
    crate::private::create_folder(&folder).map_err(failed)?;
    let path = folder.join(item.slug()).with_extension("json");
    let partial = folder.join(format!("{}.partial", item.slug()));
    crate::private::write(&partial, item.to_text()).map_err(failed)?;
    std::fs::rename(&partial, &path).map_err(failed)?;
    if let Some(old) = old.filter(|old| old.slug() != item.slug()) {
        let _ = std::fs::remove_file(folder.join(old.slug()).with_extension("json"));
    }
    Ok(())
}

/// Removes the kept item called `name`. False when there is none.
pub fn remove(home: &Path, name: &str) -> std::io::Result<bool> {
    let mut found = false;
    for path in files(home) {
        let is_it = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| Item::read(&text).ok())
            .is_some_and(|item| item.name.eq_ignore_ascii_case(name.trim()));
        if is_it {
            std::fs::remove_file(&path)?;
            found = true;
        }
    }
    Ok(found)
}

/// Removes kept items that mention something, for forgetting. Returns how
/// many there are.
pub fn redact_in(home: &Path, apply: bool, mentioned: impl Fn(&str) -> bool) -> usize {
    let mut found = 0;
    for path in files(home) {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        if mentioned(&text) {
            found += 1;
            if apply {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    found
}

/// The sources the user agreed to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Allowed {
    sources: BTreeSet<String>,
}

impl Allowed {
    pub fn load(home: &Path) -> Self {
        std::fs::read_to_string(home.join(ALLOWED))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn has(&self, source: &Source) -> bool {
        source
            .covered()
            .is_none_or(|what| self.sources.contains(&what))
    }

    /// Agrees to `source` from now on.
    pub fn add(&mut self, home: &Path, source: &Source) -> Result<(), String> {
        let Some(what) = source.covered() else {
            return Ok(());
        };
        self.sources.insert(what);
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        crate::private::write(&home.join(ALLOWED), text)
            .map_err(|e| format!("Your answer could not be saved: {e}"))
    }
}

// --- Ready-made ones --------------------------------------------------------------

/// Items to start from. The ones with made-up numbers say so in their name.
pub fn ready_made() -> Vec<Item> {
    let coin = |code: &str, amount: &str| Coin {
        code: code.to_string(),
        amount: amount.to_string(),
    };
    let watched = ["BTC", "ETH", "SOL", "XRP", "ADA"];
    let budget = [
        ("Rent", 1450, 1450),
        ("Groceries", 412, 600),
        ("Eating out", 236, 200),
        ("Transport", 88, 150),
        ("Fun", 121, 180),
        ("Savings", 300, 500),
    ];
    let rows = budget
        .map(|(category, spent, limit)| {
            serde_json::json!({"category": category, "spent": spent, "limit": limit})
        })
        .to_vec();
    vec![
        converter("USD", &["EUR", "GBP", "JPY", "CAD", "CHF", "AUD"]),
        watchlist(watched.map(|code| coin(code, "")).to_vec(), "USD"),
        price_chart("BTC", "USD"),
        Item {
            name: "Sample holdings".to_string(),
            ..holdings(
                vec![coin("BTC", "0.25"), coin("ETH", "3"), coin("SOL", "40")],
                "USD",
            )
        },
        Item::new(
            "Sample budget",
            Source::Sample { rows },
            vec![Piece {
                title: "category".to_string(),
                value: "spent".to_string(),
                limit: "limit".to_string(),
                money: "USD".to_string(),
                ..Piece::new(Kind::Budget)
            }],
        ),
    ]
}

pub fn converter(base: &str, quotes: &[&str]) -> Item {
    Item::new(
        "Currency converter",
        Source::Rates {
            base: base.to_string(),
            quotes: quotes.iter().map(|q| (*q).to_string()).collect(),
        },
        vec![
            Piece {
                title: "currency".to_string(),
                value: "rate".to_string(),
                ..Piece::new(Kind::Converter)
            },
            Piece {
                label: format!("1 {base}, over the last month"),
                title: "currency".to_string(),
                detail: "name".to_string(),
                value: "rate".to_string(),
                change: "month_change".to_string(),
                trend: "month".to_string(),
                ..Piece::new(Kind::Cards)
            },
        ],
    )
}

pub fn watchlist(coins: Vec<Coin>, currency: &str) -> Item {
    Item::new(
        "Crypto watchlist",
        Source::Prices {
            coins,
            currency: currency.to_string(),
        },
        vec![Piece {
            label: "Last 7 days, and the change in one".to_string(),
            title: "name".to_string(),
            detail: "code".to_string(),
            value: "price".to_string(),
            change: "day_change".to_string(),
            trend: "week".to_string(),
            money: currency.to_string(),
            ..Piece::new(Kind::Cards)
        }],
    )
}

pub fn price_chart(code: &str, currency: &str) -> Item {
    Item::new(
        &format!("{} price", data::coin_name(code).unwrap_or(code)),
        Source::Prices {
            coins: vec![Coin {
                code: code.to_string(),
                amount: String::new(),
            }],
            currency: currency.to_string(),
        },
        vec![Piece {
            trend: "history".to_string(),
            money: currency.to_string(),
            ..Piece::new(Kind::Line)
        }],
    )
}

pub fn holdings(coins: Vec<Coin>, currency: &str) -> Item {
    let mut item = Item::new(
        "Holdings",
        Source::Prices {
            coins,
            currency: currency.to_string(),
        },
        vec![
            Piece {
                label: "Worth now".to_string(),
                value: "worth".to_string(),
                change: "day_change".to_string(),
                how: How::Sum,
                money: currency.to_string(),
                ..Piece::new(Kind::Number)
            },
            Piece {
                label: "Shares".to_string(),
                title: "name".to_string(),
                value: "worth".to_string(),
                money: currency.to_string(),
                ..Piece::new(Kind::Pie)
            },
            Piece {
                label: "Each".to_string(),
                title: "name".to_string(),
                detail: "holding".to_string(),
                value: "worth".to_string(),
                change: "day_change".to_string(),
                trend: "week".to_string(),
                money: currency.to_string(),
                ..Piece::new(Kind::Cards)
            },
        ],
    );
    item.sort = "-worth".to_string();
    item
}

#[cfg(test)]
mod tests;
