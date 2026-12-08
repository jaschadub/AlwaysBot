//! How the windows look: light, dark or as the desktop is set, and the
//! accent colour that tints the chat (the user's own bubbles, the send
//! button, highlighted words) and the face's resting glow.
//!
//! The accent is one of a few presets or the chosen character's own colour.
//! Whatever the colour, the tints made from it keep text readable: every
//! pair of text and background meets the WCAG AA contrast ratio of 4.5:1 in
//! both light and dark. Packs come from strangers, so a pack's colour is
//! only ever a checked `#rrggbb` that goes through the same rules.
//!
//! The amber label on answers that left this computer is not tinted: no
//! accent can hide it.

use serde::{Deserialize, Serialize};

/// Light or dark windows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    /// As the desktop is set (dark when it says nothing).
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 3] = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark];

    pub fn as_str(self) -> &'static str {
        match self {
            ThemeChoice::System => "system",
            ThemeChoice::Light => "light",
            ThemeChoice::Dark => "dark",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.as_str() == text)
    }
}

/// The accent choice that takes the character's own colour.
pub const CHARACTER: &str = "character";

/// The colour a pack names in its `[colors]` to suggest an accent. It is an
/// ordinary named colour, so versions of AlwaysBot from before accents load
/// the pack as before.
pub const PACK_COLOR: &str = "accent";

/// An accent the user can pick: its name in the configuration, its name in
/// the settings window, and the colour the tints are made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    pub seed: &'static str,
}

/// The presets, in the order the settings window shows them. Teal is the
/// colour AlwaysBot always had, and the accent of a character with none.
pub const PRESETS: [Preset; 6] = [
    Preset {
        id: "teal",
        label: "Teal",
        seed: "#5fd6e6",
    },
    Preset {
        id: "blue",
        label: "Blue",
        seed: "#6f9dff",
    },
    Preset {
        id: "violet",
        label: "Violet",
        seed: "#a98bff",
    },
    Preset {
        id: "pink",
        label: "Pink",
        seed: "#ff7ab8",
    },
    Preset {
        id: "orange",
        label: "Orange",
        seed: "#ff7a45",
    },
    Preset {
        id: "green",
        label: "Green",
        seed: "#5fd68a",
    },
];

/// The accent when nothing else gives one.
pub const DEFAULT_SEED: &str = PRESETS[0].seed;

/// Whether `id` is something the user may choose: a preset or the
/// character's colour.
pub fn accent_ok(id: &str) -> bool {
    id == CHARACTER || PRESETS.iter().any(|preset| preset.id == id)
}

/// The colours the tints are made from, for dark and for light windows.
/// `choice` is the configured accent; `pack` is the character's suggestion
/// (its `accent` colour and the light one, when it gives them). A choice
/// this version does not know, from a newer one, counts as the character's.
pub fn seeds(choice: &str, pack: Option<(&str, Option<&str>)>) -> (String, String) {
    if let Some(preset) = PRESETS.iter().find(|preset| preset.id == choice) {
        return (preset.seed.to_string(), preset.seed.to_string());
    }
    match pack.and_then(|(dark, light)| Some((parse(dark)?, light.and_then(parse)))) {
        Some((dark, light)) => (hex(dark), hex(light.unwrap_or(dark))),
        None => (DEFAULT_SEED.to_string(), DEFAULT_SEED.to_string()),
    }
}

/// The colours one theme needs, as `#rrggbb`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tints {
    /// Buttons, highlighted words, focus rings.
    pub accent: String,
    /// Text on an accent-coloured button.
    pub on_accent: String,
    /// The background of the user's own chat lines.
    pub you: String,
    /// The face's eyes when the mood gives them no colour of their own.
    pub glow: String,
}

/// Both themes' tints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Palette {
    pub dark: Tints,
    pub light: Tints,
}

/// The contrast WCAG AA asks of body text.
pub const READABLE: f64 = 4.5;

/// The surfaces the pages draw on, from the style sheets. Accent text must
/// read on every one of them, so the lightest (in dark) and the darkest (in
/// light) count.
pub mod surface {
    /// Dark: the chat panel, a hovered suggestion and the bot's lines.
    pub const DARK: [&str; 4] = ["#1d2029", "#2a2e3a", "#14161c", "#16181f"];
    /// The text in dark windows.
    pub const DARK_TEXT: &str = "#e8eaf0";
    /// The face's head in dark windows.
    pub const DARK_HEAD: &str = "#16181f";
    /// Light: panels, the settings page and a hovered suggestion.
    pub const LIGHT: [&str; 4] = ["#f8f9fc", "#ffffff", "#f3f4f8", "#e7e9ef"];
    pub const LIGHT_TEXT: &str = "#1d2130";
    pub const LIGHT_HEAD: &str = "#eef1f6";
    /// The amber "left this computer" label, never tinted.
    pub const AWAY_DARK: &str = "#e0a43a";
    pub const AWAY_LIGHT: &str = "#9a5d00";
}

