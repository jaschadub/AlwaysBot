//! Cards with something to press (`alwaysbot_core::canvas::panel`): reads
//! this computer's controls, the clipboard and the newest downloads, and
//! does what a press on any of the cards asks for.
//!
//! What was copied is kept in this program's memory only, while the card is
//! up: it is in no file, no log and never given to a brain.

use std::path::{Path, PathBuf};

use alwaysbot_audio::knobs;
use alwaysbot_brain::home::{carry_out, Job};
use alwaysbot_core::agent_hooks::{self, Tool};
use alwaysbot_core::canvas::agents;
use alwaysbot_core::canvas::panel::{
    self, ask, house, news, timer, Block, Button, Carry, Line, Value,
};
use alwaysbot_core::home::Home;
use alwaysbot_core::mic::MicSwitch;
use alwaysbot_core::reply::ReplyEvent;

use super::*;

const MAX_COPIES: usize = 10;
const MAX_FILES: usize = 8;

// --- Controls ----------------------------------------------------------------

/// The volume and switches this computer has, and the bot's own.
pub(super) fn controls(paths: &Paths) -> Result<Fetched, Trouble> {
    let config = Config::load(&paths.config()).map_err(|e| e.to_string())?;
    let switch = |key: &str, label: &str, detail: String, on: bool| Block::Switch {
        key: key.to_string(),
        label: label.to_string(),
        detail,
        on,
    };
    let (speakers, microphone, bluetooth) = std::thread::scope(|scope| {
        let speakers = scope.spawn(knobs::speakers);
        let microphone = scope.spawn(knobs::microphone);
        let bluetooth = scope.spawn(knobs::bluetooth);
        (
            speakers.join().ok().flatten(),
            microphone.join().ok().flatten(),
            bluetooth.join().ok().flatten(),
        )
    });
    let mut blocks = Vec::new();
    if let Some(level) = speakers {
        blocks.push(Block::Slider {
            key: "volume".to_string(),
            label: "Volume".to_string(),
            detail: "Volume".to_string(),
            value: level.percent.min(100.0),
            min: 0.0,
            max: 100.0,
            step: 1.0,
            unit: "%".to_string(),
        });
        blocks.push(switch("sound", "Sound", String::new(), !level.muted));
    }
    if let Some(level) = microphone {
        let detail = "for every program".to_string();
        blocks.push(switch("microphone", "Microphone", detail, !level.muted));
    }
    if let Some(bluetooth) = bluetooth {
        let detail = bluetooth.connected.join(", ");
        blocks.push(switch("bluetooth", "Bluetooth", detail, bluetooth.on));
    }
    if !blocks.is_empty() {
        blocks.push(Block::Heading {
            text: config.bot.name.clone(),
        });
    }
    if !config.voice.text_only {
        let muted = MicSwitch::load(&paths.mic()).muted;
        blocks.push(switch(
            "listens",
            "Listens and talks",
            String::new(),
            !muted,
        ));
    }
    let quiet = alwaysbot_core::dnd::reason_now(&paths.dnd(), &config.dnd.quiet_hours);
    let until = quiet.as_ref().map(|quiet| quiet.short());
    let detail = until.unwrap_or_default();
    blocks.push(switch("dnd", "Do not disturb", detail, quiet.is_some()));
    Ok(panel::Card::new(blocks).fetched(None))
}

fn control(app: &AppHandle, paths: &Paths, key: &str, value: &Value) -> Result<(), String> {
    let failed = |what: &str| format!("The {what} could not be changed.");
    let ok = |done: bool, what: &str| if done { Ok(()) } else { Err(failed(what)) };
    let tell = |command| app.state::<crate::Link>().tell(command);
    match (key, value) {
        ("volume", Value::Number(percent)) => ok(knobs::set_volume(*percent), "volume"),
        ("sound", Value::On(on)) => ok(knobs::mute_speakers(!on), "sound"),
        ("microphone", Value::On(on)) => ok(knobs::mute_microphone(!on), "microphone"),
        ("bluetooth", Value::On(on)) => ok(knobs::set_bluetooth(*on), "Bluetooth"),
        ("listens", Value::On(on)) => {
            if MicSwitch::load(&paths.mic()).muted == *on {
                tell(Command::ToggleMute);
            }
            Ok(())
        }
        ("dnd", Value::On(on)) => {
            tell(Command::Dnd(*on));
            Ok(())
        }
        _ => Ok(()),
    }
}

// --- Copies and downloads ----------------------------------------------------

struct Copy {
    id: u64,
    text: String,
    at: i64,
}

/// The newest copies, newest first, and the last text that was seen.
struct Copies {
    list: Vec<Copy>,
    next: u64,
    seen: String,
}

