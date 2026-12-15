//! Touch commands: talking to the pet with the mouse instead of words.
//!
//! | Gesture | Meaning |
//! | --- | --- |
//! | Stroke (the pointer goes back and forth over it, no button) | It purrs and glows. Nothing is sent anywhere. |
//! | Poke (a quick click on its body) | It opens the newest envelope, or says what it is doing when it is busy, asleep or in do-not-disturb. |
//! | Shake (carried and wiggled) while a reply, speech or listening runs | Stop, like the stop button. Shaken with nothing to stop, it gets dizzy as before. |
//! | Flick (let go fast, sideways) | It hides at that side of the screen with do-not-disturb on, until called. |
//! | Tuck (let go slowly in a bottom corner) | Do-not-disturb until it is pulled out; it curls up and sleeps there. |
//!
//! Everything here is pure: the desktop's pet thread feeds it pointer
//! places and speeds and acts on what it says. Each threshold is set well
//! away from ordinary handling: a pointer passing over the pet never turns
//! back four times, a carry ends far slower than a flick, and an ordinary
//! throw (up to about 1600 pixels a second) still flies and may hit the side
//! of the screen, which is the older throw egg. So does any throw let go
//! near the side it goes toward, or carried hard into the side of the
//! screen: that is never a flick or a tuck.

/// A side of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    /// -1 for left, 1 for right.
    pub fn sign(self) -> f64 {
        match self {
            Side::Left => -1.0,
            Side::Right => 1.0,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Side::Left => "left",
            Side::Right => "right",
        }
    }
}

/// A turn of the stroke counts once the pointer has come back this far, in
/// pixels,
const STROKE_SWING: f64 = 12.0;
/// and this many turns within
const STROKE_TURNS: usize = 4;
/// this many seconds make a stroke.
const STROKE_SECONDS: f64 = 2.5;
/// A pause this long in the pointer's moves starts the count over.
const STROKE_GAP: f64 = 0.6;
/// After a stroke, the next one counts only after this many seconds, so a
/// long stroke purrs on rather than starting over and over.
const STROKE_REST: f64 = 3.0;

/// Tells a stroke from a pointer passing by: the pointer, with no button
/// down, going back and forth sideways over the pet several times.
#[derive(Debug, Clone, Default)]
pub struct Stroke {
    /// Which way it goes (-1, 0 or 1), the farthest point reached that way,
    /// and where it started.
    way: f64,
    far: f64,
    start: Option<f64>,
    turns: Vec<f64>,
    last: Option<f64>,
    rest_until: f64,
}

impl Stroke {
    /// The pointer is at `x` (screen pixels) over the pet at `seconds` (any
    /// clock that goes on). Returns true once, when this makes a stroke.
    pub fn feed(&mut self, seconds: f64, x: f64) -> bool {
        if self.last.is_some_and(|last| seconds - last > STROKE_GAP) {
            self.start_over();
        }
        self.last = Some(seconds);
        let start = *self.start.get_or_insert(x);
        if self.way == 0.0 {
            if (x - start).abs() >= STROKE_SWING {
                self.way = (x - start).signum();
                self.far = x;
            }
        } else if (x - self.far) * self.way > 0.0 {
            self.far = x;
        } else if (self.far - x) * self.way >= STROKE_SWING {
            self.way = -self.way;
            self.far = x;
            self.turns.push(seconds);
        }
        self.turns.retain(|turn| seconds - turn <= STROKE_SECONDS);
        if self.turns.len() >= STROKE_TURNS && seconds >= self.rest_until {
            self.start_over();
            self.rest_until = seconds + STROKE_REST;
            return true;
        }
        false
    }

    /// The pointer left the pet, or a button went down.
    pub fn start_over(&mut self) {
        let rest_until = self.rest_until;
        *self = Self::default();
        self.rest_until = rest_until;
    }
}

