//! The tray icon, drawn here so that it can follow the desktop's light or
//! dark look: the head in the face's colors with a thin edge in the
//! opposite tone, so it stays visible whatever color the panel is.
//!
//! It also shows, at a glance, how the bot is set ([`Status`]): while the
//! microphone is off the head glows red and wears a red badge with a slash;
//! during do-not-disturb it glows violet and wears the sleep mask the
//! character wears, its eyes closed on it. Both on: the mask and the badge,
//! with the red glow. The glow alone would not read at tray size (16 to 24
//! pixels) or to someone who does not tell red from violet, so each state
//! also has a shape of its own.

use crate::theme::Theme;

/// Width and height of the icon in pixels. Trays scale it down.
pub const SIZE: u32 = 64;

type Rgba = [f32; 4];

const DARK_HEAD: Rgba = [0.086, 0.094, 0.122, 1.0]; // #16181f
const DARK_EDGE: Rgba = [1.0, 1.0, 1.0, 0.75];
const DARK_EYES: Rgba = [0.373, 0.839, 0.902, 1.0]; // #5fd6e6
const LIGHT_HEAD: Rgba = [0.933, 0.945, 0.965, 1.0]; // #eef1f6
const LIGHT_EDGE: Rgba = [0.118, 0.133, 0.173, 0.75];
const LIGHT_EYES: Rgba = [0.141, 0.690, 0.784, 1.0]; // eyes as the light face shows them
const MUTED: Rgba = [1.0, 0.302, 0.369, 1.0]; // #ff4d5e, the headphones' light
const QUIET: Rgba = [0.608, 0.482, 1.0, 1.0]; // #9b7bff
                                              // The sleep mask, a shade lighter than the character's (#4a3f78) so it
                                              // stands out on a dark head at tray size.
const MASK: Rgba = [0.447, 0.384, 0.769, 1.0]; // #7262c4
const LASHES: Rgba = [0.914, 0.894, 1.0, 1.0]; // #e9e4ff
const WHITE: Rgba = [1.0, 1.0, 1.0, 1.0];

/// How the bot is set, as far as the tray shows it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Status {
    /// The microphone is off: the user muted it, or a call did.
    pub muted: bool,
    /// Do-not-disturb is on.
    pub dnd: bool,
    /// The microphone is off only because the user is on a call, not by
    /// their own mute. Looks the same; the words say why.
    pub call: bool,
}

impl Status {
    /// The tray's tooltip: the bot's name, then what is off.
    pub fn tooltip(self, name: &str) -> String {
        let mut text = name.to_string();
        if self.call {
            text.push_str(" · microphone off for a call");
        } else if self.muted {
            text.push_str(" · microphone off");
        }
        if self.dnd {
            text.push_str(" · do not disturb");
        }
        text
    }
}

/// A rounded box: center, half size, corner radius.
struct Shape {
    cx: f32,
    cy: f32,
    hw: f32,
    hh: f32,
    r: f32,
}

impl Shape {
    fn new(left: f32, top: f32, width: f32, height: f32, r: f32) -> Self {
        Self {
            cx: left + width / 2.0,
            cy: top + height / 2.0,
            hw: width / 2.0,
            hh: height / 2.0,
            r,
        }
    }

    /// How far the point (x, y) is outside the shape; less than 0 inside.
    fn distance(&self, x: f32, y: f32) -> f32 {
        let qx = (x - self.cx).abs() - self.hw + self.r;
        let qy = (y - self.cy).abs() - self.hh + self.r;
        let outside = qx.max(0.0).hypot(qy.max(0.0));
        outside + qx.max(qy).min(0.0) - self.r
    }

    /// How much of the pixel whose center is (x, y) the shape covers, 0 to 1.
    fn cover(&self, x: f32, y: f32) -> f32 {
        (0.5 - self.distance(x, y)).clamp(0.0, 1.0)
    }

    /// A soft glow `reach` pixels wide around the shape: full at its edge,
    /// fading to nothing.
    fn glow(&self, x: f32, y: f32, reach: f32) -> f32 {
        let d = self.distance(x, y);
        if d <= 0.0 {
            return 0.0;
        }
        (1.0 - d / reach).clamp(0.0, 1.0).powf(1.5)
    }
}

