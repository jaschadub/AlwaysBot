//! Simple reminders: "remind me in 20 minutes to stretch", "remind me at
//! 3pm to call Sam". Understood here, without a model, kept in a file so
//! they outlast a restart, and handed over as envelopes when they are due.

use std::path::Path;

use chrono::{DateTime, Duration, Local, NaiveTime, TimeZone, Timelike};
use serde::{Deserialize, Serialize};

/// Longest reminder text kept.
pub const MAX_TEXT: usize = 200;
/// How many reminders can wait at once.
pub const MAX_WAITING: usize = 50;
/// What a reminder set with only a time says.
pub const NO_TEXT: &str = "the reminder you asked for";
/// How far ahead a reminder may be set.
const MAX_AHEAD_DAYS: i64 = 7;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminder {
    pub id: u64,
    /// When it is due, in seconds since 1970.
    pub due: i64,
    /// What to remind of, such as "call Sam".
    pub text: String,
}

impl Reminder {
    /// The time it is due, as the user's clock shows it.
    pub fn due_local(&self) -> DateTime<Local> {
        Local
            .timestamp_opt(self.due, 0)
            .single()
            .unwrap_or_else(Local::now)
    }
}

/// The reminders that wait, kept in `reminders.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminders {
    #[serde(default)]
    pub waiting: Vec<Reminder>,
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
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let partial = path.with_extension("json.partial");
        std::fs::write(&partial, text)?;
        std::fs::rename(&partial, path)
    }

    /// Adds a reminder and returns it, or says why it was not added.
    pub fn add(&mut self, due: i64, text: &str) -> Result<Reminder, String> {
        if self.waiting.len() >= MAX_WAITING {
            return Err(format!("I already hold {MAX_WAITING} reminders"));
        }
        let id = self.waiting.iter().map(|r| r.id).max().unwrap_or(0) + 1;
        let reminder = Reminder {
            id,
            due,
            text: text.to_string(),
        };
        self.waiting.push(reminder.clone());
        self.waiting.sort_by_key(|r| r.due);
        Ok(reminder)
    }

    /// The reminders due at `now` that are not out yet, oldest first.
    pub fn due(&self, now: i64) -> impl Iterator<Item = &Reminder> {
        self.waiting.iter().filter(move |r| r.due <= now)
    }

    /// Takes a reminder away (it was read).
    pub fn remove(&mut self, id: u64) -> Option<Reminder> {
        let at = self.waiting.iter().position(|r| r.id == id)?;
        Some(self.waiting.remove(at))
    }
}

/// What the user asked about reminders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// Set one: when, and what.
    Set { due: DateTime<Local>, text: String },
    /// "remind me ..." that could not be understood; says how to put it.
    Unclear(String),
    /// "what are my reminders"
    List,
    /// "cancel my reminders", "forget my reminders"
    CancelAll,
}

