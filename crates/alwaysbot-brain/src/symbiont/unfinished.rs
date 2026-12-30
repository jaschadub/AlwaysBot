//! What to do when Symbiont says a request "requires reconciliation".
//!
//! Symbiont ends a run as soon as one tool call fails, because a failed call
//! may still have done something. It then answers 409 with `"status":
//! "unresolved"` and a reference to the run's journal, and never runs that
//! request again. Every request AlwaysBot makes has an identifier of its
//! own, so later requests are not held up.
//!
//! The answer does not say which tool failed. When the runtime is on this
//! computer its journal does, and that decides between asking once more (all
//! the tools only read) and telling the user what may have happened.

use std::io::Read;
use std::path::Path;

use alwaysbot_core::permissions;
use serde_json::Value;
use uuid::Uuid;

/// A journal larger than this is not read; one reply writes far less.
const MAX_JOURNAL_BYTES: u64 = 8 * 1024 * 1024;

/// The tool calls of a run, as its journal tells them.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Run {
    /// Every tool a call was handed to, in order.
    pub(super) tools: Vec<String>,
    /// The first tool whose call failed.
    pub(super) failed: Option<String>,
    /// What the runtime itself said about that failure. Never what a tool or
    /// a web page said, since this goes into a prompt.
    pub(super) reason: Option<String>,
    /// The run has an orderly end, so nothing of it is still going.
    pub(super) ended: bool,
    /// Something ran whose effects the tool names do not tell.
    pub(super) unclear: bool,
}

/// Whether a 409's body says the outcome of the request is not known.
pub(super) fn is_unresolved(body: &Value) -> bool {
    body["status"].as_str() == Some("unresolved")
}

/// The run a 409's body points to, read from the journal in `project`.
/// `None` when there is no such journal here or it cannot be understood.
pub(super) fn read(project: &Path, body: &Value) -> Option<Run> {
    let run_id = Uuid::parse_str(body["audit"]["run_id"].as_str()?).ok()?;
    // Only the file's name is taken from the answer; the folder is the
    // project's own.
    let name = Path::new(body["audit"]["path"].as_str()?)
        .file_name()?
        .to_str()?;
    if !name.ends_with(&format!(".{run_id}.jsonl")) {
        return None;
    }
    let file = std::fs::File::open(project.join(".symbiont/governed").join(name)).ok()?;
    let mut text = String::new();
    let read = file
        .take(MAX_JOURNAL_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    if read as u64 > MAX_JOURNAL_BYTES {
        return None;
    }
    parse(&text)
}

fn parse(journal: &str) -> Option<Run> {
    let mut run = Run::default();
    let mut dispatches: Vec<(String, String)> = Vec::new();
    for line in journal.lines() {
        let record: Value = serde_json::from_str(line).ok()?;
        let event = record["payload"].get("entry")?.get("event")?;
        if let Some(started) = event.get("ToolDispatchStarted") {
            let tool = started["tool_name"].as_str()?.to_string();
            dispatches.push((started["dispatch_id"].as_str()?.to_string(), tool.clone()));
            run.tools.push(tool);
        } else if let Some(finished) = event.get("ToolDispatchFinished") {
            if finished["is_error"].as_bool()? && run.failed.is_none() {
                let id = finished["dispatch_id"].as_str()?;
                run.failed = dispatches
                    .iter()
                    .find(|(dispatch, _)| dispatch == id)
                    .map(|(_, tool)| tool.clone());
            }
        } else if let Some(batch) = event.get("ToolBatchCompleted") {
            if run.reason.is_none() {
                run.reason = batch["observations"]
                    .as_array()?
                    .iter()
                    .filter(|seen| seen["is_error"].as_bool() == Some(true))
                    .find_map(|seen| runtime_reason(seen["content"].as_str()?));
            }
        } else if event.get("DelegationStarted").is_some() {
            run.unclear = true;
        } else if event.get("Terminated").is_some() {
            run.ended = true;
        }
    }
    Some(run)
}

/// The runtime's own words about a failed call, on one short line, or the
/// HTTP status a web service gave. Not what the service wrote.
fn runtime_reason(content: &str) -> Option<String> {
    if let Some(error) = content.strip_prefix("ToolClad error: ") {
        let line = error.split_whitespace().collect::<Vec<_>>().join(" ");
        return Some(line.chars().take(200).collect());
    }
    let status = serde_json::from_str::<Value>(content).ok()?["http_status"].as_u64()?;
    Some(format!("the service answered with HTTP status {status}"))
}

impl Run {
    /// Whether the request can be made once more without doing anything
    /// twice: the run is over and all it used were tools that only read.
    pub(super) fn repeatable(&self, project: &Path) -> bool {
        self.ended
            && !self.unclear
            && self.failed.is_some()
            && self
                .tools
                .iter()
                .all(|tool| permissions::repeatable(project, tool))
    }

    fn why(&self) -> String {
        match &self.reason {
            Some(reason) => format!(" ({reason})"),
            None => String::new(),
        }
    }

    /// What the prompt gets when the request is made once more.
    pub(super) fn retry_note(&self) -> String {
        let tool = self.failed.as_deref().unwrap_or("a");
        let reason = self.why();
        format!(
            "\n\n(Your last try stopped because the {tool} tool did not work{reason}. Do not \
             make the same call again. Use another tool or a corrected call only if you are sure \
             of it; otherwise say in one short sentence what you could not find out.)"
        )
    }
}

/// What the user is told: what happened, whether anything may have been
/// done, and what to do next. `run` is `None` when the journal is not here.
pub(super) fn explain(run: Option<&Run>, project: Option<&Path>) -> String {
    let Some(run) = run else {
        return "Symbiont stopped partway and cannot say whether everything went through. \
                Nothing was done twice. If you asked for something to be changed or sent, check \
                it before you ask again."
            .to_string();
    };
    let only_reads =
        |tool: &String| project.is_some_and(|project| permissions::only_reads(project, tool));
    let mut changing: Vec<&str> = Vec::new();
    for tool in run.tools.iter().filter(|tool| !only_reads(tool)) {
        if !changing.contains(&tool.as_str()) {
            changing.push(tool);
        }
    }
    if run.unclear || !changing.is_empty() {
        let what = match changing.as_slice() {
            [] => "part of the work was".to_string(),
            [tool] => format!("the {tool} tool was"),
            [first @ .., last] => format!("the {} and {last} tools were", first.join(", ")),
        };
        return format!(
            "{what} started, but it is not certain that everything went through. Nothing was \
             done twice. Check whether it worked before you ask again."
        );
    }
    match &run.failed {
        Some(tool) => format!(
            "the {tool} tool did not work{}. It only looks things up, so nothing was changed and \
             you can ask again. If it keeps failing, `alwaysbot doctor` may show why.",
            run.why()
        ),
        None if run.tools.is_empty() => {
            "Symbiont stopped before it used any tool, so nothing was changed and you can ask \
             again. If it keeps happening, symbiont.log in AlwaysBot's folder shows why."
                .to_string()
        }
        None => "Symbiont stopped partway. It had only looked things up, so nothing was changed \
                 and you can ask again."
            .to_string(),
    }
}
