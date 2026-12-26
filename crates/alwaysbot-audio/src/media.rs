//! Notices when music or a video plays, so the bot can match: the pet
//! dances now and then to music, and the bot keeps quiet over a film.
//!
//! Only what the desktop already shows every program of the user's is
//! read. Players and browsers announce over MPRIS, on the session bus,
//! whether they play, and describe what plays; AlwaysBot looks at that
//! description only to tell music from video (an album, a music site, a
//! file's extension) and keeps none of it: titles and artists are never
//! stored, shown, or passed to the brain. Sound itself is never recorded or
//! analyzed, and nothing of this leaves the computer.
//!
//! Players that do not speak MPRIS are found as PipeWire playback streams
//! (`pw-dump`, as for calls), counted only when the program is a known
//! player or the stream says it carries music or a film.
//!
//! On a Mac (macOS 14 or newer) Core Audio says which programs play sound;
//! only known players count, by their bundle id (see [`MAC_PLAYERS`]).
//!
//! Telling music from video is a guess: see [`kind_of`]. [`MediaWatch`]
//! turns looks into music and video that start and stop, so a short sound
//! or the gap between two songs changes nothing.

use std::time::{Duration, Instant};

use serde_json::Value;

/// What plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Music,
    Video,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Music => "music",
            Kind::Video => "video",
        }
    }
}

/// One program that plays something now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playing {
    /// The program, such as "spotify" or "firefox".
    pub program: String,
    pub kind: Kind,
    /// Why it counts as music or video, in a few words, for
    /// `alwaysbot media`.
    pub because: &'static str,
}

/// What one look found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probe {
    /// The look worked; the list is empty when nothing plays.
    Seen(Vec<Playing>),
    /// Playback cannot be noticed here; the text says why.
    Unavailable(String),
}

impl Probe {
    /// Whether something of this kind plays.
    pub fn has(&self, kind: Kind) -> bool {
        matches!(self, Probe::Seen(found) if found.iter().any(|p| p.kind == kind))
    }
}

/// Programs to leave out, as the user named them (`voice.media_ignore`).
#[derive(Debug, Clone, Default)]
pub struct Ignore {
    pub programs: Vec<String>,
}

impl Ignore {
    pub fn new(programs: &[String]) -> Self {
        Self {
            programs: programs.iter().map(|p| p.to_lowercase()).collect(),
        }
    }

    fn skips(&self, program: &str) -> bool {
        let program = program.to_lowercase();
        NEVER_COUNTED.iter().any(|never| program.contains(never))
            || self
                .programs
                .iter()
                .any(|p| !p.is_empty() && program.contains(p.as_str()))
    }
}

/// Never counted: AlwaysBot itself, a proxy that repeats the other
/// players, and phones linked to the desktop, whose music plays elsewhere.
const NEVER_COUNTED: &[&str] = &["alwaysbot", "playerctld", "kdeconnect"];

/// Players that mostly play films and clips.
const VIDEO_PLAYERS: &[&str] = &[
    "vlc",
    "mpv",
    "totem",
    "celluloid",
    "haruna",
    "smplayer",
    "mplayer",
    "dragonplayer",
    "kodi",
    "jellyfin",
    "freetube",
    "stremio",
    "parole",
    "showtime",
    "clapper",
    "io.github.celluloid_player",
    "org.gnome.totem",
];

/// Image viewers. Some speak MPRIS for their slideshows (Gwenview stays
/// on the bus as a "player" whenever it is open) or open a sound stream
/// for animations, so they would pass for music. They count only when
/// they play a video file.
const IMAGE_VIEWERS: &[&str] = &[
    "gwenview",
    "eog",
    "eom",
    "loupe",
    "gthumb",
    "shotwell",
    "nomacs",
    "image viewer",
    "qimgv",
    "imv",
    "feh",
    "swayimg",
    "ristretto",
    "viewnior",
    "gpicview",
    "qview",
    "oculante",
    "digikam",
    "showfoto",
    "xviewer",
    "pix",
    "geeqie",
    "photoqt",
    "vimiv",
    "nsxiv",
    "sxiv",
    "lximage",
    "image-roll",
    "koko",
    "mirage",
    "fotowall",
    "pqiv",
    "vimiv-qt",
    "photos",
    "org.gnome.loupe",
    "org.gnome.eog",
    "org.gnome.shotwell",
    "org.kde.gwenview",
];

/// Players that mostly play music, radio or podcasts.
const MUSIC_PLAYERS: &[&str] = &[
    "spotify",
    "rhythmbox",
    "lollypop",
    "strawberry",
    "clementine",
    "audacious",
    "elisa",
    "amarok",
    "deadbeef",
    "cmus",
    "mpd",
    "quodlibet",
    "amberol",
    "shortwave",
    "gnome-podcasts",
    "cantata",
    "tauon",
    "musikcube",
    "ncspot",
    "spotifyd",
    "spot",
    "tidal",
    "feishin",
    "sublime-music",
    "g4music",
    "gapless",
    "resonance",
    "harmonoid",
    "youtube-music",
];

/// Browsers: they play both, so what they say about the page decides.
const BROWSERS: &[&str] = &[
    "firefox",
    "chromium",
    "chrome",
    "brave",
    "vivaldi",
    "opera",
    "edge",
    "epiphany",
    "librewolf",
    "zen",
    "floorp",
    "waterfox",
    "falkon",
    "qutebrowser",
    "plasma-browser-integration",
];

