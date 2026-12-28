//! Finds a skill and makes AlwaysBot's own copy of it. A skill comes from a
//! folder, a repository on GitHub, or a coding agent on this computer that
//! already has it, also as one of Claude Code's plugins.

use std::path::{Path, PathBuf};
use std::process::Command;

use alwaysbot_core::private;
use alwaysbot_core::skills::{self, Front, SKILL_FILE};
use anyhow::{bail, Context, Result};
use serde_json::Value;

/// Most files and bytes in a skill.
const MAX_FILES: usize = 500;
const MAX_BYTES: u64 = 20 * 1024 * 1024;
/// Folders of a collection that hold skills, each in its own folder.
const SHELVES: [&str; 3] = ["skills", ".agents/skills", ".claude/skills"];
/// Never part of the copy.
const LEFT_OUT: [&str; 3] = [".git", "__pycache__", "node_modules"];

/// A skill that was found, ready to be copied.
pub struct Found {
    pub front: Front,
    pub folder: PathBuf,
    /// What finds it again for an update: a folder, a repository's address
    /// or the skill's name.
    pub source: String,
    /// Holds a repository's copy until this is dropped.
    _copy: Option<Temporary>,
}

struct Temporary(PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn read_front(folder: &Path) -> Result<Front> {
    let path = folder.join(SKILL_FILE);
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("could not read {}", path.display()))?;
    skills::front(&text).map_err(anyhow::Error::msg)
}

/// The folders of the skills in `folder`: itself, or those on its shelves.
fn skills_in(folder: &Path) -> Vec<PathBuf> {
    if folder.join(SKILL_FILE).is_file() {
        return vec![folder.to_path_buf()];
    }
    SHELVES
        .iter()
        .flat_map(|shelf| on_shelf(&folder.join(shelf)))
        .collect()
}

fn on_shelf(shelf: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(shelf)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join(SKILL_FILE).is_file())
        .collect();
    found.sort();
    found
}

/// The skills coding agents on this computer have, with who has each.
pub fn on_this_computer(home: &Path, claude: &Path) -> Vec<(PathBuf, &'static str)> {
    let mut found = Vec::new();
    for (shelf, whose) in [
        (home.join(".agents/skills"), "shared by coding agents"),
        (claude.join("skills"), "Claude Code"),
        (home.join(".codex/skills"), "Codex"),
    ] {
        found.extend(on_shelf(&shelf).into_iter().map(|path| (path, whose)));
    }
    let plugins = std::fs::read_to_string(claude.join("plugins/installed_plugins.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or_default();
    let installed = plugins["plugins"].as_object().into_iter().flatten();
    for install in installed.flat_map(|(_, all)| all.as_array().into_iter().flatten()) {
        if let Some(path) = install["installPath"].as_str() {
            found.extend(
                skills_in(Path::new(path))
                    .into_iter()
                    .map(|path| (path, "a Claude Code plugin")),
            );
        }
    }
    found
}

/// Claude Code's own folder.
pub fn claude_folder(home: &Path) -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|folder| !folder.is_empty())
        .map_or_else(|| home.join(".claude"), PathBuf::from)
}

/// The address of the GitHub repository `given` names, if it names one.
fn repository(given: &str) -> Option<String> {
    let path = given
        .strip_prefix("https://github.com/")
        .unwrap_or(given)
        .trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, name) = path.split_once('/')?;
    let good = |part: &str| {
        !part.is_empty()
            && !part.starts_with(['-', '.'])
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    (good(owner) && good(name)).then(|| format!("https://github.com/{owner}/{name}"))
}

/// Fetches a repository's newest state, running nothing of it.
fn fetch(address: &str) -> Result<Temporary> {
    let name = format!("alwaysbot-skill-{}", uuid::Uuid::new_v4().simple());
    let copy = Temporary(std::env::temp_dir().join(name));
    private::create_folder(&copy.0)?;
    let done = Command::new("git")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.symlinks=false",
        ])
        .args(["clone", "--quiet", "--depth", "1", "--template=", "--"])
        .arg(address)
        .arg(&copy.0)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .status()
        .context("could not start git; install it, or give a folder instead")?;
    if !done.success() {
        bail!("could not fetch {address}; check the address and the connection");
    }
    Ok(copy)
}

