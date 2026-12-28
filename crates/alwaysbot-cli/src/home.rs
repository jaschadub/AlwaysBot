//! `alwaysbot home`: connects Home Assistant, picks what the bot may see
//! and use, and tries a command. The settings window does the same; both
//! keep it in `home.json` (`alwaysbot_core::home`), the token in `keys.env`.
//!
//! [`sync`] gives the bot its `home_*` tools: three web tools that reach
//! only AlwaysBot's bridge, which holds the token and checks every call
//! against the devices picked.

use std::path::Path;
use std::sync::Mutex;

use alwaysbot_brain::home::{carry_out, Client, Heard, Talk};
use alwaysbot_core::home::{check_address, Act, Home, May, CONFIRM, DO, SEE, TOKEN_ENV};
use alwaysbot_core::reply::ReplyEvent;
use alwaysbot_core::{activity, keys};
use anyhow::{bail, Result};
use clap::Subcommand;

use crate::bridge;
use crate::mcp::read_key;
use crate::paths::Paths;
use crate::tools;

#[derive(Subcommand)]
pub enum HomeAction {
    /// Connect your Home Assistant: its address at home, then its access
    /// token, typed without showing it. Make the token in Home Assistant:
    /// your profile, Security, Long-lived access tokens
    Connect {
        /// Such as http://homeassistant.local:8123
        address: String,
    },
    /// Show the devices picked and how they are
    List {
        /// Every device Home Assistant has, to pick from
        #[arg(long)]
        all: bool,
    },
    /// Let the bot use these devices, such as light.office_desk
    Use {
        #[arg(required = true)]
        ids: Vec<String>,
        /// Ask before every use, whatever the device is
        #[arg(long)]
        ask: bool,
    },
    /// Let the bot look at these devices, not use them
    See {
        #[arg(required = true)]
        ids: Vec<String>,
    },
    /// Keep the bot away from these devices again
    Drop {
        #[arg(required = true)]
        ids: Vec<String>,
    },
    /// Try a command or question as you would say it, without a model
    Try {
        #[arg(required = true)]
        words: Vec<String>,
    },
    /// What the pet reacts to; an empty value ("") turns one off
    React {
        /// A thermometer: the pet shivers while it is colder than --below
        #[arg(long)]
        cold: Option<String>,
        /// Degrees, in the thermometer's own unit
        #[arg(long, allow_hyphen_values = true)]
        below: Option<f64>,
        /// A doorbell: the pet perks up and says so
        #[arg(long)]
        doorbell: Option<String>,
        /// A washer's status, running sensor or power plug: the pet brings
        /// an envelope when it is done
        #[arg(long)]
        laundry: Option<String>,
    },
    /// Disconnect: forget the address, the devices and the token
    Forget,
}

fn load(paths: &Paths) -> Result<Home> {
    Home::load(&paths.home).map_err(anyhow::Error::msg)
}

fn save(paths: &Paths, home: &Home) -> Result<()> {
    home.save(&paths.home).map_err(anyhow::Error::msg)
}

/// Whether the bot has a home set up.
pub fn wanted(paths: &Paths) -> bool {
    load(paths).is_ok_and(|home| home.ready())
}

/// What to say after the bot's home changes. Symbiont runs only on Linux, so
/// elsewhere there is nothing to restart.
fn restart_note() -> &'static str {
    restart_note_for(alwaysbot_core::symbiont_setup::supported())
}

fn restart_note_for(symbiont: bool) -> &'static str {
    if symbiont {
        "Commands such as \"lights off\" work at once. The bot's own tools \
         change when Symbiont restarts (`alwaysbot symbiont up`)."
    } else {
        "Commands such as \"lights off\" work at once."
    }
}

