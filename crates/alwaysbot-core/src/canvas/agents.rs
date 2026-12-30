//! Other agents on this computer at a glance: Claude Code's sessions, the
//! agents of a Symbiont runtime, and the sessions of Codex and Antigravity
//! that were heard of through their hooks, each with what it is doing, those that
//! wait for the user first. Only watched: nothing here answers an agent,
//! sends it anything or stops it.

use chrono::{DateTime, Local, TimeZone};
use serde_json::Value;

use super::cut;
use super::facts::Item;
use super::feeds::{line, when, Fetched};
use super::panel::{Block, Button, Card};
use super::surface::{Slot, Tone, Unit, MAX_CELL};
use crate::agent_hooks::{Doing, Heard, Tool};
use crate::agent_running::{unheard, Running, CAN_LOOK};

/// Agents listed of each kind.
const MAX_AGENTS: usize = 30;
/// Finished sessions listed, the newest ones.
const MAX_FINISHED: usize = 5;
const MAX_NAME: usize = 80;
/// Work without news for this many minutes is called quiet: a long command,
/// or a question the tool does not tell of.
const QUIET: i64 = 5;

/// What an agent is up to; the order is the order on the sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    WaitsForYou,
    Failed,
    Works,
    Idle,
    Finished,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Agent {
    group: Group,
    name: String,
    state: String,
    /// The folder of a session.
    place: String,
    /// When it began, in Unix milliseconds.
    began: i64,
}

/// What a Symbiont runtime said: its agents, and the actions it holds for
/// the user's answer.
#[derive(Debug, Clone, Default)]
pub struct Runtime {
    pub agents: Value,
    pub held: Value,
}

/// Codex or Antigravity on this computer.
#[derive(Debug, Clone)]
pub struct Seen {
    pub tool: Tool,
    /// Its hooks tell AlwaysBot of its sessions.
    pub watched: bool,
    /// It runs those hooks, where that is known.
    pub trusted: Option<bool>,
    pub heard: Vec<Heard>,
    /// The sessions that are open, told of or not.
    pub running: Vec<Running>,
    /// Its hooks file, as the user knows it.
    pub file: String,
}

impl Seen {
    /// What to do so that its sessions say more, if there is anything.
    fn hint(&self, silent: usize) -> Option<String> {
        let name = self.tool.name();
        if !self.watched {
            let first = match silent {
                0 => format!("{name} is not watched, so its sessions do not say what they do."),
                1 => format!("{name} is not watched, so its session does not say what it does."),
                _ => format!("{name} is not watched, so its sessions do not say what they do."),
            };
            return Some(format!(
                "{first} Watching adds AlwaysBot's command to {}. Your own hooks there stay as \
                 they are.",
                self.file
            ));
        }
        if self.trusted == Some(false) {
            return Some(format!(
                "{name} does not run AlwaysBot's hooks yet. Restart {name} and choose to trust \
                 them when it asks, or type /hooks there. Then send it a message."
            ));
        }
        if silent > 0 {
            return Some(format!(
                "\u{201c}Open\u{201d} has not said what it does yet. It does with its next message. If \
                 not, it is from before {name} was watched: close it and start it again."
            ));
        }
        (self.heard.is_empty() && !CAN_LOOK).then(|| {
            format!(
                "No session has said anything yet. One shows up with its next message to {name}."
            )
        })
    }
}

