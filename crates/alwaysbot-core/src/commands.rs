//! Chat commands: words typed with a slash in front, such as `/clear`.
//!
//! The bot handles these itself in every chat (the desktop face, the pet,
//! the terminal face and `alwaysbot chat`). They never reach a brain, so a
//! coding agent cannot mistake them for its own commands.

use std::fmt::Display;

use chrono::{DateTime, TimeZone};

use crate::mood::Trick;
use crate::paths::Paths;
use crate::Config;

/// A chat command the user typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Start the conversation fresh. Saved facts and summaries stay.
    Clear,
    /// Turn the private conversation on or off: while it is on nothing
    /// new is saved.
    Private,
    /// Switch between text-only chat (no microphone, no spoken replies)
    /// and voice. The front ends that have a voice handle it themselves.
    TextOnly,
    /// List the commands.
    Help,
    /// Do a move: one of the character's own, such as `/move kick`, or a
    /// trick everyone has, such as `/move dance`. Without a name, any.
    Move(Option<String>),
    /// Show the activity log: what the bot did on the user's behalf. The
    /// desktop opens its window; elsewhere the reply says how many things
    /// and where to look.
    Activity,
    /// Show everything remembered about the user, with where it came from.
    Known,
    /// Turn the microphone off, or on again. The front ends that have a
    /// microphone handle it themselves.
    Mute,
    /// Do-not-disturb: on or off by itself, or with what follows, such as
    /// `30m`, `until 3pm`, `on` or `off`. Front ends turn it into words
    /// with [`as_words`] and answer it as "dnd for 30 minutes" is answered.
    Dnd(Option<String>),
    /// Switch between the simple window and the pet. Desktop only.
    Pet,
    /// The morning brief, now. Desktop only; `alwaysbot brief` elsewhere.
    Brief,
    /// List the characters, or choose one by its id or name.
    Character(Option<String>),
    /// Forget what the words describe, everywhere it was saved.
    Forget(Option<String>),
    /// List reminders; with `clear`, cancel them; with other words, set
    /// one. Answered as the same request in words is, see [`as_words`].
    Reminders(Option<String>),
    /// List watches; with `stop` and words, stop one; with a name or
    /// address, watch for mail from them. Answered as the same request in
    /// words is, see [`as_words`].
    Watches(Option<String>),
    /// Ask about a part of the screen. Desktop only.
    Screen,
    /// Open the canvas, where answers stay as sheets. Desktop only.
    Canvas,
    /// Open the settings window. Desktop only.
    Settings,
    /// Say what answers, or switch the brain or its model; see
    /// [`crate::switching`]. `/model x` arrives as `model x`.
    Brain(Option<String>),
    /// Run the checks of `alwaysbot doctor` and say what is missing.
    Doctor,
    /// Answer the last message again, in place of the answer it got.
    Retry,
    /// Put the last answer on the clipboard.
    Copy,
    /// Cut off the reply, spoken or still being written. The front ends
    /// do it themselves.
    Stop,
    /// Save a fact, word for word.
    Remember(Option<String>),
    /// Look something up on the web.
    Search(Option<String>),
    /// Say the bot's name, or give it a new one.
    Name(Option<String>),
    /// Which AlwaysBot this is.
    Version,
    /// Leave the chat; in the desktop app, quit AlwaysBot.
    Quit,
    /// A slash word the bot does not know, without its slash.
    Unknown(String),
}

/// One chat command as `/help` and the chat's suggestion list show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct CommandInfo {
    /// The command with its slash, such as `/clear`.
    pub name: &'static str,
    /// Other words that do the same, with their slash.
    pub aliases: &'static [&'static str],
    /// What may follow the command, such as `[30m, until 3pm, off]`, or
    /// empty when nothing does. The chats leave a space after filling in
    /// a command that takes something.
    pub takes: &'static str,
    /// What it does, in a few words.
    pub what: &'static str,
}

