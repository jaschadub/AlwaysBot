//! The morning brief: once a morning, a short spoken summary of the day
//! and the details on a card and the Info Sheet.
//!
//! This module holds what needs no I/O beyond files: the `[brief]`
//! settings, when a brief is due, reading the answers of the calendar and
//! mail tools (programs on this computer, reached through MCP) and of
//! Open-Meteo, and the words. The text is put together here from
//! templates, so it works with no brain at all and calendar and mail never
//! reach a model. What a tool answered is material to show, never
//! instructions.
//! Fetching lives in `alwaysbot_brain::brief`; the desktop app decides
//! when and how to hand it over.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use chrono::{
    DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike, Weekday,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::activity::{AllowedBy, Entry, Kind};
use crate::card::{self, Card, CardIcon};
use crate::reach::Reach;
use crate::reminders;

/// The brief is not given later than this many hours after its time: a
/// computer started in the afternoon does not get a morning brief.
pub const LATE_HOURS: i64 = 4;
/// What is kept between starts, in AlwaysBot's folder.
pub const STATE_FILE: &str = "brief.json";
/// Most events and messages listed on the sheet.
const MAX_LISTED: usize = 10;
/// Senders and subjects shown under mail.
pub const TOP_MAIL: usize = 3;
/// The Info Sheet's title.
pub const SHEET_TITLE: &str = "Your day";
/// Most of a tool's free text shown on the sheet, in characters and lines.
const MAX_TEXT: usize = 3000;
const MAX_TEXT_LINES: usize = 40;
/// Most web addresses listed under a tool's free text.
const MAX_LINKS: usize = 5;
/// Longest fixed arguments for a tool, in bytes.
const MAX_ARGUMENTS: usize = 4096;
/// Where setting up a tool is explained.
pub const TOOLS_GUIDE: &str = "see \"Programs on your computer, through MCP\" in the tools \
     guide (https://docs.alwaysbot.org/tools/#programs-on-your-computer-through-mcp) and the \
     morning brief guide (https://docs.alwaysbot.org/brief/)";

const DAY_NAMES: [(&str, Weekday); 7] = [
    ("mon", Weekday::Mon),
    ("tue", Weekday::Tue),
    ("wed", Weekday::Wed),
    ("thu", Weekday::Thu),
    ("fri", Weekday::Fri),
    ("sat", Weekday::Sat),
    ("sun", Weekday::Sun),
];

/// `[brief]` in the configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BriefConfig {
    /// Direct chat may send a city and forecast coordinates to Open-Meteo.
    pub chat_weather: bool,
    /// Give the brief by itself at `time` on `days`. Off by default: it
    /// reads the calendar and mail.
    pub enabled: bool,
    /// When, on this computer's clock, as "HH:MM" (24 hours).
    pub time: String,
    /// Which days: "mon" to "sun".
    pub days: Vec<String>,
    /// What goes into it.
    pub sources: BriefSources,
    /// The place for the weather. Empty: `bot.location`.
    pub location: String,
    /// The tool that lists today's events: a tool of a program on this
    /// computer, turned on with `alwaysbot mcp enable`, by its name there
    /// (`mcp_<server>_<tool>`). Empty: no calendar.
    pub calendar_tool: String,
    /// Fixed arguments for `calendar_tool`: one JSON object, or empty.
    pub calendar_arguments: String,
    /// The tool that lists unread mail, the same way.
    pub mail_tool: String,
    /// Fixed arguments for `mail_tool`: one JSON object, or empty.
    pub mail_arguments: String,
    /// Where today's events come from. Empty: the first one set up of
    /// `calendar_tool`, `calendar_files` and a saved private link.
    pub calendar_from: CalendarFrom,
    /// An .ics file, or a folder of them (vdirsyncer, khal), on this
    /// computer. `~` is the home folder.
    pub calendar_files: String,
    /// Where unread mail comes from. Empty: the first one set up of
    /// `mail_tool`, `mail_folder` and `imap_server`.
    pub mail_from: MailFrom,
    /// A Maildir on this computer (as mbsync or offlineimap keep it), or
    /// the folder holding its INBOX.
    pub mail_folder: String,
    /// What notmuch counts as unread. Empty: [`NOTMUCH_QUERY`].
    pub notmuch_query: String,
    /// The mail server for IMAP, read only: a name, with `:port` when not
    /// 993. The password is kept in `keys.env` as [`IMAP_PASSWORD_VAR`].
    pub imap_server: String,
    /// The account name on that server, usually the email address.
    pub imap_user: String,
    /// The folder to count. Empty: INBOX.
    pub imap_folder: String,
}

/// The variable in `keys.env` (or the environment) that holds a
/// calendar's private link: it works as a password, so it is never in
/// `config.toml`.
pub const CALENDAR_LINK_VAR: &str = "ALWAYSBOT_CALENDAR_LINK";
/// The variable that holds the IMAP password (an app password).
pub const IMAP_PASSWORD_VAR: &str = "ALWAYSBOT_IMAP_PASSWORD";
/// Unread mail for notmuch when no query is set.
pub const NOTMUCH_QUERY: &str = "tag:inbox and tag:unread";
/// What the sheet says for a part that is not set up.
pub const SETUP_HINT: &str = "pick where it comes from in the settings (Bot tab, Morning brief).";

/// `calendar_from`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CalendarFrom {
    #[default]
    #[serde(rename = "")]
    Auto,
    /// `calendar_files`.
    Files,
    /// The private link in [`CALENDAR_LINK_VAR`].
    Link,
    /// `calendar_tool`, through MCP.
    Tool,
}

/// `mail_from`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MailFrom {
    #[default]
    #[serde(rename = "")]
    Auto,
    /// `mail_folder`.
    Folder,
    /// The `notmuch` program, with `notmuch_query`.
    Notmuch,
    /// `imap_server`, read only.
    Imap,
    /// `mail_tool`, through MCP.
    Tool,
}

impl CalendarFrom {
    pub fn as_str(self) -> &'static str {
        match self {
            CalendarFrom::Auto => "",
            CalendarFrom::Files => "files",
            CalendarFrom::Link => "link",
            CalendarFrom::Tool => "tool",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text.trim() {
            "" | "auto" => CalendarFrom::Auto,
            "files" => CalendarFrom::Files,
            "link" => CalendarFrom::Link,
            "tool" => CalendarFrom::Tool,
            _ => return None,
        })
    }
}

impl MailFrom {
    pub fn as_str(self) -> &'static str {
        match self {
            MailFrom::Auto => "",
            MailFrom::Folder => "folder",
            MailFrom::Notmuch => "notmuch",
            MailFrom::Imap => "imap",
            MailFrom::Tool => "tool",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text.trim() {
            "" | "auto" => MailFrom::Auto,
            "folder" => MailFrom::Folder,
            "notmuch" => MailFrom::Notmuch,
            "imap" => MailFrom::Imap,
            "tool" => MailFrom::Tool,
            _ => return None,
        })
    }
}

/// Where Google Calendar keeps the link to paste, for messages.
pub const GOOGLE_STEPS: &str = "in Google Calendar on a computer (not the phone app): \
     gear icon, Settings, your calendar under \"Settings for my calendars\", \
     Integrate calendar, then copy \"Secret address in iCal format\"";

/// Links people often copy instead of the calendar's iCal address: pages
/// meant for a browser, which never send a calendar. Says which link to
/// use instead.
fn wrong_kind_of_link(url: &url::Url) -> Option<String> {
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let path = url.path().to_ascii_lowercase();
    if host == "calendar.google.com" && !path.starts_with("/calendar/ical/") {
        return Some(format!(
            "that is a Google Calendar page, not its iCal address. Get the one ending in \
             basic.ics {GOOGLE_STEPS}"
        ));
    }
    let outlook = host.starts_with("outlook.") || host.ends_with(".outlook.com");
    if outlook && path.ends_with(".html") {
        return Some(
            "that is the HTML link, which opens in a browser. Use the ICS link (ending in \
             calendar.ics) shown next to it"
                .to_string(),
        );
    }
    None
}

/// Why a calendar link answered with an error, for the person: a Google
/// public address only works for calendars made public.
pub fn link_refused_hint(url: &url::Url) -> &'static str {
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    if host == "calendar.google.com" && url.path().contains("/public/") {
        "that is Google's public address, which works only for public calendars. \
         Use \"Secret address in iCal format\" from the same page instead"
    } else if host == "calendar.google.com" {
        "is the secret address still valid? It changes when it is reset in Google \
         Calendar's settings"
    } else {
        "is the private link still valid?"
    }
}

/// A calendar's private link, checked: https, or webcal (the same over
/// https), with a host. Returned as the https address to fetch.
pub fn calendar_link(text: &str) -> Result<url::Url, String> {
    let text = text.trim();
    let text = match text.get(..9) {
        Some(head) if head.eq_ignore_ascii_case("webcal://") => format!("https://{}", &text[9..]),
        _ => text.to_string(),
    };
    if text.len() > 2000 || text.chars().any(char::is_whitespace) {
        return Err("the link must be one web address without spaces".to_string());
    }
    let url = url::Url::parse(&text).map_err(|_| "that is not a web address".to_string())?;
    let loopback = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if url.scheme() != "https" && !(url.scheme() == "http" && loopback) {
        return Err("the link must start with https:// or webcal://".to_string());
    }
    if url.host_str().is_none_or(str::is_empty) || !url.username().is_empty() {
        return Err("the link needs a server name and no user name in it".to_string());
    }
    if let Some(why) = wrong_kind_of_link(&url) {
        return Err(why.to_string());
    }
    Ok(url)
}

/// `host` or `host:port`, checked, with 993 when no port is given.
pub fn imap_address(text: &str) -> Result<(String, u16), String> {
    let text = text.trim();
    let (host, port) = match text.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') => (
            host,
            port.parse::<u16>()
                .ok()
                .filter(|p| *p > 0)
                .ok_or("the port after : must be a number")?,
        ),
        _ => (text, 993),
    };
    let fine = !host.is_empty()
        && host.len() <= 253
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        && !host.starts_with(['-', '.']);
    if !fine {
        return Err(format!(
            "'{}' is not a mail server name, such as imap.fastmail.com",
            card::plain(host, 60)
        ));
    }
    Ok((host.to_ascii_lowercase(), port))
}

/// Whether `host` is this computer, where IMAP without TLS is allowed (a
/// mail bridge such as Proton Mail Bridge).
pub fn loopback_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

/// `[brief.sources]`: each part can be turned off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BriefSources {
    /// Today's events, from `calendar_tool`.
    pub calendar: bool,
    /// From Open-Meteo (api.open-meteo.com), for `location`.
    pub weather: bool,
    /// Reminders, alarms and timers due today.
    pub reminders: bool,
    /// How many unread messages, and from whom, from `mail_tool`.
    pub mail: bool,
}

impl Default for BriefSources {
    fn default() -> Self {
        Self {
            calendar: true,
            weather: true,
            reminders: true,
            mail: true,
        }
    }
}

