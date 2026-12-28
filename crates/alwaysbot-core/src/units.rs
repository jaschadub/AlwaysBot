//! Which measurement units the bot answers in: metric, US or UK.
//!
//! Chosen in the settings, or worked out on this computer from what the
//! user already set: the country named in "Where you are" (`bot.location`),
//! then the system's measurement locale, then its time zone. Nothing is
//! looked up on the network to find out where the user is.

use std::fmt;

use serde::{Deserialize, Serialize};

/// `bot.units` in the configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UnitsChoice {
    /// Worked out from where the user is.
    #[default]
    Auto,
    Metric,
    /// US customary: miles, feet, inches, pounds, Fahrenheit.
    Imperial,
    /// Miles and miles per hour, Celsius, otherwise metric.
    Uk,
}

impl UnitsChoice {
    pub const ALL: [UnitsChoice; 4] = [Self::Auto, Self::Metric, Self::Imperial, Self::Uk];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Metric => "metric",
            Self::Imperial => "imperial",
            Self::Uk => "uk",
        }
    }

    /// Accepts the names above and a few everyday ones ("us", "si").
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "auto" | "automatic" | "" => Some(Self::Auto),
            "metric" | "si" => Some(Self::Metric),
            "imperial" | "us" | "usa" => Some(Self::Imperial),
            "uk" | "british" | "gb" => Some(Self::Uk),
            _ => None,
        }
    }
}

/// The units the bot answers in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Metric,
    Imperial,
    Uk,
}

impl System {
    /// Temperatures are given in Fahrenheit.
    pub fn fahrenheit(self) -> bool {
        self == Self::Imperial
    }

    /// A few words for the settings window, such as "US (miles, °F)".
    pub fn label(self) -> &'static str {
        match self {
            Self::Metric => "metric (km, cm, °C)",
            Self::Imperial => "US (miles, inches, °F)",
            Self::Uk => "UK (miles, mph, °C)",
        }
    }
}

/// Why the units are what they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Chosen in the settings.
    Setting,
    /// From the country in "Where you are".
    Location,
    /// From the system's measurement or language setting.
    Locale,
    /// From the system's time zone.
    TimeZone,
    /// Nothing told: metric, as most of the world uses.
    Default,
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Setting => "chosen in the settings",
            Self::Location => "from where you are",
            Self::Locale => "from this computer's region setting",
            Self::TimeZone => "from this computer's time zone",
            Self::Default => "nothing else to go by",
        })
    }
}

/// What the system says, read once: see [`Hints::from_system`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hints {
    /// `LC_ALL` or `LC_MEASUREMENT`, set on purpose.
    pub measurement: Option<String>,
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
            measurement: var("LC_ALL").or_else(|| var("LC_MEASUREMENT")),
            lang: var("LANG"),
            zone: crate::clock::zone_name(),
        }
    }
}

/// The units for `choice`, and why.
pub fn resolve(choice: UnitsChoice, location: &str, hints: &Hints) -> (System, Source) {
    let picked = match choice {
        UnitsChoice::Metric => Some(System::Metric),
        UnitsChoice::Imperial => Some(System::Imperial),
        UnitsChoice::Uk => Some(System::Uk),
        UnitsChoice::Auto => None,
    };
    if let Some(system) = picked {
        return (system, Source::Setting);
    }
    if let Some(system) = from_location(location) {
        return (system, Source::Location);
    }
    if let Some(system) = hints.measurement.as_deref().and_then(from_locale) {
        return (system, Source::Locale);
    }
    if let Some(system) = hints.zone.as_deref().and_then(from_zone) {
        return (system, Source::TimeZone);
    }
    if let Some(system) = hints.lang.as_deref().and_then(from_locale) {
        return (system, Source::Locale);
    }
    (System::Metric, Source::Default)
}

