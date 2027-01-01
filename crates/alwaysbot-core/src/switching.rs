//! What `/brain` and `/name` change: which brain answers, its model, and
//! the bot's name. Both read and save the configuration; the front ends
//! start over with it when [`Change::changed`] says so.

use crate::commands::Command;
use crate::config::{validate_model, validate_name, BrainConfig, BrainKind, Config};
use crate::endpoints::DirectTarget;
use crate::paths::Paths;
use crate::reply::ReplyEvent;
use crate::{symbiont_setup, Mood};

/// The bot's answer to `/brain` or `/name`, and whether the configuration
/// is another one now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub events: Vec<ReplyEvent>,
    pub changed: bool,
}

impl Change {
    fn new(mood: Mood, said: String, shown: Option<String>, changed: bool) -> Self {
        let mut events = vec![ReplyEvent::Mood(mood), ReplyEvent::Sentence(said)];
        events.extend(shown.map(ReplyEvent::Shown));
        Self { events, changed }
    }

    /// Nothing was changed, and why.
    fn refused(said: impl Into<String>) -> Self {
        Self::new(Mood::Confused, said.into(), None, false)
    }
}

/// Does what `/brain` or `/name` asks. `None` for other commands.
pub fn change(paths: &Paths, command: &Command) -> Option<Change> {
    match command {
        Command::Brain(wanted) => Some(brain(paths, wanted.as_deref(), crate::program::found)),
        Command::Name(wanted) => Some(name(paths, wanted.as_deref())),
        _ => None,
    }
}

/// What a word after `/brain` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Named {
    Kind(BrainKind),
    /// The user's own model server, which the direct brain answers with.
    MyServer,
}

/// The words for each brain, longer ones before their own beginnings.
const NAMES: &[(&str, Named)] = &[
    ("claude code", Named::Kind(BrainKind::ClaudeCode)),
    ("claude-code", Named::Kind(BrainKind::ClaudeCode)),
    ("claude", Named::Kind(BrainKind::ClaudeCode)),
    ("codex", Named::Kind(BrainKind::Codex)),
    ("cursor", Named::Kind(BrainKind::Cursor)),
    ("opencode", Named::Kind(BrainKind::OpenCode)),
    ("open code", Named::Kind(BrainKind::OpenCode)),
    ("symbiont", Named::Kind(BrainKind::Symbiont)),
    ("direct", Named::Kind(BrainKind::Direct)),
    ("local", Named::Kind(BrainKind::Direct)),
    ("my server", Named::MyServer),
    ("my-server", Named::MyServer),
    ("server", Named::MyServer),
];

/// The brain `text` starts with, and the words after it.
fn named(text: &str) -> Option<(Named, &str)> {
    NAMES.iter().find_map(|(name, brain)| {
        let start = text.get(..name.len())?;
        let rest = &text[name.len()..];
        (start.eq_ignore_ascii_case(name)
            && (rest.is_empty() || rest.starts_with(char::is_whitespace)))
        .then(|| (*brain, rest.trim()))
    })
}

fn title(brain: &BrainConfig, kind: BrainKind) -> String {
    match kind {
        BrainKind::Symbiont => "Symbiont".to_string(),
        BrainKind::ClaudeCode => "Claude Code".to_string(),
        BrainKind::Codex => "Codex".to_string(),
        BrainKind::Cursor => "Cursor".to_string(),
        BrainKind::OpenCode => "opencode".to_string(),
        BrainKind::Direct => match brain.direct_target() {
            DirectTarget::Agent(preset) => preset.title().to_string(),
            DirectTarget::MyServer => brain.server.model.clone(),
            DirectTarget::Model => brain.direct.model.clone(),
        },
    }
}

/// "Claude Code with the model haiku, in the cloud".
fn describe(brain: &BrainConfig) -> String {
    let kind = brain.kind;
    let model = match brain.model(kind) {
        "" => String::new(),
        model => format!(" with the model {model}"),
    };
    format!(
        "{}{model}, {}",
        title(brain, kind),
        brain.reach(kind).place()
    )
}

