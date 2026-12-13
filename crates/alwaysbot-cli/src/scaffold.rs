//! Creates and adjusts the Symbiont project the bot runs in.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

const AGENT: &str = include_str!("../../../symbiont/agents/alwaysbot.symbi");
pub const TOOLS: [(&str, &str); 5] = [
    (
        "list_files.clad.toml",
        include_str!("../../../symbiont/tools/list_files.clad.toml"),
    ),
    (
        "read_file.clad.toml",
        include_str!("../../../symbiont/tools/read_file.clad.toml"),
    ),
    (
        "grep_files.clad.toml",
        include_str!("../../../symbiont/tools/grep_files.clad.toml"),
    ),
    (
        "find_place.clad.toml",
        include_str!("../../../symbiont/tools/find_place.clad.toml"),
    ),
    (
        "weather.clad.toml",
        include_str!("../../../symbiont/tools/weather.clad.toml"),
    ),
];

pub use alwaysbot_core::permissions::Preset;
use alwaysbot_core::permissions::{self, POLICY_FILE};
use alwaysbot_core::symbiont_setup;

/// Runs `symbi init` for a minimal Landlock project in `dir`. Symbiont writes
/// its own configuration, default policy and master key. Landlock is a Linux
/// kernel feature, so on other systems it stops before `symbi` runs.
pub fn run_symbi_init(dir: &Path) -> Result<()> {
    if !symbiont_setup::supported() {
        bail!(
            "{}, so it is not set up here. {}",
            symbiont_setup::UNAVAILABLE,
            symbiont_setup::INSTEAD
        );
    }
    alwaysbot_core::private::create_folder(dir)
        .with_context(|| format!("could not create {}", dir.display()))?;
    let status = Command::new("symbi")
        .args(["init", "--profile", "minimal", "--sandbox", "landlock"])
        .args(["--schemapin", "tofu", "--no-interact", "--dir"])
        .arg(dir)
        .status();
    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => bail!("`symbi init` exited with {status}"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // Only removed while still empty.
            let _ = fs::remove_dir(dir);
            bail!(
                "`symbi` is not installed. First {}, then run this command again.",
                symbiont_setup::INSTALL
            )
        }
        Err(e) => Err(e).context("could not start `symbi`"),
    }
}

/// Writes the bot's agent, tools and policy preset into a Symbiont project.
/// Existing agent and tool files are kept, so user edits survive. Returns the
/// files that were written.
pub fn write_bot_files(dir: &Path, preset: Preset) -> Result<Vec<PathBuf>> {
    let mut written = Vec::new();
    let mut write_new = |relative: PathBuf, content: &str| -> Result<()> {
        let path = dir.join(&relative);
        if path.exists() {
            return Ok(());
        }
        write_file(&path, content)?;
        written.push(relative);
        Ok(())
    };

    write_new(Path::new("agents").join("alwaysbot.symbi"), AGENT)?;
    for (name, content) in TOOLS {
        write_new(Path::new("tools").join(name), content)?;
    }
    if !dir.join(POLICY_FILE).exists() {
        set_preset(dir, preset)?;
        written.push(PathBuf::from(POLICY_FILE));
    } else if let Some(current) = current_preset(dir) {
        // New tools get the approval flag the preset in use asks for.
        set_preset(dir, current)?;
    }
    Ok(written)
}

/// Writes a preset's policy and sets every tool's approval flag to match.
/// Returns the tools whose flag changed.
pub fn set_preset(dir: &Path, preset: Preset) -> Result<Vec<String>> {
    Ok(permissions::apply(dir, preset)?)
}

/// Which preset the policy file currently holds, if it is an unmodified one.
pub fn current_preset(dir: &Path) -> Option<Preset> {
    permissions::current(dir)
}

fn write_file(path: &Path, content: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("could not create {}", parent.display()))?;
    }
    fs::write(path, content).with_context(|| format!("could not write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_agent_tools_and_policy_once() {
        let dir = tempfile::tempdir().unwrap();
        let written = write_bot_files(dir.path(), Preset::Open).unwrap();
        assert_eq!(written.len(), 7);
        assert!(dir.path().join("agents/alwaysbot.symbi").exists());
        assert!(dir.path().join("tools/read_file.clad.toml").exists());
        assert_eq!(current_preset(dir.path()), Some(Preset::Open));

        // A second run keeps edits and writes nothing.
        fs::write(dir.path().join("agents/alwaysbot.symbi"), "edited").unwrap();
        let written = write_bot_files(dir.path(), Preset::Locked).unwrap();
        assert!(written.is_empty());
        let agent = fs::read_to_string(dir.path().join("agents/alwaysbot.symbi")).unwrap();
        assert_eq!(agent, "edited");
        assert_eq!(current_preset(dir.path()), Some(Preset::Open));
    }

    #[test]
    fn switches_presets_and_detects_custom_policies() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(current_preset(dir.path()), None);
        set_preset(dir.path(), Preset::Locked).unwrap();
        assert_eq!(current_preset(dir.path()), Some(Preset::Locked));
        fs::write(
            dir.path().join(POLICY_FILE),
            "permit(principal, action == Action::\"tool_call::weather\", resource);",
        )
        .unwrap();
        assert_eq!(current_preset(dir.path()), None);
    }

    #[test]
    fn ask_first_marks_every_installed_tool() {
        let dir = tempfile::tempdir().unwrap();
        write_bot_files(dir.path(), Preset::Ask).unwrap();
        for (name, _) in TOOLS {
            let text = fs::read_to_string(dir.path().join("tools").join(name)).unwrap();
            assert!(text.contains("human_approval = true"), "{name}");
        }
        set_preset(dir.path(), Preset::Open).unwrap();
        for (name, original) in TOOLS {
            let text = fs::read_to_string(dir.path().join("tools").join(name)).unwrap();
            assert_eq!(text, original, "{name}");
        }
    }
}
