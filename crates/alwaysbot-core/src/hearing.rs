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

#[cfg(test)]
mod tests {
    use super::*;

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