/// Every chat command, in the order `/help` and the suggestion list show
/// them. `parse`, `/help` and the chats' completion all read this list, so
/// a new command only needs adding here (and a `Command` for it).
pub const COMMANDS: [CommandInfo; 28] = [
    CommandInfo {
        name: "/clear",
        aliases: &["/reset", "/new"],
        takes: "",
        what: "starts our conversation fresh; what you asked me to remember stays",
    },
    CommandInfo {
        name: "/retry",
        aliases: &["/again"],
        takes: "",
        what: "answers your last message again, in place of the answer it got",
    },
    CommandInfo {
        name: "/copy",
        aliases: &[],
        takes: "",
        what: "puts my last answer on the clipboard",
    },
    CommandInfo {
        name: "/stop",
        aliases: &["/hush"],
        takes: "",
        what: "cuts me off, while I talk or while I think",
    },
    CommandInfo {
        name: "/search",
        aliases: &["/web"],
        takes: "<what>",
        what: "looks something up on the web, like /search tide times in Porto",
    },
    CommandInfo {
        name: "/private",
        aliases: &["/incognito"],
        takes: "",
        what: "turns a private conversation on or off; while it is on I save nothing",
    },
    CommandInfo {
        name: "/text",
        aliases: &["/textonly", "/text-only", "/typing"],
        takes: "",
        what: "switches to typing only, with the microphone closed and my replies not \
               spoken, or back to voice",
    },
    CommandInfo {
        name: "/mute",
        aliases: &["/unmute", "/mic"],
        takes: "",
        what: "turns the microphone off, or back on",
    },
    CommandInfo {
        name: "/dnd",
        aliases: &["/quiet", "/donotdisturb"],
        takes: "[30m, until 3pm, off]",
        what: "do not disturb: no wake word and no talking, for a while or until you \
               turn it off; alone it switches on or off",
    },
    CommandInfo {
        name: "/remember",
        aliases: &[],
        takes: "<what>",
        what: "saves something for good, word for word, like /remember my bike is a Brompton",
    },
    CommandInfo {
        name: "/forget",
        aliases: &[],
        takes: "<what>",
        what: "forgets what you name everywhere I saved it, like /forget my address",
    },
    CommandInfo {
        name: "/known",
        aliases: &["/aboutme", "/remembered"],
        takes: "",
        what: "shows everything I remember about you and where it came from, to change \
               or delete",
    },
    CommandInfo {
        name: "/activity",
        aliases: &["/log", "/done"],
        takes: "",
        what: "shows what I did for you: searches, tools, files, messages that left this \
               computer, and which permission allowed each",
    },
    CommandInfo {
        name: "/reminders",
        aliases: &["/remind", "/alarms", "/timers"],
        takes: "[clear, or a new one]",
        what: "lists your reminders; /reminders clear cancels them, and /remind 5pm call \
               Sam sets one",
    },
    CommandInfo {
        name: "/watches",
        aliases: &["/watch", "/alerts"],
        takes: "[a name, calendar, or stop and a name]",
        what: "lists what I watch for you; /watch Dana tells you when mail from Dana \
               arrives, /watch calendar before each event, and /watches stop Dana ends that",
    },
    CommandInfo {
        name: "/brief",
        aliases: &["/morning"],
        takes: "",
        what: "gives you the morning brief now",
    },
    CommandInfo {
        name: "/screen",
        aliases: &["/screenshot"],
        takes: "",
        what: "asks about a part of your screen you pick; I ask before I look",
    },
    CommandInfo {
        name: "/canvas",
        aliases: &["/sheets"],
        takes: "",
        what: "opens the canvas, where answers stay as sheets you can work with",
    },
    CommandInfo {
        name: "/move",
        aliases: &["/trick"],
        takes: "[name]",
        what: "shows off one of my moves; add its name, like /move dance, or leave it \
               out and I pick",
    },
    CommandInfo {
        name: "/character",
        aliases: &["/char", "/look"],
        takes: "[name]",
        what: "lists the characters I can be, or switches to one, like /character tux",
    },
    CommandInfo {
        name: "/name",
        aliases: &["/rename"],
        takes: "[new name]",
        what: "gives me a new name, like /name Nova",
    },
    CommandInfo {
        name: "/brain",
        aliases: &["/model"],
        takes: "[name]",
        what: "says what answers you and where it runs, or switches it, like /brain codex; \
               /model and a name picks its model",
    },
    CommandInfo {
        name: "/pet",
        aliases: &["/roam"],
        takes: "",
        what: "switches between the pet that roams your screen and the simple window",
    },
    CommandInfo {
        name: "/settings",
        aliases: &["/preferences", "/prefs"],
        takes: "",
        what: "opens the settings window",
    },
    CommandInfo {
        name: "/doctor",
        aliases: &[],
        takes: "",
        what: "checks that everything I need is in place and says what is missing",
    },
    CommandInfo {
        name: "/version",
        aliases: &["/about"],
        takes: "",
        what: "says which AlwaysBot this is",
    },
    CommandInfo {
        name: "/quit",
        aliases: &["/exit"],
        takes: "",
        what: "ends this chat; in the desktop app it quits AlwaysBot",
    },
    CommandInfo {
        name: "/help",
        aliases: &["/commands"],
        takes: "",
        what: "shows this list",
    },
];

/// The commands that what is typed so far could become, for completion:
/// `typed` must start with a slash and be a single word. A command matches
/// when its name or one of its aliases starts with the word, ignoring case.
pub fn suggest(typed: &str) -> Vec<&'static CommandInfo> {
    let Some(word) = typed.strip_prefix('/') else {
        return Vec::new();
    };
    if word.chars().any(char::is_whitespace) {
        return Vec::new();
    }
    let word = word.to_ascii_lowercase();
    COMMANDS
        .iter()
        .filter(|info| {
            std::iter::once(info.name)
                .chain(info.aliases.iter().copied())
                .any(|name| name[1..].starts_with(&word))
        })
        .collect()
}

