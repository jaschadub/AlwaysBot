//! `alwaysbot watch`: list, add, remove and try watches
//! (`alwaysbot_core::watches`). Only the desktop app looks at them on a
//! clock; here they are set up and checked by hand.

use std::io::{BufRead, Write};

use alwaysbot_brain::watch::{self as calls, Bridge, MailTools};
use alwaysbot_core::activity::{self, AllowedBy, Entry, Kind};
use alwaysbot_core::paths::Paths;
use alwaysbot_core::reach::Reach;
use alwaysbot_core::watches::{self, Asked, Watch, WatchKind, Watches, Which};
use anyhow::{bail, Result};
use clap::Subcommand;

#[derive(Debug, Subcommand)]
pub enum WatchAction {
    /// List the watches
    List,
    /// Watch for mail from someone: a name from your contacts or mail, or
    /// an address. Needs a mail program's MCP server with `search_mail`
    /// turned on (Mailspring's)
    Mail {
        /// The name or address
        who: Vec<String>,
        /// Say the alert out loud too (never the subject)
        #[arg(long)]
        out_loud: bool,
        /// Minutes between looks
        #[arg(long, default_value_t = watches::DEFAULT_MINUTES)]
        every: u32,
        /// Take the only match without asking
        #[arg(long)]
        yes: bool,
    },
    /// Watch any turned-on tool that only reads, and be told when its
    /// answer has something new
    Tool {
        /// The tool's name as `alwaysbot mcp list` shows it (`mcp_...`)
        tool: String,
        /// Fixed arguments, one JSON object
        #[arg(long, default_value = "")]
        arguments: String,
        /// What it watches, in a few words, for the alert
        #[arg(long)]
        label: String,
        #[arg(long)]
        out_loud: bool,
        #[arg(long, default_value_t = watches::DEFAULT_MINUTES)]
        every: u32,
    },
    /// Be told before each event on your calendar (the one the morning
    /// brief reads)
    Calendar {
        /// Minutes before the event
        #[arg(long, default_value_t = watches::DEFAULT_LEAD)]
        before: u32,
        /// Say it out loud too, with the event's title
        #[arg(long)]
        out_loud: bool,
    },
    /// Stop a watch: its number in the list, a name, or `all`
    Remove { which: Vec<String> },
    /// Look at every watch once now and print what it holds (nothing is
    /// marked seen)
    Check,
}