/// Sites whose playback is music, matched against the page's host.
const MUSIC_SITES: &[&str] = &[
    "music.youtube.com",
    "open.spotify.com",
    "soundcloud.com",
    "bandcamp.com",
    "deezer.com",
    "tidal.com",
    "music.apple.com",
    "pandora.com",
    "music.amazon.",
    "mixcloud.com",
    "last.fm",
    "radio.",
    "tunein.com",
    "nts.live",
];

const AUDIO_FILES: &[&str] = &[
    ".mp3", ".flac", ".ogg", ".oga", ".opus", ".m4a", ".aac", ".wav", ".wma", ".alac", ".aiff",
    ".ape", ".mka",
];
const IMAGE_FILES: &[&str] = &[
    ".jpg", ".jpeg", ".png", ".gif", ".webp", ".avif", ".heic", ".heif", ".jxl", ".bmp", ".tif",
    ".tiff", ".svg", ".svgz", ".ico", ".raw", ".cr2", ".cr3", ".nef", ".arw", ".dng", ".orf",
    ".rw2", ".xcf", ".psd", ".kra", ".qoi", ".tga", ".pnm", ".ppm", ".pgm", ".pbm", ".exr", ".hdr",
];
const VIDEO_FILES: &[&str] = &[
    ".mp4", ".mkv", ".webm", ".avi", ".mov", ".m4v", ".wmv", ".mpg", ".mpeg", ".ts", ".flv", ".ogv",
];

fn listed(program: &str, list: &[&str]) -> bool {
    let program = program.to_lowercase();
    list.iter().any(|name| {
        program == *name
            || program.starts_with(&format!("{name}-"))
            || program.starts_with(&format!("{name}."))
            || program.ends_with(&format!(".{name}"))
            || (name.len() > 4 && program.contains(name))
    })
}

/// What a player says about what it plays, as far as telling music from
/// video goes. Titles and artists are left out on purpose.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Described {
    /// The file or page, when the player says.
    pub url: Option<String>,
    /// Whether the player names an album.
    pub has_album: bool,
    /// Whether the player names an artist.
    pub has_artist: bool,
    /// Whether the player gives a length, as songs and films have and
    /// pictures do not.
    pub has_length: bool,
}

/// The host of a web address, lowercased, without "www.".
fn host(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit('@').next()?.split(':').next()?.to_lowercase();
    Some(host.trim_start_matches("www.").to_string())
}

/// The file extension at the end of a path or address, lowercased.
fn extension(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next()?;
    let name = path.rsplit('/').next()?;
    let dot = name.rfind('.')?;
    Some(name[dot..].to_lowercase())
}

/// Music or video, for a player that plays, and why, or `None` when what
/// it shows is neither. In order:
///
/// 1. A file whose extension says audio or video decides; a picture is
///    neither, whatever the program.
/// 2. An image viewer is neither, unless it plays a video file (step 1).
/// 3. A known music player plays music; a known video player, video.
/// 4. A browser plays music on a music site (YouTube Music, Spotify,
///    SoundCloud, Bandcamp and the like) or when the page names an album,
///    which music sites do and video sites do not; anything else in a
///    browser counts as video. So a song on plain YouTube counts as video.
/// 5. Any other player counts as music when it names an artist or an
///    album or gives a length: most players that only speak MPRIS are
///    music, radio or podcast apps, and those say what they play. One that
///    says none of that (a slideshow, a document viewer) counts as neither.
pub fn kind_of(program: &str, described: &Described) -> Option<(Kind, &'static str)> {
    if let Some(ext) = described.url.as_deref().and_then(extension) {
        if AUDIO_FILES.contains(&ext.as_str()) {
            return Some((Kind::Music, "an audio file"));
        }
        if VIDEO_FILES.contains(&ext.as_str()) && !listed(program, BROWSERS) {
            return Some((Kind::Video, "a video file"));
        }
        if IMAGE_FILES.contains(&ext.as_str()) {
            return None;
        }
    }
    if listed(program, IMAGE_VIEWERS) {
        return None;
    }
    if listed(program, MUSIC_PLAYERS) {
        return Some((Kind::Music, "a music player"));
    }
    if listed(program, VIDEO_PLAYERS) {
        return Some((Kind::Video, "a video player"));
    }
    if listed(program, BROWSERS) {
        let site = described.url.as_deref().and_then(host);
        if site.is_some_and(|h| MUSIC_SITES.iter().any(|m| h == *m || h.contains(m))) {
            return Some((Kind::Music, "a music site"));
        }
        if described.has_album {
            return Some((Kind::Music, "the page names an album"));
        }
        return Some((Kind::Video, "a browser tab that is not a music site"));
    }
    if described.has_album || described.has_artist || described.has_length {
        return Some((Kind::Music, "a player that is not known for video"));
    }
    None
}

/// The program behind an MPRIS bus name, such as "firefox" for
/// `org.mpris.MediaPlayer2.firefox.instance_1_84`.
pub fn program_of(bus_name: &str) -> Option<String> {
    let rest = bus_name.strip_prefix("org.mpris.MediaPlayer2.")?;
    let program = rest
        .split('.')
        .find(|part| !part.is_empty() && !part.starts_with("instance"))?;
    Some(program.to_lowercase())
}