/// Reads `text` as a command. Only a message that is a single slash word,
/// such as `/clear` or `/Help`, is one; `/usr/bin is a folder` or `/` are
/// ordinary messages for the brain.
pub fn parse(text: &str) -> Option<Command> {
    let text = text.trim();
    if let Some((word, rest)) = text.split_once(char::is_whitespace) {
        // Only a few commands take words after them.
        let info = known(word.strip_prefix('/')?)?;
        let rest = rest.trim();
        return match info.name {
            "/move" => {
                let name = rest.to_ascii_lowercase();
                (!name.contains(char::is_whitespace)).then_some(Command::Move(Some(name)))
            }
            "/dnd" => Some(Command::Dnd(Some(rest.to_string()))),
            "/character" => Some(Command::Character(Some(rest.to_string()))),
            "/forget" => Some(Command::Forget(Some(rest.to_string()))),
            "/reminders" => Some(Command::Reminders(Some(rest.to_string()))),
            "/watches" => Some(Command::Watches(Some(rest.to_string()))),
            // "/model x" names a model even where x is not one we know.
            "/brain" if word.eq_ignore_ascii_case("/model") => {
                Some(Command::Brain(Some(format!("model {rest}"))))
            }
            "/brain" => Some(Command::Brain(Some(rest.to_string()))),
            "/remember" => Some(Command::Remember(Some(rest.to_string()))),
            "/search" => Some(Command::Search(Some(rest.to_string()))),
            "/name" => Some(Command::Name(Some(rest.to_string()))),
            _ => None,
        };
    }
    let word = text.strip_prefix('/')?;
    if word.is_empty()
        || !word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    Some(match known(word).map(|info| info.name) {
        Some("/clear") => Command::Clear,
        Some("/help") => Command::Help,
        Some("/private") => Command::Private,
        Some("/text") => Command::TextOnly,
        Some("/move") => Command::Move(None),
        Some("/activity") => Command::Activity,
        Some("/known") => Command::Known,
        Some("/mute") => Command::Mute,
        Some("/dnd") => Command::Dnd(None),
        Some("/pet") => Command::Pet,
        Some("/brief") => Command::Brief,
        Some("/character") => Command::Character(None),
        Some("/forget") => Command::Forget(None),
        Some("/reminders") => Command::Reminders(None),
        Some("/watches") => Command::Watches(None),
        Some("/screen") => Command::Screen,
        Some("/canvas") => Command::Canvas,
        Some("/settings") => Command::Settings,
        Some("/brain") => Command::Brain(None),
        Some("/doctor") => Command::Doctor,
        Some("/retry") => Command::Retry,
        Some("/copy") => Command::Copy,
        Some("/stop") => Command::Stop,
        Some("/remember") => Command::Remember(None),
        Some("/search") => Command::Search(None),
        Some("/name") => Command::Name(None),
        Some("/version") => Command::Version,
        Some("/quit") => Command::Quit,
        _ => Command::Unknown(word.to_ascii_lowercase()),
    })
}

/// The listed command that `word` (without its slash) names, by name or
/// alias, ignoring case.
fn known(word: &str) -> Option<&'static CommandInfo> {
    let word = word.to_ascii_lowercase();
    COMMANDS.iter().find(|info| {
        std::iter::once(info.name)
            .chain(info.aliases.iter().copied())
            .any(|name| name[1..] == word)
    })
}

/// `/dnd` and `/reminders` put in the words that ask for the same, so
/// they are answered exactly as asking in words is: "/dnd 30m" is "dnd
/// for 30 minutes", "/reminders clear" is "cancel all reminders" and
/// "/remind 5pm call Sam" is "remind me 5pm call Sam". `dnd_on` says
/// whether do-not-disturb is on now, for `/dnd` alone. `None` for other
/// commands.
pub fn as_words(command: &Command, dnd_on: bool) -> Option<String> {
    match command {
        Command::Dnd(asked) => {
            let asked = asked.as_deref().unwrap_or("").trim().to_lowercase();
            Some(match asked.as_str() {
                "" if dnd_on => "dnd off".to_string(),
                "" | "on" => "dnd".to_string(),
                "off" | "stop" | "end" | "done" => "dnd off".to_string(),
                _ if ["for ", "until ", "till ", "til "]
                    .iter()
                    .any(|p| asked.starts_with(p)) =>
                {
                    format!("dnd {asked}")
                }
                _ => match short_span(&asked) {
                    Some(span) => format!("dnd for {span}"),
                    None => format!("dnd until {asked}"),
                },
            })
        }
        Command::Reminders(asked) => {
            let asked = asked.as_deref().unwrap_or("").trim();
            Some(match asked.to_lowercase().as_str() {
                "" | "list" | "show" => "what are my reminders".to_string(),
                "clear" | "cancel" | "delete" | "off" | "none" | "stop" => {
                    "cancel all reminders".to_string()
                }
                _ => format!("remind me {asked}"),
            })
        }
        Command::Watches(asked) => {
            let asked = asked.as_deref().unwrap_or("").trim();
            let lower = asked.to_lowercase();
            Some(match lower.as_str() {
                "" | "list" | "show" => "what are you watching".to_string(),
                "clear" | "stop" | "off" | "none" => "stop all watches".to_string(),
                "calendar" | "meetings" | "events" => {
                    "alert me 10 minutes before my meetings".to_string()
                }
                _ => match ["stop ", "remove ", "cancel ", "delete "]
                    .iter()
                    .find_map(|p| asked.get(p.len()..).filter(|_| lower.starts_with(p)))
                {
                    Some(which) => format!("stop watching {}", which.trim()),
                    None => format!("alert me when mail arrives from {asked}"),
                },
            })
        }
        _ => None,
    }
}

