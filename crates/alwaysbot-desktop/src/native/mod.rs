//! What the windows do differently on each system: which parts of a window
//! take clicks, and how the pet's window stays above the others.
//!
//! On Linux the window toolkit is GTK, so clicks are shaped with GTK input
//! regions and the pet uses Wayland's overlay layer where there is one. On
//! a Mac there is no input region: the window is told to let every click
//! through whenever the pointer is outside the areas that take them, and
//! Windows does the same.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(any(target_os = "macos", windows))]
mod watched;

use crate::Area;

/// Whether the point `x`, `y`, in the page's own units, is in one of the
/// areas. `None` stands for the whole window. Linux leaves this to GTK.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub fn takes_click(areas: Option<&[Area]>, x: f64, y: f64) -> bool {
    match areas {
        None => true,
        Some(areas) => areas.iter().any(|area| {
            x >= area.x.floor()
                && y >= area.y.floor()
                && x < area.x.floor() + area.width.ceil() + 1.0
                && y < area.y.floor() + area.height.ceil() + 1.0
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_lands_only_in_an_area() {
        let areas = [Area {
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 40.0,
        }];
        assert!(takes_click(Some(&areas), 10.0, 20.0));
        assert!(takes_click(Some(&areas), 40.5, 60.5));
        assert!(!takes_click(Some(&areas), 9.0, 30.0));
        assert!(!takes_click(Some(&areas), 20.0, 62.0));
        assert!(!takes_click(Some(&[]), 20.0, 30.0));
        assert!(takes_click(None, -5.0, 900.0));
    }
}
