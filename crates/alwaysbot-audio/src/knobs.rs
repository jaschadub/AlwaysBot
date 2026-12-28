//! This computer's own volume, microphone and Bluetooth, for the canvas's
//! controls. Linux asks PipeWire (`wpctl`), else PulseAudio (`pactl`), and
//! BlueZ over the system bus; a Mac asks AppleScript for its volume. What a
//! computer does not have, or no program here can reach, is `None`.

/// A speaker or microphone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    /// In percent; more than 100 is louder than the device's own top.
    pub percent: f64,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bluetooth {
    pub on: bool,
    /// The devices connected now, by name.
    pub connected: Vec<String>,
}

pub use platform::*;

#[cfg(target_os = "linux")]
mod platform {
    use std::time::Duration;

    use serde_json::Value;

    use super::{Bluetooth, Level};
    use crate::briefly::run;

    const LIMIT: Duration = Duration::from_secs(3);
    const BLUEZ: &str = "org.bluez";

    /// `wpctl`'s and `pactl`'s names for a device.
    struct Device {
        wpctl: &'static str,
        pactl: &'static str,
        kind: &'static str,
    }

    const SPEAKERS: Device = Device {
        wpctl: "@DEFAULT_AUDIO_SINK@",
        pactl: "@DEFAULT_SINK@",
        kind: "sink",
    };
    const MICROPHONE: Device = Device {
        wpctl: "@DEFAULT_AUDIO_SOURCE@",
        pactl: "@DEFAULT_SOURCE@",
        kind: "source",
    };

    impl Device {
        fn read(&self) -> Option<Level> {
            if let Some(level) =
                run("wpctl", &["get-volume", self.wpctl], LIMIT).and_then(|text| wpctl(&text))
            {
                return Some(level);
            }
            let ask = |what: &str| {
                let what = format!("get-{}-{what}", self.kind);
                run("env", &["LC_ALL=C", "pactl", &what, self.pactl], LIMIT)
            };
            pactl(&ask("volume")?, &ask("mute")?)
        }

        fn mute(&self, on: bool) -> bool {
            let on = if on { "1" } else { "0" };
            let what = format!("set-{}-mute", self.kind);
            run("wpctl", &["set-mute", self.wpctl, on], LIMIT).is_some()
                || run("pactl", &[&what, self.pactl, on], LIMIT).is_some()
        }
    }

    pub(super) fn wpctl(text: &str) -> Option<Level> {
        Some(Level {
            percent: (f64::from(crate::player::volume_from_wpctl(text)?) * 100.0).round(),
            muted: text.contains("[MUTED]"),
        })
    }

    /// "Volume: front-left: 26214 /  40% / ..." and "Mute: yes".
    pub(super) fn pactl(volume: &str, mute: &str) -> Option<Level> {
        let percent = volume
            .split_whitespace()
            .find_map(|word| word.strip_suffix('%')?.parse().ok())?;
        Some(Level {
            percent,
            muted: mute.contains("yes"),
        })
    }

    pub fn speakers() -> Option<Level> {
        SPEAKERS.read()
    }

    pub fn microphone() -> Option<Level> {
        MICROPHONE.read()
    }

    /// Sets the volume, from 0 to 100, and says whether that worked.
    pub fn set_volume(percent: f64) -> bool {
        let percent = percent.clamp(0.0, 100.0).round();
        let part = format!("{:.2}", percent / 100.0);
        run("wpctl", &["set-volume", SPEAKERS.wpctl, &part], LIMIT).is_some()
            || run(
                "pactl",
                &["set-sink-volume", SPEAKERS.pactl, &format!("{percent}%")],
                LIMIT,
            )
            .is_some()
    }

    pub fn mute_speakers(on: bool) -> bool {
        SPEAKERS.mute(on)
    }

    pub fn mute_microphone(on: bool) -> bool {
        MICROPHONE.mute(on)
    }

    fn objects() -> Option<Value> {
        let said = run(
            "busctl",
            &[
                "--system",
                "--json=short",
                "--auto-start=no",
                "call",
                BLUEZ,
                "/",
                "org.freedesktop.DBus.ObjectManager",
                "GetManagedObjects",
            ],
            LIMIT,
        )?;
        serde_json::from_str(&said).ok()
    }

