//! The weather card: now, the next 24 hours, the next days and a few
//! details, out of Open-Meteo's answer. Everything is worked out and put
//! in the user's units and clock here; the page only draws it.

use chrono::{NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::alerts::{self, Alert};
use super::feeds::Fetched;
use super::surface::{Slot, MAX_LABEL};
use super::{cut, feeds};
use crate::hours::Hours;
use crate::units::{self, System};

/// What to ask Open-Meteo for, as its `current`, `hourly` and `daily`.
pub const CURRENT: &str = "temperature_2m,weather_code,apparent_temperature,is_day,\
    relative_humidity_2m,dew_point_2m,precipitation,wind_speed_10m,wind_gusts_10m,\
    wind_direction_10m,pressure_msl,visibility";
pub const HOURLY: &str = "temperature_2m,weather_code,is_day,precipitation_probability,\
    precipitation,wind_gusts_10m,pressure_msl";
pub const DAILY: &str = "weather_code,temperature_2m_max,temperature_2m_min,\
    precipitation_probability_max,precipitation_sum,snowfall_sum,uv_index_max,sunrise,sunset";
/// Days on the card, today included.
pub const DAYS: u32 = 7;
/// One more hour than is shown: rain is told for the hour that has passed.
pub const HOURS: u32 = 25;

/// The most of each on a card from outside.
const MAX_HOURS: usize = 48;
const MAX_DAYS: usize = 16;
const MAX_FACTS: usize = 12;
const MAX_WORD: usize = 48;
const MAX_NOTE: usize = 240;

/// The picture for a kind of weather.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    Clear,
    Partly,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    Sleet,
    Snow,
    Storm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scale {
    C,
    F,
}

/// All temperatures are in `scale`, rounded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    pub scale: Scale,
    pub temperature: f64,
    pub feels: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub sky: String,
    pub look: Look,
    pub night: bool,
    /// What to know about the hours ahead, in a sentence or two.
    pub note: String,
    pub hours: Vec<Hour>,
    pub days: Vec<Day>,
    pub facts: Vec<Fact>,
    pub sun: Option<Sun>,
    /// Official alerts, the most pressing first.
    #[serde(default)]
    pub alerts: Vec<Alert>,
    /// Why there may be more alerts than are shown; empty when they were
    /// read, so that a card never passes for one without alerts.
    #[serde(default)]
    pub alerts_note: String,
    /// The weather service's radar map of the place; empty for none.
    #[serde(default)]
    pub radar: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hour {
    pub label: String,
    pub temperature: f64,
    pub sky: String,
    pub look: Look,
    pub night: bool,
    /// The chance of rain or snow, in percent.
    pub chance: Option<u8>,
    /// How much of it, such as "0.4 mm"; empty for none.
    pub amount: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Day {
    pub label: String,
    pub sky: String,
    pub look: Look,
    pub high: f64,
    pub low: f64,
    pub chance: Option<u8>,
    pub amount: String,
}

/// One detail, such as the wind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    pub label: String,
    pub value: String,
    pub detail: String,
    /// Where the wind blows to, in degrees from north, for an arrow.
    pub turn: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sun {
    pub rise: String,
    pub set: String,
    /// How much of the daylight has passed, from 0 to 1; none at night.
    pub passed: Option<f64>,
}

impl Card {
    /// Why it cannot be shown, if it comes from outside.
    pub fn check(&self) -> Result<(), &'static str> {
        let degrees = [Some(self.temperature), self.feels, self.high, self.low]
            .into_iter()
            .flatten()
            .chain(self.hours.iter().map(|h| h.temperature))
            .chain(self.days.iter().flat_map(|d| [d.high, d.low]));
        if degrees.into_iter().any(|n| !(-200.0..=200.0).contains(&n)) {
            return Err("a temperature is out of range");
        }
        let chances = self.hours.iter().map(|h| h.chance);
        if chances
            .chain(self.days.iter().map(|d| d.chance))
            .flatten()
            .any(|chance| chance > 100)
        {
            return Err("a percentage is not from 0 to 100");
        }
        if self.hours.len() > MAX_HOURS
            || self.days.len() > MAX_DAYS
            || self.facts.len() > MAX_FACTS
            || self.alerts.len() > alerts::MOST
        {
            return Err("there are too many entries");
        }
        let hours = self
            .hours
            .iter()
            .flat_map(|h| [&h.label, &h.sky, &h.amount]);
        let days = self.days.iter().flat_map(|d| [&d.label, &d.sky, &d.amount]);
        let facts = self
            .facts
            .iter()
            .flat_map(|f| [&f.label, &f.value, &f.detail]);
        let sun = self.sun.iter().flat_map(|s| [&s.rise, &s.set]);
        let long = |text: &String, most: usize| text.chars().count() > most;
        if long(&self.note, MAX_NOTE)
            || long(&self.alerts_note, MAX_NOTE)
            || std::iter::once(&self.sky)
                .chain(hours)
                .chain(days)
                .chain(facts)
                .chain(sun)
                .any(|text| long(text, MAX_WORD))
        {
            return Err("a text is too long");
        }
        let passed = self.sun.as_ref().and_then(|s| s.passed);
        if passed.is_some_and(|p| !(0.0..=1.0).contains(&p)) {
            return Err("the sun is out of range");
        }
        if self.facts.iter().any(|f| f.turn.is_some_and(|t| t > 360)) {
            return Err("a direction is out of range");
        }
        if !alerts::is_radar(&self.radar) {
            return Err("the radar does not link to its weather service");
        }
        self.alerts.iter().try_for_each(Alert::check)
    }

    /// The card in Markdown, for copying and for asking about it.
    pub fn lines(&self) -> Vec<String> {
        let mut now = format!(
            "{} {:?}, {}",
            degrees(self.temperature),
            self.scale,
            self.sky
        );
        if let Some(feels) = self.feels {
            now += &format!(", feels like {}", degrees(feels));
        }
        let mut out = vec![format!("**{now}**")];
        let seconds = chrono::Utc::now().timestamp();
        let alerts: Vec<String> = self
            .alerts
            .iter()
            .filter(|alert| !alert.is_over(seconds))
            .map(Alert::line)
            .collect();
        if !alerts.is_empty() {
            out.push("\nOfficial weather alerts:\n".to_string());
            out.extend(alerts);
        }
        if !self.alerts_note.is_empty() {
            out.push(format!("\n{}", self.alerts_note));
        }
        if !self.note.is_empty() {
            out.push(format!("\n{}", self.note));
        }
        let rain = |chance: Option<u8>, amount: &str| {
            let chance = chance.map(|c| format!("{c}%")).unwrap_or_default();
            [chance.as_str(), amount].join(" ").trim().to_string()
        };
        if !self.hours.is_empty() {
            out.push("\n| Hour | Sky | Temperature | Rain |\n|---|---|---|---|".to_string());
            out.extend(self.hours.iter().map(|h| {
                let rain = rain(h.chance, &h.amount);
                format!(
                    "| {} | {} | {} | {rain} |",
                    h.label,
                    h.sky,
                    degrees(h.temperature)
                )
            }));
        }
        if !self.days.is_empty() {
            out.push("\n| Day | Sky | High | Low | Rain |\n|---|---|---|---|---|".to_string());
            out.extend(self.days.iter().map(|d| {
                let rain = rain(d.chance, &d.amount);
                let (high, low) = (degrees(d.high), degrees(d.low));
                format!("| {} | {} | {high} | {low} | {rain} |", d.label, d.sky)
            }));
        }
        let mut facts: Vec<String> = self
            .facts
            .iter()
            .map(|f| match f.detail.as_str() {
                "" => format!("- {}: {}", f.label, f.value),
                detail => format!("- {}: {} ({detail})", f.label, f.value),
            })
            .collect();
        if let Some(sun) = &self.sun {
            facts.push(format!("- Sunrise: {}", sun.rise));
            facts.push(format!("- Sunset: {}", sun.set));
        }
        if !facts.is_empty() {
            out.push(String::new());
            out.extend(facts);
        }
        out
    }
}

fn degrees(value: f64) -> String {
    format!("{value:.0}°")
}

/// A WMO weather code in words and as a picture.
fn sky(code: u32) -> (&'static str, Look) {
    match code {
        0 => ("Clear", Look::Clear),
        1 => ("Mostly clear", Look::Clear),
        2 => ("Partly cloudy", Look::Partly),
        3 => ("Cloudy", Look::Cloudy),
        45 => ("Fog", Look::Fog),
        48 => ("Freezing fog", Look::Fog),
        51 => ("Light drizzle", Look::Drizzle),
        53 => ("Drizzle", Look::Drizzle),
        55 => ("Heavy drizzle", Look::Drizzle),
        56 | 57 => ("Freezing drizzle", Look::Sleet),
        61 => ("Light rain", Look::Rain),
        63 => ("Rain", Look::Rain),
        65 => ("Heavy rain", Look::Rain),
        66 | 67 => ("Freezing rain", Look::Sleet),
        71 => ("Light snow", Look::Snow),
        73 => ("Snow", Look::Snow),
        75 => ("Heavy snow", Look::Snow),
        77 => ("Snow grains", Look::Snow),
        80 => ("Light showers", Look::Rain),
        81 => ("Showers", Look::Rain),
        82 => ("Violent showers", Look::Rain),
        85 => ("Snow showers", Look::Snow),
        86 => ("Heavy snow showers", Look::Snow),
        95 => ("Thunderstorm", Look::Storm),
        96 | 99 => ("Thunderstorm with hail", Look::Storm),
        97 => ("Heavy thunderstorm", Look::Storm),
        _ => ("Mixed weather", Look::Cloudy),
    }
}

/// Writes amounts the user's way.
struct Writer {
    system: System,
    hours: Hours,
}

impl Writer {
    fn degrees(&self, celsius: f64) -> f64 {
        let shown = if self.system.fahrenheit() {
            units::to_fahrenheit(celsius)
        } else {
            celsius
        };
        // Never "-0°".
        shown.round() + 0.0
    }

    fn speed(&self, kmh: f64) -> String {
        match self.system {
            System::Metric => format!("{kmh:.0} km/h"),
            _ => format!("{:.0} mph", kmh / 1.609_344),
        }
    }

    /// Rain in millimeters; nothing for less than can be measured.
    fn rain(&self, mm: f64) -> String {
        if self.system == System::Imperial {
            let inches = mm / 25.4;
            return match inches {
                n if n >= 0.095 => format!("{n:.1} in"),
                n if n >= 0.005 => format!("{n:.2} in"),
                _ => String::new(),
            };
        }
        match mm {
            n if n >= 9.95 => format!("{n:.0} mm"),
            n if n >= 0.05 => format!("{n:.1} mm"),
            _ => String::new(),
        }
    }

    fn snow(&self, cm: f64) -> String {
        match (self.system, cm) {
            (_, n) if n < 0.1 => String::new(),
            (System::Imperial, n) => format!("{:.1} in snow", n / 2.54),
            (_, n) => format!("{n:.1} cm snow"),
        }
    }

    fn distance(&self, meters: f64) -> String {
        let far = match self.system {
            System::Metric => meters / 1000.0,
            _ => meters / 1609.344,
        };
        let unit = match self.system {
            System::Metric => "km",
            _ => "mi",
        };
        if far < 10.0 {
            format!("{far:.1} {unit}")
        } else {
            format!("{far:.0} {unit}")
        }
    }

    fn pressure(&self, hpa: f64) -> String {
        match self.system {
            System::Imperial => format!("{:.2} inHg", hpa / 33.863_9),
            _ => format!("{hpa:.0} hPa"),
        }
    }
}

/// Open-Meteo's times are the place's own, without a zone.
fn time(value: &Value) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(value.as_str()?, "%Y-%m-%dT%H:%M").ok()
}

