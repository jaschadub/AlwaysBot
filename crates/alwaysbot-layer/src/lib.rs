//! Puts a GTK window on the overlay layer of a Wayland desktop that has the
//! layer-shell protocol (Hyprland, Sway, KDE Plasma and others; not GNOME).
//! A layer window stays above every other window, is never tiled, gets no
//! border, does not show up in window lists, and, unlike an ordinary
//! Wayland window, can be placed anywhere on the screen by the app itself,
//! which is what the roaming pet needs.
//!
//! The gtk-layer-shell library is loaded when first needed rather than
//! linked, so the app still starts where it is not installed; the pet then
//! says what is missing. Its Rust binding targets an older GTK than the one
//! the window toolkit uses, so the few calls needed are made here directly.

use std::ffi::{c_char, c_int, c_void, CString};
use std::sync::OnceLock;

use gtk::glib::object::ObjectType;
use libloading::Library;

/// The names the library goes by on common distributions.
const LIBRARY: [&str; 2] = ["libgtk-layer-shell.so.0", "libgtk-layer-shell.so"];

const LAYER_OVERLAY: c_int = 3;
const EDGE_LEFT: c_int = 0;
const EDGE_TOP: c_int = 2;
const KEYBOARD_ON_DEMAND: c_int = 2;

type IsSupported = unsafe extern "C" fn() -> c_int;
type WithWindow = unsafe extern "C" fn(*mut c_void);
type WithInt = unsafe extern "C" fn(*mut c_void, c_int);
type WithTwoInts = unsafe extern "C" fn(*mut c_void, c_int, c_int);
type WithText = unsafe extern "C" fn(*mut c_void, *const c_char);
type WithPointer = unsafe extern "C" fn(*mut c_void, *mut c_void);

struct Calls {
    is_supported: IsSupported,
    init_for_window: WithWindow,
    set_namespace: WithText,
    set_layer: WithInt,
    set_anchor: WithTwoInts,
    set_exclusive_zone: WithInt,
    set_margin: WithTwoInts,
    /// Added in gtk-layer-shell 0.6; older versions only have
    /// `set_keyboard_interactivity`, which takes the keyboard for good.
    set_keyboard_mode: Option<WithInt>,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    set_monitor: Option<WithPointer>,
    // Keeps the functions above valid.
    _library: Library,
}

fn calls() -> Result<&'static Calls, String> {
    static CALLS: OnceLock<Result<Calls, String>> = OnceLock::new();
    CALLS.get_or_init(load).as_ref().map_err(Clone::clone)
}

fn load() -> Result<Calls, String> {
    let mut errors = Vec::new();
    for name in LIBRARY {
        // SAFETY: loading gtk-layer-shell runs no initialization code that
        // could conflict with the GTK that is already loaded.
        match unsafe { Library::new(name) } {
            Ok(library) => return resolve(library),
            Err(e) => errors.push(e.to_string()),
        }
    }
    Err(format!(
        "the gtk-layer-shell library is not installed ({})",
        errors.join("; ")
    ))
}

fn resolve(library: Library) -> Result<Calls, String> {
    // SAFETY: each symbol is looked up with the C signature declared in
    // gtk-layer-shell.h (enums are C ints, gboolean is a C int).
    unsafe {
        let get = |name: &[u8]| -> Result<*const c_void, String> {
            library
                .get::<*const c_void>(name)
                .map(|symbol| *symbol)
                .map_err(|e| e.to_string())
        };
        let calls = Calls {
            is_supported: std::mem::transmute::<*const c_void, IsSupported>(get(
                b"gtk_layer_is_supported\0",
            )?),
            init_for_window: std::mem::transmute::<*const c_void, WithWindow>(get(
                b"gtk_layer_init_for_window\0",
            )?),
            set_namespace: std::mem::transmute::<*const c_void, WithText>(get(
                b"gtk_layer_set_namespace\0",
            )?),
            set_layer: std::mem::transmute::<*const c_void, WithInt>(get(
                b"gtk_layer_set_layer\0",
            )?),
            set_anchor: std::mem::transmute::<*const c_void, WithTwoInts>(get(
                b"gtk_layer_set_anchor\0",
            )?),
            set_exclusive_zone: std::mem::transmute::<*const c_void, WithInt>(get(
                b"gtk_layer_set_exclusive_zone\0",
            )?),
            set_margin: std::mem::transmute::<*const c_void, WithTwoInts>(get(
                b"gtk_layer_set_margin\0",
            )?),
            set_keyboard_mode: get(b"gtk_layer_set_keyboard_mode\0")
                .ok()
                .map(|f| std::mem::transmute::<*const c_void, WithInt>(f)),
            set_monitor: get(b"gtk_layer_set_monitor\0")
                .ok()
                .map(|f| std::mem::transmute::<*const c_void, WithPointer>(f)),
            _library: library,
        };
        Ok(calls)
    }
}

