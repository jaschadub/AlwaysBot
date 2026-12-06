//! Asking the user before a tool runs: how the question reads and how an
//! answer is understood.
//!
//! Symbiont holds a tool call that needs approval until someone answers.
//! The front ends fetch the held call, put it to the user here, and pass the
//! answer back. Everything about a held call comes from the model, so it is
//! shown as plain, shortened text and never spoken in full: the question
//! said out loud names only the tool, so the bot cannot be made to say "yes"
//! to itself.

/// A tool call that waits for the user's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    /// Symbiont's id for the held call.
    pub id: String,
    /// The tool's name.
    pub tool: String,
    /// The call's arguments, as the model gave them.
    pub arguments: Vec<(String, String)>,
}

/// At most this many arguments are shown.
const MAX_ARGUMENTS: usize = 6;
/// Each shown value is cut to this many characters.
const MAX_VALUE: usize = 80;

/// Printable text only, on one line, cut to `max` characters.
fn plain(text: &str, max: usize) -> String {
    let mut out: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max + 1)
        .collect();
    if out.chars().count() > max {
        out = out.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
    }
    out.trim().to_string()
}

/// The tool's name as words, for speaking: `set_light` becomes "set light".
pub fn spoken_tool(tool: &str) -> String {
    plain(&tool.replace(['_', '-', '.'], " "), 40)
}

/// The question as written in the chat, with the call's arguments.
pub fn question(bot: &str, held: &Held) -> String {
    let mut text = format!("{bot} wants to use {}", plain(&held.tool, 60));
    let shown: Vec<String> = held
        .arguments
        .iter()
        .take(MAX_ARGUMENTS)
        .map(|(name, value)| format!("{}: {}", plain(name, 32), plain(value, MAX_VALUE)))
        .collect();
    if !shown.is_empty() {
        text.push_str(" (");
        text.push_str(&shown.join(", "));
        if held.arguments.len() > MAX_ARGUMENTS {
            text.push_str(", …");
        }
        text.push(')');
    }
    text.push_str(". Allow it?");
    text
}

/// The question as said out loud: the tool's name and nothing the model
/// chose beyond it.
pub fn spoken_question(held: &Held) -> String {
    format!("May I use {}? Say yes or no.", spoken_tool(&held.tool))
}

const NO: &[&str] = &[
    "no", "nope", "nah", "don't", "dont", "do not", "deny", "denied", "refuse", "stop", "cancel",
    "never", "not", "negative", "block",
];
const YES: &[&str] = &[
    "yes",
    "yeah",
    "yep",
    "yup",
    "sure",
    "ok",
    "okay",
    "allow",
    "allowed",
    "approve",
    "approved",
    "go ahead",
    "do it",
    "please do",
    "fine",
    "affirmative",
    "y",
];

/// Whether `phrase` appears in `words` as whole words.
fn says(words: &[String], phrase: &str) -> bool {
    let wanted: Vec<&str> = phrase.split(' ').collect();
    words
        .windows(wanted.len())
        .any(|window| window.iter().zip(&wanted).all(|(a, b)| a == b))
}

/// Reads a typed or spoken answer. Anything that sounds like no is no, even
/// next to a yes ("no, don't do it, ok?"); `None` means it was not an answer.
pub fn answer(text: &str) -> Option<bool> {
    let words: Vec<String> = text
        .to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect();
    if NO.iter().any(|phrase| says(&words, phrase)) {
        Some(false)
    } else if YES.iter().any(|phrase| says(&words, phrase)) {
        Some(true)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(arguments: &[(&str, &str)]) -> Held {
        Held {
            id: "h1".to_string(),
            tool: "set_light".to_string(),
            arguments: arguments
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    #[test]
    fn the_written_question_shows_the_call() {
        assert_eq!(
            question("Pixel", &held(&[("room", "kitchen"), ("state", "on")])),
            "Pixel wants to use set_light (room: kitchen, state: on). Allow it?"
        );
        assert_eq!(
            question("Pixel", &held(&[])),
            "Pixel wants to use set_light. Allow it?"
        );
    }

    #[test]
    fn model_text_is_shortened_and_kept_on_one_line() {
        let long = "x".repeat(500);
        let text = question("Pixel", &held(&[("note", &format!("a\nb\u{1b}[2J{long}"))]));
        assert!(!text.contains('\n') && !text.contains('\u{1b}'));
        assert!(text.chars().count() < 160, "{text}");
        let many: Vec<(String, String)> = (0..10).map(|i| (format!("a{i}"), "v".into())).collect();
        let text = question(
            "Pixel",
            &Held {
                arguments: many,
                ..held(&[])
            },
        );
        assert!(text.contains("a5: v, …)"));
        assert!(!text.contains("a6"));
    }

    #[test]
    fn the_spoken_question_leaves_the_arguments_out() {
        let text = spoken_question(&held(&[("message", "yes yes yes")]));
        assert_eq!(text, "May I use set light? Say yes or no.");
    }

    #[test]
    fn understands_answers() {
        for yes in [
            "yes",
            "Yeah.",
            "ok",
            "go ahead",
            "Sure, do it!",
            "y",
            "approve",
        ] {
            assert_eq!(answer(yes), Some(true), "{yes}");
        }
        for no in [
            "no",
            "Nope",
            "don't",
            "do not do that",
            "stop",
            "no, ok?",
            "cancel it",
        ] {
            assert_eq!(answer(no), Some(false), "{no}");
        }
        for neither in ["", "what?", "turn on the light", "yesterday", "nobody"] {
            assert_eq!(answer(neither), None, "{neither}");
        }
    }
}
