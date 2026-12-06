//! One conversational turn, shared by every front end: build the request from
//! memory, stream the brain's reply through the parser, and store the result.

use alwaysbot_core::clock;
use alwaysbot_core::config::Config;
use alwaysbot_core::eggs::{day_notes, local_reply, EggContext};
use alwaysbot_core::memory::{Memory, MemoryError, Role};
use alwaysbot_core::notes;
use alwaysbot_core::prompt::system_prompt;
use alwaysbot_core::reply::{spoken_text, ReplyEvent, ReplyParser};
use chrono::{Local, Timelike};
use tokio::sync::mpsc::unbounded_channel;

use crate::{Brain, BrainError, BrainRequest};

/// How many session summaries are sent along with each request.
const SUMMARIES_IN_PROMPT: usize = 5;

#[derive(Debug, thiserror::Error)]
pub enum TurnError {
    #[error(transparent)]
    Brain(#[from] BrainError),
    #[error(transparent)]
    Memory(#[from] MemoryError),
}

/// Asks the brain to answer `user_text`.
///
/// `on_event` receives each mood, sentence and remembered fact as soon as the
/// stream produces it, so a front end can speak while the brain still writes.
/// The exchange is stored only when the brain succeeds.
pub async fn take_turn(
    brain: &dyn Brain,
    memory: &Memory,
    config: &Config,
    session: &str,
    user_text: &str,
    mut on_event: impl FnMut(&ReplyEvent),
) -> Result<Vec<ReplyEvent>, TurnError> {
    let now = Local::now();
    let eggs = EggContext {
        bot_name: &config.bot.name,
        born: config.bot.born,
        today: now.date_naive(),
        hour: now.hour(),
        entropy: u64::from(now.timestamp_subsec_nanos()),
    };
    let mut parser = ReplyParser::new();
    let mut events = Vec::new();

    let egg = config
        .bot
        .easter_eggs
        .then(|| local_reply(user_text, &eggs))
        .flatten();
    if let Some(reply) = egg {
        // The bot answers this one itself; no brain is asked.
        for event in parser.push(&reply) {
            on_event(&event);
            events.push(event);
        }
    } else {
        let history = memory.recent_turns(config.memory.history_turns)?;
        let facts = memory.facts(config.memory.max_facts)?;
        let summaries = memory.summaries(SUMMARIES_IN_PROMPT)?;
        let first_conversation = history.is_empty() && summaries.is_empty();
        // The clock comes first: every brain knows the time without a tool.
        let mut day = vec![clock::now_note(&now, clock::zone_name().as_deref())];
        day.extend(clock::place_note(&config.bot.location));
        day.extend(day_notes(&eggs, first_conversation));
        let excerpts = notes::search(
            &config.memory.vaults,
            user_text,
            config.memory.note_excerpts,
            config.memory.note_excerpt_chars,
        );
        let request = BrainRequest {
            system: system_prompt(&config.bot, &facts, &summaries, &day, &excerpts),
            history,
            user: user_text.to_string(),
        };

        let (sink, mut chunks) = unbounded_channel::<String>();
        let reply = async {
            let result = brain.reply(&request, &sink).await;
            drop(sink);
            result
        };
        let consume = async {
            while let Some(chunk) = chunks.recv().await {
                for event in parser.push(&chunk) {
                    on_event(&event);
                    events.push(event);
                }
            }
        };
        let (result, ()) = tokio::join!(reply, consume);
        result?;
    }

    for event in parser.finish() {
        on_event(&event);
        events.push(event);
    }

    memory.add_turn(session, Role::User, user_text)?;
    memory.add_turn(session, Role::Bot, &spoken_text(&events))?;
    let writable = || config.memory.vaults.iter().filter(|vault| vault.write);
    for event in &events {
        match event {
            ReplyEvent::Remember(fact) => {
                if memory.remember(fact)? {
                    for vault in writable() {
                        // The vault is a mirror; a failed write must not
                        // lose the reply.
                        let _ = notes::write_fact(vault, fact, eggs.today);
                    }
                }
            }
            ReplyEvent::Forget(what) => {
                for fact in memory.forget_matching(what)? {
                    for vault in writable() {
                        let _ = notes::remove_fact(vault, &fact.text);
                    }
                }
            }
            ReplyEvent::Mood(_) | ReplyEvent::Sentence(_) | ReplyEvent::Trick(_) => {}
        }
    }
    Ok(events)
}

/// Asks the brain for a short summary of a finished session and stores it.
/// `exchanges` is how many exchanges the session had; short sessions are
/// skipped because their turns are still in the recent history.
pub async fn summarise_session(
    brain: &dyn Brain,
    memory: &Memory,
    config: &Config,
    session: &str,
    exchanges: usize,
) -> Result<bool, TurnError> {
    if exchanges < 2 {
        return Ok(false);
    }
    let request = BrainRequest {
        system: "You write one or two plain sentences that summarise a conversation between \
                 a user and their desktop companion, for the companion's own memory. \
                 No tags, no preamble."
            .to_string(),
        history: memory.recent_turns(exchanges)?,
        user: "Summarise our conversation above.".to_string(),
    };
    let (sink, _chunks) = unbounded_channel();
    let summary = brain.reply(&request, &sink).await?;
    let summary = spoken_text(&alwaysbot_core::reply::parse_all(&summary));
    if summary.is_empty() {
        return Ok(false);
    }
    memory.add_summary(session, &summary)?;
    let today = Local::now().date_naive();
    for vault in config.memory.vaults.iter().filter(|vault| vault.write) {
        let _ = notes::write_summary(vault, &summary, today);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alwaysbot_core::Mood;
    use async_trait::async_trait;
    use std::sync::Mutex;
    use tokio::sync::mpsc::UnboundedSender;

    /// Replies with fixed chunks and records the requests it saw.
    struct Scripted {
        chunks: Vec<&'static str>,
        seen: Mutex<Vec<BrainRequest>>,
    }

    impl Scripted {
        fn new(chunks: &[&'static str]) -> Self {
            Self {
                chunks: chunks.to_vec(),
                seen: Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait]
    impl Brain for Scripted {
        fn name(&self) -> &str {
            "scripted"
        }

        async fn reply(
            &self,
            request: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            self.seen.lock().unwrap().push(request.clone());
            if self.chunks.is_empty() {
                return Err(BrainError::failed("scripted", "no reply"));
            }
            for chunk in &self.chunks {
                let _ = sink.send((*chunk).to_string());
            }
            Ok(self.chunks.concat())
        }
    }

    #[tokio::test]
    async fn stores_the_exchange_and_remembered_facts() {
        let brain = Scripted::new(&[
            "[hap",
            "py] Nice to meet you, Sam! [remember: ",
            "name is Sam]",
        ]);
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();

        let mut seen = Vec::new();
        let events = take_turn(&brain, &memory, &config, "s1", "I'm Sam", |e| {
            seen.push(e.clone());
        })
        .await
        .unwrap();

        assert_eq!(events, seen);
        assert_eq!(events[0], ReplyEvent::Mood(Mood::Happy));
        let turns = memory.recent_turns(5).unwrap();
        assert_eq!(turns[0].text, "I'm Sam");
        assert_eq!(turns[1].text, "Nice to meet you, Sam!");
        assert_eq!(memory.facts(5).unwrap()[0].text, "name is Sam");

        // The next request carries the fact and the history.
        take_turn(&brain, &memory, &config, "s1", "hello again", |_| {})
            .await
            .unwrap();
        let requests = brain.seen.lock().unwrap();
        assert!(requests[1].system.contains("- name is Sam"));
        assert_eq!(requests[1].history.len(), 2);
    }

    #[tokio::test]
    async fn easter_eggs_are_answered_without_the_brain() {
        let brain = Scripted::new(&[]);
        let memory = Memory::in_memory().unwrap();
        let mut config = Config::default();

        let events = take_turn(&brain, &memory, &config, "s1", "Do a barrel roll!", |_| {})
            .await
            .unwrap();
        assert!(events.contains(&ReplyEvent::Trick(alwaysbot_core::Trick::Spin)));
        assert!(brain.seen.lock().unwrap().is_empty());
        assert_eq!(memory.recent_turns(5).unwrap().len(), 2);

        // Switched off, the same words go to the brain (which fails here).
        config.bot.easter_eggs = false;
        let result = take_turn(&brain, &memory, &config, "s1", "Do a barrel roll!", |_| {}).await;
        assert!(result.is_err());
        assert_eq!(brain.seen.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn the_first_conversation_is_introduced() {
        let brain = Scripted::new(&["[happy] Hi!"]);
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        take_turn(&brain, &memory, &config, "s1", "hello", |_| {})
            .await
            .unwrap();
        take_turn(&brain, &memory, &config, "s1", "hello again", |_| {})
            .await
            .unwrap();
        let requests = brain.seen.lock().unwrap();
        assert!(requests[0].system.contains("very first conversation"));
        // Every request carries the clock, so no brain has to guess the time.
        assert!(requests[0].system.contains("Right now:\n- It is "));
        assert!(requests[1].system.contains("(UTC"));
        assert!(!requests[1].system.contains("very first conversation"));
    }

    #[tokio::test]
    async fn vault_notes_reach_the_brain_and_facts_are_mirrored() {
        let dir = std::env::temp_dir().join(format!("alwaysbot-vault-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Sourdough.md"), "Feed the starter every 12 hours.").unwrap();
        let mut config = Config::default();
        config.memory.vaults.push(notes::Vault {
            path: dir.clone(),
            write: true,
        });
        let memory = Memory::in_memory().unwrap();

        let brain = Scripted::new(&["[happy] Every 12 hours. [remember: bakes sourdough]"]);
        take_turn(
            &brain,
            &memory,
            &config,
            "s1",
            "how do I feed my sourdough starter?",
            |_| {},
        )
        .await
        .unwrap();
        let system = brain.seen.lock().unwrap()[0].system.clone();
        assert!(system.contains("Note \"Sourdough\": Feed the starter every 12 hours."));
        let mirror = dir.join("AlwaysBot").join("Memory.md");
        assert!(std::fs::read_to_string(&mirror)
            .unwrap()
            .contains("- bakes sourdough ("));

        // Forgetting removes the fact from memory and from the vault.
        let brain = Scripted::new(&["[neutral] Forgotten. [forget: sourdough]"]);
        take_turn(&brain, &memory, &config, "s1", "forget that I bake", |_| {})
            .await
            .unwrap();
        assert!(memory.facts(5).unwrap().is_empty());
        assert!(!std::fs::read_to_string(&mirror)
            .unwrap()
            .contains("sourdough"));

        assert!(summarise_session(&brain, &memory, &config, "s1", 2)
            .await
            .unwrap());
        assert!(
            dir.join("AlwaysBot")
                .join("Journal")
                .read_dir()
                .unwrap()
                .count()
                == 1
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_failed_reply_stores_nothing() {
        let brain = Scripted::new(&[]);
        let memory = Memory::in_memory().unwrap();
        let result = take_turn(&brain, &memory, &Config::default(), "s1", "hi", |_| {}).await;
        assert!(matches!(result, Err(TurnError::Brain(_))));
        assert!(memory.recent_turns(5).unwrap().is_empty());
    }

    #[tokio::test]
    async fn summarises_only_longer_sessions() {
        let brain = Scripted::new(&["[neutral] We talked about tea."]);
        let memory = Memory::in_memory().unwrap();
        let config = Config::default();
        assert!(!summarise_session(&brain, &memory, &config, "s1", 1)
            .await
            .unwrap());
        assert!(summarise_session(&brain, &memory, &config, "s1", 3)
            .await
            .unwrap());
        assert_eq!(memory.summaries(5).unwrap(), ["We talked about tea."]);
    }
}
