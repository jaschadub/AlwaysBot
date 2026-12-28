//! Simple reminders, alarms and timers: "remind me in 20 minutes to
//! stretch", "set an alarm for 2pm", "remind me 2pm take walk". Understood
//! here, without a model where the words allow (the model can hand one
//! over with a `[remind: when | what]` tag otherwise), kept in a file so
//! they outlast a restart, and handed over as envelopes when they are due.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

use chrono::{DateTime, Duration, Local, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};

/// Longest reminder text kept.
pub const MAX_TEXT: usize = 200;
/// How many reminders can wait at once.
pub const MAX_WAITING: usize = 50;
/// What a reminder set with only a time says.
pub const NO_TEXT: &str = "the reminder you asked for";
/// How far ahead a reminder may be set.
const MAX_AHEAD_DAYS: i64 = 7;

/// One change at a time in this process; a lock file keeps other
/// AlwaysBot programs out (see [`Reminders::change`]).
static FILE_LOCK: Mutex<()> = Mutex::new(());

/// Whether this process can set reminders: something has to stay open to
/// ring them. A one-off command in the terminal turns this off.
static CAN_SET: AtomicBool = AtomicBool::new(true);

/// Says whether reminders can be set in this process.
pub fn set_can_set(can: bool) {
    CAN_SET.store(can, Ordering::Relaxed);
}

/// Whether reminders can be set in this process.
pub fn can_set() -> bool {
    CAN_SET.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminder {
    pub id: u64,
    /// When it is due, in seconds since 1970.
    pub due: i64,
    /// What to remind of, such as "call Sam".
    pub text: String,
    /// Reminder, alarm or timer; a timer shows a countdown.
    #[serde(default, skip_serializing_if = "Kind::is_reminder")]
    pub kind: Kind,
    /// When it comes back after it was read: "every day at 9".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
}

impl Reminder {
    /// The time it is due, as the user's clock shows it.
    pub fn due_local(&self) -> DateTime<Local> {
        Local
            .timestamp_opt(self.due, 0)
            .single()
            .unwrap_or_else(Local::now)
    }

    /// When it goes off, as said: "at 3:00 PM", or "every day at 9:00 AM,
    /// next tomorrow".
    pub fn said(&self, now: DateTime<Local>) -> String {
        let due = self.due_local();
        match self.repeat {
            None => when_said(due, now),
            Some(Repeat::Minutes { .. }) => format!(
                "{}, next {}",
                self.repeat.map(|r| r.said(due)).unwrap_or_default(),
                when_said(due, now)
            ),
            Some(repeat) => format!("{} at {}", repeat.said(due), crate::hours::time(&due)),
        }
    }
}

/// The reminders that wait, kept in `reminders.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminders {
    #[serde(default)]
    pub waiting: Vec<Reminder>,
    /// A question about a missing piece and when it was asked (seconds
    /// since 1970). Kept in memory only.
    #[serde(skip)]
    pub asking: Option<(Missing, i64)>,
}

impl Reminders {
    /// Reads the file; a missing or broken file is no reminders.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let partial = path.with_extension("json.partial");
        // Reminders hold what the user said; only they may read them.
        crate::private::write(&partial, text)?;
        std::fs::rename(&partial, path)
    }

    /// Loads the file, changes it and saves it under a lock, so the desktop
    /// app and a chat in a terminal never undo each other's change; this
    /// copy is then what the file holds. When it cannot be saved, nothing
    /// changes here either.
    pub fn change<R>(
        &mut self,
        path: &Path,
        change: impl FnOnce(&mut Reminders) -> R,
    ) -> std::io::Result<R> {
        let _here = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(folder) = path.parent() {
            crate::private::create_folder(folder)?;
        }
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        let mut fresh = Self::load(path);
        fresh.asking = self.asking.take();
        let out = change(&mut fresh);
        let saved = fresh.save(path);
        if let Err(e) = saved {
            self.asking = fresh.asking;
            return Err(e);
        }
        *self = fresh;
        Ok(out)
    }

    /// Takes over what the file holds, keeping an open question.
    pub fn reload(&mut self, path: &Path) {
        let asking = self.asking.take();
        *self = Self::load(path);
        self.asking = asking;
    }

    /// [`Reminders::reload`] when the file changed since `seen`. Says
    /// whether it did.
    pub fn reload_if_changed(&mut self, path: &Path, seen: &mut Seen) -> bool {
        let now = Seen::of(path);
        if now == *seen {
            return false;
        }
        *seen = now;
        self.reload(path);
        true
    }

    /// Takes the reminders due at `now` out of the file to ring them here:
    /// one that repeats moves on to its next time. Two programs that look
    /// at once never both get the same one.
    pub fn take_due(&mut self, path: &Path, now: i64) -> std::io::Result<Vec<Reminder>> {
        self.change(path, |store| {
            let due: Vec<Reminder> = store.due(now).cloned().collect();
            for reminder in &due {
                store.done(reminder.id, now);
            }
            due
        })
    }

    /// Adds a reminder and returns it, or says why it was not added.
    pub fn add(&mut self, due: i64, text: &str) -> Result<Reminder, String> {
        self.add_with(due, text, Kind::Reminder, None)
    }

    /// Adds a reminder, alarm or timer, perhaps one that repeats.
    pub fn add_with(
        &mut self,
        due: i64,
        text: &str,
        kind: Kind,
        repeat: Option<Repeat>,
    ) -> Result<Reminder, String> {
        if self.waiting.len() >= MAX_WAITING {
            return Err(format!("I already hold {MAX_WAITING} reminders"));
        }
        let id = self.waiting.iter().map(|r| r.id).max().unwrap_or(0) + 1;
        let reminder = Reminder {
            id,
            due,
            text: text.to_string(),
            kind,
            repeat,
        };
        self.waiting.push(reminder.clone());
        self.waiting.sort_by_key(|r| r.due);
        Ok(reminder)
    }

    /// The reminders due at `now` that are not out yet, oldest first.
    pub fn due(&self, now: i64) -> impl Iterator<Item = &Reminder> {
        self.waiting.iter().filter(move |r| r.due <= now)
    }

    /// Gives a waiting reminder its text. False when it is gone.
    pub fn rename(&mut self, id: u64, text: &str) -> bool {
        match self.waiting.iter_mut().find(|r| r.id == id) {
            Some(reminder) => {
                reminder.text = text.to_string();
                true
            }
            None => false,
        }
    }

    /// The open question, if it was asked lately; an old one is dropped.
    pub fn take_asking(&mut self, now: i64) -> Option<Missing> {
        let (missing, since) = self.asking.take()?;
        (now - since <= ASKING_SECONDS).then_some(missing)
    }

    /// Takes a reminder away (it was read).
    pub fn remove(&mut self, id: u64) -> Option<Reminder> {
        let at = self.waiting.iter().position(|r| r.id == id)?;
        Some(self.waiting.remove(at))
    }

    /// A reminder was read: one that repeats moves on to its next time
    /// after `now`, any other leaves. Returns the next time, if any.
    pub fn done(&mut self, id: u64, now: i64) -> Option<i64> {
        let at = self.waiting.iter().position(|r| r.id == id)?;
        let next = self.waiting[at]
            .repeat
            .map(|repeat| repeat.next(self.waiting[at].due, now));
        match next {
            Some(next) => {
                self.waiting[at].due = next;
                self.waiting.sort_by_key(|r| r.due);
            }
            None => {
                self.waiting.remove(at);
            }
        }
        next
    }

    /// The timers still running, soonest first, for a countdown.
    pub fn timers(&self, now: i64) -> impl Iterator<Item = &Reminder> {
        self.waiting
            .iter()
            .filter(move |r| r.kind == Kind::Timer && r.due > now)
    }
}

/// What the reminders file looked like when it was last read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Seen(Option<(SystemTime, u64)>);

impl Seen {
    fn of(path: &Path) -> Self {
        let meta = std::fs::metadata(path).ok();
        Self(meta.and_then(|m| Some((m.modified().ok()?, m.len()))))
    }
}

/// How a reminder comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "every", rename_all = "snake_case")]
pub enum Repeat {
    /// Every day at the same time.
    Day,
    /// Monday to Friday at the same time.
    Weekday,
    /// The same day and time each week.
    Week,
    /// Every so many minutes, such as every 30 minutes.
    Minutes { minutes: u32 },
}

