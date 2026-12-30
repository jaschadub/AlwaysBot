//! Watches in the desktop app (`alwaysbot_core::watches`): the clock that
//! looks at each one when it is due, and finding the person a new mail
//! watch is for.
//!
//! `watch` runs on its own thread for as long as the app. Each due watch
//! calls its read-only tool directly (`alwaysbot_brain::watch`, no model),
//! and what is new reaches the engine as `Command::Watched`, which carries
//! it as an envelope. Nothing a tool returns goes to a brain.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::Duration;

use alwaysbot_brain::watch::{self as calls, Bridge, Caller, MailTools};
use alwaysbot_core::activity::{self, AllowedBy, Entry, Kind};
use alwaysbot_core::canvas::item::Source;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::reach::Reach;
use alwaysbot_core::watches::{self, Alert, Person, Upcoming, Watch, WatchKind, Watches};
use chrono::TimeZone;
use serde_json::Value;

/// How often the clock looks for due watches.
const LOOK_EVERY: Duration = Duration::from_secs(30);
/// Before something is told to be down it is asked once more, after this.
const LOOK_AGAIN: Duration = Duration::from_secs(8);

/// What one round of looks turned up.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Looked {
    pub alerts: Vec<Alert>,
    /// Watches that just started failing, in words for the chat.
    pub failing: Vec<String>,
}

/// The saved watches' file.
pub fn file(paths: &Paths) -> PathBuf {
    paths.home.join(watches::FILE)
}

/// Reads the calendar's coming events, for calendar watches.
pub type ReadCalendar<'a> = &'a dyn Fn() -> Result<Vec<Upcoming>, String>;

/// Asks the source of a watched number.
pub type ReadNumbers<'a> = &'a dyn Fn(&Source) -> Result<Value, String>;

