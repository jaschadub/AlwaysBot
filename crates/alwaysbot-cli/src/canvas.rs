//! `alwaysbot canvas`: sheets from scripts and other programs. They go in
//! the canvas's file, which the desktop app watches, so it works whether
//! or not the app is running. A program can only change sheets that
//! programs put there.

use std::io::Read;
use std::path::{Path, PathBuf};

use alwaysbot_brain::watch::{Bridge, Caller};
use alwaysbot_core::canvas::board::{self, Board, Origin};
use alwaysbot_core::canvas::feeds::{self, Feed};
use alwaysbot_core::canvas::item::{self, Item};
use alwaysbot_core::canvas::surface::{self, Message};
use alwaysbot_core::canvas::{compose, facts, logs, look, panel, short_hash, text_of};
use alwaysbot_core::paths::Paths;
use anyhow::{bail, Context, Result};
use clap::Subcommand;

/// Changes the board called `on`, or else the open one.
fn change<R>(
    home: &Path,
    on: Option<&str>,
    change: impl FnOnce(&mut Board) -> Result<R>,
) -> Result<R> {
    board::change_in(home, |board| match on {
        None => change(board),
        Some(name) => {
            let names = board.names().join(", ");
            board
                .on(name, change)
                .map_err(|why| anyhow::anyhow!("{why} There is: {names}."))?
        }
    })
    .context("cannot change the canvas")?
}

/// The most that is read: far above what a sheet may hold.
const MAX_INPUT: u64 = 4 * 1024 * 1024;

