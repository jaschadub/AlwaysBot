//! Taking control characters and terminal escape sequences out of text.
//!
//! What the bot keeps and later prints is not fully under the user's
//! control: notes, handed files and tool results all reach the model, so
//! their text can steer it into writing escape sequences that recolor the
//! screen, set the window title or, in some terminals, write the clipboard.
//! Facts, journal entries and the activity log are cleaned with
//! [`clean_controls`] when they are saved, and the command line cleans
//! again when it prints them.

use std::borrow::Cow;

const ESC: char = '\x1b';
const BEL: char = '\x07';
/// The one-character form of `ESC [` (C1 CSI).
const CSI: char = '\u{9b}';
/// The one-character form of `ESC ]` (C1 OSC).
const OSC: char = '\u{9d}';
/// The one-character string terminator (C1 ST).
const ST: char = '\u{9c}';
/// The C1 controls that, like OSC, start a string ended by ST: DCS, SOS,
/// PM and APC.
const C1_STRINGS: [char; 4] = ['\u{90}', '\u{98}', '\u{9e}', '\u{9f}'];

/// `text` without terminal escape sequences and without any other control
/// character except newline and tab.
///
/// A whole sequence goes, not just its escape character, so
/// `"\x1b[31mRED\x1b[0m"` becomes `"RED"` rather than `"[31mRED[0m"`:
///
/// * CSI: `ESC [` or the single character 0x9B, parameters, and a final
///   byte from `@` to `~`;
/// * OSC, DCS, SOS, PM and APC: `ESC ]` (or `ESC P`, `ESC X`, `ESC ^`,
///   `ESC _`, or their single-character C1 forms) up to BEL or `ESC \`;
/// * any other escape: `ESC` and the one character after it.
///
/// A sequence that is never finished takes the rest of the text with it,
/// as it would on a terminal. The other C0 and C1 controls, DEL and the
/// Unicode bidirectional embedding, override and isolate controls (which
/// can make printed text read differently from what it is) are removed
/// one by one.
pub fn clean_controls(text: &str) -> Cow<'_, str> {
    if !text.chars().any(unsafe_char) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            ESC => match chars.next() {
                Some('[') => skip_csi(&mut chars),
                Some(']' | 'P' | 'X' | '^' | '_') => skip_string(&mut chars),
                // ESC and the one character after it.
                _ => {}
            },
            CSI => skip_csi(&mut chars),
            OSC => skip_string(&mut chars),
            c if C1_STRINGS.contains(&c) => skip_string(&mut chars),
            c if unsafe_char(c) => {}
            c => out.push(c),
        }
    }
    Cow::Owned(out)
}

/// Whether `c` is taken out of text: every control character but newline
/// and tab, and the bidirectional controls.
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

/// Skips a CSI sequence after its introducer: parameter and intermediate
/// bytes, then the final byte. Anything else, such as a newline, ends it
/// early and is kept.
fn skip_csi(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while let Some(&c) = chars.peek() {
        match c {
            // Parameter and intermediate bytes.
            '\x20'..='\x3f' => {
                chars.next();
            }
            // The final byte.
            '\x40'..='\x7e' => {
                chars.next();
                return;
            }
            _ => return,
        }
    }
}

/// Skips a string sequence (OSC, DCS and the like) after its introducer,
/// up to and including BEL, ST or `ESC \`.
fn skip_string(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while let Some(c) = chars.next() {
        match c {
            BEL | ST => return,
            ESC => {
                if chars.peek() == Some(&'\\') {
                    chars.next();
                }
                return;
            }
            _ => {}
        }
    }
}

/// Where an escape sequence that is not finished yet starts at the end of
/// `text`, for text that arrives in pieces: the cut keeps a sequence whole
/// until the piece that finishes it arrives, so [`clean_controls`] can take
/// all of it out. `None` when `text` ends outside any sequence.
pub fn unfinished_escape(text: &str) -> Option<usize> {
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let finished = match c {
            ESC => match chars.next() {
                None => false,
                Some((_, '[')) => csi_ends(&mut chars),
                Some((_, ']' | 'P' | 'X' | '^' | '_')) => string_ends(&mut chars),
                Some(_) => true,
            },
            CSI => csi_ends(&mut chars),
            c if c == OSC || C1_STRINGS.contains(&c) => string_ends(&mut chars),
            _ => true,
        };
        if !finished {
            return Some(at);
        }
    }
    None
}

fn csi_ends(chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>) -> bool {
    while let Some(&(_, c)) = chars.peek() {
        chars.next();
        if !('\x20'..='\x3f').contains(&c) {
            return true;
        }
    }
    false
}

fn string_ends(chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>) -> bool {
    while let Some((_, c)) = chars.next() {
        match c {
            BEL | ST => return true,
            // `ESC \`, or an ESC that starts something else: either way
            // this string is over, once the next character is here.
            ESC => return chars.next().is_some(),
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::{clean_controls, unfinished_escape};

    #[test]
    fn whole_escape_sequences_are_removed() {
        let text = "before \x1b[31mRED\x1b[0m \x1b]0;pwned-title\x07 after";
        assert_eq!(clean_controls(text), "before RED  after");
        // OSC ended by ESC \, and the C1 forms.
        assert_eq!(clean_controls("a\x1b]52;c;aGk=\x1b\\b"), "ab");
        assert_eq!(clean_controls("a\u{9b}31mb"), "ab");
        assert_eq!(clean_controls("a\u{9d}0;t\u{9c}b"), "ab");
        // ESC and one character.
        assert_eq!(clean_controls("a\x1b7b\x1bc"), "ab");
        // A sequence that is never finished takes the rest.
        assert_eq!(clean_controls("a\x1b]0;title"), "a");
        assert_eq!(clean_controls("a\x1b"), "a");
    }

    #[test]
    fn other_controls_are_removed_one_by_one() {
        assert_eq!(clean_controls("a\rb\x08c\x7fd\u{85}e"), "abcde");
        // A CSI cut short by a newline keeps the newline.
        assert_eq!(clean_controls("a\x1b[3\nb"), "a\nb");
    }

    #[test]
    fn bidi_overrides_are_removed() {
        assert_eq!(clean_controls("file\u{202E}txt.exe"), "filetxt.exe");
        assert_eq!(clean_controls("a\u{2066}b\u{2069}"), "ab");
    }

    #[test]
    fn ordinary_text_is_kept_as_it_is() {
        let text = "Hello, wörld! 你好 — שלום [happy] [remember: x]\n\tcode";
        assert!(matches!(
            clean_controls(text),
            std::borrow::Cow::Borrowed(_)
        ));
        assert_eq!(clean_controls(text), text);
    }

    #[test]
    fn an_unfinished_sequence_at_the_end_is_found() {
        assert_eq!(unfinished_escape("plain"), None);
        assert_eq!(unfinished_escape("a\x1b[31mb"), None);
        assert_eq!(unfinished_escape("ab\x1b"), Some(2));
        assert_eq!(unfinished_escape("ab\x1b[3"), Some(2));
        assert_eq!(unfinished_escape("ab\x1b]0;ti"), Some(2));
        assert_eq!(unfinished_escape("ab\x1b]0;t\x1b"), Some(2));
        assert_eq!(unfinished_escape("ab\x1b]0;t\x07c"), None);
        assert_eq!(unfinished_escape("a\x1b[0mb\u{9b}"), Some(6));
    }
}
