//! Presses on the buttons of canvas items
//! (`alwaysbot_core::canvas::item::Action`). A recipe may come from
//! somebody else, so what is asked about comes from what would really run,
//! never from the words on the button.

use alwaysbot_core::activity::{AllowedBy, Entry, Kind};
use alwaysbot_core::approval::{self, Held, Standing};
use alwaysbot_core::canvas::item::Action;
use alwaysbot_core::home::{Act, Device, Home, May};
use alwaysbot_core::paths::Paths;
use alwaysbot_core::permissions::{self, Preset};
use alwaysbot_core::reach::Reach;
use alwaysbot_core::reply::ReplyEvent;
use alwaysbot_core::skills;

use crate::home::{carry_out, Job};
use crate::mcp;
use crate::watch::{Bridge, Caller};

/// The question before a press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub title: String,
    pub line: String,
    /// All that is sent.
    pub details: Vec<String>,
    /// The name an "always" is kept under, when there may be one.
    pub standing: Option<String>,
    /// The user said always before.
    pub agreed: bool,
}

/// What `action` would do now, or why it cannot.
pub fn question(paths: &Paths, action: &Action) -> Result<Question, String> {
    if permissions::current(&paths.symbiont()) == Some(Preset::Locked) {
        return Err("Your settings turn down everything the bot could do for you.".to_string());
    }
    let standing = Standing::load(&paths.standing_answers());
    match action {
        Action::Skill { skill, command } => {
            if !cfg!(target_os = "linux") {
                return Err("Skills run on Linux only for now.".to_string());
            }
            if standing.get(skills::RUN) == Some(false) {
                return Err("You said never to run commands of skills.".to_string());
            }
            let skill = skills::load(&paths.home, skill)?;
            let read = skills::Command::read(&skill.files(), command)?;
            let sites = skill.access.sites.join(", ");
            Ok(Question {
                title: format!("Run {}?", approval::spoken_script(&read.script)),
                line: match sites.is_empty() {
                    true => format!("A command of the skill {}", skill.name()),
                    false => format!("A command of the skill {}. Reaches {sites}", skill.name()),
                },
                details: call(skills::RUN, "command", command)?,
                standing: None,
                agreed: false,
            })
        }
        Action::Tool { tool, arguments } => {
            if standing.get(tool) == Some(false) {
                return Err(format!("You said never to use {tool}."));
            }
            let tools = Bridge::new(&paths.home).tools();
            let there = tools
                .iter()
                .find(|there| there.name == *tool)
                .ok_or_else(|| format!("The tool {tool} is not turned on."))?;
            Ok(Question {
                title: format!("Use {}?", approval::spoken_tool(&there.tool)),
                line: match there.risky {
                    true => format!("Of {}. It may send, change or delete things", there.server),
                    false => format!("Of {}", there.server),
                },
                details: call(tool, "arguments", arguments)?,
                standing: None,
                agreed: false,
            })
        }
        Action::Home { .. } => {
            let home = Home::load(&paths.home)?;
            let (device, act) = at_home(&home, action)?;
            // What asks in the chat asks here too, every time.
            let standing_name = (!device.needs_yes(act))
                .then(|| format!("canvas button {}", action_key(&device, act)));
            Ok(Question {
                title: act.question(&device.name),
                line: "At home, through Home Assistant".to_string(),
                details: Vec::new(),
                agreed: standing_name
                    .as_ref()
                    .is_some_and(|name| standing.get(name) == Some(true)),
                standing: standing_name,
            })
        }
    }
}

fn action_key(device: &Device, act: Act) -> String {
    format!("{} {}", device.id, act.question("").to_lowercase())
        .trim_end_matches(['?', ' '])
        .to_string()
}

/// All of `tool`'s call, a line for each value. One that is too long to be
/// shown whole is no question anybody can answer.
fn call(tool: &str, name: &str, sent: &str) -> Result<Vec<String>, String> {
    if sent.trim().is_empty() {
        return Ok(Vec::new());
    }
    let held = Held {
        id: String::new(),
        tool: tool.to_string(),
        arguments: vec![(name.to_string(), sent.to_string())],
        after_private: false,
    };
    let details = approval::details(&held);
    match details.left_out {
        0 => Ok(details.lines),
        _ => Err("What this button sends is too long to show, so it can't run.".to_string()),
    }
}

/// The device by its id or, from a recipe a brain wrote, by its name. Only
/// one the user picked for use.
fn at_home(home: &Home, action: &Action) -> Result<(Device, Act), String> {
    let Action::Home { device, act, value } = action else {
        return Err("That is nothing at home.".to_string());
    };
    let wanted = device.trim().to_lowercase();
    let wanted = wanted.strip_prefix("the ").unwrap_or(&wanted);
    let mut named = home
        .devices
        .iter()
        .filter(|there| there.name.to_lowercase() == wanted);
    let found = home.device(device).or_else(|| {
        let first = named.next()?;
        named.next().is_none().then_some(first)
    });
    let found = found
        .filter(|there| there.may == May::Use)
        .ok_or_else(|| format!("{device} is not one of the devices you picked for use."))?;
    let act = Act::parse(act, value.map(f64::from))?;
    if found.call(act).is_none() {
        return Err(format!("{} cannot do that.", found.name));
    }
    Ok((found.clone(), act))
}

