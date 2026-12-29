//! The calls behind watches (`alwaysbot_core::watches`): one look at a
//! watched tool, and finding the person a mail watch is for.
//!
//! Every call goes straight to a tool turned on in `bridge.json`, through
//! [`crate::mcp`], with no model and no Symbiont in between, the way the
//! morning brief reads mail. Only tools that only read may be called: a
//! tool marked risky when it was turned on is refused here, whatever asks.
//! What the tools answer stays on this computer and never reaches a brain.
//!
//! These calls block; run them off the async threads.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use alwaysbot_core::brief::tool_answer;
use alwaysbot_core::brief::{Found, Got};
use alwaysbot_core::watches::{self, Item, Person, Upcoming, Watch, WatchKind};
use chrono::{DateTime, Local, TimeZone, Timelike};

use crate::brief::{read_calendar, Sources};
use serde_json::Value;

use crate::mcp;

/// How long one look may take once the tool's program runs.
pub const CALL_SECONDS: u64 = 20;

/// Calls read-only tools; the real one is [`Bridge`], tests stand in.
pub trait Caller {
    /// The tools turned on: their Symbiont name, their name on their
    /// server, and whether they may change things.
    fn tools(&self) -> Vec<Turned>;
    /// Calls the turned-on tool `tool` with `arguments` (one JSON object
    /// as text) and returns its result.
    fn call(&self, tool: &str, arguments: &str) -> Result<Value, String>;
}

/// One tool turned on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turned {
    /// Its Symbiont name, such as `mcp_mailspring_search_mail`.
    pub name: String,
    /// Its name on its server, such as `search_mail`.
    pub tool: String,
    pub risky: bool,
    /// The server it belongs to.
    pub server: String,
    /// It has arguments that must be given.
    pub needs: bool,
}

/// The tools in `bridge.json`, called directly.
pub struct Bridge {
    /// AlwaysBot's folder.
    pub home: PathBuf,
    pub timeout: Duration,
}

impl Bridge {
    pub fn new(home: &Path) -> Self {
        Self {
            home: home.to_path_buf(),
            timeout: Duration::from_secs(CALL_SECONDS),
        }
    }

    fn servers(&self) -> Result<BTreeMap<String, mcp::Server>, String> {
        match std::fs::read_to_string(self.home.join("bridge.json")) {
            Ok(text) => mcp::servers_in(&text).map_err(|e| {
                format!(
                    "bridge.json could not be read: {}",
                    mcp::clean(&format!("{e:#}"), 120)
                )
            }),
            Err(_) => Ok(BTreeMap::new()),
        }
    }
}

