//! Where the windows on a Mac's screens are, from Core Graphics' window
//! list. Reading where windows are and who owns them needs no permission;
//! only their titles would (screen recording), and those are not read.

use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_graphics::{CGWindowListCopyWindowInfo, CGWindowListOption};

/// A window that shows on a screen, in points from the top left corner of
/// the main screen.
#[derive(Debug, Clone, PartialEq)]
pub struct OnScreen {
    /// The window's number, which stays the same while it is moved.
    pub id: u64,
    /// The process that owns it.
    pub pid: i64,
    /// 0 for ordinary windows; the menu bar, the Dock and floating panels
    /// sit on higher layers.
    pub layer: i64,
    /// 0 for a window that cannot be seen.
    pub alpha: f64,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

type Info = CFDictionary<CFString, CFType>;

fn number(info: &Info, key: &'static str) -> Option<f64> {
    let value = info.get(&CFString::from_static_str(key))?;
    value.downcast::<CFNumber>().ok()?.as_f64()
}

fn read(info: &Info) -> Option<OnScreen> {
    let bounds = info
        .get(&CFString::from_static_str("kCGWindowBounds"))?
        .downcast::<CFDictionary>()
        .ok()?;
    // SAFETY: Core Graphics documents a window's bounds as a dictionary
    // from the strings X, Y, Width and Height to numbers.
    let bounds: &Info = unsafe { bounds.cast_unchecked() };
    Some(OnScreen {
        id: number(info, "kCGWindowNumber")? as u64,
        pid: number(info, "kCGWindowOwnerPID")? as i64,
        layer: number(info, "kCGWindowLayer").unwrap_or(0.0) as i64,
        alpha: number(info, "kCGWindowAlpha").unwrap_or(1.0),
        x: number(bounds, "X")?,
        y: number(bounds, "Y")?,
        width: number(bounds, "Width")?,
        height: number(bounds, "Height")?,
    })
}

/// The windows on the screens now, from the frontmost to the backmost.
/// Empty when Core Graphics gives no list.
pub fn windows() -> Vec<OnScreen> {
    let options =
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(list) = CGWindowListCopyWindowInfo(options, 0) else {
        return Vec::new();
    };
    let infos: Vec<CFRetained<CFType>> = {
        // SAFETY: Core Graphics documents the window list as an array of
        // dictionaries, which are Core Foundation objects.
        let list = unsafe { list.cast_unchecked::<CFType>() };
        list.to_vec()
    };
    infos
        .into_iter()
        .filter_map(|info| info.downcast::<CFDictionary>().ok())
        .filter_map(|info| {
            // SAFETY: each window's dictionary has string keys and Core
            // Foundation values.
            let info: &Info = unsafe { info.cast_unchecked() };
            read(info)
        })
        .collect()
}