/// The MPRIS players among the names `busctl --json=short call ...
/// ListNames` printed.
pub fn players_from_names(json: &str) -> Result<Vec<String>, String> {
    let value: Value =
        serde_json::from_str(json.trim()).map_err(|e| format!("busctl gave something odd: {e}"))?;
    let names = value
        .get("data")
        .and_then(|d| d.get(0))
        .and_then(Value::as_array)
        .ok_or("busctl gave no list of names")?;
    Ok(names
        .iter()
        .filter_map(Value::as_str)
        .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
        .map(str::to_string)
        .collect())
}

/// Whether `busctl --json=short get-property ... PlaybackStatus` said
/// "Playing".
pub fn is_playing(json: &str) -> bool {
    serde_json::from_str::<Value>(json.trim())
        .ok()
        .and_then(|v| v.get("data")?.as_str().map(|s| s == "Playing"))
        .unwrap_or(false)
}

/// The part of `busctl --json=short get-property ... Metadata` that tells
/// music from video. Everything else in it, the title among it, is dropped
/// here, and of the artist only whether there is one is kept.
pub fn described_from_metadata(json: &str) -> Described {
    let Ok(value) = serde_json::from_str::<Value>(json.trim()) else {
        return Described::default();
    };
    let Some(data) = value.get("data") else {
        return Described::default();
    };
    let field = |key: &str| data.get(key).and_then(|f| f.get("data"));
    Described {
        url: field("xesam:url")
            .and_then(Value::as_str)
            .filter(|u| !u.is_empty())
            .map(str::to_string),
        has_album: field("xesam:album")
            .and_then(Value::as_str)
            .is_some_and(|a| !a.trim().is_empty()),
        has_artist: match field("xesam:artist") {
            Some(Value::Array(list)) => list
                .iter()
                .filter_map(Value::as_str)
                .any(|a| !a.trim().is_empty()),
            Some(Value::String(a)) => !a.trim().is_empty(),
            _ => false,
        },
        has_length: field("mpris:length")
            .and_then(|l| l.as_i64().or_else(|| l.as_u64().map(|u| u as i64)))
            .is_some_and(|l| l > 0),
    }
}

/// The window filling a screen, as the desktop described it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FullWindow {
    /// Its process, when the desktop says.
    pub pid: Option<u32>,
    /// Its class or app id, such as "mpv" or "org.gnome.Showtime".
    pub class: Option<String>,
}

/// A program's sound stream that is running.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stream {
    program: String,
    name: String,
    role: String,
    pid: Option<u32>,
}

/// What a stream's role says when its sound is no film, and programs whose
/// sound is not either, for [`film_in_full_screen`]: games fill the screen
/// and play sound just like a film.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const NO_FILM_ROLES: &[&str] = &[
    "game",
    "notification",
    "event",
    "communication",
    "phone",
    "a11y",
    "accessibility",
    "production",
    "assistant",
];
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const NO_FILM_PROGRAMS: &[&str] = &[
    "steam",
    "wine",
    "wine64",
    "proton",
    "gamescope",
    "lutris",
    "heroic",
    "retroarch",
    "dolphin-emu",
    "java",
    "zoom",
    "teams",
    "discord",
    "webex",
    "skype",
    "slack",
    "signal",
    "telegram",
];

/// Programs that play, from `pw-dump` output: playback streams that are
/// running, from a known player, or that say they carry music or a film.
/// Browsers and other programs that do not say are left to MPRIS, so a
/// game or a notification sound is not taken for music.
pub fn from_pw_dump(json: &str, own_pid: u32, ignore: &Ignore) -> Result<Vec<Playing>, String> {
    let mut found: Vec<Playing> = Vec::new();
    for stream in running_streams(json, own_pid, ignore)? {
        let (kind, because) = match stream.role.as_str() {
            "Music" => (Kind::Music, "the stream says music"),
            "Movie" | "Video" => (Kind::Video, "the stream says film"),
            _ if listed(&stream.program, MUSIC_PLAYERS) => (Kind::Music, "a music player"),
            _ if listed(&stream.program, VIDEO_PLAYERS) => (Kind::Video, "a video player"),
            _ => continue,
        };
        let playing = Playing {
            program: stream.program.to_lowercase(),
            kind,
            because,
        };
        if !found.contains(&playing) {
            found.push(playing);
        }
    }
    Ok(found)
}

/// A film from a player that says nothing: a program that plays sound and
/// whose window fills the screen. Known music players, games, calls and
/// notifications are left out, and so is a program other than the one the
/// window belongs to, where the desktop says whose it is.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn film_in_full_screen(streams: &[Stream], window: &FullWindow) -> Option<Playing> {
    streams
        .iter()
        .find(|stream| {
            let role = stream.role.to_lowercase();
            let names = [&stream.program, &stream.name];
            !NO_FILM_ROLES.contains(&role.as_str())
                && !stream.program.to_lowercase().ends_with(".exe")
                && !names
                    .iter()
                    .any(|name| listed(name, MUSIC_PLAYERS) || listed(name, NO_FILM_PROGRAMS))
                && belongs(stream, window)
        })
        .map(|stream| Playing {
            program: stream.program.to_lowercase(),
            kind: Kind::Video,
            because: "its window is full screen",
        })
}

