//! Where the other windows are, so the pet can walk on them. Each desktop
//! says so in its own way: Hyprland through its control socket, X11 through
//! the window manager's properties, macOS through Core Graphics and
//! Windows through Win32 and the Desktop Window Manager.

// The Linux desktops' code is built everywhere, so its tests run on a Mac
// and on Windows too, but only Linux uses it.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

/// Windows has neither Hyprland nor Sway, nor Unix sockets in the standard
/// library: a stand-in that never connects keeps their code building, and
/// its parsing tested, there too.
#[cfg(not(unix))]
struct UnixStream;

#[cfg(not(unix))]
impl UnixStream {
    fn connect(_path: &std::path::Path) -> std::io::Result<Self> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    fn set_read_timeout(&self, _wait: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
    fn set_write_timeout(&self, _wait: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(not(unix))]
impl Read for UnixStream {
    fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        Ok(0)
    }
}

#[cfg(not(unix))]
impl Write for UnixStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

use alwaysbot_core::roam::{Rect, Window};
use serde_json::Value;

#[cfg(windows)]
mod windows;

/// Whether the pet last saw a full-screen window. Due reminders wait while
/// it is set, so a film or a presentation is not interrupted; they arrive
/// once it is gone. Only the pet looks, so without it nothing waits.
pub static FULL_SCREEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The window that fills a screen in view, with whose it is, if one does.
/// Hyprland and Sway say; elsewhere only the pet's own looks tell that
/// there is one.
pub fn full_screen_window() -> Option<alwaysbot_audio::media::FullWindow> {
    #[cfg(target_os = "linux")]
    {
        if let Some(hyprland) = Hyprland::find() {
            let read = |request| -> Option<Value> {
                serde_json::from_str(&hyprland.ask(request).ok()?).ok()
            };
            return hyprland_full_screen(&read("j/monitors")?, &read("j/clients")?);
        }
        if let Some(sway) = Sway::find() {
            return sway_full_screen(&sway.tree().ok()?);
        }
    }
    FULL_SCREEN
        .load(std::sync::atomic::Ordering::Relaxed)
        .then(Default::default)
}

/// What a look at the desktop found, in logical pixels from the top left
/// corner of the screen the pet is on.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sighting {
    /// From the bottom of the stack to the top.
    pub windows: Vec<Window>,
    pub fullscreen: bool,
    /// Room taken by a panel at the bottom of the screen.
    pub floor_margin: f64,
    /// The screen's size, when the desktop said.
    pub screen: Option<(f64, f64)>,
}

/// Our own windows that are ordinary windows: the Info Sheet, settings,
/// the welcome window (or Change who answers), the activity window and the canvas. They cover what is below
/// them and the pet may stand on their tops, as on anyone else's. Our
/// other windows, the pet's own and the face, float over everything and
/// are never part of the scene.
const SOLID_TITLES: &[&str] = &[
    "Info Sheet",
    "AlwaysBot settings",
    "Welcome to AlwaysBot",
    "Change who answers",
    "What AlwaysBot did and knows",
    "AlwaysBot canvas",
];

/// Whether a window is left out of the scene: one of ours that is not an
/// ordinary window.
fn skip_own(pid: Option<i64>, own_pid: i64, title: Option<&str>) -> bool {
    pid == Some(own_pid) && !title.is_some_and(|t| SOLID_TITLES.contains(&t))
}

pub trait Desk: Send {
    /// What is on the screen now; `None` when it could not be found out.
    fn look(&mut self) -> Option<Sighting>;
    /// A word for the logs: which desktop this is.
    fn name(&self) -> &'static str;
    /// Where the mouse pointer is, from the same corner as the windows, if
    /// the desktop says. A page only knows the pointer within its own
    /// window, and a window that moves or animates makes that a guess.
    fn pointer(&mut self) -> Option<(f64, f64)> {
        None
    }
    /// The monitors, as of the last look, where the desktop says
    /// (Hyprland). Empty elsewhere.
    fn outputs(&self) -> Vec<crate::outputs::Output> {
        Vec::new()
    }
    /// Look at this monitor from now on: the pet's window was moved there.
    fn use_output(&mut self, _name: &str) {}
}

/// For desktops that tell nothing: the pet keeps to the screen's edges.
pub struct Blind;

impl Desk for Blind {
    fn look(&mut self) -> Option<Sighting> {
        Some(Sighting::default())
    }

    fn name(&self) -> &'static str {
        "screen edges only"
    }
}

/// Picks the way to see windows on a Mac: Core Graphics, given where the
/// pet's screen is.
#[cfg(target_os = "macos")]
pub fn find(_on_wayland: bool, screen: Option<X11Screen>) -> Box<dyn Desk> {
    match screen {
        Some(screen) => Box::new(Mac::new(screen)),
        None => Box::new(Blind),
    }
}

#[cfg(windows)]
pub fn find(_on_wayland: bool, screen: Option<X11Screen>) -> Box<dyn Desk> {
    match screen {
        Some(screen) => Box::new(windows::Desktop(screen)),
        None => Box::new(Blind),
    }
}

/// Picks the way to see windows on this desktop.
#[cfg(not(any(target_os = "macos", windows)))]
pub fn find(on_wayland: bool, screen: Option<X11Screen>) -> Box<dyn Desk> {
    if let Some(hyprland) = Hyprland::find() {
        return Box::new(hyprland);
    }
    if let Some(sway) = Sway::find() {
        return Box::new(sway);
    }
    if !on_wayland {
        if let Some(screen) = screen {
            if let Some(x11) = X11::connect(screen) {
                return Box::new(x11);
            }
        }
    }
    Box::new(Blind)
}

// ---------------------------------------------------------------- Hyprland

pub struct Hyprland {
    socket: PathBuf,
    own_pid: i64,
    /// The monitor the pet is on: the one that had focus when it started,
    /// which is where the desktop puts a new layer window.
    monitor: Option<String>,
    /// That monitor's top left corner, in the desktop's layout.
    origin: Option<(f64, f64)>,
    /// Every monitor, as of the last look.
    outputs: Vec<crate::outputs::Output>,
}

