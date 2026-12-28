//! The music card: the song a player on this computer plays, with its
//! buttons, and keeping a song, album or artist in the user's notes. The
//! desktop app reads and steers the player itself; no brain and no account
//! is involved, and what plays is never given to a brain from here.

use serde::{Deserialize, Serialize};

use super::feeds::{capital, Feed, Fetched};
use super::surface::Slot;

const MAX_TEXT: usize = 120;
const MAX_ADDRESS: usize = 2048;
/// Players offered on one card.
pub const MAX_PLAYERS: usize = 6;
/// How far the player's place in the song may be from where it should be
/// by now, in seconds, before the card is drawn again.
const DRIFT: i64 = 3;

/// Players that are asked for by name; each is part of its name on the
/// session bus.
const PLAYERS: &[&str] = &[
    "spotify",
    "tidal",
    "rhythmbox",
    "strawberry",
    "clementine",
    "elisa",
    "lollypop",
    "amberol",
    "cider",
    "audacious",
    "cmus",
    "deezer",
    "feishin",
    "mpd",
    "musikcube",
    "plexamp",
    "qobuz",
    "quodlibet",
    "supersonic",
    "tauon",
    "vlc",
    "mpv",
];

/// What plays. Without a title nothing does.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    /// The player as people call it, such as "Spotify", or empty.
    pub player: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// The cover's address, or empty.
    pub cover: String,
    /// The song's page, or empty.
    pub link: String,
    pub playing: bool,
    /// Whether the player has a song before and after this one.
    pub previous: bool,
    pub next: bool,
    /// The programs with music now, when there are several to pick from.
    pub players: Vec<Choice>,
    /// Seconds into the song at the time `at`, and its length; 0 when the
    /// player does not say.
    pub position: i64,
    pub length: i64,
    pub at: i64,
}

/// A player to pick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    /// Its program, as [`Feed::Music`] names it.
    pub program: String,
    pub name: String,
    /// It is the one on the card.
    pub shown: bool,
}

/// What of the song that plays goes into the notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Song,
    Album,
    Artist,
}

impl Part {
    pub fn name(self) -> &'static str {
        match self {
            Part::Song => "song",
            Part::Album => "album",
            Part::Artist => "artist",
        }
    }
}

impl Card {
    pub fn check(&self) -> Result<(), &'static str> {
        let words = [&self.player, &self.title, &self.artist, &self.album];
        if words.iter().any(|text| text.chars().count() > MAX_TEXT) {
            return Err("a text of the music card is too long");
        }
        let long = |text: &String| text.chars().count() > MAX_TEXT;
        if self.players.len() > MAX_PLAYERS
            || self
                .players
                .iter()
                .any(|p| long(&p.program) || long(&p.name))
        {
            return Err("the music card has too many players");
        }
        if self.cover.len() > MAX_ADDRESS || self.link.len() > MAX_ADDRESS {
            return Err("an address of the music card is too long");
        }
        if self.position < 0 || self.length < 0 {
            return Err("a time of the music card is out of range");
        }
        Ok(())
    }

    /// Whether this is what `before` shows by now anyway.
    pub fn follows(&self, before: &Card) -> bool {
        let since = if before.playing {
            self.at - before.at
        } else {
            0
        };
        let expected = before.position + since;
        let same = Card {
            position: before.position,
            at: before.at,
            ..self.clone()
        };
        same == *before && (self.position - expected).abs() <= DRIFT
    }

    pub(super) fn lines(&self) -> Vec<String> {
        if self.title.is_empty() {
            return vec!["Nothing is playing.".to_string()];
        }
        let mut line = self.title.clone();
        if !self.artist.is_empty() {
            line.push_str(&format!(" by {}", self.artist));
        }
        if !self.album.is_empty() {
            line.push_str(&format!(", from {}", self.album));
        }
        vec![line]
    }

    /// The line for the notes, or why there is none.
    pub fn note(&self, part: Part) -> Result<String, String> {
        if self.title.is_empty() {
            return Err("Nothing is playing.".to_string());
        }
        let missing = || format!("The player does not say the {}.", part.name());
        let by = match self.artist.as_str() {
            "" => String::new(),
            artist => format!(" by {artist}"),
        };
        let kept = match part {
            Part::Song => {
                let from = match self.album.as_str() {
                    "" => String::new(),
                    album => format!(", from {album}"),
                };
                // The address is the song's, so only the song gets it.
                let link = match self.link.as_str() {
                    "" => String::new(),
                    link => format!(" <{link}>"),
                };
                format!("{}{by}{from}{link}", self.title)
            }
            Part::Album if self.album.is_empty() => return Err(missing()),
            Part::Album => format!("{}{by}", self.album),
            Part::Artist if self.artist.is_empty() => return Err(missing()),
            Part::Artist => self.artist.clone(),
        };
        Ok(format!("{}: {kept}", capital(part.name())))
    }

    pub fn fetched(self) -> Fetched {
        Fetched {
            title: None,
            items: vec![("Music".to_string(), Slot::Music { card: self })],
        }
    }
}

/// A player's program as people call it.
pub fn player_name(program: &str) -> String {
    match program {
        "vlc" | "mpd" => program.to_uppercase(),
        "mpv" | "cmus" | "musikcube" => program.to_string(),
        _ => capital(program),
    }
}