/// The other brains that could answer here, for `/brain` alone.
fn others(paths: &Paths, brain: &BrainConfig, installed: impl Fn(&str) -> bool) -> String {
    let mut names = Vec::new();
    let target = (brain.kind == BrainKind::Direct).then(|| brain.direct_target());
    if target != Some(DirectTarget::Model) {
        names.push(format!("direct ({})", brain.direct.model));
    }
    if target != Some(DirectTarget::MyServer) && !brain.server.base_url.trim().is_empty() {
        names.push(format!("my server ({})", brain.server.model));
    }
    for kind in BrainKind::CLI_AGENTS {
        if kind != brain.kind && agent_found(brain, kind, &installed) {
            names.push(kind.as_str().to_string());
        }
    }
    if brain.kind != BrainKind::Symbiont && symbiont_missing(paths).is_none() {
        names.push("symbiont".to_string());
    }
    let switch = if names.is_empty() {
        "Settings, under Brain, has more to choose from.".to_string()
    } else {
        format!(
            "I could also answer with: {}. Type /brain and a name to switch.",
            names.join(", ")
        )
    };
    format!("{switch} /model and a name picks the model.")
}

fn agent_found(brain: &BrainConfig, kind: BrainKind, installed: impl Fn(&str) -> bool) -> bool {
    brain
        .cli_agent(kind)
        .and_then(|agent| agent.command.first())
        .is_some_and(|program| installed(program))
}

/// Why Symbiont could not answer here, if it could not.
fn symbiont_missing(paths: &Paths) -> Option<String> {
    if !symbiont_setup::supported() {
        return Some(format!(
            "{}. {}",
            symbiont_setup::UNAVAILABLE,
            symbiont_setup::INSTEAD
        ));
    }
    (!paths.symbiont().join("symbiont.toml").exists()).then(|| {
        "Symbiont is not set up yet; run `alwaysbot symbiont init` in a terminal once.".to_string()
    })
}

/// Sets the model of the brain that answers now.
fn set_model(brain: &mut BrainConfig, model: &str) -> Result<(), String> {
    let model = model.trim();
    if model.is_empty() {
        return Err("Name a model after it, like /model haiku.".to_string());
    }
    if brain.kind == BrainKind::Symbiont {
        return Err(
            "Symbiont's model is set in Symbiont's own settings, not from here.".to_string(),
        );
    }
    if brain.kind.is_cli_agent() {
        return brain
            .set_model(brain.kind, model)
            .map_err(|e| format!("I can't use that model: {e}."));
    }
    validate_model(model).map_err(|e| format!("I can't use that model: {e}."))?;
    match brain.direct_target() {
        DirectTarget::Agent(preset) => brain.agent.model = preset.model_for(model),
        DirectTarget::MyServer => brain.server.model = model.to_string(),
        DirectTarget::Model => brain.direct.model = model.to_string(),
    }
    Ok(())
}

/// Makes `named` the brain that answers, or says why it cannot be.
fn switch(
    paths: &Paths,
    brain: &mut BrainConfig,
    named: Named,
    installed: impl Fn(&str) -> bool,
) -> Result<(), String> {
    let kind = match named {
        Named::MyServer => {
            if brain.server.base_url.trim().is_empty() {
                return Err(
                    "You haven't set up a server of your own yet; Settings, under Brain, \
                     does that."
                        .to_string(),
                );
            }
            brain.server.on = true;
            brain.agent.on = false;
            BrainKind::Direct
        }
        Named::Kind(kind) => {
            if kind == BrainKind::Symbiont {
                if let Some(why) = symbiont_missing(paths) {
                    return Err(why);
                }
            }
            if kind.is_cli_agent() && !agent_found(brain, kind, installed) {
                return Err(format!(
                    "{} is not installed here, so it could not answer.",
                    title(brain, kind)
                ));
            }
            if kind == BrainKind::Direct {
                // As `alwaysbot brain set direct`: the server stays saved.
                brain.server.on = false;
                brain.agent.on = false;
            }
            kind
        }
    };
    brain.kind = kind;
    Ok(())
}