/// What a live sheet keeps fetching.
#[derive(Debug, Subcommand)]
pub enum Live {
    /// The weather, from Open-Meteo: where you are, or the place given
    Weather { place: Vec<String> },
    /// A repository's open issues on GitHub: owner/name or its address
    Issues { repository: String },
    /// This computer's log, or the end of a log file
    Log { file: Option<PathBuf> },
    /// Claude Code's sessions and Symbiont's agents, and which wait for you
    Agents,
    /// The song that plays, with the player's buttons: any player, or the one named, such as spotify
    Music { player: Option<String> },
    /// A timer to start, pause and make longer
    Timer,
    /// A repository's newest builds and release on GitHub
    Builds {
        /// owner/name
        repo: String,
    },
    /// Volume, microphone, Bluetooth and do-not-disturb
    Controls,
    /// Headlines of the sites named, such as lwn.net
    News { sites: Vec<String> },
    /// What was copied lately, and the newest downloads
    Clips,
    /// The time in these cities
    Clock { cities: Vec<String> },
    /// The Home Assistant devices you picked
    Home,
    /// What a turned-on MCP tool answers, if it only reads
    Tool {
        /// The tool's name as `alwaysbot mcp list` shows it (`mcp_...`)
        tool: String,
        /// Fixed arguments, one JSON object
        #[arg(long, default_value = "")]
        arguments: String,
        /// The sheet's title
        #[arg(long)]
        label: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum Items {
    /// List the items you kept, and the ones to start from
    List,
    /// Keep an item from a file and put it on the canvas. Nothing is read
    /// for it until you allow that there
    Add { file: PathBuf },
    /// Put a kept item, or one to start from, on the canvas
    Show { name: String },
    /// Print an item as a file to hand to somebody
    Export { name: String },
    /// Remove a kept item; sheets that show it stay
    Remove { name: String },
}

pub fn items(paths: &Paths, action: Items, on: Option<&str>) -> Result<()> {
    let home = &paths.home;
    let find = |name: &str| {
        let same = |item: &Item| item.name.eq_ignore_ascii_case(name.trim());
        let kept = item::kept(home).into_iter().find(same);
        let is_kept = kept.is_some();
        kept.or_else(|| item::ready_made().into_iter().find(same))
            .map(|item| (item, is_kept))
            .with_context(|| {
                format!("there is no item called {name}; `alwaysbot canvas items list` shows them")
            })
    };
    let show = |item: Item, kept: bool| {
        let name = item.name.clone();
        change(home, on, |board| {
            let shown = board.show_item(item, kept, now());
            shown.map_err(anyhow::Error::msg)
        })?;
        println!("{name} is on the canvas.");
        Ok(())
    };
    match action {
        Items::List => {
            for item in item::kept(home) {
                println!("{}  (from {})", item.name, item.source.who());
            }
            println!("To start from:");
            for item in item::ready_made() {
                println!("{}  (from {})", item.name, item.source.who());
            }
            Ok(())
        }
        Items::Add { file } => {
            let item = Item::read(&text_of(&read(&file)?)).map_err(anyhow::Error::msg)?;
            if item::kept(home)
                .iter()
                .any(|other| other.slug() == item.slug())
            {
                bail!(
                    "you have an item called {} already; remove it or rename one of them first",
                    item.name
                );
            }
            item::keep(home, &item, None).map_err(anyhow::Error::msg)?;
            show(item, true)
        }
        Items::Show { name } => {
            let (item, kept) = find(&name)?;
            show(item, kept)
        }
        Items::Export { name } => {
            let dirs = directories::UserDirs::new();
            let home = dirs.as_ref().map(directories::UserDirs::home_dir);
            print!("{}", find(&name)?.0.to_share(home));
            Ok(())
        }
        Items::Remove { name } => {
            if !item::remove(home, &name).context("cannot remove it")? {
                bail!("there is no kept item called {name}");
            }
            println!("Removed {name}.");
            Ok(())
        }
    }
}

/// Puts a live sheet on the canvas; the desktop app fetches it.
pub fn live(paths: &Paths, what: Live, on: Option<&str>) -> Result<()> {
    let feed = match what {
        Live::Weather { place } => Feed::Weather {
            place: place.join(" "),
        },
        Live::Issues { repository } => Feed::Issues {
            repo: feeds::repository(&repository)
                .context("a repository is written as owner/name")?,
        },
        Live::Agents => Feed::Agents,
        Live::Timer => Feed::Timer,
        Live::Builds { repo } => Feed::Builds {
            repo: feeds::repository(&repo).context("a repository is written as owner/name")?,
        },
        Live::Controls => Feed::Controls,
        Live::Clips => Feed::Clips,
        Live::Clock { cities } => Feed::Clock {
            cities: cities.iter().map(|city| panel::ask::city(city)).collect(),
        },
        Live::Home => Feed::Home,
        Live::News { sites } => Feed::News {
            sites: sites
                .iter()
                .map(|site| {
                    panel::news::site(site)
                        .with_context(|| format!("{site} is not a site; write it like lwn.net"))
                })
                .collect::<Result<_>>()?,
        },
        Live::Music { player } => Feed::Music {
            player: player.unwrap_or_default().trim().to_lowercase(),
        },
        Live::Log { file } => Feed::Log {
            path: match file {
                Some(file) => std::path::absolute(&file)?
                    .to_str()
                    .context("that name cannot be kept")?
                    .to_string(),
                None => String::new(),
            },
        },
        Live::Tool {
            tool,
            arguments,
            label,
        } => {
            let bridge = Bridge::new(&paths.home);
            match bridge.tools().iter().find(|t| t.name == tool) {
                None => bail!("`{tool}` is not turned on; `alwaysbot mcp list` shows the tools"),
                Some(t) if t.risky => bail!(
                    "`{tool}` may send, change or delete things; live sheets only use tools \
                     that read"
                ),
                Some(t) if t.needs && arguments.trim().is_empty() => {
                    bail!("`{tool}` needs arguments; give them with --arguments '{{...}}'")
                }
                Some(t) => Feed::Tool {
                    label: label
                        .unwrap_or_else(|| feeds::Offer::new(&t.name, &t.server, &t.tool).label),
                    tool,
                    arguments,
                },
            }
        }
    };
    let (id, _) = change(&paths.home, on, |board| {
        board.show_feed(&feed, now()).map_err(anyhow::Error::msg)
    })?;
    println!("{id}");
    Ok(())
}

/// What a file asks for.
#[derive(Debug)]
enum Input {
    Messages(Vec<Message>),
    /// Anything that is not JSON is Markdown for one sheet.
    Markdown(String),
}

fn read(file: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if file == Path::new("-") {
        std::io::stdin()
            .take(MAX_INPUT + 1)
            .read_to_end(&mut bytes)?;
    } else {
        std::fs::File::open(file)
            .and_then(|f| f.take(MAX_INPUT + 1).read_to_end(&mut bytes))
            .with_context(|| format!("cannot read {}", file.display()))?;
    }
    if bytes.len() as u64 > MAX_INPUT {
        bail!("that is too much for a sheet");
    }
    Ok(bytes)
}

fn input(bytes: &[u8]) -> Result<Input> {
    let text = text_of(bytes);
    if text.contains(['\0', '\u{fffd}']) {
        bail!("that is not text");
    }
    let text = text.trim();
    if text.is_empty() {
        bail!("there is nothing in it");
    }
    if !text.starts_with('{') {
        return Ok(Input::Markdown(text.to_string()));
    }
    // One message, or one on each line.
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let each = lines.len() > 1
        && lines
            .iter()
            .all(|l| l.trim().starts_with('{') && l.trim().ends_with('}'));
    if !each {
        return Ok(Input::Messages(vec![surface::decode(text.as_bytes())?]));
    }
    lines
        .iter()
        .enumerate()
        .map(|(n, line)| {
            surface::decode(line.as_bytes()).with_context(|| format!("line {}", n + 1))
        })
        .collect::<Result<_>>()
        .map(Input::Messages)
}

/// A sheet's name from its title, so that putting it again replaces it.
fn name_of(title: &str) -> String {
    let mut name = "s_".to_string();
    for c in title.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            name.push(c);
        } else if !name.ends_with('_') {
            name.push('_');
        }
    }
    // What the name cannot hold still tells it from another sheet's.
    let whole = name.len() <= 48 && !title.chars().any(|c| c.is_alphanumeric() && !c.is_ascii());
    name.truncate(48);
    let name = name.trim_end_matches('_');
    match (name, whole) {
        ("s", true) => "s_sheet_from_program".to_string(),
        (_, true) => name.to_string(),
        (_, false) => format!("{name}_{}", &short_hash(title)[..8]),
    }
}

