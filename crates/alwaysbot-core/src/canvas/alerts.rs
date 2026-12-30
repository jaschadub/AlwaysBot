//! Official weather alerts for the weather card: warnings, watches and
//! advisories in force at a place, from its own weather service, and the way
//! to its radar map. Open-Meteo
//! has none, so they are read from the service of the country; a place
//! without a service here says so, and never looks like one without alerts.

use chrono::{DateTime, Datelike, FixedOffset};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use super::cut;
use super::panel::clock::Tz;
use crate::hours::Hours;
use crate::town::Town;

/// The most alerts on a card.
pub const MOST: usize = 8;
const MAX_NAME: usize = 80;
const MAX_WHEN: usize = 60;
const MAX_LINK: usize = 600;
/// The sites an alert may open.
const SITES: [&str; 2] = ["forecast.weather.gov", "weather.gc.ca"];

const RADAR: &str = "https://radar.weather.gov/";

/// Whether `link` is a page of one of `sites`.
fn opens(link: &str, sites: &[&str]) -> bool {
    Url::parse(link).is_ok_and(|url| {
        url.scheme() == "https"
            && url.username().is_empty()
            && url.host_str().is_some_and(|host| sites.contains(&host))
    })
}

/// Whether `link` is empty or the radar map.
pub fn is_radar(link: &str) -> bool {
    link.is_empty() || (link.len() <= MAX_LINK && opens(link, &["radar.weather.gov"]))
}

/// The National Weather Service's radar map around `town`, or nothing for a
/// place it has no radar for.
pub fn radar(town: &Town, zone: &str) -> Option<String> {
    // American Samoa has alerts but no radar.
    if Service::of(town, zone) != Some(Service::UnitedStates) || town.country == "AS" {
        return None;
    }
    let round = |degrees: f64| (degrees * 1000.0).round() / 1000.0;
    let at = [round(town.longitude), round(town.latitude)];
    // What the map itself writes in its address for a place looked up there.
    let settings = serde_json::json!({
        "agenda": {"id": "weather", "center": at, "location": at, "zoom": 8},
        "animating": true, "base": "standard", "artcc": false, "county": false,
        "cwa": false, "rfc": false, "state": false, "menu": true, "shortFusedOnly": false,
    });
    let settings = format!(
        "v1_{}",
        crate::screenshot::base64(settings.to_string().as_bytes())
    );
    Url::parse_with_params(RADAR, [("settings", settings)])
        .ok()
        .map(String::from)
}

/// What the card says when no service was asked.
pub const NO_SERVICE: &str = "Official weather alerts are not available here for this place.";
/// What it says when the service did not answer.
pub const UNREAD: &str = "Official weather alerts could not be checked just now.";

/// How sure and how near, by the word the weather service uses. The most
/// pressing is first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Warning,
    Watch,
    Advisory,
    Statement,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alert {
    pub kind: Kind,
    /// The service's own name for it, such as "Winter Storm Warning".
    pub name: String,
    /// Such as "until 4 PM"; empty when the service gives no end.
    pub when: String,
    /// The service that issued it.
    pub from: String,
    /// The page with its full text.
    pub link: String,
    /// When it is over, in seconds since 1970.
    pub over: Option<i64>,
}

impl Alert {
    pub fn is_over(&self, now: i64) -> bool {
        self.over.is_some_and(|over| over <= now)
    }

    /// Why it cannot be shown, if it comes from outside.
    pub fn check(&self) -> Result<(), &'static str> {
        let long = |text: &str, most: usize| text.chars().count() > most;
        if long(&self.name, MAX_NAME)
            || long(&self.when, MAX_WHEN)
            || long(&self.from, MAX_NAME)
            || long(&self.link, MAX_LINK)
        {
            return Err("a text is too long");
        }
        if !opens(&self.link, &SITES) {
            return Err("an alert does not link to its weather service");
        }
        Ok(())
    }

    pub fn line(&self) -> String {
        let when = match self.when.as_str() {
            "" => String::new(),
            when => format!(" {when}"),
        };
        format!("- [{}]({}){when} ({})", self.name, self.link, self.from)
    }
}