/// The shortest gap for "every N minutes".
pub const MIN_REPEAT_MINUTES: u32 = 5;

impl Repeat {
    /// The first time after `now` that follows `due` in this pattern.
    pub fn next(self, due: i64, now: i64) -> i64 {
        let step = |at: DateTime<Local>| -> DateTime<Local> {
            match self {
                Repeat::Day | Repeat::Weekday => at + Duration::days(1),
                Repeat::Week => at + Duration::days(7),
                Repeat::Minutes { minutes } => at + Duration::minutes(i64::from(minutes.max(1))),
            }
        };
        let mut at = Local
            .timestamp_opt(due, 0)
            .single()
            .unwrap_or_else(Local::now);
        // Bounded: a pattern is never more than a week apart, and a
        // computer that slept a long time skips what it missed.
        for _ in 0..100_000 {
            at = step(at);
            if at.timestamp() > now && self.allows(at) {
                return at.timestamp();
            }
        }
        now + 60
    }

    /// Whether a time fits the pattern (weekdays only for `Weekday`).
    fn allows(self, at: DateTime<Local>) -> bool {
        use chrono::Datelike;
        match self {
            Repeat::Weekday => at.weekday().num_days_from_monday() < 5,
            _ => true,
        }
    }

    /// "every day", "every weekday", "every Friday", "every 30 minutes".
    pub fn said(self, due: DateTime<Local>) -> String {
        match self {
            Repeat::Day => "every day".to_string(),
            Repeat::Weekday => "every weekday".to_string(),
            Repeat::Week => format!("every {}", due.format("%A")),
            Repeat::Minutes { minutes: 60 } => "every hour".to_string(),
            Repeat::Minutes { minutes } if minutes % 60 == 0 => {
                format!("every {} hours", minutes / 60)
            }
            Repeat::Minutes { minutes } => format!("every {minutes} minutes"),
        }
    }
}

/// Finds "every day", "daily", "every weekday", "every monday", "on
/// mondays", "every 30 minutes", "every hour" in the words after the
/// request. Returns the pattern and the words rewritten as a single time
/// ("every monday at 9" -> "monday at 9", "every 30 minutes" -> "in 30
/// minutes"), or why it cannot be used.
fn take_repeat(rest: &str) -> Option<Result<(Repeat, String), String>> {
    let padded = format!(" {rest} ");
    let splice = |phrase: &str, with: &str| -> Option<String> {
        let at = padded.find(&format!(" {phrase} "))?;
        let out = format!(
            "{} {with} {}",
            &padded[..at],
            &padded[at + phrase.len() + 2..]
        );
        Some(out.split_whitespace().collect::<Vec<_>>().join(" "))
    };
    for phrase in [
        "every day",
        "everyday",
        "each day",
        "daily",
        "every single day",
    ] {
        if let Some(out) = splice(phrase, "") {
            return Some(Ok((Repeat::Day, out)));
        }
    }
    for phrase in ["every morning", "each morning"] {
        if let Some(out) = splice(phrase, "") {
            // "every morning" with no time is 9 in the morning.
            let out = if out.contains(" at ") || out.starts_with("at ") {
                out
            } else {
                format!("at 9am {out}")
            };
            return Some(Ok((Repeat::Day, out)));
        }
    }
    for phrase in [
        "every weekday",
        "on weekdays",
        "every work day",
        "every workday",
        "weekdays",
    ] {
        if let Some(out) = splice(phrase, "") {
            return Some(Ok((Repeat::Weekday, out)));
        }
    }
    for day in [
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
        "sunday",
    ] {
        for phrase in [
            format!("every {day}"),
            format!("each {day}"),
            format!("on {day}s"),
            format!("{day}s"),
        ] {
            if let Some(out) = splice(&phrase, &format!("on {day}")) {
                return Some(Ok((Repeat::Week, out)));
            }
        }
    }
    for phrase in ["every week", "weekly"] {
        if let Some(out) = splice(phrase, "") {
            return Some(Ok((Repeat::Week, out)));
        }
    }
    // "every 30 minutes", "every hour", "every two hours", "hourly"
    if let Some(out) = splice("hourly", "in 1 hour") {
        return Some(Ok((Repeat::Minutes { minutes: 60 }, out)));
    }
    let at = padded.find(" every ")?;
    let after = &padded[at + " every ".len()..];
    let words: Vec<&str> = after.split_whitespace().collect();
    for take in (1..=4.min(words.len())).rev() {
        let span_words = words[..take].join(" ");
        let span = if matches!(span_words.as_str(), "hour" | "minute" | "half hour") {
            format!("a {span_words}")
        } else {
            span_words.clone()
        };
        if let Some(span) = span_from(&span) {
            let minutes = span.num_minutes();
            if minutes < i64::from(MIN_REPEAT_MINUTES) {
                return Some(Err(format!(
                    "I can repeat a reminder every {MIN_REPEAT_MINUTES} minutes at most"
                )));
            }
            if minutes > 7 * 24 * 60 {
                return Some(Err(
                    "I can repeat a reminder once a week at least".to_string()
                ));
            }
            let out = splice(
                &format!("every {span_words}"),
                &format!("in {minutes} minutes"),
            )?;
            return Some(Ok((
                Repeat::Minutes {
                    minutes: minutes as u32,
                },
                out,
            )));
        }
    }
    None
}

/// What kind of thing was asked for. They are all kept and handed over the
/// same way; only the words around them differ.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Reminder,
    Alarm,
    Timer,
}

impl Kind {
    fn is_reminder(&self) -> bool {
        *self == Kind::Reminder
    }

    /// "reminder", "alarm", "timer".
    pub fn word(self) -> &'static str {
        match self {
            Kind::Reminder => "reminder",
            Kind::Alarm => "alarm",
            Kind::Timer => "timer",
        }
    }

    /// The question asked when only the time is missing.
    pub fn when_question(self) -> &'static str {
        match self {
            Kind::Reminder => "When should I remind you?",
            Kind::Alarm => "What time should the alarm go off?",
            Kind::Timer => "How long should the timer run?",
        }
    }
}

/// What the user asked about reminders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// Set one: when, and what ([`NO_TEXT`] when nothing was said).
    Set {
        due: DateTime<Local>,
        text: String,
        kind: Kind,
        /// How it comes back, if it repeats.
        repeat: Option<Repeat>,
    },
    /// A reminder, alarm or timer was asked for, but the time is missing or
    /// cannot be used (`why` says so). Ask for the time only; `text` is
    /// what to remind of, possibly empty.
    NeedWhen {
        text: String,
        kind: Kind,
        why: Option<String>,
    },
    /// "what are my reminders"
    List,
    /// "cancel my reminders", "forget my reminders"
    CancelAll,
}

/// The piece of a request still missing, kept between two messages so a
/// short answer ("at 2", "take a walk") finishes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    /// The time, for a reminder of this text (possibly empty).
    When { text: String, kind: Kind },
    /// What a reminder that is already set is for.
    What { id: u64 },
}

/// A short answer to the question for a [`Missing`] piece.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// The time came: set it.
    Set {
        due: DateTime<Local>,
        text: String,
        kind: Kind,
        repeat: Option<Repeat>,
    },
    /// The time came but cannot be used; ask again.
    Again { why: String },
    /// The reminder with this id is for this.
    Named { id: u64, text: String },
    /// "never mind": nothing is set.
    Dropped,
}

/// How long a question about a missing piece stays open.
pub const ASKING_SECONDS: i64 = 180;

