//! The music player, seen and steered over MPRIS: which song plays (for
//! the "now playing" line under the pet's chat), previous, play/pause and
//! next, and pausing the music while the user talks to the bot.
//!
//! Titles and artists are read here only to be shown on screen. They are
//! never stored, written to the journal or memory, or given to the brain
//! unless the user turned that on (`voice.share_now_playing`).
//!
//! Players that do not speak MPRIS cannot be paused; their PipeWire stream
//! is turned down instead (`wpctl set-volume`) and turned back up after.

use serde_json::Value;

use crate::media::{self, Ignore, Kind};

/// The song a player plays or holds paused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NowPlaying {
    /// The player's MPRIS bus name, where buttons are sent.
    pub bus: String,
    /// The program, such as "spotify".
    pub program: String,
    pub title: String,
    /// Artists joined by ", "; empty when the player did not say.
    pub artist: String,
    /// Playing, rather than paused.
    pub playing: bool,
}

/// A button for the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    PlayPause,
    Next,
    Previous,
    Pause,
    Play,
}

impl Control {
    /// From the page's word for it.
    pub fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "play_pause" => Control::PlayPause,
            "next" => Control::Next,
            "previous" => Control::Previous,
            "pause" => Control::Pause,
            "play" => Control::Play,
            _ => return None,
        })
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn method(self) -> &'static str {
        match self {
            Control::PlayPause => "PlayPause",
            Control::Next => "Next",
            Control::Previous => "Previous",
            Control::Pause => "Pause",
            Control::Play => "Play",
        }
    }
}

/// Title and artists from `busctl --json=short get-property ... Metadata`.
pub fn song_from_metadata(json: &str) -> Option<(String, String)> {
    let value: Value = serde_json::from_str(json.trim()).ok()?;
    let data = value.get("data")?;
    let field = |key: &str| data.get(key).and_then(|f| f.get("data"));
    let title = field("xesam:title")
        .and_then(Value::as_str)
        .map(clean)
        .filter(|t| !t.is_empty())?;
    let artist = match field("xesam:artist") {
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(Value::as_str)
            .map(clean)
            .filter(|a| !a.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
        Some(Value::String(one)) => clean(one),
        _ => String::new(),
    };
    Some((title, artist))
}

/// One line, no control characters, at most 120 characters: what a player
/// says is shown, so it is kept short and plain.
fn clean(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    flat.chars().take(120).collect()
}

/// `wpctl get-volume` prints "Volume: 0.40" (and "[MUTED]" when muted).
pub fn volume_from_wpctl(text: &str) -> Option<f32> {
    text.split_whitespace()
        .skip_while(|w| *w != "Volume:")
        .nth(1)?
        .parse()
        .ok()
}

/// The PipeWire playback streams of music players that do not speak
/// MPRIS, from `pw-dump`: their node ids, for turning them down.
pub fn music_streams(json: &str, own_pid: u32, ignore: &Ignore) -> Vec<u32> {
    let Ok(objects) = serde_json::from_str::<Vec<Value>>(json) else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    for object in &objects {
        if object.get("type").and_then(Value::as_str) != Some("PipeWire:Interface:Node") {
            continue;
        }
        let Some(id) = object.get("id").and_then(Value::as_u64) else {
            continue;
        };
        // One stream at a time through the same reader as the media watch.
        let single = Value::Array(vec![object.clone()]);
        let mut with_clients: Vec<Value> = objects
            .iter()
            .filter(|o| o.get("type").and_then(Value::as_str) == Some("PipeWire:Interface:Client"))
            .cloned()
            .collect();
        with_clients.push(single[0].clone());
        let text = Value::Array(with_clients).to_string();
        if let Ok(found) = media::from_pw_dump(&text, own_pid, ignore) {
            if found.iter().any(|p| p.kind == Kind::Music) {
                ids.push(id as u32);
            }
        }
    }
    ids
}

/// What was paused or turned down for the user's question, to undo after.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hushed {
    /// MPRIS players that were paused.
    pub paused: Vec<String>,
    /// PipeWire nodes turned down, with the volume they had.
    pub lowered: Vec<(u32, f32)>,
}