/// A weather service that tells its alerts by coordinates, without an
/// account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    /// The National Weather Service, api.weather.gov.
    UnitedStates,
    /// Environment Canada, api.weather.gc.ca.
    Canada,
}

/// The zones of a country, for a place given as coordinates.
const US_ZONES: [&str; 17] = [
    "America/New_York",
    "America/Detroit",
    "America/Chicago",
    "America/Menominee",
    "America/Denver",
    "America/Boise",
    "America/Phoenix",
    "America/Los_Angeles",
    "America/Anchorage",
    "America/Juneau",
    "America/Sitka",
    "America/Metlakatla",
    "America/Yakutat",
    "America/Nome",
    "America/Adak",
    "Pacific/Honolulu",
    "Pacific/Guam",
];
const US_ZONE_GROUPS: [&str; 3] = [
    "America/Indiana/",
    "America/Kentucky/",
    "America/North_Dakota/",
];
const CANADA_ZONES: [&str; 24] = [
    "America/St_Johns",
    "America/Goose_Bay",
    "America/Halifax",
    "America/Glace_Bay",
    "America/Moncton",
    "America/Toronto",
    "America/Montreal",
    "America/Thunder_Bay",
    "America/Nipigon",
    "America/Iqaluit",
    "America/Pangnirtung",
    "America/Winnipeg",
    "America/Rainy_River",
    "America/Rankin_Inlet",
    "America/Resolute",
    "America/Regina",
    "America/Swift_Current",
    "America/Edmonton",
    "America/Cambridge_Bay",
    "America/Yellowknife",
    "America/Inuvik",
    "America/Vancouver",
    "America/Whitehorse",
    "America/Dawson",
];

impl Service {
    /// The service for `town`, by its country, or by the time zone `zone`
    /// when only its coordinates are known. None when unsure.
    pub fn of(town: &Town, zone: &str) -> Option<Self> {
        match town.country.as_str() {
            // With Puerto Rico, Guam, the Virgin Islands, American Samoa and
            // the Northern Marianas.
            "US" | "PR" | "GU" | "VI" | "AS" | "MP" => return Some(Self::UnitedStates),
            "CA" => return Some(Self::Canada),
            "" => {}
            _ => return None,
        }
        // Some time zone maps give a neighbor the same zone: a corner of
        // British Columbia has that of Phoenix, the Bahamas that of Toronto.
        let us = US_ZONES.contains(&zone) || US_ZONE_GROUPS.iter().any(|g| zone.starts_with(g));
        if us && !(zone == "America/Phoenix" && town.latitude > 45.0) {
            Some(Self::UnitedStates)
        } else if CANADA_ZONES.contains(&zone) && town.latitude > 41.0 {
            Some(Self::Canada)
        } else {
            None
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::UnitedStates => "National Weather Service",
            Self::Canada => "Environment Canada",
        }
    }

    /// What to ask it for, about `town`.
    pub fn query(self, town: &Town) -> Vec<(&'static str, String)> {
        let (lat, lon) = (town.latitude, town.longitude);
        match self {
            Self::UnitedStates => vec![
                ("point", format!("{},{}", short(lat), short(lon))),
                ("status", "actual".to_string()),
            ],
            // It takes a box, not a point: this one is about 200 m wide.
            Self::Canada => vec![
                ("f", "json".to_string()),
                ("lang", "en".to_string()),
                ("skipGeometry", "true".to_string()),
                ("limit", "50".to_string()),
                (
                    "bbox",
                    [lon - 0.001, lat - 0.001, lon + 0.001, lat + 0.001]
                        .map(short)
                        .join(","),
                ),
            ],
        }
    }
}

/// A coordinate to about 100 m, which is as near as an alert needs.
pub fn short(degrees: f64) -> String {
    let text = format!("{degrees:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_string()
}

/// What an alert is written with.
pub struct Reader<'a> {
    pub service: Service,
    pub town: &'a Town,
    /// The National Weather Service's answer about the point itself, which
    /// has the zones its alert pages go by.
    pub point: Option<&'a Value>,
    /// The place's own time zone; without it, times are in the alert's.
    pub zone: Option<Tz>,
    pub hours: Hours,
    pub now: DateTime<FixedOffset>,
}

