//! Changes to an item by words: "bigger covers", "sort by value", "as a
//! table", "only five". What is understood here needs no brain. The whole
//! message has to be such a change, so that nothing else is taken for one.

use super::{data, monitor, Coin, Item, Kind, Piece, Size, Source, MAX_SHOWN};

const NUMBERS: [&str; 13] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    "eleven", "twelve",
];

/// A number in digits or in words up to twelve.
pub fn count(word: &str) -> Option<usize> {
    let at = NUMBERS.iter().position(|n| *n == word);
    at.or_else(|| word.parse().ok())
}

/// The kind of piece a word means.
pub fn kind(word: &str) -> Option<Kind> {
    Some(match word {
        "wall" | "grid" | "gallery" | "pictures" | "covers" | "tiles" | "photos" => Kind::Pictures,
        "cards" | "card" | "list" | "lines" => Kind::Cards,
        "table" => Kind::Table,
        "bars" | "bar chart" | "bar graph" => Kind::Bars,
        "pie" | "pie chart" | "pie graph" | "donut" => Kind::Pie,
        "line" | "line chart" | "line graph" | "graph" => Kind::Line,
        "timeline" => Kind::Timeline,
        "calendar" | "heat map" | "heatmap" => Kind::Calendar,
        "budget" => Kind::Budget,
        "kanban" | "kanban board" | "lanes" => Kind::Kanban,
        "status" | "status lights" | "lights" => Kind::Status,
        _ => return None,
    })
}

/// `item` changed as `text` says, and the change in a few words. `fields`
/// are the names in its data. `own` when the words were typed on the item
/// itself; elsewhere only what can hardly mean anything else counts.
pub fn shape(item: &Item, text: &str, fields: &[String], own: bool) -> Option<(Item, String)> {
    let lower = text.to_lowercase();
    let clean = lower
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '.' | '!' | '?' | '"'))
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut clean = clean.as_str();
    for start in ["please ", "can you ", "could you ", "now "] {
        clean = clean.strip_prefix(start).unwrap_or(clean);
    }
    clean = clean.strip_suffix(" please").unwrap_or(clean);
    // "Add solana to this card", "show this card in euros".
    for end in [
        " to this card",
        " to the card",
        " from this card",
        " on this card",
    ] {
        clean = clean.strip_suffix(end).unwrap_or(clean);
    }
    let short = clean.replace("this card", "it");
    let clean = short.as_str();
    size(item, clean)
        .or_else(|| order(item, clean, fields))
        .or_else(|| how_many(item, clean, own))
        .or_else(|| board(item, clean, fields))
        .or_else(|| finding(item, clean, fields))
        .or_else(|| drawn_as(item, clean))
        .or_else(|| pace(item, clean))
        .or_else(|| money(item, clean))
        .or_else(|| one_more(item, text, clean))
        .or_else(|| one_less(item, clean))
        .or_else(|| own.then(|| rename(item, text, clean)).flatten())
        .or_else(|| own.then(|| without(item, clean, fields)).flatten())
}

fn size(item: &Item, text: &str) -> Option<(Item, String)> {
    let mut words: Vec<&str> = text.split(' ').collect();
    words.retain(|w| {
        !matches!(
            *w,
            "make" | "the" | "a" | "bit" | "little" | "much" | "them"
        )
    });
    let (up, thing) = match words.as_slice() {
        [w] => (w, None),
        [a, b] if is_size(a) => (a, Some(*b)),
        [a, b] => (b, Some(*a)),
        _ => return None,
    };
    let up = match *up {
        "bigger" | "larger" | "big" | "large" => true,
        "smaller" | "small" | "tiny" => false,
        _ => return None,
    };
    let fits = match thing {
        None => text.contains("them"),
        Some(w) => matches!(
            w,
            "covers" | "cover" | "pictures" | "picture" | "images" | "photos" | "tiles" | "posters"
        ),
    };
    if !fits {
        return None;
    }
    let mut next = item.clone();
    let mut found = false;
    for piece in &mut next.pieces {
        if matches!(piece.kind, Kind::Pictures | Kind::Cards) {
            found = true;
            piece.size = match (piece.size, up) {
                (Size::Small, true) | (Size::Large, false) => Size::Medium,
                (_, true) => Size::Large,
                (_, false) => Size::Small,
            };
        }
    }
    let said = if up { "bigger" } else { "smaller" };
    found.then(|| (next, format!("{said} pictures")))
}

