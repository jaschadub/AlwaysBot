//! Commands of skills that wait for the user's yes, for a coding agent as
//! the brain: `alwaysbot skills serve`, which the agent starts, puts a
//! command here and waits; the front end that runs the reply finds it, asks
//! the user as it does for Symbiont's tools, and leaves the answer.
//!
//! Each one is a file in `skills/.asks` that only the user can open. The
//! waiting side touches its file all along, so one whose agent is gone is
//! never asked about.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::json;

use crate::approval::Held;
use crate::private;

/// How often the waiting side touches its file.
pub const BEAT: Duration = Duration::from_millis(500);
/// A file not touched for this long belongs to nobody.
const STALE: Duration = Duration::from_secs(5);

fn folder(home: &Path) -> PathBuf {
    super::folder(home).join(".asks")
}

/// Shows that a front end is there to ask the user; it does so every time
/// it looks for calls.
pub fn attend(home: &Path) {
    if super::folder(home).is_dir() {
        let _ = private::create_folder(&folder(home));
        let _ = private::write(&folder(home).join(".attended"), "");
    }
}

/// Whether a front end looked for calls just now.
pub fn attended(home: &Path) -> bool {
    std::fs::metadata(folder(home).join(".attended"))
        .and_then(|about| about.modified())
        .is_ok_and(|at| at.elapsed().map_or(true, |age| age < STALE))
}

fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric())
}

fn files(home: &Path, id: &str) -> (PathBuf, PathBuf) {
    let folder = folder(home);
    (
        folder.join(format!("{id}.json")),
        folder.join(format!("{id}.answer")),
    )
}

/// A command that waits. Dropping it takes the question back.
#[derive(Debug)]
pub struct Waiting {
    home: PathBuf,
    id: String,
    text: String,
}

/// Puts a call in line.
pub fn put(
    home: &Path,
    id: &str,
    tool: &str,
    skill: &str,
    command: &str,
) -> std::io::Result<Waiting> {
    if !is_id(id) {
        return Err(std::io::Error::other("not an id"));
    }
    private::create_folder(&super::folder(home))?;
    private::create_folder(&folder(home))?;
    let waiting = Waiting {
        home: home.to_path_buf(),
        id: id.to_string(),
        text: json!({"tool": tool, "skill": skill, "command": command}).to_string(),
    };
    waiting.touch()?;
    Ok(waiting)
}

impl Waiting {
    /// Shows that the call still waits; do so every [`BEAT`].
    pub fn touch(&self) -> std::io::Result<()> {
        private::write(&files(&self.home, &self.id).0, &self.text)
    }

    /// The answer, once there is one: yes, or why not.
    pub fn answer(&self) -> Option<Result<(), String>> {
        let text = std::fs::read_to_string(files(&self.home, &self.id).1).ok()?;
        Some(match text.strip_prefix("no ") {
            None if text == "yes" => Ok(()),
            None => Err("the user did not say yes".to_string()),
            Some(why) => Err(why.to_string()),
        })
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let (call, answer) = files(&self.home, &self.id);
        let _ = std::fs::remove_file(call);
        let _ = std::fs::remove_file(answer);
    }
}

/// The calls that wait now.
pub fn held(home: &Path) -> Vec<Held> {
    let now = SystemTime::now();
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder(home))
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = entry.path();
        let Some(id) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".json"))
            .filter(|id| is_id(id))
        else {
            continue;
        };
        let (_, answer) = files(home, id);
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|at| now.duration_since(at).ok())
            .is_some_and(|age| age > STALE);
        if old {
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::remove_file(answer);
            continue;
        }
        let call = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
        let Some(call) = call.filter(|_| !answer.exists()) else {
            continue;
        };
        let text = |key: &str| call[key].as_str().unwrap_or_default().to_string();
        found.push(Held {
            id: id.to_string(),
            tool: text("tool"),
            arguments: ["skill", "command"]
                .map(|key| (key.to_string(), text(key)))
                .to_vec(),
            after_private: false,
        });
    }
    found
}

/// Leaves the user's answer for the call `id`; a no carries why. Returns
/// whether the call still waited.
pub fn settle(home: &Path, id: &str, answer: Result<(), &str>) -> std::io::Result<bool> {
    if !is_id(id) {
        return Ok(false);
    }
    let (call, file) = files(home, id);
    if !call.exists() {
        return Ok(false);
    }
    let text = match answer {
        Ok(()) => "yes".to_string(),
        Err(why) => format!("no {why}"),
    };
    private::write(&file, text)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_waits_until_it_is_answered() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        assert!(held(home).is_empty());
        let waiting = put(home, "a1", "skill_run", "records", "add 5 --yes").unwrap();
        let found = held(home);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].tool, "skill_run");
        assert!(found[0]
            .arguments
            .contains(&("command".into(), "add 5 --yes".into())));
        assert_eq!(waiting.answer(), None);
        assert!(settle(home, "a1", Ok(())).unwrap());
        assert_eq!(waiting.answer(), Some(Ok(())));
        assert!(held(home).is_empty(), "answered calls are not asked again");
        drop(waiting);
        assert!(!settle(home, "a1", Ok(())).unwrap(), "it is gone");

        let waiting = put(home, "a2", "skill_run", "records", "x").unwrap();
        settle(home, "a2", Err("the user said no")).unwrap();
        assert_eq!(waiting.answer(), Some(Err("the user said no".into())));
        assert!(put(home, "../x", "t", "s", "c").is_err());
        assert!(!settle(home, "../x", Ok(())).unwrap());
    }

    #[test]
    fn a_front_end_shows_that_it_can_ask() {
        let dir = tempfile::tempdir().unwrap();
        attend(dir.path());
        assert!(!attended(dir.path()), "nothing is made without skills");
        std::fs::create_dir(super::super::folder(dir.path())).unwrap();
        attend(dir.path());
        assert!(attended(dir.path()));
    }

    #[test]
    fn a_call_nobody_waits_for_is_not_asked_about() {
        let dir = tempfile::tempdir().unwrap();
        let waiting = put(dir.path(), "a1", "skill_run", "records", "x").unwrap();
        let (call, _) = files(dir.path(), "a1");
        let old = SystemTime::now() - Duration::from_secs(60);
        // Windows changes a file's time only through one opened to write.
        std::fs::File::options()
            .write(true)
            .open(&call)
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert!(held(dir.path()).is_empty());
        assert!(!call.exists());
        drop(waiting);
    }
}