/// Tints made from the two seeds (see [`seeds`]).
pub fn palette(dark_seed: &str, light_seed: &str) -> Palette {
    let dark = parse(dark_seed).unwrap_or_else(|| parse(DEFAULT_SEED).expect("default"));
    let light = parse(light_seed).unwrap_or(dark);
    Palette {
        dark: dark_tints(dark),
        light: light_tints(light),
    }
}

type Rgb = [f64; 3];

const WHITE: Rgb = [255.0, 255.0, 255.0];
const BLACK: Rgb = [0.0, 0.0, 0.0];

fn dark_tints(seed: Rgb) -> Tints {
    let surfaces = colours(&surface::DARK);
    let text = parse(surface::DARK_TEXT).expect("colour");
    // Light enough to read on every dark surface.
    let accent = shade(seed, true, |c| min_contrast(c, &surfaces) >= READABLE);
    // The user's lines: the accent sunk into the panel, dark enough for the
    // usual light text.
    let you = until(mix(seed, surfaces[0], 0.55), BLACK, |c| {
        contrast(c, text) >= READABLE
    });
    let glow = until(seed, WHITE, |c| {
        contrast(c, parse(surface::DARK_HEAD).expect("colour")) >= 3.0
    });
    Tints {
        accent: hex(accent),
        on_accent: hex(on(accent, mix(seed, BLACK, 0.15))),
        you: hex(you),
        glow: hex(glow),
    }
}

fn light_tints(seed: Rgb) -> Tints {
    let surfaces = colours(&surface::LIGHT);
    let text = parse(surface::LIGHT_TEXT).expect("colour");
    let accent = shade(seed, false, |c| min_contrast(c, &surfaces) >= READABLE);
    let you = until(mix(seed, WHITE, 0.25), WHITE, |c| {
        contrast(c, text) >= READABLE
    });
    // The face dims its eyes a little on light desktops; a pale colour also
    // needs to stand off the pale head.
    let glow = until(seed, BLACK, |c| {
        contrast(c, parse(surface::LIGHT_HEAD).expect("colour")) >= 1.5
    });
    Tints {
        accent: hex(accent),
        on_accent: hex(on(accent, mix(seed, BLACK, 0.15))),
        you: hex(you),
        glow: hex(glow),
    }
}

/// Whichever of white and a deep shade of the seed reads better on `back`.
fn on(back: Rgb, deep: Rgb) -> Rgb {
    let mut best = WHITE;
    for candidate in [deep, WHITE, BLACK] {
        if contrast(candidate, back) >= READABLE {
            return candidate;
        }
        if contrast(candidate, back) > contrast(best, back) {
            best = candidate;
        }
    }
    best
}

/// Makes `seed` lighter (or darker) in small steps, keeping its hue and
/// saturation so it stays vivid, until `good` holds (at white or black at
/// the latest).
fn shade(seed: Rgb, lighter: bool, good: impl Fn(Rgb) -> bool) -> Rgb {
    let (h, s, l) = to_hsl(seed);
    for step in 0..=50 {
        let t = f64::from(step) / 50.0;
        let lightness = if lighter {
            l + (1.0 - l) * t
        } else {
            l * (1.0 - t)
        };
        let c = round(from_hsl(h, s, lightness));
        if good(c) {
            return c;
        }
    }
    if lighter {
        WHITE
    } else {
        BLACK
    }
}

