//! Reminders in the terminal: only the desktop app rings them, so a request
//! for one is answered here, plainly, without asking the brain (which would
//! otherwise say one was set).

use alwaysbot_core::paths::Paths;
use alwaysbot_core::reminders::{self, Asked, Reminders};
use chrono::{DateTime, Local};

/// What is said when a reminder is asked for in the terminal.
pub const NOT_HERE: &str = "Reminders only work in the AlwaysBot desktop app, so none was \
                            set. Ask the face or pet there.";

/// The answer to `text` when it asks about reminders, read from the
/// desktop app's file; `None` when it is not about reminders.
pub fn answer_here(text: &str) -> Option<String> {
    let now = Local::now();
    // Only read the file when the words ask about reminders.
    reminders::understand(text, now)?;
    let waiting = Paths::discover()
        .map(|paths| Reminders::load(&paths.reminders()))
        .unwrap_or_default();
    answer(text, &waiting, now)
}

/// The answer to `text` when it asks about reminders: the ones set are
/// listed, anything else is declined in one line.
pub fn answer(text: &str, waiting: &Reminders, now: DateTime<Local>) -> Option<String> {
    Some(match reminders::understand(text, now)? {
        Asked::List => {
            let set = reminders::set_now(waiting, now);
            if set.is_empty() {
                "No reminders are set right now. The desktop app sets them when you ask it."
                    .to_string()
            } else {
                format!(
                    "Reminders set in the desktop app: {}. They can be changed only there.",
                    set.join("; ")
                )
            }
        }
        Asked::CancelAll => "Reminders only work in the AlwaysBot desktop app, so none was \
                             cancelled. Ask the face or pet there."
            .to_string(),
        Asked::Set { .. } | Asked::NeedWhen { .. } => NOT_HERE.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(h: u32, m: u32) -> DateTime<Local> {
        let day = chrono::NaiveDate::from_ymd_opt(2026, 3, 10).unwrap();
        Local
            .from_local_datetime(&day.and_hms_opt(h, m, 0).unwrap())
            .earliest()
            .unwrap()
    }

    #[test]
    fn a_reminder_request_is_declined_here() {
        let now = at(10, 0);
        let none = Reminders::default();
        for text in [
            "remind me at 3pm to call Sam",
            "set a reminder for 25:99",
            "remind me in 0 minutes to blink",
            "remind me yesterday to do nothing",
            "set an alarm for 7am",
            "remind me",
        ] {
            assert_eq!(
                answer(text, &none, now).as_deref(),
                Some(NOT_HERE),
                "{text}"
            );
        }
    }

    #[test]
    fn other_messages_go_to_the_brain() {
        let now = at(10, 0);
        let none = Reminders::default();
        for text in ["hello", "what is the capital of France?", "tell me a joke"] {
            assert_eq!(answer(text, &none, now), None, "{text}");
        }
    }

    #[test]
    fn reminders_set_in_the_desktop_app_are_listed() {
        let now = at(10, 0);
        let mut waiting = Reminders::default();
        assert_eq!(
            answer("what are my reminders", &waiting, now).as_deref(),
            Some("No reminders are set right now. The desktop app sets them when you ask it.")
        );
        waiting.add(at(14, 0).timestamp(), "take a walk").unwrap();
        let said = answer("what are my reminders", &waiting, now).unwrap();
        let two = alwaysbot_core::hours::time(&chrono::NaiveTime::from_hms_opt(14, 0, 0).unwrap());
        assert!(said.contains(&format!("take a walk (at {two})")), "{said}");
    }
}
