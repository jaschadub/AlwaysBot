//! What the user wants of their boards, from their words: "new board Work",
//! "switch to personal", "move this to work", and "… on my work board",
//! which says where something goes. Read on this computer.

use super::board::MAX_NAME;

/// The user's boards, and which one is open.
#[derive(Debug, Clone, Default)]
pub struct Boards {
    pub names: Vec<String>,
    pub open: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wish {
    Switch(String),
    /// Without a name it gets a number.
    New(String),
    Rename {
        board: String,
        to: String,
    },
    Remove(String),
    /// The sheet with this title, or the one in front.
    Move {
        sheet: Option<String>,
        to: String,
    },
    /// Say which there are.
    Which(Vec<String>),
    /// There is no board of this name.
    Missing(String),
}

impl Wish {
    /// What the bot says as it does this.
    pub fn line(&self) -> String {
        match self {
            Wish::Switch(name) => format!("Here is {name}."),
            Wish::New(name) if name.is_empty() => "A new board.".to_string(),
            Wish::New(name) => format!("A new board, {name}."),
            Wish::Rename { to, .. } => format!("Now it's {to}."),
            Wish::Remove(name) => {
                format!("{name} is gone. \u{201c}Bring it back\u{201d} undoes that.")
            }
            Wish::Move { to, .. } => format!("Moved to {to}."),
            Wish::Which(names) => match names.as_slice() {
                [only] => {
                    format!("Only {only}. Say \u{201c}new board\u{201d} and a name for another.")
                }
                [first @ .., last] => format!("You have {} and {last}.", first.join(", ")),
                [] => String::new(),
            },
            Wish::Missing(name) => format!(
                "There is no board called {name}. Say \u{201c}new board {name}\u{201d} to make it."
            ),
        }
    }
}

/// Words that do not belong in a name taken from the middle of a sentence.
const NOT_IN_A_NAME: &[&str] = &[
    "a", "an", "the", "of", "with", "for", "on", "in", "to", "from", "and", "or", "about", "this",
    "that", "it", "my", "is", "me", "showing",
];

fn is_board(word: &str) -> bool {
    matches!(word, "board" | "canvas")
}

/// The words as written, without the punctuation around them, and in small
/// letters.
fn words(text: &str) -> (Vec<&str>, Vec<String>) {
    let written: Vec<&str> = text
        .split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| {
                matches!(
                    c,
                    ',' | '.' | '!' | '?' | ':' | ';' | '"' | '\u{201c}' | '\u{201d}'
                )
            })
        })
        .filter(|w| !w.is_empty())
        .collect();
    let small = written.iter().map(|w| w.to_lowercase()).collect();
    (written, small)
}

fn without_the(words: &[String]) -> &[String] {
    match words {
        [first, rest @ ..] if matches!(first.as_str(), "the" | "my" | "our") => rest,
        _ => words,
    }
}

impl Boards {
    /// The board these words name, as it is written: "my work board",
    /// "Work", "this board". `said` is whether they have to say "board".
    fn named(&self, words: &[String], said: bool) -> Option<String> {
        let words = without_the(words);
        let (name, has) = match words {
            [name @ .., last] if is_board(last) => (name, true),
            _ => (words, false),
        };
        if name.is_empty() || (said && !has) {
            return None;
        }
        let name = name.join(" ");
        if has && matches!(name.as_str(), "this" | "current") {
            return self.names.get(self.open).cloned();
        }
        self.names
            .iter()
            .find(|there| there.to_lowercase() == name)
            .cloned()
    }

    /// The board `text` says something is to go on, and the text without
    /// it: "the weather on my work board".
    pub fn landing(&self, text: &str) -> Option<(String, String)> {
        let (_, small) = words(text);
        let at = small
            .iter()
            .rposition(|w| matches!(w.as_str(), "on" | "onto" | "to" | "in"))?;
        let board = self.named(&small[at + 1..], true)?;
        // Cut from the text as it was written.
        let rest: Vec<&str> = text
            .split_whitespace()
            .filter(|w| w.chars().any(|c| !c.is_ascii_punctuation()))
            .collect();
        let rest = rest.get(..at).filter(|rest| !rest.is_empty())?;
        Some((board, rest.join(" ")))
    }

