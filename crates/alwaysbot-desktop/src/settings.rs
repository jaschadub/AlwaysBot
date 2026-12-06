//! The settings window's view of the configuration: the handful of things
//! people change, as plain text and switches. Everything else stays as it is
//! in the configuration file.

use std::str::FromStr;

use alwaysbot_core::config::{BrainKind, Config, VoiceEngine};
use alwaysbot_core::dnd::QuietHours;
use alwaysbot_core::persona::Persona;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub name: String,
    pub personality: String,
    pub easter_eggs: bool,
    /// Keep listening after a reply.
    pub follow_up: bool,
    pub brain: String,
    /// The brain to try when the main one is not running; empty for none.
    pub fallback: String,
    /// Address and model for the `direct` brain.
    pub direct_url: String,
    pub direct_model: String,
    pub voice_engine: String,
    /// The voice's name on the speech server.
    pub voice_name: String,
    pub language: String,
    pub wake_threshold: f32,
    pub hotkey: String,
    /// Daily do-not-disturb periods, such as "22:00-07:00, 13:00-14:00".
    pub quiet_hours: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PersonaChoice {
    pub name: &'static str,
    pub summary: &'static str,
    pub personality: &'static str,
}

/// What the window's pickers offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Choices {
    pub brains: Vec<&'static str>,
    pub voice_engines: Vec<&'static str>,
    pub personas: Vec<PersonaChoice>,
}

impl Choices {
    pub fn all() -> Self {
        Self {
            brains: BrainKind::ALL.iter().map(|kind| kind.as_str()).collect(),
            voice_engines: VoiceEngine::ALL.iter().map(|e| e.as_str()).collect(),
            personas: Persona::ALL
                .iter()
                .map(|persona| PersonaChoice {
                    name: persona.as_str(),
                    summary: persona.summary(),
                    personality: persona.personality(),
                })
                .collect(),
        }
    }
}

impl Settings {
    pub fn from_config(config: &Config) -> Self {
        let quiet_hours: Vec<String> = config
            .dnd
            .quiet_hours
            .iter()
            .map(|hours| format!("{}-{}", hours.start, hours.end))
            .collect();
        Self {
            name: config.bot.name.clone(),
            personality: config.bot.personality.clone(),
            easter_eggs: config.bot.easter_eggs,
            follow_up: config.bot.follow_up,
            brain: config.brain.kind.as_str().to_string(),
            fallback: config
                .brain
                .fallback
                .map(|kind| kind.as_str().to_string())
                .unwrap_or_default(),
            direct_url: config.brain.direct.base_url.clone(),
            direct_model: config.brain.direct.model.clone(),
            voice_engine: config.voice.engine.as_str().to_string(),
            voice_name: config.voice.server.voice.clone(),
            language: config.voice.language.clone(),
            wake_threshold: config.voice.wake_threshold,
            hotkey: config.voice.hotkey.clone(),
            quiet_hours: quiet_hours.join(", "),
        }
    }

    /// Writes the settings into `config`. Nothing is changed when any of
    /// them is not acceptable; the error says which and why.
    pub fn apply(&self, config: &mut Config) -> Result<(), String> {
        let mut next = config.clone();

        next.bot.name = self.name.trim().to_string();
        let personality = self.personality.trim();
        if personality.is_empty() {
            return Err("the personality is empty; describe how the bot should behave".to_string());
        }
        next.bot.personality = personality.to_string();
        next.bot.easter_eggs = self.easter_eggs;
        next.bot.follow_up = self.follow_up;

        next.brain.kind = BrainKind::from_str(&self.brain).map_err(|e| e.to_string())?;
        next.brain.fallback = match self.fallback.trim() {
            "" => None,
            kind => Some(BrainKind::from_str(kind).map_err(|e| e.to_string())?),
        };
        let url = self.direct_url.trim();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err("the model address must start with http:// or https://".to_string());
        }
        next.brain.direct.base_url = url.to_string();
        let model = self.direct_model.trim();
        if model.is_empty() {
            return Err("the model name is empty".to_string());
        }
        next.brain.direct.model = model.to_string();

