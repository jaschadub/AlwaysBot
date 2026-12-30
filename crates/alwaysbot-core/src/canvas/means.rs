//! What pressing Enter would do with the words typed on the canvas, said
//! before it happens: what is made or changed, where its contents come
//! from, and whether a brain is asked.

use serde::Serialize;

use super::ask::Ask;
use super::feeds::Feed;
use super::item::{Item, Source};

/// Who answers when a brain is asked.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Brain {
    /// What the user calls the bot.
    pub bot: String,
    /// Such as "claude-code".
    pub by: String,
    /// It is not on this computer.
    pub away: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Means {
    /// "Makes a card."
    pub does: String,
    /// "From Kraken. No brain is asked."
    pub how: String,
    /// The words leave this computer for it.
    pub away: bool,
    /// The words go to the bot, as if typed in its chat.
    pub talks: bool,
}

impl Means {
    fn new(does: impl Into<String>, how: impl Into<String>) -> Self {
        Means {
            does: does.into(),
            how: how.into(),
            ..Means::default()
        }
    }
}

impl Brain {
    fn asked(&self, does: impl Into<String>, verb: &str) -> Means {
        let how = match self.away {
            true => format!("{} {verb}, so your words leave this computer.", self.by),
            false => format!("{} {verb}, on this computer.", self.by),
        };
        Means {
            away: self.away,
            ..Means::new(does, how)
        }
    }

    /// Anything the canvas does not do itself.
    pub fn talk(&self) -> Means {
        Means {
            talks: true,
            ..self.asked(format!("Asks {}.", self.bot), "answers")
        }
    }

    /// A change that only the brain can work out.
    pub fn changes(&self, title: &str) -> Means {
        self.asked(format!("Changes {title}."), "works out how")
    }
}

fn card(item: &Item) -> Means {
    let how = match &item.source {
        Source::Mine { .. } => "What you put on it stays on this computer.".to_string(),
        Source::Checks { .. } => "This computer does the checking.".to_string(),
        Source::Nothing {} | Source::Sample { .. } => "No brain is asked.".to_string(),
        source => format!("From {}. No brain is asked.", source.who()),
    };
    Means::new("Makes a card.", how)
}

/// What `ask` comes to. `item` is the card that needs no designing, and
/// `front` the title of the sheet it would change.
pub fn of(ask: &Ask, item: Option<&Item>, front: Option<&str>, brain: &Brain) -> Means {
    let front = front.unwrap_or("the card in front");
    match ask {
        Ask::Item(_) => match item {
            Some(item) => card(item),
            None => brain.asked("Designs a card.", "works out how"),
        },
        Ask::Monitor(monitor) => {
            let mut means = card(&monitor.item());
            means.does = "Keeps an eye on it, on a card.".to_string();
            means
        }
        Ask::Live(feed) => {
            let how = match feed {
                Feed::Timer
                | Feed::Controls
                | Feed::Clips
                | Feed::Clock { .. }
                | Feed::Music { .. }
                | Feed::Agents
                | Feed::Log { .. } => "It stays on this computer.".to_string(),
                feed => format!("From {}. No brain is asked.", feed.source()),
            };
            Means::new("Makes a card.", how)
        }
        Ask::Show(_) => Means::new("Makes a card.", "It stays on this computer."),
        Ask::Notes(_) => Means::new("Makes an empty note.", "It is yours alone."),
        Ask::List(_) => Means::new("Makes an empty list.", "It is yours alone."),
        Ask::Last => Means::new("Puts the last answer on a card.", ""),
        Ask::Write { .. } => brain.asked("Writes a card.", "writes it"),
        Ask::Shape(_) => Means::new(format!("Changes {front}."), "You can change it back."),
        Ask::Look(wish) => {
            let what = if wish.this_sheet { front } else { "the canvas" };
            Means::new(
                format!("Changes how {what} looks: {}.", wish.words.join(", ")),
                "You can change it back.",
            )
        }
        Ask::Arrange(arrange) => {
            let (verb, how) = arrange.how.words();
            let what = if arrange.all { "every card" } else { front };
            Means::new(format!("{verb} {what} {how}."), "")
        }
        Ask::On(board, ask) => {
            let mut means = of(ask, item, Some(front), brain);
            means.does = format!("{} on {board}.", means.does.trim_end_matches('.'));
            means
        }
        Ask::To(_, title, ask) => of(ask, item, Some(title), brain),
        Ask::WhichRepository | Ask::WhichBuilds => Means::new(
            "Say which repository, like \u{201c}from owner/name\u{201d}.",
            "",
        ),
        Ask::MustStay => Means::new(ask.line(), ""),
        Ask::Tidy => Means::new("Lays the cards side by side.", ""),
        Ask::Keep => Means::new("Keeps the change.", ""),
        Ask::Undo => Means::new("Takes the last change back.", ""),
        Ask::ResetLook => Means::new("Puts the look back to how it came.", ""),
        Ask::BringBack => Means::new("Brings back what was closed last.", ""),
        Ask::CloseSheet => Means::new(format!("Closes {front}."), "It can be brought back."),
        Ask::RollUp => Means::new(format!("Rolls up {front}."), ""),
        Ask::RollUpAll => Means::new("Rolls up every card.", ""),
        Ask::Open | Ask::Close => Means::new(ask.line(), ""),
        Ask::Board(_) => Means::new("Changes your boards.", ""),
    }
}

#[cfg(test)]
mod tests {
    use super::super::ask::{understand, Place};
    use super::super::item::maker;
    use super::*;

    #[test]
    fn it_says_what_enter_does_and_where_words_go() {
        let brain = Brain {
            bot: "Buddy".into(),
            by: "claude-code".into(),
            away: true,
        };
        let place = Place {
            on_canvas: true,
            open: true,
            trying: false,
        };
        let read = |text: &str| {
            let Some(ask) = understand(text, place) else {
                return brain.talk();
            };
            let item = maker::quick(text);
            of(&ask, item.as_ref(), Some("Ethereum price"), &brain)
        };
        let eth = read("show eth price");
        assert_eq!(eth.does, "Makes a card.");
        assert_eq!(eth.how, "From Kraken. No brain is asked.");
        assert!(!eth.away && !eth.talks);
        let talk = read("why is the sky blue");
        assert_eq!(talk.does, "Asks Buddy.");
        assert_eq!(
            talk.how,
            "claude-code answers, so your words leave this computer."
        );
        assert!(talk.away && talk.talks);
        assert_eq!(read("make it bigger").does, "Makes Ethereum price bigger.");
        assert_eq!(
            read("make this card blue").does,
            "Changes how Ethereum price looks: blue."
        );
        assert!(read("make me a card with my newest records").away);
        assert_eq!(read("my day").how, "It stays on this computer.");
    }
}
