//! The user's home, through [Home Assistant](https://www.home-assistant.io/):
//! which one it is, which of its devices the bot may see and use
//! (`home.json` in AlwaysBot's folder), what each device can do, and which
//! of that needs the user's yes every time.
//!
//! The access token is never in this file: it lives in `keys.env` under
//! [`TOKEN_ENV`]. Nothing here touches the network; `alwaysbot_brain::home`
//! makes the calls. [`words`] understands "lights off" and "is the garage
//! door shut?" without a model, and [`react`] decides when the pet shivers,
//! hears the doorbell or brings the laundry's envelope.

pub mod react;
pub mod words;

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use url::Url;

use crate::reach::Reach;

/// The file's name in AlwaysBot's folder.
pub const FILE: &str = "home.json";
/// The variable that holds Home Assistant's long-lived access token.
pub const TOKEN_ENV: &str = "HOME_ASSISTANT_TOKEN";
/// The port Home Assistant listens on unless told otherwise.
pub const DEFAULT_PORT: u16 = 8123;
/// Most devices that can be picked.
pub const MAX_DEVICES: usize = 200;
/// How long a question such as "Unlock the front door?" waits for its yes.
pub const ASK_SECONDS: i64 = 60;

/// The bot's tool that looks at the devices picked.
pub const SEE: &str = "home_see";
/// The one that does what needs no yes.
pub const DO: &str = "home_do";
/// The one that does what needs a yes: Symbiont holds every call until the
/// user allows it, and "always" does not count (`approval::always_counts`).
pub const CONFIRM: &str = "home_confirm";

/// Kinds of device the bot can do something with.
const USABLE: &[&str] = &[
    "alarm_control_panel",
    "button",
    "climate",
    "cover",
    "fan",
    "humidifier",
    "input_boolean",
    "input_button",
    "light",
    "lock",
    "media_player",
    "scene",
    "script",
    "switch",
    "vacuum",
    "valve",
];
/// Kinds it can only look at.
const LOOK_ONLY: &[&str] = &["binary_sensor", "event", "sensor", "weather"];

/// Covers that open and close without letting anyone in.
const HARMLESS_COVERS: &[&str] = &["awning", "blind", "curtain", "damper", "shade", "shutter"];
/// Words in a name that say a plain switch, button or script opens
/// something.
const ENTRY_WORDS: &[&str] = &[
    "alarm", "door", "doors", "gate", "gates", "garage", "lock", "locks", "unlock", "open",
    "opener",
];

/// What the bot may do with a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum May {
    /// Say how it is.
    #[default]
    See,
    /// Say how it is, and use it.
    Use,
}

/// One device the user picked.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Device {
    /// Home Assistant's entity id, such as `light.office_ceiling`.
    pub id: String,
    pub name: String,
    /// The room it is in.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub area: String,
    /// Home Assistant's device class, such as `garage`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub class: String,
    #[serde(default)]
    pub may: May,
    /// Every use asks first, whatever it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ask: bool,
}

/// What of the house the pet reacts to.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Reacts {
    /// A thermometer: the pet shivers while it reads below `cold_below`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cold: String,
    /// In the thermometer's own unit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cold_below: Option<f64>,
    /// A doorbell.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub doorbell: String,
    /// Something that tells when the laundry is done: a washer's status, a
    /// running sensor, or the power its plug draws.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub laundry: String,
}

impl Reacts {
    /// Whether there is anything to look at.
    pub fn any(&self) -> bool {
        (!self.cold.is_empty() && self.cold_below.is_some())
            || !self.doorbell.is_empty()
            || !self.laundry.is_empty()
    }
}

/// What `home.json` holds.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Home {
    /// Where Home Assistant listens: scheme, host and port. Empty: not set
    /// up.
    pub url: String,
    pub devices: Vec<Device>,
    pub reacts: Reacts,
}