static COPIES: Mutex<Copies> = Mutex::new(Copies {
    list: Vec::new(),
    next: 0,
    seen: String::new(),
});

fn copies() -> std::sync::MutexGuard<'static, Copies> {
    COPIES.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn forget_copies() {
    copies().list.clear();
}

impl Copies {
    fn take(&mut self, text: String, now: i64) {
        if text == self.seen {
            return;
        }
        self.seen.clone_from(&text);
        if text.trim().is_empty() || panel::secret(&text) {
            return;
        }
        self.list.retain(|copy| copy.text != text);
        self.next += 1;
        let id = self.next;
        self.list.insert(0, Copy { id, text, at: now });
        self.list.truncate(MAX_COPIES);
    }
}

pub(super) fn clips() -> Result<Fetched, Trouble> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let missing = match runtime.block_on(crate::clipboard::look()) {
        Ok(Some(text)) => {
            copies().take(text, now());
            None
        }
        Ok(None) => None,
        Err(why) => Some(why),
    };
    let mut blocks = vec![Block::Heading {
        text: "Copied".to_string(),
    }];
    let held = copies();
    for copy in &held.list {
        let mut line = Line::new(format!("copy:{}", copy.id), panel::short(&copy.text, 160));
        line.at = copy.at;
        let whole = copy.text.chars().count() <= panel::MAX_CARRIED;
        line.carry = whole.then(|| Carry::Text(copy.text.clone()));
        line.buttons = vec![Button::new(format!("copy:{}", copy.id), "Copy")];
        blocks.push(Block::Line(line));
    }
    if let Some(why) = missing {
        blocks.push(Block::Note { text: why });
    } else if held.list.is_empty() {
        blocks.push(Block::Note {
            text: "What you copy while this card is up shows here.".to_string(),
        });
    } else {
        blocks.push(Block::Buttons {
            buttons: vec![Button::new("clear", "Clear copies")],
        });
    }
    drop(held);
    blocks.push(Block::Heading {
        text: "Newest downloads".to_string(),
    });
    let files = downloads().map(|folder| newest(&folder));
    match files {
        Some(files) if !files.is_empty() => blocks.extend(files.into_iter().map(Block::Line)),
        _ => blocks.push(Block::Note {
            text: "Nothing in your downloads folder.".to_string(),
        }),
    }
    blocks.push(Block::Note {
        text: "Copies stay in memory until you close this card or the canvas. Text that a \
               password manager marks, or that looks like a password, is left out."
            .to_string(),
    });
    Ok(panel::Card::new(blocks).fetched(None))
}

fn downloads() -> Option<PathBuf> {
    let user = directories::UserDirs::new()?;
    let folder = user.download_dir().map(Path::to_path_buf);
    folder.or_else(|| Some(user.home_dir().join("Downloads")))
}

/// The newest files in `folder`, without hidden and unfinished ones.
fn newest(folder: &Path) -> Vec<Line> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut files: Vec<(i64, u64, String)> = entries
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let about = entry.metadata().ok().filter(|about| about.is_file())?;
            let unfinished = [".part", ".crdownload", ".download", ".tmp"];
            let shown = !name.starts_with('.') && !unfinished.iter().any(|end| name.ends_with(end));
            let changed = about.modified().ok()?;
            let at = changed
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_secs();
            shown.then_some((i64::try_from(at).ok()?, about.len(), name))
        })
        .collect();
    files.sort_by(|a, b| b.cmp(a));
    files.truncate(MAX_FILES);
    files
        .into_iter()
        .filter(|(_, _, name)| name.len() <= 180)
        .map(|(at, size, name)| {
            let mut line = Line::new(format!("file:{name}"), name.clone());
            line.at = at;
            line.detail = sized(size);
            line.carry = tauri::Url::from_file_path(folder.join(&name))
                .ok()
                .map(|address| Carry::File(address.to_string()));
            if !runs(&name) {
                line.buttons
                    .push(Button::new(format!("open:{name}"), "Open"));
            }
            line.buttons
                .push(Button::new(format!("folder:{name}"), "Show in folder"));
            line
        })
        .collect()
}

fn sized(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let bytes = bytes as f64;
    match bytes {
        b if b >= 1e9 => format!("{:.1} GB", b / 1e9),
        b if b >= 1e6 => format!("{:.1} MB", b / 1e6),
        b if b >= 1e3 => format!("{:.0} kB", b / 1e3),
        b => format!("{b:.0} bytes"),
    }
}

