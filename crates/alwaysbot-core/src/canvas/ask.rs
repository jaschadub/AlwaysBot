//! What the user wants of the canvas, from their words. Read on this
//! computer, and the same way wherever they are said. While the canvas is
//! open, "show", "add" or "make" asks for a card in the chat and by voice
//! as well. There a bare word ("weather") and a question stay with the bot;
//! typed on the canvas itself, the short forms count too. While it is
//! closed only a message that names the canvas is for it.

use super::arrange::{self, Arrange};
use super::boards;
use super::chart;
use super::cut;
use super::facts::Topic;
use super::feeds::{self, Feed};
use super::item::maker;
use super::item::monitor::Monitor;
use super::look::{self, Said, Wish};
use super::music;
use super::panel::ask as panels;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    Open,
    /// Close the window; the sheets stay.
    Close,
    Tidy,
    /// A sheet from this computer about these.
    Show(Vec<Topic>),
    /// A sheet that keeps fetching this.
    Live(Feed),
    /// Asked for issues without saying whose.
    WhichRepository,
    /// The same for builds.
    WhichBuilds,
    /// An empty note, or an empty list, with this title.
    Notes(String),
    List(String),
    /// The bot's last answer, as a sheet.
    Last,
    /// Something for the brain to write onto a sheet.
    Write {
        request: String,
        title: String,
    },
    /// A new item, designed from these words.
    Item(String),
    /// Look after a device, a server or a site.
    Monitor(Monitor),
    /// The item in front, changed as these words say.
    Shape(String),
    Look(Wish),
    /// Another size, place or form for the sheet in front, or for all.
    Arrange(Arrange),
    /// Asked to hide what has to stay in sight.
    MustStay,
    Keep,
    Undo,
    ResetLook,
    BringBack,
    /// Close, or roll up, the sheet in front.
    CloseSheet,
    RollUp,
    RollUpAll,
    /// Something about the boards themselves.
    Board(boards::Wish),
    /// Do this on the board of this name, which opens.
    On(String, Box<Ask>),
    /// Do this to the sheet of this id and title, which comes to the front.
    To(String, String, Box<Ask>),
}

impl Ask {
    /// What the bot says as it does this; short, because it may be said
    /// out loud.
    pub fn line(&self) -> String {
        match self {
            Ask::Open => "Here is the canvas.".to_string(),
            Ask::Close => "Canvas closed. Your sheets stay.".to_string(),
            Ask::Tidy => "Tidied up.".to_string(),
            Ask::Show(topics) => match topics.as_slice() {
                [Topic::Day] => "Here is your day.".to_string(),
                [Topic::Activity] => "Here is what I did.".to_string(),
                [Topic::Computer] => "Here is how busy this computer is.".to_string(),
                _ => "It's on the canvas.".to_string(),
            },
            Ask::Live(Feed::Weather { .. }) => "Here is the weather.".to_string(),
            Ask::Live(Feed::Issues { .. }) => "Here are the issues.".to_string(),
            Ask::Live(Feed::Log { .. }) => "Here is the log.".to_string(),
            Ask::Live(Feed::Agents) => "Here are your agents.".to_string(),
            Ask::Live(Feed::Music { .. }) => "Here is your music.".to_string(),
            Ask::Live(Feed::Timer) => "Here is a timer.".to_string(),
            Ask::Live(Feed::Builds { .. }) => "Here are the builds.".to_string(),
            Ask::Live(Feed::Controls) => "Here are the controls.".to_string(),
            Ask::Live(Feed::News { .. }) => "Here is the news.".to_string(),
            Ask::Live(Feed::Clips) => "Here are your copies and downloads.".to_string(),
            Ask::Live(Feed::Clock { .. }) => "Here is the world clock.".to_string(),
            Ask::Live(Feed::Home) => "Here is your home.".to_string(),
            Ask::Live(Feed::Tool { .. }) => "It's on the canvas.".to_string(),
            Ask::WhichRepository => {
                "Which repository? Say it like \u{201c}issues from owner/name on the canvas\u{201d}."
                    .to_string()
            }
            Ask::WhichBuilds => {
                "Which repository? Say it like \u{201c}builds from owner/name on the canvas\u{201d}."
                    .to_string()
            }
            Ask::Notes(_) => "A fresh note.".to_string(),
            Ask::List(title) if title == "List" => "A new list.".to_string(),
            Ask::List(title) => format!("A list for {title}."),
            Ask::Monitor(monitor) => monitor.line(),
            Ask::Last | Ask::Write { .. } => "It's on the canvas.".to_string(),
            Ask::Item(_) => "On it.".to_string(),
            Ask::Shape(_) => "Like this?".to_string(),
            Ask::Look(wish) => format!("{}. Keep it?", capital(&wish.words.join(", "))),
            Ask::Arrange(_) => "Like this.".to_string(),
            Ask::MustStay => "Warnings, permission questions and the microphone's state \
                 always stay in sight."
                .to_string(),
            Ask::Keep => "Kept.".to_string(),
            Ask::Undo | Ask::ResetLook => "Changed back.".to_string(),
            Ask::BringBack => "Here it is again.".to_string(),
            Ask::CloseSheet => "Closed.".to_string(),
            Ask::RollUp | Ask::RollUpAll => "Rolled up.".to_string(),
            Ask::Board(wish) => wish.line(),
            Ask::On(_, ask) | Ask::To(_, _, ask) => ask.line(),
        }
    }
}

