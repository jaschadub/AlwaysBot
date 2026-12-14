//! The one Claude Code conversation AlwaysBot keeps when
//! `[brain.claude_code] keep_session` is on.
//!
//! Only the conversation's id and the folder it belongs to are kept here,
//! in `claude-code-session.json` in AlwaysBot's folder. The conversation
//! itself is Claude Code's own, saved where Claude Code saves every
//! session, so `claude --resume` in that folder lists it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::paths::Paths;

const FILE: &str = "claude-code-session.json";

/// A kept conversation: Claude Code's session id and the folder it runs in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptSession {
    pub id: String,
    pub folder: PathBuf,
}

pub fn file(paths: &Paths) -> PathBuf {
    paths.home.join(FILE)
}

/// The conversation kept for `folder`, if there is one. A conversation
/// kept for another folder does not count: Claude Code finds a session
/// only in the folder it was started in.
pub fn load(paths: &Paths, folder: &Path) -> Option<KeptSession> {
    let text = std::fs::read_to_string(file(paths)).ok()?;
    let kept: KeptSession = serde_json::from_str(&text).ok()?;
    (kept.folder == folder && !kept.id.trim().is_empty()).then_some(kept)
}

pub fn save(paths: &Paths, kept: &KeptSession) -> std::io::Result<()> {
    std::fs::create_dir_all(&paths.home)?;
    let text = serde_json::to_string_pretty(kept).map_err(std::io::Error::other)?;
    std::fs::write(file(paths), text + "\n")
}

/// Lets go of the kept conversation, so the next message starts a new one
/// (after `/clear`, or when Claude Code no longer has it). The old one
/// stays in Claude Code's own list.
pub fn drop(paths: &Paths) {
    let _ = std::fs::remove_file(file(paths));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_kept_for_its_own_folder() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        let here = dir.path().join("claude-code");
        assert_eq!(load(&paths, &here), None);

        let kept = KeptSession {
            id: "11111111-2222-3333-4444-555555555555".to_string(),
            folder: here.clone(),
        };
        save(&paths, &kept).unwrap();
        assert_eq!(load(&paths, &here), Some(kept));
        assert_eq!(load(&paths, &dir.path().join("elsewhere")), None);

        drop(&paths);
        assert_eq!(load(&paths, &here), None);
        drop(&paths);
    }
}
