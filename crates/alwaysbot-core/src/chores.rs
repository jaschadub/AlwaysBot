//! Small jobs AlwaysBot does itself, without a model: "save this as a
//! note", "note that the boiler code is 4411", "mute until 3", "be quiet
//! for an hour", "you can talk again". Reminders have their own module
//! ([`crate::reminders`]); this one holds the rest.

use chrono::{DateTime, Duration, Local};

/// The longest note kept from one message.
pub const MAX_NOTE: usize = 4000;
/// How far ahead "mute until" may reach.
const MAX_MUTE_HOURS: i64 = 24;

/// A job asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chore {
    /// Save words as a note. `None` means "this": the bot's last answer.
    Note { text: Option<String> },
    /// Do-not-disturb until this time.
    MuteUntil(DateTime<Local>),
    /// Do-not-disturb until switched off.
    Mute,
    /// Do-not-disturb off.
    Unmute,
    /// A mute was asked for with a time that cannot be used; say why.
    CannotMute(String),
}

/// Reads a message for one of these jobs. `None` when it is not one.
pub fn understand(text: &str, now: DateTime<Local>) -> Option<Chore> {
    let lower = text.trim().to_lowercase();
    let lower = lower.trim_end_matches(['.', '!']).trim();
    let words = strip_opening(lower);
    note(text, words).or_else(|| mute(words, now))
}

fn strip_opening(text: &str) -> &str {
    let mut words = text;
    loop {
        let before = words;
        for opening in [
            "hey ",
            "ok ",
            "okay ",
            "please ",
            "can you ",
            "could you ",
            "would you ",
            "go ahead and ",
        ] {
            words = words.strip_prefix(opening).unwrap_or(words).trim_start();
        }
        if let Some((first, rest)) = words.split_once(", ") {
            if !first.is_empty() && first.len() <= 24 && !first.contains(' ') {
                words = rest.trim_start();
            }
        }
        if words == before {
            return words.trim_end_matches(" please").trim();
        }
    }
}

/// "save this as a note", "save that to my notes", "make a note of
/// that", "note that X", "take a note: X", "add a note: X", "jot down X".
fn note(original: &str, words: &str) -> Option<Chore> {
    const THIS: [&str; 12] = [
        "save this as a note",
        "save that as a note",
        "save this to my notes",
        "save that to my notes",
        "save this to notes",
        "save that to notes",
        "save this in my notes",
        "save that in my notes",
        "make a note of this",
        "make a note of that",
        "note this down",
        "note that down",
    ];
    if THIS.contains(&words) || words == "save it as a note" || words == "keep this as a note" {
        return Some(Chore::Note { text: None });
    }
    for opening in [
        "take a note:",
        "take a note",
        "add a note:",
        "add a note",
        "make a note:",
        "make a note that",
        "make a note",
        "new note:",
        "note:",
        "note that",
        "jot down",
        "write down",
        "save a note:",
        "save a note",
        "save this as a note:",
    ] {
        if let Some(rest) = words.strip_prefix(opening) {
            if !(rest.is_empty() || rest.starts_with([' ', ':', ','])) {
                continue;
            }
            let rest = rest.trim_start_matches([':', ',', ' ']).trim();
            if rest.is_empty() {
                return Some(Chore::Note { text: None });
            }
            // Keep the user's own capitals: take the same tail of the
            // original text.
            let kept = tail(original, rest.len());
            let kept: String = kept.chars().take(MAX_NOTE).collect();
            return Some(Chore::Note {
                text: Some(kept.trim().trim_end_matches(['.', '!']).trim().to_string()),
            });
        }
    }
    None
}

/// The last `len` bytes of the original text, falling back to the whole
/// text when lower-casing changed its length.
fn tail(original: &str, len: usize) -> String {
    let trimmed = original.trim().trim_end_matches(['.', '!']).trim_end();
    let trimmed = trimmed
        .strip_suffix(" please")
        .or_else(|| trimmed.strip_suffix(" Please"))
        .unwrap_or(trimmed);
    if trimmed.len() >= len && trimmed.is_char_boundary(trimmed.len() - len) {
        trimmed[trimmed.len() - len..].to_string()
    } else {
        trimmed.to_string()
    }
}

