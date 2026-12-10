//! Which monitor the pet lives on, and whether it keeps to one workspace
//! (`[pet] monitor` and `workspace`).
//!
//! A layer-shell window, which is what the pet is on Wayland, belongs to a
//! monitor rather than to a workspace: Hyprland shows it over every
//! workspace of its monitor, so the pet "follows" workspaces by itself.
//! To make it stay on one, it hides while another workspace is shown on
//! its monitor. Where monitors are and which one has focus comes from
//! Hyprland's socket (`j/monitors`); its event socket (`.socket2.sock`)
//! only says when to look again, so a missed event costs at most the
//! regular look a quarter second later. Other desktops tell nothing about
//! monitors here, and the pet stays where the desktop put it.
//!
//! Only the Hyprland socket parts ([`event_socket`], [`listen`]) are Linux
//! only; reading what they say and deciding where the pet goes is not.

use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use alwaysbot_core::placement::{MonitorChoice, WorkspaceChoice};
use serde_json::Value;

/// A monitor as Hyprland describes it, in logical pixels of its layout.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub id: i64,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub focused: bool,
    /// The workspace it shows now.
    pub workspace: Option<i64>,
    /// The maker's model name, as GTK also knows it.
    pub model: String,
}

/// Reads Hyprland's `j/monitors`.
pub fn parse_monitors(monitors: &Value) -> Vec<Output> {
    monitors
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["disabled"].as_bool() != Some(true))
        .filter_map(|m| {
            let scale = m["scale"].as_f64().filter(|s| *s > 0.0).unwrap_or(1.0);
            let (mut width, mut height) = (m["width"].as_f64()?, m["height"].as_f64()?);
            if m["transform"].as_i64().unwrap_or(0) % 2 == 1 {
                std::mem::swap(&mut width, &mut height);
            }
            Some(Output {
                id: m["id"].as_i64().unwrap_or(0),
                name: m["name"].as_str()?.to_string(),
                x: m["x"].as_f64().unwrap_or(0.0),
                y: m["y"].as_f64().unwrap_or(0.0),
                width: width / scale,
                height: height / scale,
                focused: m["focused"].as_bool() == Some(true),
                workspace: m["activeWorkspace"]["id"].as_i64(),
                model: m["model"].as_str().unwrap_or_default().to_string(),
            })
        })
        .collect()
}

/// The events from Hyprland's event socket that matter to the pet.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Another workspace is shown (by name, or `workspacev2` by id).
    Workspace,
    /// Focus moved to this monitor.
    FocusedMonitor(String),
    MonitorAdded(String),
    MonitorRemoved(String),
    /// A workspace moved to another monitor.
    WorkspaceMoved,
}

/// Reads one line of `.socket2.sock`, such as `focusedmon>>DP-1,3`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn parse_event(line: &str) -> Option<Event> {
    let (name, data) = line.trim_end().split_once(">>")?;
    let first = || data.split(',').next().unwrap_or_default().to_string();
    match name {
        "workspace" | "workspacev2" => Some(Event::Workspace),
        "focusedmon" | "focusedmonv2" => Some(Event::FocusedMonitor(first())),
        "monitoradded" => Some(Event::MonitorAdded(first())),
        "monitorremoved" => Some(Event::MonitorRemoved(first())),
        // v2: id,name,description
        "monitoraddedv2" => data
            .split(',')
            .nth(1)
            .map(|n| Event::MonitorAdded(n.to_string())),
        "monitorremovedv2" => data
            .split(',')
            .nth(1)
            .map(|n| Event::MonitorRemoved(n.to_string())),
        "moveworkspace" | "moveworkspacev2" => Some(Event::WorkspaceMoved),
        _ => None,
    }
}

/// Hyprland's event socket, when this is Hyprland. Never on other systems.
#[cfg(not(target_os = "linux"))]
pub fn event_socket() -> Option<PathBuf> {
    None
}

/// Hyprland's event socket, when this is Hyprland.
#[cfg(target_os = "linux")]
pub fn event_socket() -> Option<PathBuf> {
    let signature = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    let mut places = Vec::new();
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
        places.push(PathBuf::from(runtime).join("hypr"));
    }
    places.push(PathBuf::from("/tmp/hypr"));
    places
        .into_iter()
        .map(|place| place.join(&signature).join(".socket2.sock"))
        .find(|socket| socket.exists())
}

