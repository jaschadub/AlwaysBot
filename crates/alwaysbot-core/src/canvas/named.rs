//! Finds which card somebody means by its name: "make the bitcoin card
//! bigger" is about the card "Bitcoin price".

use super::arrange;
use super::ask::{understand, Ask, Place};

/// Too common to name a card.
const EMPTY: &[&str] = &[
    "a", "an", "and", "at", "for", "from", "in", "my", "of", "on", "the", "this", "that", "to",
    "with", "card", "cards", "sheet", "sheets", "it", "all", "other", "last", "new",
];

fn plain(word: &str) -> String {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
    let word = word.to_lowercase();
    match word.strip_suffix("'s").or(word.strip_suffix("\u{2019}s")) {
        Some(word) => word.to_string(),
        None => word,
    }
}

/// Which of `titles` the words name, and the words with "this card" in its
/// place. Without `loose` they have to say "card", so that "close the
/// garage" is not about the canvas. Of two that fit equally, the first.
pub fn find<'a>(
    text: &str,
    titles: impl IntoIterator<Item = &'a str>,
    loose: bool,
) -> Option<(usize, String)> {
    let said: Vec<&str> = text.split_whitespace().collect();
    let words: Vec<String> = said.iter().map(|word| plain(word)).collect();
    let is_card = |at: usize| matches!(words.get(at).map(String::as_str), Some("card" | "sheet"));
    let mut best: Option<(usize, usize, usize, usize)> = None;
    for (n, title) in titles.into_iter().enumerate() {
        let title: Vec<String> = title.split_whitespace().map(plain).collect();
        for from in 0..words.len() {
            let run = words[from..]
                .iter()
                .take_while(|word| title.contains(word) && !word.is_empty())
                .count();
            let run = words[from..from + run]
                .iter()
                .rposition(|word| !EMPTY.contains(&word.as_str()))
                .map_or(0, |last| last + 1);
            if run == 0 || EMPTY.contains(&words[from].as_str()) {
                continue;
            }
            let the = from > 0 && matches!(words[from - 1].as_str(), "the" | "my");
            let card = is_card(from + run);
            if !card && !(loose && the) {
                continue;
            }
            if best.is_none_or(|(_, _, _, most)| run > most) {
                let start = if the { from - 1 } else { from };
                best = Some((n, start, from + run + usize::from(card), run));
            }
        }
    }
    let (n, start, end, _) = best?;
    let rest = [&said[..start], &["this", "card"], &said[end..]].concat();
    Some((n, rest.join(" ")))
}

/// What the words, about "this card", do to it when no brain and no item is
/// needed for it: its size, its place, its look, or closing it.
pub fn does(rest: &str) -> Option<Ask> {
    let place = Place {
        on_canvas: true,
        open: true,
        trying: false,
    };
    let plain = rest.trim().trim_end_matches(['.', '!']).to_lowercase();
    if let Some(arrange) = arrange::understand(&plain) {
        return Some(Ask::Arrange(arrange));
    }
    understand(rest, place).filter(|ask| match ask {
        Ask::Look(wish) => wish.this_sheet,
        Ask::Arrange(arrange) => !arrange.all,
        Ask::CloseSheet | Ask::RollUp => true,
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::super::arrange::How;
    use super::*;

    const TITLES: &[&str] = &[
        "Bitcoin price",
        "Ethereum price",
        "Weather in Paris, France",
        "Timer",
    ];

    fn found(text: &str, loose: bool) -> Option<(usize, String)> {
        find(text, TITLES.iter().copied(), loose)
    }

    #[test]
    fn a_card_is_found_by_a_part_of_its_name() {
        let is = |n: usize, rest: &str| Some((n, rest.to_string()));
        assert_eq!(
            found("make the bitcoin card bigger", false),
            is(0, "make this card bigger")
        );
        assert_eq!(
            found("Show the Ethereum price card in euros", false),
            is(1, "Show this card in euros")
        );
        assert_eq!(
            found("close the weather card", false),
            is(2, "close this card")
        );
        assert_eq!(found("pin the timer", true), is(3, "pin this card"));
        // Two are called that: the one in front.
        assert_eq!(
            found("make the price card blue", false),
            is(0, "make this card blue")
        );
    }

    #[test]
    fn other_words_name_no_card() {
        assert_eq!(found("close the timer", false), None);
        assert_eq!(found("how is the weather in paris", false), None);
        assert_eq!(found("make the card bigger", true), None);
        assert_eq!(found("bitcoin in euros", true), None);
        assert_eq!(found("the in card", true), None);
        assert_eq!(found("", true), None);
    }

    #[test]
    fn what_is_done_to_it_is_plain() {
        let how = |rest: &str| match does(rest) {
            Some(Ask::Arrange(arrange)) => Some(arrange.how),
            _ => None,
        };
        assert_eq!(how("make this card bigger"), Some(How::Bigger));
        assert_eq!(how("move this card to the left"), Some(How::Left));
        assert_eq!(does("close this card"), Some(Ask::CloseSheet));
        assert!(matches!(does("make this card blue"), Some(Ask::Look(_))));
        assert_eq!(does("what is on this card"), None);
        assert_eq!(does("show this card in euros"), None);
    }
}