/// A click shorter than this, in milliseconds, is a poke. A slower press
/// is an ordinary click.
pub const POKE_MS: f64 = 400.0;

/// Whether a click on the pet's body, held this long without moving, is a
/// poke.
pub fn is_poke(held_ms: f64) -> bool {
    held_ms.is_finite() && (0.0..POKE_MS).contains(&held_ms)
}

/// Let go at least this fast sideways, in pixels a second, the pet is
/// flicked away rather than thrown.
pub const FLICK_SPEED: f64 = 1600.0;

/// Within this many pet widths of the side it is flung toward, the pet is
/// thrown into that side, however fast: it is already there, so there is
/// nothing to flick it away to, and the user means it to hit the side.
pub const FLICK_ROOM: f64 = 3.0;

/// Whether letting go of a pet with its feet at `x`, on a screen `width`
/// wide, at this speed (pixels a second, right and down are more) flicks it
/// away, and toward which side: fast, far more sideways than up or down,
/// and from well away from that side.
pub fn flick(x: f64, width: f64, pet_width: f64, (vx, vy): (f64, f64)) -> Option<Side> {
    if !(vx.is_finite() && vy.is_finite() && x.is_finite()) {
        return None;
    }
    if vx.abs() < FLICK_SPEED || vx.abs() < 2.0 * vy.abs() {
        return None;
    }
    let side = if vx < 0.0 { Side::Left } else { Side::Right };
    let room = match side {
        Side::Left => x,
        Side::Right => width - x,
    };
    (room > FLICK_ROOM * pet_width).then_some(side)
}

/// Let go slower than this, in pixels a second, it counts as set down.
pub const TUCK_SPEED: f64 = 250.0;

/// Whether a pet let go with its feet at `x`, `y` (screen pixels), at this
/// speed, is tucked into a bottom corner of a screen of `width` by
/// `floor` (where its feet stand at the bottom), and which. It must be set
/// down gently, within one pet width of the side and one pet height of the
/// bottom.
pub fn tuck(
    (x, y): (f64, f64),
    (vx, vy): (f64, f64),
    width: f64,
    floor: f64,
    (pet_width, pet_height): (f64, f64),
) -> Option<Side> {
    let speed = vx.hypot(vy);
    if !(speed.is_finite() && x.is_finite() && y.is_finite()) || speed >= TUCK_SPEED {
        return None;
    }
    if y < floor - pet_height {
        return None;
    }
    if x <= pet_width {
        Some(Side::Left)
    } else if x >= width - pet_width {
        Some(Side::Right)
    } else {
        None
    }
}