/// The sheet. A kind that is not used on this computer is `None`; one that
/// could not be asked says why.
pub fn sheet(
    claude: Option<Result<Value, String>>,
    symbiont: Option<Result<Runtime, String>>,
    tools: Vec<Seen>,
    now: DateTime<Local>,
) -> Fetched {
    let claude = claude.map(|answer| answer.and_then(|answer| sessions(&answer)));
    let symbiont = symbiont.map(|answer| answer.and_then(|answer| runtime(&answer)));
    let tools: Vec<(Seen, Vec<Agent>, usize)> = tools
        .into_iter()
        .map(|seen| {
            let silent = unheard(&seen.running, &seen.heard);
            let mut agents: Vec<Agent> = seen.heard.iter().map(|one| hooked(one, now)).collect();
            agents.extend(silent.iter().map(|one| open(one, now)));
            (seen, agents, silent.len())
        })
        .collect();
    let waiting = [&claude, &symbiont]
        .into_iter()
        .flatten()
        .flatten()
        .flatten()
        .chain(tools.iter().flat_map(|(_, agents, _)| agents))
        .filter(|agent| agent.group == Group::WaitsForYou)
        .count();
    let answered = [&claude, &symbiont]
        .into_iter()
        .flatten()
        .any(Result::is_ok)
        || tools.iter().any(|(seen, ..)| seen.watched);
    let mut items: Vec<Item> = Vec::new();
    // "0" would be a claim nobody made when no one answered.
    if answered {
        items.push((
            "Waiting for you".to_string(),
            Slot::Metric {
                value: waiting as f64,
                unit: Unit::Count,
                tone: if waiting > 0 {
                    Tone::Caution
                } else {
                    Tone::Neutral
                },
            },
        ));
    }
    if let Some(claude) = claude {
        // The last column wraps, so what can be long stands there.
        let columns = ["State", "Session and folder"];
        items.push(table("Claude Code", &columns, claude, |agent| {
            let name = match agent.place.as_str() {
                "" => agent.name,
                place => format!("{} · {place}", agent.name),
            };
            vec![agent.state, name]
        }));
    }
    for (seen, agents, silent) in tools {
        let columns = ["State", "Folder"];
        let name = seen.tool.name();
        let hint = seen.hint(silent);
        // "Nothing is running" is not known of one that does not tell.
        if !agents.is_empty() || (hint.is_none() && seen.watched) {
            items.push(table(name, &columns, Ok(agents), |agent| {
                vec![agent.state, format!("{} · {}", agent.place, agent.name)]
            }));
        }
        let Some(text) = hint else { continue };
        let mut blocks = vec![Block::Note { text }];
        if !seen.watched {
            blocks.push(Block::Buttons {
                buttons: vec![Button::main(
                    format!("{WATCH}{}", seen.tool.id()),
                    format!("Watch {name}"),
                )],
            });
        }
        let card = Card::new(blocks);
        items.push((format!("About {name}"), Slot::Panel { card }));
    }
    if let Some(symbiont) = symbiont {
        let columns = ["State", "Agent"];
        items.push(table("Symbiont", &columns, symbiont, |agent| {
            vec![agent.state, agent.name]
        }));
    }
    Fetched { title: None, items }
}

/// The start of a button's key that turns the watching of a tool on.
pub const WATCH: &str = "watch:";

/// A session that is open and has not said what it does.
fn open(running: &Running, now: DateTime<Local>) -> Agent {
    let began = Local.timestamp_opt(running.began, 0).single();
    Agent {
        group: Group::Idle,
        name: began
            .filter(|_| running.began > 0)
            .map(|at| when(at, now))
            .unwrap_or_default(),
        state: "Open".to_string(),
        place: folder_name(&running.folder),
        began: running.began * 1000,
    }
}

/// A session known from its hooks. It has no name, so it goes by when it
/// began.
fn hooked(heard: &Heard, now: DateTime<Local>) -> Agent {
    let quiet = (now.timestamp() - heard.at) / 60;
    let long = if quiet >= 60 {
        format!("{} h", quiet / 60)
    } else {
        format!("{quiet} min")
    };
    let (doing, wants) = heard.state();
    let (group, state) = match doing {
        Doing::Asking if wants.is_empty() => (Group::WaitsForYou, "Needs a permission".to_string()),
        Doing::Asking => (
            Group::WaitsForYou,
            format!("Asks to use {}", line(wants, 60)),
        ),
        Doing::Working if quiet >= QUIET => (Group::Works, format!("Quiet for {long}")),
        Doing::Working => (Group::Works, "Working".to_string()),
        Doing::Idle if quiet >= QUIET => (Group::Idle, format!("Idle for {long}")),
        Doing::Idle => (Group::Idle, "Idle".to_string()),
    };
    let began = Local.timestamp_opt(heard.began, 0).single();
    Agent {
        group,
        name: began.map(|at| when(at, now)).unwrap_or_default(),
        state,
        place: folder_name(&heard.folder),
        began: heard.began * 1000,
    }
}

/// The last part of a folder's path.
fn folder_name(path: &str) -> String {
    let path = path.trim_end_matches(['/', '\\']);
    let name = line(path.rsplit(['/', '\\']).next().unwrap_or(path), 60);
    if name.is_empty() {
        "No folder".to_string()
    } else {
        name
    }
}