/// Reads a message for a reminder. `None` when it is not about reminders.
pub fn understand(text: &str, now: DateTime<Local>) -> Option<Asked> {
    let lower = text.trim().to_lowercase();
    let lower = lower.trim_end_matches(['.', '!', '?']).trim();
    let words = without_opening(lower);
    let words = words
        .trim_end_matches(", please")
        .trim_end_matches(" please");
    if matches!(
        words,
        "what are my reminders"
            | "what reminders do i have"
            | "list my reminders"
            | "show my reminders"
            | "my reminders"
            | "reminders"
            | "any reminders"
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
    ) {
        return Some(Asked::CancelAll);
    }
    let rest = asked_for(words)?;
    let rest = rest.as_str();
    Some(match when_and_what(rest, now) {
        Some((due, _)) if due <= now => Asked::Unclear(format!(
            "{} has passed already; say another time",
            due.format("%-I:%M %p")
        )),
        Some((due, _)) if due - now > Duration::days(MAX_AHEAD_DAYS) => {
            Asked::Unclear(format!("I keep reminders for up to {MAX_AHEAD_DAYS} days"))
        }
        Some((due, what)) if what.is_empty() => Asked::Set {
            due,
            text: NO_TEXT.to_string(),
        },
        Some((due, what)) => Asked::Set {
            due,
            text: clean(&original_case(text, &what)),
        },
        None => Asked::Unclear(
            "say it like \"remind me in 20 minutes to stretch\" or \"remind me at 3pm to call Sam\""
                .to_string(),
        ),
    })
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
            "please",
            "can you",
            "could you",
            "would you",
            "will you",
            "you",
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

/// What follows "remind me", "set a reminder", "add a reminder" and the
/// like: "in 20 minutes to stretch". `None` when it is not such a request.
fn asked_for(words: &str) -> Option<String> {
    for opening in [
        "remind me",
        "set a reminder",
        "set me a reminder",
        "add a reminder",
        "make a reminder",
        "create a reminder",
        "set up a reminder",
        "new reminder",
        "reminder",
    ] {
        if let Some(rest) = words.strip_prefix(opening) {
            if rest.is_empty() || rest.starts_with([' ', ':', ',']) {
                let rest = rest.trim_start_matches([':', ',']).trim();
                // "for 3pm" is "at 3pm"; "for tomorrow" stays a day.
                let rest = match rest.strip_prefix("for ") {
                    Some(after)
                        if after.starts_with(|c: char| c.is_ascii_digit())
                            || after.starts_with("noon")
                            || after.starts_with("midnight") =>
                    {
                        return Some(format!("at {after}"));
                    }
                    Some(after) => after,
                    None => rest,
                };
                return Some(rest.to_string());
            }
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
    let text = text.trim_end_matches(['.', '!', '?']).to_string();
    if text.chars().count() > MAX_TEXT {
        let cut: String = text.chars().take(MAX_TEXT - 1).collect();
        format!("{cut}…")
    } else {
        text
    }
}

/// Splits "in 20 minutes to stretch" or "to stretch at 3pm" into a time
/// and what to remind of.
fn when_and_what(rest: &str, now: DateTime<Local>) -> Option<(DateTime<Local>, String)> {
    // When first: "in 20 minutes to x", "at 3pm to x", "tomorrow at 9 to x".
    for joiner in [" to ", " that ", " about ", ", ", " "] {
        let mut from = 0;
        while let Some(found) = rest[from..].find(joiner) {
            let at = from + found;
            let (when, what) = (&rest[..at], &rest[at + joiner.len()..]);
            if let Some(due) = when_from(when.trim(), now) {
                let what = what.trim();
                if !what.is_empty() {
                    return Some((due, what.to_string()));
                }
            }
            from = at + joiner.len();
        }
    }
    // What first: "to stretch in 20 minutes", "to call Sam at 3pm".
    // Only a time: "set a reminder for 12:18".
    if let Some(due) = when_from(rest, now) {
        return Some((due, String::new()));
    }
    let what_first = rest
        .strip_prefix("to ")
        .or_else(|| rest.strip_prefix("that "))
        .or_else(|| rest.strip_prefix("about "))
        .unwrap_or(rest);
    for (at, _) in what_first.match_indices(' ') {
        let (what, when) = (what_first[..at].trim(), what_first[at..].trim());
        if let Some(due) = when_from(when, now) {
            if !what.is_empty() {
                return Some((due, what.to_string()));
            }
        }
    }
    None
}

/// "in 20 minutes", "in an hour", "in half an hour", "in 1 hour 30
/// minutes", "at 3pm", "at 15:30", "tomorrow at 9", "tomorrow", "on
/// Friday", "Friday at 4pm", "at 4pm on Friday".
fn when_from(when: &str, now: DateTime<Local>) -> Option<DateTime<Local>> {
    if let Some(span) = when.strip_prefix("in ") {
        return span_from(span).map(|span| now + span);
    }
    let today = now.date_naive();
    let morning = NaiveTime::from_hms_opt(9, 0, 0)?;
    let (day, time, said) = if let Some(at) = when.strip_prefix("at ") {
        // "at 3pm", or "at 3pm tomorrow" / "at 3pm on friday".
        let whole = clock_time(at.trim()).map(|time| (None, time, at));
        let split = at.match_indices(' ').find_map(|(i, _)| {
            let time = clock_time(at[..i].trim())?;
            let day = day_from(at[i..].trim(), today)?;
            Some((Some(day), time, &at[..i]))
        });
        whole.or(split)?
    } else {
        match when.split_once(" at ") {
            Some((day, at)) => (Some(day_from(day, today)?), clock_time(at.trim())?, at),
            None => (Some(day_from(when, today)?), morning, "9am"),
        }
    };
    let mut due = Local
        .from_local_datetime(&day.unwrap_or(today).and_time(time))
        .earliest()?;
    // "at 3pm" when it is 4pm means tomorrow; "at 9" in the evening means
    // 9 tonight when that is still ahead.
    if day.is_none() && due <= now {
        let later = due + Duration::hours(12);
        let is_bare = !said.contains("am") && !said.contains("pm") && time.hour() < 12;
        due = if is_bare && later > now {
            later
        } else {
            due + Duration::days(1)
        };
    }
    Some(due)
}

/// "today", "tomorrow", "friday", "on friday": the next such day, a week
/// ahead when it is today.
fn day_from(day: &str, today: chrono::NaiveDate) -> Option<chrono::NaiveDate> {
    let day = day.trim();
    let day = day.strip_prefix("on ").unwrap_or(day).trim();
    let day = day.strip_prefix("next ").unwrap_or(day);
    match day {
        "today" | "tonight" => return Some(today),
        "tomorrow" => return today.succ_opt(),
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

fn span_from(span: &str) -> Option<Duration> {
    let span = span.trim();
    match span {
        "a minute" | "one minute" => return Some(Duration::minutes(1)),
        "half an hour" | "half hour" | "30 min" => return Some(Duration::minutes(30)),
        "an hour" | "one hour" | "a hour" => return Some(Duration::hours(1)),
        "an hour and a half" | "one and a half hours" => return Some(Duration::minutes(90)),
        "a quarter of an hour" | "a quarter hour" => return Some(Duration::minutes(15)),
        _ => {}
    }
    // "1 hour 30 minutes", "2 hours and 10 minutes", "20 minutes", "90 min"
    let mut total = Duration::zero();
    let mut words = span.split_whitespace().filter(|w| *w != "and").peekable();
    let mut any = false;
    while let Some(word) = words.next() {
        let (number, unit) = match word.find(|c: char| !c.is_ascii_digit()) {
            // "20m", "2h"
            Some(at) if at > 0 => (&word[..at], word[at..].to_string()),
            _ => (word, words.next()?.to_string()),
        };
        let number: i64 = match number {
            "a" | "an" | "one" => 1,
            "two" => 2,
            "three" => 3,
            "five" => 5,
            "ten" => 10,
            "fifteen" => 15,
            "twenty" => 20,
            "thirty" => 30,
            "forty" => 40,
            "forty-five" => 45,
            "fifty" => 50,
            n => n.parse().ok()?,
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

/// "3pm", "3 pm", "3:30pm", "15:30", "9", "noon", "midnight".
fn clock_time(time: &str) -> Option<NaiveTime> {
    match time {
        "noon" | "midday" => return NaiveTime::from_hms_opt(12, 0, 0),
        "midnight" => return NaiveTime::from_hms_opt(0, 0, 0),
        _ => {}
    }
    let compact: String = time.chars().filter(|c| !c.is_whitespace()).collect();
    let compact = compact.replace('.', "");
    let (digits, half) = if let Some(d) = compact.strip_suffix("am") {
        (d, Some(false))
    } else if let Some(d) = compact.strip_suffix("pm") {
        (d, Some(true))
    } else if let Some(d) = compact.strip_suffix("o'clock") {
        (d, None)
    } else {
        (compact.as_str(), None)
    };
    let (hour, minute) = match digits.split_once(':') {
        Some((h, m)) => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
        None => (digits.parse::<u32>().ok()?, 0),
    };
    if minute > 59 {
        return None;
    }
    let hour = match half {
        Some(pm) if (1..=12).contains(&hour) => hour % 12 + if pm { 12 } else { 0 },
        Some(_) => return None,
        None if hour <= 23 => hour,
        None => return None,
    };
    NaiveTime::from_hms_opt(hour, minute, 0)
}

/// What the model is told about reminders with every message, so that it
/// never claims to have set one and can say what is set.
pub fn prompt_note(reminders: &Reminders, now: DateTime<Local>) -> String {
    let rule = "You cannot set, keep or deliver reminders yourself. AlwaysBot sets them \
                when a message asks like \"remind me at 3pm to call Sam\" or \"set a \
                reminder for 12:18\", before it reaches you. Never say you set or will \
                give a reminder. If someone asks for one in a way that reached you, tell \
                them to say \"remind me at <time> to <what>\".";
    let set: Vec<String> = reminders
        .waiting
        .iter()
        .take(10)
        .map(|r| format!("{} ({})", r.text, when_said(r.due_local(), now)))
        .collect();
    if set.is_empty() {
        format!("{rule} No reminders are set right now.")
    } else {
        format!("{rule} Reminders set right now: {}.", set.join("; "))
    }
}

/// How a due time reads: "at 3:00 PM", or "tomorrow at 9:00 AM".
pub fn when_said(due: DateTime<Local>, now: DateTime<Local>) -> String {
    let day = if due.date_naive() == now.date_naive() {
        String::new()
    } else if Some(due.date_naive()) == now.date_naive().succ_opt() {
        "tomorrow ".to_string()
    } else {
        format!("{} ", due.format("%A"))
    };
    format!("{day}at {}", due.format("%-I:%M %p"))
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
            Some(Asked::Set { due, text }) => (due, text),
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
            Some(Asked::Unclear(_))
        ));
        assert!(matches!(
            understand("remind me in 30 days to renew", now),
            Some(Asked::Unclear(_))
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
}
