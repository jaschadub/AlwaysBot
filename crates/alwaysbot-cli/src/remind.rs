//! Reminders in the terminal, without asking the brain: `alwaysbot chat`,
//! `alwaysbot face` and `alwaysbot listen` set, list and cancel them in the
//! same file as the desktop app and ring them while they are open. Only one
//! program rings each: a chat leaves it to the desktop app, the face or
//! `listen` when one of them runs beside it.

use alwaysbot_core::instance;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::reminders::{self, Asked, Reminders, Seen};
use alwaysbot_core::reminding;
use alwaysbot_core::reply::ReplyEvent;
use chrono::Local;

/// What a one-off message gets when nothing is open that could ring.
const NOTHING_RINGS: &str = "Nothing is open that could ring it, so none was set. Start the \
                             desktop app, `alwaysbot face` or `alwaysbot chat` and ask there.";

/// Where a reminder set in a chat rings, said once per chat.
const RINGS_WHILE_OPEN: &str = "it rings while AlwaysBot is open: this chat, `alwaysbot \
                                face` or the desktop app";

/// Who asks and who rings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// `alwaysbot face` or `listen`: the one AlwaysBot that runs.
    TheBot,
    /// `alwaysbot chat`, which may run beside it.
    Chat,
    /// One message, then the program ends.
    Once,
}

pub struct Desk {
    paths: Paths,
    place: Place,
    store: Reminders,
    seen: Seen,
    said_where: bool,
}

impl Desk {
    /// Also says in the prompt whether reminders can be set here.
    pub fn new(paths: &Paths, place: Place) -> Self {
        reminders::set_can_set(place != Place::Once || instance::running(paths));
        Self::at(paths, place)
    }

    fn at(paths: &Paths, place: Place) -> Self {
        Self {
            paths: paths.clone(),
            place,
            store: Reminders::default(),
            seen: Seen::default(),
            said_where: false,
        }
    }

    /// Whether another AlwaysBot is open that rings reminders.
    fn rings_elsewhere(&self) -> bool {
        self.place != Place::TheBot && instance::running(&self.paths)
    }

    /// Answers `text` when it is about reminders and does what it asks;
    /// `None` when it is about something else.
    pub fn answer(&mut self, text: &str) -> Option<Vec<ReplyEvent>> {
        let now = Local::now();
        if self.place == Place::Once
            && matches!(
                reminders::understand(text, now),
                Some(Asked::Set { .. } | Asked::NeedWhen { .. })
            )
            && !self.rings_elsewhere()
        {
            return Some(vec![ReplyEvent::Sentence(NOTHING_RINGS.to_string())]);
        }
        let told = reminding::answer(&self.paths, &mut self.store, text, now)?;
        let mut events = told.events;
        if told.set {
            events.extend(self.say_where());
        }
        Some(events)
    }

    /// Sets a reminder the brain asked for; other events pass through.
    pub fn brain_asked(&mut self, event: ReplyEvent) -> Vec<ReplyEvent> {
        if !matches!(event, ReplyEvent::Remind { .. }) {
            return vec![event];
        }
        if self.place == Place::Once && !self.rings_elsewhere() {
            return vec![ReplyEvent::Note(NOTHING_RINGS.to_string())];
        }
        let mut events = reminding::from_model(event, &self.paths, &mut self.store);
        if matches!(events.first(), Some(ReplyEvent::Note(_))) {
            events.extend(self.say_where());
        }
        events
    }

    fn say_where(&mut self) -> Option<ReplyEvent> {
        if self.place != Place::Chat || self.said_where || self.rings_elsewhere() {
            return None;
        }
        self.said_where = true;
        Some(ReplyEvent::Note(RINGS_WHILE_OPEN.to_string()))
    }

    /// The reminders that ring here now, crossed off, each as what to show
    /// and say. Cheap enough to call every second.
    pub fn ring(&mut self) -> Vec<Vec<ReplyEvent>> {
        let file = self.paths.reminders();
        self.store.reload_if_changed(&file, &mut self.seen);
        let now = Local::now();
        if self.store.due(now.timestamp()).next().is_none() || self.rings_elsewhere() {
            return Vec::new();
        }
        match self.store.take_due(&file, now.timestamp()) {
            Ok(due) => due.iter().map(|r| reminding::ring(r, now)).collect(),
            Err(e) => {
                // Crossed off here at least, so they ring once and not
                // every second.
                let due: Vec<_> = self.store.due(now.timestamp()).cloned().collect();
                let mut rung: Vec<_> = Vec::new();
                for reminder in &due {
                    self.store.done(reminder.id, now.timestamp());
                    rung.push(reminding::ring(reminder, now));
                }
                rung.push(vec![ReplyEvent::Note(format!(
                    "the reminder could not be crossed off: {e}"
                ))]);
                rung
            }
        }
    }