/// Finds the skill `given` names: a folder, a repository or a skill some
/// coding agent here has. `which` picks one of several.
pub fn find(given: &str, which: Option<&str>, home: &Path, claude: &Path) -> Result<Found> {
    let given = given.trim();
    let as_path = match given.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(given),
    };
    let is_name = skills::is_name(given);
    let (folders, source, copy) = if !is_name && as_path.is_dir() {
        let folder = as_path.canonicalize()?;
        let source = folder.display().to_string();
        (skills_in(&folder), source, None)
    } else if let Some(address) = repository(given) {
        let copy = fetch(&address)?;
        (skills_in(&copy.0), address, Some(copy))
    } else if is_name {
        let folders = on_this_computer(home, claude)
            .into_iter()
            .map(|(path, _)| path)
            .filter(|path| read_front(path).is_ok_and(|front| front.name == given))
            // The same skill may be there more than once; the first wins.
            .take(1)
            .collect::<Vec<_>>();
        if folders.is_empty() {
            bail!(
                "no coding agent on this computer has a skill called {given}; give its folder \
                 (./{given}) or its repository (owner/name)"
            );
        }
        (folders, given.to_string(), None)
    } else {
        bail!("{given} is neither a folder nor a repository on GitHub (owner/name)");
    };
    if folders.is_empty() {
        bail!("there is no {SKILL_FILE} in {given}, so it holds no skill");
    }
    let mut good = Vec::new();
    let mut bad = Vec::new();
    for folder in folders {
        match read_front(&folder) {
            Ok(front) => good.push((front, folder)),
            Err(why) => bad.push(why),
        }
    }
    if let Some(which) = which {
        good.retain(|(front, _)| front.name == which);
    }
    if good.len() > 1 {
        let names: Vec<&str> = good.iter().map(|(front, _)| front.name.as_str()).collect();
        bail!(
            "{given} has several skills; add --skill with one of: {}",
            names.join(", ")
        );
    }
    match (good.pop(), which, bad.pop()) {
        (Some((front, folder)), ..) => Ok(Found {
            front,
            folder,
            source,
            _copy: copy,
        }),
        (None, Some(which), _) => bail!("{given} has no skill called {which}"),
        (None, None, Some(why)) => Err(why),
        (None, None, None) => bail!("{given} holds no skill"),
    }
}