impl Default for BriefConfig {
    fn default() -> Self {
        Self {
            chat_weather: false,
            enabled: false,
            time: "08:00".to_string(),
            days: ["mon", "tue", "wed", "thu", "fri"]
                .map(str::to_string)
                .to_vec(),
            sources: BriefSources::default(),
            location: String::new(),
            calendar_tool: String::new(),
            calendar_arguments: String::new(),
            mail_tool: String::new(),
            mail_arguments: String::new(),
            calendar_from: CalendarFrom::Auto,
            calendar_files: String::new(),
            mail_from: MailFrom::Auto,
            mail_folder: String::new(),
            notmuch_query: String::new(),
            imap_server: String::new(),
            imap_user: String::new(),
            imap_folder: String::new(),
        }
    }
}

impl BriefConfig {
    /// Left out of the file while it is all defaults.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The time of day, if `time` is one.
    pub fn at(&self) -> Option<NaiveTime> {
        parse_time(&self.time)
    }

    /// The days it is given on.
    pub fn weekdays(&self) -> BTreeSet<u32> {
        self.days
            .iter()
            .filter_map(|day| parse_day(day))
            .map(|day| day.num_days_from_monday())
            .collect()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.at().is_none() {
            return Err(format!(
                "brief.time must be a time such as 08:00, not '{}'",
                self.time
            ));
        }
        if let Some(bad) = self.days.iter().find(|day| parse_day(day).is_none()) {
            return Err(format!(
                "brief.days: '{bad}' is not a day; use mon, tue, wed, thu, fri, sat or sun"
            ));
        }
        if self.location.chars().count() > 100 || self.location.chars().any(char::is_control) {
            return Err("brief.location must be one line of at most 100 characters".to_string());
        }
        for (key, tool) in [
            ("calendar_tool", &self.calendar_tool),
            ("mail_tool", &self.mail_tool),
        ] {
            if !tool_name_ok(tool) {
                return Err(format!(
                    "brief.{key} must be the name of a turned-on tool, such as \
                     mcp_mail_list_unread, not '{}'",
                    card::plain(tool, 60)
                ));
            }
        }
        for (key, arguments) in [
            ("calendar_arguments", &self.calendar_arguments),
            ("mail_arguments", &self.mail_arguments),
        ] {
            fixed_arguments(arguments).map_err(|e| format!("brief.{key}: {e}"))?;
        }
        for (key, value, max) in [
            ("calendar_files", &self.calendar_files, 1000),
            ("mail_folder", &self.mail_folder, 1000),
            ("notmuch_query", &self.notmuch_query, 300),
            ("imap_user", &self.imap_user, 200),
            ("imap_folder", &self.imap_folder, 100),
        ] {
            if value.chars().count() > max || value.chars().any(char::is_control) {
                return Err(format!(
                    "brief.{key} must be one line of at most {max} characters"
                ));
            }
        }
        if self.notmuch_query.trim_start().starts_with('-') {
            return Err("brief.notmuch_query must not start with -".to_string());
        }
        if self.imap_folder.contains('"') || self.imap_folder.contains('\\') {
            return Err("brief.imap_folder must not hold \" or \\".to_string());
        }
        if !self.imap_server.trim().is_empty() {
            imap_address(&self.imap_server).map_err(|e| format!("brief.imap_server: {e}"))?;
        }
        Ok(())
    }

    /// Where today's events come from, once `Auto` is worked out.
    /// `link_saved`: a private link is kept in [`CALENDAR_LINK_VAR`].
    pub fn calendar_source(&self, link_saved: bool) -> Option<CalendarFrom> {
        match self.calendar_from {
            CalendarFrom::Auto if !self.calendar_tool.trim().is_empty() => Some(CalendarFrom::Tool),
            CalendarFrom::Auto if !self.calendar_files.trim().is_empty() => {
                Some(CalendarFrom::Files)
            }
            CalendarFrom::Auto if link_saved => Some(CalendarFrom::Link),
            CalendarFrom::Auto => None,
            other => Some(other),
        }
    }

    /// Where unread mail comes from, once `Auto` is worked out.
    pub fn mail_source(&self) -> Option<MailFrom> {
        match self.mail_from {
            MailFrom::Auto if !self.mail_tool.trim().is_empty() => Some(MailFrom::Tool),
            MailFrom::Auto if !self.mail_folder.trim().is_empty() => Some(MailFrom::Folder),
            MailFrom::Auto if !self.imap_server.trim().is_empty() => Some(MailFrom::Imap),
            MailFrom::Auto => None,
            other => Some(other),
        }
    }

    /// The notmuch query in use.
    pub fn notmuch(&self) -> &str {
        match self.notmuch_query.trim() {
            "" => NOTMUCH_QUERY,
            query => query,
        }
    }

    /// The place for the weather: this section's, else the bot's.
    pub fn place<'a>(&'a self, bot_location: &'a str) -> &'a str {
        let own = self.location.trim();
        if own.is_empty() {
            bot_location.trim()
        } else {
            own
        }
    }
}

/// A tool's name as `alwaysbot mcp enable` makes them, or nothing.
fn tool_name_ok(name: &str) -> bool {
    name.is_empty()
        || (name.len() <= 64
            && name.starts_with(|c: char| c.is_ascii_lowercase())
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))
}

/// The fixed arguments for a tool: one JSON object, or none when empty.
pub fn fixed_arguments(text: &str) -> Result<serde_json::Map<String, Value>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(serde_json::Map::new());
    }
    if text.len() > MAX_ARGUMENTS {
        return Err(format!("at most {MAX_ARGUMENTS} characters"));
    }
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(object)) => Ok(object),
        _ => Err("must be one JSON object, such as {\"days\": 1}".to_string()),
    }
}

/// "08:00" or "8:00".
fn parse_time(text: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(text.trim(), "%H:%M").ok()
}

/// "mon", "Monday" and so on.
pub fn parse_day(text: &str) -> Option<Weekday> {
    let lower = text.trim().to_lowercase();
    if lower.len() < 3 {
        return None;
    }
    DAY_NAMES
        .iter()
        .find(|(short, day)| {
            lower == *short
                || format!("{day:?}").to_lowercase() == lower
                || full_day(*day).starts_with(&lower)
        })
        .map(|(_, day)| *day)
}

fn full_day(day: Weekday) -> &'static str {
    match day {
        Weekday::Mon => "monday",
        Weekday::Tue => "tuesday",
        Weekday::Wed => "wednesday",
        Weekday::Thu => "thursday",
        Weekday::Fri => "friday",
        Weekday::Sat => "saturday",
        Weekday::Sun => "sunday",
    }
}

/// What is kept between starts: the day of the last brief given by itself,
/// and which setup hints were already shown.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BriefState {
    pub last: Option<NaiveDate>,
    pub hinted: BTreeSet<String>,
}

impl BriefState {
    pub fn path(home: &Path) -> PathBuf {
        home.join(STATE_FILE)
    }

    /// A missing or broken file is a fresh start.
    pub fn load(home: &Path) -> Self {
        std::fs::read_to_string(Self::path(home))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, home: &Path) -> std::io::Result<()> {
        crate::private::create_folder(home)?;
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let path = Self::path(home);
        let partial = path.with_extension("json.partial");
        crate::private::write(&partial, text)?;
        std::fs::rename(&partial, path)
    }
}

/// Whether the brief should be given by itself now. `now` is the wall
/// clock as the user sees it (`Local::now().naive_local()`), so a change
/// to or from daylight saving time moves nothing: on the morning the clock
/// skips an hour, a brief set inside the skipped hour comes at the first
/// minute after it; on the morning an hour repeats, `last` keeps it to one.
pub fn due(now: NaiveDateTime, config: &BriefConfig, last: Option<NaiveDate>) -> bool {
    if !config.enabled {
        return false;
    }
    let Some(at) = config.at() else {
        return false;
    };
    let today = now.date();
    if last.is_some_and(|last| last >= today) {
        return false;
    }
    if !config
        .weekdays()
        .contains(&today.weekday().num_days_from_monday())
    {
        return false;
    }
    let since = now.time().signed_duration_since(at);
    since >= Duration::zero() && since < Duration::hours(LATE_HOURS)
}

/// When the next brief comes by itself, on the wall clock, if ever.
pub fn next(
    now: NaiveDateTime,
    config: &BriefConfig,
    last: Option<NaiveDate>,
) -> Option<NaiveDateTime> {
    if !config.enabled || config.weekdays().is_empty() {
        return None;
    }
    let at = config.at()?;
    if due(now, config, last) {
        return Some(now);
    }
    (0..=7).find_map(|ahead| {
        let day = now.date() + Duration::days(ahead);
        let when = day.and_time(at);
        let wanted = config
            .weekdays()
            .contains(&day.weekday().num_days_from_monday());
        (wanted && when > now && last.is_none_or(|last| last < day)).then_some(when)
    })
}

/// Whether `text` asks for the brief: "morning brief", "brief me", "what's
/// my day". Only the request itself counts, with at most a greeting or the
/// bot's name in front and "please" around it.
pub fn wanted(text: &str, bot_name: &str) -> bool {
    const LEAD_INS: &[&str] = &[
        "hey", "ok", "okay", "so", "please", "can", "could", "you", "give", "me", "my", "the", "a",
        "your", "read", "show", "tell", "what's", "whats",
    ];
    const ASKS: &[&str] = &[
        "morning brief",
        "brief",
        "daily brief",
        "brief me",
        "briefing",
        "morning briefing",
        "day",
        "day like",
        "day look like",
        "day today",
        "plan for today",
        "rundown",
        "the rundown",
        "what is my day",
        "what is my day like",
        "what does my day look like",
        "how does my day look",
        "how's my day looking",
        "hows my day looking",
        "what's on today",
        "whats on today",
        "what is on today",
    ];
    let lower = text.to_lowercase().replace('’', "'");
    let name = bot_name.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .collect();
    let mut start = 0;
    let full = words.join(" ");
    // The whole sentence first, then with the lead-ins taken off.
    if ASKS.contains(&full.as_str()) && full != "day" && full != "brief" {
        return true;
    }
    while start < words.len()
        && (LEAD_INS.contains(&words[start]) || (!name.is_empty() && words[start] == name))
    {
        start += 1;
    }
    let mut end = words.len();
    while end > start && matches!(words[end - 1], "please" | "now" | "today") {
        end -= 1;
    }
    let rest = words[start..end].join(" ");
    // "brief me" keeps its "me"; "day" alone needs a "what's my" in front.
    let lead = words[..start].join(" ");
    match rest.as_str() {
        "" => full == "brief me",
        "day" | "day like" | "day look like" => {
            lead.contains("my") && (lead.contains("what") || lead.contains("how"))
        }
        "brief" => lead.contains("me") || lead.contains("my") || lead.contains("the"),
        other => ASKS.contains(&other),
    }
}

/// What came of reading one source.
#[derive(Debug, Clone, PartialEq)]
pub enum Got<T> {
    /// Turned off in `[brief.sources]`.
    Off,
    Read(T),
    /// Not set up; the words say how.
    Missing(String),
    /// Set up, but reading it failed this time.
    Failed(String),
}

impl<T> Got<T> {
    pub fn read(&self) -> Option<&T> {
        match self {
            Got::Read(value) => Some(value),
            _ => None,
        }
    }

    /// Whether it was asked for at all.
    pub fn tried(&self) -> bool {
        !matches!(self, Got::Off)
    }
}