    /// What to know when the chat closes with reminders still waiting and
    /// nothing else open to ring them.
    pub fn left_waiting(&mut self) -> Option<String> {
        self.store.reload(&self.paths.reminders());
        let count = self.store.waiting.len();
        if count == 0 || self.rings_elsewhere() {
            return None;
        }
        let what = match count {
            1 => "1 reminder is".to_string(),
            n => format!("{n} reminders are"),
        };
        Some(format!(
            "{what} still waiting. AlwaysBot rings only while it is open: the desktop app, \
             `alwaysbot face` or `alwaysbot chat`."
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        (dir, paths)
    }

    fn overdue(paths: &Paths, text: &str) {
        let due = Local::now().timestamp() - 1;
        Reminders::default()
            .change(&paths.reminders(), |store| store.add(due, text))
            .unwrap()
            .unwrap();
    }

    fn has(events: &[ReplyEvent], words: &str) -> bool {
        events.iter().any(|event| match event {
            ReplyEvent::Sentence(text) | ReplyEvent::Note(text) => text.contains(words),
            _ => false,
        })
    }

    #[test]
    fn a_chat_sets_a_reminder_and_says_once_where_it_rings() {
        let (_dir, paths) = home();
        let mut desk = Desk::at(&paths, Place::Chat);
        let events = desk.answer("remind me in 20 minutes to stretch").unwrap();
        assert!(has(&events, "I'll remind you") && has(&events, RINGS_WHILE_OPEN));
        let events = desk.answer("remind me in 30 minutes to walk").unwrap();
        assert!(!has(&events, RINGS_WHILE_OPEN));
        assert_eq!(Reminders::load(&paths.reminders()).waiting.len(), 2);
        assert!(desk.ring().is_empty(), "not due yet");
        assert!(desk.left_waiting().unwrap().starts_with("2 reminders are"));
        assert_eq!(desk.answer("tell me a joke"), None);
    }

    #[test]
    fn a_due_reminder_rings_in_one_chat_only() {
        let (_dir, paths) = home();
        let mut one = Desk::at(&paths, Place::Chat);
        let mut two = Desk::at(&paths, Place::Chat);
        assert!(one.ring().is_empty() && two.ring().is_empty());
        overdue(&paths, "stretch");
        let rung = one.ring();
        assert!(has(&rung[0], "Reminder: stretch."), "{rung:?}");
        assert!(one.ring().is_empty() && two.ring().is_empty());
        assert_eq!(one.left_waiting(), None);
    }

    #[test]
    fn a_chat_leaves_ringing_to_the_running_bot() {
        let (_dir, paths) = home();
        let running = instance::claim(&paths, "the desktop app").unwrap();
        let mut chat = Desk::at(&paths, Place::Chat);
        let events = chat.answer("remind me in 20 minutes to stretch").unwrap();
        assert!(!has(&events, RINGS_WHILE_OPEN), "{events:?}");
        assert_eq!(chat.left_waiting(), None);
        overdue(&paths, "walk");
        assert!(chat.ring().is_empty());
        // The face holds the lock itself and rings.
        assert_eq!(Desk::at(&paths, Place::TheBot).ring().len(), 1);
        drop(running);
        overdue(&paths, "drink");
        assert_eq!(chat.ring().len(), 1);
    }

    #[test]
    fn a_one_off_message_sets_one_only_when_something_can_ring_it() {
        let (_dir, paths) = home();
        let mut once = Desk::at(&paths, Place::Once);
        let ask = "remind me in 20 minutes to stretch";
        let remind = || ReplyEvent::Remind {
            when: "in 20 minutes".to_string(),
            what: "walk".to_string(),
        };
        assert!(has(&once.answer(ask).unwrap(), NOTHING_RINGS));
        assert!(has(&once.brain_asked(remind()), NOTHING_RINGS));
        assert!(has(
            &once.answer("what are my reminders").unwrap(),
            "You have no reminders."
        ));
        let _running = instance::claim(&paths, "the desktop app").unwrap();
        assert!(has(&once.answer(ask).unwrap(), "I'll remind you"));
        assert!(has(&once.brain_asked(remind()), "reminder set"));
        assert_eq!(Reminders::load(&paths.reminders()).waiting.len(), 2);
    }
}