/// What a poke says when there is no envelope to open: what the bot is
/// doing, in a few words, when that is anything but waiting (a poke that
/// opens the chat needs no line saying the bot is idle). `doing` is the
/// face's word for it, such as "thinking", "asleep" or a mood.
pub fn poke_note(name: &str, doing: &str, dnd: Option<&str>) -> Option<String> {
    match dnd {
        Some(reason) => Some(format!(
            "{name} is {doing}; do not disturb is on ({reason})"
        )),
        None if matches!(
            doing,
            "thinking" | "talking" | "listening" | "asleep" | "sleepy"
        ) =>
        {
            Some(format!("{name} is {doing}"))
        }
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pointer going back and forth `swings` times by `by` pixels,
    /// `per` seconds a swing, in steps of a fiftieth of a second.
    fn sweep(stroke: &mut Stroke, swings: usize, by: f64, per: f64) -> bool {
        let mut t = 0.0;
        let mut found = false;
        for swing in 0..swings {
            let (from, to) = if swing % 2 == 0 { (0.0, by) } else { (by, 0.0) };
            for i in 0..=10 {
                let x = from + (to - from) * f64::from(i) / 10.0;
                found |= stroke.feed(t, 100.0 + x);
                t += per / 10.0;
            }
        }
        found
    }

    #[test]
    fn a_stroke_needs_several_real_swings() {
        // Back and forth over the pet, five times in two seconds.
        assert!(sweep(&mut Stroke::default(), 6, 40.0, 0.3));
        // Passing over it once, or jiggling by a few pixels, is no stroke.
        assert!(!sweep(&mut Stroke::default(), 1, 200.0, 0.3));
        assert!(!sweep(&mut Stroke::default(), 20, 6.0, 0.1));
        // Far too slow: the swings are more than the stroke's time apart.
        assert!(!sweep(&mut Stroke::default(), 6, 40.0, 1.0));
    }

    #[test]
    fn a_long_stroke_purrs_on_without_counting_again_at_once() {
        let mut stroke = Stroke::default();
        let mut t = 0.0;
        let mut strokes = 0;
        for swing in 0..40 {
            let x = if swing % 2 == 0 { 0.0 } else { 40.0 };
            for i in 0..=5 {
                let x = if swing % 2 == 0 {
                    x + 8.0 * f64::from(i)
                } else {
                    x - 8.0 * f64::from(i)
                };
                strokes += usize::from(stroke.feed(t, x));
                t += 0.04;
            }
        }
        // About ten seconds of stroking: one stroke every three seconds.
        assert!((2..=4).contains(&strokes), "{strokes}");
    }

    #[test]
    fn a_poke_is_quick() {
        assert!(is_poke(120.0));
        assert!(!is_poke(900.0));
        assert!(!is_poke(f64::NAN));
    }

    #[test]
    fn a_flick_is_fast_and_sideways() {
        let flick = |speed| flick(960.0, 1920.0, 100.0, speed);
        assert_eq!(flick((2400.0, 300.0)), Some(Side::Right));
        assert_eq!(flick((-1800.0, -200.0)), Some(Side::Left));
        // An ordinary throw, however it goes, still flies.
        assert_eq!(flick((900.0, 0.0)), None);
        // Fast, but mostly down or up.
        assert_eq!(flick((1700.0, 1500.0)), None);
        assert_eq!(flick((f64::INFINITY, 0.0)), None);
        // Flung hard at a side it is already next to: a throw into that
        // side, not a flick.
        assert_eq!(super::flick(1700.0, 1920.0, 100.0, (2400.0, 0.0)), None);
        assert_eq!(super::flick(250.0, 1920.0, 100.0, (-2400.0, 0.0)), None);
        // Next to one side, flung toward the other: still a flick.
        assert_eq!(
            super::flick(1700.0, 1920.0, 100.0, (-2400.0, 0.0)),
            Some(Side::Left)
        );
    }

    #[test]
    fn a_tuck_is_set_down_gently_in_a_bottom_corner() {
        let pet = (80.0, 100.0);
        let (width, floor) = (1920.0, 1040.0);
        assert_eq!(
            tuck((50.0, 1030.0), (10.0, 0.0), width, floor, pet),
            Some(Side::Left)
        );
        assert_eq!(
            tuck((1880.0, 1000.0), (0.0, 0.0), width, floor, pet),
            Some(Side::Right)
        );
        // Dropped from higher up, set down mid-screen, or let go moving.
        assert_eq!(tuck((50.0, 600.0), (0.0, 0.0), width, floor, pet), None);
        assert_eq!(tuck((900.0, 1030.0), (0.0, 0.0), width, floor, pet), None);
        assert_eq!(tuck((50.0, 1030.0), (400.0, 0.0), width, floor, pet), None);
    }

    #[test]
    fn a_poke_says_what_the_bot_is_doing() {
        assert_eq!(poke_note("Pixel", "happy", None), None);
        assert_eq!(
            poke_note("Pixel", "asleep", None).as_deref(),
            Some("Pixel is asleep")
        );
        assert!(poke_note("Pixel", "neutral", Some("until 9:00"))
            .unwrap()
            .contains("do not disturb is on (until 9:00)"));
    }
}