/// Looks at every due watch once, notes what it saw and returns what is
/// new: tools are called, the calendar is read, and calendar events whose
/// warning is due now are announced. The file is not held while the tools
/// are called, so the chat can add or remove a watch meanwhile; a watch
/// removed by then is left out.
pub fn look_once(
    paths: &Paths,
    caller: &dyn Caller,
    calendar: ReadCalendar,
    numbers: ReadNumbers,
    now: i64,
    at: &str,
) -> Looked {
    let path = file(paths);
    let saved = Watches::load(&path);
    let is_calendar = |w: &Watch| matches!(w.kind, WatchKind::Calendar { .. });
    let due: Vec<&Watch> = saved.watches.iter().filter(|w| w.due(now)).collect();
    let starting = saved
        .watches
        .iter()
        .any(|w| !w.clone().starting(now).is_empty());
    if due.is_empty() && !starting {
        return Looked::default();
    }
    // Each source once, however many limits are on it.
    let mut answers: Vec<(&Source, Result<Value, String>)> = Vec::new();
    for watch in &due {
        if let WatchKind::Number { source, .. } = &watch.kind {
            if !answers.iter().any(|(known, _)| *known == source.as_ref()) {
                answers.push((source, numbers(source)));
            }
        }
    }
    let results: Vec<(u64, Result<Vec<watches::Item>, String>)> = due
        .iter()
        .filter(|w| matches!(w.kind, WatchKind::Mail { .. } | WatchKind::Tool))
        .map(|watch| (watch.id, calls::look(caller, watch)))
        .collect();
    let lights: Vec<(u64, Result<Value, String>)> = due
        .iter()
        .filter_map(|watch| {
            let WatchKind::Checks { checks, .. } = &watch.kind else {
                return None;
            };
            let checks = checks.clone();
            Some((watch.id, numbers(&Source::Checks { checks })))
        })
        .collect();
    let read = due.iter().any(|w| is_calendar(w)).then(calendar);
    let looked = Watches::update(&path, |saved| {
        let mut looked = Looked::default();
        let failed = |watch: &mut Watch, why: &str, looked: &mut Looked| {
            if watch.failed(why, now) {
                looked.failing.push(format!(
                    "the watch for {} could not look: {why}",
                    watch.label
                ));
            }
        };
        for (id, result) in results {
            let Some(watch) = saved.watches.iter_mut().find(|w| w.id == id) else {
                continue;
            };
            match result {
                Ok(items) => {
                    let fresh = watch.take(&items, now);
                    looked.alerts.extend(watches::alerts(watch, &fresh, at));
                }
                Err(why) => failed(watch, &why, &mut looked),
            }
        }
        for (id, answer) in lights {
            let Some(watch) = saved.watches.iter_mut().find(|w| w.id == id) else {
                continue;
            };
            match answer {
                Ok(answer) => looked.alerts.extend(watch.lit(&answer, now, at)),
                Err(why) => failed(watch, &why, &mut looked),
            }
        }
        for watch in saved.watches.iter_mut().filter(|w| w.due(now)) {
            let WatchKind::Number { source, .. } = &watch.kind else {
                continue;
            };
            let answer = answers.iter().find(|(known, _)| *known == source.as_ref());
            let measured = match answer {
                Some((_, Ok(answer))) => watch.measure(answer, now, at),
                Some((_, Err(why))) => Err(why.clone()),
                None => continue,
            };
            match measured {
                Ok(alert) => looked.alerts.extend(alert),
                Err(why) => failed(watch, &why, &mut looked),
            }
        }
        for watch in saved.watches.iter_mut().filter(|w| is_calendar(w)) {
            match &read {
                Some(Ok(events)) if watch.due(now) => watch.plan(events.clone(), now),
                Some(Err(why)) if watch.due(now) => failed(watch, why, &mut looked),
                _ => {}
            }
            for event in watch.starting(now) {
                let start = chrono::Local
                    .timestamp_opt(event.start, 0)
                    .single()
                    .map(|t| alwaysbot_core::hours::time(&t))
                    .unwrap_or_default();
                looked
                    .alerts
                    .push(watches::calendar_alert(watch, &event, now, &start));
            }
        }
        looked
    });
    let looked = match looked {
        Ok(looked) => looked,
        Err(e) => {
            eprintln!("The watches could not be saved: {e}");
            return Looked::default();
        }
    };
    for alert in &looked.alerts {
        activity::record(
            paths,
            Entry::new(Kind::Watch, "found something new for a watch")
                .target(alert.label.clone())
                .allowed_by(AllowedBy::Setting("watch".to_string()))
                .reach(Reach::ThisComputer),
        );
    }
    looked
}

/// Looks at the watches when they are due, for as long as the app runs.
pub fn watch(tell: impl Fn(crate::engine::Command) + Send + 'static) {
    std::thread::spawn(move || loop {
        if let Ok(paths) = Paths::discover() {
            if file(&paths).exists() {
                let now = chrono::Local::now();
                let at = alwaysbot_core::hours::time(&now);
                let read = || read_calendar(&paths, chrono::Local::now());
                let looked = look_once(
                    &paths,
                    &Bridge::new(&paths.home),
                    &read,
                    &|source| {
                        let look = || alwaysbot_brain::items::fetch(&paths, source);
                        let mut found = look();
                        // One lost answer, or a network that is only just
                        // back, is not "down".
                        let down = |answer: &Value| {
                            let mut all = answer.as_array().into_iter().flatten();
                            all.any(|one| one["state"] == "down")
                        };
                        if matches!(source, Source::Checks { .. }) && found.as_ref().is_ok_and(down)
                        {
                            std::thread::sleep(LOOK_AGAIN);
                            found = look();
                        }
                        found.map_err(|t| t.why)
                    },
                    now.timestamp(),
                    &at,
                );
                if !looked.alerts.is_empty() || !looked.failing.is_empty() {
                    tell(crate::engine::Command::Watched(looked));
                }
            }
        }
        std::thread::sleep(LOOK_EVERY);
    });
}

/// The calendar's coming events, read the way the morning brief reads
/// them, on a small runtime of its own (this runs on the clock's thread).
fn read_calendar(
    paths: &Paths,
    now: chrono::DateTime<chrono::Local>,
) -> Result<Vec<Upcoming>, String> {
    let config = alwaysbot_core::Config::load(&paths.config()).map_err(|e| e.to_string())?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let sources = alwaysbot_brain::brief::Live::new(&paths.home);
    runtime.block_on(calls::calendar_ahead(&config, &sources, now))
}

