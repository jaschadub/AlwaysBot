//! The tray icon, drawn here so that it can follow the desktop's light or
//! dark look: the head in the face's colours with a thin edge in the
//! opposite tone, so it stays visible whatever colour the panel is.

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

/// A rounded box: centre, half size, corner radius.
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

    /// How much of the pixel whose centre is (x, y) the shape covers, 0 to 1.
    fn cover(&self, x: f32, y: f32) -> f32 {
        let qx = (x - self.cx).abs() - self.hw + self.r;
        let qy = (y - self.cy).abs() - self.hh + self.r;
        let outside = qx.max(0.0).hypot(qy.max(0.0));
        let distance = outside + qx.max(qy).min(0.0) - self.r;
        (0.5 - distance).clamp(0.0, 1.0)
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

/// The icon for a look, as RGBA bytes, `SIZE` by `SIZE`.
pub fn pixels(theme: Theme) -> Vec<u8> {
    let (head, edge, eyes) = match theme {
        Theme::Dark => (DARK_HEAD, DARK_EDGE, DARK_EYES),
        Theme::Light => (LIGHT_HEAD, LIGHT_EDGE, LIGHT_EYES),
    };
    let s = SIZE as f32;
    let outer = Shape::new(2.0, 2.0, s - 4.0, s - 4.0, 15.0);
    let inner = Shape::new(5.0, 5.0, s - 10.0, s - 10.0, 12.0);
    let left_eye = Shape::new(18.0, 20.0, 10.0, 24.0, 3.5);
    let right_eye = Shape::new(36.0, 20.0, 10.0, 24.0, 3.5);

    let mut bytes = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut colour = over([0.0; 4], edge, outer.cover(px, py));
            colour = over(colour, head, inner.cover(px, py));
            colour = over(colour, eyes, left_eye.cover(px, py));
            colour = over(colour, eyes, right_eye.cover(px, py));
            bytes.extend(colour.map(|c| (c * 255.0).round() as u8));
        }
    }
    bytes
}

/// The icon for a look, ready for the tray.
pub fn image(theme: Theme) -> tauri::image::Image<'static> {
    tauri::image::Image::new_owned(pixels(theme), SIZE, SIZE)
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
            let icon = pixels(theme);
            assert_eq!(icon.len(), (SIZE * SIZE * 4) as usize);
            assert_eq!(at(&icon, 0, 0)[3], 0);
            assert_eq!(at(&icon, SIZE - 1, SIZE - 1)[3], 0);
            assert_eq!(at(&icon, 32, 54)[3], 255);
        }
        assert_eq!(&at(&pixels(Theme::Dark), 32, 54)[..3], &[22, 24, 31]);
        assert_eq!(&at(&pixels(Theme::Light), 32, 54)[..3], &[238, 241, 246]);
    }

    #[test]
    fn the_edge_is_in_the_opposite_tone() {
        let brightness = |p: [u8; 4]| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
        // Halfway into the edge, on the left side.
        let dark_edge = at(&pixels(Theme::Dark), 3, 32);
        let light_edge = at(&pixels(Theme::Light), 3, 32);
        assert!(brightness(dark_edge) > 600, "{dark_edge:?}");
        assert!(brightness(light_edge) < 150, "{light_edge:?}");
    }

    #[test]
    fn has_two_eyes() {
        let icon = pixels(Theme::Dark);
        assert_eq!(&at(&icon, 23, 32)[..3], &[95, 214, 230]);
        assert_eq!(&at(&icon, 41, 32)[..3], &[95, 214, 230]);
        assert_eq!(&at(&icon, 32, 32)[..3], &[22, 24, 31]);
    }
}