/// Opening it could start a program, so the card only shows its folder.
fn runs(name: &str) -> bool {
    const PROGRAMS: &[&str] = &[
        "app",
        "appimage",
        "bat",
        "cmd",
        "com",
        "command",
        "cpl",
        "deb",
        "desktop",
        "dmg",
        "exe",
        "flatpakref",
        "hta",
        "jar",
        "js",
        "jse",
        "lnk",
        "msi",
        "pif",
        "pkg",
        "ps1",
        "py",
        "reg",
        "rpm",
        "run",
        "scr",
        "sh",
        "url",
        "vbe",
        "vbs",
        "wsf",
    ];
    let end = name.rsplit_once('.').map(|(_, end)| end.to_lowercase());
    end.is_none_or(|end| PROGRAMS.contains(&end.as_str()))
}

fn clip(key: &str) -> Result<(), String> {
    if key == "clear" {
        forget_copies();
        return Ok(());
    }
    let (what, which) = key.split_once(':').ok_or("There is no such button.")?;
    if what == "copy" {
        let text = copies()
            .list
            .iter()
            .find(|copy| copy.id.to_string() == which)
            .map(|copy| copy.text.clone())
            .ok_or("That copy is gone.")?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        return runtime.block_on(alwaysbot_brain::copy::to_clipboard(&text));
    }
    // Only a file that is in the folder now, by its plain name.
    let folder = downloads().ok_or("I found no downloads folder.")?;
    let known = newest(&folder)
        .iter()
        .any(|line| line.key == format!("file:{which}"));
    let target = match what {
        "open" if known && !runs(which) => folder.join(which),
        "folder" if known => folder,
        _ => return Err("That file is gone.".to_string()),
    };
    crate::sheet::hand_to_opener(&target.to_string_lossy())
        .map_err(|e| format!("It could not be opened: {e}."))
}

// --- Presses -----------------------------------------------------------------

/// Does what the press on the sheet `id` asks for, on a thread of its own,
/// and reads the card again.
pub(super) fn press(app: &AppHandle, id: &str, key: String, value: Value) -> Result<(), String> {
    let feed = state(app)
        .and_then(|state| state.feed(id))
        .ok_or("That sheet has no buttons.")?;
    if let Some(line) = key.strip_prefix("page:") {
        let page = state(app)
            .and_then(|state| {
                let fetched = state.brought.get(&feed)?.fetched.as_ref()?;
                Some(panel::on(fetched)?.line(line)?.page.clone())
            })
            .filter(|page| !page.is_empty())
            .ok_or("There is no page to open.")?;
        return crate::sheet::sheet_open_link(page);
    }
    if let Some(next) = changed(&feed, &key, &value)? {
        next.check()?;
        change(app, |state| {
            state.edit(id, |sheet| {
                sheet.origin = Origin::Live { feed: next };
            });
            // What was there stays until the new one is read.
            let new = state.feed(id);
            let before = state.brought.get(&feed).and_then(|b| b.fetched.clone());
            if let (Some(new), Some(before)) = (new, before) {
                let brought = state.brought.entry(new).or_default();
                brought.fetched.get_or_insert(before);
            }
        });
        freshen(app);
        return Ok(());
    }
    let app = app.clone();
    std::thread::spawn(move || {
        if let Err(why) = done(&app, &feed, &key, &value) {
            trouble(&app, &sentence(&why));
        }
        fetch(&app, &feed);
    });
    Ok(())
}

/// The feed after a city or site was added or taken off.
fn changed(feed: &Feed, key: &str, value: &Value) -> Result<Option<Feed>, String> {
    let edit = |list: &[String], new: Option<String>| -> Option<Vec<String>> {
        let mut list = list.to_vec();
        match (key.strip_prefix("drop:"), new) {
            (Some(gone), _) => list.retain(|one| one != gone),
            (None, Some(new)) if key == "add" => {
                if !list.iter().any(|one| one.eq_ignore_ascii_case(&new)) {
                    list.push(new);
                }
            }
            _ => return None,
        }
        Some(list)
    };
    let typed = match value {
        Value::Text(text) if !text.trim().is_empty() => Some(text.trim()),
        _ => None,
    };
    Ok(match feed {
        Feed::Clock { cities } => {
            edit(cities, typed.map(ask::city)).map(|cities| Feed::Clock { cities })
        }
        Feed::News { sites } => {
            let new = match typed {
                Some(text) => Some(news::site(text).ok_or("Write a site like lwn.net.")?),
                None => None,
            };
            edit(sites, new).map(|sites| Feed::News { sites })
        }
        _ => None,
    })
}