/// Saves a calendar watch warning `lead` minutes before each event, if a
/// calendar is set up, and says so in a sentence.
pub fn save_calendar(
    paths: &Paths,
    config: &alwaysbot_core::Config,
    lead: u32,
    out_loud: bool,
) -> String {
    let sources = alwaysbot_brain::brief::Live::new(&paths.home);
    let config = config.with_live_changes(&paths.config());
    if let Err(why) = calls::calendar_ready(&config, &sources) {
        return why;
    }
    let mut watch = Watch::calendar(lead, chrono::Utc::now().timestamp());
    watch.out_loud = out_loud;
    save(paths, watch)
}

/// Who a new mail watch may be for, once looked up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// No mail search tool is turned on; how to turn one on.
    NoTool(String),
    People {
        /// As the user said it.
        who: String,
        people: Vec<Person>,
        /// The search tool the watch will call.
        tool: String,
        out_loud: bool,
    },
}

pub type Finding = Pin<Box<dyn Future<Output = Found>>>;

/// Looks `who` up in the address book and the mail, off the async threads.
pub fn find(paths: &Paths, who: &str, out_loud: bool) -> Finding {
    let home = paths.home.clone();
    let who = who.to_string();
    Box::pin(async move {
        let work = tokio::task::spawn_blocking(move || {
            find_with(&Bridge::new(&home), &contact_folders(), &who, out_loud)
        });
        work.await
            .unwrap_or_else(|_| Found::NoTool("looking them up stopped".to_string()))
    })
}

/// The vCard folders under the user's home folder.
fn contact_folders() -> Vec<PathBuf> {
    std::env::var_os("HOME")
        .map(|home| watches::vcard_folders(std::path::Path::new(&home)))
        .unwrap_or_default()
}

/// [`find`] with its parts given, for tests.
pub fn find_with(caller: &dyn Caller, folders: &[PathBuf], who: &str, out_loud: bool) -> Found {
    let tools = MailTools::find(caller);
    let Some(tool) = tools.search.clone() else {
        return Found::NoTool(MailTools::missing_hint(caller));
    };
    Found::People {
        who: who.to_string(),
        people: calls::find_people(caller, &tools, folders, who),
        tool,
        out_loud,
    }
}

/// A new watch waiting for the user's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asking {
    pub who: String,
    pub people: Vec<Person>,
    pub tool: String,
    pub out_loud: bool,
    /// Seconds since 1970 after which the question lapses.
    pub until: i64,
}

impl Asking {
    /// The question for what was found, and what waits for its answer.
    pub fn after(found: Found, now: i64) -> (String, Option<Asking>) {
        let (who, people, tool, out_loud) = match found {
            Found::NoTool(hint) => return (hint, None),
            Found::People {
                who,
                people,
                tool,
                out_loud,
            } => (who, people, tool, out_loud),
        };
        let question = match people.as_slice() {
            [] => format!(
                "I couldn't find {who} in your contacts or your mail. What's their address?"
            ),
            [one] => format!("Watch for mail from {}? Say yes to save it.", one.shown()),
            many => {
                let list: Vec<String> = many
                    .iter()
                    .enumerate()
                    .map(|(i, p)| format!("{}. {}", i + 1, p.shown()))
                    .collect();
                format!(
                    "{who} could be more than one person: {}. Which one? Say the number.",
                    list.join("; ")
                )
            }
        };
        let asking = Asking {
            who,
            people,
            tool,
            out_loud,
            until: now + watches::ASK_SECONDS,
        };
        (question, Some(asking))
    }