impl Home {
    /// The saved home. A missing file is one that is not set up; one that
    /// cannot be read is an error, so it is never written over unseen.
    pub fn load(folder: &Path) -> Result<Home, String> {
        let path = folder.join(FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Home::default()),
            Err(e) => return Err(format!("could not read {}: {e}", path.display())),
        };
        let home: Home = serde_json::from_str(&text)
            .map_err(|e| format!("{} is not readable: {e}", path.display()))?;
        home.checked()
            .map_err(|e| format!("{} is not usable: {e}", path.display()))
    }

    pub fn save(&self, folder: &Path) -> Result<(), String> {
        let home = self.clone().checked()?;
        let text = serde_json::to_string_pretty(&home).map_err(|e| e.to_string())? + "\n";
        let path = folder.join(FILE);
        crate::private::write(&path, text)
            .map_err(|e| format!("could not write {}: {e}", path.display()))
    }

    /// The same home with its address and devices checked. A device that
    /// can only be looked at is never saved as one to use.
    pub fn checked(mut self) -> Result<Home, String> {
        if !self.url.is_empty() {
            self.url = check_address(&self.url)?;
        }
        if self.devices.len() > MAX_DEVICES {
            return Err(format!("at most {MAX_DEVICES} devices can be picked"));
        }
        let mut seen = std::collections::BTreeSet::new();
        for device in &mut self.devices {
            if !valid_id(&device.id) {
                return Err(format!("`{}` is not a device", short(&device.id, 40)));
            }
            if !seen.insert(device.id.clone()) {
                return Err(format!("{} is in the list twice", device.id));
            }
            device.name = short(&device.name, 80);
            if device.name.is_empty() {
                device.name = name_from_id(&device.id);
            }
            device.area = short(&device.area, 60);
            device.class = short(&device.class, 40);
            if !device.usable() {
                device.may = May::See;
            }
        }
        for id in [
            &self.reacts.cold,
            &self.reacts.doorbell,
            &self.reacts.laundry,
        ] {
            if !id.is_empty() && !valid_id(id) {
                return Err(format!("`{}` is not a device", short(id, 40)));
            }
        }
        if self.reacts.cold_below.is_some_and(|t| !t.is_finite()) {
            self.reacts.cold_below = None;
        }
        Ok(self)
    }

    /// Whether an address and at least one device are set.
    pub fn ready(&self) -> bool {
        !self.url.is_empty() && !self.devices.is_empty()
    }

    pub fn device(&self, id: &str) -> Option<&Device> {
        self.devices.iter().find(|d| d.id == id)
    }
}

/// Text from Home Assistant made safe to keep and show: no control
/// characters, single spaces, at most `max` characters.
pub fn short(text: &str, max: usize) -> String {
    crate::text::clean_controls(text)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

/// `light.office_ceiling`: a kind and a name, nothing that could change
/// where a request goes.
pub fn valid_id(id: &str) -> bool {
    let plain = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    };
    id.len() <= 255
        && id
            .split_once('.')
            .is_some_and(|(kind, name)| plain(kind) && plain(name))
}

fn name_from_id(id: &str) -> String {
    id.split_once('.')
        .map_or(id, |(_, name)| name)
        .replace('_', " ")
}

/// Whether a device of this kind can be picked at all.
pub fn known_kind(id: &str) -> bool {
    let kind = id.split('.').next().unwrap_or_default();
    USABLE.contains(&kind) || LOOK_ONLY.contains(&kind)
}