/// `/brain`: alone it says what answers. A brain's name switches to it, a
/// model after that name (or after `model`) sets its model, and a model the
/// coding agent in use is known to have may stand alone. Any other single
/// word is refused, so a misspelled brain is not taken for a model.
fn brain(paths: &Paths, wanted: Option<&str>, installed: impl Fn(&str) -> bool) -> Change {
    let mut config = match Config::load(&paths.config()) {
        Ok(config) => config,
        Err(e) => return Change::refused(format!("I couldn't read the settings: {e}.")),
    };
    let wanted = wanted.map(str::trim).filter(|w| !w.is_empty());
    let Some(wanted) = wanted else {
        return Change::new(
            Mood::Neutral,
            format!("I'm answering with {}.", describe(&config.brain)),
            Some(others(paths, &config.brain, installed)),
            false,
        );
    };
    let before = config.brain.clone();
    let model_only = wanted
        .split_once(char::is_whitespace)
        .filter(|(word, _)| word.eq_ignore_ascii_case("model"))
        .map(|(_, rest)| rest.trim());
    let words = model_only.unwrap_or(wanted);
    let known_model = |word: &str| {
        let suggested = before.kind.suggested_models();
        suggested
            .iter()
            .any(|m| !m.name.is_empty() && m.name == word)
    };
    let done = if let Some((named, model)) = named(words) {
        switch(paths, &mut config.brain, named, installed).and_then(|()| {
            if model.is_empty() {
                Ok(())
            } else {
                set_model(&mut config.brain, model)
            }
        })
    } else if model_only.is_some() || known_model(words) {
        set_model(&mut config.brain, words)
    } else {
        Err(format!(
            "I don't know a brain called {}. /brain lists the ones I could use, and /model and \
             a name picks a model.",
            crate::card::plain(words, 40)
        ))
    };
    if let Err(why) = done {
        return Change::refused(why);
    }
    if config.brain == before {
        return Change::new(
            Mood::Happy,
            format!("I'm answering with {} already.", describe(&config.brain)),
            None,
            false,
        );
    }
    // A brain cannot be its own fallback.
    let mut shown = None;
    if config.brain.fallback == Some(config.brain.kind) {
        config.brain.fallback = None;
        shown = Some(
            "It was my fallback too, so there is no fallback now; Settings, under Brain, \
             picks another."
                .to_string(),
        );
    }
    if let Err(e) = config.save(&paths.config()) {
        return Change::refused(format!("I couldn't save that: {e}."));
    }
    Change::new(
        Mood::Happy,
        format!(
            "Okay, from now on I answer with {}.",
            describe(&config.brain)
        ),
        shown,
        true,
    )
}

/// A model that `/brain` or `/model` just picked for the `direct` brain, and
/// the server that has to have it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickedModel {
    /// The server's address, ending in `/v1`.
    pub base_url: String,
    pub api_key_env: String,
    pub model: String,
}

/// What to check after a change from `before` to `after`: the `direct`
/// brain's model and server, when either is new. `None` for other brains and
/// for a personal agent, which keeps its own models.
pub fn picked_model(before: &BrainConfig, after: &BrainConfig) -> Option<PickedModel> {
    let picked = |brain: &BrainConfig| {
        if brain.kind != BrainKind::Direct {
            return None;
        }
        match brain.direct_target() {
            DirectTarget::Agent(_) => None,
            DirectTarget::MyServer => Some(PickedModel {
                base_url: brain.server.base_url.clone(),
                api_key_env: brain.server.api_key_env.clone(),
                model: brain.server.model.clone(),
            }),
            DirectTarget::Model => Some(PickedModel {
                base_url: brain.direct.base_url.clone(),
                api_key_env: brain.direct.api_key_env.clone(),
                model: brain.direct.model.clone(),
            }),
        }
    };
    let now = picked(after)?;
    (picked(before).as_ref() != Some(&now)).then_some(now)
}

