//! Lookups on the web that Symbiont holds for AlwaysBot to answer.
//!
//! A search or a page's address carries words the model chose. That is fine
//! until the same reply has read something of the user's: then the words
//! could be theirs, put there by a page or a file that talked the model into
//! it. Symbiont's policies see one call at a time, so the tools that send
//! words out carry `human_approval` and AlwaysBot, which can read the run's
//! journal, says yes by itself as long as the reply read nothing private.
//! Otherwise the question goes to the user like any other.
//!
//! Every doubt (no journal, a call that is not in it, an unknown tool) leaves
//! the question to the user.

use std::future::Future;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use alwaysbot_core::approval::Standing;
use alwaysbot_core::permissions::{self, Preset};
use serde_json::Value;

use crate::approvals::{SymbiontGate, Verdict};

/// How often the journals are looked at while a reply is on its way.
const LOOK_EVERY: Duration = Duration::from_millis(200);
/// How many times the runtime is asked for a call its journal shows, which
/// is written a moment before the call is held. The runtime answers 100
/// requests a minute, and the front end asks as well.
const TRIES: u32 = 5;
/// A journal larger than this is not read; one reply writes far less.
const MAX_JOURNAL_BYTES: u64 = 8 * 1024 * 1024;
/// A run that wrote nothing for this long is not waiting for an answer.
const MAX_QUIET: Duration = Duration::from_secs(10 * 60);

/// Prompts being answered that carry the user's own notes or files.
static PRIVATE_PROMPTS: AtomicUsize = AtomicUsize::new(0);

/// While this lives, a prompt with the user's own notes or files in it is
/// being answered, so no lookup runs by itself. It cannot be told which run
/// belongs to which prompt, so it counts for all of them.
pub struct PrivatePrompt(());

impl PrivatePrompt {
    pub fn new() -> Self {
        PRIVATE_PROMPTS.fetch_add(1, Ordering::SeqCst);
        Self(())
    }
}

