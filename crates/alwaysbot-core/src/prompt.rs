//! Builds the instructions sent to a brain with every request.

use crate::config::BotConfig;
use crate::memory::Fact;
use crate::mood::Mood;

/// The system prompt: who the bot is, how to tag replies, and what it
/// remembers about the user.
pub fn system_prompt(bot: &BotConfig, facts: &[Fact], summaries: &[String]) -> String {
    let moods: Vec<_> = Mood::REPLY_MOODS.iter().map(|m| m.as_str()).collect();
    let mut prompt = format!(
        "You are {name}, a small desktop companion who lives on the user's computer \
         and talks with them out loud.\n\
         {personality}\n\n\
         Your replies are spoken, so write plain sentences without markdown, lists or emoji.\n\
         Start every reply with one mood tag in square brackets that fits it. \
         Allowed tags: {moods}. Example: [happy] Good morning!\n\
         When the user tells you something worth keeping across conversations, such as \
         their name or a preference, add a tag like [remember: the user's name is Sam]. \
         Tags are never read aloud.",
        name = bot.name,
        personality = bot.personality.trim(),
        moods = moods.join(", "),
    );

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
        let prompt = system_prompt(&bot, &facts, &["Talked about tea.".to_string()]);
        assert!(prompt.starts_with("You are Pixel,"));
        assert!(prompt.contains("happy"));
        assert!(!prompt.contains("asleep"));
        assert!(prompt.contains("- likes green tea"));
        assert!(prompt.contains("- Talked about tea."));
    }

    #[test]
    fn omits_empty_memory_sections() {
        let prompt = system_prompt(&BotConfig::default(), &[], &[]);
        assert!(!prompt.contains("What you remember"));
        assert!(!prompt.contains("Earlier conversations"));
    }
}