    /// What the answer `text` settles. `None` when it is no answer, so the
    /// message goes on as usual.
    pub fn answer(&self, text: &str) -> Option<Settled> {
        let choices = if self.people.len() > 1 {
            self.people.len()
        } else {
            0
        };
        Some(match watches::reply(text, choices) {
            watches::Reply::No => Settled::Dropped,
            watches::Reply::Address(address) => Settled::Save(Box::new(self.watch(None, &address))),
            watches::Reply::Pick(n) => {
                let person = &self.people[n];
                Settled::Save(Box::new(
                    self.watch(person.name.as_deref(), &person.address),
                ))
            }
            watches::Reply::Yes => match self.people.as_slice() {
                [one] => Settled::Save(Box::new(self.watch(one.name.as_deref(), &one.address))),
                [] => Settled::Again("What's their address?".to_string()),
                _ => Settled::Again("Which one? Say the number.".to_string()),
            },
            watches::Reply::Other => return None,
        })
    }

    fn watch(&self, name: Option<&str>, address: &str) -> Watch {
        let name = name
            .or(Some(self.who.as_str()))
            .filter(|n| !watches::is_address(n));
        let mut watch = Watch::mail(name, address, &self.tool, chrono::Utc::now().timestamp());
        watch.out_loud = self.out_loud;
        watch
    }
}

/// What an answer to the question settles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settled {
    Save(Box<Watch>),
    Dropped,
    /// Ask again, with these words.
    Again(String),
}

/// Saves `watch` and records it in the activity log.
pub fn add(paths: &Paths, watch: Watch) -> Result<Watch, String> {
    let watch = Watches::update(&file(paths), |saved| saved.add(watch))
        .map_err(|e| format!("I couldn't save the watch: {e}"))?
        .map_err(|why| capitalized(&why))?;
    activity::record(
        paths,
        Entry::new(Kind::Watch, "started a watch")
            .target(watch.label.clone())
            .allowed_by(AllowedBy::YouAsked)
            .reach(Reach::ThisComputer),
    );
    Ok(watch)
}

/// Stops the watch numbered `id` inside the file.
pub fn drop_one(paths: &Paths, id: u64) -> Result<(), String> {
    let label = Watches::update(&file(paths), |saved| {
        let at = saved.watches.iter().position(|w| w.id == id)?;
        Some(saved.watches.remove(at).label)
    });
    if let Some(label) = label.map_err(|e| format!("I couldn't change the watches: {e}"))? {
        activity::record(
            paths,
            Entry::new(Kind::Watch, "stopped a watch")
                .target(label)
                .allowed_by(AllowedBy::YouAsked)
                .reach(Reach::ThisComputer),
        );
    }
    Ok(())
}

/// Saves `watch`, or changes how often the one for the same thing looks.
pub fn keep(paths: &Paths, watch: Watch) -> Result<Watch, String> {
    let watch = Watches::update(&file(paths), |saved| saved.put(watch))
        .map_err(|e| format!("the watch could not be saved: {e}"))??;
    activity::record(
        paths,
        Entry::new(Kind::Watch, "set a watch")
            .target(watch.label.clone())
            .allowed_by(AllowedBy::YouAsked)
            .reach(Reach::ThisComputer),
    );
    Ok(watch)
}

/// Saves `watch` and says so in a sentence.
pub fn save(paths: &Paths, watch: Watch) -> String {
    match add(paths, watch) {
        Ok(watch) => {
            let loud = if watch.out_loud { " out loud" } else { "" };
            match (&watch.kind, watch.sender()) {
                (WatchKind::Calendar { lead_minutes }, _) => format!(
                    "Okay. I'll tell you{loud} {lead_minutes} minutes before each event on \
                     your calendar."
                ),
                (WatchKind::Number { source, .. }, _) => format!(
                    "Okay. I'll tell you{loud} when {} goes {}. I look at {} every {} minutes.",
                    said_of(&watch.label).0,
                    said_of(&watch.label).1,
                    source.who(),
                    watch.every_minutes
                ),
                (_, Some(sender)) => format!(
                    "Okay. I'll tell you{loud} when mail comes from {sender}. I look every {} \
                     minutes.",
                    watch.every_minutes
                ),
                (_, None) => format!(
                    "Okay. I'll tell you{loud} when {} has something new.",
                    watch.label
                ),
            }
        }
        Err(why) => format!("{why}."),
    }
}

