//! AlwaysBot's face as a small window that floats on the desktop and opens
//! into a chat.

// No console window behind the app on Windows, except in debug builds
// started from a terminal.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(test)]
#[path = "../../test-support/program.rs"]
mod test_program;

mod agenda;
mod agent_calls;
mod brief;
mod canvas;
mod clipboard;
mod control;
mod desk;
mod dropped;
mod engine;
mod face_size;
mod home;
mod icon;
mod idle;
mod mictest;
mod native;
mod notices;
mod outputs;
mod peek;
mod pet;
mod pictures;
mod restart;
mod screen;
mod selection;
mod services;
mod settings;
mod setup;
mod sheet;
mod store;
mod symbiont_run;
mod theme;
mod trust;
mod updates;
mod voicehint;
mod voicenews;
mod voicepreview;
mod voicesetup;
mod watches;

use alwaysbot_core::autostart::Compositor;
use alwaysbot_core::instance;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::Config;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowSizeConstraints,
};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

use crate::control::{Invocation, Signal};
use crate::engine::{Command, Update};
use crate::pet::{Input, PetLink};
use crate::settings::{Choices, Settings};
use alwaysbot_core::hours::{self, Hours};
use alwaysbot_core::roam::{Extras, Liveliness};

use crate::face_size::FaceSize;

/// The way to the engine.
struct Link(UnboundedSender<Command>);

impl Link {
    fn tell(&self, command: Command) {
        // A closed channel means the app is shutting down.
        let _ = self.0.send(command);
    }
}

#[tauri::command]
fn send(link: State<'_, Link>, text: String) {
    link.tell(Command::Send(text));
}

/// The chat commands, for the suggestion list that opens on "/".
#[tauri::command]
fn chat_commands() -> Vec<alwaysbot_core::commands::CommandInfo> {
    alwaysbot_core::commands::COMMANDS.to_vec()
}

#[tauri::command]
fn answer(link: State<'_, Link>, id: String, allow: bool, always: Option<bool>) {
    link.tell(Command::Answer {
        id,
        allow,
        always: always.unwrap_or(false),
    });
}

/// The user's answer to a coding agent's question; none puts it away.
#[tauri::command]
fn answer_agent(link: State<'_, Link>, id: String, text: Option<String>) {
    link.tell(Command::AnswerAgent { id, text });
}

/// A tool the user answered "always" or "never" for.
#[derive(serde::Serialize)]
struct StandingAnswer {
    tool: String,
    allow: bool,
}

#[tauri::command]
fn standing_answers() -> Result<Vec<StandingAnswer>, String> {
    let paths = Paths::discover().map_err(|e| e.to_string())?;
    let standing = alwaysbot_core::approval::Standing::load(&paths.standing_answers());
    Ok(standing
        .tools
        .into_iter()
        .map(|(tool, allow)| StandingAnswer { tool, allow })
        .collect())
}

