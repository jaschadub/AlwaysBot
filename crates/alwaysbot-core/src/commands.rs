//! Chat commands: words typed with a slash in front, such as `/clear`.
//!
//! The bot handles these itself in every chat (the desktop face, the pet,
//! the terminal face and `alwaysbot chat`). They never reach a brain, so a
//! coding agent cannot mistake them for its own commands.

use std::fmt::Display;

use chrono::{DateTime, TimeZone};

/// A chat command the user typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Start the conversation fresh. Saved facts and summaries stay.
    Clear,
    /// Turn the private conversation on or off: while it is on nothing
    /// new is saved.
    Private,
    /// Switch between text-only chat (no microphone, no spoken replies)
    /// and voice. The front ends that have a voice handle it themselves.
    TextOnly,
    /// List the commands.
    Help,
    /// A slash word the bot does not know, without its slash.
    Unknown(String),
}

/// The commands `/help` lists, with what each does.
pub const COMMANDS: [(&str, &str); 4] = [
    (
        "/clear",
        "starts our conversation fresh; what you asked me to remember stays",
    ),
    (
        "/private",
        "turns a private conversation on or off; while it is on I save nothing",
    ),
    (
        "/text",
        "switches to typing only, with the microphone closed and my replies not spoken, \
         or back to voice",
    ),
    ("/help", "shows this list"),
];

/// Reads `text` as a command. Only a message that is a single slash word,
/// such as `/clear` or `/Help`, is one; `/usr/bin is a folder` or `/` are
/// ordinary messages for the brain.
pub fn parse(text: &str) -> Option<Command> {
    let word = text.trim().strip_prefix('/')?;
    if word.is_empty()
        || !word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    let word = word.to_ascii_lowercase();
    Some(match word.as_str() {
        "clear" | "reset" | "new" => Command::Clear,
        "help" | "commands" => Command::Help,
        "private" | "incognito" => Command::Private,
        "text" | "textonly" | "text-only" | "typing" => Command::TextOnly,
        _ => Command::Unknown(word),
    })
}

/// The bot's own answer to a command, with a mood tag. `count` is how many
/// messages `/clear` removed; for `/private` it is 1 when the private
/// conversation is now on and 0 when it is now off.
pub fn reply(command: &Command, count: usize) -> String {
    let cleared = count;
    match command {
        Command::Private if count > 0 => "[neutral] This conversation is private now. \
             I won't save anything we say: no conversation log, no facts, no summaries, \
             nothing in your notes. I still know what was saved before. \
             Type /private again to end it."
            .to_string(),
        Command::Private => "[happy] The private conversation is over and what we said in \
             it is gone. From now on I save our conversation again."
            .to_string(),
        // Only reached where there is no voice to switch, such as
        // `alwaysbot chat`; the faces and the pet answer it themselves.
        Command::TextOnly => "[neutral] We are typing here already, so there is nothing to \
             switch. In the desktop face, the pet and the terminal face, /text turns my \
             microphone and my voice off or on again; `alwaysbot text-only on` does it \
             from a terminal."
            .to_string(),
        Command::Clear if cleared == 0 => "[happy] We were already starting fresh. \
             There was nothing to clear, and what you asked me to remember is still saved."
            .to_string(),
        Command::Clear => "[happy] Fresh start! I cleared our conversation, so I won't see \
             any of it again. What you asked me to remember is still saved."
            .to_string(),
        Command::Help => {
            let list: Vec<String> = COMMANDS
                .iter()
                .map(|(name, what)| format!("{name} {what}"))
                .collect();
            format!(
                "[happy] Here is what you can type: {}. Anything else you just say to me.",
                list.join("; ")
            )
        }
        Command::Unknown(word) => {
            format!("[confused] I don't know /{word}. Type /help to see the commands I understand.")
        }
    }
}