fn is_size(word: &str) -> bool {
    matches!(
        word,
        "bigger" | "larger" | "big" | "large" | "smaller" | "small" | "tiny"
    )
}

fn order(item: &Item, text: &str, fields: &[String]) -> Option<(Item, String)> {
    let mut next = item.clone();
    let turned = [
        "reverse",
        "reverse it",
        "reverse the order",
        "the other way around",
        "the other way round",
        "sort the other way",
    ];
    if turned.contains(&text) && !item.sorted_by().is_empty() {
        let by = item.sorted_by();
        next.sort_by(&match by.strip_prefix('-') {
            Some(name) => name.to_string(),
            None => format!("-{by}"),
        });
        return Some((next, "the other way around".to_string()));
    }
    let by = [
        "sort it by ",
        "sort them by ",
        "sort by ",
        "order by ",
        "sorted by ",
    ]
    .iter()
    .find_map(|start| text.strip_prefix(start))?;
    let ways = [
        (" from high to low", Some(true)),
        (" from low to high", Some(false)),
        (" descending", Some(true)),
        (" ascending", Some(false)),
        (" highest first", Some(true)),
        (" lowest first", Some(false)),
        (" newest first", Some(true)),
        (" oldest first", Some(false)),
        (" first", None),
    ];
    let (name, down) = ways
        .iter()
        .find_map(|(end, down)| Some((by.strip_suffix(end)?, *down)))
        .unwrap_or((by, None));
    let name = name.strip_prefix("the ").unwrap_or(name);
    // "value" is what the item shows as its value, whatever its field is.
    let shown = |of: fn(&Piece) -> &String| {
        let mut all = item.pieces.iter().map(of);
        all.find(|name| !name.is_empty()).cloned()
    };
    let field = data::field(fields, name).or_else(|| match name {
        "value" | "price" | "worth" | "amount" => shown(|p| &p.value),
        "name" | "title" => shown(|p| &p.title),
        "date" | "time" => shown(|p| &p.when),
        "change" => shown(|p| &p.change),
        _ => None,
    })?;
    // Names go from A to Z, and what is measured from the most.
    let named = shown(|p| &p.title).as_ref() == Some(&field)
        || ["name", "title", "artist", "author"].contains(&name);
    let down = down.unwrap_or(!named);
    next.sort_by(&format!("{}{field}", if down { "-" } else { "" }));
    Some((next, format!("sorted by {name}")))
}

fn how_many(item: &Item, text: &str, own: bool) -> Option<(Item, String)> {
    let mut next = item.clone();
    if matches!(
        text,
        "show all" | "show them all" | "show everything" | "all of them"
    ) {
        next.show_only(0);
        return Some((next, "all of them".to_string()));
    }
    let rest = [
        "show only ",
        "only show ",
        "show just ",
        "just show ",
        "show the top ",
        "only ",
    ]
    .iter()
    .find_map(|start| text.strip_prefix(start))
    .or_else(|| text.strip_prefix("show ").filter(|_| own))
    .or_else(|| text.strip_prefix("top ").filter(|_| own))?;
    let n = count(rest.strip_suffix(" of them").unwrap_or(rest))?;
    if !(1..=MAX_SHOWN).contains(&n) {
        return None;
    }
    next.show_only(n);
    Some((next, format!("only {n}")))
}

/// "As a kanban board by status", "group by stage".
fn board(item: &Item, text: &str, fields: &[String]) -> Option<(Item, String)> {
    let starts = [
        "group by ",
        "group it by ",
        "group them by ",
        "columns by ",
        "as a kanban board by ",
        "make it a kanban board by ",
        "show it as a kanban board by ",
        "as kanban by ",
    ];
    let name = starts.iter().find_map(|start| text.strip_prefix(start))?;
    let field = data::field(fields, name.strip_prefix("the ").unwrap_or(name))?;
    let mut next = with_list(item, Kind::Kanban);
    let piece = next.pieces.iter_mut().find(|p| p.kind == Kind::Kanban)?;
    piece.by = field;
    piece.lanes.clear();
    Some((next, format!("in columns by {name}")))
}