/// Reads a message for a reminder. `None` when it is not about reminders.
pub fn understand(text: &str, now: DateTime<Local>) -> Option<Asked> {
    let lower = tidy(text);
    let words = without_opening(&lower);
    let words = words
        .trim_end_matches(", please")
        .trim_end_matches(" please")
        .trim();
    if matches!(
        words,
        "what are my reminders"
            | "what reminders do i have"
            | "list my reminders"
            | "show my reminders"
            | "my reminders"
            | "reminders"
            | "any reminders"
            | "what alarms do i have"
            | "what are my alarms"
            | "my alarms"
            | "what timers do i have"
            | "my timers"
    ) {
        return Some(Asked::List);
    }
    if matches!(
        words,
        "cancel my reminders"
            | "cancel all reminders"
            | "cancel all my reminders"
            | "forget my reminders"
            | "clear my reminders"
            | "delete my reminders"
            | "cancel my alarms"
            | "cancel my alarm"
            | "cancel the alarm"
            | "cancel my timer"
            | "cancel the timer"
            | "cancel my timers"
    ) {
        return Some(Asked::CancelAll);
    }
    let (kind, strong, rest) = asked_for(words)?;
    let (repeat, rest) = match take_repeat(&rest) {
        Some(Ok((repeat, rest))) => (Some(repeat), rest),
        Some(Err(why)) => {
            return Some(Asked::NeedWhen {
                text: String::new(),
                kind,
                why: Some(why),
            })
        }
        None => (None, rest),
    };
    if let Some(repeat) = repeat {
        let mut asked = match when_and_what(&rest, now) {
            Some((due, what)) => checked(due, text, &what, kind, now),
            None => Asked::NeedWhen {
                text: what_only(text, &rest),
                kind,
                why: Some(format!(
                    "say when it should go off, such as \"{} at 9am\"",
                    repeat.said(now)
                )),
            },
        };
        if let Asked::Set { due, repeat: r, .. } = &mut asked {
            // "every weekday at 8" said on a Saturday starts Monday.
            if !repeat.allows(*due) {
                let next = repeat.next(due.timestamp(), due.timestamp());
                *due = Local.timestamp_opt(next, 0).single().unwrap_or(*due);
            }
            *r = Some(repeat);
        }
        return Some(asked);
    }
    match when_and_what(&rest, now) {
        Some((due, what)) => Some(checked(due, text, &what, kind, now)),
        // "remind me to stretch", "set an alarm": only the time is missing.
        None if strong => Some(Asked::NeedWhen {
            text: what_only(text, &rest),
            kind,
            why: None,
        }),
        // "ping me ..." with no time in it is not a request.
        None => None,
    }
}

/// A short answer to the question asked for a missing piece: "at 2",
/// "in 20 minutes", "2 p.m.", or for a reminder's text "take a walk".
/// `None` when the message is not such an answer; it then goes on as an
/// ordinary message.
pub fn answer(missing: &Missing, text: &str, now: DateTime<Local>) -> Option<Answer> {
    let lower = tidy(text);
    let words = without_opening(&lower)
        .trim_end_matches(" please")
        .trim_end_matches(" thanks")
        .trim_end_matches(',')
        .trim();
    if matches!(
        words,
        "never mind"
            | "nevermind"
            | "forget it"
            | "cancel"
            | "cancel it"
            | "no"
            | "nope"
            | "no thanks"
            | "don't"
            | "stop"
    ) {
        return Some(Answer::Dropped);
    }
    match missing {
        Missing::When { text: what, kind } => {
            let words = words
                .strip_prefix("make it ")
                .or_else(|| words.strip_prefix("how about "))
                .or_else(|| words.strip_prefix("um "))
                .unwrap_or(words);
            // A whole time, and perhaps what it is for: "2pm to walk".
            let (due, more) = match when_from(words, now, true) {
                Some(due) => (due, String::new()),
                None => when_and_what(words, now)?,
            };
            let what = if what.is_empty() {
                original_case(text, &more)
            } else {
                what.clone()
            };
            Some(
                match checked(due, &what, &what.to_lowercase(), *kind, now) {
                    Asked::Set {
                        due,
                        text,
                        kind,
                        repeat,
                    } => Answer::Set {
                        due,
                        text,
                        kind,
                        repeat,
                    },
                    Asked::NeedWhen { why, .. } => Answer::Again {
                        why: why.unwrap_or_default(),
                    },
                    _ => return None,
                },
            )
        }
        Missing::What { id } => {
            if words.is_empty()
                || text.contains('?')
                || text.trim_start().starts_with('/')
                || words.split_whitespace().count() > 12
            {
                return None;
            }
            let first = words.split_whitespace().next().unwrap_or("");
            if matches!(
                first,
                "what"
                    | "when"
                    | "where"
                    | "who"
                    | "why"
                    | "how"
                    | "is"
                    | "are"
                    | "can"
                    | "could"
                    | "do"
                    | "does"
                    | "will"
                    | "would"
                    | "should"
                    | "tell"
                    | "show"
                    | "open"
                    | "play"
                    | "hey"
            ) {
                return None;
            }
            let what = ["it's to ", "it is to ", "to ", "that ", "about ", "for "]
                .iter()
                .find_map(|p| words.strip_prefix(p))
                .unwrap_or(words);
            let text = clean(&original_case(text, what));
            (!text.is_empty()).then_some(Answer::Named { id: *id, text })
        }
    }
}

/// Reads a reminder the model asked for with a `[remind: when | what]`
/// tag, where `when` is a time like "14:00", "2pm", "tomorrow 9:00", "in 20
/// minutes" or "2026-03-10 14:00". Says why when it cannot be set.
pub fn from_model(
    when: &str,
    what: &str,
    now: DateTime<Local>,
) -> Result<(DateTime<Local>, String), String> {
    let when_lower = tidy(when);
    let due = dated(&when_lower, now)
        .or_else(|| twenty_four_hour(&when_lower, now))
        .or_else(|| when_from(&when_lower, now, true))
        .ok_or_else(|| format!("I could not read the time \"{}\"", clean(when)))?;
    match checked(due, what, &what.to_lowercase(), Kind::Reminder, now) {
        Asked::Set { due, text, .. } => Ok((due, text)),
        Asked::NeedWhen { why, .. } => Err(why.unwrap_or_default()),
        _ => Err("that time cannot be used".to_string()),
    }
}

/// "14:00" from the model is a 24-hour time: today, or tomorrow once it
/// has passed (never "2 in the afternoon" for "02:00").
fn twenty_four_hour(when: &str, now: DateTime<Local>) -> Option<DateTime<Local>> {
    let (h, m) = when.split_once(':')?;
    if h.is_empty() || h.len() > 2 || m.len() != 2 {
        return None;
    }
    let time = NaiveTime::from_hms_opt(h.parse().ok()?, m.parse().ok()?, 0)?;
    let due = Local
        .from_local_datetime(&now.date_naive().and_time(time))
        .earliest()?;
    Some(if due <= now {
        due + Duration::days(1)
    } else {
        due
    })
}

/// "2026-03-10 14:00" or "2026-03-10T14:00".
fn dated(when: &str, _now: DateTime<Local>) -> Option<DateTime<Local>> {
    let when = when.replace('t', " ");
    let (day, time) = when.split_once(' ')?;
    let day = chrono::NaiveDate::parse_from_str(day.trim(), "%Y-%m-%d").ok()?;
    let (time, ..) = clock_time(time.trim())?;
    Local.from_local_datetime(&day.and_time(time)).earliest()
}

/// Turns a time and the words for what into an answer: set, or ask for
/// another time when this one has passed or is too far ahead.
fn checked(
    due: DateTime<Local>,
    original: &str,
    what: &str,
    kind: Kind,
    now: DateTime<Local>,
) -> Asked {
    let text = if what.trim().is_empty() {
        String::new()
    } else {
        clean(&original_case(original, what))
    };
    let why = if due <= now {
        Some(format!("{} has passed already", crate::hours::time(&due)))
    } else if due - now > Duration::days(MAX_AHEAD_DAYS) {
        Some(format!("I keep reminders for up to {MAX_AHEAD_DAYS} days"))
    } else {
        None
    };
    match why {
        Some(why) => Asked::NeedWhen {
            text,
            kind,
            why: Some(why),
        },
        None => Asked::Set {
            due,
            text: if text.is_empty() {
                NO_TEXT.to_string()
            } else {
                text
            },
            kind,
            repeat: None,
        },
    }
}

/// What to remind of when no time was found: "to stretch" -> "stretch".
fn what_only(original: &str, rest: &str) -> String {
    let what = ["to ", "that ", "about ", "for "]
        .iter()
        .find_map(|p| rest.strip_prefix(p))
        .unwrap_or(rest)
        .trim();
    if what.is_empty() {
        String::new()
    } else {
        clean(&original_case(original, what))
    }
}