fn to_hsl(c: Rgb) -> (f64, f64, f64) {
    let [r, g, b] = c.map(|v| v / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

fn from_hsl(h: f64, s: f64, l: f64) -> Rgb {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r, g, b].map(|v| (v + m) * 255.0)
}

/// Moves `from` toward `to` in small steps until `good` holds (at `to` at
/// the latest).
fn until(from: Rgb, to: Rgb, good: impl Fn(Rgb) -> bool) -> Rgb {
    for step in 0..=40 {
        let c = round(mix(to, from, f64::from(step) / 40.0));
        if good(c) {
            return c;
        }
    }
    to
}

fn round(c: Rgb) -> Rgb {
    c.map(f64::round)
}

/// `share` of `a`, the rest `b`.
fn mix(a: Rgb, b: Rgb, share: f64) -> Rgb {
    round([0, 1, 2].map(|i| a[i] * share + b[i] * (1.0 - share)))
}

fn colours(list: &[&str]) -> Vec<Rgb> {
    list.iter()
        .map(|text| parse(text).expect("colour"))
        .collect()
}

fn min_contrast(c: Rgb, surfaces: &[Rgb]) -> f64 {
    surfaces
        .iter()
        .map(|s| contrast(c, *s))
        .fold(f64::INFINITY, f64::min)
}

/// `#rgb` or `#rrggbb`.
fn parse(text: &str) -> Option<Rgb> {
    let hex = text.trim().strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let digits: Vec<u8> = hex
        .bytes()
        .map(|b| (b as char).to_digit(16).unwrap_or(0) as u8)
        .collect();
    match digits.len() {
        3 => Some([0, 1, 2].map(|i| f64::from(digits[i] * 17))),
        6 => Some([0, 1, 2].map(|i| f64::from(digits[2 * i] * 16 + digits[2 * i + 1]))),
        _ => None,
    }
}

fn hex(c: Rgb) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        c[0].clamp(0.0, 255.0) as u8,
        c[1].clamp(0.0, 255.0) as u8,
        c[2].clamp(0.0, 255.0) as u8
    )
}

fn luminance(c: Rgb) -> f64 {
    let channel = |v: f64| {
        let v = v / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(c[0]) + 0.7152 * channel(c[1]) + 0.0722 * channel(c[2])
}

/// The WCAG contrast ratio, from 1 to 21.
fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// The contrast ratio of two `#rrggbb` colours, for tests and checks.
pub fn contrast_of(a: &str, b: &str) -> Option<f64> {
    Some(contrast(parse(a)?, parse(b)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn readable(tints: &Tints, surfaces: &[&str], text: &str) {
        for surface in surfaces {
            let ratio = contrast_of(&tints.accent, surface).unwrap();
            assert!(
                ratio >= READABLE,
                "{tints:?} accent on {surface}: {ratio:.2}"
            );
        }
        let ratio = contrast_of(&tints.on_accent, &tints.accent).unwrap();
        assert!(ratio >= READABLE, "{tints:?} text on accent: {ratio:.2}");
        let ratio = contrast_of(text, &tints.you).unwrap();
        assert!(ratio >= READABLE, "{tints:?} text on own lines: {ratio:.2}");
    }

    fn check(seed: &str) {
        let palette = palette(seed, seed);
        readable(&palette.dark, &surface::DARK, surface::DARK_TEXT);
        readable(&palette.light, &surface::LIGHT, surface::LIGHT_TEXT);
    }

    #[test]
    fn every_preset_reads_in_light_and_dark() {
        for preset in PRESETS {
            check(preset.seed);
        }
    }

    #[test]
    fn any_colour_a_pack_gives_reads_too() {
        // A grid over the whole colour cube, extremes included.
        let steps = [0, 51, 102, 153, 204, 255];
        for r in steps {
            for g in steps {
                for b in steps {
                    check(&format!("#{r:02x}{g:02x}{b:02x}"));
                }
            }
        }
    }

    #[test]
    fn the_away_label_reads_whatever_the_accent() {
        // It sits on the chat panel, which no accent tints.
        assert!(contrast_of(surface::AWAY_DARK, surface::DARK[0]).unwrap() >= READABLE);
        assert!(contrast_of(surface::AWAY_LIGHT, surface::LIGHT[0]).unwrap() >= READABLE);
    }

    #[test]
    fn teal_stays_as_it_was_in_the_dark() {
        let palette = palette(DEFAULT_SEED, DEFAULT_SEED);
        assert_eq!(palette.dark.accent, "#5fd6e6");
        assert_eq!(palette.dark.glow, "#5fd6e6");
    }

    #[test]
    fn choices() {
        assert!(accent_ok("character") && accent_ok("violet"));
        assert!(!accent_ok("#ff0000") && !accent_ok(""));
        assert_eq!(ThemeChoice::parse("light"), Some(ThemeChoice::Light));
        assert_eq!(ThemeChoice::parse("sepia"), None);
    }

    #[test]
    fn where_the_seed_comes_from() {
        let pack = Some(("#4b5bd6", None));
        assert_eq!(seeds("violet", pack).0, "#a98bff");
        assert_eq!(
            seeds("character", pack),
            ("#4b5bd6".into(), "#4b5bd6".into())
        );
        assert_eq!(
            seeds("character", Some(("#4b5bd6", Some("#333399")))).1,
            "#333399"
        );
        // From a newer version, or a pack with none or a bad one.
        assert_eq!(seeds("plaid", pack).0, "#4b5bd6");
        assert_eq!(seeds("character", None).0, DEFAULT_SEED);
        assert_eq!(seeds("character", Some(("red", None))).0, DEFAULT_SEED);
    }
}
