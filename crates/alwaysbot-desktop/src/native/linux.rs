//! Linux: GTK input regions and Wayland's overlay layer.

use gtk::cairo::{RectangleInt, Region};
use gtk::prelude::{Cast, GtkWindowExt, ObjectExt, WidgetExt};
use tauri::WebviewWindow;

use crate::pet::Frame;
use crate::Area;

/// Lets clicks through the window everywhere except in `areas`; `None`
/// makes the whole window take them again.
pub fn set_click_areas(window: &WebviewWindow, areas: Option<Vec<Area>>) -> tauri::Result<()> {
    let target = window.clone();
    window.run_on_main_thread(move || {
        let Ok(gtk_window) = target.gtk_window() else {
            return;
        };
        let Some(areas) = areas else {
            gtk_window.input_shape_combine_region(None);
            return;
        };
        let rectangles: Vec<RectangleInt> = areas
            .iter()
            .map(|area| {
                RectangleInt::new(
                    area.x.floor() as i32,
                    area.y.floor() as i32,
                    area.width.ceil() as i32 + 1,
                    area.height.ceil() as i32 + 1,
                )
            })
            .collect();
        let region = Region::create_rectangles(&rectangles);
        gtk_window.input_shape_combine_region(Some(&region));
    })
}

/// Makes the pet's window one that stays above all others. On Wayland it
/// goes on the overlay layer; on X11 being kept on top is enough. Call it
/// on the main thread, before the window first shows.
pub fn make_overlay(window: &WebviewWindow, wayland: bool) -> Result<(), String> {
    if !wayland {
        return Ok(());
    }
    let gtk_window = window.gtk_window().map_err(|e| e.to_string())?;
    alwaysbot_layer::make_layer(gtk_window.upcast_ref(), "alwaysbot-pet")?;
    redraw_after_first_map(gtk_window.upcast_ref());
    Ok(())
}

/// Why the pet would look wrong here though its window would open, checked
/// before a new install starts as the pet: on X11 without a compositor
/// nothing can be see-through, and the pet would roam in a black box.
pub fn unfit_for_pet() -> Option<String> {
    if crate::control::on_wayland() || crate::control::on_xwayland() {
        return None;
    }
    let composited = gtk::gdk::Screen::default().is_none_or(|screen| screen.is_composited());
    (!composited).then(|| {
        "this desktop runs no compositor (picom is one), so the pet would roam in a black box"
            .to_string()
    })
}

/// Shows a new layer window a second time right after it first appears.
///
/// The first time a new layer window maps, GTK never draws it: the
/// compositor configures the surface, but no frame is ever attached, so the
/// pet roams unseen until the window is hidden and shown again (which is
/// why switching pet mode or Show/Hide a few times brought it back). Seen
/// with GTK 3.24.41 and gtk-layer-shell 0.8.2 on wlroots and Hyprland.
/// Unmapping and mapping once more, from the main loop just after the first
/// map, makes GTK draw; nothing was on screen yet, so nothing flickers.
fn redraw_after_first_map(window: &gtk::Window) {
    use gtk::glib;

    let handler = std::rc::Rc::new(std::cell::Cell::new(None::<glib::SignalHandlerId>));
    let first = handler.clone();
    let id = window.connect_map(move |window| {
        if let Some(id) = first.take() {
            window.disconnect(id);
        }
        let window = window.clone();
        glib::idle_add_local_once(move || {
            if window.is_visible() {
                window.hide();
                window.show();
            }
        });
    });
    handler.set(Some(id));
}

/// Moves and sizes a window on Wayland's overlay layer: it takes the size
/// GTK asks for, and its place from its margins.
pub fn place_on_layer(window: &WebviewWindow, resized: bool, frame: Frame) {
    let target = window.clone();
    let _ = window.run_on_main_thread(move || {
        let Ok(gtk_window) = target.gtk_window() else {
            return;
        };
        if resized {
            gtk_window.set_size_request(frame.width, frame.height);
            gtk_window.resize(frame.width, frame.height);
        }
        let _ = alwaysbot_layer::move_to(gtk_window.upcast_ref(), frame.left, frame.top);
    });
}

/// Nothing to set up for the app as a whole.
pub fn prepare_app(_app: &mut tauri::App) {}

/// Adds the user's own program folders to `PATH` when the desktop left
/// them out (see [`alwaysbot_core::user_path`]). Call it first thing,
/// before any other thread starts.
pub fn adopt_login_path() {
    alwaysbot_core::user_path::adopt();
}