/// Puts what `file` holds on the canvas saved in `home`. Returns the names
/// of the sheets it touched.
fn put_in(
    home: &Path,
    bytes: &[u8],
    title: Option<&str>,
    name: Option<&str>,
    on: Option<&str>,
    now: i64,
) -> Result<Vec<String>> {
    let messages = match input(bytes)? {
        Input::Messages(_) if title.is_some() || name.is_some() => {
            bail!("--title and --name are for Markdown; a message has its own")
        }
        Input::Messages(messages) => messages,
        Input::Markdown(text) => {
            let title = title.unwrap_or("Sheet");
            let id = name.map_or_else(|| name_of(title), str::to_string);
            if !surface::is_surface_id(&id) {
                bail!("a name is s_ and then lowercase letters, digits or underscores");
            }
            let now_at = chrono::Local::now();
            let sheet = if logs::is_log(&text, now_at) {
                let raw = logs::lines(&text, now_at);
                facts::sheet(&id, title, feeds::log(title, raw, now_at))
            } else {
                compose::sheet(&id, title, &text)
            };
            sheet.check()?;
            return change(home, on, |board| {
                match board.sheet(&id).map(|sheet| &sheet.origin) {
                    Some(Origin::Program) => {
                        board.fill(&id, sheet, now);
                        Ok(vec![id])
                    }
                    _ => Ok(vec![board.take(Message::Create(sheet), now)?]),
                }
            });
        }
    };
    // All or nothing: a refused message leaves the canvas as it was.
    change(home, on, |board| {
        let mut next = board.clone();
        let mut touched = Vec::new();
        for message in messages {
            let id = next.take(message, now)?;
            if !touched.contains(&id) {
                touched.push(id);
            }
        }
        *board = next;
        Ok(touched)
    })
}

pub fn put(
    home: &Path,
    file: &Path,
    title: Option<&str>,
    name: Option<&str>,
    on: Option<&str>,
) -> Result<()> {
    let bytes = read(file)?;
    let stem = file.file_stem().and_then(|stem| stem.to_str());
    let markdown = !text_of(&bytes).trim_start().starts_with('{');
    let title = title.or(stem.filter(|stem| markdown && *stem != "-"));
    for id in put_in(home, &bytes, title, name, on, now())? {
        println!("{id}");
    }
    Ok(())
}

pub fn check(file: &Path) -> Result<()> {
    let bytes = read(file)?;
    if let Ok(proposal) = look::Proposal::decode(&bytes) {
        println!("A look the canvas understands.");
        let unused = proposal.changes.unused();
        if !unused.is_empty() {
            println!("Not drawn yet: {}.", unused.join(", "));
        }
        return Ok(());
    }
    match input(&bytes)? {
        Input::Markdown(text) => {
            let sheet = compose::sheet("s_check", "Sheet", &text);
            sheet.check()?;
            let kinds: Vec<&str> = sheet.reading().iter().map(|(.., s)| s.kind()).collect();
            println!("Markdown that becomes: {}.", kinds.join(", "));
        }
        Input::Messages(messages) => println!(
            "{} the canvas understands.",
            match messages.len() {
                1 => "A message".to_string(),
                n => format!("{n} messages"),
            }
        ),
    }
    Ok(())
}

pub fn list(home: &Path) -> Result<()> {
    let mut board = board::read_in(home).context("cannot read the canvas")?;
    let names = board.names();
    if let [_] = names.as_slice() {
        list_sheets(&board, "");
        return Ok(());
    }
    let open = board.at();
    for (n, name) in names.iter().enumerate() {
        println!("{name}{}", if n == open { " (open)" } else { "" });
        let _ = board.on(name, |board| list_sheets(board, "  "));
    }
    Ok(())
}