/// Where the words were said.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Place {
    /// Typed on the canvas itself.
    pub on_canvas: bool,
    /// The canvas is in sight, so what is asked to be shown is meant for it.
    pub open: bool,
    /// A look is waiting to be kept.
    pub trying: bool,
}

/// Ways to end a request that is for the canvas.
pub(super) const ENDS: &[&str] = &[
    "on the canvas",
    "onto the canvas",
    "to the canvas",
    "in the canvas",
    "on my canvas",
    "onto my canvas",
    "to my canvas",
    "on canvas",
    "on a sheet",
    "on a canvas",
];

pub fn understand(text: &str, place: Place) -> Option<Ask> {
    let text = text.trim();
    let clean = normal(text);
    let named = clean.split(' ').any(|w| w == "canvas");
    if place.trying {
        match clean.as_str() {
            "keep" | "keep it" | "keep this" | "keep that" | "yes" | "yes keep it"
            | "i like it" | "looks good" | "save it" => return Some(Ask::Keep),
            "no" | "undo" | "undo it" | "undo that" | "go back" | "change it back"
            | "put it back" | "take it back" | "never mind" | "revert" => return Some(Ask::Undo),
            _ => {}
        }
    }
    // Only the canvas has kanban boards, so one asked for in the chat opens
    // it. A brain would say that there is no such thing.
    if let Some(wish) = maker::kanban_asked(text) {
        return Some(Ask::Item(wish));
    }
    if maker::lights_asked(text) {
        return Some(Ask::Item(without_end(text)));
    }
    let polite = strip_start(
        &clean,
        &["please ", "can you ", "could you ", "would you ", "hey "],
    );
    let polite = polite.strip_suffix(" please").unwrap_or(polite);
    // In the chat it has to ask for something to be put up.
    let shows = place.open && asks_for_a_card(polite);
    // "… on the canvas" adds nothing to a wish for an item.
    let bare = without_end(text);
    let quick = maker::quick(&bare).is_some();
    if let Some(wish) = maker::asked(&bare, place.on_canvas)
        .or_else(|| (quick && (named || place.on_canvas || shows)).then(|| bare.clone()))
        .filter(|_| named || place.on_canvas || place.open)
        .filter(|_| !chart::wanted(text) || quick)
    {
        return Some(match music::wished(&wish) {
            Some(feed) => Ask::Live(feed),
            // An item only shows data; these have something to press.
            None => panels::asked(&wish).map_or(Ask::Item(wish), carded),
        });
    }
    if !named && !place.on_canvas {
        return place.open.then(|| in_chat(text, polite, shows)).flatten();
    }
    if let Some(ask) = command(polite, place.on_canvas) {
        return Some(ask);
    }
    // "… on the canvas"
    let end = ENDS.iter().find(|end| polite.ends_with(&format!(" {end}")));
    let wish = match end {
        Some(end) => polite[..polite.len() - end.len()].trim_end(),
        None => polite,
    };
    if let Some(ask) = live(&without_end(text), end.is_some()) {
        return Some(ask);
    }
    if let Some(feed) = music::asked(&without_end(text)) {
        return Some(Ask::Live(feed));
    }
    if let Some(said) = panels::asked(&without_end(text)) {
        return Some(carded(said));
    }
    if let Some(ask) = put(wish) {
        return Some(ask);
    }
    if let Some(arrange) = arrange::understand(wish) {
        return Some(Ask::Arrange(arrange));
    }
    match look::understand(text) {
        Some(Said::Look(wish)) => return Some(Ask::Look(wish)),
        Some(Said::MustStay) => return Some(Ask::MustStay),
        None => {}
    }
    // Only a request that says where: "is the canvas nice" is for the
    // bot's chat, as is anything else typed in the canvas's box.
    if end.is_none() && !(place.on_canvas && chart::wanted(text)) {
        return None;
    }
    let request = without_end(text);
    (request.split_whitespace().count() >= 2).then(|| write(&request))
}