impl Hyprland {
    pub fn find() -> Option<Self> {
        let signature = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
        let mut places = Vec::new();
        if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
            places.push(PathBuf::from(runtime).join("hypr"));
        }
        places.push(PathBuf::from("/tmp/hypr"));
        let socket = places
            .into_iter()
            .map(|place| place.join(&signature).join(".socket.sock"))
            .find(|socket| socket.exists())?;
        Some(Self {
            socket,
            own_pid: i64::from(std::process::id()),
            monitor: None,
            origin: None,
            outputs: Vec::new(),
        })
    }

    fn ask(&self, request: &str) -> std::io::Result<String> {
        let mut stream = UnixStream::connect(&self.socket)?;
        stream.set_read_timeout(Some(Duration::from_millis(500)))?;
        stream.set_write_timeout(Some(Duration::from_millis(500)))?;
        stream.write_all(request.as_bytes())?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer)?;
        Ok(answer)
    }

    /// Every window it lists.
    fn clients(&self) -> Result<Value, String> {
        self.ask("j/clients")
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .ok_or("Hyprland did not list its windows.".to_string())
    }

    /// Asks for something, in the classic form and, if it is not
    /// understood, in the Lua one: with a Lua configuration (the only kind
    /// from 0.57 on), Hyprland reads what follows `dispatch` as Lua.
    fn dispatch(&self, [classic, lua]: &[String; 2]) -> Result<(), String> {
        if self.ask(classic).map_err(|e| e.to_string())?.trim() == "ok" {
            return Ok(());
        }
        match self.ask(lua).map_err(|e| e.to_string())?.trim() {
            "ok" => Ok(()),
            answer => Err(format!("Hyprland said: {answer}")),
        }
    }
}

impl Desk for Hyprland {
    fn look(&mut self) -> Option<Sighting> {
        let monitors: Value = serde_json::from_str(&self.ask("j/monitors").ok()?).ok()?;
        let clients: Value = serde_json::from_str(&self.ask("j/clients").ok()?).ok()?;
        self.outputs = crate::outputs::parse_monitors(&monitors);
        let monitor = pick_monitor(&monitors, self.monitor.as_deref())?;
        if self.monitor.is_none() {
            self.monitor = monitor["name"].as_str().map(str::to_string);
        }
        self.origin = Some((number(&monitor["x"]), number(&monitor["y"])));
        Some(hyprland_sighting(monitor, &clients, self.own_pid))
    }

    fn name(&self) -> &'static str {
        "Hyprland"
    }

    fn outputs(&self) -> Vec<crate::outputs::Output> {
        self.outputs.clone()
    }

    fn use_output(&mut self, name: &str) {
        self.monitor = Some(name.to_string());
    }

    fn pointer(&mut self) -> Option<(f64, f64)> {
        let origin = self.origin?;
        let at: Value = serde_json::from_str(&self.ask("j/cursorpos").ok()?).ok()?;
        Some((at["x"].as_f64()? - origin.0, at["y"].as_f64()? - origin.1))
    }
}

/// Where the pointer is on Hyprland, in its own layout's pixels; `None`
/// on any other desktop. The morning brief watches it to know the user is
/// back at the computer.
#[cfg(target_os = "linux")]
pub fn hyprland_pointer() -> Option<(f64, f64)> {
    let text = Hyprland::find()?.ask("j/cursorpos").ok()?;
    let at: Value = serde_json::from_str(&text).ok()?;
    Some((at["x"].as_f64()?, at["y"].as_f64()?))
}

/// Hyprland's monitors now; empty on any other desktop.
#[cfg(target_os = "linux")]
pub fn hyprland_outputs() -> Vec<crate::outputs::Output> {
    Hyprland::find()
        .and_then(|hyprland| hyprland.ask("j/monitors").ok())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|monitors| crate::outputs::parse_monitors(&monitors))
        .unwrap_or_default()
}

/// No Hyprland off Linux, so no monitors to list. The Mac port lists
/// displays here (Core Graphics).
#[cfg(not(target_os = "linux"))]
pub fn hyprland_outputs() -> Vec<crate::outputs::Output> {
    Vec::new()
}

/// The monitor with this name, or the focused one.
fn pick_monitor<'a>(monitors: &'a Value, name: Option<&str>) -> Option<&'a Value> {
    let monitors = monitors.as_array()?;
    name.and_then(|name| monitors.iter().find(|m| m["name"].as_str() == Some(name)))
        .or_else(|| {
            monitors
                .iter()
                .find(|m| m["focused"].as_bool() == Some(true))
        })
        .or_else(|| monitors.first())
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap_or(0.0)
}

/// Hyprland has said `fullscreen` as true or false, and later as a number
/// where 2 is full screen and 1 maximized.
fn is_fullscreen(value: &Value) -> bool {
    value.as_bool().unwrap_or(false) || value.as_i64() == Some(2)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn hyprland_full_screen(
    monitors: &Value,
    clients: &Value,
) -> Option<alwaysbot_audio::media::FullWindow> {
    let in_view: Vec<i64> = monitors
        .as_array()?
        .iter()
        .flat_map(|monitor| ["activeWorkspace", "specialWorkspace"].map(|key| &monitor[key]["id"]))
        .filter_map(Value::as_i64)
        .filter(|id| *id != 0)
        .collect();
    clients
        .as_array()?
        .iter()
        .find(|client| {
            is_fullscreen(&client["fullscreen"])
                && client["workspace"]["id"]
                    .as_i64()
                    .is_some_and(|id| in_view.contains(&id))
        })
        .map(|client| alwaysbot_audio::media::FullWindow {
            pid: client["pid"].as_u64().and_then(|pid| pid.try_into().ok()),
            class: client["class"].as_str().map(str::to_string),
        })
}

/// The same from Sway's tree, or a part of it.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn sway_full_screen(node: &Value) -> Option<alwaysbot_audio::media::FullWindow> {
    let window = node["pid"].is_i64()
        && node["visible"].as_bool() == Some(true)
        && node["fullscreen_mode"].as_i64().unwrap_or(0) > 0;
    if window {
        let class = [&node["app_id"], &node["window_properties"]["class"]]
            .into_iter()
            .find_map(Value::as_str);
        return Some(alwaysbot_audio::media::FullWindow {
            pid: node["pid"].as_u64().and_then(|pid| pid.try_into().ok()),
            class: class.map(str::to_string),
        });
    }
    ["nodes", "floating_nodes"]
        .into_iter()
        .filter_map(|key| node[key].as_array())
        .flatten()
        .find_map(sway_full_screen)
}