/// One calendar event today.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub title: String,
    /// Start and end on this computer's clock; `None` for all day.
    pub start: Option<NaiveTime>,
    pub end: Option<NaiveTime>,
    pub location: Option<String>,
}

/// The weather today.
#[derive(Debug, Clone, PartialEq)]
pub struct Weather {
    /// Where, as Open-Meteo named it.
    pub place: String,
    /// Degrees Celsius, or Fahrenheit when `fahrenheit`.
    pub now: f64,
    pub high: Option<f64>,
    pub low: Option<f64>,
    /// The temperatures are in Fahrenheit (see [`Weather::in_units`]).
    pub fahrenheit: bool,
    /// WMO codes, now and for the whole day.
    pub code_now: u32,
    pub code_day: Option<u32>,
    /// Highest chance of rain or snow today, in percent.
    pub rain_chance: Option<u32>,
}

impl Weather {
    /// The same weather with its temperatures in the units the user uses.
    pub fn in_units(mut self, system: crate::units::System) -> Self {
        if system.fahrenheit() && !self.fahrenheit {
            let f = crate::units::to_fahrenheit;
            self.now = f(self.now);
            self.high = self.high.map(f);
            self.low = self.low.map(f);
            self.fahrenheit = true;
        }
        self
    }

    fn scale(&self) -> &'static str {
        if self.fahrenheit {
            "°F"
        } else {
            "°C"
        }
    }
}

/// Unread mail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mail {
    pub unread: usize,
    /// There may be more than `unread`.
    pub more: bool,
    /// Sender and subject of the newest few.
    pub top: Vec<(String, String)>,
}

/// A reminder, alarm or timer due today.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    pub at: NaiveTime,
    pub text: String,
    pub kind: reminders::Kind,
}

/// What a calendar or mail tool answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found<T> {
    /// Fields the brief knows, so it can count and list.
    Known(T),
    /// Anything else: the tool's text, trimmed and capped, shown on the
    /// sheet as it came.
    Text(String),
}

/// A source the brief read calendar or mail from, for the activity log and
/// the sheet: a tool on this computer, a file or folder, notmuch, a private
/// link or an IMAP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Called {
    /// "calendar" or "mail".
    pub part: &'static str,
    /// The tool's name, as in `[brief]`; empty for the built-in sources.
    pub tool: String,
    /// How it was reached, such as "started on this computer", or for a
    /// built-in source where from, such as "the mail folder ~/Mail/INBOX".
    pub how: String,
    /// Where the request went.
    pub reach: Reach,
}

impl Called {
    /// A tool on this computer.
    pub fn tool(part: &'static str, tool: &str, how: &str) -> Self {
        Self {
            part,
            tool: tool.to_string(),
            how: how.to_string(),
            reach: Reach::ThisComputer,
        }
    }

    /// A built-in source, described by `from`.
    pub fn source(part: &'static str, from: impl Into<String>, reach: Reach) -> Self {
        Self {
            part,
            tool: String::new(),
            how: from.into(),
            reach,
        }
    }
}

/// Everything read for one brief.
#[derive(Debug, Clone, PartialEq)]
pub struct Gathered {
    pub calendar: Got<Found<Vec<Event>>>,
    pub weather: Got<Weather>,
    pub reminders: Got<Vec<Due>>,
    pub mail: Got<Found<Mail>>,
    /// The tools called on this computer.
    pub called: Vec<Called>,
}

impl Gathered {
    /// Nothing read: every source off.
    pub fn nothing() -> Self {
        Self {
            calendar: Got::Off,
            weather: Got::Off,
            reminders: Got::Off,
            mail: Got::Off,
            called: Vec::new(),
        }
    }

    /// The sources that were read, for the activity log.
    pub fn read_sources(&self) -> Vec<&'static str> {
        let mut read = Vec::new();
        if self.calendar.read().is_some() {
            read.push("calendar");
        }
        if self.weather.read().is_some() {
            read.push("weather");
        }
        if self.reminders.read().is_some() {
            read.push("reminders");
        }
        if self.mail.read().is_some() {
            read.push("mail");
        }
        read
    }

    /// Setup hints, each with the key it is shown once under: for the
    /// sources that are not set up, and for a calendar or mail tool that
    /// could not be reached.
    pub fn hints(&self) -> Vec<(String, String)> {
        let all = [
            ("calendar", missing(&self.calendar)),
            ("weather", missing(&self.weather)),
            ("reminders", missing(&self.reminders)),
            ("mail", missing(&self.mail)),
        ];
        let mut hints: Vec<(String, String)> = all
            .into_iter()
            .filter_map(|(name, hint)| hint.map(|hint| (name.to_string(), hint.clone())))
            .collect();
        for (name, got) in [
            ("calendar", failed(&self.calendar)),
            ("mail", failed(&self.mail)),
        ] {
            if let Some(why) = got {
                let through_tool = self.tool_for(name).is_some_and(|c| !c.tool.is_empty());
                let check = if through_tool {
                    "Check that its program runs and the tool is still turned on \
                     (`alwaysbot mcp list`)."
                } else {
                    "Check it with the Test button in the settings (Bot tab, Morning brief)."
                };
                hints.push((
                    format!("{name} unreachable"),
                    format!("your {name} could not be read ({why}). {check}"),
                ));
            }
        }
        hints
    }

    /// The tool called for `part`, if one was.
    fn tool_for(&self, part: &str) -> Option<&Called> {
        self.called.iter().find(|c| c.part == part)
    }
}

fn failed<T>(got: &Got<T>) -> Option<&String> {
    match got {
        Got::Failed(why) => Some(why),
        _ => None,
    }
}

/// The activity log's entries for a brief: one for the brief (which parts
/// were read, never what they said), one for each tool on this computer it
/// called, and one for asking Open-Meteo.
pub fn activity_entries(gathered: &Gathered, asked: bool) -> Vec<Entry> {
    let allowed = || {
        if asked {
            AllowedBy::YouAsked
        } else {
            AllowedBy::Setting("brief".to_string())
        }
    };
    let read = gathered.read_sources();
    let what = if asked {
        "put together the brief you asked for"
    } else {
        "put together the morning brief"
    };
    let mut entries = vec![Entry::new(Kind::Brief, what)
        .target(if read.is_empty() {
            "nothing read".to_string()
        } else {
            read.join(", ")
        })
        .allowed_by(allowed())
        .reach(Reach::ThisComputer)];
    for called in &gathered.called {
        let entry = if called.tool.is_empty() {
            Entry::new(
                Kind::Brief,
                format!("read your {} from {}", called.part, called.how),
            )
        } else {
            Entry::new(
                Kind::Brief,
                format!(
                    "read your {} through a program on this computer ({})",
                    called.part, called.how
                ),
            )
            .target(called.tool.clone())
        };
        entries.push(entry.allowed_by(allowed()).reach(called.reach));
    }
    if gathered.weather.tried() && !matches!(gathered.weather, Got::Missing(_)) {
        // The place went to Open-Meteo, whether or not it answered.
        entries.push(
            Entry::new(Kind::Brief, "asked Open-Meteo for the weather")
                .target("open-meteo.com")
                .allowed_by(allowed())
                .reach(Reach::Cloud),
        );
    }
    entries
}

fn missing<T>(got: &Got<T>) -> Option<&String> {
    match got {
        Got::Missing(hint) => Some(hint),
        _ => None,
    }
}

/// The brief, ready to hand over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brief {
    /// The one or two sentences said out loud.
    pub spoken: String,
    pub card: Card,
    /// The Info Sheet's Markdown, with the details and links.
    pub sheet: String,
    /// The day it is for, such as "Thursday".
    pub day: String,
}

/// Small numbers as words, the way they are said.
fn number(n: usize) -> String {
    const WORDS: [&str; 11] = [
        "no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    ];
    WORDS
        .get(n)
        .map(|w| w.to_string())
        .unwrap_or_else(|| n.to_string())
}

fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", number(n), if n == 1 { one } else { many })
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// "9:30", "11", or "2 PM" and "2:30 PM" in the afternoon, as said; on
/// the 24-hour clock "09:30" and "14:30".
fn spoken_time(time: NaiveTime) -> String {
    if crate::hours::current() == crate::hours::Hours::TwentyFour {
        return crate::hours::time(&time);
    }
    let base = if time.format("%M").to_string() == "00" {
        time.format("%-I").to_string()
    } else {
        time.format("%-I:%M").to_string()
    };
    if time.format("%p").to_string() == "PM" {
        format!("{base} PM")
    } else {
        base
    }
}

/// "9:30 AM" or "09:30", as written (see [`crate::hours`]).
fn written_time(time: NaiveTime) -> String {
    crate::hours::time(&time)
}

/// The words for a WMO weather code.
pub fn sky(code: u32) -> &'static str {
    match code {
        0 => "clear",
        1 | 2 => "partly cloudy",
        3 => "cloudy",
        45 | 48 => "fog",
        51..=57 => "drizzle",
        61..=67 | 80..=82 => "rain",
        71..=77 | 85 | 86 => "snow",
        95..=99 => "storms",
        _ => "mixed weather",
    }
}

fn wet(code: u32) -> bool {
    matches!(code, 51..=67 | 71..=77 | 80..=82 | 85 | 86 | 95..=99)
}

/// The card's picture for a WMO code.
pub fn icon(code: u32) -> CardIcon {
    match code {
        0 | 1 => CardIcon::Sun,
        2 => CardIcon::Partly,
        3 => CardIcon::Cloud,
        45 | 48 => CardIcon::Fog,
        51..=67 | 80..=82 => CardIcon::Rain,
        71..=77 | 85 | 86 => CardIcon::Snow,
        95..=99 => CardIcon::Storm,
        _ => CardIcon::Cloud,
    }
}

fn degrees(value: f64) -> String {
    let n = value.round() as i64;
    match n {
        1 => "1 degree".to_string(),
        n if n < 0 => format!("minus {} degrees", -n),
        n => format!("{n} degrees"),
    }
}

/// "12 degrees and rain later".
fn weather_words(weather: &Weather) -> String {
    let temperature = degrees(weather.now);
    if wet(weather.code_now) {
        return format!("{temperature} and {}", sky(weather.code_now));
    }
    let later = match weather.code_day {
        Some(code) if wet(code) => Some(sky(code)),
        _ if weather.rain_chance.is_some_and(|c| c >= 50) => Some("rain"),
        _ => None,
    };
    match later {
        Some(what) => format!("{temperature} and {what} later"),
        None => format!("{temperature} and {}", sky(weather.code_now)),
    }
}

/// A sender as said: "Dana" for "Dana Smith <dana@example.com>", the
/// name for a company, the address's first part when there is no name.
pub fn sender_name(from: &str) -> String {
    let from = from.trim();
    let (name, address) = match from.rsplit_once('<') {
        Some((name, address)) => (name.trim(), address.trim_end_matches('>').trim()),
        None if from.contains('@') => ("", from),
        None => (from, ""),
    };
    let name = name.trim_matches(|c| c == '"' || c == '\'').trim();
    let chosen = if name.is_empty() {
        address.split('@').next().unwrap_or_default().to_string()
    } else {
        let words: Vec<&str> = name.split_whitespace().collect();
        if words.len() == 2 && !name.contains(',') {
            words[0].to_string()
        } else {
            name.to_string()
        }
    };
    card::plain(&chosen, 30)
}