pub async fn run(paths: &Paths, action: WatchAction) -> Result<()> {
    let file = paths.home.join(watches::FILE);
    match action {
        WatchAction::List => {
            for line in Watches::load(&file).lines() {
                println!("{line}");
            }
            println!("Watches are looked at by the desktop app while it runs.");
        }
        WatchAction::Mail {
            who,
            out_loud,
            every,
            yes,
        } => {
            let who = who.join(" ");
            if who.trim().is_empty() {
                bail!("say whose mail to watch for, such as `alwaysbot watch mail Dana`");
            }
            let bridge = Bridge::new(&paths.home);
            let tools = MailTools::find(&bridge);
            let Some(tool) = tools.search.clone() else {
                bail!("{}", MailTools::missing_hint(&bridge));
            };
            let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
            let folders = home.map(|h| watches::vcard_folders(&h)).unwrap_or_default();
            println!("Looking for {who} in your contacts and mail (on this computer)...");
            let people = calls::find_people(&bridge, &tools, &folders, &who);
            let person = match people.as_slice() {
                [] => {
                    let address = ask(&format!(
                        "I couldn't find {who}. Their address (empty to stop): "
                    ))?;
                    match watches::address_in(&address) {
                        Some(address) => watches::Person {
                            name: Some(who.clone()),
                            address,
                            from: "what you said",
                            count: 0,
                        },
                        None => bail!("no watch saved"),
                    }
                }
                [one] if yes => one.clone(),
                [one] => {
                    let answer = ask(&format!("Watch for mail from {}? [y/N] ", one.shown()))?;
                    if watches::reply(&answer, 0) != watches::Reply::Yes {
                        bail!("no watch saved");
                    }
                    one.clone()
                }
                many => {
                    for (i, p) in many.iter().enumerate() {
                        println!("{}. {} ({})", i + 1, p.shown(), p.from);
                    }
                    let answer = ask("Which one? ")?;
                    match watches::reply(&answer, many.len()) {
                        watches::Reply::Pick(n) => many[n].clone(),
                        watches::Reply::Address(address) => watches::Person {
                            name: Some(who.clone()),
                            address,
                            from: "what you said",
                            count: 0,
                        },
                        _ => bail!("no watch saved"),
                    }
                }
            };
            let name = person
                .name
                .clone()
                .or(Some(who.clone()))
                .filter(|n| !watches::is_address(n));
            let mut watch = Watch::mail(
                name.as_deref(),
                &person.address,
                &tool,
                chrono::Utc::now().timestamp(),
            );
            watch.out_loud = out_loud;
            watch.every_minutes = every;
            save(paths, watch)?;
        }
        WatchAction::Tool {
            tool,
            arguments,
            label,
            out_loud,
            every,
        } => {
            let bridge = Bridge::new(&paths.home);
            let turned = alwaysbot_brain::watch::Caller::tools(&bridge);
            match turned.iter().find(|t| t.name == tool) {
                None => bail!("`{tool}` is not turned on; `alwaysbot mcp list` shows the tools"),
                Some(t) if t.risky => bail!(
                    "`{tool}` may send, change or delete things; watches only use tools that read"
                ),
                Some(_) => {}
            }
            if !arguments.trim().is_empty() {
                alwaysbot_core::brief::fixed_arguments(&arguments)
                    .map_err(|e| anyhow::anyhow!("the arguments: {e}"))?;
            }
            let watch = Watch {
                id: 0,
                label: alwaysbot_core::card::plain(&label, 60),
                kind: WatchKind::Tool,
                tool,
                arguments,
                every_minutes: every,
                out_loud,
                created: chrono::Utc::now().timestamp(),
                checked: None,
                primed: false,
                seen: Vec::new(),
                failing: None,
                upcoming: Vec::new(),
            };
            save(paths, watch)?;
        }
        WatchAction::Calendar { before, out_loud } => {
            let config = alwaysbot_core::Config::load(&paths.config())?;
            let sources = alwaysbot_brain::brief::Live::new(&paths.home);
            if let Err(why) = calls::calendar_ready(&config, &sources) {
                bail!("{why}");
            }
            let mut watch = Watch::calendar(before, chrono::Utc::now().timestamp());
            watch.out_loud = out_loud;
            save(paths, watch)?;
        }
        WatchAction::Remove { which } => {
            let which = Which::parse(&which.join(" "));
            if matches!(&which, Which::Words(w) if w.is_empty()) {
                bail!("say which: its number in `alwaysbot watch list`, a name, or `all`");
            }
            let gone = Watches::update(&file, |w| w.remove(&which))?;
            if gone.is_empty() {
                bail!("no watch like that; `alwaysbot watch list` shows them");
            }
            for watch in gone {
                record(paths, "stopped a watch", &watch.label);
                println!("Stopped watching for {}.", watch.label);
            }
        }
        WatchAction::Check => {
            let saved = Watches::load(&file);
            if saved.watches.is_empty() {
                println!("{}", saved.lines()[0]);
            }
            let bridge = Bridge::new(&paths.home);
            for watch in &saved.watches {
                if let WatchKind::Calendar { .. } = watch.kind {
                    let config = alwaysbot_core::Config::load(&paths.config())?;
                    let sources = alwaysbot_brain::brief::Live::new(&paths.home);
                    let ahead =
                        calls::calendar_ahead(&config, &sources, chrono::Local::now()).await;
                    match ahead {
                        Ok(events) => {
                            println!("{}: {} event(s) still to come", watch.label, events.len());
                            for event in events.iter().take(10) {
                                let at = chrono::DateTime::from_timestamp(event.start, 0)
                                    .map(|t| {
                                        alwaysbot_core::hours::time(
                                            &t.with_timezone(&chrono::Local),
                                        )
                                    })
                                    .unwrap_or_default();
                                println!("  {at} {}", event.title);
                            }
                        }
                        Err(why) => println!("{}: could not read the calendar: {why}", watch.label),
                    }
                    continue;
                }
                if let WatchKind::Number {
                    source, list, rule, ..
                } = &watch.kind
                {
                    let (paths, source) = (paths.clone(), source.clone());
                    let read = move || alwaysbot_brain::items::fetch(&paths, &source);
                    match tokio::task::spawn_blocking(read).await? {
                        Ok(answer) => match rule.number(&answer, list) {
                            Some(number) => println!("{}: {}", watch.label, rule.sentence(number)),
                            None => println!("{}: the number is no longer there", watch.label),
                        },
                        Err(trouble) => {
                            println!("{}: could not look: {}", watch.label, trouble.why)
                        }
                    }
                    continue;
                }
                if let WatchKind::Checks { checks, .. } = &watch.kind {
                    let paths = paths.clone();
                    let checks = checks.clone();
                    let source = alwaysbot_core::canvas::item::Source::Checks { checks };
                    let read = move || alwaysbot_brain::items::fetch(&paths, &source);
                    match tokio::task::spawn_blocking(read).await? {
                        Ok(answer) => {
                            for one in answer.as_array().into_iter().flatten() {
                                let text = |key: &str| one[key].as_str().unwrap_or_default();
                                println!(
                                    "{} is {} ({})",
                                    text("name"),
                                    text("state"),
                                    text("detail")
                                );
                            }
                        }
                        Err(trouble) => {
                            println!("{}: could not look: {}", watch.label, trouble.why)
                        }
                    }
                    continue;
                }
                match calls::look(&bridge, watch) {
                    Ok(items) => {
                        println!("{}: {} item(s)", watch.label, items.len());
                        for item in items.iter().take(10) {
                            println!("  {}", item.title.as_deref().unwrap_or(&item.key));
                        }
                    }
                    Err(why) => println!("{}: could not look: {why}", watch.label),
                }
            }
        }
    }
    Ok(())
}

