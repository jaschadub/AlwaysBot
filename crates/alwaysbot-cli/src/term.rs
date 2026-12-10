//! Making text from a reply safe to print in a terminal.
//!
//! A reply is not fully under the user's control: notes, handed files and
//! tool results all reach the model, so their text can steer it into writing
//! escape sequences that recolor the screen, set the window title or, in
//! some terminals, write the clipboard. Everything a reply puts on a
//! terminal goes through [`clean`] first.

use std::borrow::Cow;

/// `text` with every control character removed except newline and tab,
/// including C1 controls (some terminals act on a bare 0x9B as an escape)
/// and the Unicode bidirectional embedding, override and isolate controls,
/// which can make printed text read differently from what it is.
pub fn clean(text: &str) -> Cow<'_, str> {
    if text.chars().all(|c| !unsafe_char(c)) {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(text.chars().filter(|&c| !unsafe_char(c)).collect())
    }
}

fn unsafe_char(c: char) -> bool {
    match c {
        '\n' | '\t' => false,
        // C0, DEL and C1.
        c if c.is_control() => true,
        // LRE, RLE, PDF, LRO, RLO and LRI, RLI, FSI, PDI.
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn escape_sequences_are_removed() {
        let reply = "before \x1b[31mRED\x1b[0m \x1b]0;pwned-title\x07 after";
        assert_eq!(clean(reply), "before [31mRED[0m ]0;pwned-title after");
        assert!(!clean(reply).contains('\x1b'));
    }

    #[test]
    fn c1_controls_and_carriage_returns_are_removed() {
        assert_eq!(clean("a\u{9b}31mb\rc\x08d"), "a31mbcd");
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
