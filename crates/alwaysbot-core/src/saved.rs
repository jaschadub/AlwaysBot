//! A readable account of what AlwaysBot has saved: every fact with when and
//! from what it was learned, how much of the conversation is kept, the
//! session summaries, the copies in note vaults, and what forgetting a fact
//! would touch. `alwaysbot memory show` prints it.

use std::fmt::Write as _;

use chrono::Local;

use crate::config::MemoryConfig;
use crate::memory::{Memory, MemoryError, Role};
use crate::notes;

/// Longest quote of the message a fact came from.
const QUOTE_CHARS: usize = 80;

fn quote(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= QUOTE_CHARS {
        text
    } else {
        let cut: String = text.chars().take(QUOTE_CHARS - 1).collect();
        format!("{}…", cut.trim_end())
    }
}

/// The whole account, as lines of plain text. `memory_file` is where the
/// database lives, to name it.
pub fn overview(
    memory: &Memory,
    config: &MemoryConfig,
    memory_file: &str,
) -> Result<String, MemoryError> {
    let mut out = String::new();
    let writable: Vec<_> = config.vaults.iter().filter(|v| v.write).collect();

    if memory.private()? {
        let _ = writeln!(
            out,
            "Private conversation is ON: nothing new is saved. Type /private in a chat, \
             or run `alwaysbot memory private off`, to end it.\n"
        );
    }

    let facts = memory.facts(usize::MAX)?;
    if facts.is_empty() {
        let _ = writeln!(out, "Remembered facts: none.");
    } else {
        if facts.len() <= config.max_facts {
            let _ = writeln!(
                out,
                "Remembered facts ({}; all go with every message to the brain):",
                facts.len()
            );
        } else {
            let _ = writeln!(
                out,
                "Remembered facts ({}; pinned ones and the newest {} go with every message, \
                 the rest when a message matches them):",
                facts.len(),
                crate::lookup::RECENT_FACTS
            );
        }
        for fact in &facts {
            let pin = if crate::lookup::is_pinned(fact) {
                "  [pinned]"
            } else {
                ""
            };
            let _ = writeln!(out, "  {:>3}  {}{pin}", fact.id, fact.text);
            let when = stamp(&fact.at.with_timezone(&Local));
            let how = fact.learned.as_ref().map(|learned| learned.words());
            let from = match (fact.source, how) {
                (None, None) => "before sources were kept".to_string(),
                (None, Some(how)) => how,
                (Some(id), how) => {
                    let how = how.unwrap_or_else(|| "from a conversation".to_string());
                    match memory.turn(id)? {
                        Some(turn) if turn.role == Role::User => {
                            format!("{how}: “{}”", quote(&turn.text))
                        }
                        _ => format!("{how}, a message that is no longer saved"),
                    }
                }
            };
            let _ = writeln!(out, "       saved {when}, {from}");
            if let Some(edited) = fact.edited {
                let edited = stamp(&edited.with_timezone(&Local));
                let _ = writeln!(out, "       changed by you {edited}");
            }
            for vault in &writable {
                if notes::mirror_has_fact(vault, &fact.text) {
                    let _ = writeln!(
                        out,
                        "       also in {}",
                        notes::mirror_file(vault).display()
                    );
                }
            }
        }
    }

    let messages = memory.turn_count()?;
    let _ = writeln!(
        out,
        "\nConversation: {messages} message(s) saved; the last {} exchanges go with every \
         message to the brain.",
        config.history_turns
    );
    if let Some(at) = memory.cleared_at()? {
        let at = stamp(&at.with_timezone(&Local));
        let _ = writeln!(out, "  Last cleared with /clear at {at}.");
    }

    let summaries = memory.stored_summaries()?;
    if summaries.is_empty() {
        let _ = writeln!(out, "\nJournal of past conversations: empty.");
    } else {
        let _ = writeln!(
            out,
            "\nJournal of past conversations ({} entries; the newest lessons, open items \
             and topics go with every message):",
            summaries.len()
        );
        for summary in &summaries {
            let when = summary.at.with_timezone(&Local).format("%Y-%m-%d");
            let id = format!("j{}", summary.id);
            let _ = writeln!(out, "  {id:>5}  {} ({when})", summary.text);
        }
    }

    let _ = writeln!(out, "\nWhere it is kept:");
    let _ = writeln!(out, "  {memory_file} (all of the above)");
    for vault in &writable {
        let _ = writeln!(
            out,
            "  {} (copies of facts and the journal)",
            vault.path.join(notes::BOT_FOLDER).display()
        );
    }
    let _ = writeln!(
        out,
        "\n`alwaysbot memory forget <number> --dry-run` shows every copy a fact has, \
         `forget <number>` removes them all (also j<number> for a journal entry); \
         `memory edit <number> <new words>` changes one. /private stops saving, /clear drops the \
         conversation, `memory wipe --yes` erases everything in {memory_file}."
    );
    Ok(out)
}

/// A day and time, such as "2026-12-15 3:40 PM" (see [`crate::hours`]).
fn stamp(at: &chrono::DateTime<Local>) -> String {
    format!("{} {}", at.format("%Y-%m-%d"), crate::hours::time(at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notes::Vault;
    use chrono::NaiveDate;

    #[test]
    fn says_what_is_saved_and_where() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault {
            path: dir.path().to_path_buf(),
            write: true,
        };
        let memory = Memory::in_memory().unwrap();
        let source = memory
            .add_turn("s1", Role::User, "I take my coffee black")
            .unwrap();
        memory.add_turn("s1", Role::Bot, "Noted.").unwrap();
        memory.remember_from("takes coffee black", source).unwrap();
        memory.remember("has a dog").unwrap();
        memory.add_summary("s0", "We met.").unwrap();
        notes::write_fact(&vault, "takes coffee black", NaiveDate::default()).unwrap();
        let config = MemoryConfig {
            vaults: vec![vault],
            ..MemoryConfig::default()
        };

        let text = overview(&memory, &config, "memory.db").unwrap();
        assert!(text.contains("Remembered facts (2; all go"), "{text}");
        assert!(
            text.contains("from a conversation: “I take my coffee black”"),
            "{text}"
        );
        assert!(text.contains("before sources were kept"), "{text}");
        let memory_file = std::path::Path::new("AlwaysBot").join("Memory.md");
        assert!(text.contains(&*memory_file.to_string_lossy()), "{text}");
        assert!(text.contains("Conversation: 2 message(s) saved"), "{text}");
        assert!(text.contains("j1  We met. ("), "{text}");
        assert!(!text.contains("Private conversation is ON"));

        memory.set_private(true).unwrap();
        let text = overview(&memory, &config, "memory.db").unwrap();
        assert!(text.starts_with("Private conversation is ON"), "{text}");
    }
}
