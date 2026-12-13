//! Linux: GTK input regions and Wayland's overlay layer.

use gtk::cairo::{RectangleInt, Region};
use gtk::prelude::{Cast, GtkWindowExt, WidgetExt};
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
    alwaysbot_layer::make_layer(gtk_window.upcast_ref(), "alwaysbot-pet")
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
