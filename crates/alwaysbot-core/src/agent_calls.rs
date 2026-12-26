//! Coding agents calling AlwaysBot: Claude Code, Codex and others start
//! `alwaysbot mcp serve`, an MCP server over stdin and stdout, and through
//! it have the bot hold up a card, say a line or ask the user something.
//!
//! `alwaysbot mcp serve` hands each call to the running desktop app over a
//! local socket (`calls.sock`, see [`crate::control_channel`]), one call
//! per connection: the call as one line of JSON, then [`Line::Waiting`]
//! every second while it is not settled, then one [`Line::Settled`]. A
//! connection that closes takes its call back.
//!
//! Nothing listens on the network. What an agent sends is shown as plain
//! text with the agent's name beside it, and never reaches a brain. The
//! name is the agent's own claim: it is shown, and decides nothing.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::card::{plain, Card, CardIcon, MAX_BIG};
use crate::paths::Paths;
use crate::permissions::{self, Preset};

/// Set for the agents AlwaysBot starts itself as its brain, so their
/// `alwaysbot mcp serve` offers no tools: the bot would call itself.
pub const OWN: &str = "ALWAYSBOT_ASKS";

/// The longest line under a card's value. The agent's name goes before it.
pub const MAX_SMALL: usize = 48;
/// The longest line to say.
pub const MAX_SAY: usize = 240;
/// The longest question.
pub const MAX_QUESTION: usize = 400;
/// Most choices to a question, and the longest one.
pub const MAX_CHOICES: usize = 4;
pub const MAX_CHOICE: usize = 40;
/// The longest answer taken from the user.
pub const MAX_ANSWER: usize = 4000;
/// How long a question stays open, in seconds.
pub const OPEN_SECONDS: u64 = 60 * 60;

/// The standing "always" and "never" for what agents may do. The spaces
/// keep them apart from every tool's name.
pub const CARDS: &str = "cards from coding agents";
pub const LINES: &str = "spoken lines from coding agents";

/// `[agent_calls]` in the configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentCallsConfig {
    /// Let coding agents call AlwaysBot. Off unless the user turns it on.
    pub enabled: bool,
}

impl AgentCallsConfig {
    /// Left out of the file while it is all defaults.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Where the desktop app takes calls.
pub fn socket_path(paths: &Paths) -> PathBuf {
    paths.home.join("calls.sock")
}

/// Who calls, as they say themselves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Caller {
    /// Such as "Claude Code".
    pub name: String,
    /// The name of the folder it works in, to tell two sessions apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

const SOMEONE: &str = "A coding agent";

impl Caller {
    /// From the name an MCP client gives itself and the folder its server
    /// was started in.
    pub fn new(client: &str, folder: Option<&Path>, home: Option<&Path>) -> Caller {
        let lower = client.to_lowercase();
        let name = if lower.contains("claude-code") {
            "Claude Code".to_string()
        } else if lower.contains("codex") {
            "Codex".to_string()
        } else if lower.contains("opencode") {
            "opencode".to_string()
        } else if lower.contains("cursor") {
            "Cursor".to_string()
        } else {
            client.to_string()
        };
        let folder = folder
            .filter(|folder| Some(*folder) != home)
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned());
        Caller { name, folder }.checked("")
    }

    /// The caller with its words made safe to show: plain, short, and not
    /// passing for the bot itself.
    pub fn checked(self, bot: &str) -> Caller {
        let name = plain(&self.name, 30);
        let lower = name.to_lowercase();
        let own = lower == bot.to_lowercase() || lower.contains("alwaysbot");
        Caller {
            name: if name.is_empty() || own {
                SOMEONE.to_string()
            } else {
                name
            },
            folder: self
                .folder
                .map(|folder| plain(&folder, 30))
                .filter(|folder| !folder.is_empty()),
        }
    }

    /// "Claude Code (website)".
    pub fn label(&self) -> String {
        match &self.folder {
            Some(folder) => format!("{} ({folder})", self.name),
            None => self.name.clone(),
        }
    }

    /// Whether this looks like the brain `kind` that is answering now.
    pub fn is_brain(&self, kind: crate::config::BrainKind) -> bool {
        kind.is_cli_agent()
            && self.name.to_lowercase().replace(' ', "-") == kind.as_str().to_lowercase()
    }
}