pub async fn run(paths: &Paths, action: HomeAction) -> Result<()> {
    let mut home = load(paths)?;
    match action {
        HomeAction::Connect { address } => {
            let url = check_address(&address).map_err(anyhow::Error::msg)?;
            let token = read_key("Home Assistant (its long-lived access token)")?;
            if token.is_empty() {
                bail!("no token was given; nothing was saved");
            }
            let client = Client::open(&url, &token)
                .await
                .map_err(anyhow::Error::msg)?;
            let about = client.about().await.map_err(anyhow::Error::msg)?;
            keys::save(&paths.home, TOKEN_ENV, &token)?;
            if home.url != url {
                // Another Home Assistant has other devices.
                home = Home {
                    url,
                    ..Home::default()
                };
            }
            save(paths, &home)?;
            println!(
                "Connected to {} (Home Assistant {}) at {}.",
                if about.name.is_empty() {
                    "your home"
                } else {
                    &about.name
                },
                about.version,
                home.url
            );
            println!(
                "The bot sees nothing yet: `alwaysbot home list --all` shows your devices, \
                 `alwaysbot home use <id>` and `alwaysbot home see <id>` pick them."
            );
        }
        HomeAction::List { all } => {
            let client = connected(paths, &home).await?;
            if all {
                let mut found = client.devices().await.map_err(anyhow::Error::msg)?;
                found.sort_by(|(a, _), (b, _)| (&a.area, &a.name).cmp(&(&b.area, &b.name)));
                for (device, state) in found {
                    let picked = match home.device(&device.id).map(|d| d.may) {
                        Some(May::Use) => " [use]",
                        Some(May::See) => " [see]",
                        None => "",
                    };
                    println!(
                        "{}{picked}  {}{}: {}",
                        device.id,
                        device.name,
                        room(&device.area),
                        state.describe()
                    );
                }
                return Ok(());
            }
            if home.devices.is_empty() {
                println!("No devices picked yet; `alwaysbot home list --all` shows them.");
            }
            let states = client
                .look(&home.devices)
                .await
                .map_err(anyhow::Error::msg)?;
            for device in &home.devices {
                let how = states
                    .iter()
                    .find(|s| s.id == device.id)
                    .map_or("not reachable".to_string(), |s| s.describe());
                let may = match (device.may, device.ask) {
                    (May::See, _) => "see",
                    (May::Use, true) => "use, asks first",
                    (May::Use, false) => "use",
                };
                println!(
                    "{} [{may}]  {}{}: {how}",
                    device.id,
                    device.name,
                    room(&device.area)
                );
            }
        }
        HomeAction::Use { ids, ask } => {
            pick(paths, &mut home, &ids, May::Use, ask).await?;
        }
        HomeAction::See { ids } => pick(paths, &mut home, &ids, May::See, false).await?,
        HomeAction::Drop { ids } => {
            for id in &ids {
                if home.device(id).is_none() {
                    bail!("{id} is not picked; `alwaysbot home list` shows what is");
                }
            }
            home.devices.retain(|d| !ids.contains(&d.id));
            save(paths, &home)?;
            println!(
                "The bot no longer sees {}. {}",
                ids.join(", "),
                restart_note()
            );
        }
        HomeAction::Try { words } => {
            if !home.ready() {
                bail!("no devices are picked yet; `alwaysbot home connect <address>` starts");
            }
            let text = words.join(" ");
            let mut talk = Talk::default();
            let now = chrono::Utc::now().timestamp();
            let mut heard = talk.hear(&text, "", &home, now);
            if let (Some(Heard::Say(question)), true) = (&heard, talk.waits(now)) {
                use std::io::Write;
                print!("{question} [yes/no] ");
                std::io::stdout().flush()?;
                let mut answer = String::new();
                std::io::stdin().read_line(&mut answer)?;
                heard = talk
                    .hear(&answer, "", &home, chrono::Utc::now().timestamp())
                    .or(Some(Heard::Say("Okay, I'll leave it.".into())));
            }
            match heard {
                None => println!(
                    "That is not a command for a device you picked, so it would go to the brain."
                ),
                Some(heard) => println!("{}", settle(paths, &home, heard).await),
            }
        }
        HomeAction::React {
            cold,
            below,
            doorbell,
            laundry,
        } => {
            let client = connected(paths, &home).await?;
            for id in [&cold, &doorbell, &laundry].into_iter().flatten() {
                if !id.is_empty() {
                    client
                        .state(id)
                        .await
                        .map_err(|e| anyhow::anyhow!("{id}: {e}"))?;
                }
            }
            if let Some(id) = cold {
                home.reacts.cold = id;
            }
            if let Some(below) = below {
                home.reacts.cold_below = Some(below);
            }
            if let Some(id) = doorbell {
                home.reacts.doorbell = id;
            }
            if let Some(id) = laundry {
                home.reacts.laundry = id;
            }
            if !home.reacts.cold.is_empty() && home.reacts.cold_below.is_none() {
                bail!("say how cold is cold with --below, such as --below 62");
            }
            save(paths, &home)?;
            let shown = |id: &str| {
                if id.is_empty() {
                    "off".to_string()
                } else {
                    id.to_string()
                }
            };
            println!(
                "Shivers: {}{}\nDoorbell: {}\nLaundry: {}",
                shown(&home.reacts.cold),
                match home.reacts.cold_below {
                    Some(below) if !home.reacts.cold.is_empty() => format!(", below {below}°"),
                    _ => String::new(),
                },
                shown(&home.reacts.doorbell),
                shown(&home.reacts.laundry)
            );
        }
        HomeAction::Forget => {
            let file = paths.home.join(alwaysbot_core::home::FILE);
            if file.exists() {
                std::fs::remove_file(&file)?;
            }
            keys::remove(&paths.home, TOKEN_ENV)?;
            println!(
                "Forgot Home Assistant and its token here. Delete the token in your Home \
                 Assistant profile too, under Security."
            );
        }
    }
    Ok(())
}

