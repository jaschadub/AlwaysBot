//! Whether a coding-agent brain may search the web, read from the agent's
//! own settings files.
//!
//! AlwaysBot gives a coding agent no permission flags: the agent acts with
//! the permissions the user set up for it. Run without anyone to answer its
//! prompts, it refuses whatever would ask first, so a web search that is not
//! allowed in its settings never happens. This module reads those settings
//! so `alwaysbot doctor` can say which case applies. It only reads; it never
//! changes the agent's settings.

use std::path::{Path, PathBuf};

use crate::config::BrainKind;

/// What the agent's settings say about searching the web.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebAccess {
    /// Allowed, by the named file.
    Allowed { by: PathBuf, detail: String },
    /// Refused outright, by the named file.
    Denied { by: PathBuf, detail: String },
    /// Nothing allows it, so the agent would ask and, with nobody to answer,
    /// refuse.
    NotAllowed,
    /// AlwaysBot does not know how this agent's settings work.
    Unknown,
}

/// The user's home folder.
pub fn home_folder() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf())
}

/// What `kind`'s settings say about web search when it starts in `folder`.
/// `home` is the user's home folder.
pub fn web_access(kind: BrainKind, folder: &Path, home: &Path) -> WebAccess {
    match kind {
        BrainKind::ClaudeCode => claude_code(&claude_code_files(folder, home)),
        BrainKind::Codex => codex(&codex_config(home)),
        _ => WebAccess::Unknown,
    }
}

/// The settings files Claude Code reads for a session started in `folder`,
/// most important first: managed settings, the folder's local and shared
/// project settings, then the user's own.
pub fn claude_code_files(folder: &Path, home: &Path) -> Vec<PathBuf> {
    let user_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| home.join(".claude"), PathBuf::from);
    let mut files = vec![PathBuf::from("/etc/claude-code/managed-settings.json")];
    // Local settings live at the root of the git repository the folder is
    // in, shared ones in the folder itself.
    let root = git_root(folder).unwrap_or_else(|| folder.to_path_buf());
    files.push(root.join(".claude/settings.local.json"));
    files.push(folder.join(".claude/settings.json"));
    let user = user_dir.join("settings.json");
    if !files.contains(&user) {
        files.push(user);
    }
    files
}

fn git_root(folder: &Path) -> Option<PathBuf> {
    folder
        .ancestors()
        .find(|dir| dir.join(".git").exists())
        .map(Path::to_path_buf)
}

/// Reads Claude Code's rules for its `WebSearch` tool from `files`, most
/// important first. A deny rule anywhere wins; otherwise the first allow
/// rule or a mode that skips the question counts.
pub fn claude_code(files: &[PathBuf]) -> WebAccess {
    let mut allowed = None;
    for file in files {
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        let Ok(settings) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        let permissions = &settings["permissions"];
        let names = |list: &str| -> bool {
            permissions[list].as_array().is_some_and(|rules| {
                rules
                    .iter()
                    .filter_map(|rule| rule.as_str())
                    .any(|rule| rule == "WebSearch" || rule.starts_with("WebSearch("))
            })
        };
        if names("deny") {
            return WebAccess::Denied {
                by: file.clone(),
                detail: "a deny rule names WebSearch".to_string(),
            };
        }
        if allowed.is_some() {
            continue;
        }
        if names("allow") {
            allowed = Some((file.clone(), "an allow rule names WebSearch".to_string()));
        } else if permissions["defaultMode"].as_str() == Some("bypassPermissions") {
            allowed = Some((
                file.clone(),
                "its default mode skips every permission question".to_string(),
            ));
        }
    }
    match allowed {
        Some((by, detail)) => WebAccess::Allowed { by, detail },
        None => WebAccess::NotAllowed,
    }
}

/// Codex's configuration file.
pub fn codex_config(home: &Path) -> PathBuf {
    std::env::var_os("CODEX_HOME")
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| home.join(".codex"), PathBuf::from)
        .join("config.toml")
}

/// Reads Codex's `web_search` setting. Codex searches a cached index by
/// default, so only `disabled` turns search off.
pub fn codex(file: &Path) -> WebAccess {
    let setting = std::fs::read_to_string(file)
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .and_then(|table| {
            table
                .get("web_search")
                .and_then(|value| value.as_str().map(str::to_string))
        });
    match setting.as_deref() {
        Some("disabled") => WebAccess::Denied {
            by: file.to_path_buf(),
            detail: "web_search = \"disabled\"".to_string(),
        },
        Some(mode) => WebAccess::Allowed {
            by: file.to_path_buf(),
            detail: format!("web_search = \"{mode}\""),
        },
        None => WebAccess::Allowed {
            by: file.to_path_buf(),
            detail: "Codex's default, cached search".to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn claude_code_needs_an_allow_rule() {
        let dir = tempfile::tempdir().unwrap();
        let none = write(
            dir.path(),
            "a.json",
            r#"{"permissions":{"allow":["Read"]}}"#,
        );
        assert_eq!(
            claude_code(std::slice::from_ref(&none)),
            WebAccess::NotAllowed
        );
        assert_eq!(
            claude_code(&[dir.path().join("missing.json")]),
            WebAccess::NotAllowed
        );

        let allow = write(
            dir.path(),
            "b.json",
            r#"{"permissions":{"allow":["WebSearch"]}}"#,
        );
        assert!(matches!(
            claude_code(&[none.clone(), allow.clone()]),
            WebAccess::Allowed { by, .. } if by == allow
        ));

        let bypass = write(
            dir.path(),
            "c.json",
            r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#,
        );
        assert!(matches!(claude_code(&[bypass]), WebAccess::Allowed { .. }));

        let deny = write(
            dir.path(),
            "d.json",
            r#"{"permissions":{"deny":["WebSearch"]}}"#,
        );
        assert!(matches!(
            claude_code(&[allow, deny.clone()]),
            WebAccess::Denied { by, .. } if by == deny
        ));
    }

    #[test]
    fn local_settings_come_from_the_repository_root() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        let sub = repo.join("sub");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(&sub).unwrap();
        let files = claude_code_files(&sub, dir.path());
        assert!(files.contains(&repo.join(".claude/settings.local.json")));
        assert!(files.contains(&sub.join(".claude/settings.json")));
    }

    #[test]
    fn codex_searches_unless_disabled() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            codex(&dir.path().join("none.toml")),
            WebAccess::Allowed { .. }
        ));
        let live = write(dir.path(), "live.toml", "web_search = \"live\"\n");
        assert!(
            matches!(codex(&live), WebAccess::Allowed { detail, .. } if detail.contains("live"))
        );
        let off = write(dir.path(), "off.toml", "web_search = \"disabled\"\n");
        assert!(matches!(codex(&off), WebAccess::Denied { .. }));
    }

    #[test]
    fn other_agents_are_not_guessed() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            web_access(BrainKind::Cursor, dir.path(), dir.path()),
            WebAccess::Unknown
        );
    }
}