/// "30m", "45 min", "2h", "1hr" as "30 minutes", "45 minutes", "2 hours".
fn short_span(text: &str) -> Option<String> {
    let digits: String = text.chars().take_while(char::is_ascii_digit).collect();
    let count: u32 = digits.parse().ok()?;
    let unit = match text[digits.len()..].trim() {
        "m" | "min" | "mins" | "minute" | "minutes" => "minute",
        "h" | "hr" | "hrs" | "hour" | "hours" => "hour",
        _ => return None,
    };
    Some(format!(
        "{count} {unit}{}",
        if count == 1 { "" } else { "s" }
    ))
}

/// Questions that open the activity log, said or typed in plain words.
const ACTIVITY_ASKS: &[&str] = &[
    "what have you done today",
    "what did you do today",
    "what have you done for me today",
    "what did you do for me today",
    "what have you been doing",
    "what have you been doing today",
    "show activity",
    "show your activity",
    "show me your activity",
    "show me the activity",
    "show the activity log",
    "show me the activity log",
    "show activity log",
    "open the activity log",
    "open activity log",
    "activity log",
];

/// Questions that open "what I know about you".
const KNOWN_ASKS: &[&str] = &[
    "what do you know about me",
    "what do you remember about me",
    "what have you remembered about me",
    "what have you learned about me",
    "what did you learn about me",
    "show what you know about me",
    "show me what you know about me",
    "show what you remember about me",
    "show me what you remember about me",
];

/// Words that may come before such a question without changing it.
const LEAD_INS: &[&str] = &["hey", "ok", "okay", "so", "please", "can", "you", "could"];

/// Reads a plain question as [`Command::Activity`] or [`Command::Known`],
/// such as "What have you done today?" or "what do you know about me".
/// Only the question itself counts, with at most a greeting or the bot's
/// name in front and "please" around it, so a longer message that merely
/// contains the words still goes to the brain.
pub fn asked_for(text: &str, bot_name: &str) -> Option<Command> {
    let lower = text.to_lowercase();
    let name = bot_name.to_lowercase();
    let mut words: Vec<&str> = lower
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .collect();
    while let Some(first) = words.first() {
        if LEAD_INS.contains(first) || (!name.is_empty() && *first == name) {
            words.remove(0);
        } else {
            break;
        }
    }
    while words.last().is_some_and(|w| *w == "please" || *w == "now") {
        words.pop();
    }
    let said = words.join(" ");
    if ACTIVITY_ASKS.contains(&said.as_str()) {
        Some(Command::Activity)
    } else if KNOWN_ASKS.contains(&said.as_str()) {
        Some(Command::Known)
    } else {
        None
    }
}