fn table(
    label: &str,
    columns: &[&str],
    agents: Result<Vec<Agent>, String>,
    row: impl Fn(Agent) -> Vec<String>,
) -> Item {
    let label = label.to_string();
    let text = match agents {
        Ok(agents) if agents.is_empty() => "Nothing is running.".to_string(),
        Ok(mut agents) => {
            // The newest first among those that do the same.
            agents.sort_by_key(|agent| (agent.group, std::cmp::Reverse(agent.began)));
            let mut finished = 0;
            agents.retain(|agent| {
                finished += usize::from(agent.group == Group::Finished);
                agent.group != Group::Finished || finished <= MAX_FINISHED
            });
            agents.truncate(MAX_AGENTS);
            let columns = columns.iter().map(|name| name.to_string()).collect();
            let rows = agents.into_iter().map(row).collect();
            return (label, Slot::Table { columns, rows });
        }
        Err(why) => line(&why, 400),
    };
    (label, Slot::Text { text })
}

/// The sessions in the answer of `claude agents --json --all`.
fn sessions(answer: &Value) -> Result<Vec<Agent>, String> {
    let list = answer
        .as_array()
        .ok_or("Claude Code's list of sessions could not be read")?;
    Ok(list.iter().map(session).collect())
}

fn session(entry: &Value) -> Agent {
    let text = |key: &str| entry[key].as_str().unwrap_or_default();
    let (group, state) = match (text("state"), text("status")) {
        // A prompt that is open right now says the most.
        (_, "waiting") => {
            let state = match text("waitingFor") {
                "permission prompt" => "Needs a permission".to_string(),
                "input needed" => "Asks you something".to_string(),
                "sandbox request" => "Needs a sandbox permission".to_string(),
                "dialog open" => "Has a dialog open".to_string(),
                "" => "Waits for you".to_string(),
                other => format!("Waits: {}", line(other, 60)),
            };
            (Group::WaitsForYou, state)
        }
        ("blocked", _) => (Group::WaitsForYou, "Waits for you".to_string()),
        ("failed", _) => (Group::Failed, "Failed".to_string()),
        ("done", _) => (Group::Finished, "Done".to_string()),
        ("stopped", _) => (Group::Finished, "Stopped".to_string()),
        ("working", _) | (_, "busy") => (Group::Works, "Working".to_string()),
        (_, "idle") => (Group::Idle, "Idle".to_string()),
        (state, status) => {
            let said = if state.is_empty() { status } else { state };
            (Group::Idle, said_or_unknown(said))
        }
    };
    let name = [text("name"), text("id")]
        .into_iter()
        .map(|name| line(name, MAX_NAME))
        .find(|name| !name.is_empty())
        .unwrap_or_else(|| "A session without a name".to_string());
    Agent {
        group,
        name,
        state,
        place: folder_name(text("cwd")),
        began: entry["startedAt"].as_i64().unwrap_or(0),
    }
}

fn said_or_unknown(said: &str) -> String {
    match line(said, 60) {
        said if said.is_empty() => "Unknown".to_string(),
        said => said,
    }
}

/// The agents of a Symbiont runtime. It says of no agent that it waits for
/// a person; what it holds for an answer does.
fn runtime(answer: &Runtime) -> Result<Vec<Agent>, String> {
    let unread = || "Symbiont's list of agents could not be read".to_string();
    let list = answer.agents.as_array().ok_or_else(unread)?;
    let mut held: Vec<(&str, String)> = answer
        .held
        .as_array()
        .ok_or_else(unread)?
        .iter()
        .filter(|entry| matches!(entry["status"].as_str(), None | Some("pending")))
        .map(|entry| {
            let summary = entry["summary"].as_str().unwrap_or_default();
            let state = match summary.strip_prefix("tool_call ") {
                Some(tool) => format!("Asks to use {}", line(tool, 60)),
                None => "Asks for your approval".to_string(),
            };
            (entry["agent_id"].as_str().unwrap_or_default(), state)
        })
        .collect();
    let mut agents: Vec<Agent> = list
        .iter()
        .map(|entry| {
            let id = entry["id"].as_str().unwrap_or_default();
            let name = entry["name"].as_str().unwrap_or_default();
            let mut asks = Vec::new();
            held.retain(|(who, state)| {
                let theirs = !who.is_empty() && (*who == id || *who == name);
                if theirs && !asks.contains(state) {
                    asks.push(state.clone());
                }
                !theirs
            });
            let (group, state) = if asks.is_empty() {
                runtime_state(entry["state"].as_str().unwrap_or_default())
            } else {
                (Group::WaitsForYou, asks.join(", "))
            };
            agent(group, if name.is_empty() { id } else { name }, state)
        })
        .collect();
    // Asked for by an agent that is not listed, such as one that has ended.
    agents.extend(
        held.into_iter()
            .map(|(who, state)| agent(Group::WaitsForYou, who, state)),
    );
    Ok(agents)
}

