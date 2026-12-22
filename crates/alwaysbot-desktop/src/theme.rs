//! Light or dark, as the desktop is set or as the user chose, and the
//! chat's accent colors (see `alwaysbot_core::look`).
//!
//! The desktop's own choice is followed as it changes. On Linux it is read
//! from the GNOME interface settings that GTK and most desktops (Ubuntu's
//! included) keep, through GIO in this process; when nothing has been
//! chosen the face stays dark, as it always was. On a Mac the system's
//! appearance is asked from the main window.

#[cfg(target_os = "linux")]
use std::cell::RefCell;

use alwaysbot_core::hours::Hours;
use alwaysbot_core::look::{Palette, ThemeChoice};
#[cfg(target_os = "linux")]
use gtk::gio;
#[cfg(target_os = "linux")]
use gtk::prelude::SettingsExt;
use tauri::AppHandle;

#[cfg(target_os = "linux")]
const SCHEMA: &str = "org.gnome.desktop.interface";

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Dark,
    Light,
}

impl Theme {
    /// The same for a window's own frame (title bar), so a window with a
    /// title bar does not wear the light system frame over dark pages.
    pub fn frame(self) -> tauri::Theme {
        match self {
            Theme::Dark => tauri::Theme::Dark,
            Theme::Light => tauri::Theme::Light,
        }
    }
}

/// On Windows, forcing a theme makes the window stop receiving system
/// appearance changes. Keep the undecorated face as the system observer,
/// even while a manual preference overrides the colors drawn by its page.
pub fn follows_system(label: &str) -> bool {
    cfg!(windows) && label == "main"
}

/// What a desktop's settings say. `color_scheme` is the newer, explicit
/// choice ("prefer-dark", "prefer-light" or "default"); otherwise a GTK
/// theme named for darkness counts. Values the user never set are `None`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn pick(color_scheme: Option<&str>, gtk_theme: Option<&str>) -> Theme {
    match color_scheme {
        Some("prefer-dark") => return Theme::Dark,
        Some("prefer-light") => return Theme::Light,
        _ => {}
    }
    match gtk_theme.map(str::to_lowercase) {
        Some(name) if name.contains("dark") => Theme::Dark,
        Some(name) if !name.is_empty() => Theme::Light,
        _ => Theme::Dark,
    }
}

#[cfg(target_os = "linux")]
/// A key's value when the user (or their distribution) chose one.
fn chosen(settings: &gio::Settings, schema: &gio::SettingsSchema, key: &str) -> Option<String> {
    if !schema.has_key(key) {
        return None;
    }
    let value = settings
        .user_value(key)
        .or_else(|| settings.default_value(key))?;
    let text = value.str()?.to_string();
    // The schema's own default for the theme name says nothing.
    let untouched = settings.user_value(key).is_none() && key == "gtk-theme";
    (!untouched).then_some(text)
}

#[cfg(target_os = "linux")]
fn read(settings: &gio::Settings, schema: &gio::SettingsSchema) -> Theme {
    pick(
        chosen(settings, schema, "color-scheme").as_deref(),
        chosen(settings, schema, "gtk-theme").as_deref(),
    )
}

/// What the pages need to look right: light or dark now, both themes'
/// tints, so a change of theme needs no new colors, the Info Sheet's style
/// and how times are written.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Look {
    pub theme: Theme,
    pub palette: Palette,
    pub sheet: &'static str,
    /// How the chat writes times: "12h" or "24h".
    pub clock: &'static str,
}

/// What decides the look: the desktop's own theme and the user's choices.
#[derive(Debug, Clone, PartialEq)]
pub struct LookState {
    pub desktop: Theme,
    pub choice: ThemeChoice,
    pub palette: Palette,
    /// The Info Sheet's style, already worked out from the user's choice
    /// and the character's (`alwaysbot_core::sheet_style::resolve`).
    pub sheet: &'static str,
    pub hours: Hours,
}

impl LookState {
    pub fn new(
        desktop: Theme,
        choice: ThemeChoice,
        palette: Palette,
        sheet: &'static str,
        hours: Hours,
    ) -> Self {
        Self {
            desktop,
            choice,
            palette,
            sheet,
            hours,
        }
    }

    pub fn look(&self) -> Look {
        Look {
            theme: resolve(self.choice, self.desktop),
            palette: self.palette.clone(),
            sheet: self.sheet,
            clock: match self.hours {
                Hours::Twelve => "12h",
                Hours::TwentyFour => "24h",
            },
        }
    }
}