/// The bot's own answer to a command, with a mood tag. `count` is how many
/// messages `/clear` removed; for `/private` it is 1 when the private
/// conversation is now on and 0 when it is now off.
pub fn reply(command: &Command, count: usize) -> String {
    let cleared = count;
    match command {
        Command::Private if count > 0 => "[neutral] This conversation is private now. \
             I won't save anything we say: no conversation log, no facts, no summaries, \
             nothing in your notes. I still know what was saved before. \
             To end it, type /private again (in the desktop app, the tray menu \
             has End the private conversation too)."
            .to_string(),
        Command::Private => "[happy] The private conversation is over and what we said in \
             it is gone. From now on I save our conversation again."
            .to_string(),
        // Only reached where there is no voice to switch, such as
        // `alwaysbot chat`; the faces and the pet answer it themselves.
        Command::TextOnly => "[neutral] We are typing here already, so there is nothing to \
             switch. In the desktop face, the pet and the terminal face, /text turns my \
             microphone and my voice off or on again; `alwaysbot text-only on` does it \
             from a terminal."
            .to_string(),
        Command::Clear if cleared == 0 => "[happy] We were already starting fresh. \
             There was nothing to clear, and what you asked me to remember is still saved."
            .to_string(),
        Command::Clear => "[happy] Fresh start! I cleared our conversation, so I won't see \
             any of it again. What you asked me to remember is still saved."
            .to_string(),
        Command::Help => {
            // One command a line, as a list.
            let list: Vec<String> = COMMANDS
                .iter()
                .map(|info| match info.takes {
                    "" => format!("- {} {}", info.name, info.what),
                    takes => format!("- {} {takes} {}", info.name, info.what),
                })
                .collect();
            format!(
                "[happy] Here is what you can type:\n{}\nAnything else you just say to me.",
                list.join("\n")
            )
        }
        Command::Move(name) => move_reply(name.as_deref(), &[], &[], 0),
        Command::Activity if count == 0 => "[neutral] I haven't done anything on your \
             behalf today. `alwaysbot activity` lists everything I recorded, and the desktop \
             face opens it in a window."
            .to_string(),
        Command::Activity => format!(
            "[neutral] I did {count} {} on your behalf today. `alwaysbot activity --today` \
             lists them with the permission that allowed each, and the desktop face opens \
             them in a window.",
            if count == 1 { "thing" } else { "things" }
        ),
        Command::Known => format!(
            "[neutral] I remember {count} {} about you. `alwaysbot memory show` lists each \
             with where it came from; `alwaysbot memory edit` and `memory forget` change or \
             delete them, and the desktop face opens them in a window.",
            if count == 1 { "thing" } else { "things" }
        ),
        // The rest are answered by the front ends that can; these are the
        // answers where they cannot, such as `alwaysbot chat`.
        Command::Mute => "[neutral] There's no microphone in this chat. /mute works in the \
             desktop app and the terminal face."
            .to_string(),
        Command::Dnd(_) => "[confused] I didn't get that. Try /dnd, /dnd 30m, /dnd until 3pm \
             or /dnd off."
            .to_string(),
        Command::Reminders(_) => "[confused] I didn't get that. Try /reminders, /reminders \
             clear or /remind 5pm call Sam."
            .to_string(),
        Command::Watches(_) => "[neutral] Watches run in the desktop app. Here, \
             `alwaysbot watch list` shows them and `alwaysbot watch mail <name>` adds one."
            .to_string(),
        Command::Pet => {
            "[neutral] The pet lives in the desktop app; /pet switches to it there.".to_string()
        }
        Command::Brief => "[neutral] The morning brief comes in the desktop app. \
             `alwaysbot brief` prints it here."
            .to_string(),
        Command::Screen => "[neutral] Screen questions work in the desktop app, where you \
             pick the part of the screen."
            .to_string(),
        Command::Canvas => "[neutral] The canvas is a window of the desktop app. Here, \
             `alwaysbot canvas list` shows what is on it."
            .to_string(),
        Command::Settings => "[neutral] The settings window is part of the desktop app. Here \
             they are in config.toml in AlwaysBot's folder, and `alwaysbot doctor` checks them."
            .to_string(),
        Command::Forget(_) => {
            "[neutral] Tell me what to forget, like /forget my address.".to_string()
        }
        Command::Character(_) => "[neutral] /character lists the characters I can be, and \
             /character and a name switches."
            .to_string(),
        Command::Brain(_) => "[neutral] /brain says what answers you, and /brain and a name \
             switches."
            .to_string(),
        Command::Name(_) => "[neutral] /name and a new name renames me.".to_string(),
        Command::Doctor => "[neutral] `alwaysbot doctor` runs the checks.".to_string(),
        Command::Retry => "[neutral] There's nothing I can try again right now. If it was \
             about a file or a picture, hand it to me once more."
            .to_string(),
        Command::Copy => "[neutral] I haven't answered anything yet, so there's nothing to \
             copy."
            .to_string(),
        Command::Stop => "[neutral] I wasn't saying anything.".to_string(),
        Command::Remember(_) => "[neutral] Tell me what to remember, like /remember my bike \
             is a Brompton."
            .to_string(),
        Command::Search(_) => "[neutral] Tell me what to look up, like /search tide times in \
             Porto."
            .to_string(),
        Command::Version => format!(
            "[happy] I'm running AlwaysBot {}.",
            crate::build_info::VERSION
        ),
        Command::Quit => "[neutral] There's no chat open here to leave.".to_string(),
        Command::Unknown(word) => {
            format!("[confused] I don't know /{word}. Type /help to see the commands I understand.")
        }
    }
}

