//! Notices when the user is on a call, so the bot can mute itself.
//!
//! A call shows up as another program using the microphone or the camera.
//! Only what the sound and video system already shows any program of the
//! user's is read: which programs hold a capture stream, and which hold a
//! camera device open. No audio is read, the microphone is never opened,
//! and nothing of this leaves the computer or reaches the brain.
//!
//! On Linux the streams come from `pw-dump` (PipeWire, audio and video)
//! or, without it, `pactl` (PipeWire's or PulseAudio's sound server). Camera
//! devices opened directly, as Zoom does, are found under `/proc`. On a Mac
//! (macOS 14 or newer) Core Audio says which programs record from a
//! microphone, and Core Media IO whether any camera runs (not which
//! program runs it). Other systems have no probe
//! yet: [`probe`] says so and nothing is muted.
//!
//! [`CallWatch`] turns the probes into a call that starts and ends, so a
//! browser looking at the microphone for a moment is not a call, and a
//! short gap in a call does not unmute the bot.

use std::time::{Duration, Instant};

use serde_json::Value;

/// Programs whose capture streams are never a call: AlwaysBot itself, the
/// sound system, volume meters, effects and patchbays.
const NEVER_A_CALL: &[&str] = &[
    "alwaysbot",
    "pipewire",
    "wireplumber",
    "pavucontrol",
    "pwvucontrol",
    "easyeffects",
    "noisetorch",
    "cava",
    "helvum",
    "qpwgraph",
    "coppwr",
    "gnome-control-center",
    "gnome-shell",
    "plasmashell",
    "kmix",
    "speech-dispatcher",
    // Virtual machines: a VM's console holds the microphone for the
    // guest's sound card as long as the VM runs, which kept the bot muted
    // "for a call" that never was. virt-manager runs as python3, so its
    // application name is what matches.
    "virt-manager",
    "virt-viewer",
    "remote-viewer",
    "qemu",
    "gnome-boxes",
    "virtualbox",
    "vmware",
];

/// How a call showed itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    /// A program records from a microphone.
    Microphone,
    /// A program has a camera open or takes video, which includes sharing
    /// the screen.
    Camera,
}

/// One program that looks like it is on a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    /// The program's name, such as "zoom" or "firefox".
    pub program: String,
    pub signal: Signal,
}

/// What one look found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probe {
    /// The look worked; the list is empty when no call is seen.
    Seen(Vec<Caller>),
    /// Calls cannot be noticed here; the text says why.
    Unavailable(String),
}

/// Which programs to leave out, besides the built-in list.
#[derive(Debug, Clone, Default)]
pub struct Ignore {
    /// AlwaysBot's own process.
    pub own_pid: u32,
    /// Extra program names, from `voice.call_ignore`.
    pub programs: Vec<String>,
}

impl Ignore {
    pub fn new(programs: &[String]) -> Self {
        Self {
            own_pid: std::process::id(),
            programs: programs.iter().map(|p| p.to_lowercase()).collect(),
        }
    }

    fn skips(&self, pid: Option<u32>, names: &[&str]) -> bool {
        if pid == Some(self.own_pid) {
            return true;
        }
        names.iter().any(|name| {
            let name = name.to_lowercase();
            !name.is_empty()
                && (NEVER_A_CALL.iter().any(|never| name.contains(never))
                    || self
                        .programs
                        .iter()
                        .any(|p| !p.is_empty() && name.contains(p)))
        })
    }
}