fn percent(value: Option<f64>) -> Option<u8> {
    value.map(|n| n.clamp(0.0, 100.0).round() as u8)
}

/// Where the wind comes from.
fn compass(from: f64) -> &'static str {
    const NAMES: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    NAMES[(from.rem_euclid(360.0) / 45.0).round() as usize % 8]
}

/// The hours ahead, before they are written out.
struct Ahead {
    at: NaiveDateTime,
    look: Look,
    chance: f64,
    mm: f64,
}

impl Ahead {
    fn snow(&self) -> bool {
        self.look == Look::Snow
    }

    fn wet(&self) -> bool {
        self.chance >= 50.0 && self.mm >= 0.1
    }
}

/// What to know about the hours ahead.
fn note(ahead: &[Ahead], gusts: f64, write: &Writer) -> String {
    let Some(first) = ahead.first() else {
        return String::new();
    };
    let at = |hour: &Ahead| write.hours.spoken(&hour.at);
    // From tomorrow on, an hour alone would be read as today's.
    let when = |hour: &Ahead| {
        if hour.at.date() == first.at.date() {
            at(hour)
        } else {
            format!("{} tomorrow", at(hour))
        }
    };
    let mut said = if first.wet() {
        let what = if first.snow() { "Snow" } else { "Rain" };
        match ahead.iter().find(|h| !h.wet()) {
            Some(dry) => format!("{what} until about {}.", when(dry)),
            None => format!("{what} for the next {} hours.", ahead.len()),
        }
    } else if let Some(start) = ahead.iter().position(|h| h.wet()) {
        let spell: Vec<&Ahead> = ahead[start..].iter().take_while(|h| h.wet()).collect();
        let what = if spell.iter().any(|h| h.snow()) {
            "Snow"
        } else {
            "Rain"
        };
        let from = when(&ahead[start]);
        match ahead.get(start + spell.len()) {
            Some(dry) if spell.len() > 1 => {
                format!("{what} likely from {from} to about {}.", when(dry))
            }
            Some(_) => format!("{what} likely around {from}."),
            None => format!("{what} likely from {from}."),
        }
    } else {
        let most = ahead
            .iter()
            .max_by(|a, b| a.chance.total_cmp(&b.chance))
            .unwrap_or(first);
        if most.chance >= 20.0 {
            format!(
                "Dry for the most part; {:.0}% chance of {} around {}.",
                most.chance,
                if most.snow() { "snow" } else { "rain" },
                when(most)
            )
        } else {
            format!("Dry for the next {} hours.", ahead.len())
        }
    };
    if gusts >= 50.0 {
        said += &format!(" Gusts up to {}.", write.speed(gusts));
    }
    said
}