/// Removes the watches `which` picks and says what happened.
pub fn stop(paths: &Paths, which: &watches::Which) -> String {
    let path = file(paths);
    let saved = Watches::load(&path);
    if saved.watches.is_empty() {
        return "I'm not watching anything.".to_string();
    }
    if matches!(which, watches::Which::Words(w) if w.trim().is_empty()) {
        return if saved.watches.len() == 1 {
            stop(paths, &watches::Which::Number(1))
        } else {
            format!("Which one? {}", saved.lines().join("; "))
        };
    }
    match Watches::update(&path, |saved| saved.remove(which)) {
        Ok(gone) if gone.is_empty() => format!(
            "I have no watch like that. These are the ones I have: {}",
            saved.lines().join("; ")
        ),
        Ok(gone) => {
            for watch in &gone {
                activity::record(
                    paths,
                    Entry::new(Kind::Watch, "stopped a watch")
                        .target(watch.label.clone())
                        .allowed_by(AllowedBy::YouAsked)
                        .reach(Reach::ThisComputer),
                );
            }
            let labels: Vec<&str> = gone.iter().map(|w| w.label.as_str()).collect();
            format!("Okay, I stopped watching for {}.", labels.join(" and "))
        }
        Err(e) => format!("I couldn't change the watches: {e}."),
    }
}

/// The watches as lines for the chat.
pub fn list(paths: &Paths) -> Vec<String> {
    Watches::load(&file(paths)).lines()
}