/// The answer when the server lacks the model asked for. The caller has put
/// the settings back as they were.
pub fn missing_model(model: &str, listed: &[String]) -> Change {
    let shown = if listed.is_empty() {
        "It has no models I could chat with yet.".to_string()
    } else {
        let mut names: Vec<&str> = listed.iter().map(String::as_str).take(8).collect();
        if listed.len() > names.len() {
            names.push("and more");
        }
        format!("It has: {}.", names.join(", "))
    };
    Change::new(
        Mood::Confused,
        format!(
            "The server doesn't have {}, so I kept everything as it was.",
            crate::card::plain(model, 60)
        ),
        Some(shown),
        false,
    )
}

/// `/name`: alone it says the bot's name; with one, the bot takes it.
fn name(paths: &Paths, wanted: Option<&str>) -> Change {
    let mut config = match Config::load(&paths.config()) {
        Ok(config) => config,
        Err(e) => return Change::refused(format!("I couldn't read the settings: {e}.")),
    };
    let wanted = wanted
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let wanted = wanted.trim_matches(['"', '\'', '“', '”']).trim();
    if wanted.is_empty() {
        return Change::new(
            Mood::Happy,
            format!(
                "I'm {}. Type /name and a new name to change it.",
                config.bot.name
            ),
            None,
            false,
        );
    }
    if let Err(e) = validate_name(wanted) {
        return Change::refused(format!("I can't take that name: {e}."));
    }
    if wanted == config.bot.name {
        return Change::new(Mood::Happy, format!("I'm {wanted} already."), None, false);
    }
    let woke_to = config.bot.wake_phrase();
    config.bot.name = wanted.to_string();
    if let Err(e) = config.save(&paths.config()) {
        return Change::refused(format!("I couldn't save that: {e}."));
    }
    let wakes_to = config.bot.wake_phrase();
    let shown = (wakes_to != woke_to && paths.wake_model(&config).exists()).then(|| {
        format!(
            "\"{woke_to}\" still wakes me until you teach me \"{wakes_to}\" in Settings, \
             under Voice, or with `alwaysbot wake train`."
        )
    });
    Change::new(
        Mood::Excited,
        format!("I like it! I'm {wanted} from now on."),
        shown,
        true,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        Config::default().save(&paths.config()).unwrap();
        (dir, paths)
    }

    fn said(change: &Change) -> String {
        crate::reply::stored_text(&change.events)
    }

    fn saved(paths: &Paths) -> BrainConfig {
        Config::load(&paths.config()).unwrap().brain
    }

    #[test]
    fn brain_alone_says_what_answers_and_what_could() {
        let (_dir, paths) = home();
        let told = brain(&paths, None, |program| program == "codex");
        let text = said(&told);
        assert!(!told.changed);
        assert!(text.contains("on this computer"), "{text}");
        assert!(text.contains("codex") && !text.contains("cursor"), "{text}");
    }

    #[test]
    fn brain_switches_and_says_where_the_new_one_runs() {
        let (_dir, paths) = home();
        let told = brain(&paths, Some("Claude Code opus"), |_| true);
        assert!(told.changed);
        assert!(said(&told).contains("in the cloud"), "{}", said(&told));
        let now = saved(&paths);
        assert_eq!(now.kind, BrainKind::ClaudeCode);
        assert_eq!(now.model(BrainKind::ClaudeCode), "opus");
        assert!(!brain(&paths, Some("claude"), |_| true).changed);

        // A model it is known to have may stand alone; /model takes any.
        assert!(brain(&paths, Some("haiku"), |_| true).changed);
        assert!(brain(&paths, Some("model claude-x-9[1m]"), |_| true).changed);
        assert_eq!(saved(&paths).model(BrainKind::ClaudeCode), "claude-x-9[1m]");
        // `/model` and a brain's name still means the brain.
        assert!(brain(&paths, Some("model direct"), |_| true).changed);
        assert_eq!(saved(&paths).kind, BrainKind::Direct);
        assert!(brain(&paths, Some("direct qwen3:8b"), |_| true).changed);
        assert_eq!(saved(&paths).direct.model, "qwen3:8b");
    }

    #[test]
    fn a_brain_that_could_not_answer_is_refused() {
        let (_dir, paths) = home();
        let before = saved(&paths);
        for wanted in [
            "codex",
            "codx",
            "symbiont",
            "my server",
            "model",
            "model -x",
        ] {
            let told = brain(&paths, Some(wanted), |_| false);
            assert!(!told.changed, "{wanted}: {}", said(&told));
            assert_eq!(told.events[0], ReplyEvent::Mood(Mood::Confused));
        }
        assert_eq!(saved(&paths), before);
    }

    #[test]
    fn my_server_and_the_fallback_follow_a_switch() {
        let (_dir, paths) = home();
        let mut config = Config::default();
        config.brain.server.base_url = "http://gpu-box:11434/v1".to_string();
        config.brain.server.model = "big-model".to_string();
        config.brain.fallback = Some(BrainKind::Codex);
        config.save(&paths.config()).unwrap();
        let told = brain(&paths, Some("my server"), |_| true);
        assert!(told.changed && said(&told).contains("big-model"));
        assert_eq!(saved(&paths).direct_target(), DirectTarget::MyServer);
        assert!(brain(&paths, Some("local"), |_| true).changed);
        let now = saved(&paths);
        assert_eq!(now.direct_target(), DirectTarget::Model);
        assert_eq!(now.server.model, "big-model", "stays saved");
        let told = brain(&paths, Some("codex"), |_| true);
        assert!(said(&told).contains("no fallback now"), "{}", said(&told));
        assert_eq!(saved(&paths).fallback, None);
    }

    #[test]
    fn name_renames_and_says_what_still_wakes_it() {
        let (_dir, paths) = home();
        assert!(said(&name(&paths, None)).contains("I'm Buddy"));
        assert!(!name(&paths, Some("Buddy")).changed);
        assert!(!name(&paths, Some("[Nova]")).changed);
        let long = name(&paths, Some(&"n".repeat(33)));
        assert!(!long.changed && said(&long).contains("at most 32 characters"));
        assert!(name(&paths, Some(&"n".repeat(32))).changed);
        let told = name(&paths, Some("  \"Nova  Two\" "));
        assert!(told.changed && !said(&told).contains("wakes"));
        let config = Config::load(&paths.config()).unwrap();
        assert_eq!(config.bot.name, "Nova Two");
        std::fs::write(paths.wake_model(&config), "taught").unwrap();
        let text = said(&name(&paths, Some("Pixel")));
        assert!(
            text.contains("\"hey nova two\" still wakes me") && text.contains("\"hey pixel\""),
            "{text}"
        );
    }

    #[test]
    fn a_new_direct_model_is_picked_for_checking() {
        let before = BrainConfig::default();
        assert_eq!(picked_model(&before, &before), None);
        let mut after = before.clone();
        after.direct.model = "nosuch:1b".to_string();
        let picked = picked_model(&before, &after).unwrap();
        assert_eq!(picked.model, "nosuch:1b");
        assert_eq!(picked.base_url, before.direct.base_url);
        // Another brain has nothing to check.
        let mut agent = before.clone();
        agent.kind = BrainKind::Codex;
        assert_eq!(picked_model(&before, &agent), None);
    }

    #[test]
    fn a_missing_model_names_what_the_server_has() {
        let listed = vec!["gemma4:e4b".to_string(), "llama3:latest".to_string()];
        let told = missing_model("nosuch:1b", &listed);
        assert!(!told.changed);
        let text = said(&told);
        assert!(text.contains("doesn't have nosuch:1b"), "{text}");
        assert!(text.contains("gemma4:e4b, llama3:latest"), "{text}");
        assert!(said(&missing_model("x", &[])).contains("no models"));
    }
}
