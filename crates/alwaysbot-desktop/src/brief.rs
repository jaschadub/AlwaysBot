//! The morning brief in the desktop app: the clock that brings it, putting
//! it together, and what is shown and said.
//!
//! `watch` looks twice a minute whether the brief is due
//! (`alwaysbot_core::brief::due`) and tells the engine
//! (`Command::Brief`). The engine reads the sources with [`start`] and
//! either hands it over at once (the user is around and not busy, or asked)
//! or carries it as an envelope until it is opened, bringing it when the
//! user is back. Nothing read goes to a brain.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use alwaysbot_brain::brief::{gather, Live};
use alwaysbot_core::activity::{self, AllowedBy, Entry, Kind};
use alwaysbot_core::brief::{self as core_brief, Brief, BriefState, Gathered};
use alwaysbot_core::paths::Paths;
use alwaysbot_core::reach::Reach;
use alwaysbot_core::reply::ReplyEvent;
use alwaysbot_core::Config;
use chrono::Local;

/// Set while the engine carries a brief it has not brought to the user
/// yet; `watch` then looks for the user coming back.
pub static WAITING: AtomicBool = AtomicBool::new(false);

/// How often the clock is looked at.
const LOOK_EVERY: Duration = Duration::from_secs(30);

/// A brief put together and ready to hand over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready {
    pub brief: Brief,
    /// How to set up the parts that are missing, each shown once ever.
    pub hints: Vec<String>,
    /// The user asked for it (words, tray), so it is given at once.
    pub asked: bool,
}

impl Ready {
    /// What is shown and said: the short line, the card, the Info Sheet
    /// with the details and links, and setup hints as notes.
    pub fn events(&self) -> Vec<ReplyEvent> {
        let mut events = vec![
            ReplyEvent::Sentence(self.brief.spoken.clone()),
            ReplyEvent::Card(self.brief.card.clone()),
            ReplyEvent::Sheet(core_brief::SHEET_TITLE.to_string()),
            ReplyEvent::SheetText(self.brief.sheet.clone()),
        ];
        events.extend(
            self.hints
                .iter()
                .map(|hint| ReplyEvent::Note(format!("for the morning brief: {hint}"))),
        );
        events
    }

    /// The envelope's label: what it is, never what is in it.
    pub fn label(&self) -> (String, String) {
        (
            "Your morning brief".to_string(),
            format!("for {}", self.brief.day),
        )
    }
}

pub type Briefing<'a> = Pin<Box<dyn Future<Output = Ready> + 'a>>;

/// Reads the sources `config` turns on and puts the brief together. Records
/// it in the activity log.
pub fn start(paths: &Paths, config: &Config, asked: bool) -> Briefing<'static> {
    let paths = paths.clone();
    let config = config.with_live_changes(&paths.config()).into_owned();
    Box::pin(async move {
        let now = Local::now();
        let gathered = gather(&config, &paths, now, &Live::new(&paths.home)).await;
        finish(&paths, &gathered, now.naive_local(), asked)
    })
}

/// Composes the brief, picks the hints not shown before and records it.
pub fn finish(
    paths: &Paths,
    gathered: &Gathered,
    now: chrono::NaiveDateTime,
    asked: bool,
) -> Ready {
    let brief = core_brief::compose(gathered, now);
    let mut state = BriefState::load(&paths.home);
    let mut hints = Vec::new();
    for (source, hint) in gathered.hints() {
        if state.hinted.insert(source.to_string()) {
            hints.push(hint.to_string());
        }
    }
    if !hints.is_empty() {
        let _ = state.save(&paths.home);
    }
    let read = gathered.read_sources();
    // The weather is the one part that sends something: the place, to
    // Open-Meteo.
    let reach = if gathered.weather.read().is_some() {
        Reach::Cloud
    } else {
        Reach::ThisComputer
    };
    let what = if asked {
        "put together the brief you asked for"
    } else {
        "put together the morning brief"
    };
    let target = if read.is_empty() {
        "nothing read".to_string()
    } else {
        read.join(", ")
    };
    activity::record(
        paths,
        Entry::new(Kind::Brief, what)
            .target(target)
            .allowed_by(if asked {
                AllowedBy::YouAsked
            } else {
                AllowedBy::Setting("brief".to_string())
            })
            .reach(reach),
    );
    Ready {
        brief,
        hints,
        asked,
    }
}

