//! How the Info Sheet looks: plain, rolled paper, a terminal, a parchment
//! note or a hanging scroll. A character can bring the one that suits it,
//! the way it brings its accent color, and the user can pick another in
//! the settings window.
//!
//! A pack names its style in an optional `sheet.toml` beside the manifest,
//! so that versions of AlwaysBot from before sheet styles load the pack as
//! before. The file is read leniently: a key or a style from a newer
//! version is left alone at run time (the sheet is plain), and only the
//! pack checks point it out.

use serde::Deserialize;

/// The file beside `character.toml` that names a pack's sheet style.
pub const SHEET: &str = "sheet.toml";

/// The choice that takes the character's own style.
pub const CHARACTER: &str = "character";

/// A style the sheet can wear: its name in the configuration and in a
/// pack, and its name in the settings window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    pub id: &'static str,
    pub label: &'static str,
}

/// The styles, in the order the settings window shows them. Plain is the
/// sheet of a character that names none.
pub const STYLES: [Style; 5] = [
    Style {
        id: "plain",
        label: "Plain",
    },
    Style {
        id: "paper",
        label: "Rolled paper",
    },
    Style {
        id: "terminal",
        label: "Terminal",
    },
    Style {
        id: "parchment",
        label: "Parchment note",
    },
    Style {
        id: "scroll",
        label: "Hanging scroll",
    },
];

/// The style when nothing else gives one.
pub const DEFAULT: &str = STYLES[0].id;

/// A pack's `sheet.toml`. Unknown keys are ignored, so a file written for
/// a newer version still loads.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct SheetFile {
    /// One of [`STYLES`].
    #[serde(default)]
    pub style: Option<String>,
}

/// Whether `id` names a style this version knows.
pub fn known(id: &str) -> bool {
    STYLES.iter().any(|style| style.id == id)
}

/// Whether `id` is something the user may choose: a style or the
/// character's own.
pub fn choice_ok(id: &str) -> bool {
    id == CHARACTER || known(id)
}

/// Checks a `sheet.toml` the way the pack checks and the store do.
pub fn check_file(file: &SheetFile, problems: &mut Vec<String>) {
    if let Some(style) = &file.style {
        if !known(style) {
            let names: Vec<&str> = STYLES.iter().map(|style| style.id).collect();
            problems.push(format!(
                "{SHEET}: style {style:?} is not one of {}",
                names.join(", ")
            ));
        }
    }
}

/// The style the sheet wears: the user's choice, or the character's when
/// the choice is "character" (or a name this version does not know, from
/// a newer one), or plain.
pub fn resolve(choice: &str, pack: Option<&str>) -> &'static str {
    let named = |id: &str| STYLES.iter().find(|style| style.id == id).map(|s| s.id);
    if choice != CHARACTER {
        if let Some(id) = named(choice) {
            return id;
        }
    }
    pack.and_then(named).unwrap_or(DEFAULT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_users_choice_wins_over_the_characters() {
        assert_eq!(resolve("paper", Some("terminal")), "paper");
        assert_eq!(resolve(CHARACTER, Some("terminal")), "terminal");
    }

    #[test]
    fn plain_when_nothing_names_a_known_style() {
        assert_eq!(resolve(CHARACTER, None), "plain");
        assert_eq!(resolve(CHARACTER, Some("neon")), "plain");
        // A choice from a newer version counts as the character's.
        assert_eq!(resolve("neon", Some("scroll")), "scroll");
    }

    #[test]
    fn a_newer_file_still_reads_and_the_check_names_an_unknown_style() {
        let file: SheetFile = toml::from_str("style = \"neon\"\nglow = true\n").unwrap();
        let mut problems = Vec::new();
        check_file(&file, &mut problems);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("neon"), "{problems:?}");
        let file: SheetFile = toml::from_str("style = \"parchment\"").unwrap();
        let mut problems = Vec::new();
        check_file(&file, &mut problems);
        assert!(problems.is_empty());
    }

    #[test]
    fn choices_are_styles_or_the_character() {
        assert!(choice_ok("character") && choice_ok("scroll"));
        assert!(!choice_ok("neon") && !choice_ok(""));
    }
}