/// "Bitcoin" and "below $80,000" of the label of a number's watch.
fn said_of(label: &str) -> (&str, &str) {
    let at = [" below ", " above "].iter().find_map(|w| label.rfind(w));
    at.map_or((label, "past its limit"), |at| {
        (&label[..at], &label[at + 1..])
    })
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
    use alwaysbot_brain::watch::Turned;
    use std::cell::RefCell;

    /// A mail program whose search answers change between looks.
    struct Mail {
        threads: RefCell<Vec<(String, i64, String)>>,
        fail: RefCell<bool>,
    }

    impl Caller for Mail {
        fn tools(&self) -> Vec<Turned> {
            vec![Turned {
                name: "mcp_ms_search_mail".into(),
                tool: "search_mail".into(),
                risky: false,
                server: "ms".into(),
                needs: false,
            }]
        }

        fn call(&self, _tool: &str, _arguments: &str) -> Result<Value, String> {
            if *self.fail.borrow() {
                return Err("connection refused".into());
            }
            let list: Vec<Value> = self
                .threads
                .borrow()
                .iter()
                .map(|(id, at, s)| {
                    serde_json::json!({"id": id, "lastMessageReceivedTimestamp": at, "subject": s})
                })
                .collect();
            Ok(serde_json::json!({"content": [{"type": "text",
                "text": Value::Array(list).to_string()}]}))
        }
    }

    fn no_numbers(_: &Source) -> Result<Value, String> {
        panic!("no number is watched")
    }

    fn no_calendar() -> Result<Vec<Upcoming>, String> {
        Err("no calendar here".into())
    }

    #[test]
    fn a_number_is_told_once_when_it_passes_its_limit() {
        use alwaysbot_core::canvas::item::rule;
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        let aim = rule::wish("tell me when bitcoin drops below 80,000")
            .and_then(|wish| wish.coin())
            .unwrap();
        let said = save(&paths, Watch::number(aim.clone(), 0));
        assert_eq!(
            said,
            "Okay. I'll tell you when Bitcoin goes below $80,000. I look at Kraken every 5 minutes."
        );
        assert!(add(&paths, Watch::number(aim, 0)).is_err());
        let mail = Mail {
            threads: RefCell::default(),
            fail: RefCell::default(),
        };
        let look = |price: Option<f64>, now: i64| {
            let numbers = move |_: &Source| match price {
                Some(price) => Ok(serde_json::json!([{"name": "Bitcoin", "price": price}])),
                None => Err("no answer".to_string()),
            };
            look_once(&paths, &mail, &no_calendar, &numbers, now, "3:05 PM")
        };
        assert!(look(Some(81_000.0), 1_000).alerts.is_empty());
        // Not due yet.
        assert!(look(Some(79_000.0), 1_100).alerts.is_empty());
        let told = look(Some(79_000.0), 1_400).alerts;
        assert_eq!(told[0].sentence, "Bitcoin is at $79,000, below $80,000.");
        assert!(look(Some(78_000.0), 1_800).alerts.is_empty());
        // Back a little, then below again: the same news.
        assert!(look(Some(80_050.0), 2_200).alerts.is_empty());
        assert!(look(Some(79_000.0), 2_600).alerts.is_empty());
        // Clearly back and below again within the hour: told after it.
        assert!(look(Some(82_000.0), 3_000).alerts.is_empty());
        assert!(look(Some(79_000.0), 3_400).alerts.is_empty());
        assert_eq!(look(Some(79_000.0), 5_100).alerts.len(), 1);
        assert_eq!(look(None, 5_500).failing.len(), 1);
        assert!(look(None, 5_900).failing.is_empty());
        let id = Watches::load(&file(&paths)).watches[0].id;
        drop_one(&paths, id).unwrap();
        assert!(Watches::load(&file(&paths)).watches.is_empty());
    }

    #[test]
    fn calendar_events_are_announced_at_their_time() {
        let (_dir, paths) = paths();
        let mail = Mail {
            threads: RefCell::new(Vec::new()),
            fail: RefCell::new(false),
        };
        save(&paths, Watch::calendar(10, 0));
        let read = || Ok(vec![Upcoming::new("Standup", 10_000, None)]);
        // The first round reads the calendar; nothing is due yet.
        assert_eq!(
            look_once(&paths, &mail, &read, &no_numbers, 9_000, "x"),
            Looked::default()
        );
        // Between reads, the clock still brings it on time, once.
        let looked = look_once(&paths, &mail, &no_calendar, &no_numbers, 9_400, "x");
        assert_eq!(looked.alerts.len(), 1);
        assert_eq!(looked.alerts[0].spoken, "Standup starts in 10 minutes.");
        assert!(
            look_once(&paths, &mail, &no_calendar, &no_numbers, 9_430, "x")
                .alerts
                .is_empty()
        );
        // A failing read is said once.
        let looked = look_once(&paths, &mail, &no_calendar, &no_numbers, 9_700, "x");
        assert_eq!(looked.failing.len(), 1);
        assert!(looked.failing[0].contains("no calendar here"));
    }

    fn paths() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        (dir, paths)
    }

    #[test]
    fn new_mail_becomes_an_alert_and_failures_are_said_once() {
        let (dir, paths) = paths();
        let mail = Mail {
            threads: RefCell::new(vec![("t1".into(), 1, "Old".into())]),
            fail: RefCell::new(false),
        };
        let found = find_with(&mail, &[], "dana@example.com", false);
        let (question, asking) = Asking::after(found, 0);
        assert_eq!(
            question,
            "Watch for mail from dana@example.com? Say yes to save it."
        );
        let asking = asking.unwrap();
        let Some(Settled::Save(watch)) = asking.answer("yes") else {
            panic!("saved on yes");
        };
        let said = save(&paths, *watch);
        assert!(said.starts_with("Okay. I'll tell you when mail comes from dana@example.com"));

        // The first look learns what is there.
        assert_eq!(
            look_once(&paths, &mail, &no_calendar, &no_numbers, 100, "1:00 PM"),
            Looked::default()
        );
        // Not due again yet.
        mail.threads
            .borrow_mut()
            .push(("t2".into(), 2, "Hello".into()));
        assert_eq!(
            look_once(&paths, &mail, &no_calendar, &no_numbers, 200, "1:01 PM"),
            Looked::default()
        );
        let looked = look_once(&paths, &mail, &no_calendar, &no_numbers, 400, "1:05 PM");
        assert_eq!(looked.alerts.len(), 1);
        assert_eq!(looked.alerts[0].label, "Mail from dana@example.com");
        assert_eq!(looked.alerts[0].small, "1:05 PM");
        assert_eq!(looked.alerts[0].titles, ["Hello"]);

        *mail.fail.borrow_mut() = true;
        let looked = look_once(&paths, &mail, &no_calendar, &no_numbers, 800, "now");
        assert_eq!(looked.failing.len(), 1);
        assert!(looked.failing[0].contains("connection refused"));
        assert!(
            look_once(&paths, &mail, &no_calendar, &no_numbers, 1200, "now")
                .failing
                .is_empty(),
            "once"
        );

        let log = activity::read_in(dir.path());
        assert!(log
            .iter()
            .any(|r| r.entry.kind == Kind::Watch && r.entry.allowed_by == AllowedBy::YouAsked));
        assert!(log.iter().any(|r| r.entry.kind == Kind::Watch
            && r.entry.allowed_by == AllowedBy::Setting("watch".into())));
        assert!(
            !log.iter()
                .any(|r| format!("{:?}", r.entry).contains("Hello")),
            "no subjects in the log"
        );
    }

    #[test]
    fn without_a_search_tool_the_hint_is_given() {
        struct Nothing;
        impl Caller for Nothing {
            fn tools(&self) -> Vec<Turned> {
                Vec::new()
            }
            fn call(&self, _: &str, _: &str) -> Result<Value, String> {
                unreachable!()
            }
        }
        let (question, asking) = Asking::after(find_with(&Nothing, &[], "Dana", false), 0);
        assert!(asking.is_none());
        assert!(question.contains("alwaysbot mcp add"), "{question}");
    }

    #[test]
    fn several_people_are_offered_and_picked_by_number() {
        let person = |name: &str, address: &str| Person {
            name: Some(name.into()),
            address: address.into(),
            from: "your mail",
            count: 1,
        };
        let found = Found::People {
            who: "Dana".into(),
            people: vec![
                person("Dana Smith", "a@x.com"),
                person("Dana Lee", "b@x.com"),
            ],
            tool: "t".into(),
            out_loud: true,
        };
        let (question, asking) = Asking::after(found, 0);
        assert!(question.contains("1. Dana Smith <a@x.com>; 2. Dana Lee <b@x.com>"));
        let asking = asking.unwrap();
        assert_eq!(
            asking.answer("yes"),
            Some(Settled::Again("Which one? Say the number.".into()))
        );
        let Some(Settled::Save(watch)) = asking.answer("2") else {
            panic!()
        };
        assert_eq!(watch.label, "mail from Dana Lee");
        assert!(watch.out_loud);
        assert_eq!(asking.answer("no"), Some(Settled::Dropped));
        assert_eq!(
            asking.answer("what time is it in Tokyo right now please"),
            None
        );
    }

    #[test]
    fn nobody_found_takes_an_address() {
        let found = Found::People {
            who: "Dana".into(),
            people: Vec::new(),
            tool: "t".into(),
            out_loud: false,
        };
        let (question, asking) = Asking::after(found, 0);
        assert!(question.contains("What's their address?"));
        let Some(Settled::Save(watch)) = asking.unwrap().answer("dana@example.com") else {
            panic!()
        };
        assert_eq!(watch.label, "mail from Dana");
    }

    #[test]
    fn watches_are_listed_and_stopped() {
        let (_dir, paths) = paths();
        assert_eq!(
            stop(&paths, &watches::Which::All),
            "I'm not watching anything."
        );
        save(&paths, Watch::mail(Some("Dana"), "d@x.com", "t", 0));
        save(&paths, Watch::mail(Some("Sam"), "s@x.com", "t", 0));
        assert_eq!(list(&paths).len(), 2);
        assert!(stop(&paths, &watches::Which::Words(String::new())).starts_with("Which one?"));
        assert!(stop(&paths, &watches::Which::Words("bob".into())).starts_with("I have no watch"));
        assert_eq!(
            stop(&paths, &watches::Which::Words("dana".into())),
            "Okay, I stopped watching for mail from Dana."
        );
        assert_eq!(
            stop(&paths, &watches::Which::Words(String::new())),
            "Okay, I stopped watching for mail from Sam."
        );
    }
}