/// What the agent wants.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Want {
    Card {
        #[serde(default)]
        icon: String,
        big: String,
        #[serde(default)]
        small: String,
    },
    Say {
        text: String,
    },
    Ask {
        question: String,
        #[serde(default)]
        choices: Vec<String>,
    },
}

/// One call, as it goes over the socket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    pub from: Caller,
    pub want: Want,
}

/// `text` as one plain line, or why it cannot be: nothing is cut, so the
/// agent words it again rather than have the user read half a sentence.
fn line(what: &str, text: &str, max: usize) -> Result<String, String> {
    let flat = plain(text, usize::MAX);
    let long = flat.chars().count();
    if flat.is_empty() {
        return Err(format!("{what} is empty"));
    }
    if long > max {
        return Err(format!(
            "{what} has {long} characters; at most {max} fit. Make it shorter"
        ));
    }
    Ok(flat)
}

impl Want {
    /// The same with its text made plain, or what is wrong with it.
    pub fn checked(self) -> Result<Want, String> {
        Ok(match self {
            Want::Card { icon, big, small } => Want::Card {
                icon,
                big: line("`value`", &big, MAX_BIG)?,
                small: match small.trim() {
                    "" => String::new(),
                    small => line("`line`", small, MAX_SMALL)?,
                },
            },
            Want::Say { text } => Want::Say {
                text: line("`text`", &text, MAX_SAY)?,
            },
            Want::Ask { question, choices } => {
                if choices.len() > MAX_CHOICES {
                    return Err(format!("at most {MAX_CHOICES} choices fit"));
                }
                let mut plain: Vec<String> = Vec::new();
                for choice in &choices {
                    let choice = line("a choice", choice, MAX_CHOICE)?;
                    if plain.iter().any(|c| c.eq_ignore_ascii_case(&choice)) {
                        return Err(format!("the choice \"{choice}\" is there twice"));
                    }
                    plain.push(choice);
                }
                Want::Ask {
                    question: line("`question`", &question, MAX_QUESTION)?,
                    choices: plain,
                }
            }
        })
    }

    /// The card to hold up, with who it is from before its line.
    pub fn card(&self, from: &Caller) -> Option<Card> {
        let Want::Card { icon, big, small } = self else {
            return None;
        };
        Some(Card {
            icon: icon.parse().unwrap_or(CardIcon::Info),
            big: big.clone(),
            small: if small.is_empty() {
                format!("from {}", from.name)
            } else {
                format!("{}: {small}", from.name)
            },
        })
    }

    /// The name its standing answer is kept under. A question has none:
    /// the user answers it or puts it away each time.
    pub fn standing_key(&self) -> Option<&'static str> {
        match self {
            Want::Card { .. } => Some(CARDS),
            Want::Say { .. } => Some(LINES),
            Want::Ask { .. } => None,
        }
    }
}

/// Whether a call may go ahead, by the bot's permission preset and the
/// user's standing answers, as for the bot's own tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Allowed {
    /// It may, by a standing "always" or by the preset with this name.
    Yes { standing: bool, preset: String },
    /// Ask the user first.
    Ask,
    /// It may not, for this reason.
    No { standing: bool, why: &'static str },
}

/// Reads the preset and the standing answers. Without a Symbiont project
/// the preset is the default, "open"; a policy the user wrote themselves
/// counts as "ask", as elsewhere.
pub fn allowed(paths: &Paths, want: &Want) -> Allowed {
    let project = paths.symbiont();
    let preset = if project.join(permissions::POLICY_FILE).exists() {
        permissions::current(&project).unwrap_or(Preset::Ask)
    } else {
        Preset::Open
    };
    if !preset.asks() {
        return Allowed::No {
            standing: false,
            why: "the user's permissions are set to \"locked\"",
        };
    }
    let standing = want
        .standing_key()
        .and_then(|key| crate::approval::Standing::load(&paths.standing_answers()).get(key));
    match standing {
        Some(true) => Allowed::Yes {
            standing: true,
            preset: preset.name().to_string(),
        },
        Some(false) => Allowed::No {
            standing: true,
            why: "the user said never to this",
        },
        // The question is the asking.
        None if preset == Preset::Ask && want.standing_key().is_some() => Allowed::Ask,
        None => Allowed::Yes {
            standing: false,
            preset: preset.name().to_string(),
        },
    }
}