fn room(area: &str) -> String {
    if area.is_empty() {
        String::new()
    } else {
        format!(" ({area})")
    }
}

async fn connected(paths: &Paths, home: &Home) -> Result<Client> {
    if home.url.is_empty() {
        bail!("Home Assistant is not connected; `alwaysbot home connect <address>` does it");
    }
    Client::saved(&paths.home, home)
        .await
        .map_err(anyhow::Error::msg)
}

async fn pick(paths: &Paths, home: &mut Home, ids: &[String], may: May, ask: bool) -> Result<()> {
    let found = connected(paths, home)
        .await?
        .devices()
        .await
        .map_err(anyhow::Error::msg)?;
    for id in ids {
        let Some((device, _)) = found.iter().find(|(d, _)| &d.id == id) else {
            bail!("Home Assistant has no device {id}; `alwaysbot home list --all` shows them");
        };
        if may == May::Use && !device.usable() {
            bail!("{id} can only be looked at; use `alwaysbot home see {id}`");
        }
        let mut device = device.clone();
        device.may = may;
        device.ask |= ask;
        if may == May::See {
            device.ask = false;
        }
        match home.devices.iter_mut().find(|d| &d.id == id) {
            Some(old) => *old = device,
            None => home.devices.push(device),
        }
    }
    save(paths, home)?;
    for id in ids {
        let device = home.device(id).expect("just picked");
        let asks = device.asks();
        match may {
            May::See => println!("The bot may look at {}.", device.name),
            May::Use if asks.is_empty() => println!("The bot may use {}.", device.name),
            May::Use => println!(
                "The bot may use {}, and asks you every time to: {}.",
                device.name,
                asks.join(", ")
            ),
        }
    }
    println!("{}", restart_note());
    Ok(())
}