    /// The path of the first adapter, and what it does.
    pub(super) fn adapter(objects: &Value) -> Option<(String, Bluetooth)> {
        let all = objects["data"][0].as_object()?;
        let (path, on) = all.iter().find_map(|(path, has)| {
            let powered = has["org.bluez.Adapter1"]["Powered"]["data"].as_bool()?;
            Some((path.clone(), powered))
        })?;
        let connected = all
            .values()
            .map(|has| &has["org.bluez.Device1"])
            .filter(|device| device["Connected"]["data"].as_bool() == Some(true))
            .filter_map(|device| device["Alias"]["data"].as_str())
            .map(|name| name.chars().take(60).collect())
            .collect();
        Some((path, Bluetooth { on, connected }))
    }

    pub fn bluetooth() -> Option<Bluetooth> {
        adapter(&objects()?).map(|(_, bluetooth)| bluetooth)
    }

    pub fn set_bluetooth(on: bool) -> bool {
        let Some((path, _)) = objects().as_ref().and_then(adapter) else {
            return false;
        };
        let on = if on { "true" } else { "false" };
        let set = [
            "--system",
            "set-property",
            BLUEZ,
            &path,
            "org.bluez.Adapter1",
            "Powered",
            "b",
            on,
        ];
        run("busctl", &set, LIMIT).is_some()
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::time::Duration;

    use super::{Bluetooth, Level};
    use crate::briefly::run;

    fn script(line: &str) -> Option<String> {
        run("/usr/bin/osascript", &["-e", line], Duration::from_secs(3))
    }

    pub fn speakers() -> Option<Level> {
        let said = script("get {output volume, output muted} of (get volume settings)")?;
        let (percent, muted) = said.trim().split_once(',')?;
        Some(Level {
            percent: percent.trim().parse().ok()?,
            muted: muted.trim() == "true",
        })
    }

    pub fn microphone() -> Option<Level> {
        None
    }

    /// Sets the volume, from 0 to 100, and says whether that worked.
    pub fn set_volume(percent: f64) -> bool {
        let percent = percent.clamp(0.0, 100.0).round();
        script(&format!("set volume output volume {percent}")).is_some()
    }

    pub fn mute_speakers(on: bool) -> bool {
        script(&format!("set volume output muted {on}")).is_some()
    }

    pub fn mute_microphone(_on: bool) -> bool {
        false
    }

    pub fn bluetooth() -> Option<Bluetooth> {
        None
    }

    pub fn set_bluetooth(_on: bool) -> bool {
        false
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod platform {
    use super::{Bluetooth, Level};

    pub fn speakers() -> Option<Level> {
        None
    }

    pub fn microphone() -> Option<Level> {
        None
    }

    pub fn set_volume(_percent: f64) -> bool {
        false
    }

    pub fn mute_speakers(_on: bool) -> bool {
        false
    }

    pub fn mute_microphone(_on: bool) -> bool {
        false
    }

    pub fn bluetooth() -> Option<Bluetooth> {
        None
    }

    pub fn set_bluetooth(_on: bool) -> bool {
        false
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn volume_is_read_from_both_programs() {
        let level = |percent, muted| Some(Level { percent, muted });
        assert_eq!(platform::wpctl("Volume: 0.42\n"), level(42.0, false));
        assert_eq!(
            platform::wpctl("Volume: 1.20 [MUTED]\n"),
            level(120.0, true)
        );
        let said = "Volume: front-left: 26214 /  40% / -23.88 dB,   front-right: 26214 /  40%";
        assert_eq!(platform::pactl(said, "Mute: no\n"), level(40.0, false));
        assert_eq!(platform::pactl("no such device", "Mute: no"), None);
    }

    #[test]
    fn the_adapter_and_what_is_connected_are_read() {
        let objects = serde_json::json!({"type": "a{oa{sa{sv}}}", "data": [{
            "/org/bluez": {"org.bluez.AgentManager1": {}},
            "/org/bluez/hci0": {"org.bluez.Adapter1": {"Powered": {"type": "b", "data": true}}},
            "/org/bluez/hci0/dev_1": {"org.bluez.Device1": {
                "Connected": {"type": "b", "data": true}, "Alias": {"type": "s", "data": "Headphones"}}},
            "/org/bluez/hci0/dev_2": {"org.bluez.Device1": {
                "Connected": {"type": "b", "data": false}, "Alias": {"type": "s", "data": "Mouse"}}}
        }]});
        let (path, bluetooth) = platform::adapter(&objects).unwrap();
        assert_eq!(path, "/org/bluez/hci0");
        assert!(bluetooth.on);
        assert_eq!(bluetooth.connected, ["Headphones"]);
        assert_eq!(platform::adapter(&serde_json::json!({"data": [{}]})), None);
    }
}