fn done(app: &AppHandle, feed: &Feed, key: &str, value: &Value) -> Result<(), String> {
    let paths = state(app)
        .map(|state| state.paths.clone())
        .ok_or("The canvas is not ready.")?;
    match feed {
        Feed::Timer => timer::press(&paths.home, &paths.reminders(), key, value, now()),
        Feed::Controls => {
            control(app, &paths, key, value)?;
            // The bot's own switches are its engine's to turn.
            std::thread::sleep(Duration::from_millis(250));
            Ok(())
        }
        Feed::Clips => clip(key),
        Feed::Home => at_home(app, &paths, key, value),
        Feed::Agents => watch(key),
        _ => Ok(()),
    }
}

/// Adds AlwaysBot's command to the hooks of the tool whose button was
/// pressed, as `alwaysbot agents watch` does. The words above the button say
/// so.
fn watch(key: &str) -> Result<(), String> {
    let tool = key
        .strip_prefix(agents::WATCH)
        .and_then(|id| Tool::ALL.into_iter().find(|tool| tool.id() == id))
        .ok_or("There is no such agent.")?;
    // Next to an AppImage's own program is a folder that is gone when it
    // quits, so there only the one of the terminal will do.
    let program = match std::env::var_os("APPIMAGE") {
        Some(_) => alwaysbot_core::autostart::on_path("alwaysbot"),
        None => alwaysbot_core::program::command_line(),
    }
    .ok_or("The alwaysbot command is not installed here, and the hooks need it.")?;
    let command = agent_hooks::command(tool, &program);
    agent_hooks::switch(&tool.file(), tool, Some(&command)).map(|_| ())
}

fn at_home(app: &AppHandle, paths: &Paths, key: &str, value: &Value) -> Result<(), String> {
    let home = Home::load(&paths.home)?;
    let (device, act) = house::pressed(&home, key, value)?;
    if device.needs_yes(act) {
        let name = device.name.clone();
        app.state::<crate::Link>()
            .tell(Command::AskHome(device, act));
        return Err(format!("{name}: your bot asks first. Answer it with yes"));
    }
    let job = Job::Do {
        acts: vec![(device, act)],
        confirmed: false,
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let (said, entry) = runtime.block_on(carry_out(&paths.home, &home, &job));
    let Some(entry) = entry else {
        let why = said.into_iter().find_map(|event| match event {
            ReplyEvent::Sentence(why) => Some(why),
            _ => None,
        });
        return Err(why.unwrap_or_else(|| "That did not work".to_string()));
    };
    activity::record(paths, entry);
    // Home Assistant needs a moment until it says so itself.
    std::thread::sleep(Duration::from_millis(400));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_kept_once_and_passwords_not_at_all() {
        let mut held = Copies {
            list: Vec::new(),
            next: 0,
            seen: String::new(),
        };
        for text in ["one", "one", "two", "xK9$mPq2vL7!", "one", " "] {
            held.take(text.to_string(), 5);
        }
        let texts: Vec<&str> = held.list.iter().map(|copy| copy.text.as_str()).collect();
        assert_eq!(texts, ["one", "two"]);
        for n in 0..30 {
            held.take(format!("line {n}"), 6);
        }
        assert_eq!(held.list.len(), MAX_COPIES);
    }

    #[test]
    fn the_newest_finished_downloads_are_listed() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["a.pdf", ".hidden", "b.iso.part", "setup.exe"] {
            std::fs::write(folder.path().join(name), "x").unwrap();
        }
        std::fs::create_dir(folder.path().join("folder.d")).unwrap();
        let mut found = newest(folder.path());
        found.sort_by(|a, b| a.title.cmp(&b.title));
        let told: Vec<_> = found
            .iter()
            .map(|line| (line.title.as_str(), line.buttons.len()))
            .collect();
        assert_eq!(told, [("a.pdf", 2), ("setup.exe", 1)]);
        assert!(matches!(&found[0].carry, Some(Carry::File(at)) if at.ends_with("/a.pdf")));
        assert_eq!(sized(1_500_000), "1.5 MB");
    }

    #[test]
    fn cities_and_sites_are_added_and_taken_off() {
        let clock = Feed::Clock {
            cities: vec!["Tokyo".to_string()],
        };
        let add = |feed: &Feed, text: &str| changed(feed, "add", &Value::Text(text.to_string()));
        assert_eq!(
            add(&clock, "london").unwrap(),
            Some(Feed::Clock {
                cities: vec!["Tokyo".to_string(), "London".to_string()]
            })
        );
        assert_eq!(add(&clock, "tokyo").unwrap(), Some(clock.clone()));
        assert_eq!(
            changed(&clock, "drop:Tokyo", &Value::None).unwrap(),
            Some(Feed::Clock { cities: vec![] })
        );
        assert!(add(&Feed::News { sites: vec![] }, "no site").is_err());
        assert_eq!(add(&Feed::Timer, "4").unwrap(), None);
    }
}