/// Whether the stream comes from the program the window belongs to. The
/// process often differs (a browser plays through a helper, a sandboxed
/// app counts its own processes), so a matching name is enough. A window
/// the desktop says nothing about could be anyone's.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn belongs(stream: &Stream, window: &FullWindow) -> bool {
    if stream.pid.is_some() && stream.pid == window.pid {
        return true;
    }
    let Some(class) = window.class.as_deref().filter(|class| !class.is_empty()) else {
        return window.pid.is_none();
    };
    let class = class.to_lowercase();
    let last = class.rsplit('.').next().unwrap_or(&class);
    [&stream.program, &stream.name].iter().any(|name| {
        let name = name.to_lowercase();
        name.len() > 2 && last.len() > 2 && (class.contains(&name) || name.contains(last))
    })
}

fn running_streams(json: &str, own_pid: u32, ignore: &Ignore) -> Result<Vec<Stream>, String> {
    let objects: Vec<Value> =
        serde_json::from_str(json).map_err(|e| format!("pw-dump gave something odd: {e}"))?;
    let text = |props: &Value, key: &str| -> Option<String> {
        match props.get(key)? {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    };
    let clients: std::collections::HashMap<String, &Value> = objects
        .iter()
        .filter(|o| o.get("type").and_then(Value::as_str) == Some("PipeWire:Interface:Client"))
        .filter_map(|o| {
            let id = match o.get("id")? {
                Value::Number(n) => n.to_string(),
                Value::String(s) => s.clone(),
                _ => return None,
            };
            Some((id, o.get("info")?.get("props")?))
        })
        .collect();
    let mut found = Vec::new();
    for object in &objects {
        if object.get("type").and_then(Value::as_str) != Some("PipeWire:Interface:Node") {
            continue;
        }
        let Some(info) = object.get("info") else {
            continue;
        };
        if info.get("state").and_then(Value::as_str) != Some("running") {
            continue;
        }
        let props = info.get("props").cloned().unwrap_or(Value::Null);
        if text(&props, "media.class").as_deref() != Some("Stream/Output/Audio") {
            continue;
        }
        let client = text(&props, "client.id").and_then(|id| clients.get(&id).copied());
        let either = |key: &str| text(&props, key).or_else(|| client.and_then(|c| text(c, key)));
        let pid = either("application.process.id").and_then(|p| p.parse::<u32>().ok());
        if pid == Some(own_pid) {
            continue;
        }
        let binary = either("application.process.binary").unwrap_or_default();
        let name = either("application.name").unwrap_or_default();
        let program = if binary.is_empty() {
            name.clone()
        } else {
            binary
        };
        if program.is_empty() || ignore.skips(&program) || ignore.skips(&name) {
            continue;
        }
        // An image viewer's sound stream (an animation, a clip's preview,
        // a stream held open) is not music, whatever role it gives.
        if listed(&program, IMAGE_VIEWERS) || listed(&name, IMAGE_VIEWERS) {
            continue;
        }
        let role = text(&props, "media.role").unwrap_or_default();
        found.push(Stream {
            program,
            name,
            role,
            pid,
        });
    }
    Ok(found)
}

/// Looks once for music and video. Takes a few dozen milliseconds, so
/// call it away from anything that must not wait.
pub fn probe(ignore: &Ignore) -> Probe {
    probe_with(ignore, &|| None)
}

/// The same, where `full_screen` says which window fills a screen, if one
/// does. It is asked only when something plays sound that is no known
/// player, and counts such a program as playing a video.
pub fn probe_with(ignore: &Ignore, full_screen: &dyn Fn() -> Option<FullWindow>) -> Probe {
    platform::probe(ignore, full_screen)
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;

    // With a time limit: a helper stuck after the computer slept must not
    // stop the watcher with what it saw last (crate::briefly).
    fn run(program: &str, args: &[&str]) -> Option<String> {
        crate::briefly::run(program, args, crate::briefly::LOOK_LIMIT)
    }

    fn player_property(bus_name: &str, property: &str) -> Option<String> {
        run(
            "busctl",
            &[
                "--user",
                "--json=short",
                "--timeout=1",
                "get-property",
                bus_name,
                "/org/mpris/MediaPlayer2",
                "org.mpris.MediaPlayer2.Player",
                property,
            ],
        )
    }

    /// What MPRIS players play, or `None` when the session bus does not
    /// answer.
    fn from_mpris(ignore: &Ignore) -> Option<Vec<Playing>> {
        let names = run(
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
        )?;
        let players = players_from_names(&names).ok()?;
        let mut found = Vec::new();
        for bus_name in players {
            let Some(program) = program_of(&bus_name) else {
                continue;
            };
            if ignore.skips(&program) {
                continue;
            }
            if !player_property(&bus_name, "PlaybackStatus").is_some_and(|s| is_playing(&s)) {
                continue;
            }
            let described = player_property(&bus_name, "Metadata")
                .map(|m| described_from_metadata(&m))
                .unwrap_or_default();
            let Some((kind, because)) = kind_of(&program, &described) else {
                continue;
            };
            let playing = Playing {
                program,
                kind,
                because,
            };
            if !found.contains(&playing) {
                found.push(playing);
            }
        }
        Some(found)
    }

    pub fn probe(ignore: &Ignore, full_screen: &dyn Fn() -> Option<FullWindow>) -> Probe {
        let mpris = from_mpris(ignore);
        if let Some(found) = &mpris {
            if !found.is_empty() {
                return Probe::Seen(found.clone());
            }
        }
        // Nothing announced itself: a player without MPRIS may still play.
        let looked = run("pw-dump", &[]).map(|dump| {
            let own = std::process::id();
            let mut found = from_pw_dump(&dump, own, ignore)?;
            if found.is_empty() {
                let streams = running_streams(&dump, own, ignore)?;
                if !streams.is_empty() {
                    let window = full_screen();
                    found.extend(window.and_then(|window| film_in_full_screen(&streams, &window)));
                }
            }
            Ok(found)
        });
        match looked {
            Some(Ok(found)) => Probe::Seen(found),
            Some(Err(e)) if mpris.is_none() => Probe::Unavailable(e),
            _ if mpris.is_some() => Probe::Seen(Vec::new()),
            _ => Probe::Unavailable(
                "neither the session bus (`busctl --user`) nor `pw-dump` (package \
                 pipewire-bin) answers, so what plays cannot be seen"
                    .to_string(),
            ),
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;

    pub fn probe(ignore: &Ignore, _full_screen: &dyn Fn() -> Option<FullWindow>) -> Probe {
        match alwaysbot_layer::macos::audio_processes() {
            Ok(found) => {
                let own = i32::try_from(std::process::id()).unwrap_or(-1);
                let bundles = found
                    .into_iter()
                    .filter(|p| p.playing && p.pid != own)
                    .filter_map(|p| p.bundle);
                Probe::Seen(from_mac_bundles(bundles, ignore))
            }
            Err(e) => Probe::Unavailable(e),
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod platform {
    use super::*;

    pub fn probe(_ignore: &Ignore, _full_screen: &dyn Fn() -> Option<FullWindow>) -> Probe {
        Probe::Unavailable("music and video are only noticed on Linux and macOS so far".to_string())
    }
}

/// Mac apps that play, by the start of their bundle id: the program's
/// short name and what it mostly plays. A browser cannot say which page
/// plays on a Mac, so it counts as video, as a browser tab that is not a
/// music site does elsewhere. Safari plays through WebKit's own process.
const MAC_PLAYERS: &[(&str, &str, Kind, &str)] = &[
    (
        "com.spotify.client",
        "spotify",
        Kind::Music,
        "a music player",
    ),
    ("com.apple.music", "music", Kind::Music, "a music player"),
    (
        "com.apple.podcasts",
        "podcasts",
        Kind::Music,
        "a music player",
    ),
    ("com.tidal.desktop", "tidal", Kind::Music, "a music player"),
    ("com.deezer", "deezer", Kind::Music, "a music player"),
    (
        "com.amazon.music",
        "amazon music",
        Kind::Music,
        "a music player",
    ),
    ("com.apple.tv", "tv", Kind::Video, "a video player"),
    (
        "com.apple.quicktimeplayerx",
        "quicktime",
        Kind::Video,
        "a video player",
    ),
    ("org.videolan.vlc", "vlc", Kind::Video, "a video player"),
    ("io.mpv", "mpv", Kind::Video, "a video player"),
    ("com.colliderli.iina", "iina", Kind::Video, "a video player"),
    ("tv.plex", "plex", Kind::Video, "a video player"),
    ("org.xbmc.kodi", "kodi", Kind::Video, "a video player"),
    (
        "com.google.chrome",
        "chrome",
        Kind::Video,
        "a browser, which cannot say what plays",
    ),
    (
        "org.mozilla.firefox",
        "firefox",
        Kind::Video,
        "a browser, which cannot say what plays",
    ),
    (
        "com.brave.browser",
        "brave",
        Kind::Video,
        "a browser, which cannot say what plays",
    ),
    (
        "com.microsoft.edgemac",
        "edge",
        Kind::Video,
        "a browser, which cannot say what plays",
    ),
    (
        "company.thebrowser.browser",
        "arc",
        Kind::Video,
        "a browser, which cannot say what plays",
    ),
    (
        "com.vivaldi.vivaldi",
        "vivaldi",
        Kind::Video,
        "a browser, which cannot say what plays",
    ),
    (
        "com.operasoftware.opera",
        "opera",
        Kind::Video,
        "a browser, which cannot say what plays",
    ),
    (
        "com.apple.safari",
        "safari",
        Kind::Video,
        "a browser, which cannot say what plays",
    ),
    (
        "com.apple.webkit",
        "safari",
        Kind::Video,
        "a browser, which cannot say what plays",
    ),
];

/// What plays, from the bundle ids of the Mac programs that play sound.
/// Programs that are not known players are left out, as on Linux.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn from_mac_bundles(bundles: impl IntoIterator<Item = String>, ignore: &Ignore) -> Vec<Playing> {
    let mut found: Vec<Playing> = Vec::new();
    for bundle in bundles {
        let lower = bundle.to_lowercase();
        let Some(&(_, program, kind, because)) = MAC_PLAYERS
            .iter()
            .find(|(prefix, ..)| lower.starts_with(prefix))
        else {
            continue;
        };
        if ignore.skips(program) || ignore.skips(&lower) {
            continue;
        }
        let playing = Playing {
            program: program.to_string(),
            kind,
            because,
        };
        if !found.contains(&playing) {
            found.push(playing);
        }
    }
    found
}

/// Music and video playing, as the bot acts on them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Media {
    pub music: bool,
    pub video: bool,
}

impl Media {
    pub fn any(self) -> bool {
        self.music || self.video
    }
}

/// One kind of playback that starts once it was seen for a while and
/// stops once it was gone for a while.
#[derive(Debug, Clone)]
struct Steady {
    start_after: Duration,
    end_after: Duration,
    seen_since: Option<Instant>,
    last_seen: Option<Instant>,
    on: bool,
}

impl Steady {
    fn new(start_after: Duration, end_after: Duration) -> Self {
        Self {
            start_after,
            end_after,
            seen_since: None,
            last_seen: None,
            on: false,
        }
    }

    fn observe(&mut self, now: Instant, seen: bool, at_once: bool) {
        if seen {
            let since = *self.seen_since.get_or_insert(now);
            self.last_seen = Some(now);
            if at_once || now.duration_since(since) >= self.start_after {
                self.on = true;
            }
        } else {
            self.seen_since = None;
            let gone = self
                .last_seen
                .is_none_or(|last| now.duration_since(last) >= self.end_after);
            if gone {
                self.on = false;
                self.last_seen = None;
            }
        }
    }
}

/// How long music must play before the bot acts on it, so a short sound
/// is not music, and how long it may stop before the bot stops, so the
/// gap between two songs changes nothing.
pub const MUSIC_START_AFTER: Duration = Duration::from_secs(2);
pub const MUSIC_END_AFTER: Duration = Duration::from_secs(6);
/// The same for video. A video paused for a while lets the bot talk.
pub const VIDEO_START_AFTER: Duration = Duration::from_secs(2);
pub const VIDEO_END_AFTER: Duration = Duration::from_secs(8);

/// Turns looks into music and video that start and stop.
#[derive(Debug, Clone)]
pub struct MediaWatch {
    music: Steady,
    video: Steady,
    first: bool,
}

impl Default for MediaWatch {
    fn default() -> Self {
        Self::new()
    }
}

impl MediaWatch {
    pub fn new() -> Self {
        Self {
            music: Steady::new(MUSIC_START_AFTER, MUSIC_END_AFTER),
            video: Steady::new(VIDEO_START_AFTER, VIDEO_END_AFTER),
            first: true,
        }
    }

    pub fn now(&self) -> Media {
        Media {
            music: self.music.on,
            video: self.video.on,
        }
    }

    /// Takes one look made at `now`, and returns what plays when that
    /// changed. Playback already going at the first look counts at once.
    /// A look that did not work counts as nothing playing.
    pub fn observe(&mut self, now: Instant, probe: &Probe) -> Option<Media> {
        let before = self.now();
        let at_once = std::mem::take(&mut self.first);
        self.music.observe(now, probe.has(Kind::Music), at_once);
        self.video.observe(now, probe.has(Kind::Video), at_once);
        let after = self.now();
        (after != before).then_some(after)
    }
}

/// Names what plays in a few words, such as "spotify (music)", for
/// `alwaysbot media`. Never titles.
pub fn describe(found: &[Playing]) -> String {
    found
        .iter()
        .map(|p| format!("{} ({}: {})", p.program, p.kind.as_str(), p.because))
        .collect::<Vec<_>>()
        .join("; ")
}

#[cfg(test)]
mod mac_tests {
    use super::*;

    #[test]
    fn mac_players_by_bundle_id() {
        let found = from_mac_bundles(
            [
                "com.spotify.client".to_string(),
                "com.google.Chrome.helper".to_string(),
                "com.apple.WebKit.GPU".to_string(),
                "com.example.chat".to_string(),
                "com.spotify.client".to_string(),
            ],
            &Ignore::new(&["chrome".to_string()]),
        );
        let names: Vec<(&str, Kind)> = found.iter().map(|p| (p.program.as_str(), p.kind)).collect();
        assert_eq!(
            names,
            vec![("spotify", Kind::Music), ("safari", Kind::Video)]
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(url: Option<&str>, has_album: bool) -> Described {
        Described {
            url: url.map(str::to_string),
            has_album,
            ..Described::default()
        }
    }

    fn kind(program: &str, described: &Described) -> Option<Kind> {
        kind_of(program, described).map(|(kind, _)| kind)
    }

    #[test]
    fn program_names_come_from_the_bus_name() {
        assert_eq!(
            program_of("org.mpris.MediaPlayer2.firefox.instance_1_84").as_deref(),
            Some("firefox")
        );
        assert_eq!(
            program_of("org.mpris.MediaPlayer2.chromium.instance12345").as_deref(),
            Some("chromium")
        );
        assert_eq!(
            program_of("org.mpris.MediaPlayer2.spotify").as_deref(),
            Some("spotify")
        );
        assert_eq!(program_of("org.freedesktop.Notifications"), None);
    }

    #[test]
    fn music_and_video_are_told_apart() {
        let none = Described::default();
        assert_eq!(kind("spotify", &none), Some(Kind::Music));
        assert_eq!(kind("rhythmbox", &none), Some(Kind::Music));
        assert_eq!(kind("vlc", &none), Some(Kind::Video));
        assert_eq!(kind("mpv", &none), Some(Kind::Video));
        // A video player playing a song is music.
        assert_eq!(
            kind("vlc", &d(Some("file:///home/j/Music/song.flac"), true)),
            Some(Kind::Music)
        );
        assert_eq!(
            kind("vlc", &d(Some("file:///home/j/Videos/film.mkv"), false)),
            Some(Kind::Video)
        );
        // Browsers: the site and the album decide.
        assert_eq!(kind("firefox", &none), Some(Kind::Video));
        assert_eq!(
            kind(
                "firefox",
                &d(Some("https://www.youtube.com/watch?v=x"), false)
            ),
            Some(Kind::Video)
        );
        assert_eq!(
            kind(
                "chromium",
                &d(Some("https://music.youtube.com/watch?v=x"), false)
            ),
            Some(Kind::Music)
        );
        assert_eq!(
            kind(
                "brave",
                &d(Some("https://artist.bandcamp.com/album/a"), false)
            ),
            Some(Kind::Music)
        );
        assert_eq!(kind("chrome", &d(None, true)), Some(Kind::Music));
        // A browser's .webm is still decided by the page.
        assert_eq!(
            kind("firefox", &d(Some("https://example.org/clip.webm"), false)),
            Some(Kind::Video)
        );
        // Players nobody knows are most likely music apps when they say
        // what they play; one that says nothing is neither.
        let song = Described {
            has_artist: true,
            ..Described::default()
        };
        let timed = Described {
            has_length: true,
            ..Described::default()
        };
        assert_eq!(kind("someradio", &song), Some(Kind::Music));
        assert_eq!(kind("someradio", &timed), Some(Kind::Music));
        assert_eq!(kind("someradio", &none), None);
    }

    #[test]
    fn image_viewers_and_pictures_are_not_music() {
        let none = Described::default();
        // Gwenview's slideshow player, with a picture or with nothing.
        assert_eq!(kind("gwenview", &none), None);
        assert_eq!(
            kind(
                "gwenview",
                &d(Some("file:///home/j/Pictures/cat.jpg"), false)
            ),
            None
        );
        assert_eq!(kind("org.gnome.loupe", &none), None);
        assert_eq!(kind("eog", &none), None);
        assert_eq!(kind("image viewer", &none), None);
        // A picture is no song, whoever shows it.
        let picture = Described {
            url: Some("file:///home/j/Pictures/IMG_0001.HEIC".to_string()),
            has_artist: true,
            has_length: true,
            ..Described::default()
        };
        assert_eq!(kind("someviewer", &picture), None);
        // A video file in an image viewer is still a video.
        assert_eq!(
            kind(
                "gwenview",
                &d(Some("file:///home/j/Videos/trip.mp4"), false)
            ),
            Some(Kind::Video)
        );
        // Music players stay music.
        assert_eq!(kind("spotify", &none), Some(Kind::Music));
    }

    #[test]
    fn busctl_output_is_read() {
        let names = r#"{"type":"as","data":[["org.freedesktop.DBus","org.mpris.MediaPlayer2.spotify",":1.0","org.mpris.MediaPlayer2.firefox.instance_1_23"]]}"#;
        assert_eq!(
            players_from_names(names).unwrap(),
            [
                "org.mpris.MediaPlayer2.spotify",
                "org.mpris.MediaPlayer2.firefox.instance_1_23"
            ]
        );
        assert!(players_from_names("nonsense").is_err());
        assert!(is_playing(r#"{"type":"s","data":"Playing"}"#));
        assert!(!is_playing(r#"{"type":"s","data":"Paused"}"#));
        assert!(!is_playing(""));
        let meta = r#"{"type":"a{sv}","data":{"mpris:trackid":{"type":"o","data":"/t/1"},
            "xesam:title":{"type":"s","data":"A Title"},"xesam:artist":{"type":"as","data":["Someone"]},
            "xesam:album":{"type":"s","data":"Blue"},"xesam:url":{"type":"s","data":"https://open.spotify.com/track/1"}}}"#;
        let described = described_from_metadata(meta);
        assert_eq!(
            described,
            Described {
                url: Some("https://open.spotify.com/track/1".to_string()),
                has_album: true,
                has_artist: true,
                has_length: false,
            },
            "only the address and whether there is an album, artist and length are kept"
        );
        let timed = r#"{"type":"a{sv}","data":{"mpris:length":{"type":"x","data":215000000}}}"#;
        assert!(described_from_metadata(timed).has_length);
        assert_eq!(
            described_from_metadata(
                r#"{"type":"a{sv}","data":{"xesam:album":{"type":"s","data":" "}}}"#
            ),
            Described::default()
        );
    }

    #[test]
    fn pw_dump_counts_known_players_and_streams_that_say_what_they_carry() {
        let dump = r#"[
          {"id": 50, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
            "media.class": "Stream/Output/Audio", "application.process.id": 10,
            "application.process.binary": "mpv", "application.name": "mpv"}}},
          {"id": 51, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
            "media.class": "Stream/Output/Audio", "application.process.id": 11,
            "application.process.binary": "firefox", "application.name": "Firefox"}}},
          {"id": 52, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
            "media.class": "Stream/Output/Audio", "client.id": 70, "media.role": "Music"}}},
          {"id": 53, "type": "PipeWire:Interface:Node", "info": {"state": "suspended", "props": {
            "media.class": "Stream/Output/Audio", "application.process.id": 12,
            "application.process.binary": "rhythmbox"}}},
          {"id": 54, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
            "media.class": "Stream/Output/Audio", "application.process.id": 99,
            "application.process.binary": "spotify", "media.role": "Music"}}},
          {"id": 55, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
            "media.class": "Stream/Input/Audio", "application.process.id": 13,
            "application.process.binary": "vlc"}}},
          {"id": 56, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
            "media.class": "Stream/Output/Audio", "application.process.id": 14,
            "application.process.binary": "steam", "media.role": "Game"}}},
          {"id": 57, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
            "media.class": "Stream/Output/Audio", "application.process.id": 16,
            "application.process.binary": "gwenview", "media.role": "Music"}}},
          {"id": 58, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
            "media.class": "Stream/Output/Audio", "application.process.id": 17,
            "application.process.binary": "loupe", "application.name": "Image Viewer",
            "media.role": "Music"}}},
          {"id": 70, "type": "PipeWire:Interface:Client", "info": {"props": {
            "application.process.id": 15, "application.process.binary": "pw-play"}}}
        ]"#;
        let found = from_pw_dump(dump, 99, &Ignore::default()).unwrap();
        assert_eq!(
            describe(&found),
            "mpv (video: a video player); pw-play (music: the stream says music)"
        );
        let ignoring = from_pw_dump(dump, 1, &Ignore::new(&["MPV".to_string()])).unwrap();
        assert_eq!(
            ignoring
                .iter()
                .map(|p| p.program.as_str())
                .collect::<Vec<_>>(),
            ["pw-play", "spotify"]
        );
        assert!(from_pw_dump("{", 1, &Ignore::default()).is_err());
    }

    fn seen(kinds: &[Kind]) -> Probe {
        Probe::Seen(
            kinds
                .iter()
                .map(|&kind| Playing {
                    program: "p".to_string(),
                    kind,
                    because: "",
                })
                .collect(),
        )
    }

    #[test]
    fn music_starts_after_a_while_and_survives_the_gap_between_songs() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut watch = MediaWatch::new();
        assert_eq!(watch.observe(at(0), &seen(&[])), None);
        // A short sound is not music.
        assert_eq!(watch.observe(at(1), &seen(&[Kind::Music])), None);
        assert_eq!(watch.observe(at(2), &seen(&[])), None);
        assert_eq!(watch.observe(at(3), &seen(&[Kind::Music])), None);
        assert_eq!(
            watch.observe(at(6), &seen(&[Kind::Music])),
            Some(Media {
                music: true,
                video: false
            })
        );
        // Between two songs.
        assert_eq!(watch.observe(at(9), &seen(&[])), None);
        assert_eq!(watch.observe(at(11), &seen(&[Kind::Music])), None);
        // Paused for good.
        assert_eq!(watch.observe(at(14), &seen(&[])), None);
        assert_eq!(watch.observe(at(17), &seen(&[])), Some(Media::default()));
    }

    #[test]
    fn playback_going_at_the_first_look_counts_at_once_and_a_broken_look_ends_it() {
        let t0 = Instant::now();
        let mut watch = MediaWatch::new();
        assert_eq!(
            watch.observe(t0, &seen(&[Kind::Video])),
            Some(Media {
                music: false,
                video: true
            })
        );
        let broken = Probe::Unavailable("gone".to_string());
        assert_eq!(watch.observe(t0 + Duration::from_secs(3), &broken), None);
        assert_eq!(
            watch.observe(t0 + Duration::from_secs(12), &broken),
            Some(Media::default())
        );
    }

    #[test]
    fn a_full_screen_window_with_sound_is_a_film() {
        let stream = |program: &str, role: &str, pid: u32| Stream {
            program: program.into(),
            name: String::new(),
            role: role.into(),
            pid: Some(pid),
        };
        let window = |pid: u32, class: &str| FullWindow {
            pid: Some(pid),
            class: Some(class.into()),
        };
        let film = |streams: &[Stream], window: &FullWindow| {
            film_in_full_screen(streams, window).map(|playing| (playing.program, playing.kind))
        };
        let some = |program: &str| Some((program.to_string(), Kind::Video));
        let player = stream("Oddplayer", "", 7);
        assert_eq!(
            film(std::slice::from_ref(&player), &window(7, "x")),
            some("oddplayer")
        );
        // A sandboxed app or a browser's helper has another process.
        let helper = stream("firefox", "", 2);
        assert_eq!(
            film(&[helper], &window(9, "org.mozilla.firefox")),
            some("firefox")
        );
        // The window is an editor's, the sound another program's.
        assert_eq!(
            film(std::slice::from_ref(&player), &window(9, "code")),
            None
        );
        // A desktop that does not say whose window it is.
        assert_eq!(film(&[player], &FullWindow::default()), some("oddplayer"));
        for (program, role) in [
            ("oddgame", "Game"),
            ("Hades.exe", ""),
            ("wine64-preloader", ""),
            ("Discord", ""),
            ("spotify", ""),
            ("bell", "Notification"),
        ] {
            let stream = stream(program, role, 7);
            assert_eq!(film(&[stream], &window(7, program)), None, "{program}");
        }
    }
}
