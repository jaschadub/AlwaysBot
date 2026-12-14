//! Reads Claude Code's `--output-format stream-json` output, one JSON
//! object per line, so a reply can be passed on as it is written.
//!
//! With `--include-partial-messages` the text arrives as `text_delta`
//! events; the final `result` event carries the finished reply, or the
//! error when the run failed, and the tools that were refused. Messages of
//! subagents (a `parent_tool_use_id` that is not null) are left out.

use serde_json::Value;

/// What one line of output meant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    /// More of the reply's text.
    Text(String),
    /// The agent finished starting up (its `init` event).
    Ready,
    /// The agent started using a tool, such as `WebSearch`.
    Tool(String),
    /// The run is over.
    Done(Finish),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Finish {
    /// The finished reply, when the run succeeded.
    pub result: Option<String>,
    /// What went wrong, when it did not.
    pub error: Option<String>,
    /// Tools that were refused because nobody could approve them.
    pub refused: Vec<String>,
    /// How long the model itself took, as the agent counts it.
    pub api_ms: Option<u64>,
    /// The conversation to continue was not found (Claude Code's
    /// `resume_target_not_found`).
    pub no_such_session: bool,
}

/// Turns output lines into [`Piece`]s, keeping what it needs between them.
#[derive(Debug, Default)]
pub struct StreamReader {
    /// Whether text was passed on since the last message began.
    wrote: bool,
    /// Whether any text was passed on at all.
    pub any_text: bool,
}

impl StreamReader {
    pub fn read(&mut self, line: &str) -> Vec<Piece> {
        let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
            return Vec::new();
        };
        if !value["parent_tool_use_id"].is_null() {
            return Vec::new();
        }
        match value["type"].as_str() {
            Some("system") if value["subtype"] == "init" => vec![Piece::Ready],
            Some("stream_event") => self.event(&value["event"]),
            Some("result") => vec![Piece::Done(finish(&value))],
            _ => Vec::new(),
        }
    }

    fn event(&mut self, event: &Value) -> Vec<Piece> {
        match event["type"].as_str() {
            // A new message, such as the answer after a search: whatever
            // was said before it ends there, so it is not run together.
            Some("message_start") if self.wrote => {
                self.wrote = false;
                vec![Piece::Text("\n".to_string())]
            }
            Some("content_block_start") => {
                let block = &event["content_block"];
                match block["type"].as_str() {
                    Some("tool_use" | "server_tool_use") => {
                        let mut out = Vec::new();
                        // What was said before a tool, such as "Let me
                        // check.", is complete: it can be spoken while the
                        // tool runs.
                        if std::mem::take(&mut self.wrote) {
                            out.push(Piece::Text("\n".to_string()));
                        }
                        out.push(Piece::Tool(
                            block["name"].as_str().unwrap_or("a tool").to_string(),
                        ));
                        out
                    }
                    _ => Vec::new(),
                }
            }
            Some("content_block_delta") if event["delta"]["type"] == "text_delta" => {
                match event["delta"]["text"].as_str() {
                    Some(text) if !text.is_empty() => {
                        self.wrote = true;
                        self.any_text = true;
                        vec![Piece::Text(text.to_string())]
                    }
                    _ => Vec::new(),
                }
            }
            _ => Vec::new(),
        }
    }
}