/// Whether this desktop can show layer windows. Call it from the GTK thread
/// once GTK is running.
pub fn supported() -> Result<(), String> {
    let calls = calls()?;
    // SAFETY: takes no arguments and only reads GTK's display.
    if unsafe { (calls.is_supported)() } != 0 {
        Ok(())
    } else {
        Err("this desktop does not offer the layer-shell protocol".to_string())
    }
}

/// Turns `window` into a layer window on the overlay layer, placed from
/// the top left corner of the screen (see [`move_to`]), that takes the
/// keyboard only when clicked and pushes nothing aside. Call it from the GTK
/// thread before the window is shown; a window that was already realized is
/// unrealized first.
pub fn make_layer(window: &gtk::Window, namespace: &str) -> Result<(), String> {
    use gtk::prelude::WidgetExt;

    supported()?;
    let calls = calls()?;
    if window.is_visible() {
        window.hide();
    }
    if window.is_realized() {
        window.unrealize();
    }
    let namespace = CString::new(namespace).map_err(|e| e.to_string())?;
    let raw = window.as_ptr().cast::<c_void>();
    // SAFETY: `raw` is a live GtkWindow owned by `window` for the whole
    // call, it is not mapped, and this runs on the GTK thread as the
    // library requires. gtk-layer-shell copies the namespace.
    unsafe {
        (calls.init_for_window)(raw);
        (calls.set_namespace)(raw, namespace.as_ptr());
        (calls.set_layer)(raw, LAYER_OVERLAY);
        (calls.set_anchor)(raw, EDGE_LEFT, 1);
        (calls.set_anchor)(raw, EDGE_TOP, 1);
        // -1: measure from the screen's corner, not from beside a panel,
        // and move nothing out of the way.
        (calls.set_exclusive_zone)(raw, -1);
        if let Some(set_keyboard_mode) = calls.set_keyboard_mode {
            set_keyboard_mode(raw, KEYBOARD_ON_DEMAND);
        }
    }
    Ok(())
}

/// Places a window made by [`make_layer`] this far from the screen's top
/// left corner, in logical pixels. Call it from the GTK thread.
pub fn move_to(window: &gtk::Window, left: i32, top: i32) -> Result<(), String> {
    let calls = calls()?;
    let raw = window.as_ptr().cast::<c_void>();
    // SAFETY: as in `make_layer`; the window is a layer window by now.
    unsafe {
        (calls.set_margin)(raw, EDGE_LEFT, left);
        (calls.set_margin)(raw, EDGE_TOP, top);
    }
    Ok(())
}

/// Puts a window made by [`make_layer`] on `monitor`; `None` leaves the
/// choice to the desktop (the focused monitor, when it is shown). A window
/// that shows is shown again there. Call it from the GTK thread.
#[cfg(target_os = "linux")]
pub fn set_monitor(
    window: &gtk::Window,
    monitor: Option<&gtk::gdk::Monitor>,
) -> Result<(), String> {
    let calls = calls()?;
    let set_monitor = calls
        .set_monitor
        .ok_or("this gtk-layer-shell cannot choose a monitor")?;
    let raw = window.as_ptr().cast::<c_void>();
    let monitor = monitor.map_or(std::ptr::null_mut(), |m| m.as_ptr().cast::<c_void>());
    // SAFETY: as in `make_layer`; `monitor` is a live GdkMonitor owned by
    // the display for the whole call, or null, which the library takes as
    // "the desktop decides".
    unsafe { set_monitor(raw, monitor) };
    Ok(())
}

/// Not on Linux: there is no layer shell to put the window on a monitor
/// with.
#[cfg(not(target_os = "linux"))]
pub fn set_monitor(
    _window: &gtk::Window,
    _monitor: Option<&gtk::gdk::Monitor>,
) -> Result<(), String> {
    Err("choosing the pet's monitor is not available on this system yet".to_string())
}