fn hyprland_sighting(monitor: &Value, clients: &Value, own_pid: i64) -> Sighting {
    let origin = (number(&monitor["x"]), number(&monitor["y"]));
    // The monitor's size is in device pixels; windows are in logical ones.
    let scale = monitor["scale"]
        .as_f64()
        .filter(|s| *s > 0.0)
        .unwrap_or(1.0);
    let turned = monitor["transform"].as_i64().unwrap_or(0) % 2 == 1;
    let (mut width, mut height) = (number(&monitor["width"]), number(&monitor["height"]));
    if turned {
        std::mem::swap(&mut width, &mut height);
    }
    let workspace = monitor["activeWorkspace"]["id"].as_i64();
    let special = monitor["specialWorkspace"]["id"]
        .as_i64()
        .filter(|id| *id != 0);
    let reserved = monitor["reserved"]
        .as_array()
        .map(|sides| sides.iter().map(number).collect::<Vec<_>>())
        .unwrap_or_default();

    let mut seen: Vec<(u8, i64, Window)> = Vec::new();
    let mut fullscreen = false;
    for client in clients.as_array().into_iter().flatten() {
        let on = client["workspace"]["id"].as_i64();
        let on_special = special.is_some() && on == special;
        if !(on == workspace || on_special)
            || client["mapped"].as_bool() == Some(false)
            || client["hidden"].as_bool() == Some(true)
            || skip_own(client["pid"].as_i64(), own_pid, client["title"].as_str())
        {
            continue;
        }
        if is_fullscreen(&client["fullscreen"]) {
            fullscreen = true;
        }
        let at = &client["at"];
        let size = &client["size"];
        let Some(id) = client["address"]
            .as_str()
            .and_then(|a| u64::from_str_radix(a.trim_start_matches("0x"), 16).ok())
        else {
            continue;
        };
        let rect = Rect::new(
            number(&at[0]) - origin.0,
            number(&at[1]) - origin.1,
            number(&size[0]),
            number(&size[1]),
        );
        // Tiled windows lie below floating ones, and among floating ones
        // the most recently focused is on top. A special workspace covers
        // the rest.
        let layer = match (on_special, client["floating"].as_bool() == Some(true)) {
            (true, _) => 2,
            (false, true) => 1,
            (false, false) => 0,
        };
        let recency = client["focusHistoryID"].as_i64().unwrap_or(0);
        seen.push((layer, recency, Window { id, rect }));
    }
    // Bottom to top: lower layer first, then the least recently focused.
    seen.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    Sighting {
        windows: seen.into_iter().map(|(_, _, window)| window).collect(),
        fullscreen,
        floor_margin: reserved.get(3).copied().unwrap_or(0.0),
        screen: Some((width / scale, height / scale)),
    }
}

// -------------------------------------------------------------------- Sway

/// Sway (and i3-compatible Wayland desktops) through the i3 IPC socket.
pub struct Sway {
    socket: PathBuf,
    own_pid: i64,
    output: Option<String>,
}

const I3_MAGIC: &[u8] = b"i3-ipc";
const I3_GET_TREE: u32 = 4;
const I3_RUN_COMMAND: u32 = 0;

impl Sway {
    pub fn find() -> Option<Self> {
        let socket = PathBuf::from(std::env::var_os("SWAYSOCK")?);
        socket.exists().then(|| Self {
            socket,
            own_pid: i64::from(std::process::id()),
            output: None,
        })
    }

    fn tree(&self) -> std::io::Result<Value> {
        self.send(I3_GET_TREE, "")
    }

    fn send(&self, kind: u32, payload: &str) -> std::io::Result<Value> {
        let mut stream = UnixStream::connect(&self.socket)?;
        stream.set_read_timeout(Some(Duration::from_millis(500)))?;
        let mut request = I3_MAGIC.to_vec();
        request.extend_from_slice(&(payload.len() as u32).to_ne_bytes());
        request.extend_from_slice(&kind.to_ne_bytes());
        request.extend_from_slice(payload.as_bytes());
        stream.write_all(&request)?;
        let mut header = [0u8; 14];
        stream.read_exact(&mut header)?;
        let length = u32::from_ne_bytes([header[6], header[7], header[8], header[9]]);
        let mut body = vec![0u8; length as usize];
        stream.read_exact(&mut body)?;
        serde_json::from_slice(&body).map_err(std::io::Error::other)
    }
}

impl Desk for Sway {
    fn look(&mut self) -> Option<Sighting> {
        let tree = self.tree().ok()?;
        let outputs: Vec<&Value> = tree["nodes"]
            .as_array()?
            .iter()
            .filter(|node| node["name"].as_str() != Some("__i3"))
            .collect();
        let output = self
            .output
            .as_deref()
            .and_then(|name| outputs.iter().find(|o| o["name"].as_str() == Some(name)))
            .or_else(|| outputs.iter().find(|o| contains_focus(o)))
            .or_else(|| outputs.first())
            .copied()?;
        if self.output.is_none() {
            self.output = output["name"].as_str().map(str::to_string);
        }
        Some(sway_sighting(output, self.own_pid))
    }

    fn name(&self) -> &'static str {
        "Sway"
    }
}

fn contains_focus(node: &Value) -> bool {
    node["focused"].as_bool() == Some(true)
        || ["nodes", "floating_nodes"].iter().any(|key| {
            node[*key]
                .as_array()
                .is_some_and(|children| children.iter().any(contains_focus))
        })
}

fn sway_sighting(output: &Value, own_pid: i64) -> Sighting {
    let origin = (number(&output["rect"]["x"]), number(&output["rect"]["y"]));
    let mut tiled = Vec::new();
    let mut floating = Vec::new();
    let mut fullscreen = false;
    for workspace in output["nodes"].as_array().into_iter().flatten() {
        collect_views(
            workspace,
            false,
            &mut tiled,
            &mut floating,
            &mut fullscreen,
            own_pid,
        );
    }
    let shift = |mut window: Window| {
        window.rect.x -= origin.0;
        window.rect.y -= origin.1;
        window
    };
    Sighting {
        windows: tiled.into_iter().chain(floating).map(shift).collect(),
        fullscreen,
        floor_margin: 0.0,
        screen: Some((
            number(&output["rect"]["width"]),
            number(&output["rect"]["height"]),
        )),
    }
}

fn collect_views(
    node: &Value,
    floating: bool,
    tiled_out: &mut Vec<Window>,
    floating_out: &mut Vec<Window>,
    fullscreen: &mut bool,
    own_pid: i64,
) {
    let is_view = node["pid"].is_i64() && node["nodes"].as_array().is_none_or(Vec::is_empty);
    if is_view {
        if node["visible"].as_bool() != Some(true)
            || skip_own(node["pid"].as_i64(), own_pid, node["name"].as_str())
        {
            return;
        }
        if node["fullscreen_mode"].as_i64().unwrap_or(0) > 0 {
            *fullscreen = true;
        }
        let rect = &node["rect"];
        // The title bar sits above the window's own area.
        let title = number(&node["deco_rect"]["height"]);
        let window = Window {
            id: node["id"].as_u64().unwrap_or(0),
            rect: Rect::new(
                number(&rect["x"]),
                number(&rect["y"]) - title,
                number(&rect["width"]),
                number(&rect["height"]) + title,
            ),
        };
        if floating {
            floating_out.push(window);
        } else {
            tiled_out.push(window);
        }
        return;
    }
    for child in node["nodes"].as_array().into_iter().flatten() {
        collect_views(
            child,
            floating,
            tiled_out,
            floating_out,
            fullscreen,
            own_pid,
        );
    }
    for child in node["floating_nodes"].as_array().into_iter().flatten() {
        collect_views(child, true, tiled_out, floating_out, fullscreen, own_pid);
    }
}

// ---------------------------------------------------------------- Pinning

/// How one of our windows can be kept in front of the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pinning {
    /// The toolkit's own "keep above" works (X11, Mac).
    OnTop,
    /// Hyprland pins it through its socket: in front, on every workspace.
    Hyprland,
    /// Sway makes it sticky through its socket: the same.
    Sway,
    /// Other Wayland desktops: an app cannot ask to stay in front.
    Unavailable,
}