/// Reads Home Assistant's address as typed ("192.168.1.20",
/// "homeassistant.local:8123", a page copied from the browser) and returns
/// its scheme, host and port. Only this computer and the home network are
/// accepted, so the token cannot be sent anywhere else by a typing mistake.
pub fn check_address(text: &str) -> Result<String, String> {
    let text = text.trim();
    let full = if text.contains("://") {
        text.to_string()
    } else {
        format!("http://{text}")
    };
    let hint = "type it as you do in your browser, such as http://homeassistant.local:8123";
    let mut url = Url::parse(&full).map_err(|_| format!("that is not an address; {hint}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(format!("that is not an address; {hint}"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("leave user names and passwords out of the address".to_string());
    }
    let host = url
        .host_str()
        .ok_or_else(|| format!("that is not an address; {hint}"))?
        .trim_matches(['[', ']'])
        .to_string();
    if Reach::of_host(&host) == Reach::Cloud {
        return Err(format!(
            "{} is not on your home network. Use Home Assistant's address at home, such as \
             http://homeassistant.local:8123 or its number",
            short(&host, 60)
        ));
    }
    // A bare http:// address means Home Assistant's own port, unless :80
    // was typed.
    let typed = full.split("://").nth(1).unwrap_or_default();
    let authority = typed.split(['/', '?', '#']).next().unwrap_or_default();
    if url.scheme() == "http" && url.port().is_none() && !authority.ends_with(":80") {
        let _ = url.set_port(Some(DEFAULT_PORT));
    }
    Ok(url.origin().ascii_serialization())
}

/// Something to do with a device.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    On,
    Off,
    /// Brightness, fan speed or how far open, in percent.
    Level(u8),
    /// Degrees, in Home Assistant's unit.
    Degrees(f64),
    Open,
    Close,
    Stop,
    Lock,
    Unlock,
    ArmAway,
    ArmHome,
    Disarm,
    /// Run a script, press a button, start a vacuum.
    Start,
    /// Send a vacuum back.
    Dock,
}

/// One request to Home Assistant: `POST /api/services/<kind>/<service>`.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub kind: String,
    pub service: &'static str,
    pub data: Value,
}

impl Device {
    /// `light` of `light.office_ceiling`.
    pub fn kind(&self) -> &str {
        self.id.split('.').next().unwrap_or_default()
    }

    /// Whether the bot could do anything with it.
    pub fn usable(&self) -> bool {
        USABLE.contains(&self.kind())
    }

    /// The call that does `act`, or `None` when this device cannot.
    pub fn call(&self, act: Act) -> Option<Call> {
        let kind = self.kind();
        let mut data = json!({"entity_id": self.id});
        let service = match (kind, act) {
            (
                "light" | "switch" | "fan" | "input_boolean" | "climate" | "media_player"
                | "humidifier",
                Act::On,
            )
            | ("scene" | "script", Act::On | Act::Start) => "turn_on",
            (
                "light" | "switch" | "fan" | "input_boolean" | "climate" | "media_player"
                | "humidifier" | "script",
                Act::Off,
            ) => "turn_off",
            ("script", Act::Stop) => "turn_off",
            ("light", Act::Level(percent)) => {
                data["brightness_pct"] = json!(percent);
                "turn_on"
            }
            ("fan", Act::Level(percent)) => {
                data["percentage"] = json!(percent);
                "set_percentage"
            }
            ("humidifier", Act::Level(percent)) => {
                data["humidity"] = json!(percent);
                "set_humidity"
            }
            ("media_player", Act::Level(percent)) => {
                data["volume_level"] = json!(f64::from(percent) / 100.0);
                "volume_set"
            }
            ("climate", Act::Degrees(degrees)) => {
                data["temperature"] = json!(degrees);
                "set_temperature"
            }
            ("cover", Act::Open) => "open_cover",
            ("cover", Act::Close) => "close_cover",
            ("cover", Act::Stop) => "stop_cover",
            ("cover", Act::Level(percent)) => {
                data["position"] = json!(percent);
                "set_cover_position"
            }
            ("valve", Act::Open) => "open_valve",
            ("valve", Act::Close) => "close_valve",
            ("valve", Act::Stop) => "stop_valve",
            ("lock", Act::Lock) => "lock",
            ("lock", Act::Unlock) => "unlock",
            ("lock", Act::Open) => "open",
            ("alarm_control_panel", Act::ArmAway | Act::On) => "alarm_arm_away",
            ("alarm_control_panel", Act::ArmHome) => "alarm_arm_home",
            ("alarm_control_panel", Act::Disarm | Act::Off) => "alarm_disarm",
            ("button" | "input_button", Act::On | Act::Start) => "press",
            ("vacuum", Act::Start | Act::On) => "start",
            ("vacuum", Act::Stop) => "stop",
            ("vacuum", Act::Dock | Act::Off) => "return_to_base",
            _ => return None,
        };
        Some(Call {
            kind: kind.to_string(),
            service,
            data,
        })
    }