        next.voice.engine = VoiceEngine::ALL
            .into_iter()
            .find(|engine| engine.as_str() == self.voice_engine)
            .ok_or_else(|| format!("unknown voice engine '{}'", self.voice_engine))?;
        let voice = self.voice_name.trim();
        if voice.is_empty() {
            return Err("the voice name is empty".to_string());
        }
        next.voice.server.voice = voice.to_string();
        let language = self.language.trim();
        if language.is_empty() {
            return Err("the language is empty; use a code such as en".to_string());
        }
        next.voice.language = language.to_string();
        next.voice.wake_threshold = self.wake_threshold;
        next.voice.hotkey = self.hotkey.trim().to_string();

        next.dnd.quiet_hours = parse_quiet_hours(&self.quiet_hours)?;

        next.validate().map_err(|e| e.to_string())?;
        *config = next;
        Ok(())
    }
}

fn parse_quiet_hours(text: &str) -> Result<Vec<QuietHours>, String> {
    text.split([',', ';', '\n'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (start, end) = part
                .split_once('-')
                .ok_or_else(|| format!("'{part}' is not a period; write it like 22:00-07:00"))?;
            let hours = QuietHours {
                start: start.trim().to_string(),
                end: end.trim().to_string(),
            };
            hours.validate()?;
            Ok(hours)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_through_the_configuration() {
        let mut config = Config::default();
        config.dnd.quiet_hours = vec![QuietHours {
            start: "22:00".to_string(),
            end: "07:00".to_string(),
        }];
        let before = config.clone();
        let settings = Settings::from_config(&config);
        assert_eq!(settings.quiet_hours, "22:00-07:00");
        assert_eq!(settings.fallback, "");
        settings.apply(&mut config).unwrap();
        assert_eq!(config, before);
    }

    #[test]
    fn changes_reach_the_configuration_and_leave_the_rest_alone() {
        let mut config = Config::default();
        config.memory.history_turns = 3;
        let mut settings = Settings::from_config(&config);
        settings.name = " Pixel ".to_string();
        settings.personality = "You are terse.".to_string();
        settings.brain = "direct".to_string();
        settings.fallback = "claude-code".to_string();
        settings.direct_model = "gemma4:e4b".to_string();
        settings.voice_engine = "piper".to_string();
        settings.voice_name = "am_michael".to_string();
        settings.hotkey = String::new();
        settings.quiet_hours = "22:00 - 07:00; 13:00-14:00".to_string();
        settings.apply(&mut config).unwrap();

        assert_eq!(config.bot.name, "Pixel");
        assert_eq!(config.bot.personality, "You are terse.");
        assert_eq!(config.brain.kind, BrainKind::Direct);
        assert_eq!(config.brain.fallback, Some(BrainKind::ClaudeCode));
        assert_eq!(config.brain.direct.model, "gemma4:e4b");
        assert_eq!(config.voice.engine, VoiceEngine::Piper);
        assert_eq!(config.voice.server.voice, "am_michael");
        assert_eq!(config.voice.hotkey, "");
        assert_eq!(config.dnd.quiet_hours.len(), 2);
        assert_eq!(config.dnd.quiet_hours[0].end, "07:00");
        assert_eq!(config.memory.history_turns, 3);
    }

    #[test]
    fn a_bad_value_changes_nothing_and_says_why() {
        let config = Config::default();
        let reject = |change: fn(&mut Settings), expected: &str| {
            let mut settings = Settings::from_config(&config);
            change(&mut settings);
            let mut edited = config.clone();
            let error = settings.apply(&mut edited).unwrap_err();
            assert!(error.contains(expected), "{error}");
            assert_eq!(edited, config);
        };
        reject(|s| s.name = "  ".to_string(), "name");
        reject(|s| s.personality = String::new(), "personality");
        reject(|s| s.brain = "telepathy".to_string(), "unknown brain");
        reject(|s| s.fallback = s.brain.clone(), "fallback");
        reject(|s| s.direct_url = "localhost:11434".to_string(), "http://");
        reject(|s| s.voice_engine = "opera".to_string(), "voice engine");
        reject(|s| s.wake_threshold = 1.5, "wake_threshold");
        reject(|s| s.quiet_hours = "late".to_string(), "22:00-07:00");
        reject(|s| s.quiet_hours = "25:00-07:00".to_string(), "time of day");
    }

    #[test]
    fn choices_cover_every_brain_engine_and_persona() {
        let choices = Choices::all();
        assert_eq!(choices.brains.len(), BrainKind::ALL.len());
        assert!(choices.voice_engines.contains(&"auto"));
        assert!(choices.personas.iter().any(|p| p.name == "grumpy"));
    }
}