/// How pinning works on this desktop.
pub fn pinning(on_wayland: bool) -> Pinning {
    if !on_wayland {
        return Pinning::OnTop;
    }
    if Hyprland::find().is_some() {
        Pinning::Hyprland
    } else if Sway::find().is_some() {
        Pinning::Sway
    } else {
        Pinning::Unavailable
    }
}

/// Pins (or unpins) our own window with this title on Hyprland or Sway.
pub fn pin_own_window(kind: Pinning, title: &str, on: bool) -> Result<(), String> {
    let own_pid = i64::from(std::process::id());
    match kind {
        Pinning::Hyprland => {
            let hyprland = Hyprland::find().ok_or("Hyprland did not answer.")?;
            let clients = hyprland.clients()?;
            let Some(requests) = hyprland_pin_requests(&clients, own_pid, title, on) else {
                return Err("Hyprland does not list the Info Sheet yet.".to_string());
            };
            requests
                .iter()
                .try_for_each(|request| hyprland.dispatch(request))
        }
        Pinning::Sway => {
            let sway = Sway::find().ok_or("Sway did not answer.")?;
            let answer = sway
                .send(I3_RUN_COMMAND, &sway_pin_command(own_pid, title, on))
                .map_err(|e| e.to_string())?;
            if answer[0]["success"].as_bool() == Some(true) {
                Ok(())
            } else {
                Err("Sway did not pin the sheet.".to_string())
            }
        }
        Pinning::OnTop | Pinning::Unavailable => Ok(()),
    }
}

/// Whether our own window with this title lies in a tile, as Hyprland or
/// Sway says; `None` on other desktops. A window they do not list yet lies
/// in none.
pub fn own_window_tiled(title: &str) -> Option<bool> {
    let own_pid = i64::from(std::process::id());
    if let Some(hyprland) = Hyprland::find() {
        let clients = hyprland.clients().unwrap_or_default();
        let client = hyprland_client(&clients, own_pid, title);
        return Some(client.is_some_and(|client| client["floating"].as_bool() == Some(false)));
    }
    let tree = Sway::find()?.tree().unwrap_or_default();
    Some(sway_tiled(&tree, own_pid, title, false).unwrap_or(false))
}

/// Puts our own window with this title into a tile on Hyprland or Sway.
pub fn tile_own_window(title: &str) -> Result<(), String> {
    let own_pid = i64::from(std::process::id());
    if let Some(hyprland) = Hyprland::find() {
        let clients = hyprland.clients()?;
        let requests = hyprland_client(&clients, own_pid, title)
            .and_then(hyprland_address)
            .map(hyprland_tile_request)
            .ok_or("Hyprland does not list the window.")?;
        return hyprland.dispatch(&requests);
    }
    let sway = Sway::find().ok_or("This desktop does not let apps tile a window.")?;
    let command = format!("{} floating disable", sway_criteria(own_pid, title));
    let answer = sway
        .send(I3_RUN_COMMAND, &command)
        .map_err(|e| e.to_string())?;
    if answer[0]["success"].as_bool() == Some(true) {
        Ok(())
    } else {
        Err("Sway did not tile the window.".to_string())
    }
}

fn hyprland_client<'a>(clients: &'a Value, own_pid: i64, title: &str) -> Option<&'a Value> {
    clients.as_array()?.iter().find(|client| {
        client["pid"].as_i64() == Some(own_pid) && client["title"].as_str() == Some(title)
    })
}

/// Only an address as Hyprland writes it goes into a request.
fn hyprland_address(client: &Value) -> Option<&str> {
    let address = client["address"].as_str()?;
    let digits = address.strip_prefix("0x")?;
    digits
        .chars()
        .all(|c| c.is_ascii_hexdigit())
        .then_some(address)
}

/// In the classic form and in the Lua one.
fn hyprland_tile_request(address: &str) -> [String; 2] {
    [
        format!("dispatch settiled address:{address}"),
        format!(
            r#"dispatch hl.dsp.window.float({{ action = "off", window = "address:{address}" }})"#
        ),
    ]
}

/// Whether our window with this title is among the tiled ones below `node`.
fn sway_tiled(node: &Value, own_pid: i64, title: &str, floating: bool) -> Option<bool> {
    if node["pid"].as_i64() == Some(own_pid) && node["name"].as_str() == Some(title) {
        return Some(!floating);
    }
    [("nodes", floating), ("floating_nodes", true)]
        .into_iter()
        .find_map(|(key, floating)| {
            let mut children = node[key].as_array().into_iter().flatten();
            children.find_map(|child| sway_tiled(child, own_pid, title, floating))
        })
}

/// What to ask Hyprland so our window with this title ends up pinned or
/// not: nothing when it already is, `None` when it is not listed. Its
/// `pin` toggles and works only on floating windows. Each request comes in
/// the classic form and in the Lua one.
fn hyprland_pin_requests(
    clients: &Value,
    own_pid: i64,
    title: &str,
    on: bool,
) -> Option<Vec<[String; 2]>> {
    let client = hyprland_client(clients, own_pid, title)?;
    let address = hyprland_address(client)?;
    let mut requests = Vec::new();
    if client["pinned"].as_bool().unwrap_or(false) == on {
        return Some(requests);
    }
    if on && !client["floating"].as_bool().unwrap_or(false) {
        requests.push([
            format!("dispatch setfloating address:{address}"),
            format!(
                r#"dispatch hl.dsp.window.float({{ action = "on", window = "address:{address}" }})"#
            ),
        ]);
    }
    let action = if on { "on" } else { "off" };
    requests.push([
        format!("dispatch pin address:{address}"),
        format!(
            r#"dispatch hl.dsp.window.pin({{ action = "{action}", window = "address:{address}" }})"#
        ),
    ]);
    Some(requests)
}

/// The Sway command that makes our window with this title sticky or not.
/// Sway keeps floating windows above tiled ones; sticky keeps it on every
/// workspace.
fn sway_pin_command(own_pid: i64, title: &str, on: bool) -> String {
    let state = if on { "enable" } else { "disable" };
    let window = sway_criteria(own_pid, title);
    format!("{window} floating enable, sticky {state}")
}

/// Names our window with this title in a Sway command.
fn sway_criteria(own_pid: i64, title: &str) -> String {
    let title: String = title
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ')
        .collect();
    format!("[pid={own_pid} title=\"^{title}$\"]")
}

// --------------------------------------------------------------------- X11

/// The part of the X screen the pet covers, in X's (physical) pixels, and
/// how many of those make a logical pixel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct X11Screen {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    /// The screen's size in logical pixels (points on a Mac).
    pub width: f64,
    pub height: f64,
    /// Room at the bottom the desktop keeps for itself, in logical pixels,
    /// such as the Dock or taskbar. X11 asks its window manager instead.
    pub floor_margin: f64,
}

