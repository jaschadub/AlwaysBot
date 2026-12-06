//! Builds the instructions sent to a brain with every request.

use crate::config::BotConfig;
use crate::memory::Fact;
use crate::mood::{Mood, Trick};

/// The system prompt: who the bot is, how to tag replies, what it remembers
/// about the user, and `notes` about today (see [`crate::eggs::day_notes`]).
pub fn system_prompt(
    bot: &BotConfig,
    facts: &[Fact],
    summaries: &[String],
    notes: &[String],
) -> String {
    let moods: Vec<_> = Mood::REPLY_MOODS.iter().map(|m| m.as_str()).collect();
    let tricks: Vec<_> = Trick::ALL.iter().map(|t| t.as_str()).collect();
    let mut prompt = format!(
        "You are {name}, a small desktop companion who lives on the user's computer \
         and talks with them out loud.\n\
         {personality}\n\n\
         Your replies are spoken, so write plain sentences without markdown, lists or emoji.\n\
         Start every reply with one mood tag in square brackets that fits it. \
         Allowed tags: {moods}. Example: [happy] Good morning!\n\
         When the user tells you something worth keeping across conversations, such as \
         their name or a preference, add a tag like [remember: the user's name is Sam].\n\
         You have a body on screen and can do a small trick with a tag like [trick: wiggle]. \
         Allowed tricks: {tricks}. Use one only now and then, when it fits the moment.\n\
         Tags are never read aloud. Stay in character, and have fun with it.",
        name = bot.name,
        personality = bot.personality.trim(),
        moods = moods.join(", "),
        tricks = tricks.join(", "),
    );

    if !notes.is_empty() {
        prompt.push_str("\n\nRight now:");
        for note in notes {
            prompt.push_str("\n- ");
            prompt.push_str(note);
        }
    }

    if !facts.is_empty() {
        prompt.push_str("\n\nWhat you remember about the user:");
        for fact in facts {
            prompt.push_str("\n- ");
            prompt.push_str(&fact.text);
        }
    }
    if !summaries.is_empty() {
        prompt.push_str("\n\nEarlier conversations, oldest first:");
        for summary in summaries {
            prompt.push_str("\n- ");
            prompt.push_str(summary);
        }
    }
    prompt
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn includes_name_moods_and_memory() {
        let bot = BotConfig {
            name: "Pixel".to_string(),
            ..BotConfig::default()
        };
        let facts = [Fact {
            id: 1,
            text: "likes green tea".to_string(),
            at: Utc::now(),
        }];
        let prompt = system_prompt(
            &bot,
            &facts,
            &["Talked about tea.".to_string()],
            &["It is your birthday.".to_string()],
        );
        assert!(prompt.starts_with("You are Pixel,"));
        assert!(prompt.contains("happy"));
        assert!(!prompt.contains("asleep"));
        assert!(prompt.contains("- likes green tea"));
        assert!(prompt.contains("- Talked about tea."));
        assert!(prompt.contains("- It is your birthday."));
        assert!(prompt.contains("wiggle"));
    }

    #[test]
    fn omits_empty_memory_sections() {
        let prompt = system_prompt(&BotConfig::default(), &[], &[], &[]);
        assert!(!prompt.contains("What you remember"));
        assert!(!prompt.contains("Earlier conversations"));
        assert!(!prompt.contains("Right now"));
    }
}