/// Listens to Hyprland's events on a thread of its own and hands each one
/// that matters to `tell`, until `tell` says to stop (the pet's thread is
/// gone). Reconnects after a pause when Hyprland closes the socket.
#[cfg(target_os = "linux")]
pub fn listen<T: Send + 'static>(socket: PathBuf, sender: Sender<T>, wrap: fn(Event) -> T) {
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixStream;

    std::thread::spawn(move || loop {
        if let Ok(stream) = UnixStream::connect(&socket) {
            for line in BufReader::new(stream).lines() {
                let Ok(line) = line else {
                    break;
                };
                if let Some(event) = parse_event(&line) {
                    if sender.send(wrap(event)).is_err() {
                        return;
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    });
}

/// Not on Linux: there is no Hyprland to listen to ([`event_socket`] is
/// always `None`), so nothing is started.
#[cfg(not(target_os = "linux"))]
pub fn listen<T: Send + 'static>(_socket: PathBuf, _sender: Sender<T>, _wrap: fn(Event) -> T) {}

/// The monitor `choice` asks for among `outputs`, if any is there.
/// A named monitor that is not plugged in gives way to the one the pet is
/// on, then to the focused one.
pub fn wanted<'a>(
    outputs: &'a [Output],
    choice: &MonitorChoice,
    current: Option<&str>,
) -> Option<&'a Output> {
    let named = |name: &str| outputs.iter().find(|o| o.name == name);
    let focused = || outputs.iter().find(|o| o.focused);
    let primary = || outputs.iter().min_by_key(|o| o.id);
    match choice {
        MonitorChoice::Follow => focused().or_else(primary),
        MonitorChoice::Primary => primary(),
        MonitorChoice::Named(name) => named(name)
            .or_else(|| current.and_then(named))
            .or_else(focused)
            .or_else(primary),
    }
}

/// How long focus has to stay on another monitor before a pet that
/// follows it goes there, so a glance at the other screen moves nothing.
pub const FOLLOW_AFTER: Duration = Duration::from_secs(3);

/// What the pet should do about monitors and workspaces now.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Decision {
    /// Go to this monitor.
    pub move_to: Option<Output>,
    /// Its monitor went away: move at once, without the puff over a
    /// screen that is gone.
    pub urgent: bool,
    /// Keep out of sight: another workspace than its own is shown.
    pub away: bool,
}

/// Keeps track of where the pet lives.
#[derive(Debug, Clone)]
pub struct Placement {
    pub monitor: MonitorChoice,
    pub workspace: WorkspaceChoice,
    /// The monitor the pet's window is on, once known.
    pub current: Option<String>,
    /// The workspace it lives on, under `stay`.
    pub home: Option<i64>,
    /// Another monitor it wants, since when.
    pending: Option<(String, Instant)>,
}

impl Default for Placement {
    fn default() -> Self {
        Self::new(MonitorChoice::Follow, WorkspaceChoice::Follow)
    }
}

impl Placement {
    pub fn new(monitor: MonitorChoice, workspace: WorkspaceChoice) -> Self {
        Self {
            monitor,
            workspace,
            current: None,
            home: None,
            pending: None,
        }
    }

    /// New settings: the pet's workspace is wherever it is now.
    pub fn set(&mut self, monitor: MonitorChoice, workspace: WorkspaceChoice) {
        self.monitor = monitor;
        self.workspace = workspace;
        self.home = None;
        self.pending = None;
    }

    /// The pet's window opened again: start from what is shown now.
    pub fn restart(&mut self) {
        self.current = None;
        self.home = None;
        self.pending = None;
    }

    /// The window is on this monitor now.
    pub fn moved(&mut self, name: &str, workspace: Option<i64>) {
        self.current = Some(name.to_string());
        self.pending = None;
        if self.workspace == WorkspaceChoice::Stay && self.home.is_none() {
            self.home = workspace;
        }
    }