/// The units for the configuration, reading the system when it is set to
/// automatic.
pub fn for_config(config: &crate::config::Config) -> System {
    resolve(
        config.bot.units,
        &config.bot.location,
        &Hints::from_system(),
    )
    .0
}

/// One line that tells the bot which units to use.
pub fn note(system: System) -> String {
    let which = match system {
        System::Imperial => {
            "Give measurements in US units: miles, feet and inches, pounds and ounces, \
             degrees Fahrenheit, miles per hour, gallons. Tools such as the weather \
             answer in metric units; convert their numbers before you answer."
        }
        System::Uk => {
            "Give measurements as people in the UK use them: miles, yards and miles per \
             hour for distances and speeds, degrees Celsius, pints for beer and milk, \
             otherwise metric. Tools such as the weather give wind in km/h; convert it \
             to mph before you answer."
        }
        System::Metric => {
            "Give measurements in metric units: kilometers, meters and centimeters, \
             kilograms, degrees Celsius, km/h, liters."
        }
    };
    format!("{which} Use other units only when the user asks for them.")
}

pub fn to_fahrenheit(celsius: f64) -> f64 {
    celsius * 9.0 / 5.0 + 32.0
}

/// Unit marks said in words after a number, longest first: "72°F" is said
/// as "72 degrees Fahrenheit", "5 km" as "5 kilometers". Voices otherwise
/// skip the degree sign or spell the letters out.
const SPOKEN_UNITS: [(&str, &str, &str); 12] = [
    ("°F", "degree Fahrenheit", "degrees Fahrenheit"),
    ("°C", "degree Celsius", "degrees Celsius"),
    ("km/h", "kilometer per hour", "kilometers per hour"),
    ("mph", "mile per hour", "miles per hour"),
    ("lbs", "pound", "pounds"),
    ("km", "kilometer", "kilometers"),
    ("cm", "centimeter", "centimeters"),
    ("mm", "millimeter", "millimeters"),
    ("kg", "kilogram", "kilograms"),
    ("lb", "pound", "pounds"),
    ("ft", "foot", "feet"),
    ("°", "degree", "degrees"),
];

