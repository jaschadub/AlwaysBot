//! The second check on a wake word: speech recognition listens to the audio
//! the wake word detector matched, and the bot wakes only if it hears its
//! name. The detector compares sounds, so a cough, a laugh or a word on the
//! television that is shaped like the wake word can pass it; text cannot.

/// Gets the wake word's audio ready for speech recognition: quiet around
/// it, since Whisper often hears nothing in a clip of only a second.
pub fn prepare(word: &[f32]) -> Vec<f32> {
    let quiet = vec![0.0f32; crate::SAMPLE_RATE as usize / 2];
    let mut clip = Vec::with_capacity(word.len() + quiet.len() * 2);
    clip.extend_from_slice(&quiet);
    clip.extend_from_slice(word);
    clip.extend_from_slice(&quiet);
    clip
}

/// Greetings in front of a name, which say nothing about which bot is
/// meant.
const GREETINGS: &[&str] = &[
    "hey", "hi", "hello", "ok", "okay", "yo", "oi", "ey", "a", "hay", "he",
];

/// Decides whether recognized `text` holds the wake word: the bot's name
/// (or the wake phrase's own words, for a phrase without the name), spelled
/// closely enough. Speech recognition spells names it does not know in
/// many ways, so this goes by letters and by sound, not exact words.
pub fn hears_wake_word(text: &str, wake_phrase: &str, name: &str) -> bool {
    let heard = words(text);
    if heard.is_empty() {
        return false;
    }
    let mut targets: Vec<String> = words(name);
    let phrase_words: Vec<String> = words(wake_phrase)
        .into_iter()
        .filter(|w| !GREETINGS.contains(&w.as_str()))
        .collect();
    if !phrase_words.is_empty() {
        targets.push(phrase_words.join(""));
    }
    targets.retain(|t| t.len() >= 2);
    if targets.is_empty() {
        // A phrase of greetings only: anything recognized will do.
        return true;
    }
    // Names are often split ("no va") or run together ("heynova"). Words
    // joined here have to match more closely, or "no way" would pass.
    let mut candidates: Vec<(String, bool)> = heard.iter().map(|w| (w.clone(), false)).collect();
    for pair in heard.windows(2) {
        candidates.push((pair.concat(), true));
    }
    for triple in heard.windows(3) {
        candidates.push((triple.concat(), true));
    }
    for word in &heard {
        for greeting in GREETINGS {
            if let Some(rest) = word.strip_prefix(greeting) {
                if rest.len() >= 2 {
                    candidates.push((rest.to_string(), false));
                }
            }
        }
    }
    // A greeting and the name heard as one word ("hainova"): its end.
    for word in &heard {
        for target in &targets {
            let keep = target.chars().count();
            let chars: Vec<char> = word.chars().collect();
            if chars.len() > keep + 1 {
                let end: String = chars[chars.len() - keep..].iter().collect();
                candidates.push((end, false));
            }
        }
    }
    targets.iter().any(|target| {
        candidates
            .iter()
            .any(|(c, joined)| sounds_like(c, target, *joined))
    })
}

/// Lowercase words of letters and digits.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn sounds_like(heard: &str, target: &str, strict: bool) -> bool {
    if heard == target {
        return true;
    }
    let close = |a: &str, b: &str, at_least: f32| {
        let longest = a.chars().count().max(b.chars().count());
        longest > 0 && 1.0 - levenshtein(a, b) as f32 / longest as f32 >= at_least
    };
    let (key_a, key_b) = (sound_key(heard), sound_key(target));
    let (letters, sound) = if strict { (0.75, 1.0) } else { (0.6, 0.75) };
    close(heard, target, letters) || (key_a.len() >= 2 && close(&key_a, &key_b, sound))
}

/// A rough key for how a word sounds in English: letters that sound alike
/// are merged, vowels after the first letter dropped, repeats collapsed.
fn sound_key(word: &str) -> String {
    let lower = word.to_lowercase();
    let replaced = lower
        .replace("ph", "f")
        .replace("ck", "k")
        .replace("sh", "s")
        .replace("ch", "k")
        .replace("th", "t");
    let mut key = String::new();
    for (i, c) in replaced.chars().enumerate() {
        let mapped = match c {
            'a' | 'e' | 'i' | 'o' | 'u' | 'y' | 'h' | 'w' if i > 0 => continue,
            'a' | 'e' | 'i' | 'o' | 'u' | 'y' => 'a',
            'c' | 'k' | 'q' | 'g' | 'j' => 'k',
            's' | 'z' | 'x' => 's',
            'f' | 'v' => 'f',
            'd' | 't' => 't',
            'b' | 'p' => 'p',
            'm' | 'n' => 'n',
            other => other,
        };
        if !key.ends_with(mapped) {
            key.push(mapped);
        }
    }
    key
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let substitution = previous[j] + usize::from(ca != cb);
            current[j + 1] = substitution.min(previous[j + 1] + 1).min(current[j] + 1);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hears_the_name_however_it_is_spelled() {
        for text in [
            "Hey Nova.",
            "hey nova what time is it",
            "Heynova",
            "Hey no va",
            "Hey Novah!",
            "Hay, Nova?",
            "Hainova.",
            "Hengova, Hengova.",
            "Kingova, what is-?",
        ] {
            assert!(hears_wake_word(text, "hey nova", "Nova"), "{text}");
        }
    }

    #[test]
    fn other_words_and_nothing_do_not_count() {
        for text in [
            "",
            "[BLANK_AUDIO]",
            "Thank you.",
            "Hey, how are you?",
            "Okay.",
            "No way.",
            "over there",
        ] {
            assert!(!hears_wake_word(text, "hey nova", "Nova"), "{text}");
        }
    }

    #[test]
    fn a_custom_phrase_counts_by_its_own_words() {
        assert!(hears_wake_word("Okay computer", "okay computer", "Pixel"));
        assert!(hears_wake_word("Hey Pixel", "okay computer", "Pixel"));
        assert!(!hears_wake_word("Okay then", "okay computer", "Pixel"));
    }

    #[test]
    fn longer_names_allow_more_slips() {
        assert!(hears_wake_word(
            "Hey Bartholomew",
            "hey bartholomew",
            "Bartholomew"
        ));
        assert!(hears_wake_word(
            "Hey Bartolomeo",
            "hey bartholomew",
            "Bartholomew"
        ));
        assert!(!hears_wake_word(
            "Hey brother",
            "hey bartholomew",
            "Bartholomew"
        ));
    }
}
