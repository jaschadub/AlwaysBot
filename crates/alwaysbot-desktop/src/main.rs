//! AlwaysBot's face as a small window that floats on the desktop and opens
//! into a chat.

mod engine;
mod settings;

use alwaysbot_core::paths::Paths;
use alwaysbot_core::Config;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

use crate::engine::{Command, Update};
use crate::settings::{Choices, Settings};

/// The window with only the face, and with the chat open.
const FACE_SIZE: (f64, f64) = (240.0, 250.0);
const CHAT_SIZE: (f64, f64) = (360.0, 600.0);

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

#[tauri::command]
fn refresh(link: State<'_, Link>) {
    link.tell(Command::Refresh);
}

/// Grows the window for the chat or shrinks it back to the face.
#[tauri::command]
fn set_expanded(window: WebviewWindow, expanded: bool) -> Result<(), String> {
    let (width, height) = if expanded { CHAT_SIZE } else { FACE_SIZE };
    window
        .set_size(LogicalSize::new(width, height))
        .map_err(|e| e.to_string())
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
}

fn load_config() -> Result<(Paths, Config), String> {
    let paths = Paths::discover().map_err(|e| e.to_string())?;
    let config = Config::load(&paths.config()).map_err(|e| e.to_string())?;
    Ok((paths, config))
}

#[tauri::command]
fn get_settings() -> Result<SettingsPage, String> {
    let (_, config) = load_config()?;
    Ok(SettingsPage {
        settings: Settings::from_config(&config),
        choices: Choices::all(),
    })
}

/// Saves the settings and restarts the bot's engine with them.
#[tauri::command]
fn save_settings(link: State<'_, Link>, settings: Settings) -> Result<(), String> {
    let (paths, mut config) = load_config()?;
    settings.apply(&mut config)?;
    config.save(&paths.config()).map_err(|e| e.to_string())?;
    link.tell(Command::Reload);
    Ok(())
}

#[tauri::command]
fn open_settings(app: AppHandle) -> Result<(), String> {
    show_settings(&app).map_err(|e| e.to_string())
}

fn show_settings(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("settings") {
        window.show()?;
        return window.set_focus();
    }
    WebviewWindowBuilder::new(app, "settings", WebviewUrl::App("settings.html".into()))
        .title("AlwaysBot settings")
        .inner_size(480.0, 700.0)
        .min_inner_size(380.0, 420.0)
        .build()?;
    Ok(())
}

fn main_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window("main")
}

fn show_or_hide(app: &AppHandle) {
    let Some(window) = main_window(app) else {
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
    if let Some(window) = main_window(app) {
        let _ = window.show();
        let _ = window.set_focus();
    }
    let _ = app.emit("open-chat", ());
}

fn tray(app: &tauri::App, name: &str) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show or hide", true, None::<&str>)?;
    let chat = MenuItem::with_id(app, "chat", "Open chat", true, None::<&str>)?;
    let dnd = MenuItem::with_id(app, "dnd", "Do not disturb on/off", true, None::<&str>)?;
    let mute = MenuItem::with_id(app, "mute", "Microphone on/off", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "Settings…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &chat, &dnd, &mute, &settings, &quit])?;

    let mut tray = TrayIconBuilder::new()
        .tooltip(name)
        .menu(&menu)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_or_hide(app),
            "chat" => open_chat(app),
            "dnd" => app.state::<Link>().tell(Command::ToggleDnd),
            "mute" => app.state::<Link>().tell(Command::ToggleMute),
            "settings" => {
                if let Err(e) = show_settings(app) {
                    eprintln!("The settings window could not be opened: {e}");
                }
            }
            // The engine saves the chat's summary, then the app exits.
            "quit" => app.state::<Link>().tell(Command::Quit),
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/// Makes the bot listen when the hotkey is pressed in any window. A hotkey
/// that cannot be had (taken, or no support on this desktop) is no reason
/// not to start.
fn hotkey(app: &tauri::App, keys: &str) {
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

    if keys.trim().is_empty() {
        return;
    }
    let plugin = tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                app.state::<Link>().tell(Command::Talk);
            }
        })
        .build();
    let registered = app
        .handle()
        .plugin(plugin)
        .map_err(|e| e.to_string())
        .and_then(|()| {
            app.global_shortcut()
                .register(keys.trim())
                .map_err(|e| e.to_string())
        });
    if let Err(e) = registered {
        eprintln!("The hotkey \"{keys}\" is not available: {e}");
    }
}

fn main() {
    let result =
        tauri::Builder::default()
            .setup(|app| {
                let paths = Paths::discover()?;
                let config = Config::load(&paths.config())?;
                let name = config.bot.name.clone();
                let keys = config.voice.hotkey.clone();

                let with_voice = !std::env::args().any(|arg| arg == "--no-voice");

                let (commands_in, commands) = unbounded_channel();
                app.manage(Link(commands_in));

                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    engine::run_blocking(paths, config, with_voice, commands, move |update| {
                        match update {
                            Update::Face(view) => {
                                let _ = handle.emit("face", view);
                            }
                            Update::Chat(event) => {
                                let _ = handle.emit("chat", event);
                            }
                            Update::Stopped => handle.exit(0),
                        }
                    });
                });

                if let Some(window) = main_window(app.handle()) {
                    let _ = window.set_title(&name);
                }
                tray(app, &name)?;
                hotkey(app, &keys);
                Ok(())
            })
            .invoke_handler(tauri::generate_handler![
                send,
                cancel,
                talk,
                toggle_mute,
                toggle_dnd,
                touch,
                composing,
                refresh,
                set_expanded,
                hide,
                get_settings,
                save_settings,
                open_settings
            ])
            .run(tauri::generate_context!());
    if let Err(e) = result {
        eprintln!("AlwaysBot could not start its window: {e}");
        std::process::exit(1);
    }
}