/// "Add a search box", "tabs by genre", "no tabs".
fn finding(item: &Item, text: &str, fields: &[String]) -> Option<(Item, String)> {
    let mut next = item.clone();
    match text {
        "add a search box" | "add search" | "add a search" | "search box" | "with a search box"
        | "with search" | "let me search" | "make it searchable" => {
            next.search = true;
            return Some((next, "with a search box".to_string()));
        }
        "no search"
        | "without search"
        | "no search box"
        | "without the search box"
        | "remove the search box"
        | "hide the search box"
        | "remove search" => {
            next.search = false;
            return item
                .search
                .then(|| (next, "without the search box".to_string()));
        }
        "no tabs" | "without tabs" | "remove the tabs" | "hide the tabs" | "without the tabs"
        | "no filter" | "remove the filter" => {
            next.tabs.clear();
            let had = !item.tabs.is_empty();
            return had.then(|| (next, "without tabs".to_string()));
        }
        _ => {}
    }
    let starts = [
        "tabs by ",
        "tabs for ",
        "add tabs by ",
        "add tabs for ",
        "with tabs by ",
        "with tabs for ",
        "filter by ",
        "let me filter by ",
        "add a filter by ",
        "add a filter for ",
    ];
    let name = starts.iter().find_map(|start| text.strip_prefix(start))?;
    let name = name.strip_prefix("the ").unwrap_or(name);
    next.tabs = data::field(fields, name)?;
    Some((next, format!("tabs by {name}")))
}

fn drawn_as(item: &Item, text: &str) -> Option<(Item, String)> {
    let name = [
        "show it as ",
        "show them as ",
        "show this as ",
        "make it ",
        "make them ",
        "as ",
        "turn it into ",
        "draw it as ",
    ]
    .iter()
    .find_map(|start| text.strip_prefix(start))?;
    let name = ["a ", "an ", "the "]
        .iter()
        .find_map(|start| name.strip_prefix(start))
        .unwrap_or(name);
    let kind = kind(name)?;
    let next = with_list(item, kind);
    Some((next, format!("as {}", kind.name())))
}

/// `item` with its records shown as `kind` in place of how they were.
pub fn with_list(item: &Item, kind: Kind) -> Item {
    let mut next = item.clone();
    let first = |piece: &Piece| piece.kind.lists() && !piece.second;
    let at = next.pieces.iter().position(first);
    let mut piece = at
        .map(|at| next.pieces[at].clone())
        .unwrap_or_else(|| Piece::new(kind));
    piece.kind = kind;
    // Another kind picks its own columns and says what it is by itself.
    piece.columns.clear();
    // The records of the user's own list of cards.
    if kind == Kind::Kanban && matches!(item.source, Source::Mine { .. }) && piece.by.is_empty() {
        piece.by = "lane".to_string();
    }
    match at {
        Some(at) => next.pieces[at] = piece,
        None => next.pieces.push(piece),
    }
    next
}

fn pace(item: &Item, text: &str) -> Option<(Item, String)> {
    let every = [
        "update every ",
        "refresh every ",
        "update it every ",
        "refresh it every ",
    ]
    .iter()
    .find_map(|start| text.strip_prefix(start))?;
    let minutes = match every.split(' ').collect::<Vec<_>>()[..] {
        ["minute"] => 1,
        ["hour"] => 60,
        ["day"] => 24 * 60,
        [n, "minutes" | "minute"] => count(n)?,
        [n, "hours" | "hour"] => count(n)?.checked_mul(60)?,
        _ => return None,
    };
    if !(1..=7 * 24 * 60).contains(&minutes) {
        return None;
    }
    let mut next = item.clone();
    next.minutes = minutes;
    Some((next, format!("read every {every}")))
}

/// The code of a currency by its everyday name: "euros", "swiss francs".
fn currency(name: &str) -> Option<&'static str> {
    let name = name.strip_prefix("the ").unwrap_or(name);
    let name = name.strip_prefix("us ").unwrap_or(name);
    data::currency(name).or_else(|| {
        let one = |name: &str| name.trim_end_matches('s').to_lowercase();
        let mut codes = data::currencies();
        codes.find(|code| data::currency_name(code).is_some_and(|full| one(full) == one(name)))
    })
}

