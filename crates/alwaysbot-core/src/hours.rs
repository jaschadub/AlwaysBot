//! One rule for how clock times are written: 12-hour ("3:40 PM") or
//! 24-hour ("15:40"), everywhere a time is shown or said: answer cards,
//! chat, the brief, reminders, quiet hours and the bot's own instructions.
//!
//! Chosen in the settings (`bot.clock`), or worked out on this computer from
//! what the user already set: the desktop's own clock setting (GNOME's
//! `clock-format`, when it was changed), then the region in the system's
//! time locale (`LC_ALL`/`LC_TIME`), then the time zone, then `LANG`.

use std::fmt;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

use chrono::Timelike;
use serde::{Deserialize, Serialize};

/// `bot.clock` in the configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ClockChoice {
    /// Worked out from this computer's settings.
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "12h")]
    H12,
    #[serde(rename = "24h")]
    H24,
}

impl ClockChoice {
    pub const ALL: [ClockChoice; 3] = [Self::Auto, Self::H12, Self::H24];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::H12 => "12h",
            Self::H24 => "24h",
        }
    }

    /// Accepts the names above and a few everyday ones ("12", "am/pm").
    pub fn parse(text: &str) -> Option<Self> {
        match text
            .trim()
            .to_ascii_lowercase()
            .replace([' ', '-'], "")
            .as_str()
        {
            "auto" | "automatic" | "system" | "" => Some(Self::Auto),
            "12h" | "12" | "12hour" | "ampm" | "am/pm" => Some(Self::H12),
            "24h" | "24" | "24hour" => Some(Self::H24),
            _ => None,
        }
    }
}

/// How clock times are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hours {
    /// "3:40 PM"
    Twelve,
    /// "15:40"
    TwentyFour,
}

impl Hours {
    /// `time` as hours and minutes, such as "3:40 PM" or "15:40".
    pub fn time<T: Timelike>(self, time: &T) -> String {
        hm(self, time.hour(), time.minute())
    }

    /// The strftime pattern for hours and minutes, for building longer
    /// patterns such as "%a %-d %b, " + this.
    pub fn pattern(self) -> &'static str {
        match self {
            Self::Twelve => "%-I:%M %p",
            Self::TwentyFour => "%H:%M",
        }
    }

    /// `time` the way it is said: "3 PM", "3:30 PM", "9 AM" or "15:00",
    /// "15:30".
    pub fn spoken<T: Timelike>(self, time: &T) -> String {
        match self {
            Self::Twelve if time.minute() == 0 => {
                let (hour, half) = twelve(time.hour());
                format!("{hour} {half}")
            }
            _ => self.time(time),
        }
    }

    /// A few words for the settings window.
    pub fn label(self) -> &'static str {
        match self {
            Self::Twelve => "12-hour (3:40 PM)",
            Self::TwentyFour => "24-hour (15:40)",
        }
    }

    /// One line that tells the bot how to write times.
    pub fn note(self) -> &'static str {
        match self {
            Self::Twelve => {
                "Write clock times on the 12-hour clock with AM or PM, like 3:40 PM, \
                 also on cards and in reminders; never 15:40."
            }
            Self::TwentyFour => {
                "Write clock times on the 24-hour clock, like 15:40 or 09:05, also on \
                 cards and in reminders; never AM or PM."
            }
        }
    }
}

fn twelve(hour: u32) -> (u32, &'static str) {
    let half = if hour < 12 { "AM" } else { "PM" };
    let hour = match hour % 12 {
        0 => 12,
        other => other,
    };
    (hour, half)
}

fn hm(hours: Hours, hour: u32, minute: u32) -> String {
    match hours {
        Hours::Twelve => {
            let (hour, half) = twelve(hour);
            format!("{hour}:{minute:02} {half}")
        }
        Hours::TwentyFour => format!("{hour:02}:{minute:02}"),
    }
}

/// Why the clock is what it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Setting,
    Desktop,
    Locale,
    TimeZone,
    Default,
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Setting => "chosen in the settings",
            Self::Desktop => "from the desktop's clock setting",
            Self::Locale => "from this computer's region setting",
            Self::TimeZone => "from this computer's time zone",
            Self::Default => "nothing else to go by",
        })
    }
}