/// Does what was heard and says how it went, on one or more lines.
async fn settle(paths: &Paths, home: &Home, heard: Heard) -> String {
    let job = match heard {
        Heard::Say(line) => return line,
        Heard::Job(job) => job,
    };
    let (events, entry) = carry_out(&paths.home, home, &job).await;
    if let Some(entry) = entry {
        activity::record(paths, entry);
    }
    events
        .into_iter()
        .filter_map(|event| match event {
            ReplyEvent::Sentence(text) | ReplyEvent::Shown(text) => Some(text),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The question waiting for its yes in this terminal's chat.
static TALK: Mutex<Option<Talk>> = Mutex::new(None);

/// The answer in a terminal chat when `text` is a command or question
/// about the house, after doing it; `None` when it is not one.
pub async fn answer_here(text: &str, bot: &str) -> Option<String> {
    let paths = Paths::discover().ok()?;
    let home = load(&paths).ok().filter(Home::ready)?;
    let heard = TALK
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(Talk::default)
        .hear(text, bot, &home, chrono::Utc::now().timestamp())?;
    Some(settle(&paths, &home, heard).await)
}

// --- The bot's tools ---------------------------------------------------------

fn actions(only: Option<bool>, home: &Home) -> Vec<&'static str> {
    Act::NAMES
        .iter()
        .filter(|name| {
            Act::parse(name, Some(50.0)).is_ok_and(|act| {
                home.devices.iter().any(|d| {
                    d.may == May::Use
                        && d.call(act).is_some()
                        && only.is_none_or(|yes| d.needs_yes(act) == yes)
                })
            })
        })
        .copied()
        .collect()
}

/// The manifest and query keys of one `home_*` tool, or `None` when the
/// devices picked give it nothing to do.
fn manifest(name: &str, home: &Home, port: u16) -> Option<(String, Vec<String>)> {
    let actions = match name {
        SEE => Vec::new(),
        DO => actions(Some(false), home),
        _ => actions(Some(true), home),
    };
    if name != SEE && actions.is_empty() {
        return None;
    }
    let (description, tier, approval) = match name {
        SEE => (
            "How the devices in the user's home are right now: lights, doors, locks, \
             thermostat, sensors. Without a device it lists everything the user lets you see. \
             Use it before you say how something at home is.",
            "medium",
            "",
        ),
        DO => (
            "Uses a device in the user's home, such as switching a light or setting the \
             thermostat. Only when the user asked for it. Say what the result says, nothing \
             more.",
            "medium",
            "",
        ),
        _ => (
            "Does what needs the user's yes at home: unlocking, opening doors and gates, \
             turning an alarm off, and devices the user marked. The user is asked before every \
             call. Only when the user asked for it.",
            "high",
            "human_approval = true\n",
        ),
    };
    let mut text = format!(
        "# Written by AlwaysBot for the devices picked under Home (home.json), again at every\n\
         # `alwaysbot symbiont up`. Calls go to AlwaysBot's bridge on this computer, which\n\
         # holds Home Assistant's token and refuses any other device.\n\n\
         [tool]\nname = \"{name}\"\nversion = \"1.0.0\"\ndescription = \"{description}\"\n\
         timeout_seconds = 60\nrisk_tier = \"{tier}\"\n{approval}\n\
         [args.device]\nposition = 1\nrequired = {required}\ntype = \"literal_text\"\n\
         pattern = \"(?s).{{{least},100}}\"\n\
         description = \"The device's name, with its room if needed, such as desk lamp, office \
         lights or garage door\"\n",
        required = name != SEE,
        least = usize::from(name != SEE),
    );
    let mut keys = vec!["device".to_string()];
    if name != SEE {
        let list: Vec<String> = actions.iter().map(|a| format!("\"{a}\"")).collect();
        text.push_str(&format!(
            "\n[args.action]\nposition = 2\nrequired = true\ntype = \"enum\"\nallowed = [{}]\n\
             description = \"What to do\"\n\
             \n[args.value]\nposition = 3\nrequired = false\ntype = \"number\"\n\
             min_float = -50.0\nmax_float = 300.0\nallow_leading_dash = true\n\
             description = \"For set: percent, 0 to 100 (brightness, speed, how far open). For \
             set_temperature: degrees in the thermostat's own unit\"\n",
            list.join(", ")
        ));
        keys.extend(["action".to_string(), "value".to_string()]);
    }
    let query: Vec<String> = keys.iter().map(|k| format!("{k}={{{k}}}")).collect();
    text.push_str(&format!(
        "\n[http]\ncapability = \"{name}\"\nmethod = \"GET\"\n\
         url = \"http://127.0.0.1:{port}/home/{name}?{}\"\nsuccess_status = [200]\n\
         \n[output]\nformat = \"json\"\nmax_bytes = 65536\n",
        query.join("&")
    ));
    Some((text, keys))
}

/// Brings the project's `home_*` tools in line with the devices picked:
/// writes the ones that have something to do, removes the rest. Run before
/// the runtime starts, which reads the manifests. Returns what to tell the
/// user.
pub fn sync(paths: &Paths, project: &Path) -> Result<Vec<String>> {
    let home = match load(paths) {
        Ok(home) => home,
        // A file that cannot be read gives the bot nothing.
        Err(e) => {
            for name in [SEE, DO, CONFIRM] {
                tools::remove(project, name)?;
            }
            return Ok(vec![format!("the bot's home tools are off: {e:#}")]);
        }
    };
    let port = bridge::Settings::load(paths)?.port;
    let mut on = Vec::new();
    for name in [SEE, DO, CONFIRM] {
        let made = home.ready().then(|| manifest(name, &home, port)).flatten();
        let Some((text, query_keys)) = made else {
            if tools::manifest_path(project, name).exists() {
                tools::remove(project, name)?;
            }
            continue;
        };
        bridge::prepare_project(project)?;
        tools::install_local(
            project,
            &tools::LocalTool {
                name: name.to_string(),
                manifest: text,
                origin: format!("http://127.0.0.1:{port}"),
                path_prefix: format!("/home/{name}"),
                query_keys,
                key_env: bridge::TOKEN_ENV.to_string(),
            },
        )?;
        on.push(name);
    }
    Ok(if on.is_empty() {
        Vec::new()
    } else {
        vec![format!(
            "home tools on ({}) for {} devices",
            on.join(", "),
            home.devices.len()
        )]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alwaysbot_core::home::Device;

    #[test]
    fn symbiont_is_named_only_where_it_runs() {
        assert!(restart_note_for(true).contains("alwaysbot symbiont up"));
        assert!(!restart_note_for(false).contains("Symbiont"));
    }

    fn device(id: &str, may: May) -> Device {
        Device {
            id: id.into(),
            name: id.into(),
            may,
            ..Device::default()
        }
    }

    fn home(devices: Vec<Device>) -> Home {
        Home {
            url: "http://192.168.1.20:8123".into(),
            devices,
            ..Home::default()
        }
    }

    #[test]
    fn a_tool_offers_only_what_the_devices_picked_can_do() {
        let lamp = home(vec![device("light.a", May::Use)]);
        let (text, keys) = manifest(DO, &lamp, 8098).unwrap();
        assert!(text.contains(r#"allowed = ["on", "off", "set"]"#), "{text}");
        assert_eq!(keys, ["device", "action", "value"]);
        assert!(manifest(CONFIRM, &lamp, 8098).is_none());
        let seen = home(vec![device("light.a", May::See)]);
        assert!(manifest(DO, &seen, 8098).is_none());
        assert!(manifest(SEE, &seen, 8098).is_some());

        let lock = home(vec![device("lock.front", May::Use)]);
        let (text, _) = manifest(DO, &lock, 8098).unwrap();
        assert!(text.contains(r#"allowed = ["lock"]"#), "{text}");
        let (text, _) = manifest(CONFIRM, &lock, 8098).unwrap();
        assert!(text.contains(r#"allowed = ["open", "unlock"]"#), "{text}");
        let parsed: toml_edit::DocumentMut = text.parse().unwrap();
        assert_eq!(parsed["tool"]["human_approval"].as_bool(), Some(true));
        assert_eq!(parsed["tool"]["risk_tier"].as_str(), Some("high"));
    }

    #[test]
    fn the_project_follows_the_devices_picked() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        let project = paths.symbiont();
        std::fs::create_dir_all(project.join("tools")).unwrap();
        std::fs::write(project.join("symbiont.toml"), tools::OUTBOUND).unwrap();
        assert!(sync(&paths, &project).unwrap().is_empty());
        home(vec![
            device("light.a", May::Use),
            device("lock.front", May::Use),
        ])
        .save(&paths.home)
        .unwrap();
        assert_eq!(sync(&paths, &project).unwrap().len(), 1);
        let on = |name| tools::manifest_path(&project, name).exists();
        assert!(on(SEE) && on(DO) && on(CONFIRM));
        let outbound = std::fs::read_to_string(project.join("symbiont.toml")).unwrap();
        assert!(outbound.contains("/home/home_confirm"), "{outbound}");
        assert!(!outbound.contains("192.168.1.20"), "only the bridge");

        home(vec![device("light.a", May::See)])
            .save(&paths.home)
            .unwrap();
        sync(&paths, &project).unwrap();
        assert!(on(SEE) && !on(DO) && !on(CONFIRM));
        std::fs::remove_file(paths.home.join(alwaysbot_core::home::FILE)).unwrap();
        sync(&paths, &project).unwrap();
        assert!(!on(SEE));
    }
}
