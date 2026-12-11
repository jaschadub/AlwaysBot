//! `alwaysbot activity`: the activity log, what the bot did on the user's
//! behalf and which permission allowed it (`alwaysbot_core::activity`).

use std::io::Write as _;

use alwaysbot_core::activity;
use alwaysbot_core::backup;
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
    println!("{}", crate::term::clean(&activity::render(&records)));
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

/// Where a backup goes when no file is given: the home folder.
fn home_folder() -> std::path::PathBuf {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map_or_else(|| std::path::PathBuf::from("."), std::path::PathBuf::from)
}

fn size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        format!("{bytes} bytes")
    }
}

/// `alwaysbot backup [FILE]`.
pub fn backup(
    paths: &Paths,
    file: Option<std::path::PathBuf>,
    with_activity: bool,
    secrets: bool,
) -> Result<()> {
    let today = chrono::Local::now().date_naive();
    let out = file.unwrap_or_else(|| backup::free_name(&home_folder(), today));
    if secrets {
        eprintln!(
            "Warning: this backup holds secrets (the Symbiont project's tokens and keys in {}). \
             Anyone with the file can use them; keep it somewhere safe.",
            backup::SECRETS
        );
    }
    let made = backup::create(
        paths,
        &out,
        backup::Options {
            activity: with_activity,
            secrets,
        },
    )?;
    let bytes = std::fs::metadata(&made.path).map(|m| m.len()).unwrap_or(0);
    println!(
        "Backed up {} files to {} ({}).",
        made.manifest.files.len(),
        made.path.display(),
        size(bytes)
    );
    for left in &made.secrets_left_out {
        println!("Left out {left} (secrets: tokens and keys); add --include-secrets to keep them.");
    }
    if !with_activity {
        println!("Left out the activity log; add --activity to keep it.");
    }
    println!(
        "It holds your memory and settings and is readable only by you. Restore it with \
         `alwaysbot restore {}`.",
        made.path.display()
    );
    activity::record(
        paths,
        activity::Entry::new(activity::Kind::Backup, "made a backup")
            .target(made.path.display().to_string())
            .allowed_by(activity::AllowedBy::YouAsked),
    );
    Ok(())
}

/// `alwaysbot restore FILE`.
pub fn restore(paths: &Paths, file: &std::path::Path, yes: bool) -> Result<()> {
    let plan = backup::inspect(paths, file)?;
    println!(
        "{} was made by AlwaysBot {} on {}.",
        file.display(),
        plan.manifest.version,
        plan.manifest.created.get(..10).unwrap_or("an unknown day")
    );
    let (replace, add): (Vec<_>, Vec<_>) = plan.files.iter().partition(|f| f.replaces);
    if !replace.is_empty() {
        println!("It replaces:");
        for file in &replace {
            println!("  {} ({})", file.path, size(file.bytes));
        }
    }
    if !add.is_empty() {
        println!("It adds:");
        for file in &add {
            println!("  {} ({})", file.path, size(file.bytes));
        }
    }
    if plan.manifest.secrets {
        println!("It holds secrets: the Symbiont project's .env is replaced too.");
    }
    println!("Files that are not in the backup stay as they are.");
    if std::os::unix::net::UnixStream::connect(paths.home.join("desktop.sock")).is_ok() {
        println!(
            "The desktop app is running and keeps memory open; quit it first (tray, Quit), \
             then start it again after the restore."
        );
    }
    let stamp = chrono::Local::now().format("%Y-%m-%d-%H%M%S");
    let safety = paths
        .home
        .join("backups")
        .join(format!("before-restore-{stamp}.zip"));
    println!("What is here now is saved first to {}.", safety.display());
    if !yes && !confirm("Restore it?")? {
        println!("Nothing changed.");
        return Ok(());
    }
    let done = backup::restore(paths, file, &safety)?;
    println!("Restored {} files.", done.files);
    if let Some(safety) = &done.safety {
        println!("To undo, run `alwaysbot restore {}`.", safety.display());
    }
    activity::record(
        paths,
        activity::Entry::new(activity::Kind::Backup, "restored a backup")
            .target(file.display().to_string())
            .allowed_by(activity::AllowedBy::YouAsked),
    );
    Ok(())
}
