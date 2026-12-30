//! Which town a place name means. Many towns share a name, so the state
//! or country written after it has to decide, not the size of the town.

use serde_json::Value;

use crate::units::{US_CODES, US_NAMES, US_STATES};

/// Results asked for when the region is looked for among them, the most
/// that Open-Meteo gives.
const MANY: u8 = 100;

/// One search for a place, tried in order until one finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Search {
    /// What to search for.
    pub name: String,
    /// How many results to ask for.
    pub count: u8,
    /// What was written after the town, which a result has to be in.
    regions: Vec<String>,
    /// Whether the first result will do when none is in `regions`.
    lenient: bool,
}

/// The searches for `place` as the user wrote it, such as "Portland, ME",
/// "Portland ME" or "Cambridge, UK". Open-Meteo reads a state or country
/// after a comma, but only by some of its names.
pub fn searches(place: &str) -> Vec<Search> {
    let whole = without_postcode(place);
    if whole.is_empty() {
        return Vec::new();
    }
    let mut searches = vec![Search {
        name: whole.clone(),
        count: 1,
        regions: Vec::new(),
        lenient: true,
    }];
    let parts: Vec<&str> = whole.split(", ").collect();
    if let [town, regions @ ..] = parts.as_slice() {
        if !regions.is_empty() {
            searches.push(Search {
                name: town.to_string(),
                count: MANY,
                regions: regions.iter().map(|r| r.to_string()).collect(),
                // A country in another language still finds the town, but
                // a US state is known, so another state's town is wrong.
                lenient: !regions.iter().any(|region| state(region).is_some()),
            });
            return searches;
        }
    }
    let words: Vec<&str> = whole.split(' ').collect();
    for last in [1, 2] {
        if words.len() <= last {
            break;
        }
        let (town, region) = words.split_at(words.len() - last);
        let (town, region) = (town.join(" "), region.join(" "));
        // "Portland ME" as written finds Portland Meadows, in Oregon.
        let is_code = region.len() == 2 && state(&region).is_some();
        let at = if is_code { 0 } else { searches.len() };
        searches.splice(
            at..at,
            [
                Search {
                    name: format!("{town}, {region}"),
                    count: 1,
                    regions: Vec::new(),
                    lenient: true,
                },
                Search {
                    name: town,
                    count: MANY,
                    regions: vec![region],
                    lenient: false,
                },
            ],
        );
    }
    searches
}

/// A town Open-Meteo knows.
#[derive(Debug, Clone, PartialEq)]
pub struct Town {
    pub latitude: f64,
    pub longitude: f64,
    /// Its name with the state or country.
    pub name: String,
    /// Its time zone, such as "Europe/Lisbon", or empty.
    pub zone: String,
    /// Its country's two letters, such as "PT", or empty.
    pub country: String,
}