/// "mute until 3", "do not disturb until 3pm", "be quiet for an hour",
/// "mute for 20 minutes", "mute", "unmute", "you can talk again".
fn mute(words: &str, now: DateTime<Local>) -> Option<Chore> {
    if matches!(
        words,
        "unmute"
            | "unmute yourself"
            | "you can talk again"
            | "you can speak again"
            | "do not disturb off"
            | "dnd off"
            | "turn off do not disturb"
            | "turn do not disturb off"
            | "stop do not disturb"
    ) {
        return Some(Chore::Unmute);
    }
    let mut rest = None;
    for opening in [
        "mute yourself",
        "mute",
        "be quiet",
        "stay quiet",
        "keep quiet",
        "go quiet",
        "do not disturb",
        "don't disturb me",
        "do not disturb me",
        "dnd",
        "turn on do not disturb",
        "do not disturb on",
        "hush",
        "shush",
        "silence",
    ] {
        if let Some(after) = words.strip_prefix(opening) {
            if after.is_empty() || after.starts_with(' ') {
                rest = Some(after.trim());
                break;
            }
        }
    }
    let rest = rest?;
    if rest.is_empty() || rest == "please" {
        return Some(Chore::Mute);
    }
    let when = if let Some(t) = ["until ", "till ", "til "]
        .iter()
        .find_map(|p| rest.strip_prefix(p))
    {
        t
    } else if rest.starts_with("for ") {
        rest
    } else {
        // "mute the music" and the like are not for us.
        return None;
    };
    let due = crate::reminders::time_from(when, now)?;
    if due <= now {
        return Some(Chore::CannotMute("that time has passed".to_string()));
    }
    if due - now > Duration::hours(MAX_MUTE_HOURS) {
        return Some(Chore::CannotMute(format!(
            "I can be muted for up to {MAX_MUTE_HOURS} hours at a time; say \"mute\" for until you turn it off"
        )));
    }
    Some(Chore::MuteUntil(due))
}

/// A title for a note: its first words, at most eight.
pub fn note_title(text: &str) -> String {
    let first_line = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("Note");
    let words: Vec<&str> = first_line
        .trim_start_matches('#')
        .split_whitespace()
        .take(8)
        .collect();
    if words.is_empty() {
        "Note".to_string()
    } else {
        words.join(" ")
    }
}

/// A button for the user's music player, asked for in words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Music {
    Next,
    Previous,
    Pause,
    Play,
}

/// What a music button is called after a verb: "skip *this song*".
const SONG: [&str; 14] = [
    "song",
    "the song",
    "this song",
    "track",
    "the track",
    "this track",
    "this one",
    "it",
    "music",
    "the music",
    "playback",
    "the playback",
    "the player",
    "the tune",
];

/// "Save this song to my notes", "keep the album", "add this artist to my
/// notes": what of the song that plays goes into the notes.
pub fn keep_music(text: &str) -> Option<crate::canvas::music::Part> {
    use crate::canvas::music::Part;
    let lower = text.trim().to_lowercase();
    let words = strip_opening(lower.trim_end_matches(['.', '!', '?']).trim());
    let rest = [
        "save ",
        "keep ",
        "add ",
        "note down ",
        "write down ",
        "note ",
    ]
    .iter()
    .find_map(|verb| words.strip_prefix(verb))?;
    let (what, to_notes) = [" to my notes", " to the notes", " in my notes", " to notes"]
        .iter()
        .find_map(|end| rest.strip_suffix(end))
        .map_or((rest, false), |what| (what, true));
    // "add this song" alone may mean a playlist.
    if !to_notes && words.starts_with("add ") {
        return None;
    }
    let what = ["this ", "the ", "that ", "the current "]
        .iter()
        .find_map(|start| what.strip_prefix(start))?;
    match what.trim() {
        "song" | "track" | "tune" => Some(Part::Song),
        "album" | "record" => Some(Part::Album),
        "artist" | "band" | "singer" => Some(Part::Artist),
        _ => None,
    }
}

/// Words a music request is made of, for mending a one-letter slip.
const MUSIC_WORDS: [&str; 12] = [
    "play", "next", "skip", "song", "track", "music", "pause", "resume", "previous", "unpause",
    "playing", "continue",
];

/// A word one letter off from a music word (missing, extra, wrong or two
/// swapped letters) becomes that word. Short words are left alone, and so
/// are words that are music words already.
fn mend(word: &str) -> &str {
    if word.chars().count() < 3 || MUSIC_WORDS.contains(&word) {
        return word;
    }
    MUSIC_WORDS
        .iter()
        .find(|known| one_slip(word, known))
        .copied()
        .unwrap_or(word)
}