/// Lower case, end punctuation off, and "2.30" read as "2:30". Commas are
/// kept apart from the time they follow.
fn tidy(text: &str) -> String {
    let lower = text.trim().to_lowercase();
    let lower = lower.trim_end_matches(['.', '!', '?']).trim();
    let chars: Vec<char> = lower.chars().collect();
    let mut out = String::with_capacity(lower.len());
    for (i, c) in chars.iter().enumerate() {
        let digit = |j: usize| chars.get(j).is_some_and(|c| c.is_ascii_digit());
        if *c == '.' && i > 0 && digit(i - 1) && digit(i + 1) && digit(i + 2) && !digit(i + 3) {
            out.push(':');
        } else {
            out.push(*c);
        }
    }
    out
}

/// Takes off what people put before a request: "hey", "please", "can
/// you", or the bot's name with a comma ("Buddy, remind me ...").
fn without_opening(text: &str) -> &str {
    let mut words = text.trim();
    loop {
        let before = words;
        for opening in [
            "hey",
            "hi",
            "ok",
            "okay",
            "so",
            "um",
            "uh",
            "please",
            "can you",
            "could you",
            "would you",
            "will you",
            "you",
            "i want you to",
            "i need you to",
            "i'd like you to",
            "i would like you to",
            "i want to",
            "i'd like to",
            "i would like to",
            "i need",
            "i want",
            "go ahead and",
        ] {
            if let Some(rest) = words.strip_prefix(opening) {
                if rest.is_empty() || rest.starts_with([' ', ',']) {
                    words = rest.trim_start_matches(',').trim_start();
                }
            }
        }
        // One word followed by a comma is someone being addressed.
        if let Some((first, rest)) = words.split_once(", ") {
            if !first.is_empty() && first.len() <= 24 && !first.contains(' ') {
                words = rest.trim_start();
            }
        }
        if words == before {
            return words;
        }
    }
}

/// Finds a request for a reminder, alarm or timer: "remind me ...", "set
/// an alarm for ...", "timer 10 minutes", "wake me up at 7". Returns its
/// kind, whether it is plainly such a request even without a time, and
/// what follows ("in 20 minutes to stretch").
fn asked_for(words: &str) -> Option<(Kind, bool, String)> {
    let after = |words: &str, opening: &str| -> Option<String> {
        let rest = words.strip_prefix(opening)?;
        if rest.is_empty() || rest.starts_with([' ', ':', ',']) {
            Some(rest.trim_start_matches([':', ',']).trim().to_string())
        } else {
            None
        }
    };
    // Verbs that need no noun after them.
    for (opening, kind, strong) in [
        ("remind me", Kind::Reminder, true),
        ("remember to remind me", Kind::Reminder, true),
        ("don't let me forget", Kind::Reminder, true),
        ("do not let me forget", Kind::Reminder, true),
        ("make sure i remember", Kind::Reminder, true),
        ("wake me up", Kind::Alarm, true),
        ("wake me", Kind::Alarm, true),
        ("ping me", Kind::Reminder, false),
        ("nudge me", Kind::Reminder, false),
        ("alert me", Kind::Reminder, false),
        ("let me know", Kind::Reminder, false),
    ] {
        if let Some(rest) = after(words, opening) {
            return Some((kind, strong, rest));
        }
    }
    // "[set|add|make|create|start|put|schedule] [me|up] [a|an|another] noun".
    let mut rest = words;
    let mut verb = false;
    for v in [
        "set up", "set", "add", "make", "create", "start", "put in", "put", "schedule", "new",
    ] {
        if let Some(r) = rest.strip_prefix(v) {
            if r.starts_with(' ') {
                rest = r.trim_start();
                verb = true;
                break;
            }
        }
    }
    if verb {
        for filler in ["me ", "up ", "myself "] {
            rest = rest.strip_prefix(filler).unwrap_or(rest);
        }
    }
    for article in ["a ", "an ", "another ", "one ", "the "] {
        rest = rest.strip_prefix(article).unwrap_or(rest);
    }
    for (noun, kind) in [
        ("reminder", Kind::Reminder),
        ("alarm clock", Kind::Alarm),
        ("alarm", Kind::Alarm),
        ("timer", Kind::Timer),
    ] {
        if let Some(rest) = after(rest, noun) {
            // A bare noun ("reminder ...", "alarm ...") is a request only
            // with a time in it, so "alarm clocks are loud" is not.
            return Some((kind, verb, rest));
        }
    }
    None
}

/// The words as the user wrote them, found again by their lower-case form.
fn original_case(text: &str, lower: &str) -> String {
    let lowered = text.to_lowercase();
    match lowered.find(lower) {
        // Lower-casing kept the length (ASCII and most letters), so the
        // same place holds the original words.
        Some(at) if lowered.len() == text.len() && text.is_char_boundary(at) => {
            text[at..at + lower.len()].to_string()
        }
        _ => lower.to_string(),
    }
}

fn clean(text: &str) -> String {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = text
        .trim_end_matches(['.', '!', '?', ','])
        .trim_end_matches(" please")
        .to_string();
    if text.chars().count() > MAX_TEXT {
        let cut: String = text.chars().take(MAX_TEXT - 1).collect();
        format!("{cut}…")
    } else {
        text
    }
}

/// Splits "in 20 minutes to stretch", "2pm today take walk" or "to
/// stretch at 3pm" into a time and what to remind of (possibly empty).
fn when_and_what(rest: &str, now: DateTime<Local>) -> Option<(DateTime<Local>, String)> {
    let rest = rest.trim().trim_end_matches(',');
    if rest.is_empty() {
        return None;
    }
    // Only a time: "for 12:18", "in 10 minutes".
    if let Some(due) = when_from(rest, now, false) {
        return Some((due, String::new()));
    }
    // When first: "in 20 minutes to x", "at 3pm, x", "2pm today take walk".
    // The longest time wins, so "2pm today" is not "2pm" and "today ...".
    for joiner in [" to ", " that ", " about ", ", ", " "] {
        let mut best = None;
        for (at, _) in rest.match_indices(joiner) {
            let (when, what) = (&rest[..at], rest[at + joiner.len()..].trim());
            if what.is_empty() {
                continue;
            }
            if let Some(due) = when_from(when.trim(), now, false) {
                best = Some((due, what));
            }
        }
        if let Some((due, what)) = best {
            let what = ["to ", "that ", "about "]
                .iter()
                .find_map(|p| what.strip_prefix(p))
                .unwrap_or(what);
            return Some((due, what.to_string()));
        }
    }
    // What first: "to stretch in 20 minutes", "take a walk 2pm".
    let what_first = ["to ", "that ", "about ", "for "]
        .iter()
        .find_map(|p| rest.strip_prefix(p))
        .unwrap_or(rest);
    for (at, _) in what_first.match_indices(' ') {
        let (what, when) = (what_first[..at].trim(), what_first[at..].trim());
        if let Some(due) = when_from(when, now, false) {
            if !what.is_empty() {
                return Some((due, what.to_string()));
            }
        }
    }
    None
}

/// "in 20 minutes", "in half an hour", "20 minutes from now", "for 10
/// minutes", "at 3pm", "2 p.m.", "two thirty pm", "at 15:30", "noon",
/// "tomorrow at 9", "2pm today", "tomorrow", "on Friday", "Friday at 4pm".
/// A bare hour ("9") counts only after "at" or when `lenient` (an answer
/// to "when?"), so "remind me 5 things" holds no time.
fn when_from(when: &str, now: DateTime<Local>, lenient: bool) -> Option<DateTime<Local>> {
    let when = when.trim().trim_end_matches(',').trim();
    if when.is_empty() {
        return None;
    }
    for suffix in [" from now", " later"] {
        if let Some(span) = when.strip_suffix(suffix) {
            return span_from(span).map(|span| now + span);
        }
    }
    for prefix in ["in ", "after ", "within "] {
        if let Some(span) = when.strip_prefix(prefix) {
            return span_from(span).map(|span| now + span);
        }
    }
    // "for 10 minutes" (a timer) or "for 3pm" (a time).
    if let Some(after) = when.strip_prefix("for ") {
        if let Some(span) = span_from(after) {
            return Some(now + span);
        }
        return at_time(after, true, now);
    }
    // "set a timer 10 minutes"
    if let Some(span) = span_from(when) {
        return Some(now + span);
    }
    at_time(when, lenient, now)
}