/// Puts the brief together from what was read, for `now` on the wall
/// clock. No model is involved.
pub fn compose(gathered: &Gathered, now: NaiveDateTime) -> Brief {
    let mut said = vec![if now.hour() < 12 {
        "Morning.".to_string()
    } else {
        "Here's your day.".to_string()
    }];
    let mut small: Vec<String> = Vec::new();
    let mut big = String::new();
    let mut icon_now = CardIcon::Calendar;
    let mut on_sheet: Vec<&str> = Vec::new();
    if let Some(Found::Text(_)) = gathered.calendar.read() {
        on_sheet.push("calendar");
    }
    if let Some(Found::Text(_)) = gathered.mail.read() {
        on_sheet.push("mail");
    }

    if let Some(Found::Known(events)) = gathered.calendar.read() {
        let timed: Vec<&Event> = events.iter().filter(|e| e.start.is_some()).collect();
        let next = timed
            .iter()
            .find(|e| e.start.is_some_and(|start| start >= now.time()));
        let sentence = match (timed.len(), next) {
            (0, _) => "No meetings.".to_string(),
            (n, Some(next)) => {
                let start = next.start.expect("timed");
                let first = timed[0].start == next.start;
                let which = if first { "first" } else { "next" };
                if n == 1 {
                    format!("One meeting, at {}.", spoken_time(start))
                } else {
                    format!(
                        "{}, {which} at {}.",
                        capitalized(&counted(n, "meeting", "meetings")),
                        spoken_time(start)
                    )
                }
            }
            (n, None) => format!(
                "{}, none left.",
                capitalized(&counted(n, "meeting", "meetings"))
            ),
        };
        said.push(sentence);
        big = match timed.len() {
            0 => "No meetings".to_string(),
            1 => "1 meeting".to_string(),
            n => format!("{n} meetings"),
        };
        if let Some(next) = next.and_then(|e| e.start) {
            small.push(format!("next {}", written_time(next)));
        }
    }

    if let Some(weather) = gathered.weather.read() {
        said.push(format!("{}.", capitalized(&weather_words(weather))));
        icon_now = icon(weather.code_day.unwrap_or(weather.code_now));
        small.push(format!("{}°", weather.now.round() as i64));
        if big.is_empty() {
            big = format!("{}°", weather.now.round() as i64);
        }
    }

    let mut tail = Vec::new();
    if let Some(due) = gathered.reminders.read() {
        if !due.is_empty() {
            tail.push(counted(due.len(), "reminder", "reminders"));
            small.push(match due.len() {
                1 => "1 reminder".to_string(),
                n => format!("{n} reminders"),
            });
        }
    }
    if let Some(Found::Known(mail)) = gathered.mail.read() {
        let first = mail.top.first().map(|(from, _)| sender_name(from));
        let count = if mail.more {
            format!("{} or more unread emails", mail.unread)
        } else {
            match mail.unread {
                1 => "one unread email".to_string(),
                n => format!("{n} unread emails"),
            }
        };
        match (mail.unread, first) {
            (0, _) => {}
            (1, Some(who)) if !who.is_empty() => tail.push(format!("{count}, from {who}")),
            (_, Some(who)) if !who.is_empty() => tail.push(format!("{count}, one from {who}")),
            _ => tail.push(count),
        }
        if mail.unread > 0 {
            small.push(format!(
                "{}{} unread",
                mail.unread,
                if mail.more { "+" } else { "" }
            ));
        }
    }
    match tail.as_slice() {
        [] => {}
        [one] => said.push(format!("{}.", capitalized(one))),
        [first, rest @ ..] => {
            said.push(format!("{}, and {}.", capitalized(first), rest.join(", ")))
        }
    }
    match on_sheet.as_slice() {
        [] => {}
        [one] => said.push(format!("Your {one} is on the sheet.")),
        _ => said.push("Your calendar and mail are on the sheet.".to_string()),
    }
    if said.len() == 1 {
        said.push("Nothing on my list for today.".to_string());
    }
    if big.is_empty() {
        big = "Your day".to_string();
    }

    Brief {
        spoken: said.join(" "),
        card: Card {
            icon: icon_now,
            big: card::plain(&big, card::MAX_BIG),
            small: card::plain(&small.join(" · "), card::MAX_SMALL),
        },
        sheet: sheet(gathered, now),
        day: now.format("%A").to_string(),
    }
}

/// What the settings window's Test button shows for calendar and mail.
pub fn test_lines(calendar: &Got<Found<Vec<Event>>>, mail: &Got<Found<Mail>>) -> Vec<String> {
    let calendar = match calendar {
        Got::Off => "Calendar: turned off above.".to_string(),
        Got::Missing(hint) => format!("Calendar: not set up ({})", hint.trim_end_matches('.')),
        Got::Failed(why) => format!("Calendar: could not be read: {why}."),
        Got::Read(Found::Text(_)) => {
            "Calendar: the tool answered; its text goes on the sheet.".to_string()
        }
        Got::Read(Found::Known(events)) => {
            let first = events.iter().find_map(|e| e.start);
            match (events.len(), first) {
                (0, _) => "Calendar: works, nothing on it today.".to_string(),
                (n, Some(at)) => format!(
                    "Calendar: works, {n} today, the first at {}.",
                    written_time(at)
                ),
                (n, None) => format!("Calendar: works, {n} all-day today."),
            }
        }
    };
    let mail = match mail {
        Got::Off => "Mail: turned off above.".to_string(),
        Got::Missing(hint) => format!("Mail: not set up ({})", hint.trim_end_matches('.')),
        Got::Failed(why) => format!("Mail: could not be read: {why}."),
        Got::Read(Found::Text(_)) => {
            "Mail: the tool answered; its text goes on the sheet.".to_string()
        }
        Got::Read(Found::Known(mail)) => match mail.top.first() {
            Some((from, _)) if mail.unread > 0 => format!(
                "Mail: works, {} unread, the newest from {}.",
                mail.unread,
                sender_name(from)
            ),
            _ => format!("Mail: works, {} unread.", mail.unread),
        },
    };
    vec![calendar, mail]
}

/// A line for a source that was not read.
fn trouble<T>(got: &Got<T>) -> Option<String> {
    match got {
        Got::Off | Got::Read(_) => None,
        Got::Missing(hint) => Some(format!("Not set up: {hint}")),
        Got::Failed(why) => Some(format!("Could not be read this time: {why}.")),
    }
}

/// Text from a calendar or a mailbox, safe to put in Markdown: one line,
/// no link or emphasis syntax that would make it look like ours.
fn safe(text: &str, max: usize) -> String {
    card::plain(text, max)
        .chars()
        .map(|c| match c {
            '[' | ']' | '<' | '>' | '`' | '*' | '_' | '#' | '|' => ' ',
            c => c,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Which tool a part was read through, under its heading.
fn read_through(gathered: &Gathered, part: &str) -> String {
    match gathered.tool_for(part) {
        Some(called) if called.tool.is_empty() => {
            // Paths keep their underscores, which mid-word make no emphasis.
            let from: String = card::plain(&called.how, 200)
                .chars()
                .filter(|c| !"[]<>`*|#\\".contains(*c))
                .collect();
            format!("\nRead from {from}.\n")
        }
        Some(called) => {
            let tool: String = called
                .tool
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .take(64)
                .collect();
            format!("\nRead through the tool `{tool}`, {}.\n", called.how)
        }
        None => String::new(),
    }
}

/// A tool's free text on the sheet: as plain text, never as Markdown, so
/// it cannot make links, headings or emphasis of its own. Web addresses in
/// it that start with https:// are listed below it, each shown as the
/// address itself (and opened only after a yes on the sheet).
fn plain_block(text: &str) -> String {
    if text.trim().is_empty() {
        return "The tool's answer was empty.\n".to_string();
    }
    // A backquote could end the block early.
    let mut out = format!("```\n{}\n```\n", text.replace('`', "'"));
    let links = https_links(text);
    if !links.is_empty() {
        out.push_str("\nWeb addresses in it:\n\n");
        for link in links {
            out.push_str(&format!("- [{link}]({link})\n"));
        }
    }
    out
}

/// The https:// addresses in `text`, at most [`MAX_LINKS`], each without
/// anything that could change how the sheet draws it.
fn https_links(text: &str) -> Vec<String> {
    let mut links: Vec<String> = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || "<>\"'()[]{}`*|".contains(c)) {
        let Some(start) = word.find("https://") else {
            continue;
        };
        let link = word[start..].trim_end_matches(|c: char| ".,;:!?".contains(c));
        let fine = link.len() > "https://".len()
            && link.len() <= 200
            && link.chars().all(|c| c.is_ascii_graphic())
            && url::Url::parse(link).is_ok_and(|u| u.host_str().is_some());
        if fine && !links.iter().any(|l| l == link) {
            links.push(link.to_string());
        }
        if links.len() == MAX_LINKS {
            break;
        }
    }
    links
}

fn sheet(gathered: &Gathered, now: NaiveDateTime) -> String {
    let mut out = format!("## {}\n", now.format("%A, %B %-d"));
    if gathered.calendar.tried() {
        out.push_str("\n### Calendar\n\n");
        if let Some(Found::Text(text)) = gathered.calendar.read() {
            out.push_str(&plain_block(text));
        }
        if let Some(Found::Known(events)) = gathered.calendar.read() {
            if events.is_empty() {
                out.push_str("Nothing in the calendar today.\n");
            }
            for event in events.iter().take(MAX_LISTED) {
                let when = match (event.start, event.end) {
                    (Some(start), Some(end)) => {
                        format!("{} to {}", written_time(start), written_time(end))
                    }
                    (Some(start), None) => written_time(start),
                    _ => "All day".to_string(),
                };
                out.push_str(&format!("- **{when}** {}", safe(&event.title, 120)));
                if let Some(place) = &event.location {
                    out.push_str(&format!(" ({})", safe(place, 80)));
                }
                out.push('\n');
            }
            if events.len() > MAX_LISTED {
                out.push_str(&format!("- and {} more\n", events.len() - MAX_LISTED));
            }
        }
        out.push_str(&read_through(gathered, "calendar"));
        if let Some(line) = trouble(&gathered.calendar) {
            out.push_str(&format!("{line}\n"));
        }
    }
    if gathered.weather.tried() {
        out.push_str("\n### Weather\n\n");
        if let Some(weather) = gathered.weather.read() {
            let scale = weather.scale();
            out.push_str(&format!(
                "{}: {}{scale} now, {}",
                safe(&weather.place, 80),
                weather.now.round() as i64,
                sky(weather.code_now)
            ));
            if let (Some(high), Some(low)) = (weather.high, weather.low) {
                out.push_str(&format!(
                    "; high {}{scale}, low {}{scale}",
                    high.round() as i64,
                    low.round() as i64
                ));
            }
            if let Some(code) = weather.code_day {
                out.push_str(&format!("; {} today", sky(code)));
            }
            if let Some(chance) = weather.rain_chance {
                out.push_str(&format!(", {chance}% chance of rain or snow"));
            }
            out.push_str(".\n\nWeather from [Open-Meteo](https://open-meteo.com).\n");
        }
        if let Some(line) = trouble(&gathered.weather) {
            out.push_str(&format!("{line}\n"));
        }
    }
    if gathered.reminders.tried() {
        out.push_str("\n### Reminders\n\n");
        if let Some(due) = gathered.reminders.read() {
            if due.is_empty() {
                out.push_str("No reminders, alarms or timers today.\n");
            }
            for item in due.iter().take(MAX_LISTED) {
                let late = if item.at < now.time() {
                    " (was due)"
                } else {
                    ""
                };
                out.push_str(&format!(
                    "- **{}** {}: {}{late}\n",
                    written_time(item.at),
                    item.kind.word(),
                    if item.text == reminders::NO_TEXT {
                        "no words given".to_string()
                    } else {
                        safe(&item.text, 120)
                    }
                ));
            }
        }
        if let Some(line) = trouble(&gathered.reminders) {
            out.push_str(&format!("{line}\n"));
        }
    }
    if gathered.mail.tried() {
        out.push_str("\n### Mail\n\n");
        if let Some(Found::Text(text)) = gathered.mail.read() {
            out.push_str(&plain_block(text));
        }
        if let Some(Found::Known(mail)) = gathered.mail.read() {
            match (mail.unread, mail.more) {
                (0, _) => out.push_str("No unread mail in the inbox.\n"),
                (n, true) => out.push_str(&format!("{n} or more unread in the inbox.\n")),
                (1, false) => out.push_str("1 unread in the inbox.\n"),
                (n, false) => out.push_str(&format!("{n} unread in the inbox.\n")),
            }
            if !mail.top.is_empty() {
                out.push('\n');
            }
            for (from, subject) in mail.top.iter().take(TOP_MAIL) {
                let subject = safe(subject, 120);
                let subject = if subject.is_empty() {
                    "(no subject)".to_string()
                } else {
                    subject
                };
                out.push_str(&format!(
                    "- **{}** {subject}\n",
                    safe(&sender_name(from), 40)
                ));
            }
        }
        out.push_str(&read_through(gathered, "mail"));
        if let Some(line) = trouble(&gathered.mail) {
            out.push_str(&format!("{line}\n"));
        }
    }
    out.push_str(
        "\nPut together on this computer from templates; no model saw your calendar or mail.\n",
    );
    out
}

// ---- Reading the answers -------------------------------------------------

fn text_of(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(|text| card::plain(text, 200))
        .filter(|text| !text.is_empty())
}

/// The first of `keys` that `value` has.
fn first_of<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|key| value.get(key))
}