fn agent(group: Group, name: &str, state: String) -> Agent {
    let name = line(name, MAX_NAME);
    Agent {
        group,
        name: if name.is_empty() {
            "An agent without a name".to_string()
        } else {
            name
        },
        state: cut(&state, MAX_CELL),
        place: String::new(),
        began: 0,
    }
}

fn runtime_state(state: &str) -> (Group, String) {
    let (group, said) = match state {
        "Running" => (Group::Works, "Working"),
        "Created" | "Initializing" => (Group::Works, "Starting"),
        "Terminating" => (Group::Works, "Stopping"),
        "Ready" => (Group::Idle, "Ready"),
        // For a message or an event, not for a person.
        "Waiting" => (Group::Idle, "Waits for work"),
        "Suspended" => (Group::Idle, "Paused"),
        "Failed" => (Group::Failed, "Failed"),
        "Unreachable" => (Group::Failed, "Does not answer"),
        "Completed" => (Group::Finished, "Done"),
        "Terminated" => (Group::Finished, "Stopped"),
        other => return (Group::Idle, said_or_unknown(other)),
    };
    (group, said.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn noon() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 23, 12, 0, 0).unwrap()
    }

    fn rows(item: &Item) -> Vec<Vec<String>> {
        match &item.1 {
            Slot::Table { rows, .. } => rows.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn those_that_wait_for_you_come_first() {
        let at = |hour: i64| 1_798_000_000_000 + hour * 3_600_000;
        let claude = json!([
            {"pid": 1, "cwd": "/home/a/docs", "kind": "interactive", "startedAt": at(9),
             "name": "Docs", "status": "idle"},
            {"cwd": "/home/a/shop/", "kind": "background", "id": "ab12", "startedAt": at(8),
             "state": "working", "status": "busy", "pid": 2},
            {"cwd": "/home/a/shop", "kind": "interactive", "startedAt": at(7), "name": "Pay\nment",
             "status": "waiting", "waitingFor": "permission prompt"},
            {"cwd": "/home/a/api", "kind": "background", "id": "c", "startedAt": at(6),
             "state": "blocked"},
            {"cwd": "/home/a/api", "kind": "background", "id": "d", "startedAt": at(6),
             "state": "done", "status": "idle", "pid": 4},
        ]);
        let fetched = sheet(Some(Ok(claude)), None, Vec::new(), noon());
        assert!(matches!(
            fetched.items[0].1,
            Slot::Metric { value, tone: Tone::Caution, .. } if value == 2.0
        ));
        let rows = rows(&fetched.items[1]);
        let states: Vec<&str> = rows.iter().map(|row| row[0].as_str()).collect();
        assert_eq!(
            states,
            [
                "Needs a permission",
                "Waits for you",
                "Working",
                "Idle",
                "Done"
            ]
        );
        assert_eq!(rows[0][1], "Pay ment · shop");
        assert_eq!(rows[2][1], "ab12 · shop");
        assert_eq!(fetched.items.len(), 2);
    }

    #[test]
    fn sessions_known_from_hooks_have_a_table_each() {
        let one = |doing, wants: &str, ago: i64| Heard {
            tool: Tool::Codex,
            folder: "/home/a/shop".into(),
            doing,
            helpers: Default::default(),
            wants: wants.into(),
            began: noon().timestamp() - 7200,
            at: noon().timestamp() - ago,
            process: None,
        };
        let codex = vec![
            one(Doing::Idle, "", 4000),
            one(Doing::Working, "", 720),
            one(Doing::Asking, "Bash", 720),
        ];
        let fetched = sheet(None, None, vec![seen(codex, &[])], noon());
        assert!(matches!(fetched.items[0].1, Slot::Metric { value, .. } if value == 1.0));
        let rows = rows(&fetched.items[1]);
        let states: Vec<&str> = rows.iter().map(|row| row[0].as_str()).collect();
        assert_eq!(
            states,
            ["Asks to use Bash", "Quiet for 12 min", "Idle for 1 h"]
        );
        assert!(rows[0][1].starts_with("shop · "));
        assert_eq!(fetched.items.len(), 2);
    }

    fn seen(heard: Vec<Heard>, open: &[&str]) -> Seen {
        let running = |folder: &&str| Running {
            folder: folder.to_string(),
            began: noon().timestamp() - 600,
        };
        Seen {
            tool: Tool::Codex,
            watched: true,
            trusted: Some(true),
            heard,
            running: open.iter().map(running).collect(),
            file: "~/.codex/hooks.json".into(),
        }
    }

    /// The words and the buttons under a tool's sessions.
    fn about(item: &Item) -> (String, usize) {
        let Slot::Panel { card } = &item.1 else {
            panic!("{item:?}")
        };
        card.check().unwrap();
        let Block::Note { text } = &card.blocks[0] else {
            panic!("{card:?}")
        };
        (text.clone(), card.blocks.len() - 1)
    }

    #[test]
    fn an_open_session_shows_although_it_said_nothing() {
        let codex = seen(Vec::new(), &["/home/a/shop"]);
        let fetched = sheet(None, None, vec![codex.clone()], noon());
        assert_eq!(rows(&fetched.items[1])[0][0], "Open");
        assert!(rows(&fetched.items[1])[0][1].starts_with("shop · "));
        let (text, buttons) = about(&fetched.items[2]);
        assert!(text.contains("next message") && buttons == 0, "{text}");

        let untrusted = Seen {
            trusted: Some(false),
            ..codex.clone()
        };
        let fetched = sheet(None, None, vec![untrusted], noon());
        assert!(about(&fetched.items[2]).0.contains("/hooks"));

        let off = Seen {
            watched: false,
            trusted: None,
            ..codex
        };
        // No count when nobody can say that they wait.
        let fetched = sheet(None, None, vec![off], noon());
        assert_eq!(rows(&fetched.items[0]).len(), 1);
        let (text, buttons) = about(&fetched.items[1]);
        assert!(
            text.contains("~/.codex/hooks.json") && buttons == 1,
            "{text}"
        );
    }

    #[test]
    fn what_a_runtime_holds_marks_its_agent() {
        let agents = json!([
            {"id": "6f1c", "name": "helper", "state": "Running"},
            {"id": "7a2d", "name": "alwaysbot", "state": "Waiting"},
            {"id": "8b3e", "name": "scout", "state": "Unreachable"},
        ]);
        let held = json!([
            {"id": "1", "agent_id": "alwaysbot", "kind": "tool_call",
             "summary": "tool_call set_light", "status": "pending"},
            {"id": "4", "agent_id": "7a2d", "kind": "tool_call",
             "summary": "tool_call set_light", "status": "pending"},
            {"id": "2", "agent_id": "gone", "kind": "schedule", "summary": "x",
             "status": "pending"},
            {"id": "3", "agent_id": "helper", "kind": "tool_call",
             "summary": "tool_call old", "status": "approved"},
        ]);
        let fetched = sheet(None, Some(Ok(Runtime { agents, held })), Vec::new(), noon());
        assert_eq!(
            rows(&fetched.items[1]),
            [
                ["Asks to use set_light", "alwaysbot"],
                ["Asks for your approval", "gone"],
                ["Does not answer", "scout"],
                ["Working", "helper"],
            ]
        );
    }

    #[test]
    fn one_that_cannot_be_asked_says_why_and_the_other_still_shows() {
        let fetched = sheet(
            Some(Ok(json!([]))),
            Some(Err("Symbiont is not running".into())),
            Vec::new(),
            noon(),
        );
        let text = |n: usize| match &fetched.items[n].1 {
            Slot::Text { text } => text.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(text(1), "Nothing is running.");
        assert_eq!(text(2), "Symbiont is not running");
        // No count when nobody answered.
        let fetched = sheet(None, Some(Err("no".into())), Vec::new(), noon());
        assert_eq!(fetched.items.len(), 1);
    }
}