/// A time of day, a day, or both in either order: "at 3pm", "2pm today",
/// "tomorrow at 9", "friday 4pm", "at 4pm on friday".
fn at_time(when: &str, lenient: bool, now: DateTime<Local>) -> Option<DateTime<Local>> {
    let today = now.date_naive();
    let morning = NaiveTime::from_hms_opt(9, 0, 0)?;
    // A time with "at" in front may be a bare hour; without, it must say
    // am/pm, have minutes, or be noon or midnight.
    let time = |words: &str| -> Option<(NaiveTime, bool)> {
        let words = words.trim();
        let (words, had_at) = match ["at ", "around ", "about ", "by "]
            .iter()
            .find_map(|p| words.strip_prefix(p))
        {
            Some(rest) => (rest, true),
            None => (words, lenient),
        };
        let (time, vague, ambiguous) = clock_time(words.trim())?;
        (had_at || !vague).then_some((time, ambiguous))
    };
    let found = time(when)
        .map(|(t, plain)| (None, t, plain))
        .or_else(|| day_from(when, today).map(|d| (Some(d), morning, false)))
        .or_else(|| {
            when.match_indices(' ').find_map(|(i, _)| {
                let (left, right) = (&when[..i], &when[i..]);
                if let (Some((t, plain)), Some(d)) = (time(left), day_from(right, today)) {
                    return Some((Some(d), t, plain));
                }
                let (Some(d), Some((t, plain))) = (day_from(left, today), time(right)) else {
                    return None;
                };
                Some((Some(d), t, plain))
            })
        });
    let (day, time, plain) = found?;
    let mut due = Local
        .from_local_datetime(&day.unwrap_or(today).and_time(time))
        .earliest()?;
    // "at 3pm" when it is 4pm means tomorrow; "at 9" in the evening means
    // 9 tonight when that is still ahead.
    if day.is_none() && due <= now {
        let later = due + Duration::hours(12);
        due = if plain && later > now {
            later
        } else {
            due + Duration::days(1)
        };
    }
    // "today at 9" said at ten in the morning: nine tonight.
    if day == Some(today) && due <= now && plain {
        let later = due + Duration::hours(12);
        if later > now {
            due = later;
        }
    }
    Some(due)
}

/// "today", "tomorrow", "friday", "on friday": the next such day, a week
/// ahead when it is today.
fn day_from(day: &str, today: chrono::NaiveDate) -> Option<chrono::NaiveDate> {
    let day = day.trim();
    let day = day.strip_prefix("on ").unwrap_or(day).trim();
    let day = day.strip_prefix("next ").unwrap_or(day);
    let day = day.strip_prefix("this ").unwrap_or(day);
    match day {
        "today" | "tonight" | "this afternoon" | "this evening" | "afternoon" | "evening" => {
            return Some(today)
        }
        "tomorrow" | "tomorrow morning" | "tmrw" | "tomorow" => return today.succ_opt(),
        _ => {}
    }
    use chrono::{Datelike, Weekday};
    let wanted = match day {
        "monday" | "mon" => Weekday::Mon,
        "tuesday" | "tue" | "tues" => Weekday::Tue,
        "wednesday" | "wed" => Weekday::Wed,
        "thursday" | "thu" | "thurs" => Weekday::Thu,
        "friday" | "fri" => Weekday::Fri,
        "saturday" | "sat" => Weekday::Sat,
        "sunday" | "sun" => Weekday::Sun,
        _ => return None,
    };
    let ahead = (wanted.num_days_from_monday() + 7 - today.weekday().num_days_from_monday()) % 7;
    let ahead = if ahead == 0 { 7 } else { ahead };
    today.checked_add_days(chrono::Days::new(u64::from(ahead)))
}

/// A number said as a word, up to sixty.
fn number_word(word: &str) -> Option<i64> {
    const ONES: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    if let Some(n) = ONES.iter().position(|w| *w == word) {
        return Some(n as i64);
    }
    let (tens, ones) = word.split_once('-').unwrap_or((word, ""));
    let tens = match tens {
        "twenty" => 20,
        "thirty" => 30,
        "forty" => 40,
        "fifty" => 50,
        "sixty" => 60,
        _ => return None,
    };
    if ones.is_empty() {
        return Some(tens);
    }
    let ones = ONES
        .iter()
        .position(|w| *w == ones)
        .filter(|n| (1..10).contains(n))?;
    Some(tens + ones as i64)
}

fn span_from(span: &str) -> Option<Duration> {
    let span = span.trim();
    let span = span.strip_prefix("about ").unwrap_or(span);
    match span {
        "a minute" | "one minute" => return Some(Duration::minutes(1)),
        "half an hour" | "half hour" | "a half hour" | "30 min" => {
            return Some(Duration::minutes(30))
        }
        "an hour" | "one hour" | "a hour" => return Some(Duration::hours(1)),
        "an hour and a half" | "one and a half hours" | "an hour and half" => {
            return Some(Duration::minutes(90))
        }
        "a quarter of an hour" | "a quarter hour" | "quarter of an hour" | "quarter hour" => {
            return Some(Duration::minutes(15))
        }
        "a few minutes" | "a couple minutes" | "a couple of minutes" => {
            return Some(Duration::minutes(5))
        }
        _ => {}
    }
    // "1 hour 30 minutes", "2 hours and 10 minutes", "20 minutes", "90 min",
    // "twenty five minutes"
    let mut total = Duration::zero();
    let mut words = span.split_whitespace().filter(|w| *w != "and").peekable();
    let mut any = false;
    while let Some(word) = words.next() {
        let (number, unit) = match word.find(|c: char| !c.is_ascii_digit()) {
            // "20m", "2h"
            Some(at) if at > 0 => (word[..at].to_string(), word[at..].to_string()),
            _ => {
                let mut number = word.to_string();
                // "twenty five"
                if let (Some(tens), Some(next)) = (number_word(word), words.peek()) {
                    if tens % 10 == 0 && tens >= 20 {
                        if let Some(ones) = number_word(next).filter(|n| (1..10).contains(n)) {
                            number = (tens + ones).to_string();
                            words.next();
                        }
                    }
                }
                (number, words.next()?.to_string())
            }
        };
        let number: i64 = match number.as_str() {
            "a" | "an" => 1,
            n => n.parse().ok().or_else(|| number_word(n))?,
        };
        if !(1..=10_000).contains(&number) {
            return None;
        }
        total += match unit.trim_end_matches(',') {
            "s" | "sec" | "secs" | "second" | "seconds" => Duration::seconds(number),
            "m" | "min" | "mins" | "minute" | "minutes" => Duration::minutes(number),
            "h" | "hr" | "hrs" | "hour" | "hours" => Duration::hours(number),
            "day" | "days" => Duration::days(number),
            _ => return None,
        };
        any = true;
    }
    any.then_some(total)
}