/// The list in a tool's JSON: the answer itself when it is one, else the
/// first of `keys` that holds one.
fn list_in<'a>(answer: &'a Value, keys: &[&str]) -> Option<&'a Vec<Value>> {
    match answer {
        Value::Array(items) => Some(items),
        other => keys
            .iter()
            .find_map(|key| other.get(key).and_then(Value::as_array)),
    }
}

/// An MCP tool's answer (the result of `tools/call`): its text parts
/// joined, and its JSON, from `structuredContent` or the text itself.
/// A tool that says it failed is an error.
pub fn tool_answer(result: &Value) -> Result<(String, Option<Value>), String> {
    let text = result
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    if result.get("isError").and_then(Value::as_bool) == Some(true) {
        let first = text
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("no reason given");
        return Err(format!(
            "the tool answered with an error: {}",
            card::plain(first, 160)
        ));
    }
    let json = match result.get("structuredContent") {
        Some(structured @ (Value::Object(_) | Value::Array(_))) => Some(structured.clone()),
        _ => serde_json::from_str::<Value>(text.trim())
            .ok()
            .filter(|v| v.is_object() || v.is_array()),
    };
    let text = if text.trim().is_empty() {
        json.as_ref()
            .and_then(|j| serde_json::to_string_pretty(j).ok())
            .unwrap_or_default()
    } else {
        text
    };
    Ok((text, json))
}

/// A tool's free text made ready for the sheet: control characters
/// dropped, blank lines folded, at most [`MAX_TEXT_LINES`] lines and
/// [`MAX_TEXT`] characters.
pub fn tool_text(text: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut total = 0;
    let mut cut = false;
    let text = crate::text::clean_controls(text);
    for line in text.lines() {
        let line: String = line
            .chars()
            .map(|c| if c == '\t' { ' ' } else { c })
            .filter(|c| !c.is_control())
            .collect();
        let line = line.trim_end().to_string();
        if line.is_empty() && lines.last().is_none_or(|l| l.is_empty()) {
            continue;
        }
        let length = line.chars().count();
        if lines.len() == MAX_TEXT_LINES || total + length > MAX_TEXT {
            cut = true;
            break;
        }
        total += length + 1;
        lines.push(line);
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    if cut {
        lines.push("…".to_string());
    }
    lines.join("\n")
}

/// A point in time as a calendar tool may write it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Point {
    At(NaiveDateTime),
    Day(NaiveDate),
    /// A time with no date, such as "09:30" or "3 PM": today.
    Time(NaiveTime),
}

impl Point {
    /// The point on `day` when it has no date of its own.
    fn on(self, day: NaiveDate) -> Point {
        match self {
            Point::Time(time) => Point::At(day.and_time(time)),
            other => other,
        }
    }

    fn date(self) -> Option<NaiveDate> {
        match self {
            Point::At(at) => Some(at.date()),
            Point::Day(day) => Some(day),
            Point::Time(_) => None,
        }
    }
}

/// A time of day as people write it: "09:30", "9:30:00", "9:30 AM",
/// "3pm".
fn time_of_day(text: &str) -> Option<NaiveTime> {
    let text = text.trim();
    for format in ["%H:%M", "%H:%M:%S"] {
        if let Ok(time) = NaiveTime::parse_from_str(text, format) {
            return Some(time);
        }
    }
    let upper = text.to_ascii_uppercase().replace('.', "");
    let half = ["AM", "PM"]
        .into_iter()
        .find(|half| upper.ends_with(half))?;
    let number = upper[..upper.len() - half.len()].trim();
    let number = if number.contains(':') {
        number.to_string()
    } else {
        format!("{number}:00")
    };
    NaiveTime::parse_from_str(&format!("{number} {half}"), "%I:%M %p").ok()
}

/// "2026-12-10T09:30:00+01:00", "2026-12-10T09:30", "2026-12-10", a time
/// of day alone ("09:30", "3 PM") or `{"dateTime": ...}` / `{"date": ...}`,
/// on the clock of `zone`.
fn point<Tz: TimeZone>(value: Option<&Value>, zone: &Tz) -> Option<Point> {
    let value = value?;
    if value.is_object() {
        return point(
            first_of(value, &["dateTime", "date_time", "datetime"]),
            zone,
        )
        .or_else(|| point(value.get("date"), zone));
    }
    let text = value.as_str()?.trim();
    if let Ok(when) = DateTime::parse_from_rfc3339(text) {
        return Some(Point::At(when.with_timezone(zone).naive_local()));
    }
    for format in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(at) = NaiveDateTime::parse_from_str(text, format) {
            return Some(Point::At(at));
        }
    }
    if let Ok(day) = NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        return Some(Point::Day(day));
    }
    time_of_day(text).map(Point::Time)
}

const START_KEYS: [&str; 8] = [
    "start",
    "startTime",
    "start_time",
    "starts",
    "begin",
    "time",
    "when",
    "at",
];
const END_KEYS: [&str; 5] = ["end", "endTime", "end_time", "ends", "until"];

/// Today's events in a calendar tool's JSON, if it has a list of events
/// with start times. Events on other days are left out; one that started
/// earlier and is still going counts as all day.
fn events_in<Tz: TimeZone>(answer: &Value, day: NaiveDate, zone: &Tz) -> Option<Vec<Event>> {
    let list = list_in(answer, &["events", "items", "value", "data", "results"])?;
    let mut recognized = list.is_empty();
    let mut events = Vec::new();
    for event in list {
        let Some(start) = point(first_of(event, &START_KEYS), zone) else {
            continue;
        };
        recognized = true;
        let status = first_of(event, &["status"]).and_then(Value::as_str);
        if status.is_some_and(|s| s.eq_ignore_ascii_case("cancelled")) {
            continue;
        }
        let end = point(first_of(event, &END_KEYS), zone).map(|end| end.on(day));
        let (start, end) = match start.on(day) {
            Point::At(at) if at.date() == day => (
                Some(at.time()),
                match end {
                    Some(Point::At(end)) if end.date() == day => Some(end.time()),
                    _ => None,
                },
            ),
            Point::Day(d) if d == day => (None, None),
            // Started on an earlier day: all day if it is still going.
            earlier if earlier.date().is_some_and(|d| d < day) => match end {
                Some(Point::Day(end)) if end > day => (None, None),
                Some(Point::At(end)) if end.date() >= day => (None, None),
                _ => continue,
            },
            _ => continue,
        };
        let location = match first_of(event, &["location"]) {
            Some(Value::Object(place)) => text_of(first_of(
                &Value::Object(place.clone()),
                &["displayName", "name"],
            )),
            other => text_of(other),
        };
        events.push(Event {
            title: text_of(first_of(event, &["title", "summary", "subject", "name"]))
                .unwrap_or_else(|| "(no title)".to_string()),
            start,
            end,
            location,
        });
    }
    if !recognized {
        return None;
    }
    events.sort_by_key(|event| event.start);
    Some(events)
}

/// What a calendar tool answered, for `day` on the clock of `zone` (the
/// computer's own in use; tests pass a fixed one): its events when its
/// JSON has recognizable ones, else its text.
pub fn calendar_answer<Tz: TimeZone>(
    result: &Value,
    day: NaiveDate,
    zone: &Tz,
) -> Result<Found<Vec<Event>>, String> {
    let (text, json) = tool_answer(result)?;
    Ok(match json.as_ref().and_then(|j| events_in(j, day, zone)) {
        Some(events) => Found::Known(events),
        None => Found::Text(tool_text(&text)),
    })
}

/// A sender as written: "Dana <dana@example.com>" from a string, or from
/// `{"name": ..., "address": ...}`, or the first of a list.
fn sender(value: Option<&Value>) -> Option<String> {
    let value = value?;
    match value {
        Value::Array(list) => sender(list.first()),
        Value::Object(fields) => {
            // Microsoft Graph: {"emailAddress": {"name": ..., "address": ...}}
            if let Some(inner @ Value::Object(_)) = fields.get("emailAddress") {
                return sender(Some(inner));
            }
            let name = text_of(first_of(value, &["name", "displayName"]));
            let address = text_of(first_of(value, &["address", "email"]));
            match (name, address) {
                (Some(name), Some(address)) => Some(format!("{name} <{address}>")),
                (name, address) => address.or(name),
            }
        }
        other => text_of(Some(other)),
    }
}

const COUNT_KEYS: [&str; 7] = [
    "unread",
    "unreadCount",
    "unread_count",
    "total",
    "totalCount",
    "count",
    "resultSizeEstimate",
];