/// Whether `text` asks for the brief.
pub fn wanted(text: &str, name: &str) -> bool {
    core_brief::wanted(text, name)
}

/// Looks for the brief's time and, while a brief waits, for the user
/// coming back. Runs for as long as the app.
pub fn watch(tell: impl Fn(crate::engine::Command) + Send + 'static) {
    std::thread::spawn(move || {
        let mut pointer = None;
        loop {
            if let Some(command) = look() {
                tell(command);
            }
            if WAITING.load(Ordering::Relaxed) {
                let now = pointer_now();
                if pointer.is_some() && now.is_some() && now != pointer {
                    tell(crate::engine::Command::Around);
                }
                pointer = now;
            } else {
                pointer = None;
            }
            std::thread::sleep(LOOK_EVERY);
        }
    });
}

/// `Command::Brief` when the brief is due now; the day is noted first, so
/// it comes once.
fn look() -> Option<crate::engine::Command> {
    let paths = Paths::discover().ok()?;
    // Read every time, so a change in the settings counts at once.
    let config = Config::load(&paths.config()).ok()?;
    let mut state = BriefState::load(&paths.home);
    let now = Local::now().naive_local();
    if !core_brief::due(now, &config.brief, state.last) {
        return None;
    }
    state.last = Some(now.date());
    if let Err(e) = state.save(&paths.home) {
        eprintln!("The morning brief could not note the day: {e}");
        return None;
    }
    Some(crate::engine::Command::Brief { asked: false })
}

/// Where the pointer is, on desktops that say (Hyprland).
#[cfg(target_os = "linux")]
fn pointer_now() -> Option<(f64, f64)> {
    crate::desk::hyprland_pointer()
}

/// Other systems: no way to tell yet, so the brief is brought on the next
/// click or word.
#[cfg(not(target_os = "linux"))]
fn pointer_now() -> Option<(f64, f64)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use alwaysbot_core::brief::Got;

    #[test]
    fn hints_are_shown_once_and_the_brief_is_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        let mut gathered = Gathered::nothing();
        gathered.calendar = Got::Missing("install gog".into());
        gathered.reminders = Got::Read(Vec::new());
        let now =
            chrono::NaiveDateTime::parse_from_str("2026-12-10 08:00", "%Y-%m-%d %H:%M").unwrap();
        let ready = finish(&paths, &gathered, now, false);
        assert_eq!(ready.hints, ["install gog"]);
        let events = ready.events();
        assert!(matches!(&events[0], ReplyEvent::Sentence(s) if s.starts_with("Morning.")));
        assert!(matches!(&events[1], ReplyEvent::Card(_)));
        assert!(matches!(&events[2], ReplyEvent::Sheet(t) if t == "Your day"));
        assert!(events
            .iter()
            .any(|e| matches!(e, ReplyEvent::Note(n) if n.contains("install gog"))));
        assert_eq!(
            ready.label(),
            ("Your morning brief".to_string(), "for Thursday".to_string())
        );

        let again = finish(&paths, &gathered, now, true);
        assert!(again.hints.is_empty(), "said once");

        let log = activity::read_in(dir.path());
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].entry.kind, Kind::Brief);
        assert_eq!(log[0].entry.target.as_deref(), Some("reminders"));
        assert_eq!(
            log[0].entry.allowed_by,
            AllowedBy::Setting("brief".to_string())
        );
        assert_eq!(log[0].entry.reach, Reach::ThisComputer);
        assert_eq!(log[1].entry.allowed_by, AllowedBy::YouAsked);
    }
}