pub struct X11 {
    connection: x11rb::rust_connection::RustConnection,
    root: u32,
    screen: X11Screen,
    atoms: Atoms,
    own_pid: u32,
}

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_CLIENT_LIST_STACKING,
        _NET_CURRENT_DESKTOP,
        _NET_WM_DESKTOP,
        _NET_WM_STATE,
        _NET_WM_STATE_HIDDEN,
        _NET_WM_STATE_FULLSCREEN,
        _NET_FRAME_EXTENTS,
        _NET_WM_PID,
        _NET_WM_NAME,
        UTF8_STRING,
    }
}

impl X11 {
    pub fn connect(screen: X11Screen) -> Option<Self> {
        use x11rb::connection::Connection;
        let (connection, number) = x11rb::connect(None).ok()?;
        let root = connection.setup().roots.get(number)?.root;
        let atoms = Atoms::new(&connection).ok()?.reply().ok()?;
        Some(Self {
            connection,
            root,
            screen,
            atoms,
            own_pid: std::process::id(),
        })
    }

    fn numbers(&self, window: u32, property: u32) -> Vec<u32> {
        use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};
        self.connection
            .get_property(false, window, property, AtomEnum::ANY, 0, 1024)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .and_then(|reply| reply.value32().map(Iterator::collect))
            .unwrap_or_default()
    }

    /// The window's title, as the program set it.
    fn title(&self, window: u32) -> Option<String> {
        use x11rb::protocol::xproto::ConnectionExt;
        let reply = self
            .connection
            .get_property(
                false,
                window,
                self.atoms._NET_WM_NAME,
                self.atoms.UTF8_STRING,
                0,
                1024,
            )
            .ok()?
            .reply()
            .ok()?;
        String::from_utf8(reply.value).ok()
    }

    fn frame(&self, window: u32) -> Option<Rect> {
        use x11rb::protocol::xproto::{ConnectionExt, MapState};
        let attributes = self
            .connection
            .get_window_attributes(window)
            .ok()?
            .reply()
            .ok()?;
        if attributes.map_state != MapState::VIEWABLE {
            return None;
        }
        let geometry = self.connection.get_geometry(window).ok()?.reply().ok()?;
        let place = self
            .connection
            .translate_coordinates(window, self.root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        // Left, right, top, bottom: the window manager's frame around it.
        let extents = self.numbers(window, self.atoms._NET_FRAME_EXTENTS);
        let extent = |index: usize| f64::from(extents.get(index).copied().unwrap_or(0));
        let scale = self.screen.scale;
        Some(Rect::new(
            (f64::from(place.dst_x) - extent(0) - self.screen.x) / scale,
            (f64::from(place.dst_y) - extent(2) - self.screen.y) / scale,
            (f64::from(geometry.width) + extent(0) + extent(1)) / scale,
            (f64::from(geometry.height) + extent(2) + extent(3)) / scale,
        ))
    }
}

impl Desk for X11 {
    fn look(&mut self) -> Option<Sighting> {
        let stack = self.numbers(self.root, self.atoms._NET_CLIENT_LIST_STACKING);
        let desktop = self
            .numbers(self.root, self.atoms._NET_CURRENT_DESKTOP)
            .first()
            .copied();
        let mut sighting = Sighting::default();
        for window in stack {
            let pid = self
                .numbers(window, self.atoms._NET_WM_PID)
                .first()
                .copied();
            if pid == Some(self.own_pid) {
                let title = self.title(window);
                if skip_own(
                    Some(i64::from(self.own_pid)),
                    i64::from(self.own_pid),
                    title.as_deref(),
                ) {
                    continue;
                }
            }
            let on = self
                .numbers(window, self.atoms._NET_WM_DESKTOP)
                .first()
                .copied();
            if desktop.is_some() && on.is_some() && on != desktop && on != Some(u32::MAX) {
                continue;
            }
            let state = self.numbers(window, self.atoms._NET_WM_STATE);
            if state.contains(&self.atoms._NET_WM_STATE_HIDDEN) {
                continue;
            }
            if state.contains(&self.atoms._NET_WM_STATE_FULLSCREEN) {
                sighting.fullscreen = true;
            }
            if let Some(rect) = self.frame(window) {
                sighting.windows.push(Window {
                    id: u64::from(window),
                    rect,
                });
            }
        }
        Some(sighting)
    }

    fn name(&self) -> &'static str {
        "X11"
    }

    fn pointer(&mut self) -> Option<(f64, f64)> {
        use x11rb::protocol::xproto::ConnectionExt;
        let at = self
            .connection
            .query_pointer(self.root)
            .ok()?
            .reply()
            .ok()?;
        let scale = self.screen.scale;
        Some((
            (f64::from(at.root_x) - self.screen.x) / scale,
            (f64::from(at.root_y) - self.screen.y) / scale,
        ))
    }
}

// ------------------------------------------------------------------- macOS

/// A Mac: Core Graphics lists the windows on every screen, frontmost
/// first, in points from the main screen's top left corner.
#[cfg(target_os = "macos")]
pub struct Mac {
    /// Where the pet's screen is, in points.
    left: f64,
    top: f64,
    /// The screen's size, in points.
    width: f64,
    height: f64,
    /// The Dock's room at the bottom.
    floor_margin: f64,
}

#[cfg(target_os = "macos")]
impl Mac {
    pub fn new(screen: X11Screen) -> Self {
        Self {
            left: screen.x / screen.scale,
            top: screen.y / screen.scale,
            width: screen.width,
            height: screen.height,
            floor_margin: screen.floor_margin,
        }
    }
}

#[cfg(target_os = "macos")]
impl Desk for Mac {
    fn look(&mut self) -> Option<Sighting> {
        let found = alwaysbot_layer::macos::windows()
            .into_iter()
            .map(|w| MacWindow {
                id: w.id,
                layer: w.layer,
                alpha: w.alpha,
                rect: Rect::new(w.x, w.y, w.width, w.height),
            })
            .collect::<Vec<_>>();
        let screen = Rect::new(self.left, self.top, self.width, self.height);
        let mut sighting = mac_sighting(&found, screen);
        sighting.floor_margin = self.floor_margin;
        Some(sighting)
    }

    fn name(&self) -> &'static str {
        "macOS"
    }

    fn pointer(&mut self) -> Option<(f64, f64)> {
        let (x, y) = alwaysbot_layer::macos::pointer()?;
        Some((x - self.left, y - self.top))
    }
}

/// One entry of the Mac's window list, in points on the whole desktop.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq)]
struct MacWindow {
    id: u64,
    layer: i64,
    alpha: f64,
    rect: Rect,
}

/// The menu bar's layer in Core Graphics' window list.
const MAC_MENU_BAR_LAYER: i64 = 24;

/// Room at the top of a Mac's screen that a full-screen window may leave
/// free: below the camera housing of a notched screen, full-screen apps
/// start under the menu bar's strip by default.
const MAC_TOP_INSET: f64 = 50.0;