/// "3pm", "3 pm", "2 p.m.", "3:30pm", "15:30", "9", "two pm", "two thirty
/// pm", "half past two", "noon", "midnight". Also says whether it was a
/// plain hour with nothing to tell morning from evening.
fn clock_time(time: &str) -> Option<(NaiveTime, bool, bool)> {
    let time = time.trim();
    let time = time.strip_suffix(" sharp").unwrap_or(time);
    match time {
        "noon" | "midday" | "12 noon" | "lunchtime" => {
            return Some((NaiveTime::from_hms_opt(12, 0, 0)?, false, false))
        }
        "midnight" => return Some((NaiveTime::from_hms_opt(0, 0, 0)?, false, false)),
        _ => {}
    }
    // Words to digits: "two thirty p.m." -> "2 30 pm".
    let mut tokens: Vec<String> = Vec::new();
    for word in time.split_whitespace() {
        let word = word.replace('.', "");
        match word.as_str() {
            "am" | "pm" | "oclock" | "o'clock" => tokens.push(word),
            "in" | "the" => {}
            "morning" => tokens.push("am".into()),
            "afternoon" | "evening" | "night" | "tonight" => tokens.push("pm".into()),
            "oh" => tokens.push("0".into()),
            w => match number_word(w) {
                Some(n) => tokens.push(n.to_string()),
                None => tokens.push(w.to_string()),
            },
        }
    }
    // "half past 2", "quarter past 2", "quarter to 3".
    let phrase = tokens.join(" ");
    let phrase = phrase.strip_prefix("a ").unwrap_or(&phrase);
    for (lead, minutes, back) in [
        ("half past ", 30, false),
        ("quarter past ", 15, false),
        ("quarter after ", 15, false),
        ("quarter to ", 45, true),
        ("quarter of ", 45, true),
    ] {
        if let Some(rest) = phrase.strip_prefix(lead) {
            let (hour_part, suffix) = rest.split_once(' ').unwrap_or((rest, ""));
            let hour: u32 = hour_part.parse().ok()?;
            let hour = if back { (hour + 11) % 12 } else { hour };
            let hour = if hour == 0 { 12 } else { hour };
            return clock_time(&format!("{hour}:{minutes} {suffix}"));
        }
    }
    // "2 30 pm" -> "2:30pm"; "2 0 5" (two oh five) -> "2:05".
    let numbers: Vec<&String> = tokens
        .iter()
        .take_while(|t| t.chars().all(|c| c.is_ascii_digit()))
        .collect();
    let compact = if numbers.len() >= 2 && numbers.len() <= 3 && !tokens[0].contains(':') {
        let minutes: String = numbers[1..].iter().map(|s| s.as_str()).collect();
        let rest: String = tokens[numbers.len()..].concat();
        format!("{}:{}{}", numbers[0], minutes, rest)
    } else {
        tokens.concat()
    };
    let (digits, half) = if let Some(d) = compact.strip_suffix("am") {
        (d, Some(false))
    } else if let Some(d) = compact.strip_suffix("pm") {
        (d, Some(true))
    } else if let Some(d) = compact
        .strip_suffix("o'clock")
        .or_else(|| compact.strip_suffix("oclock"))
    {
        (d, None)
    } else {
        (compact.as_str(), None)
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit() || c == ':') {
        return None;
    }
    let colon = digits.contains(':');
    let (hour, minute) = match digits.split_once(':') {
        Some((h, m)) if m.len() == 2 => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
        Some(_) => return None,
        // "230pm", "1430"
        None if digits.len() >= 3 && digits.len() <= 4 => {
            let (h, m) = digits.split_at(digits.len() - 2);
            (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?)
        }
        None => (digits.parse::<u32>().ok()?, 0),
    };
    if minute > 59 {
        return None;
    }
    let oclock = compact.ends_with("o'clock") || compact.ends_with("oclock");
    let hour = match half {
        Some(pm) if (1..=12).contains(&hour) => hour % 12 + if pm { 12 } else { 0 },
        Some(_) => return None,
        None if hour <= 23 => hour,
        None => return None,
    };
    // Nothing but a number: a time only after "at".
    let vague = half.is_none() && !colon && !oclock;
    // Could be morning or evening.
    let ambiguous = half.is_none() && hour < 12;
    NaiveTime::from_hms_opt(hour, minute, 0).map(|t| (t, vague, ambiguous))
}

/// What the model is told about reminders with every message, so that it
/// never claims to have set one and can say what is set.
pub fn prompt_note(reminders: &Reminders, now: DateTime<Local>) -> String {
    note_for(reminders, now, can_set())
}

/// What the model is told when reminders cannot be set where it runs.
const CANNOT_SET_RULE: &str = "Reminders, alarms and timers cannot be set right now: \
                nothing stays open to ring them. They work in the AlwaysBot desktop \
                app, `alwaysbot face` and an open `alwaysbot chat`. If asked for one, \
                say so in one short line. Never use a reminder tag and never say one \
                is set.";

fn note_for(reminders: &Reminders, now: DateTime<Local>, can_set: bool) -> String {
    if !can_set {
        let set = set_now(reminders, now);
        return if set.is_empty() {
            format!("{CANNOT_SET_RULE} No reminders are set right now.")
        } else {
            format!(
                "{CANNOT_SET_RULE} Reminders set earlier: {}.",
                set.join("; ")
            )
        };
    }
    let rule = "Reminders, alarms and timers: AlwaysBot understands most requests for \
                them itself, before they reach you. If one still reaches you, set it \
                with a tag like [remind: 14:00 | take a walk]: first the time, as \
                24-hour HH:MM for today, \"tomorrow HH:MM\", a weekday and HH:MM, \
                \"in 20 minutes\" or YYYY-MM-DD HH:MM, then what it is for (may be \
                empty). AlwaysBot checks the time, sets it and shows it on a card, so \
                say one short line such as \"I'll remind you at 2 PM.\" If the time is \
                missing, ask only for the time. Never tell anyone to word a reminder \
                differently, and never say one is set without the tag.";
    let set = set_now(reminders, now);
    if set.is_empty() {
        format!("{rule} No reminders are set right now.")
    } else {
        format!("{rule} Reminders set right now: {}.", set.join("; "))
    }
}

/// A time said on its own ("3", "3pm", "in an hour", "tomorrow at 9"),
/// for other jobs that need one, such as "mute until 3".
pub fn time_from(words: &str, now: DateTime<Local>) -> Option<DateTime<Local>> {
    let words = tidy(words);
    when_from(&words, now, true)
}

/// The reminders waiting, each as "what (when)", the first ten.
pub fn set_now(reminders: &Reminders, now: DateTime<Local>) -> Vec<String> {
    reminders
        .waiting
        .iter()
        .take(10)
        .map(|r| format!("{} ({})", r.text, r.said(now)))
        .collect()
}

