//! Another size, place or form for the sheets, from the user's words:
//! "make it bigger", "move it to the left", "make them all small". Read on
//! this computer; the whole message has to be such a request.

use super::layout::{self, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Bigger,
    Smaller,
    Wider,
    Narrower,
    Taller,
    Shorter,
    Left,
    Right,
    Top,
    Bottom,
    Middle,
    Pin,
    Unpin,
    /// Its small form, with the one thing to know on it.
    Small,
    /// All of it.
    Open,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrange {
    pub how: How,
    /// Every sheet on the board, not only the one in front.
    pub all: bool,
}

/// Bigger or smaller by this much.
const STEP: f64 = 1.25;

impl How {
    /// What it does to a sheet, for "Makes … bigger."
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            How::Bigger => ("Makes", "bigger"),
            How::Smaller => ("Makes", "smaller"),
            How::Wider => ("Makes", "wider"),
            How::Narrower => ("Makes", "narrower"),
            How::Taller => ("Makes", "taller"),
            How::Shorter => ("Makes", "shorter"),
            How::Left => ("Moves", "to the left"),
            How::Right => ("Moves", "to the right"),
            How::Top => ("Moves", "to the top"),
            How::Bottom => ("Moves", "to the bottom"),
            How::Middle => ("Moves", "to the middle"),
            How::Pin => ("Keeps", "in front and in place"),
            How::Unpin => ("Lets", "move again"),
            How::Small => ("Shows", "small"),
            How::Open => ("Opens", "in full"),
        }
    }

    /// Whether every sheet can have it at once.
    fn for_all(self) -> bool {
        matches!(self, How::Small | How::Open | How::Pin | How::Unpin)
    }

    /// `place` with this done to it. None for what is no matter of its place.
    pub fn moved(self, place: Rect, room: Rect) -> Option<Rect> {
        let (mut w, mut h) = (place.w, place.h);
        if matches!(self, How::Bigger | How::Wider) {
            w *= STEP;
        }
        if matches!(self, How::Bigger | How::Taller) {
            h *= STEP;
        }
        if matches!(self, How::Smaller | How::Narrower) {
            w /= STEP;
        }
        if matches!(self, How::Smaller | How::Shorter) {
            h /= STEP;
        }
        let edge = layout::GAP;
        let (mut x, mut y) = (place.x, place.y);
        match self {
            How::Left => x = room.x + edge,
            How::Right => x = room.x + room.w - w - edge,
            How::Top => y = room.y + edge,
            How::Bottom => y = room.y + room.h - h - edge,
            How::Middle => {
                x = room.x + (room.w - w) / 2.0;
                y = room.y + (room.h - h) / 2.0;
            }
            How::Pin | How::Unpin | How::Small | How::Open => return None,
            _ => {}
        }
        let sized = layout::clamp(Rect::new(x, y, w, h), room);
        Some(layout::within(sized, room))
    }
}

/// Words in between that change nothing.
const AROUND: &[&str] = &[
    "please", "a", "bit", "little", "much", "lot", "the", "can", "could", "you", "now", "up",
];

/// Reads `text`, in small letters and without punctuation.
pub fn understand(text: &str) -> Option<Arrange> {
    let words: Vec<&str> = text
        .split(' ')
        .filter(|word| !word.is_empty() && !AROUND.contains(word))
        .collect();
    let (verb, rest) = match words.split_first()? {
        (verb @ (&"make" | &"move" | &"put" | &"show" | &"keep" | &"pin" | &"unpin"), rest) => {
            (*verb, rest)
        }
        (verb @ (&"fold" | &"unfold" | &"open" | &"shrink" | &"enlarge"), rest) => (*verb, rest),
        _ => return None,
    };
    let (all, rest) = match rest {
        ["them" | "these", "all", rest @ ..]
        | ["all", "cards" | "sheets" | "of", rest @ ..]
        | ["every", "card" | "sheet", rest @ ..]
        | ["everything", rest @ ..] => {
            // "All of the cards", "all of them".
            let rest = match rest {
                ["cards" | "sheets" | "them", rest @ ..] => rest,
                _ => rest,
            };
            (true, rest)
        }
        ["it" | "this" | "that", "card" | "sheet" | "one", rest @ ..]
        | ["it" | "this" | "that" | "card" | "sheet", rest @ ..] => (false, rest),
        _ => return None,
    };
    let how = match (verb, rest) {
        ("make", ["bigger" | "larger"]) | ("enlarge", []) => How::Bigger,
        ("make", ["smaller"]) | ("shrink", []) => How::Smaller,
        ("make", ["wider"]) => How::Wider,
        ("make", ["narrower"]) => How::Narrower,
        ("make", ["taller" | "higher" | "longer"]) => How::Taller,
        ("make", ["shorter" | "lower"]) => How::Shorter,
        ("make" | "show" | "keep", ["small" | "tiny" | "compact"]) | ("fold", [] | ["away"]) => {
            How::Small
        }
        ("make" | "show", ["big" | "large" | "full" | "whole"] | ["in", "full"])
        | ("unfold" | "open", []) => How::Open,
        ("pin", []) if !words.contains(&"that") => How::Pin,
        ("keep", ["in", "front"] | ["there"] | ["in", "place"]) => How::Pin,
        ("unpin", []) => How::Unpin,
        ("move" | "put", [side] | ["to" | "on" | "at" | "in", side]) => match *side {
            "left" => How::Left,
            "right" => How::Right,
            "top" => How::Top,
            "bottom" => How::Bottom,
            "middle" | "center" => How::Middle,
            _ => return None,
        },
        _ => return None,
    };
    (!all || how.for_all()).then_some(Arrange { how, all })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_places_are_asked_for_in_words() {
        let one = |how| Some(Arrange { how, all: false });
        let every = |how| Some(Arrange { how, all: true });
        for (text, wanted) in [
            ("make it bigger", one(How::Bigger)),
            ("please make this card a bit smaller", one(How::Smaller)),
            ("make this one wider", one(How::Wider)),
            ("move it to the left", one(How::Left)),
            ("put this card in the middle", one(How::Middle)),
            ("pin it", one(How::Pin)),
            ("pin this card", one(How::Pin)),
            ("show it small", one(How::Small)),
            ("make it small", one(How::Small)),
            ("make them all small", every(How::Small)),
            ("fold all the cards", every(How::Small)),
            ("make all of the cards small", every(How::Small)),
            ("open this card", one(How::Open)),
            ("make it", None),
            ("make them bigger", None),
            ("move everything to the left", None),
            ("make this small talk", None),
            ("open it on github", None),
            ("make it a table", None),
            ("bigger", None),
        ] {
            assert_eq!(understand(text), wanted, "{text}");
        }
    }

    #[test]
    fn a_sheet_stays_in_the_room() {
        let room = Rect::new(0.0, 0.0, 1000.0, 600.0);
        let place = Rect::new(700.0, 300.0, 280.0, 280.0);
        let big = How::Bigger.moved(place, room).unwrap();
        assert_eq!((big.w, big.h), (350.0, 350.0));
        assert!(big.x + big.w <= 1000.0 && big.y + big.h <= 600.0);
        assert_eq!(How::Left.moved(place, room).unwrap().x, layout::GAP);
        let least = Rect::new(0.0, 0.0, 240.0, 120.0);
        assert_eq!(How::Smaller.moved(least, room), Some(least));
        assert_eq!(How::Small.moved(place, room), None);
    }
}