/// Verbs that ask for something to be put up.
const SHOWING: &[&str] = &[
    "show ",
    "add ",
    "put up ",
    "put ",
    "give me ",
    "make ",
    "build ",
    "create ",
    "pin ",
    "bring up ",
    "open ",
    "start ",
    "track my ",
    "log my ",
];

fn asks_for_a_card(polite: &str) -> bool {
    SHOWING.iter().any(|verb| polite.starts_with(verb))
}

/// What a message in the chat wants of the canvas that is open beside it.
/// What the bot does by itself stays with the bot: "put on some music" and
/// "show my notes" are not for a sheet.
fn in_chat(text: &str, polite: &str, shows: bool) -> Option<Ask> {
    if let Some(arrange) = arrange::understand(polite) {
        return Some(Ask::Arrange(arrange));
    }
    let words: Vec<&str> = polite.split(' ').collect();
    let says = |all: &[&str]| words.iter().any(|word| all.contains(word));
    if says(&["sheet", "sheets", "card", "cards"]) {
        if let Some(ask) = command(polite, true) {
            return Some(ask);
        }
    }
    if shows {
        let adds = matches!(
            words[0],
            "add" | "make" | "create" | "start" | "put" | "pin"
        );
        let ask = live(text, false)
            .or_else(|| {
                let seen = matches!(words[0], "show" | "add" | "pin" | "bring");
                music::asked(text).filter(|_| seen).map(Ask::Live)
            })
            .or_else(|| panels::asked(text).map(carded))
            .or_else(|| {
                put(polite)
                    .filter(|ask| adds || !matches!(ask, Ask::Notes(_) | Ask::List(_) | Ask::Last))
            });
        if ask.is_some() {
            return ask;
        }
    }
    if chart::wanted(text) {
        return Some(write(text));
    }
    // "Brighter" alone may be about the lamp.
    if says(LOOKS) {
        return match look::understand(text)? {
            Said::Look(wish) => Some(Ask::Look(wish)),
            Said::MustStay => Some(Ask::MustStay),
        };
    }
    None
}

/// Words that say a request is about how the canvas looks.
const LOOKS: &[&str] = &[
    "sheet", "sheets", "card", "cards", "text", "font", "letters", "theme", "mode", "colors",
    "accent", "corners", "contrast", "style", "grid", "charts", "darker", "calmer", "cozier",
    "roomier", "denser",
];

fn carded(said: panels::Said) -> Ask {
    match said {
        panels::Said::Card(feed) => Ask::Live(feed),
        panels::Said::WhichBuilds => Ask::WhichBuilds,
    }
}

/// Has the brain write what was asked onto a sheet. For a chart it is told
/// what the numbers have to look like.
fn write(request: &str) -> Ask {
    let mut title = title_of(request);
    if !chart::wanted(request) {
        return Ask::Write {
            title,
            request: request.to_string(),
        };
    }
    // The title says which chart it is, so that it is drawn as one.
    if let Some(shape) = chart::named(request) {
        // "show that as a pie chart" is about the answer before.
        let about_that = ["It ", "That ", "This "]
            .iter()
            .any(|w| title.starts_with(w));
        if about_that {
            title = shape.name().to_string();
        } else if chart::named(&title) != Some(shape) {
            title = cut(&format!("{}: {title}", shape.name()), 60);
        }
    }
    Ask::Write {
        title,
        request: format!("{request}\n\n{}", chart::HINT),
    }
}

