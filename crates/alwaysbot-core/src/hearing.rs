//! What speech recognition is told to expect, so the bot's name and the
//! user's own words are spelled right instead of misheard ("Pixel", not
//! "pickle"; "Hyprland", not "hyper land").

use crate::config::Config;

/// Most words passed on: Whisper reads at most 224 prompt tokens, and a
/// long list makes it slower and more likely to repeat the list back.
const MAX_WORDS: usize = 40;

/// The words to expect, as Whisper's initial prompt: the bot's name and
/// `voice.words`, comma separated, each once. Empty when there are none.
pub fn prompt(config: &Config) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut add = |word: &str| {
        let word = clean(word);
        if !word.is_empty() && !words.iter().any(|w| w.eq_ignore_ascii_case(&word)) {
            words.push(word);
        }
    };
    add(&config.bot.name);
    for word in &config.voice.words {
        add(word);
    }
    words.truncate(MAX_WORDS);
    if words.is_empty() {
        return String::new();
    }
    format!("{}.", words.join(", "))
}

/// One word or name as it should be spelled, without characters that could
/// read as an instruction or a marker to Whisper.
fn clean(word: &str) -> String {
    let kept: String = word
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '\'' | '-' | '.'))
        .take(40)
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How sure speech recognition has to be of a transcript, as the mean log
/// probability of its words. Whisper's own bar for a failed decode (-1.0):
/// real requests, even one-word answers through a quiet webcam
/// microphone, measured -0.75 at worst; words made out of music, a click
/// or a gasp measured -1.2 to -1.4.
pub const LEAST_SURENESS: f32 = -1.0;

/// Captions Whisper learned from videos and writes over music, noise or
/// silence. Nobody asks their desktop buddy these.
const CAPTION_LINES: &[&str] = &[
    "thanks for watching",
    "thank you for watching",
    "thank you so much for watching",
    "please subscribe",
    "like and subscribe",
    "subscribe to my channel",
    "subtitles by",
    "captions by",
    "transcribed by",
    "transcription by",
    "amara org",
    "see you in the next video",
    "see you next time",
];

/// `text` without the sounds speech recognition writes down instead of
/// words: "*sigh*", "*mumbles*", "[BLANK_AUDIO]", "(laughs)", "♪". They are
/// never something to answer, so no brain ever sees them. What is left is
/// trimmed; nothing is left when the line was only such marks.
pub fn without_sound_labels(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut closing: Option<char> = None;
    for c in text.chars() {
        match closing {
            Some(end) if c == end => closing = None,
            Some(_) => {}
            None => match c {
                '*' => closing = Some('*'),
                '[' => closing = Some(']'),
                '(' => closing = Some(')'),
                '♪' | '♫' => {}
                _ => kept.push(c),
            },
        }
    }
    if closing.is_some() {
        // An opening mark never closed: keep the line as it was heard,
        // without the marks.
        kept = text
            .chars()
            .filter(|c| !matches!(c, '*' | '♪' | '♫'))
            .collect();
    }
    let kept = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    let kept = kept.trim_matches(|c: char| c.is_whitespace() || c == ',' || c == '-');
    if kept.chars().any(char::is_alphanumeric) {
        kept.to_string()
    } else {
        String::new()
    }
}

/// Why a transcript is most likely not something the user said, but
/// speech recognition making words out of noise, music or a click; `None`
/// when it reads as speech. `sureness` is the recognizer's mean log
/// probability of the words, when it tells.
pub fn not_speech(text: &str, sureness: Option<f32>) -> Option<&'static str> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .map(str::to_lowercase)
        .collect();
    if words.is_empty() {
        // Only marks: "...", "♪", "-".
        return (!text.trim().is_empty()).then_some("no words in it");
    }
    if sureness.is_some_and(|s| s < LEAST_SURENESS) {
        return Some("speech recognition was unsure of it");
    }
    let joined = words.join(" ");
    if joined == "you" || CAPTION_LINES.iter().any(|line| joined.contains(line)) {
        return Some("a caption Whisper writes over noise");
    }
    // One word over and over ("Sm SM SM SM TO SM Qu"): the recognizer
    // stuck on a sound, not a request.
    if words.len() >= 4 {
        let most = words
            .iter()
            .map(|w| words.iter().filter(|o| *o == w).count())
            .max()
            .unwrap_or(0);
        if most * 2 > words.len() {
            return Some("one word repeated");
        }
    }
    // A short phrase over and over ("Thank you. Thank you. Thank you.").
    for n in 2..=3 {
        if words.len() >= 3 * n
            && words.len().is_multiple_of(n)
            && words.chunks(n).all(|chunk| chunk == &words[..n])
        {
            return Some("one phrase repeated");
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_made_into_words_is_told_from_speech() {
        for (text, sureness) in [
            ("Sm SM SM SM TO SM Qu", Some(-0.4)),
            ("you", None),
            ("Thanks for watching!", Some(-0.2)),
            ("Subtitles by the Amara.org community", Some(-0.3)),
            ("...", None),
            ("\u{266a}", None),
            ("directional.", Some(-1.41)),
            ("The 8-port left land is just like in it.", Some(-1.2)),
            ("Thank you. Thank you. Thank you. Thank you.", Some(-0.1)),
        ] {
            assert!(not_speech(text, sureness).is_some(), "{text}");
        }
        for (text, sureness) in [
            ("What is the weather like tomorrow?", Some(-0.09)),
            ("yes.", Some(-0.73)),
            ("Stop.", Some(-0.39)),
            ("Thank you.", Some(-0.26)),
            ("No, no, I meant the other one.", None),
            ("Remind me to call my mother at 5.", Some(-0.16)),
            ("42", None),
            ("", None),
            ("What do you think about you and you?", None),
        ] {
            assert_eq!(not_speech(text, sureness), None, "{text}");
        }
    }

    #[test]
    fn sound_labels_are_taken_out() {
        assert_eq!(without_sound_labels("*mumbles*"), "");
        assert_eq!(without_sound_labels("[BLANK_AUDIO]"), "");
        assert_eq!(without_sound_labels("(laughs) ♪"), "");
        assert_eq!(
            without_sound_labels("Yeah, you'd have to *sigh*"),
            "Yeah, you'd have to"
        );
        assert_eq!(
            without_sound_labels("(coughs) What time is it?"),
            "What time is it?"
        );
        assert_eq!(without_sound_labels("What is 2 * 3?"), "What is 2 3?");
        assert_eq!(without_sound_labels("Remind me at 5."), "Remind me at 5.");
    }

    #[test]
    fn names_the_bot_and_the_users_words() {
        let mut config = Config::default();
        config.bot.name = "Pixel".to_string();
        config.voice.words = vec![
            "Hyprland".to_string(),
            " Ollama ".to_string(),
            "pixel".to_string(),
            "[BLANK]".to_string(),
            String::new(),
        ];
        assert_eq!(prompt(&config), "Pixel, Hyprland, Ollama, BLANK.");
    }

    #[test]
    fn nothing_to_expect_is_an_empty_prompt() {
        let mut config = Config::default();
        config.bot.name = String::new();
        assert_eq!(prompt(&config), "");
    }

    #[test]
    fn long_lists_are_cut() {
        let mut config = Config::default();
        config.voice.words = (0..100).map(|i| format!("word{i}")).collect();
        assert_eq!(prompt(&config).split(", ").count(), MAX_WORDS);
    }
}
