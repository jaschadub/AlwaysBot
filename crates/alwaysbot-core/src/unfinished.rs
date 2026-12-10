//! Whether what the user said sounds like the start of a thought rather
//! than all of it, so the bot keeps listening instead of answering a
//! fragment ("What is ..."). Pure text rules; the voice side decides what
//! to do with them.

/// Words a finished sentence almost never ends on: joining words, articles,
/// prepositions and fillers.
const OPEN_ENDINGS: &[&str] = &[
    "and", "or", "but", "so", "because", "cause", "if", "then", "than", "that", "which", "who",
    "the", "a", "an", "my", "your", "our", "their", "his", "her", "its", "this", "these", "to",
    "of", "for", "with", "about", "from", "in", "on", "at", "into", "like", "as", "um", "uh", "er",
    "erm", "hmm", "well", "is", "are", "was", "what's", "whats", "what", "how", "why", "when",
    "where", "can", "could", "would", "should", "will", "do", "does", "did", "please",
];

/// Whether `text`, as speech recognition wrote it down, sounds cut off:
/// it trails off ("...", "-", a comma) or ends on a word a sentence does
/// not end on. A question mark or an exclamation mark counts as finished,
/// unless the last word is a filler.
pub fn sounds_unfinished(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() {
        return false;
    }
    if text.ends_with("...") || text.ends_with('…') || text.ends_with(',') || text.ends_with('-')
    {
        return true;
    }
    let asked = text.ends_with('?') || text.ends_with('!');
    let last = text
        .split_whitespace()
        .last()
        .unwrap_or_default()
        .trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
        .to_lowercase();
    let filler = matches!(last.as_str(), "um" | "uh" | "er" | "erm" | "hmm");
    if asked && !filler {
        return false;
    }
    OPEN_ENDINGS.contains(&last.as_str())
}

/// Whether `text` reads as a whole request, safe to answer after only a
/// short pause: it ends a sentence (".", "?" or "!") and does not sound
/// unfinished. Anything less waits for the user's full pause.
pub fn sounds_complete(text: &str) -> bool {
    let text = text.trim();
    let ends = text.ends_with(['.', '?', '!']) && !text.ends_with("...");
    ends && text.chars().any(char::is_alphanumeric) && !sounds_unfinished(text)
}

/// Puts what was said before a pause and what came after together.
pub fn joined(before: &str, after: &str) -> String {
    let before = before.trim().trim_end_matches(['.', '…']).trim_end();
    let after = after.trim();
    match (before.is_empty(), after.is_empty()) {
        (true, _) => after.to_string(),
        (_, true) => before.to_string(),
        _ => {
            format!("{before} {after}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_requests_end_a_sentence_and_do_not_trail_off() {
        assert!(sounds_complete("What's the weather tomorrow?"));
        assert!(sounds_complete("Yes."));
        assert!(sounds_complete(" Turn on do not disturb for two hours. "));
        assert!(!sounds_complete("What is the"));
        assert!(!sounds_complete("Remind me to call my mother and."));
        assert!(!sounds_complete("So..."));
        assert!(!sounds_complete("I was thinking,"));
        assert!(!sounds_complete("Set a timer for five minutes"));
        assert!(!sounds_complete("."));
        assert!(!sounds_complete(""));
    }

    #[test]
    fn fragments_sound_unfinished() {
        for text in [
            "What is",
            "What is...",
            "So I was thinking about the",
            "Can you tell me about,",
            "Remind me to call my",
            "What's the weather like in",
            "Um.",
            "Tell me, um?",
            "I want to -",
            "and",
        ] {
            assert!(sounds_unfinished(text), "{text}");
        }
    }

    #[test]
    fn whole_thoughts_do_not() {
        for text in [
            "What time is it?",
            "Tell me a joke.",
            "What did I write about the backup plan?",
            "Turn it off",
            "What is it?",
            "Thanks!",
            "",
            "Who are you?",
        ] {
            assert!(!sounds_unfinished(text), "{text}");
        }
    }

    #[test]
    fn parts_are_joined_into_one_sentence() {
        assert_eq!(
            joined("What is...", "The weather tomorrow?"),
            "What is The weather tomorrow?"
        );
        assert_eq!(
            joined("Remind me to call my", "Mom."),
            "Remind me to call my Mom."
        );
        assert_eq!(joined("So,", "I think so."), "So, I think so.");
        assert_eq!(joined("", "Hello."), "Hello.");
        assert_eq!(joined("What is", ""), "What is");
    }
}
