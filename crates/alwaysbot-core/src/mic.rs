//! The mute switch: whether the user turned the microphone off. Kept on
//! disk, like do-not-disturb, so a restart does not open the microphone the
//! user closed.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicSwitch {
    /// The user muted the microphone (and the bot's voice).
    pub muted: bool,
}

impl MicSwitch {
    /// Loads the switch. A missing file means "not muted"; an unreadable
    /// one means muted, because opening a microphone the user may have
    /// closed is the worse mistake.
    pub fn load(path: &Path) -> Self {
        match fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or(Self { muted: true }),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        fs::write(path, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mute_survives_a_restart_and_a_broken_file_stays_muted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mic.json");
        assert!(!MicSwitch::load(&path).muted);
        MicSwitch { muted: true }.save(&path).unwrap();
        assert!(MicSwitch::load(&path).muted);
        MicSwitch { muted: false }.save(&path).unwrap();
        assert!(!MicSwitch::load(&path).muted);
        fs::write(&path, "not json").unwrap();
        assert!(MicSwitch::load(&path).muted);
    }
}