/// What a front end with a voice says after switching text-only chat on
/// or off. `voice_back` says whether voice is coming back right away; it
/// does not where the voice files are missing or the face was started
/// without voice.
pub fn text_only_note(on: bool, voice_back: bool) -> String {
    match (on, voice_back) {
        (true, _) => "text-only chat is on: the microphone is closed and replies are not \
             spoken. Type /text again to turn voice back on."
            .to_string(),
        (false, true) => "text-only chat is off: voice is coming back".to_string(),
        (false, false) => "text-only chat is off; voice comes back once it is set up \
             (`alwaysbot doctor` says what is missing) and the face was not started \
             without it"
            .to_string(),
    }
}

/// Tells the bot that this conversation is private, so it does not promise
/// to remember anything.
pub const PRIVATE_NOTE: &str = "This conversation is private: AlwaysBot saves nothing \
    of it, not the messages, not facts, not summaries. Do not use [remember] tags and \
    do not promise to remember anything. If asked, say the conversation is private and \
    that /private ends it.";

/// Tells the bot that the user cleared the conversation `at`, so it knows
/// why it sees nothing older and can say so when asked.
pub fn cleared_note<Tz: TimeZone>(at: &DateTime<Tz>, now: &DateTime<Tz>) -> String
where
    Tz::Offset: Display,
{
    let when = if at.date_naive() == now.date_naive() {
        at.format("%H:%M").to_string()
    } else {
        at.format("%a %-d %b, %H:%M").to_string()
    };
    format!(
        "The user cleared your conversation at {when} with /clear, so you only see what \
         was said since then. That is expected. If they ask whether it was cleared, say \
         yes. What you remember about them was kept."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_slash_words() {
        assert_eq!(parse("/clear"), Some(Command::Clear));
        assert_eq!(parse("  /CLEAR \n"), Some(Command::Clear));
        assert_eq!(parse("/reset"), Some(Command::Clear));
        assert_eq!(parse("/help"), Some(Command::Help));
        assert_eq!(parse("/Private"), Some(Command::Private));
        assert_eq!(parse("/text"), Some(Command::TextOnly));
        assert_eq!(parse("/text-only"), Some(Command::TextOnly));
        assert_eq!(parse("/?"), None, "only letters, digits, - and _");
        assert_eq!(
            parse("/compact"),
            Some(Command::Unknown("compact".to_string()))
        );
    }

    #[test]
    fn ordinary_messages_are_not_commands() {
        assert_eq!(parse("clear"), None);
        assert_eq!(parse("please /clear"), None);
        assert_eq!(parse("/clear the table"), None);
        assert_eq!(parse("/usr/bin"), None);
        assert_eq!(parse("/"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn the_cleared_note_says_when() {
        use chrono::Utc;
        let at = Utc.with_ymd_and_hms(2026, 12, 6, 14, 5, 0).unwrap();
        let note = cleared_note(&at, &(at + chrono::Duration::minutes(3)));
        assert!(
            note.contains("cleared your conversation at 14:05"),
            "{note}"
        );
        let note = cleared_note(&at, &(at + chrono::Duration::days(1)));
        assert!(note.contains("at Sun 6 Dec, 14:05"), "{note}");
    }

    #[test]
    fn answers_in_the_first_person_with_a_mood() {
        let cleared = reply(&Command::Clear, 6);
        assert!(cleared.starts_with("[happy] "));
        assert!(cleared.contains("I cleared our conversation"));
        assert!(cleared.contains("remember is still saved"));
        assert!(reply(&Command::Clear, 0).contains("nothing to clear"));
        assert!(reply(&Command::Help, 0).contains("/clear starts our conversation fresh"));
        let unknown = reply(&Command::Unknown("compact".to_string()), 0);
        assert!(unknown.contains("/compact") && unknown.contains("/help"));
        assert!(reply(&Command::Private, 1).contains("won't save anything"));
        assert!(reply(&Command::Private, 0).contains("save our conversation again"));
        assert!(reply(&Command::Help, 0).contains("/private"));
        assert!(reply(&Command::Help, 0).contains("/text switches to typing only"));
        assert!(reply(&Command::TextOnly, 0).contains("alwaysbot text-only on"));
        assert!(text_only_note(true, false).contains("/text again"));
        for text in [cleared, reply(&Command::Help, 0)] {
            assert!(!text.contains("the user"), "{text}");
        }
    }
}