/// Puts `top` with the given coverage over `under` (straight alpha).
fn over(under: Rgba, top: Rgba, cover: f32) -> Rgba {
    let a = top[3] * cover;
    let out = a + under[3] * (1.0 - a);
    if out <= 0.0 {
        return [0.0; 4];
    }
    let mix = |i: usize| (top[i] * a + under[i] * under[3] * (1.0 - a)) / out;
    [mix(0), mix(1), mix(2), out]
}

/// A line from `a` to `b`, `width` thick with round ends: how much of the
/// pixel at (x, y) it covers.
fn line(a: (f32, f32), b: (f32, f32), width: f32, x: f32, y: f32) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    let d = (x - a.0 - t * dx).hypot(y - a.1 - t * dy) - width / 2.0;
    (0.5 - d).clamp(0.0, 1.0)
}

/// A circle: how much of the pixel at (x, y) it covers.
fn circle(cx: f32, cy: f32, r: f32, x: f32, y: f32) -> f32 {
    (0.5 - ((x - cx).hypot(y - cy) - r)).clamp(0.0, 1.0)
}

/// The icon for a look and status, as RGBA bytes, `SIZE` by `SIZE`.
pub fn pixels(theme: Theme, status: Status) -> Vec<u8> {
    let (head, edge, eyes) = match theme {
        Theme::Dark => (DARK_HEAD, DARK_EDGE, DARK_EYES),
        Theme::Light => (LIGHT_HEAD, LIGHT_EDGE, LIGHT_EYES),
    };
    let s = SIZE as f32;
    // With a glow, the head is drawn a little smaller to make room for it.
    let glow = if status.muted {
        Some(MUTED)
    } else if status.dnd {
        Some(QUIET)
    } else {
        None
    };
    let inset = if glow.is_some() { 6.0 } else { 2.0 };
    let outer = Shape::new(inset, inset, s - 2.0 * inset, s - 2.0 * inset, 15.0);
    let inner = Shape::new(
        inset + 3.0,
        inset + 3.0,
        s - 2.0 * inset - 6.0,
        s - 2.0 * inset - 6.0,
        12.0,
    );
    let left_eye = Shape::new(18.0, 20.0, 10.0, 24.0, 3.5);
    let right_eye = Shape::new(36.0, 20.0, 10.0, 24.0, 3.5);
    // The sleep mask across the eyes, its strap reaching the head's edges.
    let mask = Shape::new(12.0, 21.0, 40.0, 20.0, 8.0);
    let strap = Shape::new(inset + 2.0, 27.0, s - 2.0 * inset - 4.0, 6.0, 3.0);
    // The badge in the lower right corner.
    let badge = (49.0, 49.0, 12.0);

    let mut bytes = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut color = [0.0; 4];
            if let Some(glow) = glow {
                color = over(color, glow, outer.glow(px, py, inset + 1.0));
            }
            color = over(color, edge, outer.cover(px, py));
            color = over(color, head, inner.cover(px, py));
            if status.dnd {
                color = over(color, MASK, strap.cover(px, py));
                color = over(color, MASK, mask.cover(px, py));
                // Closed eyes on the mask.
                for (a, b) in [((18.0, 31.0), (28.0, 31.0)), ((36.0, 31.0), (46.0, 31.0))] {
                    color = over(color, LASHES, line(a, b, 3.0, px, py));
                }
            } else {
                color = over(color, eyes, left_eye.cover(px, py));
                color = over(color, eyes, right_eye.cover(px, py));
            }
            if status.muted {
                let (cx, cy, r) = badge;
                // A ring in the head's color keeps the badge apart from it.
                color = over(color, head, circle(cx, cy, r + 2.5, px, py));
                color = over(color, MUTED, circle(cx, cy, r, px, py));
                color = over(
                    color,
                    WHITE,
                    line((cx - 6.0, cy + 6.0), (cx + 6.0, cy - 6.0), 3.5, px, py),
                );
            }
            bytes.extend(color.map(|c| (c * 255.0).round() as u8));
        }
    }
    bytes
}