/// The request without its "on the canvas", as the user wrote it.
fn without_end(text: &str) -> String {
    let trimmed = text.trim_end_matches(|c: char| !c.is_alphanumeric());
    let trimmed = match trimmed.len().checked_sub(7) {
        Some(at)
            if trimmed.is_char_boundary(at) && trimmed[at..].eq_ignore_ascii_case(" please") =>
        {
            trimmed[..at].trim_end_matches(|c: char| !c.is_alphanumeric())
        }
        _ => trimmed,
    };
    for end in ENDS {
        if let Some(at) = trimmed.len().checked_sub(end.len()) {
            if trimmed.is_char_boundary(at) && trimmed[at..].eq_ignore_ascii_case(end) {
                return trimmed[..at].trim_end().to_string();
            }
        }
    }
    trimmed.to_string()
}

/// Lowercase words with single spaces and no closing punctuation.
fn normal(text: &str) -> String {
    let lower = text.to_lowercase().replace('’', "'");
    lower
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '.' | '!' | '?' | ':' | ';' | '"'))
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn strip_start<'a>(text: &'a str, starts: &[&str]) -> &'a str {
    starts
        .iter()
        .find_map(|start| text.strip_prefix(start))
        .unwrap_or(text)
}

/// Requests about the canvas itself.
fn command(text: &str, on_canvas: bool) -> Option<Ask> {
    // People call them either.
    let text = &text.replace(" cards", " sheets").replace(" card", " sheet");
    let own = [" the canvas", " my canvas", " canvas", " on the canvas"];
    let bare = own
        .iter()
        .find_map(|end| text.strip_suffix(end))
        .unwrap_or(text)
        .trim();
    let named = bare != text || text == "canvas";
    if named {
        match bare {
            "open" | "open up" | "show" | "show me" | "bring up" | "start" | "canvas" | "go to" => {
                return Some(Ask::Open)
            }
            "close" | "hide" | "put away" | "shut" => return Some(Ask::Close),
            _ => {}
        }
    }
    let ask = match bare {
        "tidy" | "tidy up" | "clean up" | "straighten" | "straighten up" | "arrange"
        | "arrange the sheets" | "tidy the sheets" | "tidy up the sheets" | "organize"
        | "line up the sheets" => Ask::Tidy,
        "undo" | "undo that" | "undo the look" | "change it back" | "go back" => Ask::Undo,
        "reset the look" | "reset look" | "reset the look of" | "normal look" | "usual look"
        | "default look" => Ask::ResetLook,
        "bring it back"
        | "bring back the sheet"
        | "bring back the last sheet"
        | "bring that back"
        | "reopen the last sheet"
        | "bring back the last sheet on" => Ask::BringBack,
        "close this sheet" | "close the sheet" | "close this" | "close that sheet" => {
            Ask::CloseSheet
        }
        "roll up this sheet" | "roll it up" | "roll this up" | "roll up the sheet"
        | "roll up this" => Ask::RollUp,
        "roll up everything"
        | "roll up all sheets"
        | "roll up all the sheets"
        | "roll them up"
        | "roll everything up"
        | "roll up all" => Ask::RollUpAll,
        _ => return None,
    };
    (named || on_canvas).then_some(ask)
}

/// Words around the subject of a request that do not change it.
const AROUND: &[&str] = &[
    "please", "can", "could", "would", "you", "put", "up", "show", "me", "add", "give", "open",
    "pin", "bring", "i", "want", "need", "a", "the", "my", "sheet", "with", "of", "about", "live",
];