impl Default for PrivatePrompt {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for PrivatePrompt {
    fn drop(&mut self) {
        PRIVATE_PROMPTS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What AlwaysBot does with a held call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ruling {
    /// A lookup in a reply that read nothing private: it runs by itself.
    Runs,
    /// A lookup after private reading: the user is asked, and told why.
    AfterPrivate,
    /// Any other call: the user is asked.
    Ask,
}

/// Rules on one entry of Symbiont's list of held calls to `tool`.
pub(crate) fn rule(project: &Path, standing: &Standing, tool: &str, entry: &Value) -> Ruling {
    if matches!(
        permissions::current(project),
        Some(Preset::Ask | Preset::Locked)
    ) || !permissions::looks_up_online(project, tool)
    {
        return Ruling::Ask;
    }
    if PRIVATE_PROMPTS.load(Ordering::SeqCst) > 0 || !read_nothing_private(project, entry) {
        return Ruling::AfterPrivate;
    }
    // "Never use this tool" still holds.
    if standing.get(tool) == Some(false) {
        return Ruling::Ask;
    }
    Ruling::Runs
}

/// Whether the run of the held call in `entry` used only tools that read
/// public things before the model asked for the call.
fn read_nothing_private(project: &Path, entry: &Value) -> bool {
    let snapshot = &entry["context_snapshot"];
    let call = &snapshot["invocation"]["action"]["ToolCall"];
    let (Some(agent), Some(step), Some(_)) = (
        entry["agent_id"].as_str(),
        snapshot["iteration"].as_u64(),
        call["call_id"].as_str(),
    ) else {
        return false;
    };
    // The same call can be in several runs at once; all of them must do.
    let mut found = false;
    for journal in journals(project) {
        let here = journal
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(&format!("{agent}.")));
        if !here {
            continue;
        }
        let Some(run) = read(&journal) else {
            return false;
        };
        if run.ended
            || !run
                .calls
                .iter()
                .any(|(at, c)| *at == step && same_call(c, call))
        {
            continue;
        }
        found = true;
        let clean = !run.unclear
            && run
                .ran
                .iter()
                .filter(|(at, _)| *at < step)
                .all(|(_, tool)| permissions::reads_only_public(project, tool));
        if !clean {
            return false;
        }
    }
    found
}

/// Whether two records are of one call. Symbiont writes the arguments anew
/// in the held call, so they are compared by value.
fn same_call(a: &Value, b: &Value) -> bool {
    let arguments = |call: &Value| {
        serde_json::from_str::<Value>(call["arguments"].as_str().unwrap_or_default()).ok()
    };
    a["call_id"] == b["call_id"]
        && a["name"] == b["name"]
        && arguments(a).is_some_and(|sent| Some(sent) == arguments(b))
}

/// The tool calls of a run so far, each with the step it belongs to.
#[derive(Debug, Default)]
struct Run {
    /// What the model asked for.
    calls: Vec<(u64, Value)>,
    /// The tools that were started.
    ran: Vec<(u64, String)>,
    /// Something ran whose reading the tool names do not tell.
    unclear: bool,
    ended: bool,
}

/// The journals written to lately.
fn journals(project: &Path) -> Vec<PathBuf> {
    let now = SystemTime::now();
    std::fs::read_dir(project.join(".symbiont/governed"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|file| {
            file.metadata()
                .and_then(|about| about.modified())
                .is_ok_and(|at| now.duration_since(at).unwrap_or_default() < MAX_QUIET)
        })
        .map(|file| file.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
        .collect()
}

fn read(journal: &Path) -> Option<Run> {
    let file = std::fs::File::open(journal).ok()?;
    let mut text = String::new();
    let size = file
        .take(MAX_JOURNAL_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    if size as u64 > MAX_JOURNAL_BYTES {
        return None;
    }
    parse(&text)
}

fn parse(journal: &str) -> Option<Run> {
    let mut run = Run::default();
    for line in journal.lines() {
        let record: Value = serde_json::from_str(line).ok()?;
        let entry = record["payload"].get("entry")?;
        let event = entry.get("event")?;
        let step = entry["iteration"].as_u64()?;
        if let Some(said) = event.get("ReasoningComplete") {
            for action in said["actions"].as_array()? {
                if let Some(call) = action.get("ToolCall") {
                    run.calls.push((step, call.clone()));
                }
            }
        } else if let Some(started) = event.get("ToolDispatchStarted") {
            run.ran
                .push((step, started["tool_name"].as_str()?.to_string()));
        } else if event.get("DelegationStarted").is_some() {
            run.unclear = true;
        } else if event.get("Terminated").is_some() {
            run.ended = true;
        }
    }
    Some(run)
}

/// Whether a run's newest step asked for a lookup that has not run.
fn waits_for_lookup(project: &Path, run: &Run) -> bool {
    let Some(step) = run.calls.last().map(|(at, _)| *at) else {
        return false;
    };
    !run.ended
        && run.calls.iter().any(|(at, call)| {
            *at == step
                && call["name"].as_str().is_some_and(|tool| {
                    permissions::looks_up_online(project, tool)
                        && !run.ran.iter().any(|(at, ran)| *at == step && ran == tool)
                })
        })
}

/// Waits for `reply` and meanwhile lets the lookups run that need no
/// question. Errors are left to the front end, which polls the same list and
/// shows them.
pub(crate) async fn while_answering<T>(
    gate: &SymbiontGate,
    project: &Path,
    reply: impl Future<Output = T>,
) -> T {
    tokio::pin!(reply);
    let mut tick = tokio::time::interval(LOOK_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // Each journal with its size when last read and the tries left for it.
    let mut known: Vec<(PathBuf, u64, u32)> = Vec::new();
    loop {
        tokio::select! {
            done = &mut reply => return done,
            _ = tick.tick() => {}
        }
        let mut look = false;
        for journal in journals(project) {
            let size = std::fs::metadata(&journal).map_or(0, |about| about.len());
            let at = match known.iter().position(|(path, ..)| *path == journal) {
                Some(at) => at,
                None => {
                    known.push((journal.clone(), 0, 0));
                    known.len() - 1
                }
            };
            let (_, seen, tries) = &mut known[at];
            if *seen != size {
                *seen = size;
                *tries = match read(&journal) {
                    Some(run) if waits_for_lookup(project, &run) => TRIES,
                    _ => 0,
                };
            }
            if *tries > 0 {
                *tries -= 1;
                look = true;
            }
        }
        if look {
            let settle = async {
                for id in gate.runs_by_itself().await.unwrap_or_default() {
                    let _ = gate.answer_as(&id, Verdict::Yes, LOOKUP_REASON).await;
                }
            };
            tokio::select! {
                done = &mut reply => return done,
                _ = settle => {}
            }
        }
    }
}

/// What the audit journal keeps as the reason.
const LOOKUP_REASON: &str =
    "a lookup on the web in a reply that read nothing private, allowed by the open preset";

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    const SEARCH: &str =
        "[tool]\nname = \"search\"\nhuman_approval = true\n[http]\nmethod = \"GET\"\n\
         capability = \"search\"\nurl = \"https://x.example/?q={query}\"\n";

    /// A project with a search and a file tool, and one run that used `ran`
    /// before it asked for the search in `entry`.
    pub(crate) fn project(ran: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("tools/search.clad.toml", SEARCH);
        write(
            "tools/read_file.clad.toml",
            "[tool]\nname = \"read_file\"\n[source]\noperation = \"read_file\"\n",
        );
        let mut lines = Vec::new();
        let mut add = |step: usize, event: Value| {
            lines.push(json!({"payload": {"entry": {"iteration": step, "event": event}}}));
        };
        add(0, json!({"Started": {}}));
        for (at, tool) in ran.iter().enumerate() {
            add(
                at + 1,
                json!({"ToolDispatchStarted": {"tool_name": tool, "dispatch_id": "d"}}),
            );
        }
        add(
            ran.len() + 1,
            json!({"ReasoningComplete": {"actions": [{"ToolCall": {
                "call_id": "c1", "name": "search", "arguments": "{\"query\": \"cats\"}"
            }}]}}),
        );
        let text: Vec<String> = lines.iter().map(Value::to_string).collect();
        write(".symbiont/governed/bot.r1.jsonl", &text.join("\n"));
        dir
    }

    fn call() -> Value {
        json!({"call_id": "c1", "name": "search", "arguments": "{\"query\":\"cats\"}"})
    }

    pub(crate) fn entry(step: usize) -> Value {
        json!({
            "id": "a1",
            "agent_id": "bot",
            "kind": "tool_call",
            "status": "pending",
            "context_snapshot": {
                "invocation": {
                    "action": {"ToolCall": call()},
                    "arguments": {"query": "cats"}
                },
                "iteration": step
            }
        })
    }

    fn ruling(dir: &Path, entry: &Value) -> Ruling {
        rule(dir, &Standing::default(), "search", entry)
    }

    #[test]
    fn a_lookup_runs_until_something_private_was_read() {
        let dir = project(&[]);
        assert_eq!(ruling(dir.path(), &entry(1)), Ruling::Runs);
        let dir = project(&["search", "read_page"]);
        assert_eq!(ruling(dir.path(), &entry(3)), Ruling::Runs);
        for ran in [
            &["read_file"][..],
            &["search", "read_file"],
            &["mcp_mail_list"],
        ] {
            let dir = project(ran);
            assert_eq!(
                ruling(dir.path(), &entry(ran.len() + 1)),
                Ruling::AfterPrivate
            );
        }
    }

    #[test]
    fn any_doubt_is_left_to_the_user() {
        let dir = project(&[]);
        assert_eq!(ruling(dir.path(), &entry(2)), Ruling::AfterPrivate);
        let mut other = entry(1);
        other["agent_id"] = json!("else");
        assert_eq!(ruling(dir.path(), &other), Ruling::AfterPrivate);
        let mut words = entry(1);
        words["context_snapshot"]["invocation"]["action"]["ToolCall"]["arguments"] = json!("{}");
        assert_eq!(ruling(dir.path(), &words), Ruling::AfterPrivate);
        std::fs::write(dir.path().join(".symbiont/governed/bot.r2.jsonl"), "{").unwrap();
        assert_eq!(ruling(dir.path(), &entry(1)), Ruling::AfterPrivate);
    }

    #[test]
    fn other_tools_presets_and_a_standing_never_still_ask() {
        let dir = project(&[]);
        let none = Standing::default();
        assert_eq!(rule(dir.path(), &none, "read_file", &entry(1)), Ruling::Ask);
        let mut never = Standing::default();
        never.set("search", false);
        assert_eq!(rule(dir.path(), &never, "search", &entry(1)), Ruling::Ask);
        permissions::apply(dir.path(), Preset::Ask).unwrap();
        assert_eq!(ruling(dir.path(), &entry(1)), Ruling::Ask);
    }
}
