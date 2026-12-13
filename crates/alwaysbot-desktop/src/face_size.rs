//! How big the face window is: the face scales as a whole (the page is
//! zoomed, so it is drawn afresh at the new size and stays sharp), the open
//! chat takes any width and height. Both are remembered across restarts.
//!
//! Only plain sizes live here; applying them to the window is done in
//! main.rs with Tauri's own calls, which work the same on every desktop.

use std::path::Path;

/// The window with only the face at its usual size, and with the chat open.
pub const FACE: Size = Size::new(240.0, 250.0);
pub const CHAT: Size = Size::new(360.0, 600.0);

/// How small and how large the face may get.
pub const SCALE_MIN: f64 = 0.75;
pub const SCALE_MAX: f64 = 2.5;

/// The open chat's smallest size: the buttons and the message box still fit.
pub const CHAT_MIN: Size = Size::new(300.0, 400.0);

/// The file the sizes are kept in. A window size is not configuration, and
/// older builds should not see it, so it is not in config.toml.
const FILE: &str = "face-size";

/// A width and height in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

impl Size {
    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }

    fn times(self, factor: f64) -> Self {
        Self::new(self.width * factor, self.height * factor)
    }

    /// As large as either in each direction.
    pub fn union(self, other: Self) -> Self {
        Self::new(self.width.max(other.width), self.height.max(other.height))
    }

    fn rounded(self) -> Self {
        Self::new(self.width.round(), self.height.round())
    }
}

/// The sizes the user chose.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct FaceSize {
    /// The face's size against the usual one: 1 is 240 by 250.
    pub scale: f64,
    /// The window's size with the chat open.
    pub chat: Size,
}

impl Default for FaceSize {
    fn default() -> Self {
        Self {
            scale: 1.0,
            chat: CHAT,
        }
    }
}

/// Keeps a scale within bounds, and the screen when it is known. Anything
/// that is not a number is the usual size.
pub fn clamp_scale(scale: f64, screen: Option<Size>) -> f64 {
    if !scale.is_finite() {
        return 1.0;
    }
    let mut most = SCALE_MAX;
    if let Some(screen) = screen {
        let fits = (screen.width / FACE.width).min(screen.height / FACE.height);
        most = most.min(fits.max(SCALE_MIN));
    }
    // Whole percents, so the saved file and the zoom agree.
    (scale.clamp(SCALE_MIN, most) * 100.0).round() / 100.0
}

/// The face's scale for a window dragged to `wanted`. The face keeps its
/// shape, so the direction the window was pulled further decides.
pub fn scale_for(wanted: Size, screen: Option<Size>) -> f64 {
    let scale = (wanted.width / FACE.width).max(wanted.height / FACE.height);
    clamp_scale(scale, screen)
}

/// Keeps the chat's size within bounds and the screen.
pub fn clamp_chat(wanted: Size, screen: Option<Size>) -> Size {
    let number = |value: f64, usual: f64| if value.is_finite() { value } else { usual };
    let mut size = Size::new(
        number(wanted.width, CHAT.width).max(CHAT_MIN.width),
        number(wanted.height, CHAT.height).max(CHAT_MIN.height),
    );
    if let Some(screen) = screen {
        size.width = size.width.min(screen.width.max(CHAT_MIN.width));
        size.height = size.height.min(screen.height.max(CHAT_MIN.height));
    }
    size.rounded()
}

/// The chat's size where the app cannot see or set where its window is
/// (Wayland). The desktop places a new window in the middle of the
/// screen, such as GNOME does, and a window that grows keeps its top left
/// corner, so a chat taller than the room below the face's top runs off
/// the bottom with its input box. `work_height` is the height apps may use
/// on the monitor, `face_height` the face window's.
pub fn fit_below_centered(chat: Size, work_height: f64, face_height: f64) -> Size {
    if !work_height.is_finite() || work_height <= 0.0 {
        return chat;
    }
    let room = (work_height + face_height) / 2.0;
    Size::new(chat.width, chat.height.min(room.max(CHAT_MIN.height))).rounded()
}

/// GNOME's top bar, in logical pixels, with a little room to spare.
const GNOME_TOP_BAR: f64 = 40.0;

/// The work area's height without the desktop's panels, where the desktop
/// gave the whole monitor (`gnome_whole`: GNOME on Wayland, which keeps its
/// top bar to itself).
pub fn without_panels(height: f64, gnome_whole: bool) -> f64 {
    if gnome_whole {
        (height - GNOME_TOP_BAR).max(0.0)
    } else {
        height
    }
}

impl FaceSize {
    /// The window's size with only the face.
    pub fn face_window(&self) -> Size {
        FACE.times(self.scale).rounded()
    }

    /// The window's size for the face or for the chat.
    pub fn window(&self, expanded: bool) -> Size {
        if expanded {
            self.chat
        } else {
            self.face_window()
        }
    }

    /// How much the page is zoomed: the face scales, the chat does not.
    pub fn zoom(&self, expanded: bool) -> f64 {
        if expanded {
            1.0
        } else {
            self.scale
        }
    }