/// How a due time reads: "at 3:00 PM", or "tomorrow at 9:00 AM" (or
/// "at 15:00" on the 24-hour clock, see [`crate::hours`]).
pub fn when_said(due: DateTime<Local>, now: DateTime<Local>) -> String {
    let day = if due.date_naive() == now.date_naive() {
        String::new()
    } else if Some(due.date_naive()) == now.date_naive().succ_opt() {
        "tomorrow ".to_string()
    } else {
        format!("{} ", due.format("%A"))
    };
    format!("{day}at {}", crate::hours::time(&due))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u32, m: u32) -> DateTime<Local> {
        let day = chrono::NaiveDate::from_ymd_opt(2026, 3, 10).unwrap();
        Local
            .from_local_datetime(&day.and_hms_opt(h, m, 0).unwrap())
            .earliest()
            .unwrap()
    }

    fn set(text: &str, now: DateTime<Local>) -> (DateTime<Local>, String) {
        match understand(text, now) {
            Some(Asked::Set { due, text, .. }) => (due, text),
            other => panic!("{text:?} gave {other:?}"),
        }
    }

    #[test]
    fn in_some_minutes() {
        let now = at(10, 0);
        assert_eq!(
            set("Remind me in 20 minutes to stretch", now),
            (at(10, 20), "stretch".to_string())
        );
        assert_eq!(
            set("remind me to take the pizza out in half an hour", now),
            (at(10, 30), "take the pizza out".to_string())
        );
        assert_eq!(
            set("remind me in 1 hour 30 minutes to call Sam.", now),
            (at(11, 30), "call Sam".to_string())
        );
        assert_eq!(
            set("remind me in an hour that the bus leaves", now).0,
            at(11, 0)
        );
        assert_eq!(set("remind me in 5m to check the oven", now).0, at(10, 5));
        assert_eq!(
            set("Can you remind me in 2 hours to move the car?", now),
            (at(12, 0), "move the car".to_string())
        );
    }

    #[test]
    fn at_a_time_of_day() {
        let now = at(10, 0);
        assert_eq!(
            set("remind me at 3pm to call Sam", now),
            (at(15, 0), "call Sam".to_string())
        );
        assert_eq!(set("remind me at 15:30 to leave", now).0, at(15, 30));
        assert_eq!(set("remind me to leave at 4:15 pm", now).0, at(16, 15));
        assert_eq!(set("remind me at noon to eat", now).0, at(12, 0));
        // A bare 9 in the morning after nine means nine tonight.
        assert_eq!(set("remind me at 9 to water the plants", now).0, at(21, 0));
        // 9am when it is ten already is tomorrow.
        let (due, _) = set("remind me at 9am to water the plants", now);
        assert_eq!(due, at(9, 0) + Duration::days(1));
        let (due, text) = set("remind me tomorrow at 8am to bring the keys", now);
        assert_eq!(due, at(8, 0) + Duration::days(1));
        assert_eq!(text, "bring the keys");
    }

    #[test]
    fn on_a_day_of_the_week() {
        // 10 March 2026 is a Tuesday.
        let now = at(10, 0);
        let (due, text) = set("Remind me to test it Friday", now);
        assert_eq!(
            (due, text.as_str()),
            (at(9, 0) + Duration::days(3), "test it")
        );
        assert_eq!(
            set("remind me on friday at 4pm to send the report", now).0,
            at(16, 0) + Duration::days(3)
        );
        assert_eq!(
            set("remind me to send it at 4pm on Friday", now).0,
            at(16, 0) + Duration::days(3)
        );
        // Tuesday means next Tuesday.
        assert_eq!(
            set("remind me tuesday to pay rent", now).0,
            at(9, 0) + Duration::days(7)
        );
        assert_eq!(
            set("remind me to leave at 5pm tomorrow", now).0,
            at(17, 0) + Duration::days(1)
        );
    }

    #[test]
    fn other_ways_of_asking() {
        let now = at(10, 0);
        for text in [
            "Buddy, remind me at 12:18 to call Sam",
            "hey buddy, remind me at 12:18 to call Sam",
            "Set a reminder for 12:18 to call Sam",
            "set a reminder at 12:18pm to call Sam",
            "Can you set a reminder for 12:18 to call Sam?",
            "Reminder: call Sam at 12:18",
        ] {
            assert_eq!(
                set(text, now),
                (at(12, 18), "call Sam".to_string()),
                "{text}"
            );
        }
        assert_eq!(
            set("set a reminder for 12:18", now),
            (at(12, 18), NO_TEXT.to_string())
        );
        assert_eq!(set("remind me in 5 minutes", now).0, at(10, 5));
        assert_eq!(understand("don't remind me of that", now), None);
        assert_eq!(understand("did you remind me", now), None);
        assert_eq!(understand("reminders are useful", now), None);
    }

    #[test]
    fn the_original_spelling_is_kept() {
        let (_, text) = set("Remind me in 10 minutes to email Dr. Müller", at(10, 0));
        assert_eq!(text, "email Dr. Müller");
    }

    #[test]
    fn unclear_or_other_messages() {
        let now = at(10, 0);
        assert!(matches!(
            understand("remind me about it later", now),
            Some(Asked::NeedWhen { why: None, .. })
        ));
        assert!(matches!(
            understand("remind me in 30 days to renew", now),
            Some(Asked::NeedWhen { why: Some(_), .. })
        ));
        assert_eq!(understand("what is the weather", now), None);
        assert_eq!(understand("reminders are useful, right", now), None);
        assert_eq!(understand("remind meow", now), None);
        assert_eq!(understand("What are my reminders?", now), Some(Asked::List));
        assert_eq!(
            understand("cancel my reminders", now),
            Some(Asked::CancelAll)
        );
    }

    fn kind_of(text: &str, now: DateTime<Local>) -> Kind {
        match understand(text, now) {
            Some(Asked::Set { kind, .. }) => kind,
            other => panic!("{text:?} gave {other:?}"),
        }
    }

    #[test]
    fn the_two_requests_from_the_bug_report() {
        let now = at(10, 0);
        assert_eq!(
            set("Set an alarm for 2pm today to take a walk.", now),
            (at(14, 0), "take a walk".to_string())
        );
        assert_eq!(
            kind_of("Set an alarm for 2pm today to take a walk.", now),
            Kind::Alarm
        );
        assert_eq!(
            set("remind me 2pm take walk", now),
            (at(14, 0), "take walk".to_string())
        );
    }

    #[test]
    fn alarms_timers_and_spoken_times() {
        let now = at(10, 0);
        let walk = |text: &str| set(text, now);
        for text in [
            "remind me 2pm take walk",
            "Remind me 2 PM take walk",
            "remind me at 2 p.m. to take walk",
            "remind me 2 p.m. take walk",
            "remind me two pm take walk",
            "remind me at 2:00 to take walk",
            "remind me at 14:00 to take walk",
            "remind me 14:00 take walk",
            "remind me at 2 to take walk",
            "remind me today at 2pm to take walk",
            "remind me to take walk at 2pm today",
            "remind me to take walk 2pm",
            "set an alarm at 2pm to take walk",
            "set alarm 2pm take walk",
            "alarm at 2pm take walk",
            "can you set me an alarm for 2pm to take walk",
            "I want you to remind me at 2pm to take walk",
            "ping me at 2pm to take walk",
            "don't let me forget to take walk at 2pm",
        ] {
            assert_eq!(walk(text), (at(14, 0), "take walk".to_string()), "{text}");
        }
        assert_eq!(
            set("remind me two thirty pm to call mom", now).0,
            at(14, 30)
        );
        assert_eq!(
            set("remind me at half past two pm to call mom", now).0,
            at(14, 30)
        );
        assert_eq!(set("remind me 2.30pm call mom", now).0, at(14, 30));
        assert_eq!(
            set("remind me noon lunch", now),
            (at(12, 0), "lunch".to_string())
        );
        assert_eq!(
            set("remind me in half an hour to stretch", now).0,
            at(10, 30)
        );
        assert_eq!(
            set("remind me in twenty five minutes to stretch", now).0,
            at(10, 25)
        );
        assert_eq!(
            set("remind me 20 minutes from now to stretch", now).0,
            at(10, 20)
        );
        assert_eq!(
            set("remind me tomorrow 9am dentist", now),
            (at(9, 0) + Duration::days(1), "dentist".to_string())
        );
        assert_eq!(
            set("Set a timer for 10 minutes", now),
            (at(10, 10), NO_TEXT.to_string())
        );
        assert_eq!(kind_of("set a timer for 10 minutes", now), Kind::Timer);
        assert_eq!(set("timer 5 minutes", now).0, at(10, 5));
        assert_eq!(
            set("wake me up at 6:30 tomorrow", now).0,
            at(6, 30) + Duration::days(1)
        );
        assert_eq!(kind_of("wake me up at 6:30 tomorrow", now), Kind::Alarm);
        // 7am when it is ten already is tomorrow.
        assert_eq!(
            set("set an alarm for 7am", now).0,
            at(7, 0) + Duration::days(1)
        );
    }

    #[test]
    fn a_missing_time_is_asked_for_alone() {
        let now = at(10, 0);
        assert_eq!(
            understand("remind me to take a walk", now),
            Some(Asked::NeedWhen {
                text: "take a walk".into(),
                kind: Kind::Reminder,
                why: None
            })
        );
        assert_eq!(
            understand("Set an alarm", now),
            Some(Asked::NeedWhen {
                text: String::new(),
                kind: Kind::Alarm,
                why: None
            })
        );
        assert!(matches!(
            understand("set an alarm for 9am today to walk", now),
            Some(Asked::NeedWhen { why: Some(_), .. })
        ));
        // Not requests at all.
        for text in [
            "alarm clocks are loud",
            "the timer is broken",
            "let me know what you think",
            "set the table",
            "what time is it",
        ] {
            assert_eq!(understand(text, now), None, "{text}");
        }
    }

    #[test]
    fn short_answers_finish_the_request() {
        let now = at(10, 0);
        let walk = Missing::When {
            text: "take a walk".into(),
            kind: Kind::Reminder,
        };
        for (said, due) in [
            ("2pm", at(14, 0)),
            ("at 2", at(14, 0)),
            ("2", at(14, 0)),
            ("two p.m.", at(14, 0)),
            ("in 20 minutes", at(10, 20)),
            ("make it 3:15", at(15, 15)),
            ("tomorrow at 8am", at(8, 0) + Duration::days(1)),
        ] {
            assert_eq!(
                answer(&walk, said, now),
                Some(Answer::Set {
                    due,
                    text: "take a walk".into(),
                    kind: Kind::Reminder,
                    repeat: None
                }),
                "{said}"
            );
        }
        let alarm = Missing::When {
            text: String::new(),
            kind: Kind::Alarm,
        };
        assert_eq!(
            answer(&alarm, "2pm take a walk", now),
            Some(Answer::Set {
                due: at(14, 0),
                text: "take a walk".into(),
                kind: Kind::Alarm,
                repeat: None
            })
        );
        assert_eq!(answer(&walk, "never mind", now), Some(Answer::Dropped));
        assert!(matches!(
            answer(&walk, "at 9am today", now),
            Some(Answer::Again { .. })
        ));
        assert_eq!(answer(&walk, "what's the weather like", now), None);

        let named = Missing::What { id: 3 };
        assert_eq!(
            answer(&named, "To take a walk.", now),
            Some(Answer::Named {
                id: 3,
                text: "take a walk".into()
            })
        );
        assert_eq!(answer(&named, "what is the weather?", now), None);
        assert_eq!(answer(&named, "how are you", now), None);
    }

    #[test]
    fn the_model_can_hand_over_a_reminder() {
        let now = at(10, 0);
        assert_eq!(
            from_model("14:00", "take a walk", now),
            Ok((at(14, 0), "take a walk".to_string()))
        );
        // 24-hour times are what they say; a passed one is tomorrow.
        assert_eq!(
            from_model("08:00", "x", now).unwrap().0,
            at(8, 0) + Duration::days(1)
        );
        assert_eq!(
            from_model("tomorrow 09:00", "x", now).unwrap().0,
            at(9, 0) + Duration::days(1)
        );
        assert_eq!(from_model("in 20 minutes", "x", now).unwrap().0, at(10, 20));
        assert_eq!(
            from_model("2026-03-10 15:30", "x", now).unwrap().0,
            at(15, 30)
        );
        assert_eq!(from_model("2pm", "", now).unwrap().1, NO_TEXT);
        assert!(from_model("2026-03-09 15:30", "x", now).is_err());
        assert!(from_model("whenever", "x", now).is_err());
        assert!(from_model("2026-05-01 15:30", "x", now).is_err());
    }

    #[test]
    fn reminders_are_kept_in_a_file_and_handed_out_when_due() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reminders.json");
        let mut reminders = Reminders::load(&path);
        let later = reminders.add(2_000, "later").unwrap();
        let sooner = reminders.add(1_000, "sooner").unwrap();
        reminders.save(&path).unwrap();
        let mut again = Reminders::load(&path);
        assert_eq!(again.waiting, vec![sooner.clone(), later.clone()]);
        assert_eq!(again.due(1_500).collect::<Vec<_>>(), vec![&sooner]);
        assert_eq!(again.remove(sooner.id), Some(sooner));
        assert_eq!(again.due(1_500).count(), 0);
        assert!(Reminders::load(&dir.path().join("broken"))
            .waiting
            .is_empty());
    }

    #[test]
    fn long_text_is_cut_and_controls_are_gone() {
        let long = "x".repeat(400);
        let (_, text) = set(&format!("remind me in 2 minutes to {long}"), at(10, 0));
        assert_eq!(text.chars().count(), MAX_TEXT);
        let (_, text) = set("remind me in 2 minutes to a\u{7}b", at(10, 0));
        assert_eq!(text, "a b");
    }

    #[test]
    fn the_prompt_says_where_reminders_cannot_be_set() {
        let now = at(10, 0);
        let mut reminders = Reminders::default();
        let note = note_for(&reminders, now, false);
        assert!(note.contains("nothing stays open to ring them"), "{note}");
        assert!(!note.contains("[remind:"), "{note}");
        assert!(note.ends_with("No reminders are set right now."), "{note}");
        reminders.add(at(14, 0).timestamp(), "take a walk").unwrap();
        let note = note_for(&reminders, now, false);
        assert!(note.contains("take a walk (at 2:00 PM)"), "{note}");
        let note = note_for(&reminders, now, true);
        assert!(note.contains("[remind:"), "{note}");
    }
}