/// The weather from Open-Meteo's `answer`. Whatever the answer
/// leaves out is left off the card. Its alerts are for the caller to add.
pub fn card(answer: &Value, system: System, hours: Hours) -> Result<Card, String> {
    let write = Writer { system, hours };
    let current = &answer["current"];
    let now = |key: &str| current[key].as_f64();
    let temperature = now("temperature_2m").ok_or("Open-Meteo's answer had no temperature")?;
    let (words, look) = sky(now("weather_code").unwrap_or(0.0) as u32);
    let hourly = |key: &str, n: usize| answer["hourly"][key].get(n).and_then(Value::as_f64);
    let daily = |key: &str, n: usize| answer["daily"][key].get(n).and_then(Value::as_f64);

    let mut shown = Vec::new();
    let mut ahead = Vec::new();
    let times: Vec<Option<NaiveDateTime>> = answer["hourly"]["time"]
        .as_array()
        .into_iter()
        .flatten()
        .map(time)
        .collect();
    for (n, at) in times.iter().enumerate().take(HOURS as usize - 1) {
        let (Some(at), Some(celsius)) = (at, hourly("temperature_2m", n)) else {
            continue;
        };
        let (words, look) = sky(hourly("weather_code", n).unwrap_or(0.0) as u32);
        // Rain is told for the hour before: this hour's is the next one's.
        let chance = hourly("precipitation_probability", n + 1);
        let mm = hourly("precipitation", n + 1).unwrap_or(0.0);
        shown.push(Hour {
            label: match n {
                0 => "Now".to_string(),
                _ => hours.spoken(at),
            },
            temperature: write.degrees(celsius),
            sky: words.to_string(),
            look,
            night: hourly("is_day", n) == Some(0.0),
            chance: percent(chance),
            amount: write.rain(mm),
        });
        ahead.push(Ahead {
            at: *at,
            look,
            chance: chance.unwrap_or(0.0),
            mm,
        });
    }
    let gusts = (0..shown.len())
        .filter_map(|n| hourly("wind_gusts_10m", n + 1))
        .fold(0.0, f64::max);

    let mut days = Vec::new();
    for (n, date) in answer["daily"]["time"]
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_DAYS)
        .enumerate()
    {
        let date = date
            .as_str()
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
        let (Some(date), Some(high), Some(low)) = (
            date,
            daily("temperature_2m_max", n),
            daily("temperature_2m_min", n),
        ) else {
            continue;
        };
        let (words, look) = sky(daily("weather_code", n).unwrap_or(3.0) as u32);
        let snow = write.snow(daily("snowfall_sum", n).unwrap_or(0.0));
        days.push(Day {
            label: match n {
                0 => "Today".to_string(),
                _ => date.format("%a").to_string(),
            },
            sky: words.to_string(),
            look,
            high: write.degrees(high),
            low: write.degrees(low),
            chance: percent(daily("precipitation_probability_max", n)),
            amount: if snow.is_empty() {
                write.rain(daily("precipitation_sum", n).unwrap_or(0.0))
            } else {
                snow
            },
        });
    }

    let mut facts = Vec::new();
    let mut fact = |label: &str, value: String, detail: String, turn: Option<u16>| {
        facts.push(Fact {
            label: label.to_string(),
            value,
            detail,
            turn,
        });
    };
    if let Some(wind) = now("wind_speed_10m") {
        let from = now("wind_direction_10m");
        let mut detail: Vec<String> = Vec::new();
        detail.extend(from.map(|from| format!("From {}", compass(from))));
        detail.extend(now("wind_gusts_10m").map(|g| format!("gusts {}", write.speed(g))));
        let turn = from.map(|from| (from + 180.0).rem_euclid(360.0).round() as u16);
        fact(
            "Wind",
            write.speed(wind),
            feeds::capital(&detail.join(", ")),
            turn,
        );
    }
    if let Some(uv) = daily("uv_index_max", 0) {
        let level = match uv.round() as u32 {
            0..=2 => "Low",
            3..=5 => "Moderate",
            6..=7 => "High",
            8..=10 => "Very high",
            _ => "Extreme",
        };
        fact("Highest UV today", format!("{uv:.0}"), level.into(), None);
    }
    if let Some(humidity) = now("relative_humidity_2m") {
        let dew = now("dew_point_2m")
            .map(|dew| format!("Dew point {}", degrees(write.degrees(dew))))
            .unwrap_or_default();
        fact("Humidity", format!("{humidity:.0}%"), dew, None);
    }
    if let Some(meters) = now("visibility") {
        let how = match meters {
            m if m < 1000.0 => "Very poor",
            m if m < 4000.0 => "Poor",
            m if m < 10_000.0 => "Moderate",
            _ => "Good",
        };
        fact("Visibility", write.distance(meters), how.into(), None);
    }
    if let Some(pressure) = now("pressure_msl") {
        let change = match (hourly("pressure_msl", 0), hourly("pressure_msl", 3)) {
            (Some(from), Some(to)) if to - from >= 1.0 => "Rising",
            (Some(from), Some(to)) if from - to >= 1.0 => "Falling",
            (Some(_), Some(_)) => "Steady",
            _ => "",
        };
        fact("Pressure", write.pressure(pressure), change.into(), None);
    }
    if let Some(mm) = daily("precipitation_sum", 0) {
        let rain = match write.rain(mm) {
            none if none.is_empty() => "None".to_string(),
            some => some,
        };
        let chance = percent(daily("precipitation_probability_max", 0))
            .map(|c| format!("{c}% chance"))
            .unwrap_or_default();
        fact("Rain today", rain, chance, None);
    }

    // In a polar night or day the sun neither rises nor sets.
    let of_day = |key: &str| time(&answer["daily"][key][0]);
    let sun = match (of_day("sunrise"), of_day("sunset")) {
        (Some(rise), Some(set)) if rise < set && (set - rise).num_minutes() < 24 * 60 - 1 => {
            let passed = time(&current["time"])
                .map(|now| (now - rise).num_minutes() as f64 / (set - rise).num_minutes() as f64);
            Some(Sun {
                rise: hours.time(&rise),
                set: hours.time(&set),
                passed: passed.filter(|p| (0.0..=1.0).contains(p)),
            })
        }
        _ => None,
    };

    let of_today = |key: &str| daily(key, 0).map(|n| write.degrees(n));
    Ok(Card {
        scale: if system.fahrenheit() {
            Scale::F
        } else {
            Scale::C
        },
        temperature: write.degrees(temperature),
        feels: now("apparent_temperature").map(|n| write.degrees(n)),
        high: of_today("temperature_2m_max"),
        low: of_today("temperature_2m_min"),
        sky: words.to_string(),
        look,
        night: now("is_day") == Some(0.0),
        note: note(&ahead, gusts, &write),
        hours: shown,
        days,
        facts,
        sun,
        alerts: Vec::new(),
        alerts_note: String::new(),
        radar: String::new(),
    })
}