/// The ordinary windows (layer 0, visible) moved to the pet's screen and
/// ordered from the bottom of the stack to the top. The window list comes
/// frontmost first. Our own ordinary windows, such as the Info Sheet, count
/// like anyone's; the pet and the face float above layer 0, so they are
/// never in it.
///
/// `screen` is the pet's screen in points on the whole desktop. A Mac says
/// nothing about full screen in its window list, but a full-screen app has
/// a Space of its own, where its window fills the screen and the menu bar
/// is hidden until the pointer reaches the top. Such a window counts as
/// full screen, and the pet keeps out of sight as it does on Linux.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn mac_sighting(found: &[MacWindow], screen: Rect) -> Sighting {
    let mut sighting = Sighting::default();
    let menu_bar_shows = found.iter().any(|window| {
        window.layer == MAC_MENU_BAR_LAYER
            && window.alpha > 0.0
            && on_mac_screen(&window.rect, &screen)
            && window.rect.y + window.rect.height > screen.y + 1.0
    });
    for window in found.iter().rev() {
        if window.layer != 0 || window.alpha <= 0.0 {
            continue;
        }
        if window.rect.width < 2.0 || window.rect.height < 2.0 {
            continue;
        }
        if fills_mac_screen(&window.rect, &screen, menu_bar_shows) {
            sighting.fullscreen = true;
        }
        sighting.windows.push(Window {
            id: window.id,
            rect: Rect::new(
                window.rect.x - screen.x,
                window.rect.y - screen.y,
                window.rect.width,
                window.rect.height,
            ),
        });
    }
    sighting
}

/// Whether a window's top left corner is on the screen.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn on_mac_screen(rect: &Rect, screen: &Rect) -> bool {
    rect.x >= screen.x - 1.0
        && rect.x < screen.x + screen.width
        && rect.y >= screen.y - 1.0
        && rect.y < screen.y + screen.height
}