    /// What `text` wants of the boards. `on_canvas` is set for the canvas's
    /// own box, where "board" can only be one of these; elsewhere the canvas
    /// has to be `open` or named.
    pub fn understand(&self, text: &str, on_canvas: bool, open: bool) -> Option<Wish> {
        let (mut written, mut small) = words(text);
        while small.first().is_some_and(|w| {
            matches!(
                w.as_str(),
                "please" | "can" | "could" | "would" | "you" | "hey"
            )
        }) {
            written.remove(0);
            small.remove(0);
        }
        if small.last().is_some_and(|w| w == "please") {
            written.pop();
            small.pop();
        }
        let says_canvas = small.iter().any(|w| w == "canvas" || w == "canvases");
        if small.is_empty() || !(on_canvas || open || says_canvas) {
            return None;
        }
        // A kanban board is something on a canvas board, also when one of
        // these happens to be called that.
        let turns = [
            "switch", "go", "back", "change", "take", "rename", "call", "remove", "delete", "get",
            "move", "send",
        ];
        if !turns.contains(&small[0].as_str()) && super::item::maker::kanban_asked(text).is_some() {
            return None;
        }
        let sure = on_canvas || says_canvas;
        self.which(&small)
            .or_else(|| self.rename(&written, &small))
            .or_else(|| self.remove(&written, &small))
            .or_else(|| self.move_one(&written, &small, sure))
            .or_else(|| self.switch(&written, &small, on_canvas, sure))
            .or_else(|| self.new_one(&written, &small, sure))
    }

    fn which(&self, small: &[String]) -> Option<Wish> {
        let about = small.iter().any(|w| w == "boards" || w == "canvases");
        let plain = small.iter().all(|w| {
            matches!(
                w.as_str(),
                "boards"
                    | "canvases"
                    | "which"
                    | "what"
                    | "list"
                    | "show"
                    | "me"
                    | "my"
                    | "the"
                    | "all"
                    | "are"
                    | "there"
                    | "do"
                    | "i"
                    | "have"
            )
        });
        (about && plain).then(|| Wish::Which(self.names.clone()))
    }

    fn rename(&self, written: &[&str], small: &[String]) -> Option<Wish> {
        let at = match small.first()?.as_str() {
            "rename" => small.iter().position(|w| is_board(w)).or_else(|| {
                // "rename work to office"
                small.iter().position(|w| w == "to")?.checked_sub(1)
            })?,
            "call" => small.iter().position(|w| is_board(w))?,
            _ => return None,
        };
        let which = &small[1..=at];
        let board = self
            .named(which, false)
            .or_else(|| (which.len() == 2 && which[0] == "the").then(|| self.current()))?;
        let mut to = at + 1;
        if small.get(to).is_some_and(|w| w == "to" || w == "as") {
            to += 1;
        }
        let to = written.get(to..).filter(|to| !to.is_empty())?.join(" ");
        Some(Wish::Rename {
            board,
            to: capital(&to),
        })
    }

    fn current(&self) -> String {
        self.names.get(self.open).cloned().unwrap_or_default()
    }

    fn remove(&self, written: &[&str], small: &[String]) -> Option<Wish> {
        let verb = match small {
            [a, b, c, ..] if a == "get" && b == "rid" && c == "of" => 3,
            [a, ..] if a == "remove" || a == "delete" => 1,
            _ => return None,
        };
        let rest = &small[verb..];
        if !rest.last().is_some_and(|w| is_board(w)) {
            return None;
        }
        match self.named(rest, true) {
            Some(name) => Some(Wish::Remove(name)),
            None => missing(&written[verb..], rest),
        }
    }

    fn move_one(&self, written: &[&str], small: &[String], sure: bool) -> Option<Wish> {
        if !matches!(small.first()?.as_str(), "move" | "send") {
            return None;
        }
        let at = small
            .iter()
            .rposition(|w| matches!(w.as_str(), "to" | "on" | "onto"))?;
        let what = small.get(1..at).filter(|what| !what.is_empty())?;
        let (to, says) = (&small[at + 1..], &written[at + 1..]);
        let to = match self.named(to, false) {
            Some(to) => to,
            None if sure || to.last().is_some_and(|w| w == "board") => return missing(says, to),
            None => return None,
        };
        let bare: Vec<&str> = what
            .iter()
            .map(String::as_str)
            .filter(|w| !matches!(*w, "sheet" | "one" | "card"))
            .collect();
        let sheet = match bare.as_slice() {
            [] | ["this" | "that" | "it" | "the"] => None,
            ["this" | "that" | "the" | "my", title @ ..] => Some(title.join(" ")),
            title => Some(title.join(" ")),
        };
        Some(Wish::Move { sheet, to })
    }

