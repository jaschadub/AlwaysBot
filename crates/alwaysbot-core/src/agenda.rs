//! Questions about the calendar asked in chat ("what's my next meeting?",
//! "what's on my calendar tomorrow?"), answered on this computer from the
//! calendar the morning brief reads, in fixed sentences. As with the
//! brief, no model sees the calendar.

use chrono::NaiveTime;

use crate::brief::Event;
use crate::reply::ReplyEvent;

/// What was asked about the calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// The next event from now.
    Next,
    /// Today's events.
    Today,
    /// Tomorrow's events.
    Tomorrow,
}

/// Words that name the calendar or what is on it. "cal" and "mtg" are how
/// people type them.
const CALENDAR_WORDS: &[&str] = &[
    "calendar",
    "cal",
    "meeting",
    "meetings",
    "mtg",
    "event",
    "events",
    "appointment",
    "appointments",
    "agenda",
    "schedule",
];

/// Words that make it a question rather than a request to change
/// something (adding, moving, watching).
const QUESTION_WORDS: &[&str] = &[
    "what", "what's", "whats", "when", "when's", "whens", "which", "any", "anything", "do", "show",
    "list", "tell", "read", "check", "next", "upcoming",
];

/// Words that mean another kind of request: a watch, a reminder, or a
/// change to the calendar, which this does not do.
const NOT_A_QUESTION: &[&str] = &[
    "remind",
    "alert",
    "warn",
    "watch",
    "watching",
    "notify",
    "add",
    "create",
    "schedule a",
    "book",
    "move",
    "cancel",
    "delete",
    "invite",
    "before",
];

/// Whether `text` asks what is on the calendar, and which part of it.
pub fn understand(text: &str) -> Option<Ask> {
    let lower = text.trim().to_lowercase().replace(['’', '`'], "'");
    let words: Vec<&str> = lower
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .collect();
    let has = |word: &str| words.contains(&word);
    if !CALENDAR_WORDS.iter().any(|w| has(w)) {
        return None;
    }
    if NOT_A_QUESTION.iter().any(|w| {
        if w.contains(' ') {
            lower.contains(w)
        } else {
            has(w)
        }
    }) {
        return None;
    }
    // About the user's own calendar: "my meetings", "do I have", "on the
    // calendar"; not "what is a calendar year".
    let mine = has("my")
        || has("i")
        || has("me")
        || lower.contains("on the calendar")
        || lower.contains("on the cal ")
        || lower.ends_with("on the cal");
    if !mine || !QUESTION_WORDS.iter().any(|w| has(w)) {
        return None;
    }
    Some(if has("next") || has("upcoming") {
        Ask::Next
    } else if has("tomorrow") || has("tomorrow's") {
        Ask::Tomorrow
    } else {
        Ask::Today
    })
}

/// "9:30 AM Standup (Room 4)", or "All day: Holiday".
fn line(event: &Event, time: &dyn Fn(NaiveTime) -> String) -> String {
    let place = event
        .location
        .as_deref()
        .filter(|p| !p.trim().is_empty())
        .map(|p| format!(" ({})", p.trim()))
        .unwrap_or_default();
    match event.start {
        Some(start) => format!("{} {}{place}", time(start), event.title),
        None => format!("All day: {}{place}", event.title),
    }
}

/// Events in start order, all-day ones first.
fn sorted(events: &[Event]) -> Vec<&Event> {
    let mut events: Vec<&Event> = events.iter().collect();
    events.sort_by_key(|e| e.start);
    events
}