fn save(paths: &Paths, watch: Watch) -> Result<()> {
    let file = paths.home.join(watches::FILE);
    match Watches::update(&file, |w| w.add(watch))? {
        Ok(watch) => {
            record(paths, "started a watch", &watch.label);
            println!(
                "Watching for {} every {} minutes. The desktop app tells you when there is \
                 something new.",
                watch.label, watch.every_minutes
            );
            Ok(())
        }
        Err(why) => bail!("{why}"),
    }
}

fn record(paths: &Paths, what: &str, label: &str) {
    activity::record(
        paths,
        Entry::new(Kind::Watch, what)
            .target(label.to_string())
            .allowed_by(AllowedBy::YouAsked)
            .reach(Reach::ThisComputer),
    );
}

fn ask(question: &str) -> Result<String> {
    print!("{question}");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

/// The answer in a terminal chat when `text` is about watches: the list,
/// or how to set one up, since only the desktop app looks at them. `None`
/// when it is not about watches.
pub fn answer_here(text: &str) -> Option<String> {
    Some(match watches::understand(text)? {
        Asked::List => {
            let saved = Paths::discover()
                .map(|p| Watches::load(&p.home.join(watches::FILE)))
                .unwrap_or_default();
            saved.lines().join("\n")
        }
        Asked::MailFrom { who, .. } => format!(
            "Watches run in the desktop app, so none was set here. Ask the face or pet there, \
             or run `alwaysbot watch mail {who}`."
        ),
        Asked::Calendar { lead, .. } => format!(
            "Watches run in the desktop app, so none was set here. Ask the face or pet there, \
             or run `alwaysbot watch calendar --before {lead}`."
        ),
        Asked::Number { aim, .. } => format!(
            "Watches run in the desktop app, so none was set for {}. Ask the face or pet there.",
            aim.rule.label()
        ),
        Asked::Stop(_) => "Watches are stopped in the desktop app or with `alwaysbot watch \
                           remove`; nothing was changed here."
            .to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_terminal_chat_does_not_pretend_to_set_a_watch() {
        let line = answer_here("alert me when mail arrives from Dana").unwrap();
        assert!(line.contains("alwaysbot watch mail Dana"), "{line}");
        assert!(answer_here("what's the weather").is_none());
        let line = answer_here("alert me 15 minutes before my meetings").unwrap();
        assert!(line.contains("--before 15"), "{line}");
    }
}