    /// Decides from the monitors as they are now. `free` is whether the
    /// pet may move on its own (not carried, chatting or busy).
    pub fn decide(&mut self, outputs: &[Output], now: Instant, free: bool) -> Decision {
        let mut decision = Decision::default();
        if outputs.is_empty() {
            return decision;
        }
        let current = self
            .current
            .as_deref()
            .and_then(|name| outputs.iter().find(|o| o.name == name));
        let Some(current) = current else {
            // Not placed yet, or its monitor was unplugged: go at once.
            let lost = self.current.is_some();
            decision.move_to = wanted(outputs, &self.monitor, None).cloned();
            decision.urgent = lost;
            return decision;
        };
        if self.workspace == WorkspaceChoice::Stay {
            if self.home.is_none() {
                self.home = current.workspace;
            }
            let home = self.home;
            // Its workspace went to another monitor: follow it there.
            let target = outputs
                .iter()
                .find(|o| o.workspace.is_some() && o.workspace == home)
                .filter(|o| o.name != current.name);
            decision.away = home.is_some() && current.workspace != home;
            if let Some(target) = target {
                if free {
                    decision.move_to = Some(target.clone());
                }
            }
            return decision;
        }
        let Some(target) = wanted(outputs, &self.monitor, Some(&current.name)) else {
            return decision;
        };
        if target.name == current.name {
            self.pending = None;
            return decision;
        }
        let waited = match &self.pending {
            Some((name, since)) if *name == target.name => now.duration_since(*since),
            _ => {
                self.pending = Some((target.name.clone(), now));
                Duration::ZERO
            }
        };
        let patient = self.monitor != MonitorChoice::Follow || waited >= FOLLOW_AFTER;
        if free && patient {
            decision.move_to = Some(target.clone());
        }
        decision
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(id: i64, name: &str, x: f64, focused: bool, workspace: i64) -> Output {
        Output {
            id,
            name: name.to_string(),
            x,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
            focused,
            workspace: Some(workspace),
            model: String::new(),
        }
    }

    #[test]
    fn hyprland_events_are_read() {
        assert_eq!(parse_event("workspace>>3"), Some(Event::Workspace));
        assert_eq!(parse_event("workspacev2>>3,3"), Some(Event::Workspace));
        assert_eq!(
            parse_event("focusedmon>>DP-1,2\n"),
            Some(Event::FocusedMonitor("DP-1".to_string()))
        );
        assert_eq!(
            parse_event("monitoradded>>HDMI-A-1"),
            Some(Event::MonitorAdded("HDMI-A-1".to_string()))
        );
        assert_eq!(
            parse_event("monitorremoved>>HDMI-A-1"),
            Some(Event::MonitorRemoved("HDMI-A-1".to_string()))
        );
        assert_eq!(
            parse_event("monitoraddedv2>>2,HDMI-A-1,Dell Inc. U2720Q"),
            Some(Event::MonitorAdded("HDMI-A-1".to_string()))
        );
        assert_eq!(
            parse_event("moveworkspacev2>>4,4,DP-2"),
            Some(Event::WorkspaceMoved)
        );
        assert_eq!(parse_event("activewindow>>kitty,~"), None);
        assert_eq!(parse_event("garbage"), None);
    }

    #[test]
    fn monitors_are_read_in_logical_pixels() {
        let json = serde_json::json!([
            {"id": 0, "name": "eDP-1", "x": 0, "y": 0, "width": 2880, "height": 1800,
             "scale": 2.0, "transform": 0, "focused": false, "activeWorkspace": {"id": 1},
             "model": "0x1234"},
            {"id": 1, "name": "DP-1", "x": 1440, "y": 0, "width": 1920, "height": 1080,
             "scale": 1.0, "transform": 1, "focused": true, "activeWorkspace": {"id": 4}},
            {"id": 2, "name": "DP-2", "disabled": true, "width": 1, "height": 1},
        ]);
        let outputs = parse_monitors(&json);
        assert_eq!(outputs.len(), 2);
        assert_eq!((outputs[0].width, outputs[0].height), (1440.0, 900.0));
        assert_eq!((outputs[1].width, outputs[1].height), (1080.0, 1920.0));
        assert!(outputs[1].focused);
        assert_eq!(outputs[1].workspace, Some(4));
        assert_eq!(outputs[0].model, "0x1234");
    }

    #[test]
    fn the_monitor_is_chosen_by_the_setting() {
        let outputs = [
            output(1, "DP-1", 1920.0, true, 2),
            output(0, "eDP-1", 0.0, false, 1),
        ];
        let name = |choice: MonitorChoice, current: Option<&str>| {
            wanted(&outputs, &choice, current).map(|o| o.name.clone())
        };
        assert_eq!(name(MonitorChoice::Follow, None).as_deref(), Some("DP-1"));
        assert_eq!(name(MonitorChoice::Primary, None).as_deref(), Some("eDP-1"));
        assert_eq!(
            name(MonitorChoice::Named("eDP-1".into()), None).as_deref(),
            Some("eDP-1")
        );
        // Unplugged: it stays where it is, else goes where focus is.
        assert_eq!(
            name(MonitorChoice::Named("HDMI-A-1".into()), Some("eDP-1")).as_deref(),
            Some("eDP-1")
        );
        assert_eq!(
            name(MonitorChoice::Named("HDMI-A-1".into()), None).as_deref(),
            Some("DP-1")
        );
        assert!(wanted(&[], &MonitorChoice::Follow, None).is_none());
    }

    #[test]
    fn following_focus_waits_so_a_glance_moves_nothing() {
        let start = Instant::now();
        let mut placement = Placement::default();
        let mut outputs = vec![
            output(0, "eDP-1", 0.0, true, 1),
            output(1, "DP-1", 1920.0, false, 2),
        ];
        let first = placement.decide(&outputs, start, true);
        assert_eq!(first.move_to.unwrap().name, "eDP-1");
        assert!(!first.urgent);
        placement.moved("eDP-1", Some(1));

        outputs[0].focused = false;
        outputs[1].focused = true;
        assert_eq!(placement.decide(&outputs, start, true).move_to, None);
        let later = start + FOLLOW_AFTER;
        assert_eq!(
            placement.decide(&outputs, later, false).move_to,
            None,
            "not while it is busy"
        );
        assert_eq!(
            placement
                .decide(&outputs, later, true)
                .move_to
                .unwrap()
                .name,
            "DP-1"
        );
        // Focus came back before the wait was over: it stays.
        placement.moved("DP-1", Some(2));
        outputs[0].focused = true;
        outputs[1].focused = false;
        placement.decide(&outputs, later, true);
        outputs[0].focused = false;
        outputs[1].focused = true;
        assert_eq!(
            placement
                .decide(&outputs, later + FOLLOW_AFTER, true)
                .move_to,
            None
        );
    }

    #[test]
    fn an_unplugged_monitor_sends_the_pet_to_one_that_is_there_at_once() {
        let now = Instant::now();
        let mut placement = Placement::new(
            MonitorChoice::Named("HDMI-A-1".into()),
            WorkspaceChoice::Follow,
        );
        placement.moved("HDMI-A-1", Some(5));
        let outputs = [output(0, "eDP-1", 0.0, true, 1)];
        let decision = placement.decide(&outputs, now, false);
        assert!(decision.urgent);
        assert_eq!(decision.move_to.unwrap().name, "eDP-1");
        placement.moved("eDP-1", Some(1));
        // Plugged in again: back to the named one.
        let outputs = [
            output(0, "eDP-1", 0.0, true, 1),
            output(1, "HDMI-A-1", 1920.0, false, 5),
        ];
        assert_eq!(
            placement.decide(&outputs, now, true).move_to.unwrap().name,
            "HDMI-A-1"
        );
    }

    #[test]
    fn staying_on_a_workspace_hides_elsewhere_and_follows_the_workspace_between_monitors() {
        let now = Instant::now();
        let mut placement = Placement::new(MonitorChoice::Follow, WorkspaceChoice::Stay);
        let mut outputs = vec![
            output(0, "eDP-1", 0.0, true, 1),
            output(1, "DP-1", 1920.0, false, 2),
        ];
        placement.moved("eDP-1", Some(1));
        assert_eq!(placement.decide(&outputs, now, true), Decision::default());
        // Focus moves to the other monitor: a pet that stays does not follow.
        outputs[0].focused = false;
        outputs[1].focused = true;
        let later = now + FOLLOW_AFTER * 2;
        assert_eq!(placement.decide(&outputs, later, true), Decision::default());
        // Another workspace on its monitor: it hides.
        outputs[0].workspace = Some(3);
        let decision = placement.decide(&outputs, later, true);
        assert!(decision.away && decision.move_to.is_none());
        // Its workspace is moved to the other monitor: it goes along.
        outputs[1].workspace = Some(1);
        let decision = placement.decide(&outputs, later, true);
        assert_eq!(decision.move_to.unwrap().name, "DP-1");
    }
}