impl Reader<'_> {
    /// The alerts in force or coming, the most pressing first, and a note
    /// when some had to be left out.
    pub fn read(&self, answer: &Value) -> Result<(Vec<Alert>, String), String> {
        let list = answer["features"]
            .as_array()
            .ok_or("the alerts could not be read")?;
        let mut found: Vec<((Kind, u8), Alert)> = Vec::new();
        for one in list {
            let one = &one["properties"];
            let read = match self.service {
                Service::UnitedStates => self.american(one),
                Service::Canada => self.canadian(one),
            };
            let Some((rank, alert)) = read else { continue };
            // The same alert is often sent once for each part of an area.
            let same = |(_, a): &(_, Alert)| a.name == alert.name && a.when == alert.when;
            if !alert.is_over(self.now.timestamp()) && !found.iter().any(same) {
                found.push(((alert.kind, rank), alert));
            }
        }
        found.sort_by_key(|(order, alert)| (*order, alert.over));
        let more = found.len().saturating_sub(MOST);
        let note = match more {
            0 => String::new(),
            n => format!("And {n} more; {} has them all.", self.service.name()),
        };
        found.truncate(MOST);
        Ok((found.into_iter().map(|(_, alert)| alert).collect(), note))
    }

    fn american(&self, one: &Value) -> Option<(u8, Alert)> {
        let name = text(one, "event")?;
        if text(one, "status").is_some_and(|s| s != "Actual")
            || text(one, "messageType") == Some("Cancel")
        {
            return None;
        }
        let severity = text(one, "severity").unwrap_or_default();
        let rank = match severity {
            "Extreme" => 0,
            "Severe" => 1,
            "Moderate" => 2,
            _ => 3,
        };
        let kind = kind(name).unwrap_or(match rank {
            // Such as "Evacuation Immediate".
            0 | 1 => Kind::Warning,
            2 => Kind::Advisory,
            _ => Kind::Statement,
        });
        let ends = moment(one, "ends");
        let alert = Alert {
            kind,
            name: cut(name, MAX_NAME),
            when: self.when(moment(one, "onset"), ends),
            from: self.service.name().to_string(),
            link: self.american_page(name),
            // `expires` is when this message is due to be replaced, not
            // when the weather is over, so it is never shown as the end.
            over: ends
                .or_else(|| moment(one, "expires"))
                .map(|t| t.timestamp()),
        };
        Some((rank, alert))
    }

    /// The page weather.gov itself opens for one alert at a place, or the
    /// place's forecast page, which lists its alerts at the top.
    fn american_page(&self, event: &str) -> String {
        let (lat, lon) = (short(self.town.latitude), short(self.town.longitude));
        let zone = |key: &str| {
            let at = self.point?["properties"][key]
                .as_str()?
                .rsplit('/')
                .next()?;
            let plain = !at.is_empty() && at.chars().all(|c| c.is_ascii_alphanumeric());
            plain.then(|| at.to_string())
        };
        let mut query = Vec::new();
        let page = match (zone("forecastZone"), zone("county")) {
            (Some(forecast), Some(county)) => {
                let fire = zone("fireWeatherZone").unwrap_or_else(|| forecast.clone());
                query.push(("warnzone", forecast));
                query.push(("warncounty", county));
                query.push(("firewxzone", fire));
                query.push(("local_place1", cut(&self.town.name, 60)));
                query.push(("product1", cut(event, MAX_NAME)));
                "https://forecast.weather.gov/showsigwx.php"
            }
            _ => "https://forecast.weather.gov/MapClick.php",
        };
        query.extend([("lat", lat), ("lon", lon)]);
        Url::parse_with_params(page, query)
            .map(String::from)
            .unwrap_or_else(|_| page.to_string())
    }

    fn canadian(&self, one: &Value) -> Option<(u8, Alert)> {
        let name = text(one, "alert_name_en").or_else(|| text(one, "alert_short_name_en"))?;
        let over = |key: &str| {
            let said = text(one, key).unwrap_or_default().to_ascii_lowercase();
            ["ended", "cancel", "expired"]
                .iter()
                .any(|w| said.contains(w))
        };
        if over("status_en") || over("alert_type") {
            return None;
        }
        let kind = text(one, "alert_type")
            .and_then(kind)
            .or_else(|| self::kind(name))
            .unwrap_or(Kind::Statement);
        let color = text(one, "risk_colour_en").unwrap_or_default();
        let color = color.to_ascii_lowercase();
        let rank = match color.as_str() {
            "red" => 0,
            "orange" => 1,
            "yellow" => 2,
            _ => 3,
        };
        // Yellow, orange or red: how grave it is, by its own scale.
        let mut name = super::feeds::capital(name);
        if rank < 3 && !name.to_lowercase().contains(&color) {
            name += &format!(" ({color})");
        }
        let ends = moment(one, "event_end_datetime");
        let coords = [self.town.latitude, self.town.longitude]
            .map(short)
            .join(",");
        let link = Url::parse_with_params(
            "https://weather.gc.ca/en/location/index.html",
            [("coords", coords)],
        )
        .ok()?;
        let alert = Alert {
            kind,
            name: cut(&name, MAX_NAME),
            when: self.when(moment(one, "validity_datetime"), ends),
            from: self.service.name().to_string(),
            link: link.into(),
            over: ends
                .or_else(|| moment(one, "expiration_datetime"))
                .map(|t| t.timestamp()),
        };
        Some((rank, alert))
    }

    fn when(&self, from: Option<Moment>, to: Option<Moment>) -> String {
        let write = |t: Moment| {
            let (local, today) = match self.zone {
                Some(zone) => (
                    t.with_timezone(&zone).naive_local(),
                    self.now.with_timezone(&zone).date_naive(),
                ),
                None => (
                    t.naive_local(),
                    self.now.with_timezone(t.offset()).date_naive(),
                ),
            };
            let time = self.hours.spoken(&local);
            let days = (local.date() - today).num_days();
            match days {
                0 => time,
                1..=6 => format!("{} {time}", local.format("%a")),
                _ => format!("{} {} {time}", local.format("%b"), local.day()),
            }
        };
        match (from.filter(|t| *t > self.now), to) {
            (Some(from), Some(to)) => format!("{} to {}", write(from), write(to)),
            (Some(from), None) => format!("from {}", write(from)),
            (None, Some(to)) => format!("until {}", write(to)),
            (None, None) => String::new(),
        }
    }
}