/// How the user gave an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Clicked,
    Typed,
    /// Heard through the microphone, so it may be misheard, or said by
    /// someone else.
    Spoken,
}

/// How a call ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Settled {
    /// The card or line is on the screen; `spoken` when it is also said.
    Shown {
        spoken: bool,
    },
    /// Do not disturb or a call: the bot carries it as an envelope.
    Kept,
    Answered {
        answer: String,
        how: How,
    },
    /// The user put the question away without an answer.
    Dismissed,
    /// Nobody answered while the question was open.
    Expired,
    /// The user or their settings said no.
    Refused {
        why: String,
    },
    /// It could not be done now.
    Unavailable {
        why: String,
    },
}

/// A line the desktop app sends back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Line {
    /// Not settled yet. Also how the app finds out that the caller left.
    Waiting,
    Settled(Settled),
}

/// The choice an answer heard through the microphone stands for: the whole
/// of one choice, "first" and the like, or yes or no where one of the
/// choices is that word.
pub fn spoken_choice(heard: &str, choices: &[String]) -> Option<usize> {
    let words = |text: &str| {
        text.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    let heard_words = words(heard);
    if let Some(at) = choices.iter().position(|c| words(c) == heard_words) {
        return Some(at);
    }
    let nth = |names: &[&str]| {
        let said: Vec<&str> = heard_words
            .iter()
            .map(String::as_str)
            .filter(|w| !["the", "one", "option", "number", "please"].contains(w))
            .collect();
        said.len() == 1 && names.contains(&said[0])
    };
    let places: [&[&str]; MAX_CHOICES] = [
        &["first", "1"],
        &["second", "2"],
        &["third", "3"],
        &["fourth", "4"],
    ];
    if let Some(at) = places.iter().position(|names| nth(names)) {
        return (at < choices.len()).then_some(at);
    }
    let yes = crate::approval::answer(heard)?;
    let wanted = if yes { "yes" } else { "no" };
    let mut fits = choices
        .iter()
        .enumerate()
        .filter(|(_, choice)| words(choice).first().is_some_and(|w| w == wanted));
    match (fits.next(), fits.next()) {
        (Some((at, _)), None) => Some(at),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(folder: &tempfile::TempDir) -> Paths {
        Paths {
            home: folder.path().to_path_buf(),
        }
    }

    fn say(text: &str) -> Want {
        Want::Say { text: text.into() }
    }

    #[test]
    fn callers_are_named_plainly_and_cannot_pass_for_the_bot() {
        let home = Path::new("/home/sam");
        let caller = Caller::new(
            "claude-code",
            Some(Path::new("/home/sam/website")),
            Some(home),
        );
        assert_eq!(caller.label(), "Claude Code (website)");
        assert_eq!(
            Caller::new("codex-mcp-client", Some(home), Some(home)).label(),
            "Codex"
        );
        assert_eq!(Caller::new("", None, None).label(), SOMEONE);
        assert_eq!(Caller::new("AlwaysBot", None, None).name, SOMEONE);
        let pretender = Caller {
            name: "Pixel".into(),
            folder: Some("a\u{1b}[31mb".into()),
        };
        let checked = pretender.checked("pixel");
        assert_eq!(checked.name, SOMEONE);
        assert_eq!(checked.folder.as_deref(), Some("ab"));
        assert!(
            Caller::new("claude-code", None, None).is_brain(crate::config::BrainKind::ClaudeCode)
        );
        assert!(!Caller::new("codex-mcp-client", None, None)
            .is_brain(crate::config::BrainKind::ClaudeCode));
    }

    #[test]
    fn text_is_made_plain_and_never_cut() {
        assert_eq!(
            say("  Tests\n\u{1b}[31mpass  ").checked(),
            Ok(say("Tests pass"))
        );
        assert!(say(" \n").checked().is_err());
        let error = say(&"a".repeat(MAX_SAY + 1)).checked().unwrap_err();
        assert!(error.contains("shorter"), "{error}");
        let ask = |choices: &[&str]| Want::Ask {
            question: "Which?".into(),
            choices: choices.iter().map(|c| c.to_string()).collect(),
        };
        assert!(ask(&["Yes", "No"]).checked().is_ok());
        assert!(ask(&["Yes", "yes"]).checked().is_err());
        assert!(ask(&["1", "2", "3", "4", "5"]).checked().is_err());
    }

    #[test]
    fn a_card_says_who_it_is_from() {
        let from = Caller::new("codex", None, None);
        let card = |icon: &str, small: &str| {
            Want::Card {
                icon: icon.into(),
                big: "42 pass".into(),
                small: small.into(),
            }
            .card(&from)
            .unwrap()
        };
        assert_eq!(card("check", "2 skipped").small, "Codex: 2 skipped");
        assert_eq!(card("check", "").small, "from Codex");
        assert_eq!(card("rocket", "").icon, CardIcon::Info);
    }

    #[test]
    fn the_preset_and_standing_answers_decide() {
        let folder = tempfile::tempdir().unwrap();
        let paths = paths(&folder);
        let ask = Want::Ask {
            question: "Go on?".into(),
            choices: Vec::new(),
        };
        let open = Allowed::Yes {
            standing: false,
            preset: "open".into(),
        };
        // No Symbiont project: the default preset.
        assert_eq!(allowed(&paths, &say("hi")), open);
        permissions::apply(&paths.symbiont(), Preset::Ask).unwrap();
        assert_eq!(allowed(&paths, &say("hi")), Allowed::Ask);
        assert!(matches!(allowed(&paths, &ask), Allowed::Yes { .. }));

        let file = paths.standing_answers();
        let mut standing = crate::approval::Standing::load(&file);
        standing.set(LINES, true);
        standing.set(CARDS, false);
        standing.save(&file).unwrap();
        assert!(matches!(
            allowed(&paths, &say("hi")),
            Allowed::Yes { standing: true, .. }
        ));
        let card = Want::Card {
            icon: String::new(),
            big: "1".into(),
            small: String::new(),
        };
        assert!(matches!(
            allowed(&paths, &card),
            Allowed::No { standing: true, .. }
        ));

        permissions::apply(&paths.symbiont(), Preset::Locked).unwrap();
        assert!(matches!(allowed(&paths, &say("hi")), Allowed::No { .. }));
        assert!(matches!(allowed(&paths, &ask), Allowed::No { .. }));
        // The user's own policy counts as "ask".
        std::fs::write(
            paths.symbiont().join(permissions::POLICY_FILE),
            "permit(principal, action, resource) when { true };",
        )
        .unwrap();
        standing.forget(LINES);
        standing.save(&file).unwrap();
        assert_eq!(allowed(&paths, &say("hi")), Allowed::Ask);
    }

    #[test]
    fn a_spoken_answer_must_be_one_of_the_choices() {
        let choices: Vec<String> = ["Yes, delete it", "No", "Later"]
            .iter()
            .map(|c| c.to_string())
            .collect();
        assert_eq!(spoken_choice("Later.", &choices), Some(2));
        assert_eq!(spoken_choice("yes please", &choices), Some(0));
        assert_eq!(spoken_choice("no", &choices), Some(1));
        assert_eq!(spoken_choice("the second one", &choices), Some(1));
        assert_eq!(spoken_choice("fourth", &choices), None);
        assert_eq!(spoken_choice("and later we went home", &choices), None);
        let two_yes = vec!["Yes, all".to_string(), "Yes, one".to_string()];
        assert_eq!(spoken_choice("yes", &two_yes), None);
        assert_eq!(spoken_choice("yes", &["Staging".to_string()]), None);
    }

    #[test]
    fn lines_survive_the_socket() {
        for line in [
            Line::Waiting,
            Line::Settled(Settled::Answered {
                answer: "Staging".into(),
                how: How::Clicked,
            }),
            Line::Settled(Settled::Kept),
        ] {
            let text = serde_json::to_string(&line).unwrap();
            assert!(!text.contains('\n'));
            assert_eq!(serde_json::from_str::<Line>(&text).unwrap(), line);
        }
    }
}
