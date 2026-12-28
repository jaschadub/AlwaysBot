//! The music card (`alwaysbot_core::canvas::music`): reads the player on
//! this computer over MPRIS, as the line under the pet's chat does, sends
//! it the card's buttons and keeps songs in the user's notes.

use alwaysbot_audio::media::Ignore;
use alwaysbot_audio::player::{self, Control};
use alwaysbot_core::canvas::music::{self, Card, Choice, Part};

use super::*;

const LINUX_ONLY: &str = "I can only see and steer music on Linux for now.";

/// What the player called `name` plays, or any when it is empty.
pub(super) fn read(name: &str) -> Result<Card, Trouble> {
    if cfg!(not(target_os = "linux")) {
        return Err(LINUX_ONLY.to_string().into());
    }
    let nothing = Card {
        player: match name {
            "" => String::new(),
            name => music::player_name(name),
        },
        at: now(),
        ..Card::default()
    };
    let mut players = players();
    let Some(at) = players.iter().position(|song| is_called(song, name)) else {
        return Ok(Card {
            players: choices(&players, None),
            ..nothing
        });
    };
    let players_to_pick = choices(&players, Some(&players[at].program));
    let song = players.swap_remove(at);
    let details = player::details(&song.bus);
    let short = |text: String| text.chars().take(120).collect();
    Ok(Card {
        player: short(music::player_name(&song.program)),
        title: song.title,
        artist: song.artist,
        album: details.album,
        cover: Some(details.cover)
            .filter(|cover| alwaysbot_core::pictures::source(cover).is_ok())
            .unwrap_or_default(),
        link: music::plain_link(&details.link),
        playing: song.playing,
        previous: details.previous,
        next: details.next,
        players: players_to_pick,
        position: details.position,
        length: details.length,
        at: now(),
    })
}

/// The players with music, those that play first.
fn players() -> Vec<player::NowPlaying> {
    let config = Paths::discover()
        .ok()
        .and_then(|paths| Config::load(&paths.config()).ok())
        .unwrap_or_default();
    player::with_music(&Ignore::new(&config.voice.media_ignore))
}

fn is_called(song: &player::NowPlaying, name: &str) -> bool {
    song.program.contains(name)
}

/// The players to pick from, in an order that stays: none unless there is
/// another than the one `shown`.
fn choices(players: &[player::NowPlaying], shown: Option<&str>) -> Vec<Choice> {
    let mut programs: Vec<&str> = players.iter().map(|song| song.program.as_str()).collect();
    programs.sort_unstable();
    programs.dedup();
    if programs.iter().all(|program| Some(*program) == shown) {
        return Vec::new();
    }
    programs
        .into_iter()
        .filter(|program| program.chars().count() <= 80)
        .take(music::MAX_PLAYERS)
        .map(|program| Choice {
            program: program.to_string(),
            name: music::player_name(program),
            shown: Some(program) == shown,
        })
        .collect()
}

/// Sends `button` to the player of the card on the sheet `id`, on a thread
/// of its own, and reads the player again.
pub(super) fn press(app: &AppHandle, id: &str, button: &str) -> Result<(), String> {
    let button = Control::parse(button).ok_or("There is no such button.")?;
    let feed = state(app).and_then(|state| state.feed(id));
    let Some(Feed::Music { player: name }) = feed.clone() else {
        return Err("That sheet has no music.".to_string());
    };
    let app = app.clone();
    std::thread::spawn(move || {
        let sent = match players().into_iter().find(|song| is_called(song, &name)) {
            _ if cfg!(not(target_os = "linux")) => Err(LINUX_ONLY.to_string()),
            None => Err("The player is gone.".to_string()),
            Some(song) => player::control(&song.bus, button).map_err(|why| sentence(&why)),
        };
        if let Err(why) = sent {
            return trouble(&app, &why);
        }
        // The player needs a moment to turn to the next song.
        std::thread::sleep(Duration::from_millis(300));
        if let Some(feed) = feed {
            fetch(&app, &feed);
        }
    });
    Ok(())
}

/// Adds the song that plays, its album or its artist to `AlwaysBot/Music.md`
/// in the first notes folder that may be written to. Returns what the bot
/// says.
pub fn keep(card: &Card, part: Part) -> Result<String, String> {
    let line = card.note(part)?;
    let paths = Paths::discover().map_err(|e| e.to_string())?;
    let config = Config::load(&paths.config()).map_err(|e| e.to_string())?;
    let vault = config.memory.vaults.iter().find(|vault| vault.write);
    let vault = vault
        .ok_or("I have no notes folder I may write to. Turn on writing for one in settings.")?;
    let today = chrono::Local::now().date_naive();
    let new = alwaysbot_core::notes::write_music(vault, &line, today)
        .map_err(|e| format!("I couldn't save it: {e}."))?;
    Ok(match new {
        true => format!("Saved the {} to your notes.", part.name()),
        false => format!("The {} is in your notes already.", part.name()),
    })
}

/// The same for whatever plays, asked for in the chat.
pub fn keep_playing(part: Part) -> Result<String, String> {
    keep(&read("").map_err(|trouble| trouble.why)?, part)
}

impl State {
    /// Shows another player on the sheet `id`.
    pub(super) fn turn_to_player(&mut self, id: &str, player: String) -> Result<(), String> {
        let Some(Feed::Music { .. }) = self.feed(id) else {
            return Err("That sheet has no music.".to_string());
        };
        let next = Feed::Music { player };
        next.check()?;
        self.edit(id, |sheet| {
            sheet.title = next.title();
            sheet.origin = Origin::Live { feed: next };
        });
        self.fill_live(id);
        Ok(())
    }

    /// The song on the sheet `id`, as the user sees it there.
    pub(super) fn song(&self, id: &str) -> Option<&Card> {
        let fetched = self.brought.get(&self.feed(id)?)?.fetched.as_ref()?;
        song(fetched)
    }
}

fn song(fetched: &Fetched) -> Option<&Card> {
    fetched.items.iter().find_map(|(_, slot)| match slot {
        Slot::Music { card } => Some(card),
        _ => None,
    })
}

/// Whether `after` is the same song, further on.
pub(super) fn goes_on(before: Option<&Fetched>, after: &Fetched) -> bool {
    match (before.and_then(song), song(after)) {
        (Some(before), Some(after)) => after.follows(before),
        _ => false,
    }
}