impl Hushed {
    pub fn is_empty(&self) -> bool {
        self.paused.is_empty() && self.lowered.is_empty()
    }
}

/// How far a stream that cannot be paused is turned down.
pub const LOWERED_VOLUME: f32 = 0.2;

pub use platform::{control, hush, now_playing, restore};

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::process::{Command, Stdio};

    fn run(program: &str, args: &[&str]) -> Option<String> {
        let output = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn property(bus: &str, name: &str) -> Option<String> {
        run(
            "busctl",
            &[
                "--user",
                "--json=short",
                "--timeout=1",
                "get-property",
                bus,
                "/org/mpris/MediaPlayer2",
                "org.mpris.MediaPlayer2.Player",
                name,
            ],
        )
    }

    fn players(ignore: &Ignore) -> Vec<(String, String)> {
        let Some(names) = run(
            "busctl",
            &[
                "--user",
                "--json=short",
                "--timeout=1",
                "call",
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "ListNames",
            ],
        ) else {
            return Vec::new();
        };
        media::players_from_names(&names)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|bus| {
                let program = media::program_of(&bus)?;
                (!ignore_skips(ignore, &program) && program != "playerctld")
                    .then_some((bus, program))
            })
            .collect()
    }

    fn ignore_skips(ignore: &Ignore, program: &str) -> bool {
        ignore.programs.iter().any(|p| program.contains(p.as_str()))
    }

    fn status(bus: &str) -> Option<String> {
        let json = property(bus, "PlaybackStatus")?;
        let value: Value = serde_json::from_str(json.trim()).ok()?;
        value.get("data")?.as_str().map(str::to_string)
    }

    fn is_music(bus: &str, program: &str) -> bool {
        let described = property(bus, "Metadata")
            .map(|m| media::described_from_metadata(&m))
            .unwrap_or_default();
        media::kind_of(program, &described).is_some_and(|(kind, _)| kind == Kind::Music)
    }

    /// The music that plays now, or else music held paused by a player.
    /// `None` when no player has music.
    pub fn now_playing(ignore: &Ignore) -> Option<NowPlaying> {
        let mut paused = None;
        for (bus, program) in players(ignore) {
            let state = status(&bus);
            let playing = state.as_deref() == Some("Playing");
            if !playing && state.as_deref() != Some("Paused") {
                continue;
            }
            if !is_music(&bus, &program) {
                continue;
            }
            let Some((title, artist)) =
                property(&bus, "Metadata").and_then(|m| song_from_metadata(&m))
            else {
                continue;
            };
            let found = NowPlaying {
                bus,
                program,
                title,
                artist,
                playing,
            };
            if playing {
                return Some(found);
            }
            paused.get_or_insert(found);
        }
        paused
    }

    /// Sends a button to the player at `bus`.
    pub fn control(bus: &str, button: Control) -> Result<(), String> {
        if !bus.starts_with("org.mpris.MediaPlayer2.") {
            return Err("that is not a music player".to_string());
        }
        run(
            "busctl",
            &[
                "--user",
                "--timeout=2",
                "call",
                bus,
                "/org/mpris/MediaPlayer2",
                "org.mpris.MediaPlayer2.Player",
                button.method(),
            ],
        )
        .map(|_| ())
        .ok_or_else(|| "the player did not answer".to_string())
    }

    /// Pauses the music that plays, or turns it down where it cannot be
    /// paused. Returns what to undo with [`restore`].
    pub fn hush(ignore: &Ignore) -> Hushed {
        let mut hushed = Hushed::default();
        for (bus, program) in players(ignore) {
            if status(&bus).as_deref() == Some("Playing")
                && is_music(&bus, &program)
                && control(&bus, Control::Pause).is_ok()
            {
                hushed.paused.push(bus);
            }
        }
        if hushed.paused.is_empty() {
            if let Some(dump) = run("pw-dump", &[]) {
                for id in music_streams(&dump, std::process::id(), ignore) {
                    let id_text = id.to_string();
                    let Some(volume) =
                        run("wpctl", &["get-volume", &id_text]).and_then(|t| volume_from_wpctl(&t))
                    else {
                        continue;
                    };
                    let lower = format!("{:.2}", LOWERED_VOLUME.min(volume));
                    if run("wpctl", &["set-volume", &id_text, &lower]).is_some() {
                        hushed.lowered.push((id, volume));
                    }
                }
            }
        }
        hushed
    }

    /// Plays again what [`hush`] paused and turns back up what it lowered.
    pub fn restore(hushed: Hushed) {
        for bus in hushed.paused {
            let _ = control(&bus, Control::Play);
        }
        for (id, volume) in hushed.lowered {
            let _ = run(
                "wpctl",
                &["set-volume", &id.to_string(), &format!("{volume:.2}")],
            );
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod platform {
    use super::*;

    pub fn now_playing(_ignore: &Ignore) -> Option<NowPlaying> {
        None
    }

    pub fn control(_bus: &str, _button: Control) -> Result<(), String> {
        Err("music controls work on Linux only".to_string())
    }

    pub fn hush(_ignore: &Ignore) -> Hushed {
        Hushed::default()
    }

    pub fn restore(_hushed: Hushed) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_are_read_from_metadata() {
        let json = r#"{"type":"a{sv}","data":{
            "xesam:title":{"type":"s","data":"Blue in\nGreen"},
            "xesam:artist":{"type":"as","data":["Miles Davis","Bill Evans"]},
            "xesam:album":{"type":"s","data":"Kind of Blue"}}}"#;
        assert_eq!(
            song_from_metadata(json),
            Some((
                "Blue in Green".to_string(),
                "Miles Davis, Bill Evans".to_string()
            ))
        );
        let no_title = r#"{"type":"a{sv}","data":{"xesam:artist":{"type":"as","data":["X"]}}}"#;
        assert_eq!(song_from_metadata(no_title), None);
        let no_artist = r#"{"type":"a{sv}","data":{"xesam:title":{"type":"s","data":"Rain"}}}"#;
        assert_eq!(
            song_from_metadata(no_artist),
            Some(("Rain".to_string(), String::new()))
        );
    }

    #[test]
    fn long_titles_are_cut() {
        let long = "a".repeat(500);
        let json = format!(r#"{{"data":{{"xesam:title":{{"data":"{long}"}}}}}}"#);
        assert_eq!(song_from_metadata(&json).unwrap().0.len(), 120);
    }

    #[test]
    fn wpctl_volume_is_read() {
        assert_eq!(volume_from_wpctl("Volume: 0.40\n"), Some(0.4));
        assert_eq!(volume_from_wpctl("Volume: 1.00 [MUTED]\n"), Some(1.0));
        assert_eq!(volume_from_wpctl("nothing"), None);
    }

    #[test]
    fn buttons_have_words() {
        assert_eq!(Control::parse("next"), Some(Control::Next));
        assert_eq!(Control::parse("play_pause"), Some(Control::PlayPause));
        assert_eq!(Control::parse("rm -rf"), None);
    }

    #[test]
    fn music_streams_without_mpris_are_found() {
        let dump = r#"[
          {"id": 40, "type": "PipeWire:Interface:Client", "info": {"props": {
            "application.process.binary": "mpv", "application.process.id": 9}}},
          {"id": 41, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
            "media.class": "Stream/Output/Audio", "client.id": 40, "media.role": "Music"}}},
          {"id": 42, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
            "media.class": "Stream/Output/Audio", "application.process.binary": "game"}}}
        ]"#;
        assert_eq!(music_streams(dump, 1, &Ignore::default()), vec![41]);
    }

    #[test]
    fn controls_go_only_to_music_players() {
        assert!(control("org.freedesktop.Notifications", Control::Next).is_err());
    }
}
