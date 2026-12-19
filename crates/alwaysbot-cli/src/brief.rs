//! `alwaysbot brief`: the morning brief in the terminal, put together now
//! from the same sources as the desktop app's, or when the next one comes.

use alwaysbot_brain::brief::{gather, Live};
use alwaysbot_core::activity;
use alwaysbot_core::brief::{self, BriefState};
use alwaysbot_core::Config;
use anyhow::Result;
use chrono::Local;

use crate::paths::Paths;

/// `alwaysbot brief --find`: what the settings window would offer.
pub fn find() {
    use alwaysbot_core::brief_find::{on_path, suggestions};
    let Some(home) = alwaysbot_core::agent_access::home_folder() else {
        println!("No home folder to look in.");
        return;
    };
    let found = suggestions(
        &home,
        &|var| std::env::var(var).ok().filter(|v| !v.is_empty()),
        &on_path,
    );
    if found.is_empty() {
        println!(
            "No calendar files or mail folders found in the usual places. A private calendar \
             link or a mail server (IMAP) can be set in the settings (Bot tab, Morning brief).\n\
             For Google Calendar, the link is {}.\n\
             Other calendars: https://docs.alwaysbot.org/brief/#private-calendar-links",
            alwaysbot_core::brief::GOOGLE_STEPS
        );
        return;
    }
    for item in found {
        let key = match item.from {
            "files" => format!(
                "calendar_from = \"files\", calendar_files = \"{}\"",
                item.value
            ),
            "folder" => format!("mail_from = \"folder\", mail_folder = \"{}\"", item.value),
            "notmuch" => "mail_from = \"notmuch\"".to_string(),
            _ => format!(
                "mail_from = \"imap\", imap_server = \"{}\", imap_user = \"{}\"",
                item.value, item.user
            ),
        };
        println!(
            "{}: {}\n    [brief] {key}",
            if item.part == "calendar" {
                "Calendar"
            } else {
                "Mail"
            },
            crate::term::clean(&item.label)
        );
    }
}

pub async fn run(paths: &Paths, config: &Config, next: bool) -> Result<()> {
    if next {
        let state = BriefState::load(&paths.home);
        match brief::next(Local::now().naive_local(), &config.brief, state.last) {
            Some(when) => println!(
                "The next morning brief comes {} at {}.",
                when.format("%A, %B %-d"),
                alwaysbot_core::hours::time(&when)
            ),
            None if !config.brief.enabled => println!(
                "The morning brief does not come by itself: turn it on in the settings \
                 (Bot tab) or set `enabled = true` under `[brief]`."
            ),
            None => println!("No day is picked for the morning brief (`days` under `[brief]`)."),
        }
        return Ok(());
    }
    let now = Local::now();
    let gathered = gather(config, paths, now, &Live::new(&paths.home)).await;
    let made = brief::compose(&gathered, now.naive_local());
    for entry in brief::activity_entries(&gathered, true) {
        activity::record(paths, entry);
    }
    println!("{}\n", crate::term::clean(&made.spoken));
    println!("{}", crate::term::clean(made.sheet.trim_end()));
    Ok(())
}