/// A web address that can stand in a note, or nothing.
pub fn plain_link(address: &str) -> String {
    let plain = address.len() <= MAX_ADDRESS
        && address.starts_with("https://")
        && !address
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>'));
    if plain {
        address.to_string()
    } else {
        String::new()
    }
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('\u{2019}', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

fn named(words: &[String]) -> Option<&'static str> {
    PLAYERS
        .iter()
        .copied()
        .find(|player| words.iter().any(|word| word == player))
}

/// The music card a wish for an item is about: "a card that controls
/// Spotify". An item only shows data, and this is what can steer a player.
pub fn wished(wish: &str) -> Option<Feed> {
    let words = words(wish);
    let steers = words.iter().any(|word| {
        matches!(
            word.as_str(),
            "control"
                | "controls"
                | "controller"
                | "controlling"
                | "play"
                | "plays"
                | "pause"
                | "skip"
                | "player"
                | "playing"
                | "remote"
        )
    });
    let player = named(&words);
    let about = player.is_some() || words.iter().any(|w| matches!(w.as_str(), "music" | "song"));
    (steers && about)
        .then(|| card(player))
        .or_else(|| asked(wish))
}

/// The music card asked for by name on the canvas: "Spotify", "music
/// player", "what's playing".
pub fn asked(text: &str) -> Option<Feed> {
    let words = words(text);
    // "Pause the music" is for the player, not for the canvas.
    if matches!(
        words.first()?.as_str(),
        "play" | "pause" | "skip" | "next" | "previous" | "resume" | "stop"
    ) {
        return None;
    }
    let player = named(&words);
    let has = |word: &str| words.iter().any(|w| w == word);
    let about = player.is_some() || has("music") || has("playing") || has("player");
    let around = |word: &String| {
        matches!(
            word.as_str(),
            "a" | "an"
                | "the"
                | "my"
                | "me"
                | "i"
                | "please"
                | "can"
                | "you"
                | "want"
                | "show"
                | "put"
                | "up"
                | "add"
                | "open"
                | "make"
                | "card"
                | "sheet"
                | "widget"
                | "panel"
                | "for"
                | "of"
                | "to"
                | "with"
                | "and"
                | "on"
                | "that"
                | "what"
                | "what's"
                | "is"
                | "now"
                | "currently"
                | "music"
                | "playing"
                | "player"
                | "song"
                | "control"
                | "controls"
                | "buttons"
        ) || Some(word.as_str()) == player
    };
    (about && words.iter().all(around)).then(|| card(player))
}

fn card(player: Option<&str>) -> Feed {
    Feed::Music {
        player: player.unwrap_or_default().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> Card {
        Card {
            player: "Spotify".into(),
            title: "Blue in Green".into(),
            artist: "Miles Davis".into(),
            album: "Kind of Blue".into(),
            link: "https://open.spotify.com/track/1".into(),
            playing: true,
            position: 30,
            length: 337,
            at: 1000,
            ..Card::default()
        }
    }

    #[test]
    fn a_card_to_control_a_player_is_the_music_card() {
        let music = |player: &str| {
            Some(Feed::Music {
                player: player.into(),
            })
        };
        for wish in [
            "make me a card to control Spotify",
            "card that controls spotify with volume and playlists",
            "a widget with play and pause for Spotify",
            "make a spotify card",
        ] {
            assert_eq!(wished(wish), music("spotify"), "{wish}");
        }
        assert_eq!(wished("build me a music player card"), music(""));
        assert_eq!(wished("make a card with my five newest records"), None);
        assert_eq!(
            wished("make a card with my top spotify songs of 2026"),
            None
        );
        for text in ["Spotify", "my spotify controls", "put Spotify up"] {
            assert_eq!(asked(text), music("spotify"), "{text}");
        }
        for text in ["music", "what's playing", "now playing", "music player"] {
            assert_eq!(asked(text), music(""), "{text}");
        }
        for text in ["pause the music", "next song", "a playlist for the trip"] {
            assert_eq!(asked(text), None, "{text}");
        }
    }

    #[test]
    fn a_note_says_what_was_kept() {
        let card = song();
        assert_eq!(
            card.note(Part::Song).unwrap(),
            "Song: Blue in Green by Miles Davis, from Kind of Blue <https://open.spotify.com/track/1>"
        );
        assert_eq!(
            card.note(Part::Album).unwrap(),
            "Album: Kind of Blue by Miles Davis"
        );
        assert_eq!(card.note(Part::Artist).unwrap(), "Artist: Miles Davis");
        let bare = Card {
            album: String::new(),
            ..song()
        };
        assert!(bare.note(Part::Album).unwrap_err().contains("album"));
        assert!(Card::default().note(Part::Song).is_err());
        assert_eq!(plain_link("https://a.example/x> [y"), "");
        assert_eq!(plain_link("javascript:alert(1)"), "");
    }

    #[test]
    fn a_song_that_goes_on_is_not_drawn_again() {
        let before = song();
        let later = |position, at| Card {
            position,
            at,
            ..song()
        };
        assert!(later(40, 1010).follows(&before));
        // The user went back in the song, or it is another one.
        assert!(!later(5, 1010).follows(&before));
        assert!(!Card {
            title: "So What".into(),
            ..later(40, 1010)
        }
        .follows(&before));
        assert!(!Card {
            playing: false,
            ..later(40, 1010)
        }
        .follows(&before));
    }
}
