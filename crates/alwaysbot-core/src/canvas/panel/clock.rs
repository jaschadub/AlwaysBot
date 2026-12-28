//! The world clock: the user's own time and that of the cities they pick,
//! each with its day, and when all of them are at work at once.

use std::str::FromStr;

use chrono::{DateTime, Datelike, Duration, FixedOffset, Local, Offset, Timelike, Weekday};
pub use chrono_tz::Tz;

use super::{Block, Card};

pub const MAX_CITIES: usize = 8;
/// Usual hours at work, from and to.
const WORK: (u32, u32) = (9, 17);

/// Cities whose time zone is called after another one.
const CITIES: &[(&str, &str)] = &[
    ("san francisco", "America/Los_Angeles"),
    ("sf", "America/Los_Angeles"),
    ("la", "America/Los_Angeles"),
    ("seattle", "America/Los_Angeles"),
    ("san diego", "America/Los_Angeles"),
    ("las vegas", "America/Los_Angeles"),
    ("austin", "America/Chicago"),
    ("dallas", "America/Chicago"),
    ("houston", "America/Chicago"),
    ("nyc", "America/New_York"),
    ("boston", "America/New_York"),
    ("miami", "America/New_York"),
    ("atlanta", "America/New_York"),
    ("washington", "America/New_York"),
    ("montreal", "America/Toronto"),
    ("rio de janeiro", "America/Sao_Paulo"),
    ("rio", "America/Sao_Paulo"),
    ("munich", "Europe/Berlin"),
    ("hamburg", "Europe/Berlin"),
    ("frankfurt", "Europe/Berlin"),
    ("cologne", "Europe/Berlin"),
    ("milan", "Europe/Rome"),
    ("barcelona", "Europe/Madrid"),
    ("geneva", "Europe/Zurich"),
    ("edinburgh", "Europe/London"),
    ("manchester", "Europe/London"),
    ("mumbai", "Asia/Kolkata"),
    ("delhi", "Asia/Kolkata"),
    ("new delhi", "Asia/Kolkata"),
    ("bangalore", "Asia/Kolkata"),
    ("bengaluru", "Asia/Kolkata"),
    ("chennai", "Asia/Kolkata"),
    ("beijing", "Asia/Shanghai"),
    ("shenzhen", "Asia/Shanghai"),
    ("osaka", "Asia/Tokyo"),
    ("kyoto", "Asia/Tokyo"),
    ("hanoi", "Asia/Ho_Chi_Minh"),
    ("abu dhabi", "Asia/Dubai"),
    ("tel aviv", "Asia/Jerusalem"),
    ("cape town", "Africa/Johannesburg"),
    ("canberra", "Australia/Sydney"),
    ("wellington", "Pacific/Auckland"),
    ("utc", "UTC"),
    ("gmt", "UTC"),
];

/// The time zone of a city many zones are called after, without asking
/// anyone. Smaller ones need a look at a map.
pub fn zone(city: &str) -> Option<Tz> {
    let wanted = city.trim().to_lowercase();
    // "Lisbon, Portugal" is Lisbon; "Portland, Maine" is not the zone of
    // another Portland, but none is called so.
    let name = wanted.split(',').next().unwrap_or_default().trim();
    if let Some((_, zone)) = CITIES.iter().find(|(known, _)| *known == name) {
        return Tz::from_str(zone).ok();
    }
    chrono_tz::TZ_VARIANTS.iter().copied().find(|zone| {
        let whole = zone.name();
        let last = whole.rsplit('/').next().unwrap_or_default();
        whole.contains('/')
            && !whole.starts_with("Etc/")
            && last.replace('_', " ").to_lowercase() == name
    })
}

/// A city with its zone, or why there is none.
pub type City = (String, Result<Tz, String>);

/// The card at `now` for `cities`.
pub fn card(cities: &[City], now: DateTime<Local>) -> Card {
    let here = now.fixed_offset();
    let mut blocks = vec![Block::Zone {
        key: "here".to_string(),
        name: "Here".to_string(),
        time: crate::hours::time(&here),
        detail: here.format("%A").to_string(),
        ahead: 0,
        working: at_work(here),
        here: true,
    }];
    let mut there: Vec<DateTime<FixedOffset>> = Vec::new();
    for (name, zone) in cities {
        let zone = match zone {
            Ok(zone) => zone,
            Err(why) => {
                blocks.push(Block::Note {
                    text: format!("{name}: {why}"),
                });
                continue;
            }
        };
        let offset = now.with_timezone(zone).offset().fix();
        let time = now.with_timezone(&offset);
        let ahead = i64::from(offset.local_minus_utc() - here.offset().local_minus_utc()) / 60;
        blocks.push(Block::Zone {
            key: name.clone(),
            name: name.clone(),
            time: crate::hours::time(&time),
            detail: apart(ahead, time, here),
            ahead,
            working: at_work(time),
            here: false,
        });
        there.push(time);
    }
    if !there.is_empty() {
        blocks.push(Block::Note {
            text: together(here, &there),
        });
    }
    if cities.len() < MAX_CITIES {
        blocks.push(Block::Entry {
            key: "add".to_string(),
            hint: "Add a city".to_string(),
            button: "Add".to_string(),
        });
    }
    Card::new(blocks)
}

