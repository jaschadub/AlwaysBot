//! Making text from a reply safe to print in a terminal.
//!
//! A reply is not fully under the user's control: notes, handed files and
//! tool results all reach the model, so their text can steer it into writing
//! escape sequences that recolor the screen, set the window title or, in
//! some terminals, write the clipboard. Everything a reply puts on a
//! terminal, and everything saved that is printed again later (facts, the
//! journal, the activity log), goes through [`clean`] first.

use std::borrow::Cow;

/// `text` without terminal escape sequences (the whole sequence, not just
/// its escape character) and without any other control character except
/// newline and tab, including C1 controls and the Unicode bidirectional
/// controls, which can make printed text read differently from what it is.
/// See [`alwaysbot_core::text::clean_controls`].
pub fn clean(text: &str) -> Cow<'_, str> {
    alwaysbot_core::text::clean_controls(text)
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn escape_sequences_are_removed_whole() {
        let reply = "before \x1b[31mRED\x1b[0m \x1b]0;pwned-title\x07 after";
        assert_eq!(clean(reply), "before RED  after");
        assert_eq!(clean("copy \x1b]52;c;aGk=\x1b\\ done"), "copy  done");
    }

    #[test]
    fn c1_controls_and_carriage_returns_are_removed() {
        assert_eq!(clean("a\u{9b}31mb\rc\x08d"), "abcd");
    }

    #[test]
    fn bidi_overrides_are_removed() {
        assert_eq!(clean("file\u{202E}txt.exe"), "filetxt.exe");
        assert_eq!(clean("a\u{2066}b\u{2069}"), "ab");
    }

    #[test]
    fn ordinary_text_is_kept_as_it_is() {
        let text = "Hello, wörld! 你好 — שלום\n\tcode";
        assert!(matches!(clean(text), std::borrow::Cow::Borrowed(_)));
        assert_eq!(clean(text), text);
    }
}