type Moment = DateTime<FixedOffset>;

fn moment(one: &Value, key: &str) -> Option<Moment> {
    DateTime::parse_from_rfc3339(one[key].as_str()?).ok()
}

fn text<'a>(one: &'a Value, key: &str) -> Option<&'a str> {
    one[key].as_str().map(str::trim).filter(|t| !t.is_empty())
}

/// The kind that a name says, by the weather services' own words.
fn kind(name: &str) -> Option<Kind> {
    let name = name.to_ascii_lowercase();
    // "Severe Weather Statement" follows up on a warning, but is not one.
    [
        ("statement", Kind::Statement),
        ("outlook", Kind::Statement),
        ("warning", Kind::Warning),
        ("watch", Kind::Watch),
        ("advisory", Kind::Advisory),
    ]
    .into_iter()
    .find(|(word, _)| name.contains(word))
    .map(|(_, kind)| kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn town(country: &str, latitude: f64, longitude: f64) -> Town {
        Town {
            latitude,
            longitude,
            name: "Boulder, Colorado".to_string(),
            zone: String::new(),
            country: country.to_string(),
        }
    }

    fn read(service: Service, town: &Town, point: Option<&Value>, list: Value) -> Vec<Alert> {
        let reader = Reader {
            service,
            town,
            point,
            zone: Some(Tz::America__Denver),
            hours: Hours::Twelve,
            now: DateTime::parse_from_rfc3339("2026-12-30T10:00:00-07:00").unwrap(),
        };
        let features: Vec<Value> = list
            .as_array()
            .unwrap()
            .iter()
            .map(|p| json!({"properties": p}))
            .collect();
        let (alerts, note) = reader.read(&json!({"features": features})).unwrap();
        assert_eq!(note.is_empty(), alerts.len() < MOST, "{note}");
        for alert in &alerts {
            alert.check().unwrap();
        }
        alerts
    }

    #[test]
    fn american_alerts_link_to_their_own_page() {
        let boulder = town("US", 40.01499, -105.27055);
        let point = json!({"properties": {
            "forecastZone": "https://api.weather.gov/zones/forecast/COZ039",
            "county": "https://api.weather.gov/zones/county/COC013",
            "fireWeatherZone": "https://api.weather.gov/zones/fire/COZ239"}});
        let sent = json!([
            {"event": "Winter Weather Advisory", "status": "Actual", "messageType": "Alert",
             "severity": "Moderate", "onset": "2026-12-30T08:00:00-07:00",
             "expires": "2026-12-30T16:00:00-07:00", "ends": "2026-12-31T05:00:00-07:00"},
            {"event": "High Wind Warning", "status": "Actual", "messageType": "Update",
             "severity": "Severe", "onset": "2026-12-30T18:00:00-07:00",
             "expires": "2026-12-30T16:00:00-07:00", "ends": "2026-12-30T23:30:00-07:00"},
            {"event": "High Wind Warning", "status": "Actual", "messageType": "Update",
             "severity": "Severe", "onset": "2026-12-30T18:00:00-07:00",
             "expires": "2026-12-30T17:00:00-07:00", "ends": "2026-12-30T23:30:00-07:00"},
            {"event": "Avalanche Warning", "status": "Actual", "messageType": "Cancel",
             "severity": "Severe", "expires": "2026-12-30T16:00:00-07:00"},
            {"event": "Test Message", "status": "Test", "expires": "2026-12-30T16:00:00-07:00"},
            {"event": "Flood Watch", "status": "Actual", "severity": "Severe",
             "expires": "2026-12-30T09:00:00-07:00", "ends": "2026-12-30T09:30:00-07:00"},
            {"event": "Special Weather Statement", "status": "Actual", "severity": "Moderate",
             "expires": "2026-12-30T12:00:00-07:00", "ends": null}
        ]);
        let alerts = read(Service::UnitedStates, &boulder, Some(&point), sent.clone());
        let told: Vec<(Kind, &str, &str)> = alerts
            .iter()
            .map(|a| (a.kind, a.name.as_str(), a.when.as_str()))
            .collect();
        assert_eq!(
            told,
            [
                (Kind::Warning, "High Wind Warning", "6 PM to 11:30 PM"),
                (Kind::Advisory, "Winter Weather Advisory", "until Thu 5 AM"),
                // The end of the message is not the end of the weather.
                (Kind::Statement, "Special Weather Statement", ""),
            ]
        );
        assert_eq!(
            alerts[0].link,
            "https://forecast.weather.gov/showsigwx.php?warnzone=COZ039&warncounty=COC013\
             &firewxzone=COZ239&local_place1=Boulder%2C+Colorado&product1=High+Wind+Warning\
             &lat=40.015&lon=-105.271"
        );
        assert!(alerts[2].over.is_some());
        // Without the zones, the place's own page lists its alerts.
        let plain = read(Service::UnitedStates, &boulder, None, sent);
        assert_eq!(
            plain[0].link,
            "https://forecast.weather.gov/MapClick.php?lat=40.015&lon=-105.271"
        );
    }

    #[test]
    fn canadian_alerts_are_read_too() {
        let place = town("CA", 49.0561, -122.321);
        let alerts = read(
            Service::Canada,
            &place,
            None,
            json!([
                {"alert_name_en": "special weather statement", "alert_type": "statement",
                 "status_en": "active", "expiration_datetime": "2026-12-31T10:00:00Z"},
                {"alert_name_en": "rainfall warning", "alert_type": "warning",
                 "risk_colour_en": "yellow", "status_en": "continued",
                 "validity_datetime": "2026-12-30T10:00:00Z",
                 "event_end_datetime": "2026-12-31T01:00:00Z",
                 "expiration_datetime": "2026-12-31T10:00:00Z"},
                {"alert_name_en": "wind warning", "alert_type": "warning",
                 "risk_colour_en": "orange", "status_en": "active",
                 "expiration_datetime": "2026-12-31T10:00:00Z"},
                {"alert_name_en": "snowfall warning", "alert_type": "warning",
                 "status_en": "ended", "expiration_datetime": "2026-12-31T10:00:00Z"}
            ]),
        );
        let told: Vec<(&str, &str)> = alerts
            .iter()
            .map(|a| (a.name.as_str(), a.when.as_str()))
            .collect();
        assert_eq!(
            told,
            [
                ("Wind warning (orange)", ""),
                ("Rainfall warning (yellow)", "until 6 PM"),
                ("Special weather statement", ""),
            ]
        );
        assert_eq!(
            alerts[0].link,
            "https://weather.gc.ca/en/location/index.html?coords=49.056%2C-122.321"
        );
    }

    #[test]
    fn too_many_alerts_are_said_to_be_more() {
        let sent: Vec<Value> = (0..12)
            .map(|n| json!({"event": format!("Number {n} Warning"), "status": "Actual"}))
            .collect();
        let alerts = read(
            Service::UnitedStates,
            &town("US", 40.0, -105.0),
            None,
            json!(sent),
        );
        assert_eq!(alerts.len(), MOST);
    }

    #[test]
    fn only_a_place_with_a_service_has_one() {
        let at = |country: &str, lat: f64, zone: &str| Service::of(&town(country, lat, 0.0), zone);
        let (us, canada) = (Some(Service::UnitedStates), Some(Service::Canada));
        assert_eq!(at("US", 34.1, ""), us);
        assert_eq!(at("PR", 18.4, ""), us);
        assert_eq!(at("CA", 45.5, ""), canada);
        assert_eq!(at("PT", 38.7, "America/New_York"), None);
        // Coordinates have a time zone only.
        assert_eq!(at("", 39.8, "America/Indiana/Indianapolis"), us);
        assert_eq!(at("", 43.7, "America/Toronto"), canada);
        assert_eq!(at("", 25.0, "America/Toronto"), None);
        assert_eq!(at("", 49.1, "America/Phoenix"), None);
        assert_eq!(at("", 12.5, "America/Puerto_Rico"), None);
        assert_eq!(at("", 38.7, "Europe/Lisbon"), None);
        assert_eq!(at("", 38.7, ""), None);
    }

    #[test]
    fn the_radar_opens_on_an_american_place_only() {
        let link = radar(&town("US", 40.01499, -105.27055), "").unwrap();
        assert!(is_radar(&link), "{link}");
        // {"agenda":{"center":[-105.271,40.015],
        let start = "https://radar.weather.gov/?settings=v1_\
                     eyJhZ2VuZGEiOnsiY2VudGVyIjpbLTEwNS4yNzEsNDAuMDE1XSwi";
        assert!(link.starts_with(start), "{link}");
        assert!(radar(&town("", 40.0, -105.0), "America/Denver").is_some());
        for (country, zone) in [("CA", ""), ("AS", ""), ("PT", ""), ("", "Europe/Lisbon")] {
            assert_eq!(radar(&town(country, 45.0, 0.0), zone), None);
        }
        assert!(is_radar("") && !is_radar("https://example.com/"));
    }

    #[test]
    fn what_is_asked_is_no_nearer_than_needed() {
        let place = town("US", 40.01499, -105.27055);
        assert_eq!(
            Service::UnitedStates.query(&place)[0],
            ("point", "40.015,-105.271".to_string())
        );
        let canada = Service::Canada.query(&town("CA", 49.0, -122.0));
        let bbox = canada.iter().find(|(key, _)| *key == "bbox").unwrap();
        assert_eq!(bbox.1, "-122.001,48.999,-121.999,49.001");
        assert_eq!(short(-0.0001), "0");
    }

    #[test]
    fn an_alert_from_outside_opens_only_a_weather_service() {
        let good = Alert {
            kind: Kind::Warning,
            name: "Tornado Warning".to_string(),
            when: String::new(),
            from: "National Weather Service".to_string(),
            link: "https://forecast.weather.gov/MapClick.php".to_string(),
            over: Some(100),
        };
        good.check().unwrap();
        assert!(good.is_over(100) && !good.is_over(99));
        for link in [
            "http://forecast.weather.gov/",
            "https://forecast.weather.gov.example.com/",
            "https://forecast.weather.gov@example.com/",
            "javascript:alert(1)",
            "",
        ] {
            let bad = Alert {
                link: link.to_string(),
                ..good.clone()
            };
            assert!(bad.check().is_err(), "{link}");
        }
    }
}
