//! `alwaysbot canvas`: sheets from scripts and other programs. They go in
//! the canvas's file, which the desktop app watches, so it works whether
//! or not the app is running. A program can only change sheets that
//! programs put there.

use std::io::Read;
use std::path::Path;

use alwaysbot_core::canvas::board::{self, Origin};
use alwaysbot_core::canvas::surface::{self, Message};
use alwaysbot_core::canvas::{compose, look};
use anyhow::{bail, Context, Result};

/// The most that is read: far above what a sheet may hold.
const MAX_INPUT: u64 = 4 * 1024 * 1024;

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
    let text = std::str::from_utf8(bytes)
        .context("that is not text")?
        .trim();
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
    name.truncate(48);
    let name = name.trim_end_matches('_');
    if name == "s" {
        "s_sheet_from_program".to_string()
    } else {
        name.to_string()
    }
}

/// Puts what `file` holds on the canvas saved in `home`. Returns the names
/// of the sheets it touched.
fn put_in(
    home: &Path,
    bytes: &[u8],
    title: Option<&str>,
    name: Option<&str>,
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
            let sheet = compose::sheet(&id, title, &text);
            sheet.check()?;
            return board::change_in(home, |board| {
                match board.sheet(&id).map(|sheet| &sheet.origin) {
                    Some(Origin::Program) => {
                        board.fill(&id, sheet, now);
                        Ok(vec![id])
                    }
                    _ => Ok(vec![board.take(Message::Create(sheet), now)?]),
                }
            })?;
        }
    };
    // All or nothing: a refused message leaves the canvas as it was.
    board::change_in(home, |board| {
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
    })?
}

pub fn put(home: &Path, file: &Path, title: Option<&str>, name: Option<&str>) -> Result<()> {
    let bytes = read(file)?;
    let stem = file.file_stem().and_then(|stem| stem.to_str());
    let markdown = !bytes.trim_ascii_start().starts_with(b"{");
    let title = title.or(stem.filter(|stem| markdown && *stem != "-"));
    for id in put_in(home, &bytes, title, name, now())? {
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
    let board = board::read_in(home).context("cannot read the canvas")?;
    if board.sheets.is_empty() {
        println!("Nothing on the canvas.");
    }
    for sheet in &board.sheets {
        let from = match &sheet.origin {
            Origin::Computer { .. } => "this computer",
            Origin::Bot { .. } => "the bot",
            Origin::Program => "a program",
            Origin::You => "you",
        };
        let rolled = if sheet.rolled { ", rolled up" } else { "" };
        println!("{}  {} (from {from}{rolled})", sheet.id, sheet.title);
    }
    Ok(())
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
        let put = |text: &str| put_in(home.path(), text.as_bytes(), Some("Night Build!"), None, 5);
        assert_eq!(put("Linux: passed").unwrap(), ["s_night_build"]);
        assert_eq!(put("- [ ] Tag it").unwrap(), ["s_night_build"]);
        let board = board::read_in(home.path()).unwrap();
        assert_eq!(board.sheets.len(), 1);
        assert_eq!(board.sheets[0].title, "Night Build!");
        assert!(board.sheets[0].markdown().contains("Tag it"));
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
            assert!(put_in(home.path(), text.as_bytes(), None, name, 2).is_err());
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
        assert!(put_in(home.path(), both.as_bytes(), None, None, 1).is_err());
        assert!(board::read_in(home.path()).unwrap().sheets.is_empty());
        assert_eq!(
            put_in(home.path(), made.as_bytes(), None, None, 1).unwrap(),
            ["s_a"]
        );
    }
}