/// Reads a property that may be a string, a number or a boolean.
fn text(props: &Value, key: &str) -> Option<String> {
    match props.get(key)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn truthy(props: &Value, key: &str) -> bool {
    text(props, key).is_some_and(|v| v == "true" || v == "1")
}

/// Who a stream belongs to, or `None` when it is not a program on a call:
/// streams inside the sound server, meters, and recordings of what the
/// speakers play.
fn caller_from_props(props: &Value, signal: Signal, ignore: &Ignore) -> Option<Caller> {
    // Streams the sound server makes for itself, such as a system-wide echo
    // canceller or a loopback, have no program behind them.
    let pid = text(props, "application.process.id").and_then(|p| p.parse::<u32>().ok())?;
    if truthy(props, "stream.monitor")
        || truthy(props, "stream.capture.sink")
        || truthy(props, "pulse.peak-detect")
        || text(props, "target.object").is_some_and(|t| t.ends_with(".monitor"))
        || text(props, "media.name").is_some_and(|n| n.eq_ignore_ascii_case("peak detect"))
    {
        return None;
    }
    let binary = text(props, "application.process.binary").unwrap_or_default();
    let name = text(props, "application.name").unwrap_or_default();
    if ignore.skips(Some(pid), &[&binary, &name]) {
        return None;
    }
    let program = if binary.is_empty() { name } else { binary };
    Some(Caller {
        program: if program.is_empty() {
            format!("process {pid}")
        } else {
            program
        },
        signal,
    })
}

/// Programs on a call, from `pw-dump` output: capture streams (audio or
/// video) that are running.
pub fn from_pw_dump(json: &str, ignore: &Ignore) -> Result<Vec<Caller>, String> {
    let objects: Vec<Value> =
        serde_json::from_str(json).map_err(|e| format!("pw-dump gave something odd: {e}"))?;
    // Streams made through PipeWire's own library, such as the ALSA plugin
    // or `pw-record`, name their program only on their client.
    let clients: std::collections::HashMap<u64, &Value> = objects
        .iter()
        .filter(|o| o.get("type").and_then(Value::as_str) == Some("PipeWire:Interface:Client"))
        .filter_map(|o| Some((index_of(o.get("id")?)?, o.get("info")?.get("props")?)))
        .collect();
    let mut found = Vec::new();
    for object in &objects {
        if object.get("type").and_then(Value::as_str) != Some("PipeWire:Interface:Node") {
            continue;
        }
        let Some(info) = object.get("info") else {
            continue;
        };
        if info.get("state").and_then(Value::as_str) != Some("running") {
            continue;
        }
        let mut props = info.get("props").cloned().unwrap_or(Value::Null);
        let client = props
            .get("client.id")
            .and_then(index_of)
            .and_then(|id| clients.get(&id))
            .copied();
        fill_from_client(&mut props, client);
        let props = &props;
        let signal = match text(props, "media.class").as_deref() {
            Some("Stream/Input/Audio") => Signal::Microphone,
            Some("Stream/Input/Video") => Signal::Camera,
            _ => continue,
        };
        if let Some(caller) = caller_from_props(props, signal, ignore) {
            found.push(caller);
        }
    }
    Ok(found)
}

/// Copies the program's name and process from its client, where the
/// stream itself does not carry them.
fn fill_from_client(props: &mut Value, client: Option<&Value>) {
    let (Some(Value::Object(client)), Value::Object(own)) = (client, props) else {
        return;
    };
    for key in [
        "application.process.id",
        "application.process.binary",
        "application.name",
    ] {
        if let (false, Some(value)) = (own.contains_key(key), client.get(key)) {
            own.insert(key.to_string(), value.clone());
        }
    }
}

/// An index that may be written as a number or a string.
fn index_of(value: &Value) -> Option<u64> {
    match value {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

/// Programs on a call, from `pactl -f json list source-outputs` output
/// and, for streams that do not name their program, `pactl -f json list
/// clients`: recording streams that are not paused.
pub fn from_pactl(json: &str, clients: &str, ignore: &Ignore) -> Result<Vec<Caller>, String> {
    let odd = |e: serde_json::Error| format!("pactl gave something odd: {e}");
    let outputs: Vec<Value> = serde_json::from_str(json).map_err(odd)?;
    let clients: Vec<Value> = serde_json::from_str(clients).unwrap_or_default();
    let client_props = |index: u64| {
        clients
            .iter()
            .find(|c| c.get("index").and_then(index_of) == Some(index))
            .and_then(|c| c.get("properties"))
    };
    Ok(outputs
        .iter()
        .filter(|output| {
            !output
                .get("corked")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .filter_map(|output| {
            let mut props = output.get("properties").cloned().unwrap_or(Value::Null);
            let client = output
                .get("client")
                .and_then(index_of)
                .and_then(client_props);
            fill_from_client(&mut props, client);
            caller_from_props(&props, Signal::Microphone, ignore)
        })
        .collect())
}

/// Adds each caller once per program and signal.
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
fn merge(into: &mut Vec<Caller>, more: Vec<Caller>) {
    for caller in more {
        if !into.contains(&caller) {
            into.push(caller);
        }
    }
}

/// Looks once for programs on a call. Takes a few dozen milliseconds, so
/// call it away from anything that must not wait.
pub fn probe(ignore: &Ignore) -> Probe {
    platform::probe(ignore)
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;

    // With a time limit: a helper stuck after the computer slept must not
    // stop the watcher with what it saw last (crate::briefly).
    fn run(program: &str, args: &[&str]) -> Option<String> {
        crate::briefly::run(program, args, crate::briefly::LOOK_LIMIT)
    }

    /// Programs that have a camera device open, read from `/proc`. Only
    /// the user's own programs can be seen, which is every program that
    /// could be on their call. PipeWire itself is left out: programs that
    /// take the camera through it show up as video streams instead.
    fn camera_users(ignore: &Ignore) -> Vec<Caller> {
        let mut found = Vec::new();
        let Ok(procs) = std::fs::read_dir("/proc") else {
            return found;
        };
        for entry in procs.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.parse::<u32>().ok())
            else {
                continue;
            };
            let Ok(fds) = std::fs::read_dir(entry.path().join("fd")) else {
                continue;
            };
            let has_camera = fds.flatten().any(|fd| {
                std::fs::read_link(fd.path()).is_ok_and(|target| {
                    target.to_str().is_some_and(|t| t.starts_with("/dev/video"))
                })
            });
            if !has_camera {
                continue;
            }
            let comm = std::fs::read_to_string(entry.path().join("comm"))
                .map(|c| c.trim().to_string())
                .unwrap_or_default();
            if ignore.skips(Some(pid), &[&comm]) {
                continue;
            }
            found.push(Caller {
                program: comm,
                signal: Signal::Camera,
            });
        }
        found
    }

    pub fn probe(ignore: &Ignore) -> Probe {
        let mut found = Vec::new();
        if let Some(dump) = run("pw-dump", &[]) {
            match from_pw_dump(&dump, ignore) {
                Ok(callers) => merge(&mut found, callers),
                Err(e) => return Probe::Unavailable(e),
            }
        } else if let Some(list) = run("pactl", &["-f", "json", "list", "source-outputs"]) {
            let clients = run("pactl", &["-f", "json", "list", "clients"]).unwrap_or_default();
            match from_pactl(&list, &clients, ignore) {
                Ok(callers) => merge(&mut found, callers),
                Err(e) => return Probe::Unavailable(e),
            }
        } else {
            return Probe::Unavailable(
                "neither `pw-dump` (package pipewire-bin) nor `pactl` (package \
                 pulseaudio-utils) answers, so other programs' use of the microphone \
                 cannot be seen"
                    .to_string(),
            );
        }
        merge(&mut found, camera_users(ignore));
        Probe::Seen(found)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;

    pub fn probe(ignore: &Ignore) -> Probe {
        match alwaysbot_layer::macos::recording() {
            Ok(found) => {
                let callers = found
                    .into_iter()
                    .filter_map(|r| {
                        let bundle = r.bundle.unwrap_or_default();
                        let pid = u32::try_from(r.pid).ok();
                        if ignore.skips(pid, &[&bundle]) {
                            return None;
                        }
                        Some(Caller {
                            program: mac_program(&bundle, r.pid),
                            signal: Signal::Microphone,
                        })
                    })
                    .collect();
                // One app often records from more than one process.
                let mut seen = Vec::new();
                merge(&mut seen, callers);
                // macOS says that a camera runs, not who runs it.
                // AlwaysBot never opens one, so it is someone else.
                if alwaysbot_layer::macos::camera_in_use().unwrap_or(false) {
                    merge(
                        &mut seen,
                        vec![Caller {
                            program: "a camera".to_string(),
                            signal: Signal::Camera,
                        }],
                    );
                }
                Probe::Seen(seen)
            }
            Err(e) => Probe::Unavailable(e),
        }
    }
}

/// A short name for a Mac program from its bundle id, for the note that
/// says who is on the call.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn mac_program(bundle: &str, pid: i32) -> String {
    const KNOWN: &[(&str, &str)] = &[
        ("us.zoom.", "zoom"),
        ("com.microsoft.teams", "teams"),
        ("com.apple.facetime", "facetime"),
        ("com.google.chrome", "chrome"),
        ("com.apple.safari", "safari"),
        ("org.mozilla.firefox", "firefox"),
        ("com.tinyspeck.slackmacgap", "slack"),
        ("com.hnc.discord", "discord"),
        ("com.skype.", "skype"),
        ("com.cisco.webex", "webex"),
    ];
    let lower = bundle.to_lowercase();
    if lower.is_empty() {
        return format!("process {pid}");
    }
    KNOWN
        .iter()
        .find(|(prefix, _)| lower.starts_with(prefix))
        .map_or_else(|| bundle.to_string(), |(_, name)| name.to_string())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod platform {
    use super::*;

    pub fn probe(_ignore: &Ignore) -> Probe {
        Probe::Unavailable("calls are only noticed on Linux so far".to_string())
    }
}

/// A call starting or ending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallChange {
    /// A call started; the text names who is on it, such as "zoom".
    Started(String),
    Ended,
}

/// Names the programs on a call in a few words.
pub fn describe(callers: &[Caller]) -> String {
    let mut names: Vec<&str> = Vec::new();
    for caller in callers {
        if !names.contains(&caller.program.as_str()) {
            names.push(&caller.program);
        }
    }
    names.join(", ")
}

/// Turns probes into calls. A call starts once something has looked like
/// one for `start_after`, and ends once nothing has for `end_after`.
#[derive(Debug, Clone)]
pub struct CallWatch {
    start_after: Duration,
    end_after: Duration,
    /// Since when a call has been seen without a break.
    seen_since: Option<Instant>,
    /// When a call was last seen.
    last_seen: Option<Instant>,
    in_call: bool,
}

impl CallWatch {
    pub fn new(start_after: Duration, end_after: Duration) -> Self {
        Self {
            start_after,
            end_after,
            seen_since: None,
            last_seen: None,
            in_call: false,
        }
    }

    pub fn in_call(&self) -> bool {
        self.in_call
    }

    /// Takes the first probe of a watch: a call seen now was already
    /// running, so it starts at once.
    pub fn observe_ongoing(&mut self, now: Instant, probe: &Probe) -> Option<CallChange> {
        let wait = std::mem::replace(&mut self.start_after, Duration::ZERO);
        let change = self.observe(now, probe);
        self.start_after = wait;
        change
    }

    /// Takes one probe made at `now`. A probe that did not work counts as
    /// no call, so a broken probe never keeps the bot muted.
    pub fn observe(&mut self, now: Instant, probe: &Probe) -> Option<CallChange> {
        let callers = match probe {
            Probe::Seen(callers) if !callers.is_empty() => Some(callers),
            _ => None,
        };
        match callers {
            Some(callers) => {
                let since = *self.seen_since.get_or_insert(now);
                self.last_seen = Some(now);
                if !self.in_call && now.duration_since(since) >= self.start_after {
                    self.in_call = true;
                    return Some(CallChange::Started(describe(callers)));
                }
                None
            }
            None => {
                self.seen_since = None;
                let gone_long = self
                    .last_seen
                    .is_none_or(|last| now.duration_since(last) >= self.end_after);
                if self.in_call && gone_long {
                    self.in_call = false;
                    self.last_seen = None;
                    return Some(CallChange::Ended);
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ignore() -> Ignore {
        Ignore {
            own_pid: 100,
            programs: vec!["obs".to_string()],
        }
    }

    const PW_DUMP: &str = r#"[
      {"id": 30, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
        "media.class": "Audio/Source", "node.name": "alsa_input.usb-Logitech_Brio_101"}}},
      {"id": 81, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
        "media.class": "Stream/Input/Audio", "application.name": "ZOOM VoiceEngine",
        "application.process.id": 4242, "application.process.binary": "zoom"}}},
      {"id": 82, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
        "media.class": "Stream/Input/Audio", "application.name": "ALSA plug-in [alwaysbot-desktop]",
        "application.process.id": 100, "application.process.binary": "alwaysbot-desktop"}}},
      {"id": 83, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
        "media.class": "Stream/Input/Audio", "node.name": "echo-cancel-capture"}}},
      {"id": 84, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
        "media.class": "Stream/Input/Audio", "application.name": "PulseAudio Volume Control",
        "application.process.id": 5000, "application.process.binary": "pavucontrol",
        "media.name": "Peak detect"}}},
      {"id": 85, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
        "media.class": "Stream/Input/Audio", "application.name": "Recorder",
        "application.process.id": 5001, "stream.capture.sink": true}}},
      {"id": 86, "type": "PipeWire:Interface:Node", "info": {"state": "suspended", "props": {
        "media.class": "Stream/Input/Audio", "application.name": "Firefox",
        "application.process.id": 6000, "application.process.binary": "firefox"}}},
      {"id": 87, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
        "media.class": "Stream/Input/Video", "application.name": "Chromium",
        "application.process.id": 7000, "application.process.binary": "chrome"}}},
      {"id": 88, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
        "media.class": "Stream/Input/Audio", "application.name": "OBS Studio",
        "application.process.id": 7100, "application.process.binary": "obs"}}},
      {"id": 89, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
        "media.class": "Stream/Output/Audio", "application.name": "Spotify",
        "application.process.id": 7200, "application.process.binary": "spotify"}}},
      {"id": 90, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
        "media.class": "Stream/Input/Audio", "application.name": "WEBRTC VoiceEngine",
        "client.id": 40}}},
      {"id": 91, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
        "media.class": "Stream/Input/Audio", "node.name": "echo-cancel-capture", "client.id": 31}}},
      {"id": 40, "type": "PipeWire:Interface:Client", "info": {"props": {
        "application.name": "Signal", "application.process.id": 8000,
        "application.process.binary": "signal-desktop"}}},
      {"id": 31, "type": "PipeWire:Interface:Client", "info": {"props": {
        "application.name": "pipewire", "application.process.id": 19725,
        "application.process.binary": "pipewire"}}},
      {"id": 2, "type": "PipeWire:Interface:Client", "info": {"props": {}}}
    ]"#;

    #[test]
    fn pw_dump_finds_programs_on_a_call_and_nothing_else() {
        let found = from_pw_dump(PW_DUMP, &ignore()).unwrap();
        assert_eq!(
            found,
            [
                Caller {
                    program: "zoom".to_string(),
                    signal: Signal::Microphone
                },
                Caller {
                    program: "chrome".to_string(),
                    signal: Signal::Camera
                },
                Caller {
                    program: "signal-desktop".to_string(),
                    signal: Signal::Microphone
                },
            ]
        );
    }

    #[test]
    fn mac_programs_get_short_names() {
        assert_eq!(mac_program("us.zoom.xos", 1), "zoom");
        assert_eq!(mac_program("com.microsoft.teams2", 1), "teams");
        assert_eq!(mac_program("com.example.Caller", 1), "com.example.Caller");
        assert_eq!(mac_program("", 42), "process 42");
    }

    #[test]
    fn pactl_finds_recording_streams_that_are_not_paused() {
        let json = r#"[
          {"index": 1, "corked": false, "properties": {"application.name": "Discord",
            "application.process.id": "900", "application.process.binary": "Discord"}},
          {"index": 2, "corked": true, "properties": {"application.name": "Telegram",
            "application.process.id": "901", "application.process.binary": "telegram-desktop"}},
          {"index": 3, "corked": false, "properties": {"application.name": "ALSA plug-in [alwaysbot]",
            "application.process.id": "100"}},
          {"index": 4, "corked": false, "properties": {"application.name": "pavucontrol",
            "application.process.id": "902", "pulse.peak-detect": "true"}},
          {"index": 5, "corked": false, "properties": {"application.name": "Teams",
            "application.process.id": "903", "target.object": "alsa_output.pci.monitor"}},
          {"index": 6, "client": "44", "corked": false, "properties": {"application.name": "pw-record"}}
        ]"#;
        let clients = r#"[{"index": 44, "properties": {"application.process.binary": "pw-cat",
            "application.process.id": "24346"}}]"#;
        let found = from_pactl(json, clients, &ignore()).unwrap();
        assert_eq!(describe(&found), "Discord, pw-cat");
        let without = from_pactl(json, "", &ignore()).unwrap();
        assert_eq!(describe(&without), "Discord");
    }

    #[test]
    fn a_virtual_machine_holding_the_microphone_is_not_a_call() {
        let ignore = ignore();
        // virt-manager runs as python3: its name is what gives it away.
        assert!(ignore.skips(Some(4242), &["python3.14", "virt-manager"]));
        assert!(ignore.skips(Some(4242), &["qemu-system-x86_64", ""]));
        assert!(ignore.skips(Some(4242), &["VirtualBoxVM", ""]));
        // Other Python programs and call apps still count.
        assert!(!ignore.skips(Some(4242), &["python3.14", "Some Call App"]));
        assert!(!ignore.skips(Some(4242), &["zoom", "Zoom Meetings"]));
    }

    #[test]
    fn odd_output_is_an_error_not_a_call() {
        assert!(from_pw_dump("not json", &ignore()).is_err());
        assert!(from_pactl("{}", "[]", &ignore()).is_err());
    }

    fn seen() -> Probe {
        Probe::Seen(vec![Caller {
            program: "zoom".to_string(),
            signal: Signal::Microphone,
        }])
    }

    #[test]
    fn a_call_starts_after_a_while_and_ends_after_a_quiet_spell() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let none = Probe::Seen(Vec::new());
        let mut watch = CallWatch::new(Duration::from_secs(4), Duration::from_secs(15));

        // A browser glancing at the microphone is not a call.
        assert_eq!(watch.observe(at(0), &seen()), None);
        assert_eq!(watch.observe(at(3), &none), None);
        assert_eq!(watch.observe(at(6), &seen()), None);
        assert!(!watch.in_call());
        assert_eq!(
            watch.observe(at(10), &seen()),
            Some(CallChange::Started("zoom".to_string()))
        );
        assert_eq!(watch.observe(at(13), &seen()), None);

        // A short gap (rejoining, switching devices) keeps it muted.
        assert_eq!(watch.observe(at(16), &none), None);
        assert_eq!(watch.observe(at(25), &none), None);
        assert_eq!(watch.observe(at(26), &seen()), None);
        assert!(watch.in_call());

        assert_eq!(watch.observe(at(30), &none), None);
        assert_eq!(watch.observe(at(41), &none), Some(CallChange::Ended));
        assert!(!watch.in_call());
        assert_eq!(watch.observe(at(50), &none), None);
    }

    #[test]
    fn a_call_running_when_the_watch_starts_mutes_at_once() {
        let mut watch = CallWatch::new(Duration::from_secs(4), Duration::from_secs(15));
        assert_eq!(
            watch.observe_ongoing(Instant::now(), &seen()),
            Some(CallChange::Started("zoom".to_string()))
        );
        let mut quiet = CallWatch::new(Duration::from_secs(4), Duration::from_secs(15));
        assert_eq!(
            quiet.observe_ongoing(Instant::now(), &Probe::Seen(Vec::new())),
            None
        );
        let t = Instant::now();
        assert_eq!(quiet.observe(t, &seen()), None, "later calls still wait");
    }

    #[test]
    fn a_probe_that_stops_working_ends_the_call() {
        let t0 = Instant::now();
        let mut watch = CallWatch::new(Duration::ZERO, Duration::from_secs(5));
        assert!(matches!(
            watch.observe(t0, &seen()),
            Some(CallChange::Started(_))
        ));
        let broken = Probe::Unavailable("gone".to_string());
        assert_eq!(watch.observe(t0 + Duration::from_secs(2), &broken), None);
        assert_eq!(
            watch.observe(t0 + Duration::from_secs(6), &broken),
            Some(CallChange::Ended)
        );
    }
}