#[cfg(test)]
mod repeat_tests {
    use super::*;
    use chrono::Datelike;

    fn at(day: u32, h: u32, m: u32) -> DateTime<Local> {
        // 2026-03-10 is a Tuesday.
        let day = chrono::NaiveDate::from_ymd_opt(2026, 3, day).unwrap();
        Local
            .from_local_datetime(&day.and_hms_opt(h, m, 0).unwrap())
            .earliest()
            .unwrap()
    }

    fn set(text: &str, now: DateTime<Local>) -> (DateTime<Local>, String, Option<Repeat>) {
        match understand(text, now) {
            Some(Asked::Set {
                due, text, repeat, ..
            }) => (due, text, repeat),
            other => panic!("{text:?} gave {other:?}"),
        }
    }

    #[test]
    fn every_day_at_a_time() {
        let (due, text, repeat) = set("remind me every day at 9am to take my pills", at(10, 8, 0));
        assert_eq!(due, at(10, 9, 0));
        assert_eq!(text, "take my pills");
        assert_eq!(repeat, Some(Repeat::Day));
        let (due, _, repeat) = set("remind me to stretch daily at 3pm", at(10, 16, 0));
        assert_eq!(due, at(11, 15, 0));
        assert_eq!(repeat, Some(Repeat::Day));
    }

    #[test]
    fn every_weekday_skips_the_weekend() {
        // Saturday the 14th, 10 am: "every weekday at 8" starts Monday.
        let (due, _, repeat) = set("remind me every weekday at 8am to stand up", at(14, 10, 0));
        assert_eq!(repeat, Some(Repeat::Weekday));
        assert_eq!(due.weekday(), chrono::Weekday::Mon);
        assert_eq!(due, at(16, 8, 0));
    }

    #[test]
    fn every_monday() {
        let (due, text, repeat) = set(
            "remind me every monday at 10am to send the report",
            at(10, 9, 0),
        );
        assert_eq!(repeat, Some(Repeat::Week));
        assert_eq!(due, at(16, 10, 0));
        assert_eq!(text, "send the report");
        let (_, _, repeat) = set(
            "remind me on fridays at 4pm to water the plants",
            at(10, 9, 0),
        );
        assert_eq!(repeat, Some(Repeat::Week));
    }

    #[test]
    fn every_so_many_minutes() {
        let (due, text, repeat) = set("remind me every 30 minutes to drink water", at(10, 9, 0));
        assert_eq!(repeat, Some(Repeat::Minutes { minutes: 30 }));
        assert_eq!(due, at(10, 9, 30));
        assert_eq!(text, "drink water");
        let (_, _, repeat) = set("remind me every hour to stretch", at(10, 9, 0));
        assert_eq!(repeat, Some(Repeat::Minutes { minutes: 60 }));
        assert!(matches!(
            understand("remind me every 2 minutes to blink", at(10, 9, 0)),
            Some(Asked::NeedWhen { why: Some(_), .. })
        ));
    }

    #[test]
    fn every_day_without_a_time_asks() {
        assert!(matches!(
            understand("remind me every day to water the plants", at(10, 9, 0)),
            Some(Asked::NeedWhen { why: Some(_), .. })
        ));
    }

    #[test]
    fn a_repeating_reminder_moves_on_when_read() {
        let mut store = Reminders::default();
        let due = at(10, 9, 0).timestamp();
        let r = store
            .add_with(due, "pills", Kind::Reminder, Some(Repeat::Day))
            .unwrap();
        // Read at 9:05: next is tomorrow at 9.
        let next = store.done(r.id, at(10, 9, 5).timestamp());
        assert_eq!(next, Some(at(11, 9, 0).timestamp()));
        assert_eq!(store.waiting.len(), 1);
        // A one-off leaves.
        let once = store.add(due, "once").unwrap();
        assert_eq!(store.done(once.id, at(10, 9, 5).timestamp()), None);
        assert_eq!(store.waiting.len(), 1);
    }

    #[test]
    fn a_weekday_reminder_read_on_friday_comes_back_monday() {
        let friday = at(13, 8, 0);
        let next = Repeat::Weekday.next(friday.timestamp(), at(13, 8, 1).timestamp());
        assert_eq!(next, at(16, 8, 0).timestamp());
    }

    #[test]
    fn said_out_loud() {
        let mut store = Reminders::default();
        let r = store
            .add_with(
                at(16, 10, 0).timestamp(),
                "x",
                Kind::Reminder,
                Some(Repeat::Week),
            )
            .unwrap();
        assert_eq!(r.said(at(10, 9, 0)), "every Monday at 10:00 AM");
    }

    #[test]
    fn timers_are_listed_for_the_countdown() {
        let mut store = Reminders::default();
        store.add(at(10, 9, 30).timestamp(), "a").unwrap();
        store
            .add_with(at(10, 9, 10).timestamp(), "tea", Kind::Timer, None)
            .unwrap();
        let now = at(10, 9, 0).timestamp();
        let timers: Vec<_> = store.timers(now).map(|r| r.text.as_str()).collect();
        assert_eq!(timers, ["tea"]);
    }

    #[test]
    fn old_files_still_load() {
        let old = r#"{"waiting":[{"id":1,"due":5,"text":"x"}]}"#;
        let store: Reminders = serde_json::from_str(old).unwrap();
        assert_eq!(store.waiting[0].kind, Kind::Reminder);
        assert_eq!(store.waiting[0].repeat, None);
    }
}