/// Forgets "always" or "never" for a tool: it is asked about again.
#[tauri::command]
fn forget_standing(tool: String) -> Result<(), String> {
    let paths = Paths::discover().map_err(|e| e.to_string())?;
    let path = paths.standing_answers();
    let mut standing = alwaysbot_core::approval::Standing::load(&path);
    if standing.forget(&tool) {
        standing.save(&path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// A button under the "now playing" line: previous, play/pause or next,
/// sent to the player that shows there.
#[tauri::command]
async fn music_button(button: String) -> Result<(), String> {
    let button =
        alwaysbot_audio::player::Control::parse(&button).ok_or("there is no such button")?;
    let bus = engine::PLAYER_BUS
        .lock()
        .ok()
        .and_then(|bus| bus.clone())
        .ok_or("no music player is showing")?;
    tauri::async_runtime::spawn_blocking(move || alwaysbot_audio::player::control(&bus, button))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn cancel(link: State<'_, Link>) {
    link.tell(Command::Cancel);
}

#[tauri::command]
fn talk(link: State<'_, Link>) {
    link.tell(Command::Talk);
}

#[tauri::command]
fn toggle_mute(link: State<'_, Link>) {
    link.tell(Command::ToggleMute);
}

#[tauri::command]
fn toggle_dnd(link: State<'_, Link>) {
    link.tell(Command::ToggleDnd);
}

#[tauri::command]
fn touch(link: State<'_, Link>) {
    link.tell(Command::Touch);
}

#[tauri::command]
fn composing(link: State<'_, Link>, on: bool) {
    link.tell(Command::Composing(on));
}

/// Something was dropped on the pet or the face. Only what was dropped
/// arrives here, read by the page: a file's name and text, some text, or a
/// link. Refused when it is not something the bot can hold.
#[tauri::command]
fn caught(
    link: State<'_, Link>,
    kind: String,
    name: Option<String>,
    text: String,
) -> Result<(), String> {
    use alwaysbot_core::handed::{Handed, Kind};
    let kind = match kind.as_str() {
        "file" => Kind::File {
            name: name.unwrap_or_default(),
        },
        "link" => Kind::Link,
        _ => Kind::Text,
    };
    let item = Handed::new(kind, &text).map_err(|e| e.to_string())?;
    link.tell(Command::Catch(item));
    Ok(())
}

/// A dropped file the page could not read as text, such as a PDF: its
/// bytes in the body and its name, URL-encoded, in `x-file-name`.
#[tauri::command]
async fn caught_bytes(
    link: State<'_, Link>,
    request: tauri::ipc::Request<'_>,
) -> Result<(), String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("no file came with it".to_string());
    };
    let name = request
        .headers()
        .get("x-file-name")
        .and_then(|name| name.to_str().ok())
        .and_then(|name| dropped::path_of(&format!("file:///{name}")).ok())
        .and_then(|path| path.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "the file".to_string());
    let bytes = bytes.clone();
    let reading = name.clone();
    let text = tauri::async_runtime::spawn_blocking(move || dropped::text_of(&reading, &bytes))
        .await
        .map_err(|e| e.to_string())??;
    catch_file(&link, name, &text)
}

/// A dropped file the desktop gave only as a `file://` address.
#[tauri::command]
async fn caught_path(link: State<'_, Link>, uri: String) -> Result<(), String> {
    let (name, text) = tauri::async_runtime::spawn_blocking(move || dropped::read_uri(&uri))
        .await
        .map_err(|e| e.to_string())??;
    catch_file(&link, name, &text)
}

fn catch_file(link: &Link, name: String, text: &str) -> Result<(), String> {
    use alwaysbot_core::handed::{Handed, Kind};
    let item = Handed::new(Kind::File { name }, text).map_err(|e| e.to_string())?;
    link.tell(Command::Catch(item));
    Ok(())
}

/// What to do with the thing the bot holds: `summarize`, `save` or
/// `remember`.
#[tauri::command]
fn choose(link: State<'_, Link>, id: String) {
    link.tell(Command::Choose(id));
}

/// Put down what the bot holds.
#[tauri::command]
fn let_go(link: State<'_, Link>) {
    link.tell(Command::LetGo);
}

/// Open the envelope the bot carries.
#[tauri::command]
fn open_envelope(id: String, link: State<'_, Link>) {
    link.tell(Command::Open(id));
}

#[tauri::command]
fn refresh(link: State<'_, Link>) {
    link.tell(Command::Refresh);
}

/// Gives the window exactly this size. The smallest and largest size it may
/// have are both set to it: that is what keeps the window from being
/// stretched, and what makes tiling desktops let it float. (A window that is
/// merely marked as not resizable ignores every later change of size.)
fn fix_size(window: &WebviewWindow, (width, height): (f64, f64)) -> tauri::Result<()> {
    let side = |length: f64| Some(tauri::LogicalUnit::new(length).into());
    window.set_size_constraints(WindowSizeConstraints {
        min_width: side(width),
        min_height: side(height),
        max_width: side(width),
        max_height: side(height),
    })?;
    window.set_size(LogicalSize::new(width, height))
}

/// The face window as it is now: the sizes the user chose, whether the chat
/// is open, the parts of the page that take clicks, and whether its size is
/// being dragged.
#[derive(Default)]
struct FaceWindowState {
    size: FaceSize,
    expanded: bool,
    areas: Vec<Area>,
    dragging: bool,
}

struct FaceWindow(std::sync::Mutex<FaceWindowState>);

impl FaceWindow {
    fn with<T>(&self, change: impl FnOnce(&mut FaceWindowState) -> T) -> T {
        change(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// The screen the window is on, in logical pixels, when the desktop says.
fn screen_of(window: &WebviewWindow) -> Option<face_size::Size> {
    let monitor = window.current_monitor().ok().flatten()?;
    let size = monitor.size().to_logical::<f64>(monitor.scale_factor());
    Some(face_size::Size::new(size.width, size.height))
}

/// Gives the window the zoom, size and click areas the state asks for.
fn apply_face_window(window: &WebviewWindow, state: &FaceWindow) -> Result<(), String> {
    let (zoom, mut size, areas, expanded, face) = state.with(|now| {
        let zoom = now.size.zoom(now.expanded);
        (
            zoom,
            now.size.window(now.expanded),
            click_region(now, zoom),
            now.expanded,
            now.size.face_window(),
        )
    });
    if expanded && control::on_wayland() {
        if let Some(work) = work_height(window) {
            size = face_size::fit_below_centered(size, work, face.height);
        }
    }
    window.set_zoom(zoom).map_err(|e| e.to_string())?;
    fix_size(window, (size.width, size.height)).map_err(|e| e.to_string())?;
    shape_input(window, areas)
}

/// The height apps may use on the window's monitor, in logical pixels.
/// Wayland does not tell apps about panels, so the work area comes back as
/// the whole monitor; on GNOME its top bar is taken off.
fn work_height(window: &WebviewWindow) -> Option<f64> {
    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten())?;
    let work = monitor.work_area().size;
    let whole = work == *monitor.size();
    let gnome = alwaysbot_core::screenshot::Desktop::from_env().gnome();
    Some(face_size::without_panels(
        f64::from(work.height) / monitor.scale_factor(),
        whole && gnome,
    ))
}

/// The click areas in window pixels. While the size is dragged the whole
/// window takes the pointer, wherever it goes.
fn click_region(state: &FaceWindowState, zoom: f64) -> Vec<[f64; 4]> {
    if state.dragging {
        return Vec::new();
    }
    face_size::zoomed(&state.areas, zoom, |area| {
        [area.x, area.y, area.width, area.height]
    })
}

/// Saves the sizes the user chose; a failure only costs remembering them.
fn remember_face_size(size: &FaceSize) {
    if let Ok(paths) = Paths::discover() {
        if let Err(e) = size.save(&paths.home) {
            eprintln!("could not remember the window's size: {e}");
        }
    }
}

/// Grows the window for the chat or shrinks it back to the face.
#[tauri::command]
fn set_expanded(
    window: WebviewWindow,
    state: State<'_, FaceWindow>,
    expanded: bool,
) -> Result<(), String> {
    state.with(|now| {
        now.expanded = expanded;
        now.dragging = false;
    });
    apply_face_window(&window, &state)
}

/// What the page needs to know to resize the window.
#[derive(serde::Serialize)]
struct FaceSizeView {
    /// The face's scale, which is also the page's zoom while the chat is
    /// closed.
    scale: f64,
    /// The window's size now, in logical pixels.
    window: face_size::Size,
}

#[tauri::command]
fn face_size(state: State<'_, FaceWindow>) -> FaceSizeView {
    state.with(|now| FaceSizeView {
        scale: now.size.scale,
        window: now.size.window(now.expanded),
    })
}

/// The user drags the window's corner: `width` and `height` are where the
/// corner is, in logical pixels from the window's top left, and none means
/// the usual size (a double-click). While the chat is closed the face keeps
/// its shape and only scales; the page is zoomed once they let go, and
/// until then the window only grows so the page can show the new size.
/// With the chat open the window takes the size as it is dragged. Returns
/// the size the face or chat takes, for the page to show.
#[tauri::command]
fn resize_face(
    window: WebviewWindow,
    state: State<'_, FaceWindow>,
    width: Option<f64>,
    height: Option<f64>,
    dragging: bool,
) -> Result<face_size::Size, String> {
    let screen = screen_of(&window);
    let wanted = width.zip(height).map(|(w, h)| face_size::Size::new(w, h));
    let (shown, during) = state.with(|now| {
        now.dragging = dragging;
        if now.expanded {
            let chat = wanted
                .map(|wanted| face_size::clamp_chat(wanted, screen))
                .unwrap_or(face_size::CHAT);
            now.size.chat = chat;
            return (chat, dragging.then_some(chat));
        }
        let scale = wanted
            .map(|wanted| face_size::scale_for(wanted, screen))
            .unwrap_or(1.0);
        let face = FaceSize { scale, ..now.size };
        let during = dragging.then(|| now.size.face_window().union(face.face_window()));
        if !dragging {
            now.size.scale = scale;
        }
        (face.face_window(), during)
    });
    match during {
        Some(size) => {
            fix_size(&window, (size.width, size.height)).map_err(|e| e.to_string())?;
            shape_input(&window, Vec::new())?;
        }
        None => {
            remember_face_size(&state.with(|now| now.size));
            apply_face_window(&window, &state)?;
        }
    }
    Ok(shown)
}

/// Ctrl and the mouse wheel over the face: a tenth larger or smaller per
/// step.
#[tauri::command]
fn zoom_face(
    window: WebviewWindow,
    state: State<'_, FaceWindow>,
    steps: f64,
) -> Result<f64, String> {
    let screen = screen_of(&window);
    let scale = state.with(|now| {
        if now.expanded || now.dragging {
            return None;
        }
        now.size.scale = face_size::clamp_scale(now.size.scale + steps * 0.1, screen);
        Some(now.size.scale)
    });
    let Some(scale) = scale else {
        return Ok(state.with(|now| now.size.scale));
    };
    remember_face_size(&state.with(|now| now.size));
    apply_face_window(&window, &state)?;
    Ok(scale)
}

/// A part of the window, in the page's own units.
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
struct Area {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// Says which parts of the window take clicks. Everything else, the
/// see-through area around the head, lets them through to whatever is
/// underneath. An empty list means the whole window takes clicks. The page
/// measures in its own units; with the face zoomed they are scaled here, and
/// again whenever the zoom changes.
#[tauri::command]
fn set_click_areas(
    window: WebviewWindow,
    state: State<'_, FaceWindow>,
    areas: Vec<Area>,
) -> Result<(), String> {
    let region = state.with(|now| {
        now.areas = areas;
        click_region(now, now.size.zoom(now.expanded))
    });
    shape_input(&window, region)
}

/// Lets clicks reach the window only in these rectangles (x, y, width,
/// height in window pixels); none means everywhere.
fn shape_input(window: &WebviewWindow, areas: Vec<[f64; 4]>) -> Result<(), String> {
    let areas: Vec<Area> = areas
        .into_iter()
        .map(|[x, y, width, height]| Area {
            x,
            y,
            width,
            height,
        })
        .collect();
    let areas = (!areas.is_empty()).then_some(areas);
    native::set_click_areas(window, areas).map_err(|e| e.to_string())
}

/// Light or dark and the accent's tints, as the desktop and the user's
/// choices say.
struct CurrentLook(std::sync::Mutex<theme::LookState>);

/// The look the pages should have now; later changes come as `look` events.
#[tauri::command]
fn current_look(look: State<'_, CurrentLook>) -> theme::Look {
    look.0.lock().unwrap_or_else(|e| e.into_inner()).look()
}

/// The look a choice in the settings window would give, so the window can
/// show it before it is saved.
#[tauri::command]
fn preview_look(
    look: State<'_, CurrentLook>,
    theme: String,
    accent: String,
    character: String,
    sheet: Option<String>,
) -> Result<theme::Look, String> {
    let paths = Paths::discover().map_err(|e| e.to_string())?;
    let desktop = look.0.lock().unwrap_or_else(|e| e.into_inner()).desktop;
    let choice = alwaysbot_core::look::ThemeChoice::parse(&theme).unwrap_or_default();
    let pack = alwaysbot_core::character::chosen(&paths, &character);
    let palette = pack.palette(&accent);
    let sheet = alwaysbot_core::sheet_style::resolve(
        sheet
            .as_deref()
            .unwrap_or(alwaysbot_core::sheet_style::CHARACTER),
        pack.sheet_style(),
    );
    Ok(theme::LookState::new(desktop, choice, palette, sheet, hours::current()).look())
}

/// What "Automatic" units would be for `location`, for the settings
/// window's hint. Read on this computer only.
#[tauri::command]
fn automatic_units(location: String) -> String {
    settings::automatic_units(&location)
}

/// What "Automatic" picks for writing times on this computer, for the
/// settings window's hint.
#[tauri::command]
fn automatic_clock() -> String {
    settings::automatic_clock()
}

/// Changes the look and tells every page and the tray when it changed.
fn change_look(app: &AppHandle, change: impl FnOnce(&mut theme::LookState)) {
    let look = {
        let state = app.state::<CurrentLook>();
        let mut state = state.0.lock().unwrap_or_else(|e| e.into_inner());
        let before = state.look();
        change(&mut state);
        let after = state.look();
        if after == before {
            return;
        }
        after
    };
    tray_icon(app, look.theme);
    for window in app.webview_windows().values() {
        if !theme::follows_system(window.label()) {
            let _ = window.set_theme(Some(look.theme.frame()));
        }
    }
    let _ = app.emit("look", look);
}

/// The frame theme for a new window: the look's, now.
pub(crate) fn frame_theme(app: &AppHandle) -> Option<tauri::Theme> {
    let state = app.try_state::<CurrentLook>()?;
    let theme = state
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .look()
        .theme;
    Some(theme.frame())
}

/// The theme choice, palette, Info Sheet style and time format `config` asks for.
fn configured_look(
    paths: &Paths,
    config: &Config,
) -> (
    alwaysbot_core::look::ThemeChoice,
    alwaysbot_core::look::Palette,
    &'static str,
    Hours,
) {
    let pack = alwaysbot_core::character::chosen(paths, &config.bot.character);
    look_of(&pack, config)
}

fn look_of(
    pack: &alwaysbot_core::character::Pack,
    config: &Config,
) -> (
    alwaysbot_core::look::ThemeChoice,
    alwaysbot_core::look::Palette,
    &'static str,
    Hours,
) {
    (
        config.bot.theme,
        pack.palette(&config.bot.accent),
        alwaysbot_core::sheet_style::resolve(&config.bot.sheet, pack.sheet_style()),
        hours::for_config(config),
    )
}

/// What this desktop does not let the app do, in words for the user.
#[derive(Debug, Clone, Default, serde::Serialize)]
struct Notices {
    /// Why the hotkey is not active, when it is not.
    hotkey: Option<String>,
    /// What the user has to arrange with the desktop for the window.
    window: Option<String>,
}

impl Notices {
    /// The lines the chat shows once after the start.
    fn lines(&self) -> Vec<String> {
        self.hotkey.iter().chain(&self.window).cloned().collect()
    }

    /// Those for the pet's chat or the window's: how to keep the window on
    /// top says nothing about the pet.
    fn lines_for(&self, as_pet: bool) -> Vec<String> {
        if as_pet {
            self.hotkey.iter().cloned().collect()
        } else {
            self.lines()
        }
    }
}

const WAYLAND_HOTKEY: &str = "Wayland does not let an app register a hotkey of its own, so the \
    hotkeys are not active. Bind keys to `alwaysbot-desktop --talk` and \
    `alwaysbot-desktop --ask-selection` in your desktop's shortcut settings instead; they do \
    the same.";
const WAYLAND_WINDOW: &str = "On Wayland the desktop decides which windows stay on top, so \
    the face cannot keep itself there. https://docs.alwaysbot.org/wayland/ lists \
    the window rules that do it.";

/// What the chat should mention once, such as a hotkey that is not active:
/// each note shows at the first start that has it, not at every start.
/// Settings keeps showing them.
#[tauri::command]
fn startup_notes(
    app: AppHandle,
    window: WebviewWindow,
    notices: State<'_, Notices>,
) -> Vec<String> {
    let as_pet = window.label() == pet::LABEL;
    if as_pet != in_pet_mode(&app) {
        // The window's page loads behind the pet too. What nobody would
        // read there must not count as shown.
        return Vec::new();
    }
    let lines = notices.lines_for(as_pet);
    let Ok(paths) = Paths::discover() else {
        return lines;
    };
    let file = paths.home.join(NOTES_SHOWN_FILE);
    let shown = std::fs::read_to_string(&file).unwrap_or_default();
    let fresh = new_notes(&lines, &shown);
    if !fresh.is_empty() {
        let _ = std::fs::write(&file, lines.join("\n"));
    }
    fresh
}

/// Holds the notes shown at the last start, one a line.
const NOTES_SHOWN_FILE: &str = "notes-shown";

/// The notes not among those shown before (`shown`, one a line).
fn new_notes(lines: &[String], shown: &str) -> Vec<String> {
    lines
        .iter()
        .filter(|line| !shown.lines().any(|old| old == line.as_str()))
        .cloned()
        .collect()
}

#[tauri::command]
fn hide(window: WebviewWindow) -> Result<(), String> {
    window.hide().map_err(|e| e.to_string())
}

/// What the settings window shows when it opens.
#[derive(serde::Serialize)]
struct SettingsPage {
    settings: Settings,
    choices: Choices,
    notices: Notices,
    /// Which voice features work now, and what each missing one needs.
    voice_status: Vec<mictest::FeatureLine>,
    /// What can be downloaded or taught from the Voice tab.
    voice_setup: voicesetup::VoiceSetup,
    /// What is missing before Symbiont can answer.
    symbiont: SymbiontState,
}

/// Where the Symbiont project stands, for the Brain tab.
#[derive(serde::Serialize)]
struct SymbiontState {
    project: bool,
    can_set_up: bool,
    steps: Option<String>,
}

impl SymbiontState {
    fn here() -> Self {
        Self {
            project: setup::symbiont_project(),
            can_set_up: symbiont_run::can_set_up(),
            steps: alwaysbot_core::symbiont_setup::Readiness::here().steps(),
        }
    }
}

/// The Voice tab's status after something was set up there.
#[derive(serde::Serialize)]
struct VoicePage {
    voice_status: Vec<mictest::FeatureLine>,
    voice_setup: voicesetup::VoiceSetup,
}

#[tauri::command]
async fn voice_page() -> Result<VoicePage, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let (paths, config) = load_config()?;
        let readiness = alwaysbot_audio::VoiceReadiness::check(&paths, &config);
        Ok(VoicePage {
            voice_status: mictest::feature_lines(&readiness),
            voice_setup: voicesetup::VoiceSetup::read(&paths, &config),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Downloads speech recognition or a Piper voice, sending
/// `voice-download` progress to the settings window, then starts the
/// engine over so voice picks the new file up.
#[tauri::command]
async fn voice_download(
    app: AppHandle,
    downloading: State<'_, voicesetup::Downloading>,
    part: alwaysbot_audio::fetch::Part,
) -> Result<(), String> {
    let (paths, config) = load_config()?;
    if let Some(refused) = voicesetup::refusal(part, &paths, &config) {
        return Err(refused);
    }
    let stop = downloading
        .start()
        .ok_or("another download is still running")?;
    let handle = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let (paths, config) = load_config()?;
        let mut last = 0u64;
        alwaysbot_audio::fetch::download(part, &paths, &config, &stop, |done, total| {
            // About every megabyte, and the end.
            if done >= last + 1_000_000 || done == total {
                last = done;
                let _ = handle.emit_to(
                    "settings",
                    "voice-download",
                    voicesetup::Progress { part, done, total },
                );
            }
        })
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|result| result);
    downloading.finished();
    if result.is_ok() {
        app.state::<Link>().tell(Command::Reload);
    }
    result
}

#[tauri::command]
fn voice_download_stop(downloading: State<'_, voicesetup::Downloading>) {
    downloading.stop();
}

/// Records the wake phrase once (`first` starts a new set); the settings
/// window gets `mic-level` and then `mic-heard` as in the microphone test.
#[tauri::command]
fn wake_record(link: State<'_, Link>, first: bool) {
    link.tell(Command::WakeRecord { first });
}

/// Records the wake phrase once and scores it against the saved wake
/// word; `mic-heard` gives the score.
#[tauri::command]
fn wake_try(link: State<'_, Link>) {
    link.tell(Command::WakeTry);
}

/// Builds and saves the wake word from the recordings; `mic-heard` says
/// how it went.
#[tauri::command]
fn wake_finish(link: State<'_, Link>) {
    link.tell(Command::WakeFinish);
}

fn load_config() -> Result<(Paths, Config), String> {
    let paths = Paths::discover().map_err(|e| e.to_string())?;
    let config = Config::load(&paths.config()).map_err(|e| e.to_string())?;
    Ok((paths, config))
}

/// Looking for devices and voices can take a moment, so it happens off the
/// window's thread.
#[tauri::command]
async fn get_settings(notices: State<'_, Notices>) -> Result<SettingsPage, String> {
    let notices = notices.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (paths, config) = load_config()?;
        let choices = Choices::gather(&paths, &config);
        let readiness = alwaysbot_audio::VoiceReadiness::check(&paths, &config);
        Ok(SettingsPage {
            symbiont: SymbiontState::here(),
            voice_status: mictest::feature_lines(&readiness),
            voice_setup: voicesetup::VoiceSetup::read(&paths, &config),
            settings: Settings::from_config(&config)
                .matched_to(&choices)
                .with_permissions(&paths)
                .with_brief_secrets(&paths.home),
            choices,
            notices,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Saves the settings and restarts the bot's engine with them. `loaded` is
/// what the window was filled with: only what the user changed since then
/// is written, so a change made elsewhere meanwhile, such as a model picked
/// in the welcome window, is not undone.
#[tauri::command]
fn save_settings(
    app: AppHandle,
    link: State<'_, Link>,
    settings: Settings,
    loaded: Option<Settings>,
) -> Result<bool, String> {
    let (paths, mut config) = load_config()?;
    let settings = match loaded {
        Some(loaded) => {
            let current = Settings::from_config(&config)
                .with_permissions(&paths)
                .with_brief_secrets(&paths.home);
            settings.edits_over(&loaded, &current)?
        }
        None => settings,
    };
    let before = (config.bot.character.clone(), config.bot.pet_size);
    settings.apply(&mut config)?;
    // Saving the settings window is setting the bot up, as the welcome
    // window and `init` are: it gets its birthday, so `doctor` and the
    // next start no longer take it for a first start.
    config
        .bot
        .born
        .get_or_insert_with(|| chrono::Local::now().date_naive());
    settings.save_direct_key()?;
    settings.save_brief_secrets(&paths.home)?;
    let switched = settings::apply_permissions(&paths, &settings.permissions)?;
    settings::apply_autostart(settings.autostart)?;
    let new_character = before != (config.bot.character.clone(), config.bot.pet_size);
    config.save(&paths.config()).map_err(|e| e.to_string())?;
    link.tell(Command::Reload);
    if new_character {
        pet::show_character(&app, &paths, &config.bot.character, config.bot.pet_size);
    }
    let (choice, palette, sheet, hours) = configured_look(&paths, &config);
    change_look(&app, |look| {
        look.choice = choice;
        look.palette = palette;
        look.sheet = sheet;
        look.hours = hours;
    });
    app.state::<PetLink>()
        .tell(Input::Liveliness(Liveliness::new(config.bot.pet_activity)));
    app.state::<PetLink>()
        .tell(Input::Extras(pet_extras(&config)));
    app.state::<PetLink>()
        .tell(Input::Magic(config.bot.pet_puff));
    app.state::<PetLink>()
        .tell(Input::Placement(config.pet.clone()));
    app.state::<PetLink>()
        .tell(Input::Gestures(config.bot.pet_gestures));
    canvas::tiling::changed(&app, &config);
    pet::tell_chat_auto_hide(&app, config.bot.pet_chat_minutes());
    Ok(switched)
}

/// Starts the microphone test: the settings window gets `mic-level` while
/// it listens and `mic-heard` at the end. The engine runs it on the face's
/// own microphone stream when it has one.
#[tauri::command]
fn mic_test(link: State<'_, Link>) {
    link.tell(Command::MicTest(true));
}

/// Asks the server typed in the settings window for its models, with the
/// key variable already saved for the server, if any.
#[tauri::command]
async fn server_test(address: String) -> Result<settings::ServerFound, String> {
    let (_, config) = load_config()?;
    settings::test_server(&address, &config.brain.server.api_key_env).await
}

/// The Home page of the settings window: Home Assistant's devices and what
/// the bot may do with them.
#[tauri::command]
async fn home_page() -> Result<home::Page, String> {
    home::page(&load_config()?.0).await
}

#[tauri::command]
async fn home_connect(address: String, token: String) -> Result<home::Page, String> {
    home::connect(&load_config()?.0, &address, &token).await
}

#[tauri::command]
async fn home_pick(id: String, may: String, ask: bool) -> Result<(), String> {
    home::pick(&load_config()?.0, &id, &may, ask).await
}

#[tauri::command]
fn home_react(reacts: alwaysbot_core::home::Reacts) -> Result<(), String> {
    home::react(&load_config()?.0, reacts)
}

#[tauri::command]
fn home_forget() -> Result<(), String> {
    home::forget(&load_config()?.0)
}

/// Calendars and mail already on this computer, for the settings window
/// to offer.
#[tauri::command]
async fn brief_find() -> Result<Vec<alwaysbot_core::brief_find::Suggestion>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let home = alwaysbot_core::agent_access::home_folder().ok_or("no home folder")?;
        Ok(alwaysbot_core::brief_find::suggestions(
            &home,
            &|var| std::env::var(var).ok().filter(|v| !v.is_empty()),
            &alwaysbot_core::brief_find::on_path,
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Reads calendar and mail as the settings window has them now, saved or
/// not, and says what came of it. Nothing is saved; the reading is logged.
#[tauri::command]
async fn brief_test(settings: Settings) -> Result<Vec<String>, String> {
    use alwaysbot_brain::brief::{try_sources, Live, Trial};
    let (paths, mut config) = load_config()?;
    settings.apply(&mut config)?;
    let sources = Trial {
        live: Live::new(&paths.home),
        link: Some(settings.brief_calendar_link.clone()),
        password: Some(settings.brief_imap_password.clone()),
    };
    let mut brief = config.brief.clone();
    // Test both, even when one is unticked for the brief.
    brief.sources.calendar = true;
    brief.sources.mail = true;
    let (lines, called) = try_sources(&brief, &sources, chrono::Local::now()).await;
    for called in called {
        let entry = alwaysbot_core::activity::Entry::new(
            alwaysbot_core::activity::Kind::Brief,
            format!("tested reading your {} from {}", called.part, called.how),
        )
        .allowed_by(alwaysbot_core::activity::AllowedBy::YouAsked)
        .reach(called.reach);
        alwaysbot_core::activity::record(&paths, entry);
    }
    Ok(lines)
}

/// Takes a saved private calendar link or mail password out of AlwaysBot's
/// folder.
#[tauri::command]
fn brief_forget(which: String) -> Result<(), String> {
    use alwaysbot_core::brief::{CALENDAR_LINK_VAR, IMAP_PASSWORD_VAR};
    let var = match which.as_str() {
        "link" => CALENDAR_LINK_VAR,
        "password" => IMAP_PASSWORD_VAR,
        _ => return Err(format!("'{which}' is not a saved secret")),
    };
    let (paths, _) = load_config()?;
    alwaysbot_core::keys::remove(&paths.home, var).map_err(|e| e.to_string())
}

/// Ends the microphone test at once.
#[tauri::command]
fn mic_test_stop(link: State<'_, Link>) {
    link.tell(Command::MicTest(false));
}

/// Says a short line in the voice picked in the settings window, without
/// saving anything; `second` tries the second language's voice. The
/// engine answers with `voice-preview` once it played it or could not.
#[tauri::command]
async fn preview_voice(
    link: State<'_, Link>,
    settings: Settings,
    second: bool,
) -> Result<(), String> {
    use voicepreview::Which;
    let which = if second { Which::Second } else { Which::Usual };
    let (paths, config) = load_config()?;
    if let Some(why) = voicepreview::refusal(&paths, &settings, which) {
        return Err(why);
    }
    // Speakers picked by name may not be the default output this checks.
    if settings.speakers.trim().is_empty() {
        if let Some(why) = alwaysbot_audio::silence::output_silenced() {
            return Err(format!(
                "The computer's sound is {why}, so the voice cannot be heard. \
                 Turn the sound up and try again."
            ));
        }
    }
    let (config, line) = voicepreview::planned(&config, &settings, which)?;
    let audio = tauri::async_runtime::spawn_blocking(move || {
        voicepreview::make(&paths, &config, which, &line)
    })
    .await
    .map_err(|e| e.to_string())??;
    link.tell(Command::PreviewVoice(audio));
    Ok(())
}

/// Shows the character `/character` chose and saved: the pet and the
/// colors take it, and the engine starts over with its moves.
fn character_chosen(app: &AppHandle) {
    let Ok((paths, config)) = load_config() else {
        return;
    };
    app.state::<Link>().tell(Command::Reload);
    pet::show_character(app, &paths, &config.bot.character, config.bot.pet_size);
    let (choice, palette, sheet, hours) = configured_look(&paths, &config);
    change_look(app, |look| {
        look.choice = choice;
        look.palette = palette;
        look.sheet = sheet;
        look.hours = hours;
    });
}

/// Puts a window that is already open in front of the user, wherever it
/// was: hidden, minimized, behind others or on another workspace.
pub(crate) fn bring_forward(window: &WebviewWindow) -> tauri::Result<()> {
    window.unminimize()?;
    // On Wayland a program can neither raise its window nor learn that it is
    // minimized or on another workspace, so asking for the focus may do
    // nothing at all. Taken down and put up again, it opens where the user
    // is, with everything typed in it kept.
    #[cfg(target_os = "linux")]
    if control::on_wayland() && window.is_visible()? && !window.is_focused()? {
        window.hide()?;
    }
    window.show()?;
    window.set_focus()
}

// Creating a WebView2 window from a synchronous command can deadlock
// the Windows UI thread. Keep both window-opening commands async.
#[tauri::command]
async fn open_settings(app: AppHandle) -> Result<(), String> {
    show_settings(&app).map_err(|e| e.to_string())
}

fn show_settings(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("settings") {
        return bring_forward(&window);
    }
    let window =
        WebviewWindowBuilder::new(app, "settings", WebviewUrl::App("settings.html".into()));
    // Keep the floating face and its chat from covering the form.
    #[cfg(windows)]
    let window = match main_window(app) {
        Some(face) => window.owner(&face)?,
        None => window,
    };
    let window = window
        .title("AlwaysBot settings")
        .theme(frame_theme(app))
        .inner_size(480.0, 700.0)
        .min_inner_size(380.0, 420.0)
        .build()?;
    // Closing with changes not saved asks first, in the window, instead of
    // dropping them without a word.
    let handle = app.clone();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            let unsaved = handle.state::<SettingsUnsaved>();
            if unsaved.0.swap(false, std::sync::atomic::Ordering::SeqCst) {
                api.prevent_close();
                let _ = handle.emit_to("settings", "close-asked", ());
            }
        }
    });
    Ok(())
}

/// The settings window has changes that are not saved. Asked about once:
/// a second close goes through.
#[derive(Default)]
struct SettingsUnsaved(std::sync::atomic::AtomicBool);

/// The settings window tells whether it holds unsaved changes.
#[tauri::command]
fn settings_unsaved(unsaved: State<'_, SettingsUnsaved>, changed: bool) {
    unsaved
        .0
        .store(changed, std::sync::atomic::Ordering::SeqCst);
}

/// Closes the settings window, unsaved changes and all.
#[tauri::command]
fn close_settings(app: AppHandle) {
    app.state::<SettingsUnsaved>()
        .0
        .store(false, std::sync::atomic::Ordering::SeqCst);
    if let Some(window) = app.get_webview_window("settings") {
        let _ = window.close();
    }
}

/// Whether the welcome window was opened because this is the first start.
struct FirstRun(bool);

#[tauri::command]
async fn setup_scan(first: State<'_, FirstRun>) -> Result<setup::SetupPage, String> {
    let first_run = first.0;
    let (_, config) = load_config()?;
    Ok(setup::page(&config, first_run).await)
}

/// Downloads a model through Ollama, sending `setup-download` events as it
/// goes.
#[tauri::command]
async fn setup_download(app: AppHandle, base_url: String, model: String) -> Result<(), String> {
    setup::download(&base_url, &model, |progress| {
        let _ = app.emit_to("setup", "setup-download", progress);
    })
    .await
}

#[tauri::command]
async fn setup_hello(
    name: String,
    service: Option<String>,
    base_url: String,
    model: String,
    key_env: Option<String>,
) -> Result<String, String> {
    setup::hello(
        &name,
        service.as_deref().unwrap_or(""),
        &base_url,
        &model,
        key_env.as_deref().unwrap_or(""),
    )
    .await
}

/// Tries an access token on the Unsloth found on this computer and saves it
/// when it works.
#[tauri::command]
async fn connect_unsloth(base_url: String, token: String) -> Result<(), String> {
    let (paths, _) = load_config()?;
    alwaysbot_brain::unsloth::connect(&paths.home, &base_url, &token).await
}

/// Checks an API key for a cloud service, saves it when it works and lists
/// the service's chat models. An empty key checks the saved one.
#[tauri::command]
async fn check_service_key(service: String, key: String) -> Result<Vec<String>, String> {
    services::check_key(&service, &key).await
}

/// Opens a page the welcome window or the settings link to.
#[tauri::command]
fn open_known_page(url: String) -> Result<(), String> {
    services::open_page(&url)
}

/// Makes the Symbiont project; with Symbiont as the brain it is started
/// right away.
#[tauri::command]
async fn symbiont_set_up(app: AppHandle) -> Result<String, String> {
    let said = tauri::async_runtime::spawn_blocking(symbiont_run::set_up)
        .await
        .map_err(|e| e.to_string())??;
    let (_, config) = load_config()?;
    if config.brain.kind == alwaysbot_core::config::BrainKind::Symbiont {
        app.state::<Link>().tell(Command::Reload);
    }
    Ok(said)
}

/// Starts an installed Ollama in the background.
#[tauri::command]
fn setup_start_ollama() -> Result<(), String> {
    alwaysbot_brain::discover::start_ollama()
}

/// Saves the picks, restarts the engine with them and opens the chat.
#[tauri::command]
fn setup_finish(app: AppHandle, choice: setup::SetupChoice) -> Result<(), String> {
    let (paths, mut config) = load_config()?;
    setup::apply_to(
        &mut config,
        &choice,
        chrono::Local::now().date_naive(),
        setup::symbiont_project(),
    )?;
    config.save(&paths.config()).map_err(|e| e.to_string())?;
    app.state::<Link>().tell(Command::Reload);
    // An open settings window shows the new brain and model, and does not
    // save the old ones back.
    let _ = app.emit_to("settings", "config-changed", ());
    if let Some(window) = app.get_webview_window("setup") {
        let _ = window.close();
    }
    open_chat(&app);
    Ok(())
}

#[tauri::command]
async fn open_setup(app: AppHandle) -> Result<(), String> {
    show_setup(&app).map_err(|e| e.to_string())
}

fn show_setup(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("setup") {
        return bring_forward(&window);
    }
    let window = WebviewWindowBuilder::new(app, "setup", WebviewUrl::App("setup.html".into()));
    // Keeps the floating face from covering the form. An owned window has no
    // taskbar button, so behind a pet it would be hard to find again.
    #[cfg(windows)]
    let window = match main_window(app).filter(|_| !in_pet_mode(app)) {
        Some(face) => window.owner(&face)?,
        None => window,
    };
    // Opened again later (tray, Change who answers), it is no welcome.
    let window = if app.state::<FirstRun>().0 {
        window.title("Welcome to AlwaysBot")
    } else {
        window.title("Change who answers")
    };
    window
        .theme(frame_theme(app))
        .inner_size(520.0, 640.0)
        .min_inner_size(400.0, 460.0)
        .build()?;
    Ok(())
}

fn main_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window("main")
}

/// Whether the bot roams the screen as a pet rather than sitting in its
/// window.
struct PetMode(std::sync::Mutex<bool>);

fn in_pet_mode(app: &AppHandle) -> bool {
    *app.state::<PetMode>()
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// The window the bot is in now.
fn bot_window(app: &AppHandle) -> Option<WebviewWindow> {
    if in_pet_mode(app) {
        app.get_webview_window(pet::LABEL)
    } else {
        main_window(app)
    }
}

/// Why the pet did not appear the last time it was asked for. At a start
/// the pet can be refused before any page listens, so it is kept here
/// rather than only sent.
#[derive(Default)]
struct PetRefused(std::sync::Mutex<Refused>);

#[derive(Default)]
struct Refused {
    why: Option<Refusal>,
    /// Whether the bot's own chat has it already.
    in_chat: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
struct Refusal {
    text: String,
    /// Whether Restart as a pet would help.
    restart: bool,
}

/// Keeps why the pet did not appear and has the pages fetch it.
fn pet_refused(app: &AppHandle, reason: &str) {
    let refusal = Refusal {
        text: pet_unavailable_note(reason),
        restart: can_restart_as_pet(),
    };
    eprintln!("{}", refusal.text);
    *app.state::<PetRefused>()
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Refused {
        why: Some(refusal),
        in_chat: false,
    };
    let _ = app.emit("pet-refused", ());
}

/// Why the pet did not appear, for the welcome window.
#[tauri::command]
fn pet_refusal(refused: State<'_, PetRefused>) -> Option<Refusal> {
    let refused = refused.0.lock().unwrap_or_else(|e| e.into_inner());
    refused.why.clone()
}

/// The same for the bot's own chat, once for each refusal, with whether the
/// chat should open to show it: not over the welcome window, which says it
/// itself.
#[tauri::command]
fn take_pet_refusal(app: AppHandle, refused: State<'_, PetRefused>) -> Option<(Refusal, bool)> {
    let mut refused = refused.0.lock().unwrap_or_else(|e| e.into_inner());
    if std::mem::replace(&mut refused.in_chat, true) {
        return None;
    }
    let welcome = app
        .get_webview_window("setup")
        .is_some_and(|window| window.is_visible().unwrap_or(false));
    refused.why.clone().map(|why| (why, !welcome))
}

/// Switches between the simple window and the pet that roams.
fn set_pet_mode(app: &AppHandle, on: bool) {
    let home = Paths::discover().map(|paths| paths.home).ok();
    let remember = move |on: bool| {
        if let Some(home) = &home {
            pet::remember(home, on);
        }
    };
    if !on {
        *app.state::<PetMode>()
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = false;
        pet::close(app);
        if let Some(window) = main_window(app) {
            let _ = window.show();
        }
        remember(false);
        tray_pet_label(app, false);
        let _ = app.emit("pet-mode", false);
        return;
    }
    let title = load_config()
        .map(|(_, config)| config.bot.name)
        .unwrap_or_else(|_| "AlwaysBot".to_string());
    let handle = app.clone();
    let forget = remember.clone();
    let failed = move |reason: String| {
        *handle
            .state::<PetMode>()
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = false;
        if let Some(window) = main_window(&handle) {
            let _ = window.show();
        }
        // A pet that cannot appear must not hide the face on the next
        // start either.
        forget(false);
        tray_pet_label(&handle, false);
        let _ = handle.emit("pet-mode", false);
        pet_refused(&handle, &reason);
    };
    // The face is hidden and pet mode remembered only once the pet is
    // really on screen. Where the desktop refuses the pet, `failed` may run
    // before `pet::open` returns, so nothing after it may hide the face.
    let handle = app.clone();
    let shown = move || {
        if let Some(window) = main_window(&handle) {
            let _ = window.hide();
        }
        *handle
            .state::<PetRefused>()
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Refused::default();
        remember(true);
        tray_pet_label(&handle, true);
        let _ = handle.emit("pet-mode", true);
    };
    *app.state::<PetMode>()
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = true;
    if let Err(reason) = pet::open(app, &title, shown, failed.clone()) {
        failed(reason);
    }
}

/// What the face says when the pet cannot appear. On a Wayland desktop
/// without the layer-shell protocol, such as GNOME, it says how to get
/// the pet through XWayland instead, in words that need no protocol names.
fn pet_unavailable_note(reason: &str) -> String {
    if can_restart_as_pet() {
        return RESTART_NOTE.to_string();
    }
    format!("pet mode is not available here: {reason}.")
}

/// Why pet mode needs a restart where the desktop keeps windows from
/// floating freely (stock GNOME), shown in the chat and in Settings › Pet.
const RESTART_NOTE: &str = "this desktop doesn't let apps float freely over other windows, \
     so the pet can't roam here as it is. AlwaysBot can restart in compatibility mode \
     (XWayland), where the pet can roam: press Restart as a pet.";

/// Whether pet mode needs a restart on XWayland first (stock GNOME), for
/// the note and button in Settings › Pet. Not async, so it runs on the main
/// thread, where GTK can be asked.
#[tauri::command]
fn pet_needs_restart(app: AppHandle) -> bool {
    !in_pet_mode(&app) && can_restart_as_pet() && !overlay_offered()
}

/// Whether this desktop puts the pet above other windows without a restart.
fn overlay_offered() -> bool {
    #[cfg(target_os = "linux")]
    {
        alwaysbot_layer::supported().is_ok()
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

/// Whether the pet would roam if AlwaysBot ran on XWayland instead: a
/// Wayland session with an X display.
fn can_restart_as_pet() -> bool {
    cfg!(target_os = "linux") && control::on_wayland() && control::xwayland_available()
}

/// Starts AlwaysBot again on XWayland as a pet and quits this copy (the
/// face's Restart as a pet, offered where pet mode cannot start).
#[tauri::command]
fn restart_as_pet(app: AppHandle) -> Result<(), String> {
    if !can_restart_as_pet() {
        return Err("restarting as a pet only helps on a Wayland desktop with XWayland".into());
    }
    let paths = Paths::discover().map_err(|e| e.to_string())?;
    pet::remember_pet_on_xwayland(&paths.home)
        .map_err(|e| format!("could not remember pet mode: {e}"))?;
    if let Err(e) = restart::spawn_as_pet() {
        pet::remember(&paths.home, false);
        return Err(e);
    }
    quit_app(&app);
    Ok(())
}

// Async, as it builds the pet window: see `trust::open_trust`.
#[tauri::command]
async fn set_pet(app: AppHandle, on: bool) {
    set_pet_mode(&app, on);
}

/// Whether the bot is a pet right now, for the switch in the settings.
#[tauri::command]
fn pet_mode(app: AppHandle) -> bool {
    in_pet_mode(&app)
}

fn show_or_hide(app: &AppHandle) {
    let Some(window) = bot_window(app) else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        let _ = window.hide();
    } else {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn open_chat(app: &AppHandle) {
    fill_chat(app, None);
}

/// Brings the bot in front, for a question it asks there.
fn show_bot(app: &AppHandle) {
    if let Some(window) = bot_window(app) {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Opens the chat, with something from elsewhere waiting in its box.
fn fill_chat(app: &AppHandle, fill: Option<canvas::Fill>) {
    if let Some(window) = bot_window(app) {
        let _ = window.show();
        let _ = window.set_focus();
        let _ = app.emit_to(window.label(), "open-chat", ());
        if let Some(fill) = fill {
            let _ = app.emit_to(window.label(), "chat-fill", fill);
        }
    }
}

/// The tray icon's id, for changing its picture with the desktop's look.
const TRAY: &str = "main";

/// How the tray shows the bot is set (microphone off, do-not-disturb), and
/// the menu items whose words follow it.
struct TrayState {
    status: std::sync::Mutex<icon::Status>,
    mute: MenuItem<tauri::Wry>,
    dnd: MenuItem<tauri::Wry>,
    private: MenuItem<tauri::Wry>,
    text_only: MenuItem<tauri::Wry>,
    pet: MenuItem<tauri::Wry>,
}

/// The tray's pet item says which way it switches now.
fn tray_pet_label(app: &AppHandle, pet_on: bool) {
    if let Some(state) = app.try_state::<TrayState>() {
        let _ = state.pet.set_text(if pet_on {
            "Switch to the simple window"
        } else {
            "Switch to the pet"
        });
    }
}

/// Draws the tray icon for a look, with the status it shows now.
fn tray_icon(app: &tauri::AppHandle, theme: theme::Theme) {
    let status = app
        .try_state::<TrayState>()
        .map(|state| *state.status.lock().unwrap_or_else(|e| e.into_inner()))
        .unwrap_or_default();
    if let Some(tray) = app.tray_by_id(TRAY) {
        if let Err(e) = tray.set_icon(Some(icon::image(theme, status))) {
            eprintln!("The tray icon could not be changed: {e}");
        }
    }
}

/// Follows the face: when the microphone or do-not-disturb changed, the
/// tray icon, its tooltip and the menu's words change with it.
fn tray_follow(app: &AppHandle, view: &engine::FaceView) {
    let Some(state) = app.try_state::<TrayState>() else {
        return;
    };
    let user_muted = view.voice.as_ref().is_some_and(|voice| voice.muted);
    let now = icon::Status {
        muted: user_muted || view.call.is_some(),
        dnd: view.dnd.is_some(),
        call: view.call.is_some() && !user_muted,
    };
    let _ = state.mute.set_text(if user_muted {
        "Turn the microphone back on"
    } else {
        "Turn the microphone off"
    });
    let _ = state.dnd.set_text(if now.dnd {
        "Turn do not disturb off"
    } else {
        "Turn do not disturb on"
    });
    let _ = state.private.set_text(if view.private {
        "End the private conversation"
    } else {
        "Start a private conversation"
    });
    let _ = state.text_only.set_text(if view.text_only {
        "Turn text-only chat off"
    } else {
        "Turn text-only chat on"
    });
    {
        let mut status = state.status.lock().unwrap_or_else(|e| e.into_inner());
        if *status == now {
            return;
        }
        *status = now;
    }
    if let Some(tray) = app.tray_by_id(TRAY) {
        let _ = tray.set_tooltip(Some(now.tooltip(&view.name)));
    }
    let theme = app.try_state::<CurrentLook>().map(|look| {
        look.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .look()
            .theme
    });
    if let Some(theme) = theme {
        tray_icon(app, theme);
    }
}

fn tray(app: &tauri::App, name: &str) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show or hide", true, None::<&str>)?;
    let chat = MenuItem::with_id(app, "chat", "Open chat", true, None::<&str>)?;
    // Their words follow the bot's state (tray_follow).
    let dnd = MenuItem::with_id(app, "dnd", "Turn do not disturb on", true, None::<&str>)?;
    let mute = MenuItem::with_id(app, "mute", "Turn the microphone off", true, None::<&str>)?;
    let private = MenuItem::with_id(
        app,
        "private",
        "Start a private conversation",
        true,
        None::<&str>,
    )?;
    let text_only = MenuItem::with_id(
        app,
        "text_only",
        "Turn text-only chat on",
        true,
        None::<&str>,
    )?;
    let pet = MenuItem::with_id(app, "pet", "Switch to the pet", true, None::<&str>)?;
    let screen = MenuItem::with_id(
        app,
        "ask_screen",
        "Ask about a screen region…",
        true,
        None::<&str>,
    )?;
    let brief = MenuItem::with_id(app, "brief", "Morning brief", true, None::<&str>)?;
    let canvas = MenuItem::with_id(app, "canvas", "Canvas", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "Settings…", true, None::<&str>)?;
    let setup = MenuItem::with_id(app, "setup", "Change who answers…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &show, &chat, &canvas, &screen, &brief, &dnd, &mute, &text_only, &private, &pet,
            &settings, &setup, &quit,
        ],
    )?;

    let mut tray = TrayIconBuilder::with_id(TRAY)
        .tooltip(name)
        .menu(&menu)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_or_hide(app),
            "chat" => open_chat(app),
            "canvas" => canvas::open(app),
            "dnd" => app.state::<Link>().tell(Command::ToggleDnd),
            "mute" => app.state::<Link>().tell(Command::ToggleMute),
            "text_only" => app.state::<Link>().tell(Command::TextOnly(None)),
            // The same as typing /private, so the chat shows the answer,
            // but without "/private" in the chat as if it was typed.
            "private" => app.state::<Link>().tell(Command::Private),
            "pet" => set_pet_mode(app, !in_pet_mode(app)),
            "ask_screen" => app.state::<Link>().tell(Command::AskScreen),
            "brief" => app.state::<Link>().tell(Command::Brief { asked: true }),
            "settings" => {
                if let Err(e) = show_settings(app) {
                    eprintln!("The settings window could not be opened: {e}");
                }
            }
            "setup" => {
                if let Err(e) = show_setup(app) {
                    eprintln!("The setup window could not be opened: {e}");
                }
            }
            "quit" => quit_app(app),
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    app.manage(TrayState {
        status: std::sync::Mutex::new(icon::Status::default()),
        mute,
        dnd,
        private,
        text_only,
        pet,
    });
    Ok(())
}

/// Registers the global hotkeys: `talk` makes the bot listen, `ask` hands
/// it the selected text. Returns why a hotkey is not active when it could
/// not be had; that is no reason not to start, but the user is told.
fn hotkeys(app: &tauri::App, talk: &str, ask: &str, wayland: bool) -> Option<String> {
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

    let talk = talk.trim();
    let ask = ask.trim();
    if talk.is_empty() && ask.is_empty() {
        return None;
    }
    if wayland {
        // Registering would report success and then never fire.
        return Some(WAYLAND_HOTKEY.to_string());
    }
    let ask_keys: Option<Shortcut> = ask.parse().ok();
    let plugin = tauri_plugin_global_shortcut::Builder::new()
        .with_handler(move |app, shortcut, event| {
            if event.state() != ShortcutState::Pressed {
                return;
            }
            if ask_keys.as_ref() == Some(shortcut) {
                ask_about_selection(app);
            } else {
                app.state::<Link>().tell(Command::Talk);
            }
        })
        .build();
    if let Err(e) = app.handle().plugin(plugin) {
        return Some(format!("The hotkeys are not active: {e}."));
    }
    let mut problems = Vec::new();
    for (keys, flag) in [(talk, "--talk"), (ask, "--ask-selection")] {
        if keys.is_empty() {
            continue;
        }
        if let Err(e) = app.global_shortcut().register(keys) {
            problems.push(format!(
                "The hotkey {keys} is not active: {e}. Choose another one, or bind a key to \
                 `alwaysbot-desktop {flag}` in your desktop's shortcut settings."
            ));
        }
    }
    (!problems.is_empty()).then(|| problems.join(" "))
}

/// Hands the text selected in any window to the bot, which catches it as
/// if it were dropped on it and offers what it can do with it. Reading
/// runs on its own thread: the clipboard program may take a moment.
fn ask_about_selection(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        use alwaysbot_core::handed::{Handed, Kind};
        let wayland = control::on_wayland();
        let caught = selection::read(wayland)
            .map_err(|failed| failed.explain(wayland))
            .and_then(|text| Handed::new(Kind::Text, &text).map_err(|e| e.to_string()));
        match caught {
            Ok(item) => {
                if !in_pet_mode(&app) {
                    if let Some(window) = bot_window(&app) {
                        let _ = window.show();
                    }
                }
                app.state::<Link>().tell(Command::Catch(item));
            }
            Err(text) => {
                let _ = app.emit("chat", engine::ChatEvent::Note { text });
            }
        }
    });
}

/// Quits: the pet vanishes in a puff of smoke while the engine saves the
/// chat's summary, and the app exits once both are done (see
/// `Update::Stopped`). Only a quit asked for waits for the puff; a kill or
/// a logout ends the app at once, as ever.
fn quit_app(app: &AppHandle) {
    if let Ok(paths) = Paths::discover() {
        instance::leaving(&paths);
    }
    if in_pet_mode(app) {
        app.state::<PetLink>().vanish();
    }
    app.state::<Link>().tell(Command::Quit);
}

/// Does what another `alwaysbot-desktop --talk` (or the like) asked for.
fn obey(app: &AppHandle, signal: Signal) {
    match signal {
        Signal::Talk => app.state::<Link>().tell(Command::Talk),
        Signal::ToggleMute => app.state::<Link>().tell(Command::ToggleMute),
        Signal::ToggleDnd => app.state::<Link>().tell(Command::ToggleDnd),
        Signal::TogglePet => {
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || set_pet_mode(&handle, !in_pet_mode(&handle)));
        }
        Signal::Show => {
            if let Some(window) = bot_window(app) {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }
        Signal::Chat => open_chat(app),
        Signal::TextOnlyOn => app.state::<Link>().tell(Command::TextOnly(Some(true))),
        Signal::TextOnlyOff => app.state::<Link>().tell(Command::TextOnly(Some(false))),
        Signal::ToggleTextOnly => app.state::<Link>().tell(Command::TextOnly(None)),
        Signal::AskScreen => app.state::<Link>().tell(Command::AskScreen),
        Signal::Quit => quit_app(app),
        Signal::AskSelection => ask_about_selection(app),
        Signal::Canvas => canvas::open(app),
    }
}

/// Passes a request on to the face that is running.
fn tell_running_face(signal: Signal) -> Result<(), String> {
    let paths = Paths::discover().map_err(|e| e.to_string())?;
    control::send(&control::socket_path(&paths), signal).map_err(|_| {
        "AlwaysBot's face is not running; start it with `alwaysbot-desktop`".to_string()
    })
}

/// Takes the one-AlwaysBot lock, or, when another one holds it, shows that
/// one and returns `None` so this start ends quietly. A face that has
/// just taken the lock may not answer on its socket yet (autostart and a
/// click racing at login), so it is asked a few times.
fn claim_or_hand_over() -> Option<instance::Running> {
    let paths = match Paths::discover() {
        Ok(paths) => paths,
        // The setup below reports this properly.
        Err(_) => return Some(instance::Running::none()),
    };
    let mut claimed = instance::claim(&paths, "the desktop app");
    // Started again right after Quit: the one before is still putting its
    // things away, and showing that one would leave none running.
    let start = std::time::Instant::now();
    while matches!(claimed, Err(instance::Taken::ByOther(_)))
        && instance::is_leaving(&paths)
        && start.elapsed() < LEAVING_WAIT
    {
        std::thread::sleep(std::time::Duration::from_millis(250));
        claimed = instance::claim(&paths, "the desktop app");
    }
    let taken = match claimed {
        Ok(running) => {
            // Copies from answers of the last run.
            alwaysbot_core::pictures::clear(&paths.home);
            // It stays open, so work may go on after an answer.
            alwaysbot_core::jobs::set_reports_here(true);
            return Some(running);
        }
        Err(instance::Taken::Io(e)) => {
            eprintln!("{e}; starting anyway.");
            return Some(instance::Running::none());
        }
        Err(taken) => taken,
    };
    let socket = control::socket_path(&paths);
    for _ in 0..HAND_OVER_TRIES {
        if control::send(&socket, Signal::Show).is_ok() {
            eprintln!("{taken}; showing that one.");
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    // Held by `alwaysbot face` or `alwaysbot listen`, which have no window
    // to show, or by a face still starting up.
    eprintln!("{taken}. Quit it first; only one AlwaysBot runs at a time.");
    std::process::exit(1);
}

/// How long a start waits for one that is quitting; it may still be writing
/// its summary of the chat.
const LEAVING_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// How often a second start asks the running face to show itself, a
/// quarter second apart.
const HAND_OVER_TRIES: u32 = 20;

fn main() {
    restart::wait_for_previous();
    native::adopt_login_path();
    let with_voice = match control::parse_args(std::env::args().skip(1)) {
        Ok(Invocation::Run { voice, x11 }) => {
            // Pet mode on a Wayland desktop without layer-shell (GNOME)
            // works through XWayland; a pet that roamed that way last time
            // starts that way again, unless this desktop would tile it.
            let x11 = x11
                || Paths::discover().ok().is_some_and(|paths| {
                    pet::starts_on_xwayland(&paths.home, Compositor::of_session())
                });
            if x11 && control::on_wayland() && control::xwayland_available() {
                control::use_xwayland();
            }
            voice
        }
        Ok(Invocation::Help) => {
            println!("{}", control::USAGE);
            return;
        }
        Ok(Invocation::Version) => {
            println!(
                "alwaysbot-desktop {}",
                alwaysbot_core::build_info::LONG_VERSION
            );
            return;
        }
        Ok(Invocation::Tell(signal)) => {
            if let Err(e) = tell_running_face(signal) {
                eprintln!("{e}");
                std::process::exit(1);
            }
            return;
        }
        Err(e) => {
            eprintln!("{e}\n\n{}", control::USAGE);
            std::process::exit(2);
        }
    };

    // Only one AlwaysBot at a time, taken before any window exists so a
    // second start never flashes one. Held until the process ends.
    let _running = match claim_or_hand_over() {
        Some(running) => running,
        None => return,
    };

    let result = tauri::Builder::default()
        .setup(move |app| {
            native::prepare_app(app);
            let paths = Paths::discover()?;
            let face_home = paths.home.clone();
            let first_run = Config::is_first_run(&paths.config());
            let (config, unknown) = Config::load_reporting(&paths.config())?;
            for key in unknown {
                eprintln!(
                    "`{key}` in config.toml is not a setting this AlwaysBot knows; \
                         it is ignored and kept as it is"
                );
            }
            app.manage(FirstRun(first_run));
            app.manage(sheet::Sheet::default());
            canvas::start(app.handle(), &paths);
            let name = config.bot.name.clone();
            let keys = config.voice.hotkey.clone();
            let ask_keys = config.voice.selection_hotkey.clone();

            // Requests from `alwaysbot-desktop --talk` and the like. A
            // face that already runs is shown instead of starting twice.
            let socket = control::socket_path(&paths);
            let handle = app.handle().clone();
            match control::serve(&socket, move |signal| obey(&handle, signal)) {
                Ok(()) => control::quit_on_signals(app.handle().clone()),
                Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                    let _ = control::send(&socket, Signal::Show);
                    eprintln!("{name} is already running; showing that one.");
                    std::process::exit(0);
                }
                Err(e) => {
                    eprintln!("Requests such as `alwaysbot-desktop --talk` will not work: {e}")
                }
            }

            let (commands_in, commands) = unbounded_channel();
            app.manage(Link(commands_in));
            // Calls from coding agents, through `alwaysbot mcp serve`.
            let handle = app.handle().clone();
            if let Err(e) =
                agent_calls::listen(&paths, move |command| handle.state::<Link>().tell(command))
            {
                eprintln!("Coding agents cannot call AlwaysBot: {e}");
            }
            updates::watch(app.handle().clone());
            let handle = app.handle().clone();
            brief::watch(move |command| handle.state::<Link>().tell(command));
            let handle = app.handle().clone();
            watches::watch(move |command| handle.state::<Link>().tell(command));
            let handle = app.handle().clone();
            home::watch(move |command| handle.state::<Link>().tell(command));
            app.manage(PetMode(std::sync::Mutex::new(false)));
            app.manage(SettingsUnsaved::default());
            app.manage(voicesetup::Downloading::default());
            app.manage(pet::spawn(app.handle().clone()));
            app.manage(PetRefused::default());
            // Asked before the engine makes the memory, the sign of use.
            let new_install = paths.is_new_install();
            let start = pet::first_look(
                pet::remembered(&paths.home),
                new_install,
                new_install.then(native::unfit_for_pet).flatten(),
            );
            let pack = alwaysbot_core::character::chosen(&paths, &config.bot.character);
            let configured = look_of(&pack, &config);
            app.state::<PetLink>()
                .tell(pet::told(&pack, config.bot.pet_size));
            app.state::<PetLink>()
                .tell(pet::guests(&paths, &pack, config.bot.pet_size));
            app.state::<PetLink>()
                .tell(Input::Liveliness(Liveliness::new(config.bot.pet_activity)));
            app.state::<PetLink>()
                .tell(Input::Extras(pet_extras(&config)));
            app.state::<PetLink>()
                .tell(Input::Magic(config.bot.pet_puff));
            app.state::<PetLink>()
                .tell(Input::Placement(config.pet.clone()));
            app.state::<PetLink>()
                .tell(Input::Gestures(config.bot.pet_gestures));

            let handle = app.handle().clone();
            std::thread::spawn(move || {
                engine::run_blocking(paths, config, with_voice, commands, move |update| {
                    match update {
                        Update::Face(view) => {
                            handle.state::<PetLink>().tell(Input::Bot {
                                asleep: view.mood == "asleep",
                                quiet: view.dnd.is_some(),
                                busy: view.busy || view.talking || view.stoppable,
                                trick: view.trick,
                                mood: view.mood,
                                music: view.dance_to_music,
                                video: view.watching_video,
                                playing: view.media_playing,
                                asking: view.asking,
                            });
                            tray_follow(&handle, &view);
                            canvas::private(&handle, view.private);
                            let _ = handle.emit("face", view);
                        }
                        Update::Move(name) => {
                            if in_pet_mode(&handle) {
                                handle.state::<PetLink>().tell(Input::Move(name));
                            } else {
                                // The face has no limbs for a character's own
                                // move, so it joins in with a trick.
                                let _ = handle.emit("face-move", name);
                            }
                        }
                        Update::Chat(event) if canvas::took(&handle, &event) => {}
                        Update::Canvas(ask) => canvas::act(&handle, ask),
                        Update::Chat(event) => match &event {
                            // The sheet's text goes to the sheet only.
                            engine::ChatEvent::SheetText { text } => {
                                sheet::append(&handle, text);
                            }
                            engine::ChatEvent::SheetSource { label, url } => {
                                sheet::source(&handle, label, url);
                            }
                            engine::ChatEvent::Sheet { title } => {
                                sheet::start(&handle, title);
                                let _ = handle.emit("chat", event);
                            }
                            engine::ChatEvent::Done => {
                                sheet::finish(&handle);
                                let _ = handle.emit("chat", event);
                            }
                            _ => {
                                let _ = handle.emit("chat", event);
                            }
                        },
                        Update::MicLevel(level) => {
                            let _ = handle.emit_to("settings", "mic-level", level);
                        }
                        Update::MicHeard(outcome) => {
                            let _ = handle.emit_to("settings", "mic-heard", outcome);
                        }
                        Update::Show(view) => {
                            if let Err(e) = trust::open(&handle, view) {
                                eprintln!("{e}");
                            }
                        }
                        Update::VoicePreview(refused) => {
                            let _ = handle.emit_to("settings", "voice-preview", refused);
                        }
                        Update::PetMode => {
                            let app = handle.clone();
                            let _ = handle.run_on_main_thread(move || {
                                set_pet_mode(&app, !in_pet_mode(&app));
                            });
                        }
                        Update::Settings => {
                            let app = handle.clone();
                            let _ = handle.run_on_main_thread(move || {
                                if let Err(e) = show_settings(&app) {
                                    eprintln!("The settings window could not be opened: {e}");
                                }
                            });
                        }
                        Update::Renamed(name) => {
                            if let Some(window) = main_window(&handle) {
                                let _ = window.set_title(&name);
                            }
                            // An open settings window shows the new name too.
                            let _ = handle.emit_to("settings", "config-changed", ());
                        }
                        Update::Quit => {
                            let app = handle.clone();
                            let _ = handle.run_on_main_thread(move || quit_app(&app));
                        }
                        Update::Character(_) => {
                            let app = handle.clone();
                            let _ = handle.run_on_main_thread(move || character_chosen(&app));
                        }
                        Update::Stopped => {
                            let _ = std::fs::remove_file(&socket);
                            handle.state::<PetLink>().wait_until_gone();
                            handle.exit(0);
                        }
                    }
                });
            });

            app.manage(FaceWindow(std::sync::Mutex::new(FaceWindowState {
                size: FaceSize::load(&face_home),
                ..FaceWindowState::default()
            })));
            if let Some(window) = main_window(app.handle()) {
                let _ = window.set_title(&name);
                let _ = apply_face_window(&window, &app.state::<FaceWindow>());
                // The window is first shown here, at its fixed size. Shown
                // earlier, GTK maps it with invisible resize borders, GNOME
                // centers that smaller window, and the face then sits too
                // low for the chat to fit below it. Starting as a pet, the
                // face stays hidden unless the pet cannot appear.
                if start != pet::Start::Pet {
                    let _ = window.show();
                }
            }
            tray(app, &name)?;
            let wayland = control::on_wayland();
            let notices = Notices {
                hotkey: hotkeys(app, &keys, &ask_keys, wayland),
                window: wayland.then(|| WAYLAND_WINDOW.to_string()),
            };
            for line in notices.lines_for(start == pet::Start::Pet) {
                eprintln!("{line}");
            }
            app.manage(notices);
            let handle = app.handle().clone();
            let desktop = theme::watch(app.handle(), move |theme| {
                change_look(&handle, |look| look.desktop = theme);
            });
            let (choice, palette, sheet, hours) = configured;
            let state = theme::LookState::new(desktop, choice, palette, sheet, hours);
            tray_icon(app.handle(), state.look().theme);
            app.manage(CurrentLook(std::sync::Mutex::new(state)));
            match start {
                pet::Start::Pet => set_pet_mode(app.handle(), true),
                pet::Start::WindowBecause(reason) => pet_refused(app.handle(), &reason),
                pet::Start::Window => {}
            }
            if first_run {
                show_setup(app.handle())?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            send,
            settings_unsaved,
            close_settings,
            standing_answers,
            forget_standing,
            caught,
            choose,
            let_go,
            open_envelope,
            caught_bytes,
            caught_path,
            pet::pet_catching,
            sheet::sheet_now,
            sheet::show_sheet,
            sheet::sheet_close,
            sheet::sheet_pin,
            sheet::sheet_pin_kind,
            sheet::sheet_fit,
            sheet::sheet_resize,
            clipboard::copy_text,
            clipboard::clipboard_missing,
            sheet::sheet_save,
            sheet::sheet_open_link,
            sheet::sheet_open_source,
            sheet::open_note_link,
            pictures::picture,
            pictures::open_picture,
            chat_commands,
            answer,
            answer_agent,
            music_button,
            cancel,
            talk,
            toggle_mute,
            toggle_dnd,
            touch,
            composing,
            refresh,
            set_expanded,
            face_size,
            resize_face,
            zoom_face,
            set_click_areas,
            startup_notes,
            pet_refusal,
            take_pet_refusal,
            hide,
            get_settings,
            save_settings,
            mic_test,
            mic_test_stop,
            voice_page,
            voice_download,
            voice_download_stop,
            wake_record,
            wake_try,
            wake_finish,
            preview_voice,
            server_test,
            home_page,
            home_connect,
            home_pick,
            home_react,
            home_forget,
            brief_find,
            brief_test,
            brief_forget,
            open_settings,
            setup_scan,
            setup_download,
            setup_hello,
            check_service_key,
            connect_unsloth,
            setup_start_ollama,
            symbiont_set_up,
            open_known_page,
            setup_finish,
            open_setup,
            set_pet,
            restart_as_pet,
            pet_needs_restart,
            pet_mode,
            pet::pet_grab,
            pet::pet_hold_small,
            pet::pet_log,
            pet::pet_carry,
            pet::pet_hover,
            pet::pet_poke,
            pet::pet_drop,
            pet::pet_panel,
            pet::pet_ready,
            pet::pet_vanished,
            pet::pet_chat,
            pet::pet_chat_auto_hide,
            pet::pet_chat_height,
            pet::pet_chat_height_saved,
            pet::character,
            pet::pet_outputs,
            store::store_list,
            store::store_picture,
            store::store_try,
            store::store_add,
            store::store_remove,
            current_look,
            preview_look,
            automatic_units,
            automatic_clock,
            trust::open_trust,
            trust::activity_list,
            trust::activity_clear,
            trust::known_list,
            trust::known_edit,
            trust::known_delete,
            trust::known_pin,
            trust::known_restore,
            trust::known_accept,
            trust::backup_now,
            updates::update_status,
            updates::update_check_now,
            updates::update_download,
            canvas::canvas_now,
            canvas::canvas_do,
            canvas::canvas_means,
            canvas::canvas_say,
            canvas::canvas_to_chat,
            canvas::canvas_ask,
            canvas::canvas_offers,
            canvas::canvas_text,
            canvas::canvas_save,
            canvas::canvas_page,
            canvas::canvas_close,
            canvas::canvas_pin,
            canvas::canvas_resize,
            canvas::tiling::canvas_tile,
            canvas::items::canvas_export
        ])
        .build(tauri::generate_context!())
        .map(|app| {
            app.run(|_, event| {
                // Quitting from the menu, `--quit` or a quit request from
                // the system: the socket goes with the face.
                if let tauri::RunEvent::Exit = event {
                    if let Ok(paths) = Paths::discover() {
                        control::remove(&control::socket_path(&paths));
                        control::remove(&alwaysbot_core::agent_calls::socket_path(&paths));
                    }
                }
            })
        });
    if let Err(e) = result {
        eprintln!("AlwaysBot could not start its window: {e}");
        std::process::exit(1);
    }
}

/// Which of the pet's surprises and stunts the configuration allows.
fn pet_extras(config: &Config) -> Extras {
    Extras {
        surprises: config.bot.pet_surprises,
        stunts: config.bot.pet_stunts,
        visitors: config.bot.pet_visitors,
        sweat: config.bot.pet_sweat,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_startup_note_shows_once() {
        let lines = vec!["hotkeys are off".to_string(), "windows on top".to_string()];
        assert_eq!(new_notes(&lines, ""), lines);
        assert!(new_notes(&lines, &lines.join("\n")).is_empty());
        assert_eq!(
            new_notes(&lines, "hotkeys are off"),
            ["windows on top".to_string()]
        );
    }

    /// Each window may call exactly what its page's scripts name.
    #[test]
    fn every_window_may_call_what_its_page_uses_and_no_more() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let read = |path: String| {
            std::fs::read_to_string(root.join(&path)).unwrap_or_else(|e| panic!("{path}: {e}"))
        };
        let commands = read("commands.txt".to_string());
        let source = read("src/main.rs".to_string());
        let handler = source
            .split_once("generate_handler![")
            .and_then(|(_, rest)| rest.split_once(']'))
            .expect("the handler")
            .0;
        let handled: Vec<&str> = handler
            .split(',')
            .map(|name| name.trim().rsplit("::").next().unwrap_or_default())
            .filter(|name| !name.is_empty())
            .collect();
        assert_eq!(commands.lines().collect::<Vec<_>>(), handled);

        for (window, page) in [
            ("main", "index"),
            ("pet", "pet"),
            ("settings", "settings"),
            ("setup", "setup"),
            ("sheet", "sheet"),
            ("trust", "trust"),
            ("canvas", "canvas"),
        ] {
            let html = read(format!("ui/{page}.html"));
            let scripts: String = html
                .split("<script src=\"")
                .skip(1)
                .filter_map(|rest| rest.split_once('"'))
                .map(|(name, _)| read(format!("ui/{name}")))
                .collect();
            let wanted: Vec<String> = handled
                .iter()
                .filter(|name| {
                    ['"', '\'', '`']
                        .iter()
                        .any(|quote| scripts.contains(&format!("{quote}{name}{quote}")))
                })
                .map(|name| format!("allow-{}", name.replace('_', "-")))
                .collect();
            let capability: serde_json::Value =
                serde_json::from_str(&read(format!("capabilities/{window}.json"))).unwrap();
            assert_eq!(capability["windows"], serde_json::json!([window]));
            let mut allowed: Vec<String> = capability["permissions"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|name| name.as_str())
                .filter(|name| name.starts_with("allow-"))
                .map(str::to_string)
                .collect();
            let mut wanted = wanted;
            allowed.sort();
            wanted.sort();
            assert_eq!(allowed, wanted, "capabilities/{window}.json");
        }
    }
}
