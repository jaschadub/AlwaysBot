//! Which screen the pet lives on, and whether it keeps to one workspace:
//! `[pet]` in the configuration. Following monitors and workspaces needs
//! the desktop to say where they are (Hyprland); elsewhere the pet stays
//! where the desktop put it.

use serde::{Deserialize, Serialize};

/// `[pet]` in the configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PetConfig {
    /// `follow` (the monitor you work on), `primary`, or a monitor's name
    /// such as `DP-1` (`hyprctl monitors` lists them).
    pub monitor: String,
    /// `follow`: the pet shows on whichever workspace you switch to.
    /// `stay`: it lives on the workspace it started on and hides while
    /// another one is shown.
    pub workspace: WorkspaceChoice,
}

impl Default for PetConfig {
    fn default() -> Self {
        Self {
            monitor: FOLLOW.to_string(),
            workspace: WorkspaceChoice::Follow,
        }
    }
}

pub const FOLLOW: &str = "follow";
pub const PRIMARY: &str = "primary";

/// Which monitor the pet wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MonitorChoice {
    /// The monitor with the focused window, where the pointer is.
    Follow,
    /// The desktop's first monitor.
    Primary,
    /// The monitor with this name.
    Named(String),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WorkspaceChoice {
    #[default]
    Follow,
    Stay,
}

impl WorkspaceChoice {
    pub fn as_str(self) -> &'static str {
        match self {
            WorkspaceChoice::Follow => "follow",
            WorkspaceChoice::Stay => "stay",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "follow" => Some(WorkspaceChoice::Follow),
            "stay" => Some(WorkspaceChoice::Stay),
            _ => None,
        }
    }
}

impl PetConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn monitor_choice(&self) -> MonitorChoice {
        match self.monitor.trim() {
            "" | FOLLOW => MonitorChoice::Follow,
            PRIMARY => MonitorChoice::Primary,
            name => MonitorChoice::Named(name.to_string()),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let monitor = self.monitor.trim();
        if monitor.chars().count() > 64 || monitor.chars().any(char::is_control) {
            return Err(
                "pet.monitor must be follow, primary or a monitor's name such as DP-1".to_string(),
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_monitor_setting_reads_as_a_choice() {
        let mut pet = PetConfig::default();
        assert_eq!(pet.monitor_choice(), MonitorChoice::Follow);
        pet.monitor = "primary".to_string();
        assert_eq!(pet.monitor_choice(), MonitorChoice::Primary);
        pet.monitor = " DP-1 ".to_string();
        assert_eq!(
            pet.monitor_choice(),
            MonitorChoice::Named("DP-1".to_string())
        );
        assert!(pet.validate().is_ok());
        pet.monitor = "a\nb".to_string();
        assert!(pet.validate().is_err());
    }

    #[test]
    fn the_table_loads_with_defaults() {
        let pet: PetConfig = toml::from_str("workspace = \"stay\"").unwrap();
        assert_eq!(pet.workspace, WorkspaceChoice::Stay);
        assert_eq!(pet.monitor, FOLLOW);
    }
}
