//! Light or dark, as the desktop is set. Read from the GNOME interface
//! settings that GTK and most desktops (Ubuntu's included) keep, through
//! GIO in this process, and followed as they change. When nothing has been
//! chosen the face stays dark, as it always was.

use std::cell::RefCell;

use gtk::gio;
use gtk::prelude::SettingsExt;

const SCHEMA: &str = "org.gnome.desktop.interface";

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Dark,
    Light,
}

/// What a desktop's settings say. `color_scheme` is the newer, explicit
/// choice ("prefer-dark", "prefer-light" or "default"); otherwise a GTK
/// theme named for darkness counts. Values the user never set are `None`.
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

fn read(settings: &gio::Settings, schema: &gio::SettingsSchema) -> Theme {
    pick(
        chosen(settings, schema, "color-scheme").as_deref(),
        chosen(settings, schema, "gtk-theme").as_deref(),
    )
}

thread_local! {
    // Keeps the settings object, and with it the change watch, alive.
    static WATCHED: RefCell<Option<gio::Settings>> = const { RefCell::new(None) };
}

/// The desktop's choice now, and calls `changed` whenever it changes. Call
/// it from the GTK thread. Without the GNOME settings the face stays dark.
pub fn watch(changed: impl Fn(Theme) + 'static) -> Theme {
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn nothing_chosen_stays_dark() {
        assert_eq!(pick(None, None), Theme::Dark);
        assert_eq!(pick(Some("default"), None), Theme::Dark);
        assert_eq!(pick(None, Some("")), Theme::Dark);
    }
}