/// The answer to `ask`, from `today`'s and `tomorrow`'s events, at `now`
/// on this computer's clock. `time` writes a clock time the user's way.
/// The first line is said; the events are shown, never read out one by
/// one, so a spoken answer stays short.
pub fn answer(
    ask: Ask,
    today: &[Event],
    tomorrow: &[Event],
    now: NaiveTime,
    time: &dyn Fn(NaiveTime) -> String,
) -> Vec<ReplyEvent> {
    match ask {
        Ask::Next => {
            let later_today = sorted(today)
                .into_iter()
                .find(|e| e.start.is_some_and(|s| s >= now));
            let (event, day) = match later_today {
                Some(event) => (event, "today"),
                None => match sorted(tomorrow).into_iter().find(|e| e.start.is_some()) {
                    Some(event) => (event, "tomorrow"),
                    None => {
                        return vec![ReplyEvent::Sentence(
                            "Nothing else on your calendar today or tomorrow.".to_string(),
                        )]
                    }
                },
            };
            let start = event.start.map(time).unwrap_or_default();
            let mut lines = vec![ReplyEvent::Sentence(format!(
                "Next is {} at {start}{}.",
                event.title,
                if day == "tomorrow" { " tomorrow" } else { "" }
            ))];
            if let Some(place) = event.location.as_deref().filter(|p| !p.trim().is_empty()) {
                lines.push(ReplyEvent::Shown(format!("Where: {}", place.trim())));
            }
            lines
        }
        Ask::Today | Ask::Tomorrow => {
            let (events, day) = if ask == Ask::Today {
                (today, "today")
            } else {
                (tomorrow, "tomorrow")
            };
            if events.is_empty() {
                return vec![ReplyEvent::Sentence(format!(
                    "Nothing on your calendar {day}."
                ))];
            }
            let count = events.len();
            let mut lines = vec![ReplyEvent::Sentence(format!(
                "You have {count} {} {day}.",
                if count == 1 { "event" } else { "events" }
            ))];
            lines.extend(
                sorted(events)
                    .into_iter()
                    .map(|e| ReplyEvent::Shown(line(e, time))),
            );
            lines
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }

    fn event(title: &str, start: Option<NaiveTime>, place: Option<&str>) -> Event {
        Event {
            title: title.to_string(),
            start,
            end: None,
            location: place.map(str::to_string),
        }
    }

    fn clock(t: NaiveTime) -> String {
        t.format("%-I:%M %p").to_string()
    }

    #[test]
    fn calendar_questions_are_understood() {
        assert_eq!(understand("what my next cal event"), Some(Ask::Next));
        assert_eq!(understand("What's my next meeting?"), Some(Ask::Next));
        assert_eq!(understand("when is my next appointment"), Some(Ask::Next));
        assert_eq!(understand("what's on my calendar today"), Some(Ask::Today));
        assert_eq!(
            understand("do I have any meetings today?"),
            Some(Ask::Today)
        );
        assert_eq!(
            understand("what's on my calendar tomorrow"),
            Some(Ask::Tomorrow)
        );
        assert_eq!(understand("check my calendar"), Some(Ask::Today));
        assert_eq!(
            understand("anything on the calendar tomorrow?"),
            Some(Ask::Tomorrow)
        );
    }

    #[test]
    fn other_asks_are_left_alone() {
        assert_eq!(understand("alert me 10 minutes before my meetings"), None);
        assert_eq!(understand("remind me about my meeting at 3"), None);
        assert_eq!(understand("add a meeting tomorrow at 9"), None);
        assert_eq!(understand("what is a calendar year"), None);
        assert_eq!(understand("what's the weather"), None);
        assert_eq!(understand("stop watching my meetings"), None);
    }

    #[test]
    fn next_event_is_today_then_tomorrow() {
        let today = [
            event("Standup", Some(at(9, 30)), Some("Room 4")),
            event("Holiday", None, None),
            event("Review", Some(at(15, 0)), None),
        ];
        let tomorrow = [event("Dentist", Some(at(8, 0)), None)];
        let said = answer(Ask::Next, &today, &tomorrow, at(10, 0), &clock);
        assert_eq!(
            said,
            vec![ReplyEvent::Sentence("Next is Review at 3:00 PM.".into())]
        );
        let said = answer(Ask::Next, &today, &tomorrow, at(9, 0), &clock);
        assert_eq!(said[1], ReplyEvent::Shown("Where: Room 4".into()));
        let said = answer(Ask::Next, &today, &tomorrow, at(16, 0), &clock);
        assert_eq!(
            said,
            vec![ReplyEvent::Sentence(
                "Next is Dentist at 8:00 AM tomorrow.".into()
            )]
        );
        let said = answer(Ask::Next, &[], &[], at(16, 0), &clock);
        assert!(matches!(&said[0], ReplyEvent::Sentence(s) if s.starts_with("Nothing")));
    }

    #[test]
    fn a_day_is_counted_and_listed() {
        let today = [
            event("Review", Some(at(15, 0)), None),
            event("Holiday", None, None),
        ];
        let said = answer(Ask::Today, &today, &[], at(8, 0), &clock);
        assert_eq!(
            said,
            vec![
                ReplyEvent::Sentence("You have 2 events today.".into()),
                ReplyEvent::Shown("All day: Holiday".into()),
                ReplyEvent::Shown("3:00 PM Review".into()),
            ]
        );
        let said = answer(Ask::Tomorrow, &today, &[], at(8, 0), &clock);
        assert_eq!(
            said,
            vec![ReplyEvent::Sentence(
                "Nothing on your calendar tomorrow.".into()
            )]
        );
    }
}