/// `sentence` with unit marks after numbers written out for a voice.
pub fn spoken(sentence: &str) -> String {
    let mut out = String::with_capacity(sentence.len() + 16);
    let mut rest = sentence;
    while let Some(c) = rest.chars().next() {
        if let Some((mark, words)) = unit_after(&out, rest) {
            if !out.ends_with(' ') {
                out.push(' ');
            }
            out.push_str(words);
            rest = &rest[mark.len()..];
            continue;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// The unit mark at the start of `rest` when `before` ends in a number
/// (with at most one space between), and its words.
fn unit_after(before: &str, rest: &str) -> Option<(&'static str, &'static str)> {
    let number_part = before.strip_suffix(' ').unwrap_or(before);
    if !number_part.ends_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let number: String = number_part
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | ','))
        .collect();
    let starts_word = number_part[..number_part.len() - number.len()]
        .chars()
        .next_back()
        .is_none_or(|c| !c.is_alphanumeric());
    if !starts_word {
        return None;
    }
    let one = number == "1";
    SPOKEN_UNITS.iter().find_map(|(mark, single, many)| {
        let after = rest.strip_prefix(mark)?;
        let ends = after.chars().next().is_none_or(|c| !c.is_alphanumeric());
        let space_ok = !before.ends_with(' ') || !mark.starts_with('°');
        (ends && space_ok).then_some((*mark, if one { *single } else { *many }))
    })
}

pub(crate) const US_STATES: [&str; 51] = [
    "alabama",
    "alaska",
    "arizona",
    "arkansas",
    "california",
    "colorado",
    "connecticut",
    "delaware",
    "florida",
    "georgia",
    "hawaii",
    "idaho",
    "illinois",
    "indiana",
    "iowa",
    "kansas",
    "kentucky",
    "louisiana",
    "maine",
    "maryland",
    "massachusetts",
    "michigan",
    "minnesota",
    "mississippi",
    "missouri",
    "montana",
    "nebraska",
    "nevada",
    "new hampshire",
    "new jersey",
    "new mexico",
    "new york",
    "north carolina",
    "north dakota",
    "ohio",
    "oklahoma",
    "oregon",
    "pennsylvania",
    "rhode island",
    "south carolina",
    "south dakota",
    "tennessee",
    "texas",
    "utah",
    "vermont",
    "virginia",
    "washington",
    "west virginia",
    "wisconsin",
    "wyoming",
    "district of columbia",
];

/// The codes of [`US_STATES`], in the same order.
pub(crate) const US_CODES: [&str; 51] = [
    "AL", "AK", "AZ", "AR", "CA", "CO", "CT", "DE", "FL", "GA", "HI", "ID", "IL", "IN", "IA", "KS",
    "KY", "LA", "ME", "MD", "MA", "MI", "MN", "MS", "MO", "MT", "NE", "NV", "NH", "NJ", "NM", "NY",
    "NC", "ND", "OH", "OK", "OR", "PA", "RI", "SC", "SD", "TN", "TX", "UT", "VT", "VA", "WA", "WV",
    "WI", "WY", "DC",
];

pub(crate) const US_NAMES: [&str; 9] = [
    "us",
    "usa",
    "united states",
    "united states of america",
    "america",
    "nyc",
    "new york city",
    "washington dc",
    "the us",
];

/// Countries besides the US that use miles or Fahrenheit day to day.
const OTHER_IMPERIAL: [&str; 3] = ["liberia", "myanmar", "burma"];

const UK_NAMES: [&str; 9] = [
    "uk",
    "united kingdom",
    "england",
    "scotland",
    "wales",
    "northern ireland",
    "great britain",
    "britain",
    "gb",
];

/// The units of the country named in `location`, such as "Austin, TX" or
/// "Lisbon, Portugal". A place of more than one part that names neither
/// the US nor the UK is taken to be elsewhere, so metric; one word alone,
/// such as "Seattle", tells nothing.
pub fn from_location(location: &str) -> Option<System> {
    let parts: Vec<&str> = location
        .split([',', '/', ';'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    if parts.is_empty() {
        return None;
    }
    for part in &parts {
        // "TX 78701": the state code with a ZIP code after it.
        let code = part.split_whitespace().next().unwrap_or_default();
        let rest_is_zip = part
            .split_whitespace()
            .skip(1)
            .all(|word| word.chars().all(|c| c.is_ascii_digit() || c == '-'));
        if rest_is_zip && US_CODES.contains(&code) && parts.len() > 1 {
            return Some(System::Imperial);
        }
        let name: String = part
            .to_lowercase()
            .chars()
            .filter(|c| *c != '.')
            .collect::<String>()
            .split_whitespace()
            .filter(|word| !word.chars().all(|c| c.is_ascii_digit()))
            .collect::<Vec<_>>()
            .join(" ");
        if US_NAMES.contains(&name.as_str())
            || US_STATES.contains(&name.as_str())
            || OTHER_IMPERIAL.contains(&name.as_str())
        {
            // "Washington" or "Georgia" alone may be the US state or not;
            // with a city in front it is the state.
            let ambiguous = matches!(name.as_str(), "georgia" | "washington" | "america");
            if !(ambiguous && parts.len() == 1) {
                return Some(System::Imperial);
            }
        }
        if UK_NAMES.contains(&name.as_str()) {
            return Some(System::Uk);
        }
    }
    (parts.len() > 1).then_some(System::Metric)
}

/// The units for a locale such as `en_US.UTF-8`, from its country part.
pub fn from_locale(locale: &str) -> Option<System> {
    let base = locale.split(['.', '@']).next()?;
    let (_, territory) = base.split_once('_')?;
    let territory = territory.trim();
    if territory.len() != 2 || !territory.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    Some(match territory.to_ascii_uppercase().as_str() {
        "US" | "LR" | "MM" => System::Imperial,
        "GB" => System::Uk,
        _ => System::Metric,
    })
}

/// The units for a time zone such as `America/Chicago`. Zones shared by
/// several countries, and UTC, tell nothing.
pub fn from_zone(zone: &str) -> Option<System> {
    const US_AMERICA: [&str; 16] = [
        "New_York",
        "Chicago",
        "Denver",
        "Los_Angeles",
        "Phoenix",
        "Anchorage",
        "Juneau",
        "Sitka",
        "Yakutat",
        "Nome",
        "Metlakatla",
        "Adak",
        "Boise",
        "Detroit",
        "Menominee",
        "Shiprock",
    ];
    let zone = zone.trim();
    if zone.starts_with("US/") || zone == "Pacific/Honolulu" {
        return Some(System::Imperial);
    }
    if let Some(city) = zone.strip_prefix("America/") {
        let us = US_AMERICA.contains(&city)
            || ["Indiana/", "Kentucky/", "North_Dakota/"]
                .iter()
                .any(|area| city.starts_with(area));
        return us.then_some(System::Imperial).or(Some(System::Metric));
    }
    match zone {
        "Africa/Monrovia" | "Asia/Yangon" | "Asia/Rangoon" => Some(System::Imperial),
        "Europe/London" | "Europe/Belfast" | "GB" | "GB-Eire" => Some(System::Uk),
        _ if zone.contains('/') && !zone.starts_with("Etc/") => Some(System::Metric),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hints(measurement: Option<&str>, lang: Option<&str>, zone: Option<&str>) -> Hints {
        Hints {
            measurement: measurement.map(str::to_string),
            lang: lang.map(str::to_string),
            zone: zone.map(str::to_string),
        }
    }

    #[test]
    fn the_country_in_the_location_decides() {
        for us in [
            "Austin, TX",
            "Austin, TX 78701",
            "Austin, TX 78701-1234",
            "Winston-Salem, NC",
            "Portland, Oregon",
            "Brooklyn, New York City",
            "Seattle, WA, USA",
            "Boston, U.S.A.",
            "Paris, Texas",
            "Atlanta, Georgia",
            "Monrovia, Liberia",
            "United States",
        ] {
            assert_eq!(from_location(us), Some(System::Imperial), "{us}");
        }
        for uk in [
            "London, UK",
            "Leeds, England",
            "Glasgow, Scotland",
            "United Kingdom",
        ] {
            assert_eq!(from_location(uk), Some(System::Uk), "{uk}");
        }
        for metric in [
            "Lisbon, Portugal",
            "Toronto, ON",
            "Berlin, Germany",
            "Seattle-Tacoma, Canada",
        ] {
            assert_eq!(from_location(metric), Some(System::Metric), "{metric}");
        }
        for unknown in ["", "  ", "Seattle", "Georgia", "Washington", "Berlin"] {
            assert_eq!(from_location(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn reads_the_country_of_a_locale() {
        assert_eq!(from_locale("en_US.UTF-8"), Some(System::Imperial));
        assert_eq!(from_locale("en_GB.UTF-8"), Some(System::Uk));
        assert_eq!(from_locale("de_DE.UTF-8@euro"), Some(System::Metric));
        assert_eq!(from_locale("my_MM"), Some(System::Imperial));
        assert_eq!(from_locale("C.UTF-8"), None);
        assert_eq!(from_locale("POSIX"), None);
    }

    #[test]
    fn reads_the_country_of_a_time_zone() {
        assert_eq!(from_zone("America/Los_Angeles"), Some(System::Imperial));
        assert_eq!(
            from_zone("America/Indiana/Indianapolis"),
            Some(System::Imperial)
        );
        assert_eq!(from_zone("Pacific/Honolulu"), Some(System::Imperial));
        assert_eq!(from_zone("America/Toronto"), Some(System::Metric));
        assert_eq!(from_zone("Europe/London"), Some(System::Uk));
        assert_eq!(from_zone("Europe/Lisbon"), Some(System::Metric));
        assert_eq!(from_zone("UTC"), None);
        assert_eq!(from_zone("Etc/GMT+5"), None);
    }

    #[test]
    fn the_setting_wins_then_the_place_then_the_system() {
        let us_box = hints(None, Some("en_US.UTF-8"), Some("America/Chicago"));
        assert_eq!(
            resolve(UnitsChoice::Metric, "Austin, TX", &us_box),
            (System::Metric, Source::Setting)
        );
        assert_eq!(
            resolve(UnitsChoice::Auto, "Lisbon, Portugal", &us_box),
            (System::Metric, Source::Location)
        );
        assert_eq!(
            resolve(UnitsChoice::Auto, "", &us_box),
            (System::Imperial, Source::TimeZone)
        );
        // LANG left at en_US in Lisbon: the time zone counts first.
        let lisbon = hints(None, Some("en_US.UTF-8"), Some("Europe/Lisbon"));
        assert_eq!(
            resolve(UnitsChoice::Auto, "", &lisbon),
            (System::Metric, Source::TimeZone)
        );
        // A measurement locale set on purpose counts before the zone.
        let set = hints(Some("en_GB.UTF-8"), None, Some("America/Chicago"));
        assert_eq!(
            resolve(UnitsChoice::Auto, "", &set),
            (System::Uk, Source::Locale)
        );
        let only_lang = hints(None, Some("en_US.UTF-8"), Some("UTC"));
        assert_eq!(
            resolve(UnitsChoice::Auto, "", &only_lang),
            (System::Imperial, Source::Locale)
        );
        assert_eq!(
            resolve(UnitsChoice::Auto, "", &Hints::default()),
            (System::Metric, Source::Default)
        );
    }

    #[test]
    fn the_note_names_the_units() {
        assert!(note(System::Imperial).contains("Fahrenheit"));
        assert!(note(System::Imperial).contains("convert"));
        assert!(note(System::Uk).contains("miles per hour"));
        assert!(note(System::Metric).contains("kilometers"));
        assert!(note(System::Metric).contains("only when the user asks"));
    }

    #[test]
    fn unit_marks_are_said_in_words() {
        assert_eq!(
            spoken("It is 72°F and sunny."),
            "It is 72 degrees Fahrenheit and sunny."
        );
        assert_eq!(
            spoken("High of 14°C, low -2°C"),
            "High of 14 degrees Celsius, low -2 degrees Celsius"
        );
        assert_eq!(spoken("Wind at 20 km/h"), "Wind at 20 kilometers per hour");
        assert_eq!(spoken("Gusts of 1 mph."), "Gusts of 1 mile per hour.");
        assert_eq!(
            spoken("It's 5km away, 3.1 mi"),
            "It's 5 kilometers away, 3.1 mi"
        );
        assert_eq!(
            spoken("About 6 ft tall, 180 lbs"),
            "About 6 feet tall, 180 pounds"
        );
        assert_eq!(spoken("Around 12°"), "Around 12 degrees");
        // Not after a number, or inside a word: left alone.
        assert_eq!(
            spoken("The kg button, 5 kmh, B12 cm"),
            "The kg button, 5 kmh, B12 cm"
        );
        assert_eq!(spoken("Turn 90 ° left"), "Turn 90 ° left");
    }

    #[test]
    fn choices_read_and_write_the_same_names() {
        for choice in UnitsChoice::ALL {
            assert_eq!(UnitsChoice::parse(choice.as_str()), Some(choice));
        }
        assert_eq!(UnitsChoice::parse("US"), Some(UnitsChoice::Imperial));
        assert_eq!(UnitsChoice::parse("furlongs"), None);
        assert!((to_fahrenheit(20.0) - 68.0).abs() < 1e-9);
    }
}