fn finish(value: &Value) -> Finish {
    let text = value["result"].as_str().map(str::to_string);
    let failed = value["is_error"].as_bool().unwrap_or(false)
        || value["subtype"].as_str().is_some_and(|s| s != "success");
    let refused = value["permission_denials"]
        .as_array()
        .map(|denials| {
            denials
                .iter()
                .filter_map(|d| d["tool_name"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    Finish {
        result: (!failed).then(|| text.clone()).flatten(),
        error: failed.then(|| {
            text.filter(|t| !t.trim().is_empty())
                .or_else(|| {
                    let errors: Vec<&str> = value["errors"]
                        .as_array()
                        .map(|errors| errors.iter().filter_map(Value::as_str).collect())
                        .unwrap_or_default();
                    (!errors.is_empty()).then(|| errors.join("; "))
                })
                .unwrap_or_else(|| format!("the run ended with {}", value["subtype"]))
        }),
        refused,
        api_ms: value["duration_api_ms"].as_u64(),
        no_such_session: value["startup_failure_reason"] == "resume_target_not_found",
    }
}

#[cfg(test)]
mod session_tests {
    use super::*;

    #[test]
    fn a_missing_conversation_is_told_apart() {
        let line = r#"{"type":"result","subtype":"error_during_execution","is_error":true,"errors":["No conversation found with session ID: 9"],"startup_failure_reason":"resume_target_not_found"}"#;
        let pieces = StreamReader::default().read(line);
        let [Piece::Done(done)] = pieces.as_slice() else {
            panic!("{pieces:?}")
        };
        assert!(done.no_such_session);
        assert_eq!(
            done.error.as_deref(),
            Some("No conversation found with session ID: 9")
        );
    }
}

/// Whether a command asks for this output.
pub fn wanted(command: &[String]) -> bool {
    command
        .windows(2)
        .any(|pair| pair[0] == "--output-format" && pair[1] == "stream-json")
        || command
            .iter()
            .any(|arg| arg == "--output-format=stream-json")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delta(text: &str) -> String {
        serde_json::json!({
            "type": "stream_event",
            "parent_tool_use_id": null,
            "event": {"type": "content_block_delta", "index": 0,
                      "delta": {"type": "text_delta", "text": text}}
        })
        .to_string()
    }

    #[test]
    fn passes_text_on_as_it_comes() {
        let mut reader = StreamReader::default();
        assert_eq!(
            reader.read(r#"{"type":"system","subtype":"init","cwd":"/home/sam"}"#),
            [Piece::Ready]
        );
        assert_eq!(
            reader.read(&delta("[happy] Hel")),
            [Piece::Text("[happy] Hel".into())]
        );
        assert_eq!(reader.read(&delta("lo.")), [Piece::Text("lo.".into())]);
        assert!(reader.read("not json").is_empty());
        assert!(reader.any_text);
    }

    #[test]
    fn a_search_between_messages_is_reported_and_keeps_them_apart() {
        let mut reader = StreamReader::default();
        reader.read(&delta("Let me check."));
        let tool = serde_json::json!({
            "type": "stream_event", "parent_tool_use_id": null,
            "event": {"type": "content_block_start", "index": 1,
                      "content_block": {"type": "tool_use", "name": "WebSearch"}}
        });
        // "Let me check." is complete once the search starts.
        assert_eq!(
            reader.read(&tool.to_string()),
            [Piece::Text("\n".into()), Piece::Tool("WebSearch".into())]
        );
        let start =
            r#"{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"message_start"}}"#;
        assert!(reader.read(start).is_empty(), "already ended");
        reader.read(&delta("Found it."));
        assert_eq!(reader.read(start), [Piece::Text("\n".into())]);
    }

    #[test]
    fn subagent_text_is_left_out() {
        let mut reader = StreamReader::default();
        let line = delta("inner").replace(
            "\"parent_tool_use_id\":null",
            "\"parent_tool_use_id\":\"toolu_1\"",
        );
        assert!(reader.read(&line).is_empty());
    }

    #[test]
    fn the_result_says_how_it_ended() {
        let mut reader = StreamReader::default();
        let ok = r#"{"type":"result","subtype":"success","is_error":false,"result":"Hi.","duration_api_ms":812,
                     "permission_denials":[{"tool_name":"WebSearch","tool_use_id":"t","tool_input":{}}]}"#;
        assert_eq!(
            reader.read(ok),
            [Piece::Done(Finish {
                result: Some("Hi.".into()),
                error: None,
                refused: vec!["WebSearch".into()],
                api_ms: Some(812),
                no_such_session: false,
            })]
        );
        let bad =
            r#"{"type":"result","subtype":"success","is_error":true,"result":"Not logged in"}"#;
        let pieces = reader.read(bad);
        let Some(Piece::Done(finish)) = pieces.first() else {
            panic!("{pieces:?}")
        };
        assert_eq!(finish.error.as_deref(), Some("Not logged in"));
        assert_eq!(finish.result, None);
    }

    #[test]
    fn knows_which_commands_stream() {
        let args = |list: &[&str]| list.iter().map(|a| (*a).to_string()).collect::<Vec<_>>();
        assert!(wanted(&args(&[
            "claude",
            "-p",
            "x",
            "--output-format",
            "stream-json"
        ])));
        assert!(!wanted(&args(&[
            "claude",
            "-p",
            "x",
            "--output-format",
            "text"
        ])));
        assert!(!wanted(&args(&["codex", "exec", "x"])));
    }
}