/// The weather, or a repository's issues, from the words as written: a
/// place and a repository keep their capitals and dots. A question ("what's
/// the weather") is for the canvas only when it says so.
fn live(text: &str, says_where: bool) -> Option<Ask> {
    let text = text.replace(" slash ", "/");
    let words: Vec<&str> = text
        .split_whitespace()
        .map(|word| word.trim_matches(|c: char| matches!(c, ',' | '!' | '?' | ':' | ';' | '"')))
        .map(|word| word.trim_end_matches('.'))
        .filter(|word| !word.is_empty())
        .collect();
    let lower: Vec<String> = words
        .iter()
        .map(|word| word.to_lowercase().replace('\u{2019}', "'"))
        .collect();
    let around = |word: &String| {
        AROUND.contains(&word.as_str())
            || (says_where && matches!(word.as_str(), "what's" | "what" | "how's" | "how" | "is"))
    };

    if let Some(at) = lower.iter().position(|w| w == "weather" || w == "forecast") {
        if !lower[..at].iter().all(around) {
            return None;
        }
        let mut rest = at + 1;
        if lower.get(rest).is_some_and(|w| w == "forecast") {
            rest += 1;
        }
        let mut end = words.len();
        while end > rest && matches!(lower[end - 1].as_str(), "today" | "now" | "right" | "like") {
            end -= 1;
        }
        let place = match lower[rest..end].first().map(String::as_str) {
            None => String::new(),
            Some("in" | "for" | "at") if end > rest + 1 => {
                // Taken from the words as written, commas and all.
                let from = text.find(words[at])?;
                let said = text[from..].split_whitespace().skip(rest + 1 - at);
                let said: Vec<&str> = said.take(end - rest - 1).collect();
                said.join(" ")
                    .trim_end_matches([',', '.', '?', '!'])
                    .to_string()
            }
            Some(_) => return None,
        };
        return Some(Ask::Live(Feed::Weather { place }));
    }

    // "show ~/build.log", "the log /var/log/syslog", "this computer's log"
    let path = words
        .iter()
        .position(|word| (word.starts_with(['/', '~']) && word.len() > 1) || on_a_drive(word));
    let logs = |word: &String| matches!(word.as_str(), "log" | "logs" | "journal");
    let is_log = lower.iter().any(logs) || path.is_some_and(|at| lower[at].ends_with(".log"));
    let plain = lower.iter().enumerate().all(|(n, word)| {
        Some(n) == path
            || logs(word)
            || around(word)
            || matches!(
                word.as_str(),
                "this" | "computer" | "computer's" | "system" | "system's" | "file" | "from" | "in"
            )
    });
    if is_log && plain {
        let path = path.map(|at| words[at].to_string()).unwrap_or_default();
        return Some(Ask::Live(Feed::Log { path }));
    }

    // "my agents", "what are my agents doing", "Claude Code sessions"
    let whose = |word: &String| matches!(word.as_str(), "claude" | "code" | "symbiont" | "coding");
    let who = |word: &String| match word.as_str() {
        "agent" | "agents" => true,
        "session" | "sessions" => lower.iter().any(|w| w == "claude"),
        _ => false,
    };
    let doing = |word: &String| {
        matches!(
            word.as_str(),
            "what" | "what's" | "are" | "is" | "doing" | "other" | "all" | "status" | "running"
        )
    };
    if lower.iter().any(who)
        && lower
            .iter()
            .all(|w| who(w) || whose(w) || doing(w) || around(w))
    {
        return Some(Ask::Live(Feed::Agents));
    }

    let mut repo = None;
    let mut asked = false;
    for (word, plain) in words.iter().zip(&lower) {
        match plain.as_str() {
            "issues" => asked = true,
            "new" | "newest" | "latest" | "recent" | "open" | "github" | "on" | "from" | "in"
            | "for" | "repo" | "repository" | "github's" => {}
            _ if around(plain) => {}
            _ if repo.is_none() => repo = Some(feeds::repository(word)?),
            _ => return None,
        }
    }
    let named = repo.is_some() || lower.iter().any(|w| w.starts_with("github"));
    (asked && named).then_some(match repo {
        Some(repo) => Ask::Live(Feed::Issues { repo }),
        None => Ask::WhichRepository,
    })
}