/// "In euros", "show it in yen".
fn money(item: &Item, text: &str) -> Option<(Item, String)> {
    let name = [
        "in ",
        "show it in ",
        "show this in ",
        "show them in ",
        "make it ",
        "change it to ",
        "switch it to ",
        "switch to ",
        "change to ",
        "use ",
        "price in ",
        "prices in ",
        "convert it to ",
    ]
    .iter()
    .find_map(|start| text.strip_prefix(start))?;
    let code = currency(name)?;
    let mut next = item.clone();
    match &mut next.source {
        Source::Prices { currency, .. } => *currency = code.to_string(),
        Source::Rates { base, quotes } => {
            let old = std::mem::replace(base, code.to_string());
            match quotes.iter_mut().find(|quote| *quote == code) {
                Some(quote) => quote.clone_from(&old),
                None if old == code => {}
                None => quotes.insert(0, old.clone()),
            }
            for piece in &mut next.pieces {
                piece.label = piece
                    .label
                    .replace(&format!("1 {old}"), &format!("1 {code}"));
            }
        }
        // What the user wrote down themselves is not converted.
        _ => return None,
    }
    for piece in &mut next.pieces {
        if !piece.money.is_empty() {
            piece.money = code.to_string();
        }
    }
    next.check().ok()?;
    let said = data::currency_name(code).unwrap_or(code);
    Some((next, format!("in {said}")))
}

/// "Add bitcoin", "also show the yen", "add nas:22".
fn one_more(item: &Item, text: &str, clean: &str) -> Option<(Item, String)> {
    let starts = ["also add ", "add ", "also show ", "with ", "and "];
    let name = starts.iter().find_map(|start| clean.strip_prefix(start))?;
    let name = name.strip_suffix(" too").unwrap_or(name);
    let name = name.strip_prefix("the ").unwrap_or(name);
    let mut next = item.clone();
    let said = match &mut next.source {
        // How much of it the user holds is not known.
        Source::Prices { coins, .. } if coins.iter().all(|coin| coin.amount.is_empty()) => {
            let code = data::coin(name)?;
            if coins.iter().any(|coin| coin.code == code) {
                return None;
            }
            coins.push(Coin {
                code: code.to_string(),
                amount: String::new(),
            });
            data::coin_name(code).unwrap_or(code).to_string()
        }
        Source::Rates { base, quotes } => {
            let code = currency(name)?;
            if base == code || quotes.iter().any(|quote| quote == code) {
                return None;
            }
            quotes.push(code.to_string());
            data::currency_name(code).unwrap_or(code).to_string()
        }
        Source::Checks { checks } => {
            // As it was written: a path keeps its capitals.
            let last = text.split_whitespace().last()?;
            let check = monitor::target(last.trim_end_matches(['.', '!']))?;
            if checks.iter().any(|there| there.what == check.what) {
                return None;
            }
            let said = check.called();
            checks.push(check);
            said
        }
        _ => return None,
    };
    // One coin has a line of its own; several stand below each other.
    if let Source::Prices { coins, currency } = &next.source {
        if next.pieces.iter().all(|piece| piece.kind == Kind::Line) {
            next = super::watchlist(coins.clone(), currency);
        }
    }
    next.check().ok()?;
    Some((next, format!("with {said}")))
}

/// "Without bitcoin", "remove the yen".
fn one_less(item: &Item, text: &str) -> Option<(Item, String)> {
    let starts = ["without ", "remove ", "drop ", "take out "];
    let name = starts.iter().find_map(|start| text.strip_prefix(start))?;
    let name = name.strip_prefix("the ").unwrap_or(name);
    let mut next = item.clone();
    let (before, after) = match &mut next.source {
        Source::Prices { coins, .. } => {
            let code = data::coin(name)?;
            let before = coins.len();
            coins.retain(|coin| coin.code != code);
            (before, coins.len())
        }
        Source::Rates { quotes, .. } => {
            let code = currency(name)?;
            let before = quotes.len();
            quotes.retain(|quote| quote != code);
            (before, quotes.len())
        }
        Source::Checks { checks } => {
            let before = checks.len();
            checks.retain(|check| {
                check.called().to_lowercase() != name && check.what.to_lowercase() != name
            });
            (before, checks.len())
        }
        _ => return None,
    };
    (after < before && after > 0).then(|| (next, format!("without {name}")))
}

