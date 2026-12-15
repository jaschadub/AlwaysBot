//! Small jobs said in words in the terminal, done the same way the desktop
//! app does them, without asking the brain: "take a note: …", "mute until
//! 3", "you can talk again".

use alwaysbot_core::chores::{self, Chore};
use alwaysbot_core::dnd::DndSwitch;
use alwaysbot_core::memory::Role;
use alwaysbot_core::notes::Vault;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::{Config, Memory};
use chrono::{DateTime, Local};

/// What `/dnd` and `/reminders` ask for, put in words ("/dnd 30m" is
/// "dnd for 30 minutes"), so they are answered as asking in words is.
/// `None` for anything else.
pub fn meant(text: &str) -> Option<String> {
    let command = alwaysbot_core::commands::parse(text)?;
    let dnd_on = Paths::discover().ok().is_some_and(|paths| {
        let config = Config::load(&paths.config()).unwrap_or_default();
        alwaysbot_core::dnd::reason_now(&paths.dnd(), &config.dnd.quiet_hours).is_some()
    });
    alwaysbot_core::commands::as_words(&command, dnd_on)
}

/// The answer to `text` when it asks for one of these jobs, after doing
/// it; `None` when it is not one.
pub fn answer_here(text: &str, memory: &Memory) -> Option<String> {
    let now = Local::now();
    let chore = chores::understand(text, now)?;
    let paths = Paths::discover().ok();
    let config = paths
        .as_ref()
        .map(|paths| Config::load(&paths.config()).unwrap_or_default())
        .unwrap_or_default();
    let last_answer = || {
        memory.recent_turns(1).ok().and_then(|turns| {
            turns
                .into_iter()
                .rev()
                .find(|turn| turn.role == Role::Bot)
                .map(|turn| turn.text)
        })
    };
    Some(answer(
        chore,
        paths.as_ref(),
        &config.memory.vaults,
        last_answer,
        now,
    ))
}

/// Does `chore` and says how it went.
fn answer(
    chore: Chore,
    paths: Option<&Paths>,
    vaults: &[Vault],
    last_answer: impl FnOnce() -> Option<String>,
    now: DateTime<Local>,
) -> String {
    let switch = |on: DndSwitch, said: String| match paths.map(|paths| on.save(&paths.dnd())) {
        Some(Ok(())) => said,
        Some(Err(e)) => format!("Do-not-disturb could not be saved: {e}."),
        None => "Do-not-disturb could not be saved: AlwaysBot's folder was not found.".to_string(),
    };
    match chore {
        Chore::Note { text } => {
            let words = text.or_else(last_answer);
            match (words, vaults.iter().find(|vault| vault.write)) {
                (None, _) => {
                    "There's nothing to save yet. Say \"take a note:\" and the words.".to_string()
                }
                (Some(_), None) => "I have no notes folder I may write to. Connect one with \
                                    `alwaysbot notes add <folder> --write`, or turn on writing \
                                    for one in settings."
                    .to_string(),
                (Some(words), Some(vault)) => {
                    let title = chores::note_title(&words);
                    match alwaysbot_core::notes::write_note(vault, &title, &words, now.date_naive())
                    {
                        Ok(path) => format!("Saved it as a note: {}", path.display()),
                        Err(e) => format!("I couldn't save the note: {e}."),
                    }
                }
            }
        }
        Chore::MuteUntil(until) => switch(
            DndSwitch::on(Some(until.with_timezone(&chrono::Utc))),
            format!("Okay, quiet until {}.", alwaysbot_core::hours::time(&until)),
        ),
        Chore::Mute => switch(
            DndSwitch::on(None),
            "Okay, quiet until you say I can talk again.".to_string(),
        ),
        Chore::Unmute => switch(DndSwitch::off(), "I'm back.".to_string()),
        Chore::CannotMute(why) => {
            let mut chars = why.chars();
            match chars.next() {
                Some(first) => format!("{}{}.", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(path: &std::path::Path, write: bool) -> Vault {
        Vault {
            path: path.to_path_buf(),
            write,
        }
    }

    #[test]
    fn a_note_is_saved_in_the_folder_that_may_be_written() {
        let dir = tempfile::tempdir().unwrap();
        let now = Local::now();
        let chore = chores::understand("take a note: buy milk and bread", now).unwrap();
        let said = answer(chore, None, &[vault(dir.path(), true)], || None, now);
        assert!(said.starts_with("Saved it as a note: "), "{said}");
        let saved: Vec<_> = walk(dir.path());
        assert_eq!(saved.len(), 1, "{saved:?}");
        let text = std::fs::read_to_string(&saved[0]).unwrap();
        assert!(text.contains("buy milk and bread"), "{text}");
    }

    #[test]
    fn without_a_writable_folder_nothing_is_claimed() {
        let dir = tempfile::tempdir().unwrap();
        let now = Local::now();
        let chore = chores::understand("take a note: buy milk", now).unwrap();
        let said = answer(chore, None, &[vault(dir.path(), false)], || None, now);
        assert!(said.starts_with("I have no notes folder"), "{said}");
        assert!(walk(dir.path()).is_empty());
        let chore = chores::understand("save this as a note", now).unwrap();
        let said = answer(chore, None, &[vault(dir.path(), true)], || None, now);
        assert!(said.starts_with("There's nothing to save yet"), "{said}");
    }

    #[test]
    fn ordinary_messages_are_not_chores() {
        assert!(chores::understand("what's in my notes", Local::now()).is_none());
    }

    fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                found.extend(walk(&path));
            } else {
                found.push(path);
            }
        }
        found
    }
}