fn at_work(time: DateTime<FixedOffset>) -> bool {
    let weekend = matches!(time.weekday(), Weekday::Sat | Weekday::Sun);
    !weekend && (WORK.0..WORK.1).contains(&time.hour())
}

/// "9 h ahead, tomorrow".
fn apart(ahead: i64, time: DateTime<FixedOffset>, here: DateTime<FixedOffset>) -> String {
    let (hours, minutes) = (ahead.abs() / 60, ahead.abs() % 60);
    let far = match (hours, minutes) {
        (0, 0) => "same time".to_string(),
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    };
    let way = match ahead.signum() {
        1 => " ahead",
        -1 => " behind",
        _ => "",
    };
    let day = match (time.date_naive() - here.date_naive()).num_days() {
        1 => ", tomorrow",
        -1 => ", yesterday",
        _ => "",
    };
    format!("{far}{way}{day}")
}

/// The hours of the user's next days in which it is a working hour for
/// everybody, in quarters of an hour.
fn together(here: DateTime<FixedOffset>, there: &[DateTime<FixedOffset>]) -> String {
    let past = i64::from(here.minute() % 15) * 60 + i64::from(here.second());
    let start = here - Duration::seconds(past);
    let all = |step: i64| {
        let later = Duration::minutes(15 * step);
        at_work(start + later)
            && there
                .iter()
                .all(|time| at_work(*time - Duration::seconds(past) + later))
    };
    const WEEK: i64 = 7 * 24 * 4;
    let Some(first) = (0..WEEK).find(|step| all(*step)) else {
        return "There is no hour when everyone is at work (9 to 5).".to_string();
    };
    let last = (first..).find(|step| !all(*step)).unwrap_or(first);
    let at = |step: i64| start + Duration::minutes(15 * step);
    let day = match (at(first).date_naive() - here.date_naive()).num_days() {
        0 => "today".to_string(),
        1 => "tomorrow".to_string(),
        _ => at(first).format("on %A").to_string(),
    };
    let until = crate::hours::time(&at(last));
    match first {
        0 => format!("Everyone is at work now, until {until} your time."),
        _ => format!(
            "Everyone is at work {day} from {} to {until} your time.",
            crate::hours::time(&at(first))
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(offset: i32, day: u32, hour: u32, minute: u32) -> DateTime<FixedOffset> {
        FixedOffset::east_opt(offset * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, 12, day, hour, minute, 0)
            .unwrap()
    }

    #[test]
    fn cities_have_their_zone() {
        for (city, name) in [
            ("Lisbon", "Europe/Lisbon"),
            ("new york", "America/New_York"),
            ("San Francisco", "America/Los_Angeles"),
            ("Tokyo, Japan", "Asia/Tokyo"),
        ] {
            assert_eq!(zone(city).map(|z| z.name()), Some(name), "{city}");
        }
        assert_eq!(zone("Pasadena"), None);
        assert!(CITIES.iter().all(|(_, zone)| Tz::from_str(zone).is_ok()));
    }

    #[test]
    fn days_and_distance_are_said() {
        let here = at(-8, 28, 16, 0);
        assert_eq!(
            apart(17 * 60, at(9, 29, 9, 0), here),
            "17 h ahead, tomorrow"
        );
        assert_eq!(
            apart(810, at(5, 29, 5, 30), here),
            "13 h 30 min ahead, tomorrow"
        );
        assert_eq!(apart(0, here, here), "same time");
        assert_eq!(apart(-120, at(-10, 28, 14, 0), here), "2 h behind");
    }

    #[test]
    fn the_hours_everyone_works_are_found() {
        // Monday, December 28.
        let here = at(-5, 28, 8, 7);
        let london = here.with_timezone(&FixedOffset::east_opt(0).unwrap());
        let said = together(here, &[london]);
        assert!(said.contains("today from"), "{said}");
        assert!(
            said.contains(&crate::hours::time(&at(-5, 28, 9, 0))),
            "{said}"
        );
        assert!(
            said.contains(&crate::hours::time(&at(-5, 28, 12, 0))),
            "{said}"
        );
        let tokyo = here.with_timezone(&FixedOffset::east_opt(9 * 3600).unwrap());
        assert!(together(here, &[tokyo]).contains("no hour"));
        let friday_night = at(-5, 25, 20, 0);
        assert!(together(friday_night, &[]).contains("on Monday"));
        assert!(together(at(-5, 28, 10, 0), &[]).contains("now, until"));
    }

    #[test]
    fn the_card_is_whole() {
        let cities = [
            ("Tokyo".to_string(), Ok(chrono_tz::Asia::Tokyo)),
            ("Nowhere".to_string(), Err("not found".to_string())),
        ];
        let card = card(&cities, Local::now());
        assert_eq!(card.check(), Ok(()));
        let zones = card
            .blocks
            .iter()
            .filter(|b| matches!(b, Block::Zone { .. }));
        assert_eq!(zones.count(), 2);
        assert!(card.lines().join("\n").contains("Nowhere: not found"));
    }
}
