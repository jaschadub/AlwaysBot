//! Other agents on this computer at a glance: Claude Code's sessions and
//! the agents of a Symbiont runtime, each with what it is doing, those that
//! wait for the user first. Only watched: nothing here answers an agent,
//! sends it anything or stops it.

use serde_json::Value;

use super::cut;
use super::facts::Item;
use super::feeds::{line, Fetched};
use super::surface::{Slot, Tone, Unit, MAX_CELL};

/// Agents listed of each kind.
const MAX_AGENTS: usize = 30;
/// Finished sessions listed, the newest ones.
const MAX_FINISHED: usize = 5;
const MAX_NAME: usize = 80;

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

/// The sheet. A kind that is not used on this computer is `None`; one that
/// could not be asked says why.
pub fn sheet(
    claude: Option<Result<Value, String>>,
    symbiont: Option<Result<Runtime, String>>,
) -> Fetched {
    let claude = claude.map(|answer| answer.and_then(|answer| sessions(&answer)));
    let symbiont = symbiont.map(|answer| answer.and_then(|answer| runtime(&answer)));
    let waiting = [&claude, &symbiont]
        .into_iter()
        .flatten()
        .flatten()
        .flatten()
        .filter(|agent| agent.group == Group::WaitsForYou)
        .count();
    let answered = [&claude, &symbiont]
        .into_iter()
        .flatten()
        .any(Result::is_ok);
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
    if let Some(symbiont) = symbiont {
        let columns = ["State", "Agent"];
        items.push(table("Symbiont", &columns, symbiont, |agent| {
            vec![agent.state, agent.name]
        }));
    }
    Fetched { title: None, items }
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
    let folder = text("cwd").trim_end_matches(['/', '\\']);
    let place = line(folder.rsplit(['/', '\\']).next().unwrap_or(folder), 60);
    let name = [text("name"), text("id")]
        .into_iter()
        .map(|name| line(name, MAX_NAME))
        .find(|name| !name.is_empty())
        .unwrap_or_else(|| "A session without a name".to_string());
    Agent {
        group,
        name,
        state,
        place,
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
        let fetched = sheet(Some(Ok(claude)), None);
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
        let fetched = sheet(None, Some(Ok(Runtime { agents, held })));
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
        );
        let text = |n: usize| match &fetched.items[n].1 {
            Slot::Text { text } => text.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(text(1), "Nothing is running.");
        assert_eq!(text(2), "Symbiont is not running");
        // No count when nobody answered.
        let fetched = sheet(None, Some(Err("no".into())));
        assert_eq!(fetched.items.len(), 1);
    }
}
