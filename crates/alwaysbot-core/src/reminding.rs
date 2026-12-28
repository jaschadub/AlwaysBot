//! Answering a message about reminders without a model, for every front
//! end alike: sets one, asks for the one piece that is missing and takes
//! the short answer, lists them or cancels them. [`crate::reminders`]
//! understands the words and keeps the file; this does what they ask.

use chrono::{DateTime, Duration, Local};

use crate::activity::{self, AllowedBy, Entry};
use crate::card::{self, Card, CardIcon};
use crate::paths::Paths;
use crate::reminders::{self, Answer, Asked, Kind, Missing, Reminder, Reminders, Repeat};
use crate::reply::ReplyEvent;

/// A reminder read out this long after it was due says when it was for.
const LATE_MINUTES: i64 = 2;

/// What came of a message about reminders.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Told {
    /// The answer, to show and say like a reply.
    pub events: Vec<ReplyEvent>,
    /// A reminder was set.
    pub set: bool,
}

/// Answers `text` when it is about reminders and does what it asks; `None`
/// when it is about something else.
pub fn answer(
    paths: &Paths,
    store: &mut Reminders,
    text: &str,
    now: DateTime<Local>,
) -> Option<Told> {
    let asking = store.take_asking(now.timestamp());
    // A whole new request wins over a short answer to the last question.
    let asked = reminders::understand(text, now);
    let answered = match (&asked, &asking) {
        (None, Some(missing)) => reminders::answer(missing, text, now),
        _ => None,
    };
    let file = paths.reminders();
    let mut told = Told::default();
    let events = &mut told.events;
    match (asked, answered) {
        (None, None) => return None,
        (
            _,
            Some(Answer::Set {
                due,
                text,
                kind,
                repeat,
            }),
        )
        | (
            Some(Asked::Set {
                due,
                text,
                kind,
                repeat,
            }),
            _,
        ) => {
            told.set = set(paths, store, due, &text, (kind, repeat), now, events);
        }
        (_, Some(Answer::Again { why })) => {
            if let Some(missing @ Missing::When { kind, .. }) = asking {
                events.push(ReplyEvent::Sentence(format!(
                    "{}. {}",
                    capitalized(&why),
                    kind.when_question()
                )));
                store.asking = Some((missing, now.timestamp()));
            }
        }
        (_, Some(Answer::Named { id, text })) => {
            let due = store
                .change(&file, |store| {
                    let due = store.waiting.iter().find(|r| r.id == id)?.due_local();
                    store.rename(id, &text).then_some(due)
                })
                .unwrap_or_else(|e| {
                    events.push(not_saved(&e));
                    None
                });
            match due {
                Some(due) => {
                    let when = reminders::when_said(due, now);
                    events.push(ReplyEvent::Sentence(format!(
                        "Got it, I'll remind you {when} to {text}."
                    )));
                    events.push(clock_card(due, &text));
                }
                None if events.is_empty() => events.push(ReplyEvent::Sentence(
                    "That reminder has gone off already.".to_string(),
                )),
                None => {}
            }
        }
        (_, Some(Answer::Dropped)) => {
            events.push(ReplyEvent::Sentence(match asking {
                Some(Missing::What { .. }) => "Okay, I'll leave it as it is.".to_string(),
                _ => "Okay, no reminder then.".to_string(),
            }));
        }
        (Some(Asked::NeedWhen { text, kind, why }), None) => {
            let question = kind.when_question();
            events.push(ReplyEvent::Sentence(match why {
                Some(why) => format!("{}. {question}", capitalized(&why)),
                None => question.to_string(),
            }));
            store.asking = Some((Missing::When { text, kind }, now.timestamp()));
        }
        (Some(Asked::List), None) => {
            store.reload(&file);
            let list: Vec<String> = store
                .waiting
                .iter()
                .map(|r| format!("{} {}", r.text, r.said(now)))
                .collect();
            events.push(ReplyEvent::Sentence(match list.len() {
                0 => "You have no reminders.".to_string(),
                1 => format!("One reminder: {}.", list[0]),
                n => format!("{n} reminders: {}.", list.join("; ")),
            }));
        }
        (Some(Asked::CancelAll), None) => {
            let gone = store.change(&file, |store| std::mem::take(&mut store.waiting).len());
            events.push(match gone {
                Err(e) => ReplyEvent::Note(format!("the reminders could not be removed: {e}")),
                Ok(0) => ReplyEvent::Sentence("There were no reminders to cancel.".to_string()),
                Ok(1) => ReplyEvent::Sentence("Done, the reminder is gone.".to_string()),
                Ok(n) => ReplyEvent::Sentence(format!("Done, all {n} reminders are gone.")),
            });
        }
    }
    Some(told)
}