/// The files of a skill, by their paths in its folder. Links are left out,
/// so nothing from outside it comes along.
pub fn files(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut bytes = 0;
    let mut open = vec![PathBuf::new()];
    while let Some(inside) = open.pop() {
        for entry in std::fs::read_dir(folder.join(&inside))? {
            let entry = entry?;
            let name = entry.file_name();
            if LEFT_OUT.iter().any(|out| name == *out) {
                continue;
            }
            let path = inside.join(&name);
            let kind = entry.file_type()?;
            if kind.is_dir() {
                open.push(path);
            } else if kind.is_file() {
                bytes += entry.metadata()?.len();
                found.push(path);
            }
            if found.len() + open.len() > MAX_FILES || bytes > MAX_BYTES {
                bail!(
                    "the skill is bigger than {MAX_FILES} files or {} MB; is that the right \
                     folder?",
                    MAX_BYTES / 1024 / 1024
                );
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Replaces `to` with a copy of the skill in `from`.
pub fn copy(from: &Path, to: &Path) -> Result<()> {
    let new = to.with_extension("new");
    let old = to.with_extension("old");
    for folder in [&new, &old] {
        if folder.exists() {
            std::fs::remove_dir_all(folder)?;
        }
    }
    private::create_folder(&new)?;
    for path in files(from)? {
        let target = new.join(&path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(from.join(&path), &target)
            .with_context(|| format!("could not copy {}", path.display()))?;
    }
    if to.exists() {
        std::fs::rename(to, &old)?;
    }
    std::fs::rename(&new, to)?;
    if old.exists() {
        std::fs::remove_dir_all(&old)?;
    }
    Ok(())
}

/// What an update changes: the files that are new, different or gone.
pub fn changes(old: &Path, new: &Path) -> Result<Vec<String>> {
    let (before, after) = (files(old)?, files(new)?);
    let mut lines = Vec::new();
    for path in &after {
        let what = if !before.contains(path) {
            "new"
        } else if std::fs::read(old.join(path))? != std::fs::read(new.join(path))? {
            "changed"
        } else {
            continue;
        };
        lines.push(format!("{what}: {}", path.display()));
    }
    lines.extend(
        before
            .iter()
            .filter(|path| !after.contains(path))
            .map(|path| format!("gone: {}", path.display())),
    );
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(folder: &Path, name: &str) {
        std::fs::create_dir_all(folder.join("scripts")).unwrap();
        std::fs::write(
            folder.join(SKILL_FILE),
            format!("---\nname: {name}\ndescription: Does {name}\n---\nHello\n"),
        )
        .unwrap();
        std::fs::write(folder.join("scripts/a.py"), "print(1)\n").unwrap();
    }

    #[test]
    fn repositories_are_told_from_other_text() {
        let good = Some("https://github.com/a/b.c".to_string());
        assert_eq!(repository("a/b.c"), good);
        assert_eq!(repository("https://github.com/a/b.c.git"), good);
        for bad in [
            "a",
            "a/b/c",
            "https://evil.example/a/b",
            "-u/b",
            "../b",
            "a/ b",
        ] {
            assert_eq!(repository(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_skill_is_found_in_folders_and_agents() {
        let dir = tempfile::tempdir().unwrap();
        let (home, claude) = (dir.path(), dir.path().join(".claude"));
        skill(&home.join("one"), "one");
        skill(&home.join("many/skills/two"), "two");
        skill(&home.join("many/skills/three"), "three");
        skill(&home.join("cache/records/1.0/skills/records"), "records");
        std::fs::create_dir_all(claude.join("plugins")).unwrap();
        let installed = serde_json::json!({"version": 2, "plugins": {"records@shop": [
            {"scope": "project", "installPath": home.join("cache/records/1.0")}
        ]}});
        std::fs::write(
            claude.join("plugins/installed_plugins.json"),
            installed.to_string(),
        )
        .unwrap();

        let find = |given: &str, which| find(given, which, home, &claude);
        assert_eq!(find("~/one", None).unwrap().front.name, "one");
        let several = find("~/many", None).err().unwrap().to_string();
        assert!(several.contains("--skill"), "{several}");
        assert_eq!(find("~/many", Some("two")).unwrap().front.name, "two");
        assert!(find("~/many", Some("four")).is_err());
        let plugin = find("records", None).unwrap();
        assert!(plugin.folder.ends_with("1.0/skills/records"));
        assert_eq!(plugin.source, "records");
        assert!(find("nothing", None).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_leaves_links_out_and_shows_what_changed() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("from"), dir.path().join("to"));
        skill(&from, "one");
        std::fs::create_dir(from.join(".git")).unwrap();
        std::fs::write(from.join(".git/config"), "x").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", from.join("link")).unwrap();
        copy(&from, &to).unwrap();
        assert_eq!(files(&to).unwrap().len(), 2);
        assert!(!to.join("link").exists());
        assert!(changes(&to, &from).unwrap().is_empty());
        std::fs::write(from.join("scripts/a.py"), "print(2)\n").unwrap();
        std::fs::write(from.join("scripts/b.py"), "").unwrap();
        assert_eq!(
            changes(&to, &from).unwrap(),
            ["changed: scripts/a.py", "new: scripts/b.py"]
        );
        copy(&from, &to).unwrap();
        assert!(to.join("scripts/b.py").exists());
    }
}