/// What `/character` does: without a name it lists the characters; with
/// one (its id or its name, ignoring case) it makes that character the
/// pet's and saves it. Returns the answer, with a mood tag, and the id of
/// the character chosen, if one was.
pub fn character(paths: &Paths, wanted: Option<&str>) -> (String, Option<String>) {
    let (packs, _) = crate::character::available(paths);
    let mut config = match Config::load(&paths.config()) {
        Ok(config) => config,
        Err(e) => return (format!("[sad] I couldn't read the settings: {e}."), None),
    };
    let now = packs
        .iter()
        .find(|pack| pack.id == config.bot.character)
        .map_or_else(
            || crate::character::DEFAULT.to_string(),
            |pack| pack.manifest.name.clone(),
        );
    let wanted = wanted.map(str::trim).filter(|w| !w.is_empty());
    let Some(wanted) = wanted else {
        let names: Vec<String> = packs
            .iter()
            .filter(|pack| pack.id != config.bot.character)
            .map(|pack| format!("{} ({})", pack.manifest.name, pack.id))
            .collect();
        let text = if names.is_empty() {
            format!("[happy] I'm {now}, the only character here for now.")
        } else {
            format!(
                "[happy] I'm {now}. I could also be {}. Type /character and a name to \
                 switch.",
                names.join(", ")
            )
        };
        return (text, None);
    };
    let squash = |text: &str| -> String {
        text.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let key = squash(wanted);
    let Some(pack) = packs
        .iter()
        .find(|pack| squash(&pack.id) == key || squash(&pack.manifest.name) == key)
    else {
        return (
            format!(
                "[confused] I don't know a character called {}. /character lists them, and \
                 the character store in the settings has more.",
                crate::card::plain(wanted, 40)
            ),
            None,
        );
    };
    if pack.id == config.bot.character {
        return (format!("[happy] I'm {} already.", pack.manifest.name), None);
    }
    config.bot.character = pack.id.clone();
    if let Err(e) = config.save(&paths.config()) {
        return (format!("[sad] I couldn't save that: {e}."), None);
    }
    (
        format!("[excited] Ta-da! I'm {} now.", pack.manifest.name),
        Some(pack.id.clone()),
    )
}

/// The bot's answer to `/move`: the move's tag and a word, or why it
/// cannot. `moves` are the character's own and `lines` what it says as it
/// starts one (neutral words without any); `pick` chooses the move when no
/// name was given, and the line. Only the pet shows a character's own moves.
pub fn move_reply(name: Option<&str>, moves: &[String], lines: &[String], pick: u64) -> String {
    let tricks: Vec<&str> = Trick::OFFERED.iter().map(|t| t.as_str()).collect();
    let mut all: Vec<&str> = moves.iter().map(String::as_str).collect();
    all.extend(&tricks);
    let chosen = match name {
        None => {
            // Its own moves first: those are what a character is for.
            let from = if moves.is_empty() {
                &all[..]
            } else {
                &all[..moves.len()]
            };
            from[(pick % from.len() as u64) as usize]
        }
        Some(name) => match all.iter().find(|known| **known == name) {
            Some(known) => known,
            None if crate::moves::name_ok(name) || name.parse::<Trick>().is_ok() => {
                return format!(
                    "[confused] I don't know a move called {name}. I can do: {}.",
                    all.join(", ")
                );
            }
            None => return "[confused] A move's name is one word, like /move dance.".to_string(),
        },
    };
    if moves.iter().any(|own| own == chosen) {
        let line = crate::lines::move_line(lines, chosen, pick);
        format!("[excited] [trick: {chosen}] {line}")
    } else {
        format!("[happy] [trick: {chosen}] Watch this!")
    }
}

/// What a front end with a voice says after switching text-only chat on
/// or off. `voice_back` says whether voice is coming back right away; it
/// does not where the voice files are missing or the face was started
/// without voice.
pub fn text_only_note(on: bool, voice_back: bool) -> String {
    match (on, voice_back) {
        (true, _) => "text-only chat is on: the microphone is closed and replies are not \
             spoken. Type /text again to turn voice back on."
            .to_string(),
        (false, true) => "text-only chat is off: voice is coming back".to_string(),
        (false, false) => "text-only chat is off; voice comes back once it is set up \
             (`alwaysbot doctor` says what is missing) and the face was not started \
             without it"
            .to_string(),
    }
}

/// Tells the bot that this conversation is private, so it does not promise
/// to remember anything.
pub const PRIVATE_NOTE: &str = "This conversation is private: AlwaysBot saves nothing \
    of it, not the messages, not facts, not summaries. Do not use [remember] tags and \
    do not promise to remember anything. If asked, say the conversation is private and \
    that /private ends it.";

/// Tells the bot that the user cleared the conversation `at`, so it knows
/// why it sees nothing older and can say so when asked.
pub fn cleared_note<Tz: TimeZone>(at: &DateTime<Tz>, now: &DateTime<Tz>) -> String
where
    Tz::Offset: Display,
{
    let when = if at.date_naive() == now.date_naive() {
        crate::hours::time(at)
    } else {
        format!("{}, {}", at.format("%a %-d %b"), crate::hours::time(at))
    };
    format!(
        "The user cleared your conversation at {when} with /clear, so you only see what \
         was said since then. That is expected. If they ask whether it was cleared, say \
         yes. What you remember about them was kept."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_questions_open_the_activity_log_and_what_is_known() {
        for text in [
            "What have you done today?",
            "hey Pixel, what have you done today",
            "show activity",
            "Show me the activity log please",
        ] {
            assert_eq!(asked_for(text, "Pixel"), Some(Command::Activity), "{text}");
        }
        for text in [
            "What do you know about me?",
            "Pixel what do you remember about me",
        ] {
            assert_eq!(asked_for(text, "Pixel"), Some(Command::Known), "{text}");
        }
        for text in [
            "what have you done today about the taxes I mentioned",
            "tell me what you know about me and my dog",
            "activity",
            "",
        ] {
            assert_eq!(asked_for(text, "Pixel"), None, "{text}");
        }
        assert_eq!(parse("/activity"), Some(Command::Activity));
        assert_eq!(parse("/log"), Some(Command::Activity));
        assert_eq!(parse("/known"), Some(Command::Known));
        assert_eq!(parse("/aboutme"), Some(Command::Known));
    }

    #[test]
    fn reads_slash_words() {
        assert_eq!(parse("/clear"), Some(Command::Clear));
        assert_eq!(parse("  /CLEAR \n"), Some(Command::Clear));
        assert_eq!(parse("/reset"), Some(Command::Clear));
        assert_eq!(parse("/help"), Some(Command::Help));
        assert_eq!(parse("/Private"), Some(Command::Private));
        assert_eq!(parse("/text"), Some(Command::TextOnly));
        assert_eq!(parse("/text-only"), Some(Command::TextOnly));
        assert_eq!(parse("/?"), None, "only letters, digits, - and _");
        assert_eq!(
            parse("/compact"),
            Some(Command::Unknown("compact".to_string()))
        );
    }

    #[test]
    fn every_listed_name_and_alias_is_understood() {
        for info in &COMMANDS {
            for name in std::iter::once(info.name).chain(info.aliases.iter().copied()) {
                assert!(name.starts_with('/'), "{name}");
                assert!(
                    !matches!(parse(name), None | Some(Command::Unknown(_))),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn suggests_commands_for_what_is_typed() {
        let names = |typed: &str| -> Vec<&str> { suggest(typed).iter().map(|i| i.name).collect() };
        assert_eq!(names("/").len(), COMMANDS.len());
        assert_eq!(
            names("/c"),
            ["/clear", "/copy", "/canvas", "/character", "/help"],
            "/commands is /help's alias"
        );
        assert_eq!(
            names("/d"),
            ["/dnd", "/activity", "/doctor"],
            "/done is /activity's alias"
        );
        assert_eq!(names("/CL"), ["/clear"]);
        assert_eq!(names("/res"), ["/clear"]);
        assert_eq!(names("/typ"), ["/text"]);
        assert!(names("/zzz").is_empty());
        assert!(names("clear").is_empty());
        assert!(names("/clear now").is_empty());
    }

    #[test]
    fn ordinary_messages_are_not_commands() {
        assert_eq!(parse("clear"), None);
        assert_eq!(parse("please /clear"), None);
        assert_eq!(parse("/clear the table"), None);
        assert_eq!(parse("/move over please"), None);
        assert_eq!(parse("/move"), Some(Command::Move(None)));
        assert_eq!(
            parse("/Trick  Kick "),
            Some(Command::Move(Some("kick".into())))
        );
        assert_eq!(parse("/usr/bin"), None);
        assert_eq!(parse("/"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn reads_the_commands_that_take_words() {
        assert_eq!(parse("/mute"), Some(Command::Mute));
        assert_eq!(parse("/unmute"), Some(Command::Mute));
        assert_eq!(parse("/dnd"), Some(Command::Dnd(None)));
        assert_eq!(
            parse("/dnd until 3 pm"),
            Some(Command::Dnd(Some("until 3 pm".into())))
        );
        assert_eq!(parse("/pet"), Some(Command::Pet));
        assert_eq!(parse("/brief"), Some(Command::Brief));
        assert_eq!(parse("/screen"), Some(Command::Screen));
        assert_eq!(parse("/settings"), Some(Command::Settings));
        assert_eq!(parse("/canvas"), Some(Command::Canvas));
        assert_eq!(parse("/character"), Some(Command::Character(None)));
        assert_eq!(
            parse("/char Professor Hoot"),
            Some(Command::Character(Some("Professor Hoot".into())))
        );
        assert_eq!(parse("/forget"), Some(Command::Forget(None)));
        assert_eq!(
            parse("/forget my home address"),
            Some(Command::Forget(Some("my home address".into())))
        );
        assert_eq!(parse("/reminders"), Some(Command::Reminders(None)));
        assert_eq!(
            parse("/remind 5pm call Sam"),
            Some(Command::Reminders(Some("5pm call Sam".into())))
        );
        // Commands that take nothing are still ordinary messages with words.
        assert_eq!(parse("/mute the music"), None);
        assert_eq!(parse("/stop doing that"), None);
        assert_eq!(parse("/quit smoking tips"), None);
        assert_eq!(parse("/brain"), Some(Command::Brain(None)));
        assert_eq!(parse("/model"), Some(Command::Brain(None)));
        assert_eq!(
            parse("/brain codex"),
            Some(Command::Brain(Some("codex".into())))
        );
        assert_eq!(
            parse("/Model gpt-6-luna"),
            Some(Command::Brain(Some("model gpt-6-luna".into())))
        );
        assert_eq!(
            parse("/remember my bike is a Brompton"),
            Some(Command::Remember(Some("my bike is a Brompton".into())))
        );
        assert_eq!(
            parse("/web tide times"),
            Some(Command::Search(Some("tide times".into())))
        );
        assert_eq!(
            parse("/rename Nova"),
            Some(Command::Name(Some("Nova".into())))
        );
        assert_eq!(parse("/again"), Some(Command::Retry));
        assert_eq!(parse("/hush"), Some(Command::Stop));
        assert_eq!(parse("/exit"), Some(Command::Quit));
        // Enter on "/q" fills in a suggestion; it never quits by itself.
        assert_eq!(parse("/q"), Some(Command::Unknown("q".into())));
        assert_eq!(parse("/settings are confusing"), None);
    }

    #[test]
    fn dnd_and_reminders_become_the_words_that_ask_for_them() {
        let words = |text: &str, on: bool| as_words(&parse(text).unwrap(), on);
        assert_eq!(words("/dnd", false).as_deref(), Some("dnd"));
        assert_eq!(words("/dnd", true).as_deref(), Some("dnd off"));
        assert_eq!(words("/dnd on", true).as_deref(), Some("dnd"));
        assert_eq!(words("/quiet off", true).as_deref(), Some("dnd off"));
        assert_eq!(
            words("/dnd 30m", false).as_deref(),
            Some("dnd for 30 minutes")
        );
        assert_eq!(words("/dnd 1h", false).as_deref(), Some("dnd for 1 hour"));
        assert_eq!(
            words("/dnd 2 hrs", false).as_deref(),
            Some("dnd for 2 hours")
        );
        assert_eq!(
            words("/dnd until 3pm", false).as_deref(),
            Some("dnd until 3pm")
        );
        assert_eq!(words("/dnd 3pm", false).as_deref(), Some("dnd until 3pm"));
        assert_eq!(
            words("/reminders", false).as_deref(),
            Some("what are my reminders")
        );
        assert_eq!(
            words("/reminders clear", false).as_deref(),
            Some("cancel all reminders")
        );
        assert_eq!(
            words("/remind in 10 minutes to stretch", false).as_deref(),
            Some("remind me in 10 minutes to stretch")
        );
        assert_eq!(words("/mute", false), None);
        // The words are ones the chores and reminders really understand.
        let now = chrono::Local::now();
        for text in [
            "/dnd",
            "/dnd 30m",
            "/dnd 2h",
            "/dnd off",
            "/dnd for 45 minutes",
        ] {
            let said = words(text, false).unwrap();
            assert!(
                crate::chores::understand(&said, now).is_some(),
                "{text} -> {said}"
            );
        }
        for text in [
            "/reminders",
            "/reminders clear",
            "/remind in 10 minutes to stretch",
        ] {
            let said = words(text, false).unwrap();
            assert!(
                crate::reminders::understand(&said, now).is_some(),
                "{text} -> {said}"
            );
        }
    }

    #[test]
    fn character_lists_and_switches() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        Config::default().save(&paths.config()).unwrap();
        let (list, chosen) = character(&paths, None);
        assert!(list.contains("(ferris)") && chosen.is_none(), "{list}");
        let (line, chosen) = character(&paths, Some("FERRIS"));
        assert_eq!(chosen.as_deref(), Some("ferris"), "{line}");
        assert_eq!(
            Config::load(&paths.config()).unwrap().bot.character,
            "ferris"
        );
        assert!(character(&paths, Some("ferris")).0.contains("already"));
        let (line, chosen) = character(&paths, Some("nobody here"));
        assert!(chosen.is_none() && line.contains("don't know"), "{line}");
    }

    #[test]
    fn move_answers_with_the_moves_tag() {
        let own = ["kick".to_string(), "flurry".to_string()];
        assert_eq!(
            move_reply(Some("kick"), &own, &["Hi-yah! My {move}.".into()], 0),
            "[excited] [trick: kick] Hi-yah! My kick."
        );
        // Without lines of its own, the words fit any character.
        let neutral = move_reply(Some("kick"), &own, &[], 0);
        assert!(neutral.starts_with("[excited] [trick: kick] ") && !neutral.contains("Hi-yah"));
        assert!(move_reply(Some("dance"), &own, &[], 0).contains("[trick: dance]"));
        assert!(move_reply(None, &own, &[], 1).contains("[trick: flurry]"));
        assert!(move_reply(None, &[], &[], 7).contains("[trick: "));
        let unknown = move_reply(Some("backflip"), &own, &[], 0);
        assert!(unknown.starts_with("[confused]") && unknown.contains("kick, flurry, spin"));
        assert!(!move_reply(Some("<b>"), &own, &[], 0).contains("<b>"));
        assert!(reply(&Command::Move(Some("kick".into())), 0).contains("don't know"));
    }

    #[test]
    fn the_cleared_note_says_when() {
        use chrono::Utc;
        let at = Utc.with_ymd_and_hms(2026, 12, 6, 14, 5, 0).unwrap();
        let note = cleared_note(&at, &(at + chrono::Duration::minutes(3)));
        assert!(
            note.contains("cleared your conversation at 2:05 PM"),
            "{note}"
        );
        let note = cleared_note(&at, &(at + chrono::Duration::days(1)));
        assert!(note.contains("at Sun 6 Dec, 2:05 PM"), "{note}");
    }

    #[test]
    fn answers_in_the_first_person_with_a_mood() {
        let cleared = reply(&Command::Clear, 6);
        assert!(cleared.starts_with("[happy] "));
        assert!(cleared.contains("I cleared our conversation"));
        assert!(cleared.contains("remember is still saved"));
        assert!(reply(&Command::Clear, 0).contains("nothing to clear"));
        assert!(reply(&Command::Help, 0).contains("/clear starts our conversation fresh"));
        let unknown = reply(&Command::Unknown("compact".to_string()), 0);
        assert!(unknown.contains("/compact") && unknown.contains("/help"));
        assert!(reply(&Command::Private, 1).contains("won't save anything"));
        assert!(reply(&Command::Private, 0).contains("save our conversation again"));
        assert!(reply(&Command::Help, 0).contains("/private"));
        assert!(reply(&Command::Help, 0).contains("/text switches to typing only"));
        assert!(reply(&Command::TextOnly, 0).contains("alwaysbot text-only on"));
        assert!(text_only_note(true, false).contains("/text again"));
        for text in [cleared, reply(&Command::Help, 0)] {
            assert!(!text.contains("the user"), "{text}");
        }
    }
}