    /// Whether `act` needs the user's yes every time: anything that
    /// unlocks or opens a way in, turns an alarm off or lets water run, and
    /// whatever the user marked. This is decided from what the device is,
    /// never from what a model says about it.
    pub fn needs_yes(&self, act: Act) -> bool {
        if self.ask {
            return true;
        }
        match self.kind() {
            "lock" => act != Act::Lock,
            "alarm_control_panel" => matches!(act, Act::Disarm | Act::Off),
            "valve" => act != Act::Close,
            "cover" => {
                !HARMLESS_COVERS.contains(&self.class.as_str())
                    && !matches!(act, Act::Close | Act::Level(0))
            }
            "switch" | "input_boolean" | "button" | "input_button" | "script" | "scene" => {
                self.opens_something()
            }
            _ => false,
        }
    }

    /// A switch, button, script or scene whose name says it works a door,
    /// gate, lock or alarm.
    fn opens_something(&self) -> bool {
        words::split(&format!("{} {}", self.name, self.id))
            .iter()
            .any(|w| ENTRY_WORDS.contains(&w.as_str()))
    }

    /// What it always asks before, such as "unlock"; nothing while it is
    /// not marked to ask before everything and opens nothing.
    pub fn asks(&self) -> Vec<String> {
        Act::NAMES
            .iter()
            .filter(|name| {
                Act::parse(name, Some(50.0))
                    .is_ok_and(|act| self.call(act).is_some() && self.needs_yes(act))
            })
            .map(|name| name.replace('_', " "))
            .collect()
    }

    /// Whether the settings should start with "ask first" ticked: scripts
    /// can do anything.
    pub fn better_ask(&self) -> bool {
        self.kind() == "script"
    }
}

impl Act {
    /// The question before it, for one or more devices: "Unlock Front
    /// Door?".
    pub fn question(self, names: &str) -> String {
        match self {
            Act::On => format!("Turn on {names}?"),
            Act::Off => format!("Turn off {names}?"),
            Act::Level(p) => format!("Set {names} to {p}%?"),
            Act::Degrees(d) => format!("Set {names} to {d}°?"),
            Act::Open => format!("Open {names}?"),
            Act::Close => format!("Close {names}?"),
            Act::Stop => format!("Stop {names}?"),
            Act::Lock => format!("Lock {names}?"),
            Act::Unlock => format!("Unlock {names}?"),
            Act::ArmAway | Act::ArmHome => format!("Arm {names}?"),
            Act::Disarm => format!("Turn off {names}?"),
            Act::Start => format!("Start {names}?"),
            Act::Dock => format!("Send {names} back?"),
        }
    }

    /// What was asked for, once Home Assistant took it: "Okay, Office
    /// Lights off.". It claims the request, not how the device ended up,
    /// which Home Assistant does not say at once.
    pub fn done(self, names: &str) -> String {
        match self {
            Act::On => format!("Okay, {names} on."),
            Act::Off => format!("Okay, {names} off."),
            Act::Level(p) => format!("Okay, {names} at {p}%."),
            Act::Degrees(d) => format!("Okay, {names} set to {d}°."),
            Act::Open => format!("Okay, opening {names}."),
            Act::Close => format!("Okay, closing {names}."),
            Act::Stop => format!("Okay, stopping {names}."),
            Act::Lock => format!("Okay, locking {names}."),
            Act::Unlock => format!("Okay, unlocking {names}."),
            Act::ArmAway | Act::ArmHome => format!("Okay, arming {names}."),
            Act::Disarm => format!("Okay, turning off {names}."),
            Act::Start => format!("Okay, starting {names}."),
            Act::Dock => format!("Okay, sending {names} back."),
        }
    }

    /// The names the bot's tool takes, in the order they are listed.
    pub const NAMES: [&'static str; 14] = [
        "on",
        "off",
        "set",
        "open",
        "close",
        "stop",
        "lock",
        "unlock",
        "arm",
        "arm_home",
        "disarm",
        "start",
        "dock",
        "set_temperature",
    ];