/// The theme the windows take.
pub fn resolve(choice: ThemeChoice, desktop: Theme) -> Theme {
    match choice {
        ThemeChoice::System => desktop,
        ThemeChoice::Light => Theme::Light,
        ThemeChoice::Dark => Theme::Dark,
    }
}

#[cfg(target_os = "linux")]
thread_local! {
    // Keeps the settings object, and with it the change watch, alive.
    static WATCHED: RefCell<Option<gio::Settings>> = const { RefCell::new(None) };
}

/// The desktop's choice now, and calls `changed` whenever it changes. Call
/// it from the GTK thread. Without the GNOME settings the face stays dark.
#[cfg(target_os = "linux")]
pub fn watch(_app: &AppHandle, changed: impl Fn(Theme) + 'static) -> Theme {
    let Some(schema) =
        gio::SettingsSchemaSource::default().and_then(|source| source.lookup(SCHEMA, true))
    else {
        return Theme::Dark;
    };
    let settings = gio::Settings::new(SCHEMA);
    let now = read(&settings, &schema);
    let last = std::cell::Cell::new(now);
    settings.connect_changed(None, move |settings, key| {
        if key != "color-scheme" && key != "gtk-theme" {
            return;
        }
        let theme = read(settings, &schema);
        if theme != last.replace(theme) {
            changed(theme);
        }
    });
    WATCHED.with(|watched| *watched.borrow_mut() = Some(settings));
    now
}

/// The system's appearance now, and calls `changed` whenever it changes.
/// The main window hears about changes; without it the face stays dark.
/// The same on Windows, where the window follows the system's app mode.
#[cfg(any(target_os = "macos", windows))]
pub fn watch(app: &AppHandle, changed: impl Fn(Theme) + Send + Sync + 'static) -> Theme {
    use tauri::{Manager, WindowEvent};

    let Some(window) = app.get_webview_window("main") else {
        return Theme::Dark;
    };
    let now = from_system(window.theme().ok());
    let last = std::sync::Mutex::new(now);
    window.on_window_event(move |event| {
        if let WindowEvent::ThemeChanged(theme) = event {
            let theme = from_system(Some(*theme));
            let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
            if *last != theme {
                *last = theme;
                changed(theme);
            }
        }
    });
    now
}

#[cfg(any(target_os = "macos", windows))]
fn from_system(theme: Option<tauri::Theme>) -> Theme {
    match theme {
        Some(tauri::Theme::Light) => Theme::Light,
        _ => Theme::Dark,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn the_windows_theme_observer_is_never_pinned_to_a_frame_color() {
        assert!(follows_system("main"));
        assert!(!follows_system("settings"));
        assert!(!follows_system("setup"));
    }

    #[test]
    fn the_explicit_choice_wins() {
        assert_eq!(pick(Some("prefer-light"), Some("Yaru-dark")), Theme::Light);
        assert_eq!(pick(Some("prefer-dark"), Some("Yaru")), Theme::Dark);
    }

    #[test]
    fn otherwise_the_theme_name_tells() {
        assert_eq!(pick(Some("default"), Some("Yaru")), Theme::Light);
        assert_eq!(pick(Some("default"), Some("Adwaita-dark")), Theme::Dark);
        assert_eq!(pick(None, Some("Yaru-blue-dark")), Theme::Dark);
    }

    #[test]
    fn the_users_choice_beats_the_desktop() {
        assert_eq!(resolve(ThemeChoice::System, Theme::Light), Theme::Light);
        assert_eq!(resolve(ThemeChoice::Dark, Theme::Light), Theme::Dark);
        assert_eq!(resolve(ThemeChoice::Light, Theme::Dark), Theme::Light);
    }

    #[test]
    fn a_new_time_format_changes_the_look() {
        let mut state = LookState::new(
            Theme::Dark,
            ThemeChoice::System,
            alwaysbot_core::look::palette("#35b8a6", "#35b8a6"),
            "plain",
            Hours::Twelve,
        );
        let before = state.look();
        assert_eq!(before.clock, "12h");
        state.hours = Hours::TwentyFour;
        assert_eq!(state.look().clock, "24h");
        assert_ne!(state.look(), before);
    }

    #[test]
    fn nothing_chosen_stays_dark() {
        assert_eq!(pick(None, None), Theme::Dark);
        assert_eq!(pick(Some("default"), None), Theme::Dark);
        assert_eq!(pick(None, Some("")), Theme::Dark);
    }
}
