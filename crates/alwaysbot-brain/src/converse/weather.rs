//! An opt-in current-weather lookup for Direct, which has no tool calls.
use crate::brief::{open_meteo, Live};
use alwaysbot_core::activity::{self, AllowedBy, Entry};
use alwaysbot_core::config::{BrainKind, Config};
use alwaysbot_core::memory::{Memory, MemoryError};
use alwaysbot_core::{brief, reach::Reach, units};

const ASK: &str = "Which city and two-letter state code should I check with Open-Meteo?";

// A bare reply must have a region, so the next arbitrary chat message
// cannot silently become a search. Accept US postal codes without a comma.
fn place(text: &str, follow_up: bool) -> Option<String> {
    let valid = |part: &str| {
        (2..=60).contains(&part.len())
            && part.split_whitespace().count() <= 5
            && part
                .chars()
                .all(|c| c.is_alphabetic() || " .'-".contains(c))
    };
    let comma = text.split_once(',');
    if let Some((city, state)) = comma.or_else(|| text.rsplit_once(' ')) {
        let (city, state) = (city.trim(), state.trim());
        // Require the comma for ambiguous words such as "tell me" and "log in".
        if comma.is_none() && matches!(state, "me" | "in" | "or" | "ok" | "hi" | "oh" | "id") {
            return (!follow_up && valid(text)).then(|| text.to_string());
        }
        const STATES: &str = "al ak az ar ca co ct de dc fl ga hi id il in ia ks ky la me md ma mi mn ms mo mt ne nv nh nj nm ny nc nd oh ok or pa ri sc sd tn tx ut vt va wa wv wi wy";
        if valid(city)
            && (STATES.split_whitespace().any(|code| code == state)
                || (!follow_up && comma.is_some() && valid(state)))
        {
            return Some(format!("{city}, {state}"));
        }
    }
    (!follow_up && valid(text)).then(|| text.to_string())
}

pub(super) async fn answer(
    config: &Config,
    memory: &Memory,
    session: &str,
    text: &str,
) -> Result<Option<String>, MemoryError> {
    if !config.brief.chat_weather || config.brain.kind != BrainKind::Direct {
        return Ok(None);
    }
    let text = text
        .trim()
        .trim_end_matches(['?', '.', '!'])
        .trim()
        .to_lowercase()
        .replace('’', "'");
    let (question, location) = text
        .split_once(" in ")
        .map_or((text.as_str(), None), |(q, p)| (q, Some(p)));
    let city = if matches!(
        question.strip_suffix(" today").unwrap_or(question),
        "weather"
            | "what is the weather"
            | "what's the weather"
            | "how's the weather"
            | "how is the weather"
            | "what's the weather like"
            | "what is the weather like"
    ) {
        let Some(location) = location else {
            return Ok(Some(ASK.into()));
        };
        place(location, false)
    } else if config.memory.history_turns > 0 && memory.just_asked(session, ASK)? {
        place(&text, true)
    } else {
        None
    };
    let Some(city) = city else { return Ok(None) };
    activity::record_for(
        memory,
        Entry::new(activity::Kind::Tool, "checked current weather")
            .target("Open-Meteo")
            .reach(Reach::Cloud)
            .allowed_by(AllowedBy::Setting("brief.chat_weather".into())),
    );
    let live = Live::new(memory.folder().unwrap_or_else(|| std::path::Path::new(".")));
    Ok(Some(match open_meteo(&live, &city, &city).await {
        Ok(weather) => {
            let w = weather.in_units(units::for_config(config));
            let unit = if w.fahrenheit {
                "Fahrenheit"
            } else {
                "Celsius"
            };
            format!(
                "In {}, it's {:.0} degrees {unit} and {} right now, according to Open-Meteo.",
                w.place,
                w.now,
                brief::sky(w.code_now)
            )
        }
        Err(_) => {
            "I couldn't get current weather from Open-Meteo. Try again with the city and region."
                .into()
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_follow_up_keeps_the_region_and_ignores_unrelated_messages() {
        assert_eq!(place("pasadena ca", true).as_deref(), Some("pasadena, ca"));
        assert_eq!(place("pasadena, tx", true).as_deref(), Some("pasadena, tx"));
        assert_eq!(
            place("san diego ca", true).as_deref(),
            Some("san diego, ca")
        );
        for other in [
            "cancel",
            "never mind",
            "hello",
            "tell me",
            "no, thanks",
            "password: abc, ca",
            "123 main st, ca",
            "https://example.org",
        ] {
            assert_eq!(place(other, true), None);
        }
    }

    #[tokio::test]
    async fn a_weather_prompt_is_opt_in_and_only_the_next_turn_in_this_session_can_answer() {
        use alwaysbot_core::memory::Role;
        let mut config = Config::default();
        let memory = Memory::in_memory().unwrap();
        let question = "What is the weather?";
        assert_eq!(
            answer(&config, &memory, "chat", question).await.unwrap(),
            None
        );
        config.brief.chat_weather = true;
        let prompt = answer(&config, &memory, "chat", question)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(prompt, ASK);
        memory.add_turn("chat", Role::Bot, &prompt).unwrap();
        assert!(memory.just_asked("chat", ASK).unwrap());
        assert!(!memory.just_asked("other", ASK).unwrap());
        memory.add_turn("chat", Role::User, "never mind").unwrap();
        assert!(!memory.just_asked("chat", ASK).unwrap());
    }
}