/// What the system says, read once: see [`Hints::from_system`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hints {
    /// GNOME's `clock-format` ("12h" or "24h"), only when someone changed it.
    pub desktop: Option<String>,
    /// `LC_ALL` or `LC_TIME`, set on purpose.
    pub time_locale: Option<String>,
    /// `LANG`, often left at a default such as en_US wherever one lives,
    /// so it counts after the time zone.
    pub lang: Option<String>,
    /// Such as `America/Chicago`.
    pub zone: Option<String>,
}

impl Hints {
    pub fn from_system() -> Self {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        Self {
            desktop: desktop_clock(),
            time_locale: var("LC_ALL").or_else(|| var("LC_TIME")),
            lang: var("LANG"),
            zone: crate::clock::zone_name(),
        }
    }
}

/// GNOME's clock setting, read with `dconf` so an unchanged default (which
/// says "24h" wherever one lives) tells nothing.
fn desktop_clock() -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let out = std::process::Command::new("dconf")
        .args(["read", "/org/gnome/desktop/interface/clock-format"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let text = text.trim().trim_matches('\'');
    matches!(text, "12h" | "24h").then(|| text.to_string())
}

/// The clock for `choice`, and why.
pub fn resolve(choice: ClockChoice, hints: &Hints) -> (Hours, Source) {
    match choice {
        ClockChoice::H12 => return (Hours::Twelve, Source::Setting),
        ClockChoice::H24 => return (Hours::TwentyFour, Source::Setting),
        ClockChoice::Auto => {}
    }
    match hints.desktop.as_deref() {
        Some("12h") => return (Hours::Twelve, Source::Desktop),
        Some("24h") => return (Hours::TwentyFour, Source::Desktop),
        _ => {}
    }
    if let Some(hours) = hints.time_locale.as_deref().and_then(from_locale) {
        return (hours, Source::Locale);
    }
    if let Some(hours) = hints.zone.as_deref().and_then(from_zone) {
        return (hours, Source::TimeZone);
    }
    if let Some(hours) = hints.lang.as_deref().and_then(from_locale) {
        return (hours, Source::Locale);
    }
    (Hours::TwentyFour, Source::Default)
}

/// Places where people write the time on the 12-hour clock day to day.
const TWELVE_HOUR_REGIONS: [&str; 10] =
    ["US", "CA", "AU", "NZ", "IN", "PH", "PK", "BD", "EG", "SA"];

/// The clock for a locale such as `en_US.UTF-8`. `C` and `POSIX` tell
/// nothing. French in Canada uses the 24-hour clock.
pub fn from_locale(locale: &str) -> Option<Hours> {
    let base = locale.split(['.', '@']).next()?;
    let (language, territory) = base.split_once('_')?;
    let territory = territory.trim().to_ascii_uppercase();
    if territory.len() != 2 || !territory.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let twelve = TWELVE_HOUR_REGIONS.contains(&territory.as_str())
        && !(territory == "CA" && language.eq_ignore_ascii_case("fr"));
    Some(if twelve {
        Hours::Twelve
    } else {
        Hours::TwentyFour
    })
}

/// The clock for a time zone such as `America/Chicago`. UTC and zones that
/// say little tell nothing.
pub fn from_zone(zone: &str) -> Option<Hours> {
    let zone = zone.trim();
    if crate::units::from_zone(zone) == Some(crate::units::System::Imperial) {
        return Some(Hours::Twelve);
    }
    const TWELVE: [&str; 21] = [
        "America/Toronto",
        "America/Vancouver",
        "America/Edmonton",
        "America/Winnipeg",
        "America/Regina",
        "America/Halifax",
        "America/St_Johns",
        "America/Moncton",
        "America/Whitehorse",
        "Pacific/Auckland",
        "Asia/Kolkata",
        "Asia/Calcutta",
        "Asia/Manila",
        "Asia/Karachi",
        "Asia/Dhaka",
        "Asia/Riyadh",
        "Africa/Cairo",
        "Canada/Eastern",
        "Canada/Pacific",
        "Canada/Central",
        "Canada/Mountain",
    ];
    if TWELVE.contains(&zone) || zone.starts_with("Australia/") {
        return Some(Hours::Twelve);
    }
    if zone == "UTC" || zone.starts_with("Etc/") {
        return None;
    }
    zone.contains('/').then_some(Hours::TwentyFour)
}

/// The choice from the configuration last loaded in this program (see
/// [`set_choice`]), 0 auto, 1 12h, 2 24h.
static CHOICE: AtomicU8 = AtomicU8::new(0);
static SYSTEM: OnceLock<Hints> = OnceLock::new();

/// Remembers the configuration's `bot.clock`, so every place that shows a
/// time follows it. Loading the configuration calls this.
pub fn set_choice(choice: ClockChoice) {
    let value = match choice {
        ClockChoice::Auto => 0,
        ClockChoice::H12 => 1,
        ClockChoice::H24 => 2,
    };
    CHOICE.store(value, Ordering::Relaxed);
}

fn choice() -> ClockChoice {
    match CHOICE.load(Ordering::Relaxed) {
        1 => ClockChoice::H12,
        2 => ClockChoice::H24,
        _ => ClockChoice::Auto,
    }
}

/// The system's hints, read once per program.
pub fn system_hints() -> &'static Hints {
    // This crate's own tests write times one fixed way on every machine.
    #[cfg(test)]
    return SYSTEM.get_or_init(|| Hints {
        zone: Some("America/New_York".to_string()),
        ..Hints::default()
    });
    #[cfg(not(test))]
    SYSTEM.get_or_init(Hints::from_system)
}

