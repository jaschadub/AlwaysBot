//! Do-not-disturb: a manual switch with an optional end time, plus daily
//! quiet hours.

use std::fs;
use std::path::Path;

use chrono::{DateTime, Local, NaiveTime, Utc};
use serde::{Deserialize, Serialize};

/// A daily period, in local time, written as `HH:MM`. A period whose end is
/// earlier than its start runs past midnight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuietHours {
    pub start: String,
    pub end: String,
}

fn parse_time(text: &str) -> Result<NaiveTime, String> {
    NaiveTime::parse_from_str(text, "%H:%M")
        .map_err(|_| format!("'{text}' is not a time of day, expected HH:MM"))
}

impl QuietHours {
    pub fn validate(&self) -> Result<(), String> {
        let start = parse_time(&self.start)?;
        let end = parse_time(&self.end)?;
        if start == end {
            return Err(format!(
                "quiet hours {}-{} have no length",
                self.start, self.end
            ));
        }
        Ok(())
    }

    /// Whether `now` (local time of day) falls in the period. Invalid periods
    /// never match.
    pub fn contains(&self, now: NaiveTime) -> bool {
        let (Ok(start), Ok(end)) = (parse_time(&self.start), parse_time(&self.end)) else {
            return false;
        };
        if start < end {
            now >= start && now < end
        } else {
            now >= start || now < end
        }
    }
}

/// The manual do-not-disturb switch, kept on disk so the tray, the command
/// line and the voice loop all see the same value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DndSwitch {
    /// Whether the user switched do-not-disturb on.
    pub on: bool,
    /// When a timed do-not-disturb ends. `None` means until switched off.
    pub until: Option<DateTime<Utc>>,
}

/// Why do-not-disturb is active.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DndReason {
    /// Switched on by hand, optionally until a time.
    Manual { until: Option<DateTime<Utc>> },
    /// Inside configured quiet hours.
    QuietHours(QuietHours),
}

impl DndSwitch {
    pub fn on(until: Option<DateTime<Utc>>) -> Self {
        Self { on: true, until }
    }

    pub fn off() -> Self {
        Self::default()
    }

    /// Loads the switch. A missing or unreadable file means "off": a broken
    /// state file must never silence the bot for good.
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::private::write(path, text)
    }

    fn manual_active(&self, now: DateTime<Utc>) -> bool {
        self.on && self.until.is_none_or(|until| now < until)
    }
}

/// Decides whether do-not-disturb is active and why. The manual switch wins
/// over quiet hours.
pub fn active_reason(
    switch: &DndSwitch,
    quiet_hours: &[QuietHours],
    now: DateTime<Utc>,
    local_time: NaiveTime,
) -> Option<DndReason> {
    if switch.manual_active(now) {
        return Some(DndReason::Manual {
            until: switch.until,
        });
    }
    quiet_hours
        .iter()
        .find(|hours| hours.contains(local_time))
        .cloned()
        .map(DndReason::QuietHours)
}

impl DndReason {
    /// The reason in a few words, such as "until 14:30".
    pub fn short(&self) -> String {
        match self {
            DndReason::Manual { until: None } => "until you turn it off".to_string(),
            DndReason::Manual { until: Some(until) } => {
                format!("until {}", crate::hours::time(&until.with_timezone(&Local)))
            }
            DndReason::QuietHours(hours) => {
                let shown = |text: &str| {
                    parse_time(text)
                        .map(|time| crate::hours::time(&time))
                        .unwrap_or_else(|_| text.to_string())
                };
                format!("quiet hours {}-{}", shown(&hours.start), shown(&hours.end))
            }
        }
    }
}

/// Why do-not-disturb is active at this moment, reading the switch at `path`.
pub fn reason_now(path: &Path, quiet_hours: &[QuietHours]) -> Option<DndReason> {
    let now = Local::now();
    active_reason(
        &DndSwitch::load(path),
        quiet_hours,
        now.with_timezone(&Utc),
        now.time(),
    )
}

/// Flips the manual switch at `path`. Quiet hours are not affected.
pub fn toggle(path: &Path) -> std::io::Result<()> {
    if reason_now(path, &[]).is_some() {
        DndSwitch::off().save(path)
    } else {
        DndSwitch::on(None).save(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    fn hours(start: &str, end: &str) -> QuietHours {
        QuietHours {
            start: start.to_string(),
            end: end.to_string(),
        }
    }

    fn at(text: &str) -> NaiveTime {
        parse_time(text).unwrap()
    }

    #[test]
    fn quiet_hours_within_a_day() {
        let h = hours("13:00", "14:30");
        assert!(h.contains(at("13:00")));
        assert!(h.contains(at("14:29")));
        assert!(!h.contains(at("14:30")));
        assert!(!h.contains(at("09:00")));
    }

    #[test]
    fn quiet_hours_across_midnight() {
        let h = hours("22:00", "07:00");
        assert!(h.contains(at("23:30")));
        assert!(h.contains(at("03:00")));
        assert!(!h.contains(at("07:00")));
        assert!(!h.contains(at("12:00")));
    }

    #[test]
    fn validates_times() {
        assert!(hours("22:00", "07:00").validate().is_ok());
        assert!(hours("25:00", "07:00").validate().is_err());
        assert!(hours("08:00", "08:00").validate().is_err());
        assert!(!hours("soon", "later").contains(at("12:00")));
    }

    #[test]
    fn timed_switch_expires() {
        let now = Utc::now();
        let switch = DndSwitch::on(Some(now + Duration::minutes(30)));
        assert!(active_reason(&switch, &[], now, at("12:00")).is_some());
        let later = now + Duration::minutes(31);
        assert_eq!(active_reason(&switch, &[], later, at("12:00")), None);
    }

    #[test]
    fn manual_switch_wins_over_quiet_hours() {
        let now = Utc::now();
        let quiet = [hours("22:00", "07:00")];
        assert_eq!(
            active_reason(&DndSwitch::on(None), &quiet, now, at("23:00")),
            Some(DndReason::Manual { until: None })
        );
        assert_eq!(
            active_reason(&DndSwitch::off(), &quiet, now, at("23:00")),
            Some(DndReason::QuietHours(quiet[0].clone()))
        );
        assert_eq!(
            active_reason(&DndSwitch::off(), &quiet, now, at("12:00")),
            None
        );
    }

    #[test]
    fn switch_survives_a_round_trip_and_bad_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state").join("dnd.json");
        assert_eq!(DndSwitch::load(&path), DndSwitch::off());
        let switch = DndSwitch::on(None);
        switch.save(&path).unwrap();
        assert_eq!(DndSwitch::load(&path), switch);
        fs::write(&path, "not json").unwrap();
        assert_eq!(DndSwitch::load(&path), DndSwitch::off());
    }
}