/// Unread mail in a mail tool's JSON, if it has a list of messages with
/// senders or subjects, or an unread count.
fn mail_in(answer: &Value) -> Option<Mail> {
    let count = COUNT_KEYS
        .iter()
        .find_map(|key| answer.get(key).and_then(Value::as_u64))
        .map(|n| n as usize);
    let list = list_in(
        answer,
        &[
            "messages", "emails", "mails", "items", "value", "data", "results",
        ],
    );
    let messages: Vec<&Value> = match list {
        Some(list) => {
            let mail_like = list.is_empty()
                || list
                    .iter()
                    .any(|m| first_of(m, &["subject", "from", "sender"]).is_some());
            if !mail_like {
                return None;
            }
            list.iter()
                .filter(|m| {
                    let yes = |key: &str| m.get(key).and_then(Value::as_bool) == Some(true);
                    let no = |key: &str| m.get(key).and_then(Value::as_bool) == Some(false);
                    !(yes("isRead") || yes("read") || yes("seen") || no("unread"))
                })
                .collect()
        }
        None if count.is_some() => Vec::new(),
        None => return None,
    };
    let top = messages
        .iter()
        .take(TOP_MAIL)
        .map(|message| {
            (
                sender(first_of(message, &["from", "sender"])).unwrap_or_default(),
                text_of(first_of(message, &["subject", "title"])).unwrap_or_default(),
            )
        })
        .collect();
    Some(Mail {
        unread: count.unwrap_or(0).max(messages.len()),
        more: false,
        top,
    })
}

/// What a mail tool answered: the unread count and the newest senders when
/// its JSON has recognizable ones, else its text.
pub fn mail_answer(result: &Value) -> Result<Found<Mail>, String> {
    let (text, json) = tool_answer(result)?;
    Ok(match json.as_ref().and_then(mail_in) {
        Some(mail) => Found::Known(mail),
        None => Found::Text(tool_text(&text)),
    })
}

/// The weather from Open-Meteo's forecast answer (`current` and `daily`).
pub fn parse_weather(answer: &Value, place: &str) -> Result<Weather, String> {
    let current = &answer["current"];
    let now = current["temperature_2m"]
        .as_f64()
        .ok_or("Open-Meteo's answer had no temperature")?;
    let first = |key: &str| answer["daily"][key].get(0).cloned().unwrap_or(Value::Null);
    Ok(Weather {
        place: place.to_string(),
        now,
        high: first("temperature_2m_max").as_f64(),
        low: first("temperature_2m_min").as_f64(),
        fahrenheit: false,
        code_now: current["weather_code"].as_u64().unwrap_or(0) as u32,
        code_day: first("weather_code").as_u64().map(|c| c as u32),
        rain_chance: first("precipitation_probability_max")
            .as_u64()
            .map(|c| c.min(100) as u32),
    })
}

/// The place's coordinates if `place` is written as "38.72, -9.14".
pub fn coordinates(place: &str) -> Option<(f64, f64)> {
    let (lat, lon) = place.split_once(',')?;
    let lat: f64 = lat.trim().parse().ok()?;
    let lon: f64 = lon.trim().parse().ok()?;
    ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)).then_some((lat, lon))
}

/// The name to look a place up by: Open-Meteo's search takes a town's
/// name, not "Lisbon, Portugal".
pub fn search_name(place: &str) -> &str {
    place.split(',').next().unwrap_or(place).trim()
}