    /// What a tool's `action` asks for, in words for a spoken question.
    /// Only the fixed names are put in words, never the model's text.
    pub fn asked_as(name: &str) -> &'static str {
        match name {
            "open" => "open something",
            "unlock" => "unlock something",
            "disarm" => "turn off an alarm",
            "on" | "start" => "turn on something",
            "off" => "turn off something",
            _ => "change something",
        }
    }

    /// Reads a tool's `action` and `value`.
    pub fn parse(name: &str, value: Option<f64>) -> Result<Act, String> {
        let percent = || {
            value
                .filter(|v| (0.0..=100.0).contains(v))
                .map(|v| v.round() as u8)
                .ok_or_else(|| "`set` needs a value from 0 to 100".to_string())
        };
        Ok(match name {
            "on" => Act::On,
            "off" => Act::Off,
            "set" => Act::Level(percent()?),
            "set_temperature" => Act::Degrees(
                value
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| "`set_temperature` needs a value".to_string())?,
            ),
            "open" => Act::Open,
            "close" => Act::Close,
            "stop" => Act::Stop,
            "lock" => Act::Lock,
            "unlock" => Act::Unlock,
            "arm" => Act::ArmAway,
            "arm_home" => Act::ArmHome,
            "disarm" => Act::Disarm,
            "start" => Act::Start,
            "dock" => Act::Dock,
            other => return Err(format!("`{}` is not an action", short(other, 20))),
        })
    }
}

/// How a device is right now, as Home Assistant's `/api/states` says it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct State {
    pub id: String,
    pub state: String,
    pub name: String,
    pub class: String,
    pub unit: String,
    /// When the state last changed, as Home Assistant writes it.
    pub changed: String,
    pub brightness: Option<f64>,
    pub position: Option<f64>,
    /// What a thermostat is set to, and what it measures.
    pub target: Option<f64>,
    pub measured: Option<f64>,
}

impl State {
    /// Reads one entry; `None` when it is not one.
    pub fn read(value: &Value) -> Option<State> {
        let id = value.get("entity_id")?.as_str()?;
        if !valid_id(id) {
            return None;
        }
        let attributes = value.get("attributes");
        let text = |key: &str, max: usize| {
            attributes
                .and_then(|a| a.get(key))
                .and_then(Value::as_str)
                .map(|t| short(t, max))
                .unwrap_or_default()
        };
        let number = |key: &str| {
            attributes
                .and_then(|a| a.get(key))
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite())
        };
        Some(State {
            id: id.to_string(),
            state: short(value.get("state")?.as_str()?, 80),
            name: text("friendly_name", 80),
            class: text("device_class", 40),
            unit: text("unit_of_measurement", 12),
            changed: value
                .get("last_changed")
                .and_then(Value::as_str)
                .map(|t| short(t, 40))
                .unwrap_or_default(),
            brightness: number("brightness"),
            position: number("current_position"),
            target: number("temperature"),
            measured: number("current_temperature"),
        })
    }

    /// Whether Home Assistant can reach the device and knows how it is.
    pub fn known(&self) -> bool {
        !matches!(self.state.as_str(), "unavailable" | "unknown" | "")
    }

    fn kind(&self) -> &str {
        self.id.split('.').next().unwrap_or_default()
    }

    /// The state in one word people use: a door's "on" is "open", a lock
    /// sensor's "on" is "unlocked".
    pub fn word(&self) -> String {
        let on = match self.state.as_str() {
            "on" => true,
            "off" => false,
            other => return other.replace('_', " "),
        };
        if self.kind() != "binary_sensor" {
            return self.state.clone();
        }
        let (yes, no) = match self.class.as_str() {
            "door" | "garage_door" | "opening" | "window" => ("open", "closed"),
            "lock" => ("unlocked", "locked"),
            "moisture" => ("wet", "dry"),
            "motion" | "occupancy" | "presence" => ("active", "clear"),
            "running" => ("running", "not running"),
            "gas" | "smoke" | "carbon_monoxide" | "problem" | "safety" => ("alert", "clear"),
            "battery" => ("low", "fine"),
            "connectivity" => ("connected", "disconnected"),
            _ => ("on", "off"),
        };
        if on { yes } else { no }.to_string()
    }

    /// The state with its details: "on, 40%", "heat, set to 68°, 66° now",
    /// "21.5 °C".
    pub fn describe(&self) -> String {
        if !self.known() {
            return "not reachable".to_string();
        }
        let mut out = self.word();
        if !self.unit.is_empty() {
            out = match self.unit.as_str() {
                "%" => format!("{out}%"),
                "°F" | "°C" => format!("{out}{}", self.unit),
                unit => format!("{out} {unit}"),
            };
        }
        match self.kind() {
            "light" if self.state == "on" => {
                if let Some(b) = self.brightness {
                    out.push_str(&format!(", {}%", (b / 255.0 * 100.0).round()));
                }
            }
            "cover" => {
                if let Some(p) = self.position.filter(|p| *p > 0.0 && *p < 100.0) {
                    out.push_str(&format!(", {}%", p.round()));
                }
            }
            "climate" => {
                if let Some(t) = self.target {
                    out.push_str(&format!(", set to {t}°"));
                }
                if let Some(t) = self.measured {
                    out.push_str(&format!(", {t}° now"));
                }
            }
            _ => {}
        }
        out
    }

    /// The temperature it tells, with its unit.
    pub fn temperature(&self) -> Option<(f64, &str)> {
        if !self.known() {
            return None;
        }
        if self.kind() == "climate" {
            return self.measured.map(|t| (t, "°"));
        }
        let degrees = self.class == "temperature" || self.unit.starts_with('°');
        degrees
            .then(|| self.state.parse::<f64>().ok())
            .flatten()
            .filter(|t| t.is_finite())
            .map(|t| (t, self.unit.as_str()))
    }
}

