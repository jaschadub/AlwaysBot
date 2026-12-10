//! `alwaysbot activity`: the activity log, what the bot did on the user's
//! behalf and which permission allowed it (`alwaysbot_core::activity`).

use std::io::Write as _;

use alwaysbot_core::activity;
use alwaysbot_core::config::Config;
use alwaysbot_core::known::{self, Group};
use alwaysbot_core::memory::Memory;
use alwaysbot_core::paths::Paths;
use anyhow::{Context, Result};

/// How many entries are listed without `--all`.
const RECENT: usize = 50;

/// Prints the log (today's, the newest or all of it), or empties it.
pub fn activity(paths: &Paths, today: bool, all: bool, clear: bool, yes: bool) -> Result<()> {
    if clear {
        let count = activity::read_in(&paths.home).len();
        if count == 0 {
            println!("The activity log is empty.");
            return Ok(());
        }
        if !yes && !confirm(&format!("Delete all {count} entries of the activity log?"))? {
            println!("Kept.");
            return Ok(());
        }
        let removed = activity::clear(paths).context("could not empty the activity log")?;
        println!("Deleted {removed} entries.");
        return Ok(());
    }
    let records = if today {
        activity::today(paths)
    } else if all {
        activity::recent(paths, usize::MAX)
    } else {
        activity::recent(paths, RECENT)
    };
    if records.is_empty() {
        println!(
            "{}",
            if today {
                "Nothing on your behalf today."
            } else {
                "Nothing recorded yet."
            }
        );
        return Ok(());
    }
    println!("{}", activity::render(&records));
    if !today && !all && records.len() == RECENT {
        println!("\n(the newest {RECENT}; --all lists everything kept, --today only today)");
    }
    println!(
        "\nKept in {} on this computer only.",
        paths.activity().display()
    );
    Ok(())
}

/// Asks a yes/no question on the terminal; anything but yes is no.
pub fn confirm(question: &str) -> Result<bool> {
    print!("{question} [y/N] ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
}

/// What `memory show` adds after the facts and the journal: the standing
/// answers for tools and what was set in the settings, with their sources.
pub fn the_rest(memory: &Memory, paths: &Paths, config: &Config) -> Result<String> {
    let items: Vec<_> = known::gather(memory, paths, config)?
        .into_iter()
        .filter(|item| matches!(item.group, Group::Standing | Group::Setting))
        .collect();
    if items.is_empty() {
        return Ok(String::new());
    }
    Ok(known::render(&items))
}