/// How times are written now: the configuration's choice, or what this
/// computer says when it is automatic.
pub fn current() -> Hours {
    resolve(choice(), system_hints()).0
}

/// How times are written for `config`, reading the system when it is set
/// to automatic.
pub fn for_config(config: &crate::config::Config) -> Hours {
    resolve(config.bot.clock, system_hints()).0
}

/// What "Automatic" picks on this computer, and why, for the settings.
pub fn automatic() -> (Hours, Source) {
    resolve(ClockChoice::Auto, system_hints())
}

/// `time` written the current way.
pub fn time<T: Timelike>(time: &T) -> String {
    current().time(time)
}

/// Rewrites clock times in `text`, such as a card a model wrote, to the
/// `hours` way: "15:40" becomes "3:40 PM" and "3:40 pm" becomes "15:40".
/// A bare "3:40" could be either, so it is left as it is, unless `near`
/// (the hour now, for a card showing the time) makes one reading clear.
pub fn rewrite(text: &str, hours: Hours, near: Option<(u32, u32)>) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len() + 4);
    let mut i = 0;
    while i < text.len() {
        if let Some((end, written)) = time_at(text, i, hours, near) {
            out.push_str(&written);
            i = end;
            continue;
        }
        let c = text[i..].chars().next().unwrap_or(' ');
        out.push(c);
        i += c.len_utf8();
        // Skip the rest of a run of digits, so "123:45" is not read as "23:45".
        if c.is_ascii_digit() {
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                out.push(bytes[i] as char);
                i += 1;
            }
        }
    }
    out
}