/// "Ceiling and Desk Lamp", "A, B and C", at most a handful by name.
pub fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [many @ .., last] if names.len() <= 4 => format!("{} and {last}", many.join(", ")),
        many => format!("{} devices", many.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn device(id: &str, name: &str, area: &str, class: &str) -> Device {
        Device {
            id: id.into(),
            name: name.into(),
            area: area.into(),
            class: class.into(),
            may: May::Use,
            ask: false,
        }
    }

    #[test]
    fn addresses_stay_on_the_home_network() {
        for (typed, kept) in [
            ("homeassistant.local", "http://homeassistant.local:8123"),
            ("192.168.1.20:8123", "http://192.168.1.20:8123"),
            (
                "http://192.168.1.20:8123/lovelace/0",
                "http://192.168.1.20:8123",
            ),
            ("http://ha.lan:80", "http://ha.lan"),
            ("https://ha.home.arpa", "https://ha.home.arpa"),
            ("[fd00::5]:8123", "http://[fd00::5]:8123"),
            ("localhost", "http://localhost:8123"),
        ] {
            assert_eq!(check_address(typed).as_deref(), Ok(kept), "{typed}");
        }
        // Checking what was kept changes nothing except for port 80, which
        // is written without its number.
        for bad in [
            "",
            "https://example.com",
            "8.8.8.8:8123",
            "http://me:secret@192.168.1.20",
            "ftp://192.168.1.20",
            "http://192.168.1.20.example.com",
        ] {
            assert!(check_address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn ids_cannot_change_the_request() {
        assert!(valid_id("light.office_1"));
        for bad in [
            "light",
            "light.",
            ".x",
            "light.a/b",
            "light.a?b",
            "Light.a",
            "a.b.c",
            "../x",
        ] {
            assert!(!valid_id(bad), "{bad}");
        }
    }

    #[test]
    fn what_opens_a_way_in_always_needs_a_yes() {
        let lock = device("lock.front", "Front Door", "", "");
        assert!(lock.needs_yes(Act::Unlock) && lock.needs_yes(Act::Open));
        assert!(!lock.needs_yes(Act::Lock));
        let garage = device("cover.garage", "Garage Door", "", "garage");
        assert!(garage.needs_yes(Act::Open) && garage.needs_yes(Act::Level(20)));
        assert!(garage.needs_yes(Act::Stop));
        assert!(!garage.needs_yes(Act::Close));
        // A cover of no known class counts as a way in.
        assert!(device("cover.x", "Thing", "", "").needs_yes(Act::Open));
        assert!(!device("cover.b", "Blind", "", "blind").needs_yes(Act::Open));
        let alarm = device("alarm_control_panel.home", "Alarm", "", "");
        assert!(alarm.needs_yes(Act::Disarm) && alarm.needs_yes(Act::Off));
        assert!(!alarm.needs_yes(Act::ArmAway));
        assert!(device("valve.w", "Water", "", "").needs_yes(Act::Open));
        assert!(device("switch.relay_1", "Garage opener", "", "").needs_yes(Act::On));
        assert!(device("button.front_gate", "Front", "", "").needs_yes(Act::Start));
        assert!(!device("switch.lamp", "Lamp", "", "").needs_yes(Act::On));
        let mut marked = device("light.a", "A", "", "");
        marked.ask = true;
        assert!(marked.needs_yes(Act::Off));
    }

    #[test]
    fn devices_get_only_calls_they_know() {
        let light = device("light.a", "A", "", "");
        assert_eq!(
            light.call(Act::Level(40)),
            Some(Call {
                kind: "light".into(),
                service: "turn_on",
                data: json!({"entity_id": "light.a", "brightness_pct": 40}),
            })
        );
        assert_eq!(light.call(Act::Unlock), None);
        assert_eq!(device("sensor.t", "T", "", "").call(Act::On), None);
        assert_eq!(device("cover.g", "G", "", "").call(Act::On), None);
        for name in Act::NAMES {
            assert!(Act::parse(name, Some(20.0)).is_ok(), "{name}");
        }
        assert!(Act::parse("set", Some(101.0)).is_err());
        assert!(Act::parse("set", None).is_err());
        assert!(Act::parse("explode", None).is_err());
    }

    #[test]
    fn the_file_is_kept_and_checked() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Home::load(dir.path()), Ok(Home::default()));
        let home = Home {
            url: "192.168.1.20".into(),
            devices: vec![
                device("light.a", "Lamp", "Office", ""),
                device("sensor.t", "Temperature", "Office", "temperature"),
            ],
            reacts: Reacts {
                doorbell: "event.door".into(),
                ..Reacts::default()
            },
        };
        home.save(dir.path()).unwrap();
        let back = Home::load(dir.path()).unwrap();
        assert_eq!(back.url, "http://192.168.1.20:8123");
        assert_eq!(back.devices[1].may, May::See, "a sensor is only seen");
        assert!(back.reacts.any() && back.ready());
        std::fs::write(dir.path().join(FILE), "{").unwrap();
        assert!(Home::load(dir.path()).is_err());
        std::fs::write(
            dir.path().join(FILE),
            r#"{"url":"https://evil.example.com","devices":[]}"#,
        )
        .unwrap();
        assert!(Home::load(dir.path()).is_err(), "never outside home");
    }

    #[test]
    fn states_are_put_in_plain_words() {
        let read = |v: Value| State::read(&v).unwrap();
        let door = read(json!({"entity_id": "binary_sensor.d", "state": "on",
            "attributes": {"device_class": "door"}}));
        assert_eq!(door.describe(), "open");
        let light = read(json!({"entity_id": "light.a", "state": "on",
            "attributes": {"brightness": 102}}));
        assert_eq!(light.describe(), "on, 40%");
        let heat = read(json!({"entity_id": "climate.a", "state": "heat",
            "attributes": {"temperature": 68, "current_temperature": 66.5}}));
        assert_eq!(heat.describe(), "heat, set to 68°, 66.5° now");
        assert_eq!(heat.temperature(), Some((66.5, "°")));
        let gone = read(json!({"entity_id": "light.a", "state": "unavailable"}));
        assert_eq!(gone.describe(), "not reachable");
        let t = read(json!({"entity_id": "sensor.t", "state": "21.5",
            "attributes": {"unit_of_measurement": "°C", "device_class": "temperature"}}));
        assert_eq!(t.describe(), "21.5°C");
        assert!(State::read(&json!({"entity_id": "../x", "state": "on"})).is_none());
    }
}