    /// Reads what was saved; anything missing or broken is the usual size.
    pub fn load(home: &Path) -> Self {
        std::fs::read_to_string(home.join(FILE))
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    /// Saves the sizes, or forgets them when both are the usual ones.
    pub fn save(&self, home: &Path) -> std::io::Result<()> {
        let file = home.join(FILE);
        if *self == Self::default() {
            return match std::fs::remove_file(file) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                other => other,
            };
        }
        alwaysbot_core::private::write(&file, self.text())
    }

    fn text(&self) -> String {
        format!(
            "scale {}\nchat {}x{}\n",
            self.scale, self.chat.width, self.chat.height
        )
    }

    fn parse(text: &str) -> Self {
        let mut size = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.trim().split_once(' ') else {
                continue;
            };
            match key {
                "scale" => {
                    if let Ok(scale) = value.trim().parse::<f64>() {
                        size.scale = clamp_scale(scale, None);
                    }
                }
                "chat" => {
                    let parsed = value
                        .trim()
                        .split_once('x')
                        .and_then(|(w, h)| Some(Size::new(w.parse().ok()?, h.parse().ok()?)));
                    if let Some(chat) = parsed {
                        size.chat = clamp_chat(chat, None);
                    }
                }
                _ => {}
            }
        }
        size
    }
}

/// Click areas from the page, which measures in its own units, in the
/// window's: with the page zoomed, one unit of the page covers `zoom`
/// pixels of the window.
pub fn zoomed<T: Copy>(areas: &[T], zoom: f64, parts: impl Fn(T) -> [f64; 4]) -> Vec<[f64; 4]> {
    areas
        .iter()
        .map(|&area| parts(area).map(|value| value * zoom))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_size_is_the_old_fixed_one() {
        let size = FaceSize::default();
        assert_eq!(size.window(false), Size::new(240.0, 250.0));
        assert_eq!(size.window(true), Size::new(360.0, 600.0));
        assert_eq!(size.zoom(false), 1.0);
    }

    #[test]
    fn the_face_keeps_its_shape_and_bounds() {
        assert_eq!(scale_for(Size::new(480.0, 300.0), None), 2.0);
        assert_eq!(scale_for(Size::new(250.0, 500.0), None), 2.0);
        assert_eq!(scale_for(Size::new(10.0, 10.0), None), SCALE_MIN);
        assert_eq!(scale_for(Size::new(5000.0, 5000.0), None), SCALE_MAX);
        assert_eq!(clamp_scale(f64::NAN, None), 1.0);
        let face = FaceSize {
            scale: 1.5,
            chat: CHAT,
        };
        assert_eq!(face.face_window(), Size::new(360.0, 375.0));
        assert_eq!(face.zoom(false), 1.5);
        assert_eq!(face.zoom(true), 1.0);
    }

    #[test]
    fn the_screen_limits_the_face_and_the_chat() {
        let screen = Some(Size::new(1280.0, 400.0));
        assert_eq!(scale_for(Size::new(2000.0, 2000.0), screen), 1.6);
        assert_eq!(
            clamp_chat(Size::new(2000.0, 2000.0), screen),
            Size::new(1280.0, 400.0)
        );
        assert_eq!(clamp_chat(Size::new(10.0, 10.0), None), CHAT_MIN);
        // GNOME at 1280x800 with its top bar: 768 to use, a 250 face in
        // the middle leaves 509 below its top.
        assert_eq!(
            fit_below_centered(CHAT, 768.0, 250.0),
            Size::new(360.0, 509.0)
        );
        // A large screen keeps the chosen size.
        assert_eq!(fit_below_centered(CHAT, 1400.0, 250.0), CHAT);
        assert_eq!(
            fit_below_centered(CHAT, 300.0, 250.0).height,
            CHAT_MIN.height
        );
        assert_eq!(
            clamp_chat(Size::new(f64::NAN, 500.4), None),
            Size::new(360.0, 500.0)
        );
        // Wayland reports GNOME's whole 800 monitor: the top bar comes off,
        // so the chat ends above the bottom (a face centered at 291 ends at
        // 796).
        let work = without_panels(800.0, true);
        assert_eq!(fit_below_centered(CHAT, work, 250.0).height, 505.0);
        assert_eq!(without_panels(800.0, false), 800.0);
    }

    #[test]
    fn sizes_are_remembered() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(FaceSize::load(home.path()), FaceSize::default());
        let chosen = FaceSize {
            scale: 1.25,
            chat: Size::new(480.0, 720.0),
        };
        chosen.save(home.path()).unwrap();
        assert_eq!(FaceSize::load(home.path()), chosen);
        FaceSize::default().save(home.path()).unwrap();
        assert!(!home.path().join(FILE).exists());
        FaceSize::default().save(home.path()).unwrap();
    }

    #[test]
    fn a_broken_file_reads_as_the_usual_size() {
        assert_eq!(
            FaceSize::parse("scale lots\nchat 1x\n"),
            FaceSize::default()
        );
        assert_eq!(FaceSize::parse("scale 99\n").scale, SCALE_MAX);
    }

    #[test]
    fn click_areas_grow_with_the_zoom() {
        let areas = [[16.0, 8.0, 208.0, 150.0]];
        assert_eq!(zoomed(&areas, 2.0, |a| a), vec![[32.0, 16.0, 416.0, 300.0]]);
    }
}