impl Search {
    /// The result meant, of Open-Meteo's `answer`.
    pub fn pick(&self, answer: &Value) -> Option<Town> {
        let results = answer["results"].as_array()?;
        let all = |is_in: fn(&str, &Value) -> bool| {
            results
                .iter()
                .find(|result| self.regions.iter().all(|region| is_in(region, result)))
        };
        // "CA" is California before it is Canada.
        let found = all(in_state)
            .or_else(|| all(in_region))
            .or_else(|| results.first().filter(|_| self.lenient))?;
        Some(Town {
            latitude: found["latitude"].as_f64()?,
            longitude: found["longitude"].as_f64()?,
            name: full_name(found)?,
            zone: found["timezone"].as_str().unwrap_or_default().to_string(),
            country: found["country_code"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
        })
    }
}

/// "Portland, Maine" or "Lisbon, Portugal".
fn full_name(result: &Value) -> Option<String> {
    let name = result["name"].as_str()?;
    let (state, country) = (result["admin1"].as_str(), result["country"].as_str());
    let region = match result["country_code"].as_str() {
        Some("US" | "CA" | "AU") => state.or(country),
        _ => country.or(state),
    };
    Some(match region {
        Some(region) if region != name => format!("{name}, {region}"),
        _ => name.to_string(),
    })
}

/// `place` with single spaces, one after each comma, and no postcode.
fn without_postcode(place: &str) -> String {
    let postcode =
        |word: &str| word.len() >= 5 && word.chars().all(|c| c.is_ascii_digit() || c == '-');
    let tidy = |keep: &dyn Fn(&str) -> bool| {
        place
            .split(',')
            .map(|part| {
                let words: Vec<&str> = part.split_whitespace().filter(|w| keep(w)).collect();
                words.join(" ")
            })
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let without = tidy(&|word| !postcode(word));
    if without.is_empty() {
        tidy(&|_| true)
    } else {
        without
    }
}

fn plain(name: &str) -> String {
    name.replace('.', "").trim().to_lowercase()
}

/// The US state that `region` names, by its name or its code.
fn state(region: &str) -> Option<&'static str> {
    let region = plain(region);
    US_CODES
        .iter()
        .position(|code| code.eq_ignore_ascii_case(&region))
        .map(|at| US_STATES[at])
        .or_else(|| US_STATES.into_iter().find(|name| *name == region))
}

fn in_state(region: &str, result: &Value) -> bool {
    match state(region) {
        Some(state) => {
            result["country_code"] == "US"
                && result["admin1"].as_str().map(plain).as_deref() == Some(state)
        }
        None => in_region(region, result),
    }
}

fn in_region(region: &str, result: &Value) -> bool {
    let region = plain(region);
    let country = result["country_code"].as_str().unwrap_or_default();
    // England, Scotland, Wales and Northern Ireland are regions there.
    let whole_uk = matches!(region.as_str(), "uk" | "britain" | "great britain");
    if (US_NAMES.contains(&region.as_str()) && country == "US") || (whole_uk && country == "GB") {
        return true;
    }
    ["country_code", "country", "admin1", "admin2"]
        .iter()
        .filter_map(|key| result[*key].as_str().map(plain))
        // "Calif." and "Mass." are the start of a name.
        .any(|name| name == region || (region.chars().count() >= 3 && name.starts_with(&region)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn town(name: &str, admin1: &str, code: &str, country: &str, latitude: f64) -> Value {
        json!({"name": name, "admin1": admin1, "country_code": code, "country": country,
               "latitude": latitude, "longitude": 1.0})
    }

    /// The town found when Open-Meteo knows `whole` by exactly these
    /// names and otherwise only lists every town of the name.
    fn find(place: &str, knows: &[&str], towns: &Value) -> Option<String> {
        searches(place).iter().find_map(|search| {
            let known = search.count == MANY || knows.contains(&search.name.as_str());
            search
                .pick(if known { towns } else { &Value::Null })
                .map(|town| town.name)
        })
    }

    #[test]
    fn the_state_or_country_decides_between_towns_of_one_name() {
        let us = "United States";
        let towns = json!({"results": [
            town("Portland", "Oregon", "US", us, 45.5),
            town("Portland", "Maine", "US", us, 43.7),
            town("Portland", "Ontario", "CA", "Canada", 44.7),
            town("Portland", "England", "GB", "United Kingdom", 50.5),
        ]});
        for (place, found) in [
            ("Portland, ME", "Portland, Maine"),
            ("Portland,me", "Portland, Maine"),
            ("Portland ME", "Portland, Maine"),
            ("portland maine", "Portland, Maine"),
            ("Portland, Maine, USA", "Portland, Maine"),
            ("Portland, ME 04101", "Portland, Maine"),
            ("Portland, Ont", "Portland, Ontario"),
            ("Portland, Canada", "Portland, Ontario"),
            ("Portland, UK", "Portland, United Kingdom"),
            ("Portland United Kingdom", "Portland, United Kingdom"),
            ("Portland, USA", "Portland, Oregon"),
            // A country as it is called there: the town is still found.
            ("Portland, Kanada", "Portland, Oregon"),
        ] {
            assert_eq!(find(place, &[], &towns).as_deref(), Some(found), "{place}");
        }
        // Never a town in another state than the one written.
        assert_eq!(find("Portland, TX", &[], &towns), None);
        assert_eq!(find("Portland TX", &[], &towns), None);
        assert_eq!(find("Portland nowhere", &[], &towns), None);
    }

    #[test]
    fn a_name_that_is_known_as_written_is_not_split() {
        let towns = json!({"results": [town("Fort Washington", "Maryland", "US", "", 38.7)]});
        let found = find("Fort  Washington", &["Fort Washington"], &towns);
        assert_eq!(found.as_deref(), Some("Fort Washington, Maryland"));
        assert_eq!(searches("Oslo").len(), 1);
        let first = |place: &str| searches(place)[0].name.clone();
        assert_eq!(first("Port Washington"), "Port Washington");
        assert_eq!(first("Portland ME"), "Portland, ME");
        assert_eq!(searches("90210")[0].name, "90210");
        assert!(searches(" , ").is_empty());
    }

    #[test]
    fn the_name_says_the_state_or_the_country_once() {
        let named = |town: Value| full_name(&town).unwrap();
        assert_eq!(
            named(town("Lisbon", "Lisbon District", "PT", "Portugal", 38.7)),
            "Lisbon, Portugal"
        );
        assert_eq!(
            named(town("Singapore", "", "SG", "Singapore", 1.3)),
            "Singapore"
        );
        assert_eq!(named(json!({"name": "Oslo"})), "Oslo");
    }
}