/// A time starting at byte `at` of `text` (not inside a longer number or
/// word): its end and how it is written the `hours` way.
fn time_at(
    text: &str,
    at: usize,
    hours: Hours,
    near: Option<(u32, u32)>,
) -> Option<(usize, String)> {
    let bytes = text.as_bytes();
    if at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || matches!(bytes[at - 1], b':' | b'.')) {
        return None;
    }
    let digits = bytes[at..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if !(1..=2).contains(&digits) || bytes.get(at + digits) != Some(&b':') {
        return None;
    }
    let minute_at = at + digits + 1;
    let minute_digits = bytes[minute_at..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if minute_digits != 2 {
        return None;
    }
    let hour: u32 = text[at..at + digits].parse().ok()?;
    let minute: u32 = text[minute_at..minute_at + 2].parse().ok()?;
    if minute > 59 {
        return None;
    }
    let mut end = minute_at + 2;
    // Seconds are dropped, as everywhere else.
    if bytes.get(end) == Some(&b':')
        && bytes
            .get(end + 1..end + 3)
            .is_some_and(|s| s.iter().all(u8::is_ascii_digit))
        && bytes.get(end + 3).is_none_or(|b| !b.is_ascii_digit())
    {
        end += 3;
    }
    if bytes
        .get(end)
        .is_some_and(|b| b.is_ascii_digit() || *b == b':')
    {
        return None;
    }
    let (half, half_end) = half_after(text, end);
    let hour24 = match half {
        Some(pm) => {
            if hour == 0 || hour > 12 {
                return None;
            }
            match (hour, pm) {
                (12, false) => 0,
                (12, true) => 12,
                (h, true) => h + 12,
                (h, false) => h,
            }
        }
        None if hour > 23 => return None,
        // "15:40", "00:10" and "09:30" are 24-hour times.
        None if hour > 12 || hour == 0 || digits == 2 && hour < 10 => hour,
        None => near.and_then(|now| closest(hour, minute, now))?,
    };
    let end = if half.is_some() { half_end } else { end };
    Some((end, hm(hours, hour24, minute)))
}

/// AM or PM after a time ("pm", " PM", " p.m."): whether it is PM and
/// where it ends.
fn half_after(text: &str, at: usize) -> (Option<bool>, usize) {
    let rest = &text[at..];
    let trimmed = rest.strip_prefix(' ').unwrap_or(rest);
    let skipped = rest.len() - trimmed.len();
    let lower = trimmed.to_ascii_lowercase();
    for (mark, pm) in [("a.m.", false), ("p.m.", true), ("am", false), ("pm", true)] {
        if let Some(after) = lower.strip_prefix(mark) {
            if after.chars().next().is_none_or(|c| !c.is_alphanumeric()) {
                return (Some(pm), at + skipped + mark.len());
            }
        }
    }
    (None, at)
}

/// For a bare "3:40" on a card showing the time: the reading (3:40 or
/// 15:40) within ninety minutes of `now`, if one is.
fn closest(hour: u32, minute: u32, now: (u32, u32)) -> Option<u32> {
    let now = now.0 * 60 + now.1;
    let gap = |h: u32| {
        let at = h * 60 + minute;
        let d = at.abs_diff(now);
        d.min(24 * 60 - d)
    };
    let morning = hour % 12;
    let evening = morning + 12;
    let pick = if gap(morning) <= gap(evening) {
        morning
    } else {
        evening
    };
    (gap(pick) <= 90).then_some(pick)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveTime;

    fn at(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn writes_both_ways() {
        assert_eq!(Hours::Twelve.time(&at(15, 40)), "3:40 PM");
        assert_eq!(Hours::Twelve.time(&at(0, 5)), "12:05 AM");
        assert_eq!(Hours::Twelve.time(&at(12, 0)), "12:00 PM");
        assert_eq!(Hours::TwentyFour.time(&at(9, 5)), "09:05");
        assert_eq!(Hours::TwentyFour.time(&at(15, 40)), "15:40");
        assert_eq!(Hours::Twelve.spoken(&at(15, 0)), "3 PM");
        assert_eq!(Hours::Twelve.spoken(&at(9, 30)), "9:30 AM");
        assert_eq!(Hours::TwentyFour.spoken(&at(15, 0)), "15:00");
    }

    #[test]
    fn the_pattern_matches_the_writing() {
        for hours in [Hours::Twelve, Hours::TwentyFour] {
            let t = at(15, 40);
            assert_eq!(t.format(hours.pattern()).to_string(), hours.time(&t));
        }
    }

    #[test]
    fn reads_the_choice() {
        assert_eq!(ClockChoice::parse("12h"), Some(ClockChoice::H12));
        assert_eq!(ClockChoice::parse("24-hour"), Some(ClockChoice::H24));
        assert_eq!(ClockChoice::parse(""), Some(ClockChoice::Auto));
        assert_eq!(ClockChoice::parse("36h"), None);
    }

    #[test]
    fn works_it_out_from_the_system() {
        let hints = |desktop: Option<&str>,
                     lc: Option<&str>,
                     lang: Option<&str>,
                     zone: Option<&str>| Hints {
            desktop: desktop.map(str::to_string),
            time_locale: lc.map(str::to_string),
            lang: lang.map(str::to_string),
            zone: zone.map(str::to_string),
        };
        let us = hints(None, None, Some("en_US.UTF-8"), Some("America/Los_Angeles"));
        assert_eq!(
            resolve(ClockChoice::Auto, &us),
            (Hours::Twelve, Source::TimeZone)
        );
        assert_eq!(
            resolve(ClockChoice::H24, &us),
            (Hours::TwentyFour, Source::Setting)
        );
        // en_US left as the default in Berlin: the time zone wins.
        let berlin = hints(None, None, Some("en_US.UTF-8"), Some("Europe/Berlin"));
        assert_eq!(resolve(ClockChoice::Auto, &berlin).0, Hours::TwentyFour);
        // A time locale set on purpose wins over the zone.
        let set = hints(
            None,
            Some("en_GB.UTF-8"),
            Some("en_US.UTF-8"),
            Some("America/Chicago"),
        );
        assert_eq!(
            resolve(ClockChoice::Auto, &set),
            (Hours::TwentyFour, Source::Locale)
        );
        // The desktop's own clock setting wins over all of them.
        let gnome = hints(
            Some("24h"),
            None,
            Some("en_US.UTF-8"),
            Some("America/Chicago"),
        );
        assert_eq!(
            resolve(ClockChoice::Auto, &gnome),
            (Hours::TwentyFour, Source::Desktop)
        );
        // UTC in a container with a C locale: 24-hour.
        let bare = hints(None, Some("C.UTF-8"), None, Some("UTC"));
        assert_eq!(
            resolve(ClockChoice::Auto, &bare),
            (Hours::TwentyFour, Source::Default)
        );
        assert_eq!(from_locale("fr_CA.UTF-8"), Some(Hours::TwentyFour));
        assert_eq!(from_locale("en_CA.UTF-8"), Some(Hours::Twelve));
        assert_eq!(from_zone("Australia/Sydney"), Some(Hours::Twelve));
        assert_eq!(from_zone("America/Mexico_City"), Some(Hours::TwentyFour));
    }

    #[test]
    fn rewrites_times_a_model_wrote() {
        assert_eq!(rewrite("15:40", Hours::Twelve, None), "3:40 PM");
        assert_eq!(rewrite("3:40 pm", Hours::TwentyFour, None), "15:40");
        assert_eq!(rewrite("3:40PM", Hours::Twelve, None), "3:40 PM");
        assert_eq!(rewrite("12:15 a.m.", Hours::TwentyFour, None), "00:15");
        assert_eq!(rewrite("09:30", Hours::Twelve, None), "9:30 AM");
        assert_eq!(rewrite("15:40:12", Hours::Twelve, None), "3:40 PM");
        assert_eq!(
            rewrite("Meeting 14:00 to 15:30 in Lisbon", Hours::Twelve, None),
            "Meeting 2:00 PM to 3:30 PM in Lisbon"
        );
        // A bare 3:40 could be either, unless it is near now.
        assert_eq!(rewrite("3:40", Hours::TwentyFour, None), "3:40");
        assert_eq!(rewrite("3:40", Hours::TwentyFour, Some((15, 38))), "15:40");
        assert_eq!(rewrite("3:40", Hours::Twelve, Some((15, 38))), "3:40 PM");
        assert_eq!(rewrite("11:50", Hours::Twelve, Some((0, 10))), "11:50 PM");
        assert_eq!(rewrite("3:40", Hours::Twelve, Some((9, 0))), "3:40");
        // Not times: scores, versions, long numbers.
        assert_eq!(rewrite("v1.12:30", Hours::Twelve, None), "v1.12:30");
        assert_eq!(rewrite("123:45", Hours::Twelve, None), "123:45");
        assert_eq!(rewrite("1:2", Hours::Twelve, None), "1:2");
        assert_eq!(rewrite("25:00", Hours::Twelve, None), "25:00");
        assert_eq!(rewrite("10:30:00:00", Hours::Twelve, None), "10:30:00:00");
        assert_eq!(rewrite("4:30 amazing", Hours::Twelve, None), "4:30 amazing");
    }
}