impl Caller for Bridge {
    fn tools(&self) -> Vec<Turned> {
        self.servers()
            .unwrap_or_default()
            .into_iter()
            .flat_map(|(server, s)| {
                s.tools
                    .into_iter()
                    .map(move |(name, enabled)| Turned {
                        name,
                        needs: match &enabled.args {
                            mcp::Args::Typed(specs) => specs.iter().any(|spec| spec.required),
                            mcp::Args::Json => false,
                        },
                        tool: enabled.tool,
                        risky: enabled.risky,
                        server: server.clone(),
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn call(&self, tool: &str, arguments: &str) -> Result<Value, String> {
        self.call_as(tool, arguments, false)
    }
}

impl Bridge {
    /// Calls a tool the user just said yes to, also one that changes
    /// things.
    pub(crate) fn agreed_call(&self, tool: &str, arguments: &str) -> Result<Value, String> {
        self.call_as(tool, arguments, true)
    }

    fn call_as(&self, tool: &str, arguments: &str, agreed: bool) -> Result<Value, String> {
        let servers = self.servers()?;
        let (server, enabled) = servers
            .values()
            .find_map(|server| server.tools.get(tool).map(|enabled| (server, enabled)))
            .ok_or_else(|| {
                format!(
                    "the tool `{tool}` is not turned on any more; `alwaysbot mcp list` shows \
                     the tools that are"
                )
            })?;
        if enabled.risky && !agreed {
            return Err(format!(
                "`{tool}` may send, change or delete things, and watches and live \
                 sheets only use tools that read"
            ));
        }
        let arguments = direct_arguments(&enabled.args, arguments)
            .map_err(|e| format!("the arguments do not fit `{tool}`: {e}"))?;
        mcp::call_within(server, &enabled.tool, arguments, self.timeout)
            .map_err(|e| mcp::clean(&format!("{e:#}"), 160))
    }
}

/// The fixed arguments as the tool's own schema names them. A watch
/// calls the tool itself, with no model, so arguments the bridge leaves
/// out for models (such as Mailspring's structured `filter`) are passed
/// as written; a key that is a typed argument's id gets its schema name.
pub fn direct_arguments(args: &mcp::Args, fixed: &str) -> Result<Value, String> {
    let fixed = alwaysbot_core::brief::fixed_arguments(fixed)?;
    let specs: &[mcp::ArgSpec] = match args {
        mcp::Args::Typed(specs) => specs,
        mcp::Args::Json => &[],
    };
    Ok(Value::Object(
        fixed
            .into_iter()
            .map(|(key, value)| {
                let name = specs
                    .iter()
                    .find(|spec| spec.id == key)
                    .map_or(key, |spec| spec.name.clone());
                (name, value)
            })
            .collect(),
    ))
}

/// The mail tools a mail watch can use: Mailspring's names, turned on and
/// read-only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MailTools {
    /// Finds messages (`search_mail`); a mail watch needs it.
    pub search: Option<String>,
    /// Counts messages by sender (`count_mail`), to find a name's address.
    pub senders: Option<String>,
    /// Reads one thread (`get_thread`), the slower way to find an address.
    pub thread: Option<String>,
}

impl MailTools {
    /// The read-only mail tools among those `caller` has turned on.
    pub fn find(caller: &dyn Caller) -> Self {
        let tools = caller.tools();
        let named = |wanted: &str| {
            tools
                .iter()
                .find(|t| t.tool == wanted && !t.risky)
                .map(|t| t.name.clone())
        };
        Self {
            search: named("search_mail"),
            senders: named("count_mail"),
            thread: named("get_thread"),
        }
    }

    /// What to tell the user when there is no search tool.
    pub fn missing_hint(caller: &dyn Caller) -> String {
        let servers: Vec<String> = caller
            .tools()
            .into_iter()
            .map(|t| t.server)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        match servers.first() {
            Some(server) => format!(
                "I need the mail search tool for that. Turn it on with `alwaysbot mcp enable \
                 {server} search_mail` (and `count_mail`, so I can find people by name)."
            ),
            None => "I need a mail program's MCP server for that, such as Mailspring's. Add it \
                     with `alwaysbot mcp add`, then turn on `search_mail` and `count_mail`."
                .to_string(),
        }
    }
}

/// The JSON of a tool's result, or its text when it has none.
fn answer(result: &Value) -> Result<(String, Option<Value>), String> {
    tool_answer(result)
}

/// The people `who` may mean: an address as given; else those in the
/// vCard files under `folders`; else among the senders the mail tools
/// know. Most likely first, at most [`watches::MAX_CHOICES`].
pub fn find_people(
    caller: &dyn Caller,
    tools: &MailTools,
    folders: &[PathBuf],
    who: &str,
) -> Vec<Person> {
    let who = who.trim();
    if watches::is_address(who) {
        return vec![Person {
            name: None,
            address: who.to_lowercase(),
            from: "what you said",
            count: 0,
        }];
    }
    let mut found = watches::contacts(folders, who);
    let query = format!("from:{}", quoted(who));
    if let Some(counter) = &tools.senders {
        let arguments = serde_json::json!({
            "groupBy": ["sender"],
            "query": query,
            "limit": 20,
        })
        .to_string();
        if let Ok((_, Some(json))) = caller.call(counter, &arguments).and_then(|r| answer(&r)) {
            found.extend(watches::senders(&json, who));
        }
    }
    let found_in_mail = found.iter().any(|p| p.from == "your mail");
    if !found_in_mail {
        if let (Some(search), Some(thread)) = (&tools.search, &tools.thread) {
            let arguments = serde_json::json!({"query": query, "limit": 3}).to_string();
            if let Ok((_, json)) = caller.call(search, &arguments).and_then(|r| answer(&r)) {
                let ids: Vec<String> = json
                    .as_ref()
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|t| t.get("id").and_then(Value::as_str).map(str::to_string))
                    .take(3)
                    .collect();
                for id in ids {
                    let arguments = serde_json::json!({ "threadId": id }).to_string();
                    if let Ok((_, Some(json))) =
                        caller.call(thread, &arguments).and_then(|r| answer(&r))
                    {
                        found.extend(watches::senders(&json, who));
                    }
                }
            }
        }
    }
    let mut people = watches::unique(found);
    people.truncate(watches::MAX_CHOICES);
    people
}

/// `who` quoted for a search when it has spaces.
fn quoted(who: &str) -> String {
    let who = who.replace('"', "");
    if who.contains(' ') {
        format!("\"{who}\"")
    } else {
        who
    }
}

/// One look: calls the watch's tool and returns what it holds now.
pub fn look(caller: &dyn Caller, watch: &Watch) -> Result<Vec<Item>, String> {
    if !matches!(watch.kind, WatchKind::Mail { .. } | WatchKind::Tool) {
        return Err("this watch calls no tool".to_string());
    }
    let result = caller.call(&watch.tool, &watch.arguments)?;
    let (text, json) = answer(&result)?;
    Ok(watches::items(json.as_ref(), &text))
}

/// Whether a calendar is set up for the brief (and so for calendar
/// watches); how to set one up when it is not.
pub fn calendar_ready(
    config: &alwaysbot_core::config::Config,
    sources: &dyn Sources,
) -> Result<(), String> {
    let link = sources.secret(alwaysbot_core::brief::CALENDAR_LINK_VAR);
    match config.brief.calendar_source(link.is_some()) {
        Some(_) => Ok(()),
        None => Err(
            "I don't know your calendar yet. Pick where it comes from in the \
                     settings (Bot tab, Morning brief), the same place the morning brief \
                     reads it. For Google Calendar or another online calendar, pick \
                     \"A private calendar link\": the window shows where to find it."
                .to_string(),
        ),
    }
}

/// A day's events for a question asked in chat.
#[derive(Debug, Clone, PartialEq)]
pub enum Days {
    /// Today's and tomorrow's events.
    Known {
        today: Vec<alwaysbot_core::brief::Event>,
        tomorrow: Vec<alwaysbot_core::brief::Event>,
    },
    /// A calendar tool's answer that has no times to read: shown as it is.
    Text(String),
}

/// Today's and tomorrow's events from the calendar the morning brief
/// reads, for a question in chat. `called` gets each source read, for the
/// activity log.
pub async fn calendar_days(
    config: &alwaysbot_core::config::Config,
    sources: &dyn Sources,
    today: chrono::NaiveDate,
    called: &mut Vec<alwaysbot_core::brief::Called>,
) -> Result<Days, String> {
    calendar_ready(config, sources)?;
    let mut days = Vec::new();
    for day in [Some(today), today.succ_opt()].into_iter().flatten() {
        match read_calendar(&config.brief, sources, day, called).await {
            Got::Read(Found::Known(events)) => days.push(events),
            Got::Read(Found::Text(text)) => return Ok(Days::Text(text)),
            Got::Off => days.push(Vec::new()),
            Got::Missing(why) | Got::Failed(why) => return Err(why),
        }
    }
    let tomorrow = days.pop().unwrap_or_default();
    let today = days.pop().unwrap_or_default();
    Ok(Days::Known { today, tomorrow })
}

/// The events coming up from `now`, read from the calendar the morning
/// brief uses (its .ics files, private link or calendar tool): today's,
/// and after 8 PM tomorrow's too. All-day events are left out.
pub async fn calendar_ahead(
    config: &alwaysbot_core::config::Config,
    sources: &dyn Sources,
    now: DateTime<Local>,
) -> Result<Vec<Upcoming>, String> {
    calendar_ready(config, sources)?;
    let today = now.date_naive();
    let mut days = vec![today];
    if now.hour() >= 20 {
        days.extend(today.succ_opt());
    }
    let mut ahead = Vec::new();
    for day in days {
        let mut called = Vec::new();
        let events = match read_calendar(&config.brief, sources, day, &mut called).await {
            Got::Read(Found::Known(events)) => events,
            Got::Read(Found::Text(_)) => {
                return Err("the calendar tool's answer has no times I can read".to_string())
            }
            Got::Off => Vec::new(),
            Got::Missing(why) | Got::Failed(why) => return Err(why),
        };
        for event in events {
            let Some(start) = event.start else {
                continue;
            };
            let Some(at) = Local.from_local_datetime(&day.and_time(start)).earliest() else {
                continue;
            };
            ahead.push(Upcoming::new(
                &event.title,
                at.timestamp(),
                event.location.as_deref(),
            ));
        }
    }
    Ok(ahead)
}

/// How many days an item on the canvas shows of the calendar.
const DAYS_SHOWN: u64 = 5;

/// What is in the calendar from now on, for an item on the canvas.
pub async fn calendar_records(
    config: &alwaysbot_core::config::Config,
    sources: &dyn Sources,
    now: DateTime<Local>,
) -> Result<Value, String> {
    calendar_ready(config, sources)?;
    let mut records = Vec::new();
    for ahead in 0..DAYS_SHOWN {
        let Some(day) = now.date_naive().checked_add_days(chrono::Days::new(ahead)) else {
            break;
        };
        let mut called = Vec::new();
        let events = match read_calendar(&config.brief, sources, day, &mut called).await {
            Got::Read(Found::Known(events)) => events,
            Got::Read(Found::Text(_)) => {
                return Err("the calendar tool's answer has no times I can read".to_string())
            }
            Got::Off => Vec::new(),
            Got::Missing(why) | Got::Failed(why) => return Err(why),
        };
        for event in events {
            let when = match event.start {
                Some(start) if day.and_time(start) < now.naive_local() => continue,
                Some(start) => day.and_time(start).format("%Y-%m-%d %H:%M").to_string(),
                None => day.format("%Y-%m-%d").to_string(),
            };
            records.push(serde_json::json!({
                "title": event.title,
                "when": when,
                "place": event.location.unwrap_or_default(),
            }));
        }
    }
    Ok(Value::Array(records))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// Mailspring as far as watches use it.
    struct Mailspring {
        calls: RefCell<Vec<(String, Value)>>,
        counts: bool,
    }

    fn text(value: Value) -> Value {
        serde_json::json!({"content": [{"type": "text", "text": value.to_string()}]})
    }

    impl Caller for Mailspring {
        fn tools(&self) -> Vec<Turned> {
            let mut tools = vec![
                ("mcp_ms_search_mail", "search_mail", false),
                ("mcp_ms_get_thread", "get_thread", false),
                ("mcp_ms_send_draft", "send_draft", true),
            ];
            if self.counts {
                tools.push(("mcp_ms_count_mail", "count_mail", false));
            }
            tools
                .into_iter()
                .map(|(name, tool, risky)| Turned {
                    name: name.into(),
                    tool: tool.into(),
                    risky,
                    server: "mailspring".into(),
                    needs: false,
                })
                .collect()
        }

        fn call(&self, tool: &str, arguments: &str) -> Result<Value, String> {
            let args: Value = serde_json::from_str(arguments).unwrap();
            self.calls
                .borrow_mut()
                .push((tool.to_string(), args.clone()));
            Ok(match tool {
                "mcp_ms_count_mail" => text(serde_json::json!([
                    {"key": {"sender": "dana@example.com"}, "labels": {"sender": "Dana Smith"},
                     "isMe": {"sender": false}, "count": 4}
                ])),
                "mcp_ms_search_mail" => text(serde_json::json!([
                    {"id": "t1", "subject": "Lunch", "lastMessageReceivedTimestamp": 5},
                ])),
                "mcp_ms_get_thread" => text(serde_json::json!({"id": "t1", "messages": [
                    {"from": [{"name": "Dana Smith", "email": "dana@thread.example"}]}
                ]})),
                other => return Err(format!("no tool {other}")),
            })
        }
    }

    fn mailspring(counts: bool) -> Mailspring {
        Mailspring {
            calls: RefCell::new(Vec::new()),
            counts,
        }
    }

    #[test]
    fn only_read_only_mail_tools_are_picked() {
        let tools = MailTools::find(&mailspring(true));
        assert_eq!(tools.search.as_deref(), Some("mcp_ms_search_mail"));
        assert_eq!(tools.senders.as_deref(), Some("mcp_ms_count_mail"));
        assert_eq!(tools.thread.as_deref(), Some("mcp_ms_get_thread"));
        let hint = MailTools::missing_hint(&mailspring(false));
        assert!(
            hint.contains("alwaysbot mcp enable mailspring search_mail"),
            "{hint}"
        );
    }

    #[test]
    fn a_name_is_found_through_the_sender_counts() {
        let caller = mailspring(true);
        let tools = MailTools::find(&caller);
        let people = find_people(&caller, &tools, &[], "Dana Smith");
        assert_eq!(people.len(), 1);
        assert_eq!(people[0].shown(), "Dana Smith <dana@example.com>");
        let calls = caller.calls.borrow();
        assert_eq!(calls.len(), 1, "no thread reading when counts found them");
        assert_eq!(calls[0].1["query"], "from:\"Dana Smith\"");
    }

    #[test]
    fn without_counts_a_thread_is_read() {
        let caller = mailspring(false);
        let tools = MailTools::find(&caller);
        let people = find_people(&caller, &tools, &[], "dana");
        assert_eq!(people[0].address, "dana@thread.example");
        let calls = caller.calls.borrow();
        assert_eq!(calls[1].1["threadId"], "t1");
    }

    #[test]
    fn an_address_needs_no_lookup() {
        let caller = mailspring(true);
        let people = find_people(&caller, &MailTools::find(&caller), &[], "Dana@Example.com");
        assert_eq!(people[0].address, "dana@example.com");
        assert!(caller.calls.borrow().is_empty());
    }

    #[test]
    fn a_look_reads_the_items() {
        let caller = mailspring(true);
        let watch = Watch::mail(Some("Dana"), "dana@example.com", "mcp_ms_search_mail", 0);
        let items = look(&caller, &watch).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].key, "t1@5");
        let calls = caller.calls.borrow();
        assert_eq!(calls[0].1["filter"]["and"][0]["from"], "dana@example.com");
    }

    #[test]
    fn direct_arguments_keep_what_models_do_not_get() {
        // search_mail as the bridge plans it now: typed, filter left out.
        let args = mcp::Args::Typed(vec![mcp::ArgSpec {
            id: "account_id".into(),
            name: "accountId".into(),
            kind: mcp::Kind::Text,
            required: false,
        }]);
        let fixed = alwaysbot_core::watches::mail_arguments("d@x.com", 0);
        let value = direct_arguments(&args, &fixed).unwrap();
        assert_eq!(value["filter"]["and"][0]["from"], "d@x.com");
        assert_eq!(value["limit"], alwaysbot_core::watches::MAIL_LIMIT);
        let value = direct_arguments(&args, r#"{"account_id": "a1"}"#).unwrap();
        assert_eq!(value["accountId"], "a1");
        assert!(direct_arguments(&mcp::Args::Json, "[1]").is_err());
    }

    /// Calendar files only; no tools, no weather.
    struct Files;

    #[async_trait::async_trait]
    impl Sources for Files {
        async fn call_tool(&self, _: &'static str, _: &str, _: &str) -> crate::brief::ToolCall {
            unreachable!()
        }
        async fn weather(&self, _: &str) -> Got<alwaysbot_core::brief::Weather> {
            unreachable!()
        }
    }

    #[tokio::test]
    async fn calendar_events_ahead_come_from_the_brief_calendar() {
        let mut config = alwaysbot_core::config::Config::default();
        let refused = calendar_ahead(&config, &Files, Local::now())
            .await
            .unwrap_err();
        assert!(refused.contains("Morning brief"), "{refused}");
        let dir = tempfile::tempdir().unwrap();
        let now = Local::now();
        let day = now.date_naive().format("%Y%m%d");
        std::fs::write(
            dir.path().join("cal.ics"),
            format!(
                "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Standup\r\n\
                 LOCATION:Room 2\r\nDTSTART:{day}T235800\r\nDTEND:{day}T235900\r\n\
                 END:VEVENT\r\nBEGIN:VEVENT\r\nUID:b\r\nSUMMARY:Holiday\r\n\
                 DTSTART;VALUE=DATE:{day}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
            ),
        )
        .unwrap();
        config.brief.calendar_files = dir.path().join("cal.ics").display().to_string();
        let ahead = calendar_ahead(&config, &Files, now).await.unwrap();
        assert_eq!(ahead.len(), 1, "all-day left out: {ahead:?}");
        assert_eq!(ahead[0].title, "Standup");
        assert_eq!(ahead[0].location.as_deref(), Some("Room 2"));
        let shown = calendar_records(&config, &Files, now).await.unwrap();
        let shown = shown.as_array().unwrap();
        assert!(
            shown.iter().any(|event| event["title"] == "Holiday"),
            "{shown:?}"
        );
        assert!(
            shown.iter().any(|event| event["place"] == "Room 2"),
            "{shown:?}"
        );
    }

    #[test]
    fn the_bridge_refuses_risky_and_missing_tools() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("bridge.json"),
            serde_json::json!({"mcp": {"ms": {
                "url": "http://127.0.0.1:1/mcp",
                "tools": {"mcp_ms_send_draft": {
                    "tool": "send_draft", "description": "Send", "risky": true,
                    "args": []
                }}
            }}})
            .to_string(),
        )
        .unwrap();
        let bridge = Bridge::new(dir.path());
        let tools = bridge.tools();
        assert_eq!(tools.len(), 1);
        assert!(tools[0].risky);
        let refused = bridge.call("mcp_ms_send_draft", "").unwrap_err();
        assert!(refused.contains("only use tools that read"), "{refused}");
        let missing = bridge.call("mcp_ms_nothing", "").unwrap_err();
        assert!(missing.contains("not turned on"), "{missing}");
    }
}