/// Does it, once the user said yes. Returns what to say and what the
/// activity log keeps, which never has what was sent. It blocks.
pub fn run(
    paths: &Paths,
    action: &Action,
    by: AllowedBy,
) -> (Result<String, String>, Option<Entry>) {
    // It may have changed since the question.
    if let Err(why) = question(paths, action) {
        return (Err(why), None);
    }
    match action {
        Action::Skill { skill, command } => {
            let sites = skills::load(&paths.home, skill)
                .map(|skill| skill.access.sites.join(", "))
                .unwrap_or_default();
            let entry = Entry::new(Kind::Tool, format!("ran a command of the skill {skill}"))
                .reach(match sites.is_empty() {
                    true => Reach::ThisComputer,
                    false => Reach::Cloud,
                })
                .target(sites)
                .allowed_by(by);
            let ran = crate::items::skill_command("press", skill, command);
            (
                ran.map(|out| said(&String::from_utf8_lossy(&out))),
                Some(entry),
            )
        }
        Action::Tool { tool, arguments } => {
            let entry = Entry::new(Kind::Tool, format!("used {tool}")).allowed_by(by);
            let answer = Bridge::new(&paths.home)
                .agreed_call(tool, arguments)
                .and_then(|answer| alwaysbot_core::brief::tool_answer(&answer));
            (answer.map(|(text, _)| said(&text)), Some(entry))
        }
        Action::Home { .. } => home(paths, action, by),
    }
}

fn home(paths: &Paths, action: &Action, by: AllowedBy) -> (Result<String, String>, Option<Entry>) {
    let work = || {
        let home = Home::load(&paths.home)?;
        let act = at_home(&home, action)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let job = Job::Do {
            acts: vec![act],
            confirmed: true,
        };
        Ok::<_, String>(runtime.block_on(carry_out(&paths.home, &home, &job)))
    };
    match work() {
        Ok((events, entry)) => {
            let sentence = events.into_iter().find_map(|event| match event {
                ReplyEvent::Sentence(said) => Some(said),
                _ => None,
            });
            let sentence = sentence.unwrap_or_else(|| "Done.".to_string());
            match entry {
                Some(entry) => (Ok(sentence), Some(entry.allowed_by(by))),
                None => (Err(sentence), None),
            }
        }
        Err(why) => (Err(why), None),
    }
}

/// "Done.", with the first line of a short answer.
fn said(answer: &str) -> String {
    let answer = answer.trim();
    let structured = answer.starts_with(['{', '[', '<']);
    match answer.lines().next() {
        Some(line) if !structured && line.chars().count() <= 160 => {
            format!("Done. {}", mcp::clean(line, 160))
        }
        _ => "Done.".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(home: &std::path::Path) -> Paths {
        Paths {
            home: home.to_path_buf(),
        }
    }

    fn act(device: &str, act: &str) -> Action {
        Action::Home {
            device: device.to_string(),
            act: act.to_string(),
            value: None,
        }
    }

    #[test]
    fn a_question_names_what_really_happens() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let device = |id: &str, name: &str, may| Device {
            id: id.into(),
            name: name.into(),
            area: String::new(),
            class: String::new(),
            may,
            ask: false,
        };
        let home = Home {
            devices: vec![
                device("light.desk", "Desk lamp", May::Use),
                device("lock.front", "Front door", May::Use),
                device("light.hall", "Hall", May::See),
            ],
            ..Home::default()
        };
        home.save(dir.path()).unwrap();
        let lamp = question(&paths, &act("the desk lamp", "off")).unwrap();
        assert_eq!(lamp.title, "Turn off Desk lamp?");
        assert!(lamp.standing.is_some() && !lamp.agreed);
        // A yes to off is none to on, and a door asks every time.
        let mut standing = Standing::load(&paths.standing_answers());
        standing.set(&lamp.standing.unwrap(), true);
        standing.save(&paths.standing_answers()).unwrap();
        assert!(question(&paths, &act("light.desk", "off")).unwrap().agreed);
        assert!(!question(&paths, &act("light.desk", "on")).unwrap().agreed);
        let door = question(&paths, &act("Front door", "unlock")).unwrap();
        assert_eq!(
            (door.title.as_str(), door.standing),
            ("Unlock Front door?", None)
        );
        for (device, what) in [("Hall", "on"), ("Oven", "on"), ("Desk lamp", "unlock")] {
            assert!(question(&paths, &act(device, what)).is_err(), "{device}");
        }
    }

    #[test]
    fn a_tool_is_shown_with_all_it_sends() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let bridge = serde_json::json!({"mcp": {"mail": {
            "url": "http://127.0.0.1:1/mcp",
            "tools": {"mcp_mail_send": {
                "tool": "send_mail", "description": "Send", "risky": true, "args": []
            }}
        }}});
        std::fs::write(dir.path().join("bridge.json"), bridge.to_string()).unwrap();
        let send = |tool: &str| Action::Tool {
            tool: tool.to_string(),
            arguments: r#"{"to": "x@example.com", "text": "Hi\nthere"}"#.to_string(),
        };
        let asked = question(&paths, &send("mcp_mail_send")).unwrap();
        assert_eq!(asked.title, "Use send mail?");
        assert!(asked.line.contains("may send"), "{}", asked.line);
        assert_eq!(asked.details, ["to: x@example.com", "text: Hi there"]);
        assert!(asked.standing.is_none());
        assert!(question(&paths, &send("mcp_mail_other")).is_err());
        let mut standing = Standing::load(&paths.standing_answers());
        standing.set("mcp_mail_send", false);
        standing.save(&paths.standing_answers()).unwrap();
        assert!(
            question(&paths, &send("mcp_mail_send")).is_err(),
            "never means never"
        );
        let (ran, entry) = run(&paths, &send("mcp_mail_send"), AllowedBy::YouOnce);
        assert!(ran.is_err() && entry.is_none());
    }
}