/// Whether `a` and `b` differ by one inserted, removed or changed letter,
/// or two neighboring letters swapped.
fn one_slip(a: &str, b: &str) -> bool {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (ra, rb) = (&a[start..], &b[start..]);
    let same_tail = |x: &[char], y: &[char]| x == y;
    match (ra.len() as isize) - (rb.len() as isize) {
        0 => {
            (!ra.is_empty() && same_tail(&ra[1..], &rb[1..]))
                || (ra.len() >= 2
                    && ra[0] == rb[1]
                    && ra[1] == rb[0]
                    && same_tail(&ra[2..], &rb[2..]))
        }
        1 => same_tail(&ra[1..], rb),
        -1 => same_tail(ra, &rb[1..]),
        _ => false,
    }
}

/// "next song", "skip this one", "play the previous track", "go back a
/// song", "pause the music", "resume", "play some music". Steers the
/// user's music player without a model, so it works with every brain.
/// `None` when the message is not one of these.
pub fn music(text: &str) -> Option<Music> {
    let lower = text.trim().to_lowercase();
    let lower = lower.trim_end_matches(['.', '!', '?']).trim();
    // Typed in a hurry: "pla next track", "skp this song".
    let mended = lower
        .split_whitespace()
        .map(mend)
        .collect::<Vec<_>>()
        .join(" ");
    let words = strip_opening(&mended);
    let words = words
        .strip_suffix(" for me")
        .unwrap_or(words)
        .trim_end_matches(" now")
        .trim();
    let after = |verb: &str| {
        words
            .strip_prefix(verb)
            .is_some_and(|rest| SONG.contains(&rest.trim()))
    };
    let one_of = |prefixes: &[&str], things: &[&str]| {
        prefixes.iter().any(|p| {
            things
                .iter()
                .any(|t| words == format!("{p}{t}").trim_start())
        })
    };
    const NEXT: [&str; 4] = ["next song", "next track", "next one", "next tune"];
    const PREVIOUS: [&str; 8] = [
        "previous song",
        "previous track",
        "previous one",
        "last song",
        "last track",
        "song before",
        "song before this one",
        "song before that",
    ];
    if after("skip ")
        || matches!(words, "skip" | "skip ahead" | "skip forward")
        || one_of(
            &[
                "",
                "play the ",
                "play ",
                "go to the ",
                "skip to the ",
                "on to the ",
                "play me the ",
            ],
            &NEXT,
        )
    {
        return Some(Music::Next);
    }
    if one_of(
        &[
            "",
            "play the ",
            "go back to the ",
            "go to the ",
            "back to the ",
        ],
        &PREVIOUS,
    ) || matches!(
        words,
        "go back a song"
            | "go back one song"
            | "go back a track"
            | "back a song"
            | "back one song"
            | "play the last song again"
            | "play the previous song again"
    ) {
        return Some(Music::Previous);
    }
    // "stop it" and "stop this one" are said to the bot itself, so a
    // stop has to name the music.
    let stop_music = words
        .strip_prefix("stop ")
        .is_some_and(|rest| SONG[..6].contains(&rest) || rest.contains("music"));
    if words == "pause" || after("pause ") || stop_music || words == "stop playing" {
        return Some(Music::Pause);
    }
    if matches!(
        words,
        "resume"
            | "unpause"
            | "play music"
            | "play some music"
            | "keep playing"
            | "continue playing"
            | "resume playing"
            | "start playing"
            | "start the music"
            | "start music"
            | "put the music back on"
            | "put some music on"
    ) || after("resume ")
        || after("unpause ")
        || after("continue ")
        || after("play the ")
    {
        return Some(Music::Play);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(h: u32, m: u32) -> DateTime<Local> {
        let day = chrono::NaiveDate::from_ymd_opt(2026, 3, 10).unwrap();
        Local
            .from_local_datetime(&day.and_hms_opt(h, m, 0).unwrap())
            .earliest()
            .unwrap()
    }

    #[test]
    fn saving_the_last_answer() {
        for said in [
            "save this as a note",
            "Save that to my notes.",
            "please make a note of that",
            "Pixel, save this as a note",
        ] {
            assert_eq!(
                understand(said, at(9, 0)),
                Some(Chore::Note { text: None }),
                "{said}"
            );
        }
    }

    #[test]
    fn saving_words_keeps_their_case() {
        assert_eq!(
            understand("Note that the Boiler code is 4411.", at(9, 0)),
            Some(Chore::Note {
                text: Some("the Boiler code is 4411".to_string())
            })
        );
        assert_eq!(
            understand("take a note: call Sam about the GPU", at(9, 0)),
            Some(Chore::Note {
                text: Some("call Sam about the GPU".to_string())
            })
        );
    }

    #[test]
    fn notes_need_the_words() {
        assert_eq!(understand("notebooks are expensive", at(9, 0)), None);
        assert_eq!(understand("what's in my notes", at(9, 0)), None);
    }

    #[test]
    fn mute_until_a_time() {
        assert_eq!(
            understand("mute until 3", at(13, 0)),
            Some(Chore::MuteUntil(at(15, 0)))
        );
        assert_eq!(
            understand("do not disturb until 3pm", at(9, 0)),
            Some(Chore::MuteUntil(at(15, 0)))
        );
        assert_eq!(
            understand("be quiet for an hour", at(9, 0)),
            Some(Chore::MuteUntil(at(10, 0)))
        );
        assert_eq!(
            understand("mute for 20 minutes", at(9, 0)),
            Some(Chore::MuteUntil(at(9, 20)))
        );
    }

    #[test]
    fn mute_and_unmute_without_a_time() {
        assert_eq!(understand("mute", at(9, 0)), Some(Chore::Mute));
        assert_eq!(understand("unmute", at(9, 0)), Some(Chore::Unmute));
        assert_eq!(
            understand("You can talk again.", at(9, 0)),
            Some(Chore::Unmute)
        );
    }

    #[test]
    fn not_every_mute_is_for_us() {
        assert_eq!(understand("mute the music", at(9, 0)), None);
        assert_eq!(understand("muted colors look nice", at(9, 0)), None);
        assert!(matches!(
            understand("mute for 3 days", at(9, 0)),
            Some(Chore::CannotMute(_))
        ));
    }

    #[test]
    fn titles() {
        assert_eq!(
            note_title("call Sam about the GPU"),
            "call Sam about the GPU"
        );
        assert_eq!(
            note_title("one two three four five six seven eight nine"),
            "one two three four five six seven eight"
        );
        assert_eq!(note_title(""), "Note");
    }

    #[test]
    fn music_buttons_in_words() {
        for (said, want) in [
            ("Play the next song.", Music::Next),
            ("next song please", Music::Next),
            ("Hey Pixel, skip this one", Music::Next),
            ("skip", Music::Next),
            ("can you skip this song", Music::Next),
            ("play the next track for me", Music::Next),
            ("go to the next song", Music::Next),
            ("previous song", Music::Previous),
            ("play the previous track", Music::Previous),
            ("go back a song", Music::Previous),
            ("pause", Music::Pause),
            ("pause the music", Music::Pause),
            ("stop the music!", Music::Pause),
            ("please pause it", Music::Pause),
            ("resume", Music::Play),
            ("resume the music", Music::Play),
            ("unpause", Music::Play),
            ("play some music", Music::Play),
            ("play the music", Music::Play),
            ("continue playing", Music::Play),
            ("pla next track", Music::Next),
            ("play the next track", Music::Next),
            ("next trak", Music::Next),
            ("plya the nxet song", Music::Next),
            ("skp this song", Music::Next),
            ("puase the music", Music::Pause),
            ("previos track", Music::Previous),
        ] {
            assert_eq!(music(said), Some(want), "{said}");
        }
    }

    #[test]
    fn not_every_play_or_stop_is_music() {
        for said in [
            "play a game with me",
            "what was the last song you heard",
            "stop the timer",
            "pause the reminder",
            "play the next level",
            "next",
            "skip the intro and tell me the answer",
            "why can't you play the next song",
            "mute",
            "stop it",
            "stop this one",
            "plan the next trip",
            "play the next text",
            "next steps",
        ] {
            assert_eq!(music(said), None, "{said}");
        }
    }

    #[test]
    fn the_song_that_plays_can_be_kept_in_the_notes() {
        use crate::canvas::music::Part;
        for (text, part) in [
            ("Save this song to my notes", Some(Part::Song)),
            ("save this track", Some(Part::Song)),
            ("please keep the album", Some(Part::Album)),
            ("add this artist to my notes.", Some(Part::Artist)),
            ("add this song", None),
            ("add this song to my playlist", None),
            ("save this to my notes", None),
            ("save the date", None),
        ] {
            assert_eq!(keep_music(text), part, "{text}");
        }
    }
}