impl Card {
    /// The card as the sheet about `place`.
    pub fn fetched(self, place: &str) -> Fetched {
        let title = cut(&format!("Weather in {place}"), MAX_LABEL);
        Fetched {
            title: Some(title.clone()),
            items: vec![(
                title,
                Slot::Weather {
                    card: Box::new(self),
                },
            )],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Midday in Oslo, with rain from three to five.
    fn answer() -> Value {
        let time: Vec<String> = (0..25)
            .map(|n| format!("2026-12-{}T{:02}:00", 23 + (12 + n) / 24, (12 + n) % 24))
            .collect();
        let rain: Vec<f64> = (0..25)
            .map(|n| if n == 4 || n == 5 { 1.2 } else { 0.0 })
            .collect();
        let chance: Vec<u32> = rain
            .iter()
            .map(|mm| if *mm > 0.0 { 80 } else { 5 })
            .collect();
        json!({
            "current": {"time": "2026-12-23T12:15", "temperature_2m": -0.3, "weather_code": 3,
                        "apparent_temperature": -4.0, "is_day": 1, "relative_humidity_2m": 81,
                        "dew_point_2m": -3.0, "wind_speed_10m": 16.1, "wind_gusts_10m": 40.0,
                        "wind_direction_10m": 225, "pressure_msl": 1013.2, "visibility": 8000.0},
            "hourly": {"time": time, "temperature_2m": vec![1.0; 25], "weather_code": vec![61; 25],
                       "is_day": vec![1; 25], "precipitation_probability": chance,
                       "precipitation": rain, "wind_gusts_10m": vec![64.4; 25],
                       "pressure_msl": (0..25).map(|n| 1013.0 - f64::from(n)).collect::<Vec<_>>()},
            "daily": {"time": ["2026-12-23", "2026-12-24", "2026-12-25"],
                      "weather_code": [61, 0, 75],
                      "temperature_2m_max": [4.6, 7.0, null], "temperature_2m_min": [-0.2, 2.0, 1.0],
                      "precipitation_probability_max": [80, 0, 9], "precipitation_sum": [2.4, 0.0, 9.0],
                      "snowfall_sum": [0.0, 3.0, 6.3], "uv_index_max": [0.4, 1.0, 1.0],
                      "sunrise": ["2026-12-23T09:15"], "sunset": ["2026-12-23T15:15"]}
        })
    }

    fn drawn(answer: &Value, system: System, hours: Hours) -> Card {
        let card = card(answer, system, hours).unwrap();
        card.check().unwrap();
        card
    }

    #[test]
    fn it_has_now_the_hours_the_days_and_the_details() {
        let card = drawn(&answer(), System::Metric, Hours::TwentyFour);
        assert_eq!(degrees(card.temperature), "0°");
        assert_eq!((card.sky.as_str(), card.look), ("Cloudy", Look::Cloudy));
        assert_eq!(card.feels, Some(-4.0));
        assert_eq!(card.hours.len(), 24);
        assert_eq!(card.hours[0].label, "Now");
        // What fell by four fell in the hour from three.
        assert_eq!(card.hours[3].label, "15:00");
        assert_eq!(card.hours[3].amount, "1.2 mm");
        assert_eq!(card.hours[2].amount, "");
        assert_eq!(
            card.note,
            "Rain likely from 15:00 to about 17:00. Gusts up to 64 km/h."
        );
        // A day without its temperatures is left out.
        let days: Vec<&str> = card.days.iter().map(|d| d.label.as_str()).collect();
        assert_eq!(days, ["Today", "Thu"]);
        assert_eq!(card.days[0].amount, "2.4 mm");
        assert_eq!(card.days[1].amount, "3.0 cm snow");
        let fact = |label: &str| card.facts.iter().find(|f| f.label == label).unwrap();
        assert_eq!(fact("Wind").detail, "From SW, gusts 40 km/h");
        assert_eq!(fact("Wind").turn, Some(45));
        assert_eq!(fact("Pressure").detail, "Falling");
        assert_eq!(card.sun.as_ref().unwrap().passed, Some(0.5));
        let text = card.lines().join("\n");
        assert!(
            text.contains("| 15:00 | Light rain | 1° | 80% 1.2 mm |"),
            "{text}"
        );
        assert!(text.contains("- Sunset: 15:15"), "{text}");
    }

    #[test]
    fn it_is_written_in_the_users_units() {
        let card = drawn(&answer(), System::Imperial, Hours::Twelve);
        assert_eq!((card.temperature, card.scale), (31.0, Scale::F));
        assert_eq!(card.hours[3].label, "3 PM");
        assert_eq!(card.hours[3].amount, "0.05 in");
        let values: Vec<&str> = card.facts.iter().map(|f| f.value.as_str()).collect();
        assert_eq!(
            values,
            ["10 mph", "0", "81%", "5.0 mi", "29.92 inHg", "0.09 in"]
        );
        assert_eq!(card.sun.unwrap().set, "3:15 PM");
        let uk = drawn(&answer(), System::Uk, Hours::TwentyFour);
        assert_eq!((uk.scale, uk.facts[0].value.as_str()), (Scale::C, "10 mph"));
        assert_eq!(uk.facts[4].value, "1013 hPa");
    }

    fn alert(link: &str) -> Alert {
        Alert {
            kind: alerts::Kind::Watch,
            name: "Flood Watch".to_string(),
            when: "until 5 PM".to_string(),
            from: "National Weather Service".to_string(),
            link: link.to_string(),
            over: Some(i64::MAX),
        }
    }

    #[test]
    fn alerts_are_in_its_words_until_they_are_over() {
        let mut card = drawn(&answer(), System::Metric, Hours::Twelve);
        let page = "https://forecast.weather.gov/MapClick.php";
        let mut gone = alert(page);
        gone.name = "Tornado Warning".to_string();
        gone.over = Some(0);
        card.alerts = vec![alert(page), gone];
        card.alerts_note = alerts::UNREAD.to_string();
        card.check().unwrap();
        let text = card.lines().join("\n");
        assert!(text.contains(&format!(
            "- [Flood Watch]({page}) until 5 PM (National Weather Service)\n"
        )));
        assert!(
            text.contains(alerts::UNREAD) && !text.contains("Tornado"),
            "{text}"
        );
        // A card written before there were alerts is still read.
        let mut old = serde_json::to_value(&card).unwrap();
        let old = old.as_object_mut().unwrap();
        old.remove("alerts");
        old.remove("alerts_note");
        old.remove("radar");
        let old: Card = serde_json::from_value(json!(old)).unwrap();
        assert!(old.alerts.is_empty());
    }

    #[test]
    fn what_is_missing_is_left_off() {
        let bare = json!({"current": {"temperature_2m": 3.0, "weather_code": 0}});
        let small = drawn(&bare, System::Metric, Hours::Twelve);
        assert_eq!(small.note, "");
        assert!(small.hours.is_empty() && small.days.is_empty() && small.facts.is_empty());
        assert!(card(&json!({}), System::Metric, Hours::Twelve).is_err());
        // The sun does not rise.
        let mut polar = answer();
        polar["daily"]["sunset"] = polar["daily"]["sunrise"].clone();
        assert_eq!(drawn(&polar, System::Metric, Hours::Twelve).sun, None);
    }

    #[test]
    fn the_note_says_when_it_rains() {
        let write = Writer {
            system: System::Metric,
            hours: Hours::Twelve,
        };
        let noon = time(&json!("2026-12-23T21:00")).unwrap();
        let hours = |chances: &[u32], look: Look| -> Vec<Ahead> {
            let hour = |(n, chance): (usize, &u32)| Ahead {
                at: noon + chrono::Duration::hours(n as i64),
                look,
                chance: f64::from(*chance),
                mm: if *chance >= 50 { 1.0 } else { 0.0 },
            };
            chances.iter().enumerate().map(hour).collect()
        };
        for (chances, look, said) in [
            (&[90, 90, 0][..], Look::Rain, "Rain until about 11 PM."),
            (&[90, 90, 90], Look::Snow, "Snow for the next 3 hours."),
            (
                &[0, 0, 0, 0, 70, 0],
                Look::Rain,
                "Rain likely around 1 AM tomorrow.",
            ),
            (&[0, 60, 60], Look::Snow, "Snow likely from 10 PM."),
            (
                &[5, 30, 5],
                Look::Cloudy,
                "Dry for the most part; 30% chance of rain around 10 PM.",
            ),
            (&[5, 5], Look::Clear, "Dry for the next 2 hours."),
        ] {
            assert_eq!(note(&hours(chances, look), 0.0, &write), said);
        }
    }

    #[test]
    fn a_card_from_outside_is_checked() {
        let good = drawn(&answer(), System::Metric, Hours::Twelve);
        let mut hot = good.clone();
        hot.hours[1].temperature = 1e9;
        let mut sure = good.clone();
        sure.days[0].chance = Some(101);
        let mut long = good.clone();
        long.facts[0].detail = "x".repeat(500);
        let mut elsewhere = good.clone();
        elsewhere.alerts = vec![alert("https://example.com/")];
        let mut map = good.clone();
        map.radar = "https://example.com/".to_string();
        let mut many = good;
        many.hours = vec![many.hours[0].clone(); 500];
        for card in [hot, sure, long, elsewhere, map, many] {
            assert!(card.check().is_err());
        }
    }
}
