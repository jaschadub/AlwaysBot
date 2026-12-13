//! What a character says, in its own words: the line it announces one of
//! its own moves with, such as a karate kid's "Hi-yah!".
//!
//! The lines live in an optional `lines.toml` beside the manifest, so that
//! versions of AlwaysBot from before lines load the pack as before. They
//! are plain text that the bot says (and the chat shows), so they are
//! checked like any other text a pack brings: short, no tags, no markup.

use serde::Deserialize;

/// The file beside `character.toml` that holds a pack's own lines.
pub const LINES: &str = "lines.toml";

/// Stands for the move's name in a line.
pub const MOVE_NAME: &str = "{move}";

/// At most this many lines of one kind; one is picked at random.
pub const MAX_LINES: usize = 8;
/// How long a line may be, in characters.
pub const LONGEST: usize = 80;

/// What a character says when it does one of its own moves and nothing
/// in its pack says otherwise.
pub const NEUTRAL_MOVE_LINES: &[&str] = &[
    "Watch this! My {move}.",
    "Here comes my {move}!",
    "Ta-da! My {move}.",
];

/// A pack's `lines.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinesFile {
    /// Said as it starts one of its own moves; `{move}` stands for the
    /// move's name, such as "Hi-yah! My {move}.".
    #[serde(default, rename = "move")]
    pub moves: Vec<String>,
}

/// Checks a `lines.toml`.
pub fn check_file(file: &LinesFile, problems: &mut Vec<String>) {
    if file.moves.len() > MAX_LINES {
        problems.push(format!(
            "{LINES}: at most {MAX_LINES} move lines, not {}",
            file.moves.len()
        ));
    }
    for line in &file.moves {
        if let Some(problem) = line_problem(line) {
            problems.push(format!("{LINES}: move line {line:?}: {problem}"));
        }
    }
}

fn line_problem(line: &str) -> Option<String> {
    let text = line.trim();
    if text.is_empty() {
        return Some("it is empty".into());
    }
    if text.chars().count() > LONGEST {
        return Some(format!("keep it under {LONGEST} characters"));
    }
    // Brackets are the bot's own tags ([happy], [trick: kick]), and angle
    // brackets and backticks are markup: a pack's line must stay a line.
    // `{move}` is the one use of braces allowed.
    let bad = text
        .replace(MOVE_NAME, "")
        .chars()
        .find(|c| c.is_control() || matches!(c, '[' | ']' | '<' | '>' | '`' | '{' | '}'));
    if let Some(bad) = bad {
        return Some(format!("leave out {bad:?}"));
    }
    None
}

/// The line for doing `name`, one of the pack's own moves, picked by
/// `pick` from the pack's lines or else the neutral ones.
pub fn move_line(lines: &[String], name: &str, pick: u64) -> String {
    let own: Vec<&str> = lines
        .iter()
        .map(|line| line.trim())
        .filter(|line| line_problem(line).is_none())
        .collect();
    let from: &[&str] = if own.is_empty() {
        NEUTRAL_MOVE_LINES
    } else {
        &own
    };
    from[(pick % from.len() as u64) as usize].replace(MOVE_NAME, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pack_line_names_the_move() {
        let lines = vec!["Hi-yah! My {move}.".to_string()];
        assert_eq!(move_line(&lines, "kick", 3), "Hi-yah! My kick.");
    }

    #[test]
    fn without_lines_the_line_is_neutral() {
        let line = move_line(&[], "peek", 0);
        assert!(line.contains("peek") && !line.contains("Hi-yah"));
    }

    #[test]
    fn lines_with_tags_or_markup_are_refused() {
        for bad in ["[angry] grr", "<b>hi</b>", "", "{name}", &"a".repeat(81)] {
            let file = LinesFile {
                moves: vec![bad.to_string()],
            };
            let mut problems = Vec::new();
            check_file(&file, &mut problems);
            assert_eq!(problems.len(), 1, "{bad:?}");
        }
        let good = LinesFile {
            moves: vec!["Watch my {move}, partner!".into(), "Hoo! Hoo!".into()],
        };
        let mut problems = Vec::new();
        check_file(&good, &mut problems);
        assert!(problems.is_empty(), "{problems:?}");
        // A refused line is never said, even if it slipped through.
        assert!(!move_line(&["[angry] grr".into()], "kick", 0).contains('['));
    }
}