/// Whether a window covers the screen as a full-screen app does: side to
/// side and down to the bottom edge, from the very top, or from just under
/// the camera housing while no menu bar shows. A window zoomed to fill the
/// screen leaves the menu bar showing above it, or the Dock below it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn fills_mac_screen(rect: &Rect, screen: &Rect, menu_bar_shows: bool) -> bool {
    if screen.width <= 0.0 || screen.height <= 0.0 {
        return false;
    }
    let near = |a: f64, b: f64| (a - b).abs() <= 1.0;
    let sides = near(rect.x, screen.x) && near(rect.x + rect.width, screen.x + screen.width);
    let bottom = rect.y + rect.height >= screen.y + screen.height - 1.0;
    let from_top = rect.y <= screen.y + 1.0;
    let under_housing = !menu_bar_shows && rect.y <= screen.y + MAC_TOP_INSET;
    sides && bottom && rect.y >= screen.y - 1.0 && (from_top || under_housing)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITORS: &str = r#"[
      {"id":0,"name":"DP-1","x":0,"y":0,"width":2560,"height":1440,"scale":1.0,
       "focused":false,"activeWorkspace":{"id":1,"name":"1"},
       "specialWorkspace":{"id":0,"name":""},"reserved":[0,0,0,0]},
      {"id":1,"name":"HDMI-A-1","x":2560,"y":0,"width":1920,"height":1080,"scale":1.0,
       "focused":true,"activeWorkspace":{"id":4,"name":"4"},
       "specialWorkspace":{"id":0,"name":""},"reserved":[0,32,0,40]}
    ]"#;

    const CLIENTS: &str = r#"[
      {"address":"0x55d0a1","mapped":true,"hidden":false,"at":[2570,42],"size":[940,1018],
       "workspace":{"id":4,"name":"4"},"floating":false,"pid":100,"fullscreen":0,
       "focusHistoryID":1},
      {"address":"0x55d0a2","mapped":true,"hidden":false,"at":[3520,42],"size":[950,1018],
       "workspace":{"id":4,"name":"4"},"floating":false,"pid":101,"fullscreen":0,
       "focusHistoryID":0},
      {"address":"0x55d0a3","mapped":true,"hidden":false,"at":[2900,300],"size":[600,400],
       "workspace":{"id":4,"name":"4"},"floating":true,"pid":102,"fullscreen":0,
       "focusHistoryID":3},
      {"address":"0x55d0a4","mapped":true,"hidden":false,"at":[100,100],"size":[600,400],
       "workspace":{"id":1,"name":"1"},"floating":false,"pid":103,"fullscreen":2,
       "focusHistoryID":2},
      {"address":"0x55d0a5","mapped":true,"hidden":false,"at":[2600,100],"size":[200,200],
       "workspace":{"id":4,"name":"4"},"floating":true,"pid":4242,"fullscreen":0,
       "focusHistoryID":4}
    ]"#;

    #[test]
    fn mac_windows_from_the_bottom_up_without_panels_or_the_pet() {
        let window = |id, layer, alpha, x| MacWindow {
            id,
            layer,
            alpha,
            rect: Rect::new(x, 100.0, 400.0, 300.0),
        };
        // Frontmost first, as Core Graphics lists them.
        let found = [
            window(1, 25, 1.0, 0.0),   // the pet, above the Dock
            window(2, 24, 1.0, 0.0),   // the menu bar
            window(6, 0, 1.0, 1550.0), // our Info Sheet
            window(3, 0, 1.0, 1600.0), // a terminal
            window(4, 0, 0.0, 10.0),   // invisible
            window(5, 0, 1.0, 1700.0), // an editor, behind the terminal
        ];
        let sighting = mac_sighting(&found, Rect::new(1440.0, 0.0, 1512.0, 982.0));
        let ids: Vec<u64> = sighting.windows.iter().map(|w| w.id).collect();
        assert_eq!(ids, vec![5, 3, 6]);
        assert_eq!(
            sighting.windows[1].rect,
            Rect::new(160.0, 100.0, 400.0, 300.0)
        );
    }

    #[test]
    fn mac_full_screen_app_hides_the_pet_but_a_zoomed_window_does_not() {
        // The pet's screen: a 1512 x 982 point laptop screen to the right of
        // the main one.
        let screen = Rect::new(1440.0, 0.0, 1512.0, 982.0);
        let window = |id, layer, x, y, width, height| MacWindow {
            id,
            layer,
            alpha: 1.0,
            rect: Rect::new(x, y, width, height),
        };
        let menu_bar = window(9, 24, 1440.0, 0.0, 1512.0, 38.0);
        let full = |found: &[MacWindow]| mac_sighting(found, screen).fullscreen;

        // Full screen over the whole screen, in its own Space.
        assert!(full(&[window(1, 0, 1440.0, 0.0, 1512.0, 982.0)]));
        // Full screen below a notched screen's camera housing.
        assert!(full(&[window(1, 0, 1440.0, 38.0, 1512.0, 944.0)]));
        // Zoomed under a showing menu bar, with the Dock hidden.
        assert!(!full(&[
            menu_bar.clone(),
            window(1, 0, 1440.0, 38.0, 1512.0, 944.0)
        ]));
        // Zoomed above the Dock.
        assert!(!full(&[
            menu_bar.clone(),
            window(1, 0, 1440.0, 38.0, 1512.0, 880.0)
        ]));
        // An ordinary window.
        assert!(!full(&[
            menu_bar,
            window(1, 0, 1600.0, 200.0, 800.0, 600.0)
        ]));
        // Full screen on the other screen leaves this one alone.
        assert!(!full(&[window(1, 0, 0.0, 0.0, 1440.0, 900.0)]));
    }

    #[test]
    fn hyprland_windows_on_the_focused_monitor_in_stacking_order() {
        let monitors: Value = serde_json::from_str(MONITORS).unwrap();
        let clients: Value = serde_json::from_str(CLIENTS).unwrap();
        let monitor = pick_monitor(&monitors, None).unwrap();
        assert_eq!(monitor["name"], "HDMI-A-1");
        let sighting = hyprland_sighting(monitor, &clients, 4242);
        let ids: Vec<u64> = sighting.windows.iter().map(|w| w.id).collect();
        // Tiled (older focus first), then floating; the other workspace's
        // full-screen window and our own window are left out.
        assert_eq!(ids, vec![0x55d0a1, 0x55d0a2, 0x55d0a3]);
        assert_eq!(
            sighting.windows[0].rect,
            Rect::new(10.0, 42.0, 940.0, 1018.0)
        );
        assert!(!sighting.fullscreen);
        assert_eq!(sighting.floor_margin, 40.0);
        assert_eq!(sighting.screen, Some((1920.0, 1080.0)));
    }

    #[test]
    fn hyprland_full_screen_in_either_form() {
        assert!(is_fullscreen(&Value::Bool(true)));
        assert!(is_fullscreen(&serde_json::json!(2)));
        assert!(!is_fullscreen(&serde_json::json!(1)));
        let monitors: Value = serde_json::from_str(MONITORS).unwrap();
        let clients: Value = serde_json::from_str(CLIENTS).unwrap();
        let first = pick_monitor(&monitors, Some("DP-1")).unwrap();
        assert!(hyprland_sighting(first, &clients, 1).fullscreen);
    }

    #[test]
    fn sway_views_that_show_with_floating_ones_on_top() {
        let output: Value = serde_json::json!({
            "name": "DP-1", "rect": {"x": 1920, "y": 0, "width": 1920, "height": 1080},
            "nodes": [{
                "type": "workspace", "name": "1",
                "nodes": [
                    {"id": 10, "pid": 1, "visible": true, "nodes": [], "fullscreen_mode": 0,
                     "rect": {"x": 1920, "y": 30, "width": 960, "height": 1050},
                     "deco_rect": {"height": 0}},
                    {"id": 11, "pid": 2, "visible": false, "nodes": [], "fullscreen_mode": 0,
                     "rect": {"x": 2880, "y": 30, "width": 960, "height": 1050},
                     "deco_rect": {"height": 0}}
                ],
                "floating_nodes": [
                    {"id": 12, "pid": 3, "visible": true, "nodes": [], "fullscreen_mode": 0,
                     "rect": {"x": 2200, "y": 300, "width": 500, "height": 400},
                     "deco_rect": {"height": 24}},
                    {"id": 13, "pid": 99, "visible": true, "nodes": [], "fullscreen_mode": 0,
                     "rect": {"x": 2200, "y": 300, "width": 500, "height": 400},
                     "deco_rect": {"height": 24}}
                ]
            }]
        });
        let sighting = sway_sighting(&output, 99);
        assert_eq!(
            sighting.windows,
            vec![
                Window {
                    id: 10,
                    rect: Rect::new(0.0, 30.0, 960.0, 1050.0)
                },
                Window {
                    id: 12,
                    rect: Rect::new(280.0, 276.0, 500.0, 424.0)
                },
            ]
        );
        assert!(!sighting.fullscreen);
    }

    #[cfg(unix)]
    #[test]
    fn a_hyprland_socket_that_answers() {
        use std::os::unix::net::UnixListener;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(".socket.sock");
        let listener = UnixListener::bind(&path).unwrap();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten().take(3) {
                let mut request = [0u8; 64];
                let read = stream.read(&mut request).unwrap();
                let answer = match &request[..read] {
                    b"j/monitors" => MONITORS,
                    b"j/cursorpos" => r#"{"x": 2500, "y": 300}"#,
                    _ => CLIENTS,
                };
                stream.write_all(answer.as_bytes()).unwrap();
            }
        });
        let mut desk = Hyprland {
            socket: path,
            own_pid: 4242,
            monitor: None,
            origin: None,
            outputs: Vec::new(),
        };
        // Where the pointer is needs the monitor's corner from a look.
        assert_eq!(desk.pointer(), None);
        let sighting = desk.look().unwrap();
        assert_eq!(sighting.windows.len(), 3);
        assert_eq!(desk.monitor.as_deref(), Some("HDMI-A-1"));
        assert!(desk
            .outputs()
            .iter()
            .any(|o| o.name == "HDMI-A-1" && o.focused));
        let origin = desk.origin.unwrap();
        assert_eq!(desk.pointer(), Some((2500.0 - origin.0, 300.0 - origin.1)));
    }

    #[test]
    fn our_info_sheet_covers_the_terminal_below_it() {
        // A terminal split in two (its lower pane's top is a window top
        // halfway down), our Info Sheet floating over its left part, and
        // the pet's own window, which never counts.
        let clients: Value = serde_json::json!([
          {"address":"0x1","mapped":true,"hidden":false,"at":[2560,500],"size":[1920,580],
           "workspace":{"id":4},"floating":false,"pid":100,"fullscreen":0,
           "focusHistoryID":1,"title":"terminal"},
          {"address":"0x2","mapped":true,"hidden":false,"at":[2560,0],"size":[600,1080],
           "workspace":{"id":4},"floating":true,"pid":4242,"fullscreen":0,
           "focusHistoryID":0,"title":"Info Sheet"},
          {"address":"0x3","mapped":true,"hidden":false,"at":[2700,600],"size":[320,200],
           "workspace":{"id":4},"floating":true,"pid":4242,"fullscreen":0,
           "focusHistoryID":2,"title":"Gopher"}
        ]);
        let monitors: Value = serde_json::from_str(MONITORS).unwrap();
        let monitor = pick_monitor(&monitors, None).unwrap();
        let sighting = hyprland_sighting(monitor, &clients, 4242);
        let ids: Vec<u64> = sighting.windows.iter().map(|w| w.id).collect();
        assert_eq!(ids, vec![0x1, 0x2]);

        let scene = alwaysbot_core::roam::Scene {
            width: 1920.0,
            height: 1080.0,
            floor_margin: 40.0,
            windows: sighting.windows,
            fullscreen: false,
            sees_windows: true,
        };
        let pet = alwaysbot_core::roam::Size {
            width: 80.0,
            height: 100.0,
        };
        let terminal: Vec<_> = scene
            .ledges(pet)
            .into_iter()
            .filter(|ledge| ledge.window == Some(0x1))
            .collect();
        // Only the part of the terminal's top that the sheet leaves bare.
        assert_eq!(terminal.len(), 1);
        assert_eq!((terminal[0].from, terminal[0].to), (600.0, 1920.0));
    }

    #[test]
    fn sway_counts_our_ordinary_windows_but_not_the_pet() {
        let view = |id: u64, pid: i64, name: &str| {
            serde_json::json!({"id": id, "pid": pid, "visible": true, "nodes": [],
                "fullscreen_mode": 0, "name": name,
                "rect": {"x": 0, "y": 100, "width": 400, "height": 300},
                "deco_rect": {"height": 0}})
        };
        let output: Value = serde_json::json!({
            "rect": {"x": 0, "y": 0, "width": 1920, "height": 1080},
            "nodes": [{"nodes": [view(1, 5, "foot")], "floating_nodes": [
                view(2, 99, "AlwaysBot settings"),
                view(3, 99, "Gopher"),
                view(4, 99, "What AlwaysBot did and knows"),
            ]}]
        });
        let ids: Vec<u64> = sway_sighting(&output, 99)
            .windows
            .iter()
            .map(|w| w.id)
            .collect();
        assert_eq!(ids, vec![1, 2, 4]);
    }

    #[test]
    fn solid_titles_match_the_windows_we_open() {
        // The titles are set where each window is built; a renamed window
        // would quietly stop covering what is below it.
        let sources = [
            include_str!("sheet.rs"),
            include_str!("main.rs"),
            include_str!("trust.rs"),
            include_str!("canvas.rs"),
        ]
        .concat();
        for title in SOLID_TITLES {
            assert!(
                sources.contains(&format!(".title(\"{title}\")")),
                "no window is opened with the title {title:?}"
            );
        }
    }

    #[test]
    fn hyprland_pins_our_sheet_once() {
        let clients: Value = serde_json::from_str(
            r#"[
                {"pid": 7, "title": "Info Sheet", "address": "0x5a1", "floating": true, "pinned": false},
                {"pid": 9, "title": "Info Sheet", "address": "0x77", "floating": true, "pinned": false}
            ]"#,
        )
        .unwrap();
        assert_eq!(
            hyprland_pin_requests(&clients, 7, "Info Sheet", true),
            Some(vec![[
                "dispatch pin address:0x5a1".to_string(),
                r#"dispatch hl.dsp.window.pin({ action = "on", window = "address:0x5a1" })"#
                    .to_string()
            ]])
        );
        // Already unpinned: nothing to toggle.
        assert_eq!(
            hyprland_pin_requests(&clients, 7, "Info Sheet", false),
            Some(vec![])
        );
        // Somebody else's window of the same name is never touched.
        assert_eq!(hyprland_pin_requests(&clients, 8, "Info Sheet", true), None);
        let tiled: Value = serde_json::from_str(
            r#"[{"pid": 7, "title": "Info Sheet", "address": "0xab", "floating": false, "pinned": false}]"#,
        )
        .unwrap();
        assert_eq!(
            hyprland_pin_requests(&tiled, 7, "Info Sheet", true),
            Some(vec![
                [
                    "dispatch setfloating address:0xab".to_string(),
                    r#"dispatch hl.dsp.window.float({ action = "on", window = "address:0xab" })"#
                        .to_string()
                ],
                [
                    "dispatch pin address:0xab".to_string(),
                    r#"dispatch hl.dsp.window.pin({ action = "on", window = "address:0xab" })"#
                        .to_string()
                ]
            ])
        );
        let odd: Value = serde_json::from_str(
            r#"[{"pid": 7, "title": "Info Sheet", "address": "0x1;dispatch exit", "pinned": false}]"#,
        )
        .unwrap();
        assert_eq!(hyprland_pin_requests(&odd, 7, "Info Sheet", true), None);
    }

    #[test]
    fn our_window_is_found_in_a_tile_or_out_of_it() {
        let tree = serde_json::json!({"nodes": [{
            "nodes": [
                {"pid": 9, "name": "AlwaysBot canvas"},
                {"nodes": [{"pid": 7, "name": "AlwaysBot canvas"}]},
            ],
            "floating_nodes": [{"nodes": [{"pid": 7, "name": "Info Sheet"}]}],
        }]});
        assert_eq!(sway_tiled(&tree, 7, "AlwaysBot canvas", false), Some(true));
        assert_eq!(sway_tiled(&tree, 7, "Info Sheet", false), Some(false));
        assert_eq!(sway_tiled(&tree, 8, "Info Sheet", false), None);
        let request = hyprland_tile_request("0xab");
        assert_eq!(request[0], "dispatch settiled address:0xab");
        let odd = serde_json::json!({"address": "0x1;dispatch exit"});
        assert_eq!(hyprland_address(&odd), None);
    }

    #[test]
    fn sway_makes_our_sheet_sticky() {
        assert_eq!(
            sway_pin_command(7, "Info Sheet", true),
            r#"[pid=7 title="^Info Sheet$"] floating enable, sticky enable"#
        );
        assert_eq!(
            sway_pin_command(7, "Info\"] exit; [Sheet", false),
            r#"[pid=7 title="^Info exit Sheet$"] floating enable, sticky disable"#
        );
    }

    #[test]
    fn it_says_whose_window_fills_the_screen() {
        let monitors = serde_json::json!([
            {"activeWorkspace": {"id": 4}, "specialWorkspace": {"id": 0}}
        ]);
        let client = |workspace: i64, mode: i64| {
            serde_json::json!([{"workspace": {"id": workspace}, "fullscreen": mode,
                "pid": 31, "class": "oddplayer"}])
        };
        let found = hyprland_full_screen(&monitors, &client(4, 2)).unwrap();
        assert_eq!(
            (found.pid, found.class.as_deref()),
            (Some(31), Some("oddplayer"))
        );
        // Maximized is not full screen, and another workspace is not in view.
        assert_eq!(hyprland_full_screen(&monitors, &client(4, 1)), None);
        assert_eq!(hyprland_full_screen(&monitors, &client(1, 2)), None);

        let tree = |visible: bool| {
            serde_json::json!({"nodes": [{"nodes": [{"pid": 9, "visible": visible,
                "fullscreen_mode": 1, "app_id": null, "nodes": [],
                "window_properties": {"class": "Oddplayer"}}]}]})
        };
        let found = sway_full_screen(&tree(true)).unwrap();
        assert_eq!(
            (found.pid, found.class.as_deref()),
            (Some(9), Some("Oddplayer"))
        );
        assert_eq!(sway_full_screen(&tree(false)), None);
    }
}