/// Sets a reminder the user asked for and says so. A reminder without
/// words asks what it is for; the next short answer names it.
fn set(
    paths: &Paths,
    store: &mut Reminders,
    due: DateTime<Local>,
    text: &str,
    (kind, repeat): (Kind, Option<Repeat>),
    now: DateTime<Local>,
    events: &mut Vec<ReplyEvent>,
) -> bool {
    let added = store.change(&paths.reminders(), |store| {
        store.add_with(due.timestamp(), text, kind, repeat)
    });
    let reminder = match added {
        Ok(Ok(reminder)) => reminder,
        Ok(Err(why)) => {
            events.push(ReplyEvent::Sentence(format!("I can't: {why}.")));
            return false;
        }
        Err(e) => {
            events.push(not_saved(&e));
            return false;
        }
    };
    activity::record(
        paths,
        Entry::new(activity::Kind::Reminder, format!("set a {}", kind.word()))
            .target(text)
            .allowed_by(AllowedBy::YouAsked),
    );
    let when = reminder.said(now);
    let named = text != reminders::NO_TEXT;
    let sentence = match (kind, named) {
        (Kind::Reminder, true) => format!("Okay, I'll remind you {when} to {text}."),
        (Kind::Reminder, false) => {
            store.asking = Some((Missing::What { id: reminder.id }, now.timestamp()));
            format!("Okay, I'll remind you {when}. What is it for?")
        }
        (Kind::Alarm, true) => format!("Okay, the alarm goes off {when}: {text}."),
        (Kind::Alarm, false) => format!("Okay, the alarm goes off {when}."),
        (Kind::Timer, true) => format!("Okay, the timer rings {when}: {text}."),
        (Kind::Timer, false) => format!("Okay, the timer rings {when}."),
    };
    events.push(ReplyEvent::Sentence(sentence));
    events.push(clock_card(due, text));
    true
}

/// A reminder the model asked for with a `[remind: ...]` tag is set here,
/// after its time is checked; it shows as a card, or the reason it could
/// not be set is said. Other events pass through.
pub fn from_model(event: ReplyEvent, paths: &Paths, store: &mut Reminders) -> Vec<ReplyEvent> {
    let ReplyEvent::Remind { when, what } = event else {
        return vec![event];
    };
    let now = Local::now();
    let outcome = reminders::from_model(&when, &what, now).and_then(|(due, text)| {
        store
            .change(&paths.reminders(), |store| {
                store.add(due.timestamp(), &text)
            })
            .map_err(|e| format!("it could not be saved: {e}"))?
    });
    match outcome {
        Ok(reminder) => {
            activity::record(
                paths,
                Entry::new(
                    activity::Kind::Reminder,
                    "set a reminder the brain asked for",
                )
                .target(reminder.text.clone())
                .allowed_by(AllowedBy::YouAsked),
            );
            vec![
                ReplyEvent::Note(format!(
                    "reminder set {}",
                    reminders::when_said(reminder.due_local(), now)
                )),
                clock_card(reminder.due_local(), &reminder.text),
            ]
        }
        Err(why) => vec![ReplyEvent::Sentence(format!(
            "I couldn't set that reminder: {why}."
        ))],
    }
}

/// What a reminder says when it is read.
pub fn read_out(reminder: &Reminder) -> Vec<ReplyEvent> {
    let due = reminder.due_local();
    let sentence = if reminder.text == reminders::NO_TEXT {
        format!(
            "It's {}, the time you asked me to remind you of.",
            crate::hours::time(&due)
        )
    } else {
        format!("Reminder: {}.", reminder.text)
    };
    vec![
        ReplyEvent::Sentence(sentence),
        clock_card(due, &reminder.text),
    ]
}

/// Whether the card of [`read_out`] shows all that its sentence says: what
/// the reminder is for, uncut.
pub fn all_on_card(reminder: &Reminder) -> bool {
    reminder.text != reminders::NO_TEXT
        && card::plain(&reminder.text, card::MAX_SMALL) == reminder.text
}

/// What a reminder says where it rings by itself, in the terminal: like
/// [`read_out`], but one that comes late, because nothing was open to ring
/// it, says when it was for.
pub fn ring(reminder: &Reminder, now: DateTime<Local>) -> Vec<ReplyEvent> {
    let due = reminder.due_local();
    if now - due < Duration::minutes(LATE_MINUTES) {
        return read_out(reminder);
    }
    let day = if due.date_naive() == now.date_naive() {
        String::new()
    } else {
        format!("{}, ", due.format("%A, %B %-d"))
    };
    let time = crate::hours::time(&due);
    let sentence = if reminder.text == reminders::NO_TEXT {
        format!("You asked for a reminder at this time: {day}{time}.")
    } else {
        format!("Reminder from earlier ({day}{time}): {}.", reminder.text)
    };
    vec![ReplyEvent::Sentence(sentence)]
}