    fn switch(
        &self,
        written: &[&str],
        small: &[String],
        on_canvas: bool,
        sure: bool,
    ) -> Option<Wish> {
        let starts: &[(&[&str], bool)] = &[
            (&["switch", "back", "to"], true),
            (&["switch", "to"], true),
            (&["change", "to"], true),
            (&["go", "back", "to"], true),
            (&["go", "to"], true),
            (&["back", "to"], true),
            (&["take", "me", "to"], true),
            (&["show", "me"], false),
            (&["show"], false),
            (&["open"], false),
            (&["bring", "up"], false),
            (&[], false),
        ];
        let (start, turns) = starts.iter().find(|(start, _)| {
            small.iter().zip(*start).filter(|(a, b)| a == b).count() == start.len()
        })?;
        let rest = &small[start.len().min(small.len())..];
        // "open work" may be about anything; "switch to work" is not.
        let bare = *turns && (on_canvas || start[0] == "switch");
        if let Some(step) = self.step(rest) {
            return Some(Wish::Switch(step));
        }
        match self.named(rest, !bare) {
            Some(name) => Some(Wish::Switch(name)),
            None if *turns && sure => missing(&written[start.len()..], rest),
            None => None,
        }
    }

    /// "next board"
    fn step(&self, words: &[String]) -> Option<String> {
        let by = match without_the(words) {
            [step, board] if is_board(board) && step == "next" => 1,
            [step, board] if is_board(board) && (step == "previous" || step == "last") => {
                self.names.len().checked_sub(1)?
            }
            _ => return None,
        };
        let to = (self.open + by) % self.names.len().max(1);
        self.names.get(to).cloned()
    }

    fn new_one(&self, written: &[&str], small: &[String], sure: bool) -> Option<Wish> {
        let starts: &[&[&str]] = &[
            &["make", "me"],
            &["give", "me"],
            &["set", "up"],
            &["make"],
            &["add"],
            &["create"],
            &["start"],
            &["open"],
            &["i", "want"],
            &["i", "need"],
        ];
        let begins = |start: &&&[&str]| {
            small.len() >= start.len() && small.iter().zip(**start).all(|(a, b)| a == b)
        };
        let verb = starts.iter().find(begins).map_or(0, |start| start.len());
        let mut at = verb;
        let article = small
            .get(at)
            .is_some_and(|w| matches!(w.as_str(), "a" | "an" | "another"));
        let another = article && small[at] == "another";
        at += usize::from(article);
        let new = small.get(at).is_some_and(|w| w == "new");
        at += usize::from(new);
        let new = new || another;
        // In the chat, a board can be a thing for the kitchen.
        if !(new || (sure && verb > 0 && article && small[0] != "open")) {
            let called = small.iter().any(|w| w == "called" || w == "named");
            if !(verb > 0 && article && called) {
                return None;
            }
        }
        let board = at + small[at..].iter().position(|w| is_board(w))?;
        let (before, after) = (at..board, board + 1..small.len());
        let name = if !before.is_empty() {
            let odd = small[before.clone()]
                .iter()
                .any(|w| NOT_IN_A_NAME.contains(&w.as_str()));
            if odd || before.len() > 3 || !after.is_empty() {
                return None;
            }
            written[before].join(" ")
        } else {
            let mut from = after.start;
            let by = small
                .get(from)
                .is_some_and(|w| matches!(w.as_str(), "called" | "named" | "for" | "titled"));
            // "make a board of …" is no name.
            if !by && !after.is_empty() && NOT_IN_A_NAME.contains(&small[from].as_str()) {
                return None;
            }
            from += usize::from(by);
            if by && small.get(from).is_some_and(|w| w == "the" || w == "my") {
                from += 1;
            }
            written[from..].join(" ")
        };
        if name.chars().count() > MAX_NAME {
            return None;
        }
        Some(Wish::New(capital(&name)))
    }
}