/// What can be said to change `item`, for picking: only words that
/// [`shape`] understands and that change something.
pub fn ideas(item: &Item, fields: &[String]) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    let mut offer = |texts: &[&str]| all.extend(texts.iter().map(|text| text.to_string()));
    match &item.source {
        Source::Prices { coins, currency } => {
            if currency != "EUR" {
                offer(&["in euros"]);
            }
            if currency != "USD" {
                offer(&["in dollars"]);
            }
            offer(&["add bitcoin", "add ethereum", "add solana"]);
            if let Some(last) = coins.last().filter(|_| coins.len() > 2) {
                let name = data::coin_name(&last.code).unwrap_or(&last.code);
                offer(&[&format!("without {}", name.to_lowercase())]);
            }
        }
        Source::Rates { base, .. } => {
            offer(&[if base == "EUR" {
                "in dollars"
            } else {
                "in euros"
            }]);
            offer(&["add yen", "add pesos"]);
        }
        _ => {}
    }
    let many = matches!(
        item.source,
        Source::Skill { .. }
            | Source::Tool { .. }
            | Source::File { .. }
            | Source::Web { .. }
            | Source::Sample { .. }
    );
    let has = |kind| item.pieces.iter().any(|piece| piece.kind == kind);
    if many && item.pieces.iter().any(|piece| piece.kind.lists()) {
        if has(Kind::Pictures) {
            offer(&["bigger covers"]);
        }
        if !has(Kind::Table) {
            offer(&["as a table"]);
        }
        if !has(Kind::Cards) {
            offer(&["as cards"]);
        }
        offer(&["only five", "reverse the order", "add a search box"]);
    }
    all.retain(|text| shape(item, text, fields, true).is_some_and(|(next, _)| next != *item));
    all.truncate(6);
    all
}

fn rename(item: &Item, text: &str, clean: &str) -> Option<(Item, String)> {
    let start = ["call it ", "name it ", "rename it to ", "rename it "]
        .into_iter()
        .find(|start| clean.starts_with(start))?;
    // As the user wrote it, with its capitals.
    let words = start.split_whitespace().count();
    let name: Vec<&str> = text.split_whitespace().skip(words).collect();
    let name = name.join(" ");
    let name = name.trim_matches(|c: char| matches!(c, '"' | '“' | '”' | '.' | '\''));
    let mut next = item.clone();
    next.name = name.to_string();
    next.check().ok()?;
    let said = format!("called “{}”", next.name);
    Some((next, said))
}

fn without(item: &Item, text: &str, fields: &[String]) -> Option<(Item, String)> {
    let what = [
        "without the ",
        "without ",
        "hide the ",
        "hide ",
        "remove the ",
        "remove ",
        "no ",
        "drop the ",
    ]
    .iter()
    .find_map(|start| text.strip_prefix(start))?;
    let mut next = item.clone();
    let named = |piece: &Piece| {
        piece.kind.name() == what
            || kind(what) == Some(piece.kind)
            || piece.label.to_lowercase() == what
    };
    if next.pieces.len() > 1 && next.pieces.iter().any(named) {
        next.pieces.retain(|piece| !named(piece));
        if !next.pieces.is_empty() {
            return Some((next, format!("without the {what}")));
        }
        return None;
    }
    // "value" is what the item shows as its value, whatever its field is.
    let shown = || {
        let mut all = item.pieces.iter().map(|piece| &piece.value);
        let asked = ["value", "price", "worth"].contains(&what);
        all.find(|name| asked && !name.is_empty()).cloned()
    };
    let field = data::field(fields, what).or_else(shown);
    let mut found = false;
    for piece in &mut next.pieces {
        let is_it = |name: &str| field.as_deref() == Some(name) || name == what;
        // An empty one would be filled in again.
        let had = !piece.value.is_empty() && matches!(piece.kind, Kind::Pictures | Kind::Cards);
        for name in [&mut piece.value, &mut piece.change, &mut piece.trend] {
            let word = !name.is_empty() && is_it(name);
            if word {
                name.clear();
                found = true;
            }
        }
        if found && had && piece.value.is_empty() {
            piece.value = super::draw::NOTHING.to_string();
        }
        let before = piece.columns.len();
        piece.columns.retain(|name| !is_it(name));
        found |= piece.columns.len() < before;
        let kept: Vec<&str> = piece.detail.split(',').map(str::trim).collect();
        let left: Vec<&str> = kept.iter().copied().filter(|name| !is_it(name)).collect();
        if left.len() < kept.len() {
            found = true;
            piece.detail = match left.is_empty() {
                true => super::draw::NOTHING.to_string(),
                false => left.join(","),
            };
        }
    }
    found.then(|| (next, format!("without the {what}")))
}
