//! `alwaysbot brief`: the morning brief in the terminal, put together now
//! from the same sources as the desktop app's, or when the next one comes.

use alwaysbot_brain::brief::{gather, Live};
use alwaysbot_core::activity;
use alwaysbot_core::brief::{self, BriefState};
use alwaysbot_core::Config;
use anyhow::Result;
use chrono::Local;

use crate::paths::Paths;

pub async fn run(paths: &Paths, config: &Config, next: bool) -> Result<()> {
    if next {
        let state = BriefState::load(&paths.home);
        match brief::next(Local::now().naive_local(), &config.brief, state.last) {
            Some(when) => println!(
                "The next morning brief comes {}.",
                when.format("%A, %B %-d at %-I:%M %p")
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