/// Whether `word` is a path as Windows writes it: "C:\\logs\\build.log".
fn on_a_drive(word: &str) -> bool {
    let bytes = word.as_bytes();
    bytes.len() > 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

/// The subject of a request for the canvas, to look for among the tools:
/// "put my recipes on the canvas" is about "recipes".
pub fn subject(text: &str) -> String {
    let clean = normal(&without_end(text));
    let mut words: Vec<&str> = clean.split(' ').collect();
    while words.len() > 1 && AROUND.contains(&words[0]) {
        words.remove(0);
    }
    words.join(" ")
}

/// What to put on the canvas, when it is something kept on this computer.
fn put(text: &str) -> Option<Ask> {
    let what = strip_start(
        text,
        &[
            "put up ",
            "put ",
            "show me ",
            "show ",
            "add ",
            "give me ",
            "open ",
            "start ",
            "make ",
            "pin ",
            "bring up ",
            "i want ",
            "i need ",
        ],
    )
    .trim();
    let started = what != text;
    if started
        && matches!(
            what,
            "that"
                | "this"
                | "it"
                | "your answer"
                | "your last answer"
                | "the last answer"
                | "that answer"
        )
    {
        return Some(Ask::Last);
    }
    let what = strip_start(what, &["a sheet with ", "a sheet of ", "a sheet about "]);
    for (names, make) in [
        (
            [
                "a list",
                "a new list",
                "a to-do list",
                "a todo list",
                "a checklist",
            ]
            .as_slice(),
            Ask::List as fn(String) -> Ask,
        ),
        (
            [
                "a note",
                "a new note",
                "notes",
                "some notes",
                "a notepad",
                "my notes",
            ]
            .as_slice(),
            Ask::Notes,
        ),
    ] {
        for name in names {
            let plain = what == *name || what == name.trim_start_matches("a ");
            let titled = [" called ", " named ", " for ", " titled "]
                .iter()
                .find_map(|by| what.strip_prefix(&format!("{name}{by}")));
            if plain {
                let title = if name.contains("list") {
                    "List"
                } else {
                    "Notes"
                };
                return Some(make(title.to_string()));
            }
            // "a list for the trip" names one; "a list of cheeses" is for
            // the brain to write.
            if let Some(title) = titled {
                return Some(make(capital(&cut(title, 60))));
            }
        }
    }
    let mut topics = Vec::new();
    for part in what.split(" and ").flat_map(|part| part.split(" with ")) {
        let part = strip_start(part.trim(), &["my ", "the ", "this ", "your ", "today's "]);
        let topic = match part {
            "computer"
            | "computer's load"
            | "system"
            | "system load"
            | "load"
            | "cpu"
            | "memory"
            | "processor"
            | "cpu use"
            | "memory use"
            | "how busy this computer is" => Topic::Computer,
            "day" | "calendar" | "schedule" | "agenda" | "meetings" | "appointments" | "events" => {
                Topic::Day
            }
            "reminders" | "timers" | "alarms" => Topic::Reminders,
            "watches" => Topic::Watches,
            "activity" | "activity log" | "what you did" | "what you did today" => Topic::Activity,
            _ => return None,
        };
        if !topics.contains(&topic) {
            topics.push(topic);
        }
    }
    (!topics.is_empty()).then_some(Ask::Show(topics))
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// A title for what was asked: the request without its opening words.
fn title_of(request: &str) -> String {
    let mut rest = request.trim();
    loop {
        let lower = rest.to_ascii_lowercase();
        let Some(start) = [
            "please ",
            "can you ",
            "could you ",
            "put up ",
            "put ",
            "show me ",
            "show ",
            "give me ",
            "write me ",
            "write ",
            "make me ",
            "make ",
            "create ",
            "draw up ",
            "a ",
            "an ",
            "the ",
            "compare ",
        ]
        .into_iter()
        .find(|start| lower.starts_with(start)) else {
            break;
        };
        // "Compare" says what the sheet is.
        if start == "compare " {
            break;
        }
        rest = rest[start.len()..].trim_start();
    }
    capital(&cut(if rest.is_empty() { request } else { rest }, 60))
}

#[cfg(test)]
mod tests {
    use super::super::surface::Shape;
    use super::*;

    fn chat(text: &str) -> Option<Ask> {
        understand(text, Place::default())
    }

    fn bar(text: &str) -> Option<Ask> {
        let place = Place {
            open: true,
            on_canvas: true,
            trying: false,
        };
        understand(text, place)
    }

    #[test]
    fn the_canvas_is_opened_and_kept_in_order_by_name() {
        for text in [
            "Open the canvas.",
            "canvas",
            "please show me the canvas",
            "Show my canvas!",
        ] {
            assert_eq!(chat(text), Some(Ask::Open), "{text}");
        }
        assert_eq!(chat("close the canvas"), Some(Ask::Close));
        assert_eq!(chat("tidy up the canvas"), Some(Ask::Tidy));
        assert_eq!(chat("tidy up"), None);
        assert_eq!(bar("tidy up"), Some(Ask::Tidy));
        assert_eq!(bar("roll it up"), Some(Ask::RollUp));
    }

    fn beside(text: &str) -> Option<Ask> {
        let place = Place {
            open: true,
            ..Place::default()
        };
        understand(text, place)
    }

    #[test]
    fn beside_the_open_canvas_the_chat_reads_the_same_requests() {
        for text in [
            "show eth price",
            "show me the bitcoin price in euros",
            "make me a card with my newest records",
            "track my water",
            "status lights for nas:22",
            "show the weather",
            "add the weather in Lisbon",
            "show my day",
            "show a timer",
            "show cpu and memory",
            "add a list for the trip",
            "add a world clock",
            "show my agents",
            "tidy the cards",
            "close this card",
            "make it bigger",
            "calmer colors",
            "bigger text",
        ] {
            let asked = beside(text);
            assert!(asked.is_some(), "{text}");
            assert_eq!(asked, bar(text), "{text}");
            if text != "status lights for nas:22" && !text.contains(" me a card") {
                assert_eq!(chat(text), None, "{text}");
            }
        }
    }

    #[test]
    fn beside_the_open_canvas_the_bot_keeps_what_is_its_own() {
        for text in [
            "weather",
            "what's the weather?",
            "eth price",
            "timer",
            "set a timer for ten minutes",
            "start a timer for 25 minutes",
            "put on some music",
            "put music on",
            "open spotify",
            "show my notes",
            "show me that",
            "add milk to my shopping list",
            "track my package",
            "make it brighter",
            "turn on the light",
            "undo",
            "dark",
            "show me how to bake bread",
            "make a plan for the garden",
        ] {
            assert_eq!(beside(text), None, "{text}");
        }
    }

    #[test]
    fn saying_where_does_not_send_a_card_to_the_brain() {
        for text in ["show eth price", "log my water", "eth price"] {
            let named = format!("{text} on the canvas");
            assert_eq!(chat(&named), Some(Ask::Item(text.into())), "{named}");
            assert_eq!(bar(&named), Some(Ask::Item(text.into())), "{named}");
        }
    }

    #[test]
    fn what_this_computer_knows_needs_no_brain() {
        assert_eq!(
            chat("put my day on the canvas"),
            Some(Ask::Show(vec![Topic::Day]))
        );
        assert_eq!(
            chat("Show me my calendar and the reminders on the canvas, please"),
            Some(Ask::Show(vec![Topic::Day, Topic::Reminders]))
        );
        assert_eq!(
            bar("show cpu and memory"),
            Some(Ask::Show(vec![Topic::Computer]))
        );
        assert_eq!(
            chat("start a list called groceries on the canvas"),
            Some(Ask::List("Groceries".into()))
        );
        assert_eq!(bar("a note"), Some(Ask::Notes("Notes".into())));
        assert_eq!(chat("put that on the canvas"), Some(Ask::Last));
    }

    #[test]
    fn other_requests_go_to_the_brain_with_a_title() {
        assert_eq!(
            chat("Plan the 2.0 release on the canvas."),
            Some(Ask::Write {
                request: "Plan the 2.0 release".into(),
                title: "Plan the 2.0 release".into(),
            })
        );
        match chat("show me a table of EU capitals on the canvas please") {
            Some(Ask::Write { title, request }) => {
                assert_eq!(title, "Table of EU capitals");
                assert_eq!(request, "show me a table of EU capitals");
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            chat("write a list of cheeses on the canvas"),
            Some(Ask::Write { .. })
        ));
    }

    #[test]
    fn a_chart_goes_on_the_canvas_that_is_open() {
        let text = "pie graph showing the two candidates for LA mayor vote tallies from 2026";
        assert_eq!(chat(text), None);
        let open = Place {
            open: true,
            ..Place::default()
        };
        for asked in [understand(text, open), bar(text)] {
            let Some(Ask::Write { title, request }) = asked else {
                panic!("{asked:?}");
            };
            assert_eq!(chart::named(&title), Some(Shape::Pie), "{title}");
            assert!(request.starts_with(text) && request.ends_with(chart::HINT));
        }
        let Some(Ask::Write { title, .. }) = understand("show that as a pie chart", open) else {
            panic!();
        };
        assert_eq!(chart::named(&title), Some(Shape::Pie), "{title}");
        assert_eq!(understand("what is a pie chart?", open), None);
        assert_eq!(understand("how are you", open), None);
    }

    #[test]
    fn ordinary_messages_are_left_alone() {
        for text in [
            "what is a canvas tent made of?",
            "how do I stretch a canvas",
            "make it darker",
            "show my day",
            "keep it",
            "",
        ] {
            assert_eq!(chat(text), None, "{text}");
        }
        for text in ["why is the sky blue?", "summarize the news"] {
            assert_eq!(bar(text), None, "{text}");
        }
    }

    #[test]
    fn looks_are_asked_for_kept_and_undone() {
        assert!(matches!(chat("make the canvas darker"), Some(Ask::Look(_))));
        assert!(matches!(bar("bigger text"), Some(Ask::Look(_))));
        assert_eq!(bar("hide the warnings"), Some(Ask::MustStay));
        let trying = Place {
            open: false,
            on_canvas: false,
            trying: true,
        };
        assert_eq!(understand("Keep it.", trying), Some(Ask::Keep));
        assert_eq!(understand("no", trying), Some(Ask::Undo));
        assert_eq!(understand("what time is it", trying), None);
        assert_eq!(bar("undo"), Some(Ask::Undo));
        assert_eq!(chat("reset the look of the canvas"), Some(Ask::ResetLook));
    }

    #[test]
    fn the_weather_and_issues_keep_themselves_up_to_date() {
        let weather = |place: &str| {
            Some(Ask::Live(Feed::Weather {
                place: place.to_string(),
            }))
        };
        let issues = |repo: &str| {
            Some(Ask::Live(Feed::Issues {
                repo: repo.to_string(),
            }))
        };
        assert_eq!(chat("show the weather on the canvas"), weather(""));
        assert_eq!(
            chat("What's the weather in Lisbon, Portugal on the canvas?"),
            weather("Lisbon, Portugal")
        );
        assert_eq!(bar("Weather in New York."), weather("New York"));
        assert_eq!(bar("weather forecast for Oslo today"), weather("Oslo"));
        assert_eq!(bar("what's the weather"), None);
        assert_eq!(chat("weather in Oslo"), None);
        assert_eq!(bar("new issues from Foo/bar.js"), issues("Foo/bar.js"));
        assert_eq!(
            chat("Put GitHub issues for https://github.com/a/b on the canvas."),
            issues("a/b")
        );
        assert_eq!(
            chat("show issues from a slash b on the canvas"),
            issues("a/b")
        );
        assert_eq!(bar("github issues"), Some(Ask::WhichRepository));
        let log = |path: &str| {
            Some(Ask::Live(Feed::Log {
                path: path.to_string(),
            }))
        };
        assert_eq!(chat("show me the system log on the canvas"), log(""));
        assert_eq!(bar("this computer's logs"), log(""));
        assert_eq!(bar("show ~/Build.log"), log("~/Build.log"));
        assert_eq!(bar("the log /var/log/syslog"), log("/var/log/syslog"));
        assert_eq!(bar("show ~/notes.md"), None);
        assert!(matches!(bar("activity log"), Some(Ask::Show(_))));
        for text in [
            "agents",
            "What are my agents doing?",
            "Claude Code sessions",
        ] {
            assert_eq!(bar(text), Some(Ask::Live(Feed::Agents)), "{text}");
        }
        assert_eq!(
            chat("show my agents on the canvas"),
            Some(Ask::Live(Feed::Agents))
        );
        assert_eq!(bar("sessions"), None);
        assert_eq!(bar("agents of change"), None);
        for text in [
            "compare three tents for rainy weather on the canvas",
            "explain the issues with nuclear power on the canvas",
            "weather proverbs on the canvas",
        ] {
            assert!(matches!(chat(text), Some(Ask::Write { .. })), "{text}");
        }
        assert_eq!(
            subject("Show me my recipes on the canvas, please"),
            "recipes"
        );
        assert_eq!(subject("cve feed"), "cve feed");
    }

    #[test]
    fn a_log_on_a_drive_is_found() {
        let place = Place {
            on_canvas: true,
            ..Place::default()
        };
        let path = r"C:\Users\Ann\build.log".to_string();
        assert_eq!(
            understand(r"show C:\Users\Ann\build.log", place),
            Some(Ask::Live(Feed::Log { path }))
        );
    }
}