/// Words that name a board there is not.
fn missing(written: &[&str], small: &[String]) -> Option<Wish> {
    let skip = small.len() - without_the(small).len();
    let end = small.len() - usize::from(small.last().is_some_and(|w| is_board(w)));
    let name = written.get(skip..end).filter(|name| !name.is_empty())?;
    let odd = small[skip..end]
        .iter()
        .any(|w| NOT_IN_A_NAME.contains(&w.as_str()));
    (!odd && name.len() <= 3).then(|| Wish::Missing(capital(&name.join(" "))))
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boards() -> Boards {
        Boards {
            names: ["Main", "Work", "Book club"].map(String::from).to_vec(),
            open: 0,
        }
    }

    fn typed(text: &str) -> Option<Wish> {
        boards().understand(text, true, true)
    }

    /// Said in the chat while the canvas is open.
    fn said(text: &str) -> Option<Wish> {
        boards().understand(text, false, true)
    }

    fn switch(name: &str) -> Option<Wish> {
        Some(Wish::Switch(name.to_string()))
    }

    fn new(name: &str) -> Option<Wish> {
        Some(Wish::New(name.to_string()))
    }

    #[test]
    fn switching() {
        for text in [
            "switch to work",
            "Switch to my work board.",
            "go to the Work board, please",
            "open my work canvas",
            "work board",
            "next board",
        ] {
            assert_eq!(typed(text), switch("Work"), "{text}");
        }
        assert_eq!(typed("show me the book club board"), switch("Book club"));
        assert_eq!(typed("previous board"), switch("Book club"));
        assert_eq!(said("switch to work"), switch("Work"));
        assert_eq!(said("can you open the work board"), switch("Work"));
        // Not about a board, or not surely.
        for text in ["go to work", "open work", "show me my work", "work"] {
            assert_eq!(said(text), None, "{text}");
        }
        assert_eq!(typed("open the canvas"), None);
        assert_eq!(typed("show the weather"), None);
        assert_eq!(typed("go back"), None);
        assert_eq!(
            typed("switch to the travel board"),
            Some(Wish::Missing("Travel".to_string()))
        );
        // With the canvas closed it has to be named.
        let closed = |text| boards().understand(text, false, false);
        assert_eq!(closed("switch to work"), None);
        assert_eq!(closed("open my work canvas"), switch("Work"));
    }

    #[test]
    fn new_boards() {
        for text in [
            "new board Travel",
            "new board called Travel",
            "make a travel board",
            "make me a new travel canvas",
            "add a board for travel",
            "Create a new board named travel!",
        ] {
            assert_eq!(typed(text), new("Travel"), "{text}");
        }
        assert_eq!(typed("new board"), new(""));
        assert_eq!(said("make me a new travel board"), new("Travel"));
        assert_eq!(said("create a board called Travel"), new("Travel"));
        assert_eq!(typed("a new board for the trip"), new("Trip"));
        for text in [
            "make me a mood board",
            "make a cutting board plan",
            "who is on the board",
        ] {
            assert_eq!(said(text), None, "{text}");
        }
        for text in [
            "make me a card for the canvas",
            "create a chart on the canvas",
            "make a board of directors overview",
            "start the canvas",
            "a list for the trip",
        ] {
            assert_eq!(typed(text), None, "{text}");
        }
    }

    #[test]
    fn renaming_removing_and_moving() {
        let rename = |board: &str, to: &str| {
            Some(Wish::Rename {
                board: board.to_string(),
                to: to.to_string(),
            })
        };
        assert_eq!(typed("rename this board to home"), rename("Main", "Home"));
        assert_eq!(typed("rename the board to home"), rename("Main", "Home"));
        assert_eq!(typed("call this canvas Home"), rename("Main", "Home"));
        assert_eq!(
            typed("rename book club to Reading"),
            rename("Book club", "Reading")
        );
        assert_eq!(
            typed("rename the work board office"),
            rename("Work", "Office")
        );

        let remove = |name: &str| Some(Wish::Remove(name.to_string()));
        assert_eq!(typed("delete the work board"), remove("Work"));
        assert_eq!(typed("remove this board"), remove("Main"));
        assert_eq!(typed("delete the canvas"), None);
        assert_eq!(typed("remove this from the canvas"), None);

        let moved = |sheet: Option<&str>, to: &str| {
            Some(Wish::Move {
                sheet: sheet.map(str::to_string),
                to: to.to_string(),
            })
        };
        assert_eq!(typed("move this to work"), moved(None, "Work"));
        assert_eq!(
            said("move this sheet to the work board"),
            moved(None, "Work")
        );
        assert_eq!(
            typed("send the weather to book club"),
            moved(Some("weather"), "Book club")
        );
        assert_eq!(said("move it to the left"), None);
        assert_eq!(said("send this to Dana"), None);

        assert!(matches!(
            typed("which boards do I have"),
            Some(Wish::Which(_))
        ));
        assert_eq!(
            Wish::Which(boards().names).line(),
            "You have Main, Work and Book club."
        );
    }

    #[test]
    fn where_something_goes() {
        let landing = |text| boards().landing(text);
        let to = |board: &str, rest: &str| Some((board.to_string(), rest.to_string()));
        assert_eq!(
            landing("Weather in São Paulo, on my work board."),
            to("Work", "Weather in São Paulo,")
        );
        assert_eq!(
            landing("put that on the book club canvas"),
            to("Book club", "put that")
        );
        assert_eq!(
            landing("a list for Oslo on this board"),
            to("Main", "a list for Oslo")
        );
        assert_eq!(landing("put that on the canvas"), None);
        assert_eq!(landing("weather in Work"), None);
        assert_eq!(landing("on my work board"), None);
    }
}