/// The icon for a look and status, ready for the tray.
pub fn image(theme: Theme, status: Status) -> tauri::image::Image<'static> {
    tauri::image::Image::new_owned(pixels(theme, status), SIZE, SIZE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(bytes: &[u8], x: u32, y: u32) -> [u8; 4] {
        let i = ((y * SIZE + x) * 4) as usize;
        [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]
    }

    #[test]
    fn corners_are_see_through_and_the_middle_is_the_head() {
        for theme in [Theme::Dark, Theme::Light] {
            let icon = pixels(theme, Status::default());
            assert_eq!(icon.len(), (SIZE * SIZE * 4) as usize);
            assert_eq!(at(&icon, 0, 0)[3], 0);
            assert_eq!(at(&icon, SIZE - 1, SIZE - 1)[3], 0);
            assert_eq!(at(&icon, 32, 54)[3], 255);
        }
        assert_eq!(
            &at(&pixels(Theme::Dark, Status::default()), 32, 54)[..3],
            &[22, 24, 31]
        );
        assert_eq!(
            &at(&pixels(Theme::Light, Status::default()), 32, 54)[..3],
            &[238, 241, 246]
        );
    }

    #[test]
    fn the_edge_is_in_the_opposite_tone() {
        let brightness = |p: [u8; 4]| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
        // Halfway into the edge, on the left side.
        let dark_edge = at(&pixels(Theme::Dark, Status::default()), 3, 32);
        let light_edge = at(&pixels(Theme::Light, Status::default()), 3, 32);
        assert!(brightness(dark_edge) > 600, "{dark_edge:?}");
        assert!(brightness(light_edge) < 150, "{light_edge:?}");
    }

    #[test]
    fn has_two_eyes() {
        let icon = pixels(Theme::Dark, Status::default());
        assert_eq!(&at(&icon, 23, 32)[..3], &[95, 214, 230]);
        assert_eq!(&at(&icon, 41, 32)[..3], &[95, 214, 230]);
        assert_eq!(&at(&icon, 32, 32)[..3], &[22, 24, 31]);
    }

    #[test]
    fn each_status_looks_different() {
        let all = [
            Status::default(),
            Status {
                muted: true,
                dnd: false,
                call: false,
            },
            Status {
                muted: false,
                dnd: true,
                call: false,
            },
            Status {
                muted: true,
                dnd: true,
                call: false,
            },
        ];
        for theme in [Theme::Dark, Theme::Light] {
            let icons: Vec<_> = all.iter().map(|status| pixels(theme, *status)).collect();
            for (i, a) in icons.iter().enumerate() {
                for b in &icons[i + 1..] {
                    assert_ne!(a, b);
                }
            }
        }
    }

    #[test]
    fn muted_glows_red_and_wears_the_badge() {
        let icon = pixels(
            Theme::Dark,
            Status {
                muted: true,
                dnd: false,
                call: false,
            },
        );
        // The glow just outside the head, left middle.
        let glow = at(&icon, 3, 32);
        assert!(glow[0] > 200 && glow[3] > 0, "{glow:?}");
        // The badge's red, away from its slash.
        assert_eq!(&at(&icon, 44, 44)[..3], &[255, 77, 94]);
        // The eyes are still open.
        assert_eq!(&at(&icon, 23, 24)[..3], &[95, 214, 230]);
    }

    #[test]
    fn do_not_disturb_wears_the_mask_with_closed_eyes() {
        let icon = pixels(
            Theme::Light,
            Status {
                muted: false,
                dnd: true,
                call: false,
            },
        );
        assert_eq!(&at(&icon, 32, 24)[..3], &[114, 98, 196]);
        assert_eq!(&at(&icon, 23, 31)[..3], &[233, 228, 255]);
        // No open eye shows below the mask.
        assert_ne!(&at(&icon, 23, 42)[..3], &[36, 176, 200]);
        let glow = at(&icon, 3, 32);
        assert!(glow[2] > 200 && glow[3] > 0, "{glow:?}");
    }

    #[test]
    fn the_tooltip_says_what_is_off() {
        assert_eq!(Status::default().tooltip("Ada"), "Ada");
        assert_eq!(
            Status {
                muted: true,
                dnd: true,
                call: false,
            }
            .tooltip("Ada"),
            "Ada · microphone off · do not disturb"
        );
        // A call says so, so the headphones are not a mystery while the
        // microphone switch still reads as on.
        assert_eq!(
            Status {
                muted: true,
                dnd: false,
                call: true,
            }
            .tooltip("Ada"),
            "Ada · microphone off for a call"
        );
    }
}