fn list_sheets(board: &Board, before: &str) {
    if board.sheets.is_empty() {
        println!("{before}Nothing on the canvas.");
    }
    for sheet in &board.sheets {
        let from = match &sheet.origin {
            Origin::Computer { .. } => "this computer",
            Origin::Live { feed } => feed.source(),
            Origin::Item { .. } => "an item",
            Origin::Bot { .. } => "the bot",
            Origin::Program => "a program",
            Origin::You => "you",
        };
        let rolled = if sheet.rolled { ", rolled up" } else { "" };
        println!(
            "{before}{}  {} (from {from}{rolled})",
            sheet.id, sheet.title
        );
    }
}

fn now() -> i64 {
    chrono::Local::now().timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_put_again_replaces_its_sheet() {
        let home = tempfile::tempdir().unwrap();
        let put = |text: &str| {
            put_in(
                home.path(),
                text.as_bytes(),
                Some("Night Build!"),
                None,
                None,
                5,
            )
        };
        assert_eq!(put("Linux: passed").unwrap(), ["s_night_build"]);
        assert_eq!(put("- [ ] Tag it").unwrap(), ["s_night_build"]);
        let board = board::read_in(home.path()).unwrap();
        assert_eq!(board.sheets.len(), 1);
        assert_eq!(board.sheets[0].title, "Night Build!");
        assert!(board.sheets[0].markdown().contains("Tag it"));
    }

    #[test]
    fn a_log_that_is_put_there_is_read_as_one() {
        let home = tempfile::tempdir().unwrap();
        let text = "2026-12-23 08:00:00 INFO up\n2026-12-23 08:00:01 ERROR down\n\
                    2026-12-23 08:00:02 INFO up again\n";
        put_in(home.path(), text.as_bytes(), Some("app"), None, None, 1).unwrap();
        let board = board::read_in(home.path()).unwrap();
        assert!(board.sheets[0].markdown().contains("Error: down"));
    }

    #[test]
    fn a_program_cannot_change_the_users_sheets() {
        let home = tempfile::tempdir().unwrap();
        let id = board::change_in(home.path(), |board| {
            board.add("Mine", Origin::You, |_| None, 1).unwrap()
        })
        .unwrap();
        let before = board::read_in(home.path()).unwrap();
        for text in [
            "words".to_string(),
            format!(r#"{{"version":"1.0","deleteSurface":{{"surfaceId":"{id}"}}}}"#),
        ] {
            let name = (!text.starts_with('{')).then_some(id.as_str());
            assert!(put_in(home.path(), text.as_bytes(), None, name, None, 2).is_err());
        }
        assert_eq!(board::read_in(home.path()).unwrap(), before);
    }

    #[test]
    fn a_refused_line_leaves_the_canvas_as_it_was() {
        let home = tempfile::tempdir().unwrap();
        let sheet = compose::sheet("s_a", "A", "words");
        let made = serde_json::json!({"version": "1.0", "createSurface": sheet}).to_string();
        let gone = r#"{"version":"1.0","deleteSurface":{"surfaceId":"s_none"}}"#;
        let both = format!("{made}\n{gone}\n");
        assert!(put_in(home.path(), both.as_bytes(), None, None, None, 1).is_err());
        assert!(board::read_in(home.path()).unwrap().sheets.is_empty());
        assert_eq!(
            put_in(home.path(), made.as_bytes(), None, None, None, 1).unwrap(),
            ["s_a"]
        );
    }

    #[test]
    fn titles_that_differ_name_different_sheets() {
        assert_eq!(name_of("Build log"), "s_build_log");
        assert_ne!(
            name_of("\u{8cb7}\u{3044}\u{7269}"),
            name_of("\u{65c5}\u{884c}")
        );
        let long = "a very long title that goes on and on until it no longer fits ";
        assert_ne!(name_of(&format!("{long}1")), name_of(&format!("{long}2")));
        for title in [long, "\u{65c5}\u{884c}", "Caf\u{e9}", "!"] {
            assert!(surface::is_surface_id(&name_of(title)), "{title}");
        }
    }

    #[test]
    fn a_sheet_goes_on_the_board_that_is_named() {
        let home = tempfile::tempdir().unwrap();
        let put = |on| put_in(home.path(), b"- [ ] Ship", Some("Plan"), None, on, 1);
        assert!(put(Some("Work")).unwrap_err().to_string().contains("Main"));
        board::change_in(home.path(), |board| {
            board.new_board("Work").unwrap();
            board.switch("Main").unwrap();
        })
        .unwrap();
        put(Some("work")).unwrap();
        // Put again it is replaced where it is.
        put(None).unwrap();
        let board = board::read_in(home.path()).unwrap();
        assert_eq!((board.counts(), board.name()), (vec![0, 1], "Main"));
    }
}