fn clock_card(due: DateTime<Local>, text: &str) -> ReplyEvent {
    ReplyEvent::Card(Card {
        icon: CardIcon::Clock,
        big: crate::hours::time(&due),
        small: card::plain(text, card::MAX_SMALL),
    })
}

fn not_saved(e: &std::io::Error) -> ReplyEvent {
    ReplyEvent::Note(format!("the reminder could not be saved: {e}"))
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reminder_is_all_on_its_card_unless_cut_or_nameless() {
        let reminder = |text: &str| Reminder {
            text: text.to_string(),
            ..Reminders::default().add(4_000_000_000, "x").unwrap()
        };
        assert!(all_on_card(&reminder("stretch")));
        assert!(!all_on_card(&reminder(reminders::NO_TEXT)));
        assert!(!all_on_card(&reminder(&"very long ".repeat(10))));
    }

    fn home() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        (dir, paths)
    }

    fn said(told: Option<Told>) -> String {
        told.expect("about reminders")
            .events
            .iter()
            .filter_map(|event| match event {
                ReplyEvent::Sentence(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn set_name_list_and_cancel() {
        let (_dir, paths) = home();
        let now = Local::now();
        let mut store = Reminders::default();
        let mut ask = |text: &str| answer(&paths, &mut store, text, now);
        let told = ask("remind me in 20 minutes").unwrap();
        assert!(told.set);
        assert!(said(Some(told)).ends_with("What is it for?"));
        assert!(said(ask("water the plants")).ends_with("to water the plants."));
        assert!(said(ask("what are my reminders")).starts_with("One reminder: water the plants"));
        assert_eq!(
            said(ask("cancel my reminders")),
            "Done, the reminder is gone."
        );
        assert_eq!(said(ask("what are my reminders")), "You have no reminders.");
        assert_eq!(ask("tell me a joke"), None);
        assert!(Reminders::load(&paths.reminders()).waiting.is_empty());
    }

    #[test]
    fn a_missing_time_is_asked_for_and_never_mind_ends_it() {
        let (_dir, paths) = home();
        let now = Local::now();
        let mut store = Reminders::default();
        assert!(
            !answer(&paths, &mut store, "remind me to call Sam", now)
                .unwrap()
                .set
        );
        assert!(
            answer(&paths, &mut store, "in 10 minutes", now)
                .unwrap()
                .set
        );
        assert_eq!(store.waiting[0].text, "call Sam");
        answer(&paths, &mut store, "remind me to call Dana", now);
        assert_eq!(
            said(answer(&paths, &mut store, "never mind", now)),
            "Okay, no reminder then."
        );
        assert_eq!(store.waiting.len(), 1);
    }

    #[test]
    fn two_programs_do_not_undo_each_other() {
        let (_dir, paths) = home();
        let now = Local::now();
        let (mut desktop, mut chat) = (Reminders::default(), Reminders::default());
        answer(
            &paths,
            &mut desktop,
            "remind me in 5 minutes to stretch",
            now,
        );
        answer(&paths, &mut chat, "remind me in 9 minutes to drink", now);
        answer(&paths, &mut desktop, "remind me in 7 minutes to walk", now);
        let texts: Vec<_> = desktop.waiting.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["stretch", "walk", "drink"]);
        assert_eq!(Reminders::load(&paths.reminders()).waiting, desktop.waiting);
    }

    #[test]
    fn the_brains_reminder_is_checked_and_set() {
        let (_dir, paths) = home();
        let mut store = Reminders::default();
        let remind = |when: &str| ReplyEvent::Remind {
            when: when.to_string(),
            what: "stretch".to_string(),
        };
        let events = from_model(remind("in 20 minutes"), &paths, &mut store);
        assert!(matches!(&events[0], ReplyEvent::Note(text) if text.starts_with("reminder set")));
        assert_eq!(store.waiting.len(), 1);
        let events = from_model(remind("someday"), &paths, &mut store);
        assert!(matches!(&events[0], ReplyEvent::Sentence(text) if text.starts_with("I couldn't")));
        assert_eq!(store.waiting.len(), 1);
    }

    #[test]
    fn a_late_reminder_says_when_it_was_for() {
        let now = Local::now();
        let reminder = |ago: Duration| Reminder {
            id: 1,
            due: (now - ago).timestamp(),
            text: "call Sam".to_string(),
            kind: Kind::Reminder,
            repeat: None,
        };
        let line = |r: Reminder| match &ring(&r, now)[0] {
            ReplyEvent::Sentence(text) => text.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(line(reminder(Duration::seconds(1))), "Reminder: call Sam.");
        let late = line(reminder(Duration::days(2)));
        assert!(late.starts_with("Reminder from earlier ("), "{late}");
        assert!(late.ends_with("): call Sam."), "{late}");
    }
}