/// The reminders, alarms and timers due on `day`, from the wall-clock
/// times the caller worked out.
pub fn due_on(day: NaiveDate, waiting: &[(NaiveDateTime, &reminders::Reminder)]) -> Vec<Due> {
    let mut due: Vec<Due> = waiting
        .iter()
        .filter(|(at, _)| at.date() == day)
        .map(|(at, reminder)| Due {
            at: at.time(),
            text: reminder.text.clone(),
            kind: reminder.kind,
        })
        .collect();
    due.sort_by_key(|d| d.at);
    due
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn on(enabled: bool) -> BriefConfig {
        BriefConfig {
            enabled,
            ..BriefConfig::default()
        }
    }

    fn at(day: &str, time: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(&format!("{day} {time}"), "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn defaults_are_off_on_weekdays_at_eight() {
        let config = BriefConfig::default();
        assert!(!config.enabled);
        assert_eq!(config.at(), NaiveTime::from_hms_opt(8, 0, 0));
        assert_eq!(config.weekdays(), (0..5).collect());
        assert!(config.validate().is_ok());
        // 2026-12-10 is a Thursday.
        assert!(!due(at("2026-12-10", "08:01"), &config, None));
    }

    #[test]
    fn it_is_due_at_its_time_on_its_days_once() {
        let config = on(true);
        assert!(!due(at("2026-12-10", "07:59"), &config, None));
        assert!(due(at("2026-12-10", "08:00"), &config, None));
        assert!(due(at("2026-12-10", "11:59"), &config, None));
        assert!(!due(at("2026-12-10", "12:00"), &config, None), "too late");
        let today = NaiveDate::from_ymd_opt(2026, 12, 10);
        assert!(
            !due(at("2026-12-10", "08:05"), &config, today),
            "given already"
        );
        // Saturday is not a weekday.
        assert!(!due(at("2026-12-12", "08:30"), &config, None));
        let weekend = BriefConfig {
            days: vec!["sat".into(), "Sunday".into()],
            ..on(true)
        };
        assert!(due(at("2026-12-12", "08:30"), &weekend, today));
        assert!(!due(at("2026-12-10", "08:30"), &weekend, None));
    }

    #[test]
    fn a_clock_change_neither_skips_nor_repeats_it() {
        // Spring forward: 02:00 jumps to 03:00, so 02:30 never shows on
        // the clock. The brief comes at the first minute after.
        let config = BriefConfig {
            time: "02:30".into(),
            days: DAY_NAMES.iter().map(|(d, _)| d.to_string()).collect(),
            ..on(true)
        };
        assert!(!due(at("2027-03-28", "01:59"), &config, None));
        assert!(due(at("2027-03-28", "03:00"), &config, None));
        // Fall back: 01:00 to 02:00 comes twice. Once given, it stays given.
        let config = BriefConfig {
            time: "01:30".into(),
            ..config
        };
        let day = NaiveDate::from_ymd_opt(2027, 10, 31);
        assert!(due(at("2027-10-31", "01:30"), &config, None));
        assert!(!due(at("2027-10-31", "01:30"), &config, day));
        // A clock set back a day does not bring it twice either.
        assert!(!due(at("2027-10-30", "01:30"), &config, day));
        // Late in the evening it does not wrap around midnight.
        let night = BriefConfig {
            time: "22:00".into(),
            ..config
        };
        assert!(due(at("2027-11-02", "23:59"), &night, None));
        assert!(!due(at("2027-11-03", "00:30"), &night, None));
    }

    #[test]
    fn the_next_brief_is_found() {
        let config = on(true);
        let today = NaiveDate::from_ymd_opt(2026, 12, 10);
        // Thursday after it was given: Friday at 8.
        assert_eq!(
            next(at("2026-12-10", "09:00"), &config, today),
            Some(at("2026-12-11", "08:00"))
        );
        // Friday after it was given: Monday.
        let friday = NaiveDate::from_ymd_opt(2026, 12, 11);
        assert_eq!(
            next(at("2026-12-11", "09:00"), &config, friday),
            Some(at("2026-12-14", "08:00"))
        );
        assert_eq!(next(at("2026-12-10", "06:00"), &on(false), None), None);
    }

    #[test]
    fn bad_settings_are_refused() {
        for bad in ["8", "25:00", "eight"] {
            let config = BriefConfig {
                time: bad.into(),
                ..BriefConfig::default()
            };
            assert!(config.validate().is_err(), "{bad}");
        }
        let config = BriefConfig {
            days: vec!["funday".into()],
            ..BriefConfig::default()
        };
        assert!(config.validate().is_err());
        assert_eq!(parse_day("Wednesday"), Some(Weekday::Wed));
        assert_eq!(parse_day("wed"), Some(Weekday::Wed));
        assert_eq!(parse_day("we"), None);
    }

    #[test]
    fn it_is_asked_for_in_a_few_plain_ways() {
        for yes in [
            "morning brief",
            "Morning brief, please",
            "brief me",
            "Brief me.",
            "what's my day",
            "What’s my day like?",
            "whats my day look like",
            "hey Pixel, what's my day",
            "Pixel give me my morning brief",
            "what does my day look like",
            "my brief",
        ] {
            assert!(wanted(yes, "Pixel"), "{yes}");
        }
        for no in [
            "brief",
            "day",
            "what a day",
            "brief me on the news",
            "write a brief for my lawyer",
            "how was your day",
            "what day is it",
            "",
        ] {
            assert!(!wanted(no, "Pixel"), "{no}");
        }
    }

    fn sample() -> Gathered {
        let t = |h, m| NaiveTime::from_hms_opt(h, m, 0);
        Gathered {
            calendar: Got::Read(Found::Known(vec![
                Event {
                    title: "Office closed".into(),
                    start: None,
                    end: None,
                    location: None,
                },
                Event {
                    title: "Standup".into(),
                    start: t(9, 30),
                    end: t(9, 45),
                    location: Some("Room 2".into()),
                },
                Event {
                    title: "Design review".into(),
                    start: t(13, 0),
                    end: t(14, 0),
                    location: None,
                },
                Event {
                    title: "1:1 with [Sam](https://evil.example)".into(),
                    start: t(16, 30),
                    end: t(17, 0),
                    location: None,
                },
            ])),
            weather: Got::Read(Weather {
                place: "Lisbon".into(),
                now: 11.6,
                high: Some(14.2),
                low: Some(8.0),
                fahrenheit: false,
                code_now: 3,
                code_day: Some(61),
                rain_chance: Some(80),
            }),
            reminders: Got::Read(vec![
                Due {
                    at: t(12, 0).unwrap(),
                    text: "call the dentist".into(),
                    kind: reminders::Kind::Reminder,
                },
                Due {
                    at: t(18, 0).unwrap(),
                    text: "pasta".into(),
                    kind: reminders::Kind::Timer,
                },
            ]),
            mail: Got::Read(Found::Known(Mail {
                unread: 5,
                more: false,
                top: vec![
                    ("Dana Smith <dana@example.com>".into(), "Lunch?".into()),
                    (
                        "GitHub <noreply@github.com>".into(),
                        "[repo] CI failed".into(),
                    ),
                ],
            })),
            called: vec![Called::tool(
                "mail",
                "mcp_mail_list_unread",
                "started on this computer",
            )],
        }
    }

    #[test]
    fn the_weather_is_in_the_users_units() {
        let mut gathered = sample();
        let celsius = compose(&gathered, at("2026-12-10", "08:00"));
        assert!(celsius.sheet.contains("12°C now"), "{}", celsius.sheet);
        assert!(celsius.sheet.contains("high 14°C, low 8°C"));

        if let Got::Read(weather) = gathered.weather.clone() {
            let us = weather.in_units(crate::units::System::Imperial);
            // Converting twice changes nothing.
            gathered.weather = Got::Read(us.in_units(crate::units::System::Imperial));
        }
        let brief = compose(&gathered, at("2026-12-10", "08:00"));
        assert!(brief.sheet.contains("53°F now"), "{}", brief.sheet);
        assert!(
            brief.sheet.contains("high 58°F, low 46°F"),
            "{}",
            brief.sheet
        );
        assert!(brief.spoken.contains("53 degrees"), "{}", brief.spoken);
        assert!(brief.card.small.contains("53°"));

        let uk = Weather {
            fahrenheit: false,
            ..gathered.weather.read().unwrap().clone()
        };
        assert_eq!(uk.clone().in_units(crate::units::System::Uk), uk);
    }

    #[test]
    fn the_spoken_part_is_short() {
        let brief = compose(&sample(), at("2026-12-10", "08:00"));
        assert_eq!(
            brief.spoken,
            "Morning. Three meetings, first at 9:30. 12 degrees and rain later. \
             Two reminders, and 5 unread emails, one from Dana."
        );
        assert_eq!(brief.card.icon, CardIcon::Rain);
        assert_eq!(brief.card.big, "3 meetings");
        assert_eq!(
            brief.card.small,
            "next 9:30 AM · 12° · 2 reminders · 5 unread"
        );
        assert_eq!(brief.day, "Thursday");
        // Links and details are on the sheet, never in what is said.
        assert!(!brief.spoken.contains("http"));
        assert!(brief
            .sheet
            .contains("**9:30 AM to 9:45 AM** Standup (Room 2)"));
        assert!(brief.sheet.contains("**All day** Office closed"));
        assert!(brief
            .sheet
            .contains("Read through the tool `mcp_mail_list_unread`, started on this computer."));
        assert!(!brief.sheet.contains("google.com"));
        assert!(brief.sheet.contains("**Dana** Lunch?"));
        assert!(brief.sheet.contains("timer: pasta"));
        // Text from the calendar cannot make links of its own.
        assert!(!brief.sheet.contains("](https://evil"), "{}", brief.sheet);
    }

    #[test]
    fn later_in_the_day_it_says_what_is_next() {
        let brief = compose(&sample(), at("2026-12-10", "14:00"));
        assert!(
            brief
                .spoken
                .starts_with("Here's your day. Three meetings, next at 4:30 PM."),
            "{}",
            brief.spoken
        );
        let brief = compose(&sample(), at("2026-12-10", "18:00"));
        assert!(brief.spoken.contains("Three meetings, none left."));
    }

    #[test]
    fn small_days_and_single_things_read_naturally() {
        let mut gathered = sample();
        gathered.calendar = Got::Read(Found::Known(vec![]));
        gathered.weather = Got::Read(Weather {
            place: "Oslo".into(),
            now: -3.4,
            high: None,
            low: None,
            fahrenheit: false,
            code_now: 0,
            code_day: Some(0),
            rain_chance: Some(0),
        });
        gathered.reminders = Got::Read(vec![]);
        gathered.mail = Got::Read(Found::Known(Mail {
            unread: 1,
            more: false,
            top: vec![("\"Lee, Kim\" <kim@example.com>".into(), "Hi".into())],
        }));
        let brief = compose(&gathered, at("2026-12-10", "07:30"));
        assert_eq!(
            brief.spoken,
            "Morning. No meetings. Minus 3 degrees and clear. One unread email, from Lee, Kim."
        );
        assert_eq!(brief.card.icon, CardIcon::Sun);
        let brief = compose(&Gathered::nothing(), at("2026-12-10", "07:30"));
        assert_eq!(brief.spoken, "Morning. Nothing on my list for today.");
        assert_eq!(brief.card.big, "Your day");
    }

    #[test]
    fn a_missing_or_failing_source_is_left_out_and_explained() {
        let mut gathered = sample();
        gathered.calendar = Got::Missing("no calendar tool is set".into());
        gathered.mail = Got::Failed("it took longer than 20 s".into());
        gathered.weather = Got::Off;
        let brief = compose(&gathered, at("2026-12-10", "08:00"));
        assert_eq!(brief.spoken, "Morning. Two reminders.");
        assert!(brief.sheet.contains("Not set up: no calendar tool is set"));
        assert!(brief
            .sheet
            .contains("Could not be read this time: it took longer than 20 s."));
        assert!(!brief.sheet.contains("### Weather"), "turned off");
        assert_eq!(gathered.read_sources(), ["reminders"]);
        let hints = gathered.hints();
        assert_eq!(
            hints[0],
            (
                "calendar".to_string(),
                "no calendar tool is set".to_string()
            )
        );
        assert_eq!(hints[1].0, "mail unreachable");
        assert!(hints[1].1.contains("alwaysbot mcp list"), "{}", hints[1].1);
        // A built-in source points to the Test button instead.
        gathered.called[0].tool.clear();
        assert!(gathered.hints()[1].1.contains("Test button"));
        assert!(hints[1].1.contains("it took longer than 20 s"));
    }

    #[test]
    fn calendar_and_mail_sources_are_picked_and_checked() {
        let mut config = BriefConfig::default();
        assert_eq!(config.calendar_source(false), None);
        assert_eq!(config.calendar_source(true), Some(CalendarFrom::Link));
        config.calendar_files = "~/.calendars".into();
        assert_eq!(config.calendar_source(true), Some(CalendarFrom::Files));
        config.calendar_tool = "mcp_cal_today".into();
        assert_eq!(
            config.calendar_source(true),
            Some(CalendarFrom::Tool),
            "older setups"
        );
        config.calendar_from = CalendarFrom::Link;
        assert_eq!(config.calendar_source(false), Some(CalendarFrom::Link));
        assert_eq!(config.mail_source(), None);
        config.imap_server = "imap.example.com".into();
        assert_eq!(config.mail_source(), Some(MailFrom::Imap));
        config.mail_folder = "~/Mail".into();
        assert_eq!(config.mail_source(), Some(MailFrom::Folder));
        assert_eq!(config.notmuch(), NOTMUCH_QUERY);
        assert!(config.validate().is_ok());

        let text = toml::to_string(&config).unwrap();
        assert!(text.contains("calendar_from = \"link\""), "{text}");
        assert!(toml::to_string(&BriefConfig::default())
            .unwrap()
            .contains("calendar_from = \"\""));
        let back: BriefConfig = toml::from_str(&text).unwrap();
        assert_eq!(back, config);

        config.notmuch_query = "--config=/x".into();
        assert!(config.validate().is_err(), "never an option");
        config.notmuch_query.clear();
        config.imap_server = "imap.example.com:99999".into();
        assert!(config.validate().is_err());
        config.imap_server = "bad host".into();
        assert!(config.validate().is_err());
    }

    #[test]
    fn private_links_and_mail_servers_are_checked() {
        assert_eq!(
            calendar_link("webcal://p01-caldav.icloud.com/published/2/abc")
                .unwrap()
                .as_str(),
            "https://p01-caldav.icloud.com/published/2/abc"
        );
        assert!(
            calendar_link("https://calendar.google.com/calendar/ical/x/private-y/basic.ics")
                .is_ok()
        );
        assert!(
            calendar_link("http://calendar.example.com/x.ics").is_err(),
            "not https"
        );
        assert!(
            calendar_link("http://127.0.0.1:8080/x.ics").is_ok(),
            "this computer"
        );
        assert!(calendar_link("https://user:pw@example.com/x.ics").is_err());
        assert!(calendar_link("file:///etc/passwd").is_err());
        let embed = calendar_link("https://calendar.google.com/calendar/embed?src=me%40gmail.com")
            .unwrap_err();
        assert!(embed.contains("Secret address in iCal format"), "{embed}");
        assert!(calendar_link("https://calendar.google.com/calendar/u/0?cid=abc").is_err());
        assert!(
            calendar_link("https://calendar.google.com/calendar/ical/x/public/basic.ics").is_ok(),
            "public calendars have a working public address"
        );
        let html = calendar_link(
            "https://outlook.live.com/owa/calendar/00000000-0000/abc/cid-1/calendar.html",
        )
        .unwrap_err();
        assert!(html.contains("calendar.ics"), "{html}");
        assert!(calendar_link(
            "https://outlook.office365.com/owa/calendar/abc@example.com/def/calendar.ics"
        )
        .is_ok());
        assert_eq!(
            imap_address("IMAP.Fastmail.com"),
            Ok(("imap.fastmail.com".to_string(), 993))
        );
        assert_eq!(
            imap_address("127.0.0.1:1143"),
            Ok(("127.0.0.1".to_string(), 1143))
        );
        assert!(imap_address("imap.example.com:x").is_err());
        assert!(imap_address("-oProxy").is_err());
        assert!(loopback_host("127.0.0.1") && !loopback_host("imap.example.com"));
    }

    #[test]
    fn the_test_button_says_what_it_found() {
        let lines = test_lines(
            &Got::Read(Found::Known(vec![Event {
                title: "Standup".into(),
                start: NaiveTime::from_hms_opt(9, 30, 0),
                end: None,
                location: None,
            }])),
            &Got::Failed("imap.example.com could not be found".into()),
        );
        assert_eq!(
            lines,
            [
                "Calendar: works, 1 today, the first at 9:30 AM.",
                "Mail: could not be read: imap.example.com could not be found.",
            ]
        );
        let lines = test_lines(
            &Got::Missing(SETUP_HINT.into()),
            &Got::Read(Found::Known(Mail {
                unread: 2,
                more: false,
                top: vec![("Dana Smith <d@example.com>".into(), "Hi".into())],
            })),
        );
        assert!(lines[0].starts_with("Calendar: not set up (pick where"));
        assert_eq!(lines[1], "Mail: works, 2 unread, the newest from Dana.");
    }

    #[test]
    fn senders_are_named_as_people_say_them() {
        assert_eq!(sender_name("Dana Smith <dana@example.com>"), "Dana");
        assert_eq!(sender_name("\"Dana Smith\" <dana@example.com>"), "Dana");
        assert_eq!(sender_name("dana@example.com"), "dana");
        assert_eq!(
            sender_name("The New York Times <nyt@example.com>"),
            "The New York Times"
        );
        assert_eq!(sender_name("GitHub <noreply@github.com>"), "GitHub");
    }

    fn text_result(text: &str) -> Value {
        serde_json::json!({"content": [{"type": "text", "text": text}]})
    }

    #[test]
    fn calendar_tools_answering_json_are_read() {
        let events = r#"{"events": [
            {"summary": "Late one", "start": {"dateTime": "2026-12-10T16:00:00Z"}, "end": {"dateTime": "2026-12-10T17:00:00Z"}},
            {"title": "Standup", "start": "2026-12-10T09:30:00+01:00", "end": "2026-12-10T09:45:00+01:00", "location": "Room 2"},
            {"summary": "Holiday", "start": {"date": "2026-12-10"}, "end": {"date": "2026-12-11"}},
            {"summary": "Gone", "status": "cancelled", "start": {"dateTime": "2026-12-10T10:00:00Z"}},
            {"start": {"dateTime": "2026-12-09T22:00:00Z"}, "end": {"dateTime": "2026-12-10T10:00:00Z"}},
            {"title": "Tomorrow", "start": "2026-12-11T09:00"},
            {"title": "Yesterday", "start": "2026-12-09", "end": "2026-12-10"}
        ]}"#;
        let zone = FixedOffset::east_opt(3600).unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        let Found::Known(events) = calendar_answer(&text_result(events), day, &zone).unwrap()
        else {
            panic!("recognized");
        };
        let titles: Vec<&str> = events.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["Holiday", "(no title)", "Standup", "Late one"]);
        assert_eq!(events[2].start, NaiveTime::from_hms_opt(9, 30, 0));
        assert_eq!(events[3].start, NaiveTime::from_hms_opt(17, 0, 0));
        assert_eq!(events[2].location.as_deref(), Some("Room 2"));

        // The same from structuredContent, as a bare list, and none at all.
        let structured = serde_json::json!({
            "content": [{"type": "text", "text": "1 event"}],
            "structuredContent": [{"name": "Dentist", "startTime": "2026-12-10 15:00"}]
        });
        let found = calendar_answer(&structured, day, &zone).unwrap();
        assert!(
            matches!(&found, Found::Known(e) if e[0].title == "Dentist"),
            "{found:?}"
        );
        let empty = calendar_answer(&text_result(r#"{"events": []}"#), day, &zone).unwrap();
        assert_eq!(empty, Found::Known(vec![]));
    }

    #[test]
    fn calendar_events_with_bare_times_become_lines() {
        let zone = FixedOffset::east_opt(0).unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        let said =
            r#"[{"title": "Stand-up", "start": "09:30"}, {"title": "Dentist", "start": "15:00"}]"#;
        let found = calendar_answer(&text_result(said), day, &zone).unwrap();
        let Found::Known(events) = &found else {
            panic!("recognized: {found:?}");
        };
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].start, NaiveTime::from_hms_opt(9, 30, 0));
        assert_eq!(events[1].start, NaiveTime::from_hms_opt(15, 0, 0));

        let mut gathered = Gathered::nothing();
        gathered.calendar = Got::Read(found);
        let brief = compose(&gathered, at("2026-12-10", "08:00"));
        assert!(!brief.sheet.contains("```"), "{}", brief.sheet);
        assert!(!brief.sheet.contains("\"title\""), "{}", brief.sheet);
        assert!(brief.sheet.contains("Stand-up"), "{}", brief.sheet);
        assert!(brief.sheet.contains("Dentist"), "{}", brief.sheet);
        assert!(!brief.spoken.contains("on the sheet"), "{}", brief.spoken);
        assert!(brief.spoken.contains("Two meetings"), "{}", brief.spoken);

        // Other ways to write the time, and Google's nested start.
        let said = r#"{"items": [
            {"summary": "Lunch", "time": "12:15 PM", "end": "1pm"},
            {"subject": "Call", "when": "4:05pm"},
            {"name": "Review", "start": {"dateTime": "2026-12-10T10:00:00Z"}},
            {"title": "Gym", "begin": "07:00:00"}
        ]}"#;
        let Found::Known(events) = calendar_answer(&text_result(said), day, &zone).unwrap() else {
            panic!("recognized");
        };
        let lines: Vec<(&str, Option<NaiveTime>)> =
            events.iter().map(|e| (e.title.as_str(), e.start)).collect();
        assert_eq!(
            lines,
            [
                ("Gym", NaiveTime::from_hms_opt(7, 0, 0)),
                ("Review", NaiveTime::from_hms_opt(10, 0, 0)),
                ("Lunch", NaiveTime::from_hms_opt(12, 15, 0)),
                ("Call", NaiveTime::from_hms_opt(16, 5, 0)),
            ]
        );
        assert_eq!(events[2].end, NaiveTime::from_hms_opt(13, 0, 0));
        assert_eq!(time_of_day("noon"), None);
        assert_eq!(time_of_day("25:00"), None);
    }

    #[test]
    fn calendar_tools_answering_text_go_to_the_sheet_as_text() {
        let zone = FixedOffset::east_opt(0).unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        let said = "Today:\n\n\n\n09:30 Standup\u{7} [click](javascript:alert(1))\n\
                    ``` see https://meet.example.com/abc. and http://plain.example\n";
        let found = calendar_answer(&text_result(said), day, &zone).unwrap();
        let Found::Text(text) = &found else {
            panic!("text");
        };
        assert_eq!(
            text,
            "Today:\n\n09:30 Standup [click](javascript:alert(1))\n\
             ``` see https://meet.example.com/abc. and http://plain.example"
        );
        // JSON without events is text too.
        let other = calendar_answer(&text_result(r#"{"note": "busy"}"#), day, &zone).unwrap();
        assert!(matches!(other, Found::Text(t) if t.contains("busy")));

        let mut gathered = Gathered::nothing();
        gathered.calendar = Got::Read(found);
        let brief = compose(&gathered, at("2026-12-10", "08:00"));
        assert_eq!(brief.spoken, "Morning. Your calendar is on the sheet.");
        // Plain text in a block: its brackets make no link, its backquotes
        // cannot close the block, and only the https address is offered,
        // shown as itself.
        assert!(brief.sheet.contains("```\nToday:"), "{}", brief.sheet);
        assert!(brief.sheet.contains("''' see"), "{}", brief.sheet);
        assert_eq!(brief.sheet.matches("```").count(), 2, "one block, whole");
        let block = brief.sheet.split("```").nth(1).unwrap();
        assert!(block.contains("[click](javascript:alert(1))"));
        assert!(brief
            .sheet
            .contains("- [https://meet.example.com/abc](https://meet.example.com/abc)"));
        assert!(!brief.sheet.contains("](http://plain"));

        gathered.mail = Got::Read(Found::Text("3 new".into()));
        let brief = compose(&gathered, at("2026-12-10", "08:00"));
        assert_eq!(
            brief.spoken,
            "Morning. Your calendar and mail are on the sheet."
        );
    }

    #[test]
    fn long_tool_text_is_capped() {
        let long = "line\n".repeat(100);
        let text = tool_text(&long);
        assert_eq!(text.lines().count(), MAX_TEXT_LINES + 1);
        assert!(text.ends_with('…'));
        let wide = "x".repeat(MAX_TEXT + 10);
        assert_eq!(tool_text(&wide), "…");
    }

    #[test]
    fn a_tool_that_says_it_failed_is_a_failure() {
        let result = serde_json::json!({
            "content": [{"type": "text", "text": "\nnot signed in\nmore"}],
            "isError": true
        });
        assert_eq!(
            mail_answer(&result),
            Err("the tool answered with an error: not signed in".to_string())
        );
    }

    #[test]
    fn mail_tools_answering_json_are_read() {
        let result = text_result(
            r#"{"messages": [
                {"from": {"name": "Dana", "address": "dana@example.com"}, "subject": "Lunch?"},
                {"from": "b@example.com", "subject": "Two"},
                {"from": "old@example.com", "subject": "Seen", "isRead": true}
            ], "unreadCount": 7}"#,
        );
        let Found::Known(mail) = mail_answer(&result).unwrap() else {
            panic!("recognized");
        };
        assert_eq!((mail.unread, mail.more), (7, false));
        assert_eq!(
            mail.top[0],
            ("Dana <dana@example.com>".into(), "Lunch?".into())
        );
        assert_eq!(mail.top.len(), 2, "read mail is left out");

        let graph = serde_json::json!({"structuredContent": {"value": [
            {"sender": {"emailAddress": {"name": "Kim Lee", "address": "k@x.com"}}, "subject": "Hi"}
        ]}});
        let Found::Known(mail) = mail_answer(&graph).unwrap() else {
            panic!("recognized");
        };
        assert_eq!(
            (mail.unread, mail.top[0].0.as_str()),
            (1, "Kim Lee <k@x.com>")
        );
        assert_eq!(
            mail_answer(&text_result(r#"{"unread": 4}"#)).unwrap(),
            Found::Known(Mail {
                unread: 4,
                more: false,
                top: vec![]
            })
        );
        assert_eq!(
            mail_answer(&text_result("You have 4 unread messages.")).unwrap(),
            Found::Text("You have 4 unread messages.".into())
        );
    }

    #[test]
    fn the_activity_says_what_was_read_and_where_it_went() {
        let mut gathered = sample();
        let entries = activity_entries(&gathered, false);
        assert_eq!(entries.len(), 3);
        assert_eq!(
            entries[0].target.as_deref(),
            Some("calendar, weather, reminders, mail")
        );
        assert_eq!(entries[0].reach, Reach::ThisComputer);
        assert_eq!(entries[1].target.as_deref(), Some("mcp_mail_list_unread"));
        assert!(entries[1]
            .what
            .contains("through a program on this computer"));
        assert_eq!(entries[1].reach, Reach::ThisComputer);
        assert_eq!(entries[2].target.as_deref(), Some("open-meteo.com"));
        assert_eq!(entries[2].reach, Reach::Cloud);
        gathered.weather = Got::Missing("no place".into());
        gathered.called.clear();
        let entries = activity_entries(&gathered, true);
        assert_eq!(entries.len(), 1, "no place, nothing sent");
        assert_eq!(entries[0].allowed_by, AllowedBy::YouAsked);
    }

    #[test]
    fn tool_settings_are_checked() {
        let mut config = BriefConfig {
            calendar_tool: "mcp_cal_today".into(),
            mail_arguments: r#"{"folder": "INBOX"}"#.into(),
            ..BriefConfig::default()
        };
        assert_eq!(config.validate(), Ok(()));
        config.mail_tool = "rm -rf".into();
        assert!(config.validate().is_err());
        config.mail_tool = String::new();
        config.calendar_arguments = "[1]".into();
        assert!(config.validate().is_err());
        assert_eq!(fixed_arguments(" ").unwrap().len(), 0);
    }

    #[test]
    fn open_meteo_answers_are_read() {
        let answer = serde_json::json!({
            "current": {"temperature_2m": 11.6, "weather_code": 3},
            "daily": {"weather_code": [61], "temperature_2m_max": [14.2],
                      "temperature_2m_min": [8.0], "precipitation_probability_max": [80]}
        });
        let weather = parse_weather(&answer, "Lisbon").unwrap();
        assert_eq!(weather.code_day, Some(61));
        assert_eq!(weather.rain_chance, Some(80));
        assert!(parse_weather(&serde_json::json!({}), "x").is_err());
        assert_eq!(coordinates("38.72, -9.14"), Some((38.72, -9.14)));
        assert_eq!(coordinates("Lisbon, Portugal"), None);
        assert_eq!(search_name("Lisbon, Portugal"), "Lisbon");
    }

    #[test]
    fn reminders_due_today_are_picked() {
        let reminder = |id, text: &str| reminders::Reminder {
            id,
            due: 0,
            text: text.into(),
            kind: reminders::Kind::Reminder,
            repeat: None,
        };
        let (a, b, c) = (reminder(1, "a"), reminder(2, "b"), reminder(3, "c"));
        let day = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        let due = due_on(
            day,
            &[
                (at("2026-12-10", "15:00"), &a),
                (at("2026-12-11", "09:00"), &b),
                (at("2026-12-10", "07:00"), &c),
            ],
        );
        let texts: Vec<&str> = due.iter().map(|d| d.text.as_str()).collect();
        assert_eq!(texts, ["c", "a"]);
    }

    #[test]
    fn the_state_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(BriefState::load(dir.path()), BriefState::default());
        let mut state = BriefState {
            last: NaiveDate::from_ymd_opt(2026, 12, 10),
            ..BriefState::default()
        };
        state.hinted.insert("calendar".into());
        state.save(dir.path()).unwrap();
        assert_eq!(BriefState::load(dir.path()), state);
    }
}
