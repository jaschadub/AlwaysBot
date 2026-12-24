//! Where sheets lie on the canvas. All lengths are the page's own units,
//! from the canvas's top left corner.

use serde::{Deserialize, Serialize};

/// Space kept between sheets and to the edges.
pub const GAP: f64 = 18.0;
pub const MIN_WIDTH: f64 = 240.0;
pub const MIN_HEIGHT: f64 = 120.0;
/// The usual width of a sheet.
pub const WIDTH: f64 = 344.0;
/// Under this width the page shows one sheet at a time and ignores places.
pub const NARROW: f64 = 720.0;
/// The height of a sheet's bar, with its title.
const BAR: f64 = 44.0;
/// So much of a sheet's bar always stays on the canvas to take it by.
const REACH: f64 = 80.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    fn overlap(&self, other: &Rect) -> f64 {
        let w = (self.x + self.w).min(other.x + other.w) - self.x.max(other.x);
        let h = (self.y + self.h).min(other.y + other.h) - self.y.max(other.y);
        w.max(0.0) * h.max(0.0)
    }

    fn grown(&self, by: f64) -> Rect {
        Rect::new(
            self.x - by,
            self.y - by,
            self.w + 2.0 * by,
            self.h + 2.0 * by,
        )
    }
}

/// `rect` with a sane size and its bar within `room`.
pub fn clamp(rect: Rect, room: Rect) -> Rect {
    let fine = |n: f64, fallback: f64| if n.is_finite() { n } else { fallback };
    let w = fine(rect.w, WIDTH).clamp(MIN_WIDTH, room.w.max(MIN_WIDTH));
    let h = fine(rect.h, MIN_HEIGHT).clamp(MIN_HEIGHT, room.h.max(MIN_HEIGHT));
    let x = fine(rect.x, room.x);
    let y = fine(rect.y, room.y);
    let (left, right) = (room.x + REACH - w, room.x + room.w - REACH);
    let bottom = (room.y + room.h - 40.0).max(room.y);
    Rect {
        x: x.clamp(left, right.max(left)).round(),
        y: y.clamp(room.y, bottom).round(),
        w: w.round(),
        h: h.round(),
    }
}

/// `rect` moved, and made smaller if it must be, to lie wholly in `room`.
pub fn within(rect: Rect, room: Rect) -> Rect {
    let w = rect.w.min(room.w.max(MIN_WIDTH));
    let h = rect.h.min(room.h.max(MIN_HEIGHT));
    Rect {
        x: rect.x.min(room.x + room.w - w).max(room.x),
        y: rect.y.min(room.y + room.h - h).max(room.y),
        w,
        h,
    }
}

/// A sheet made shorter to fit a free spot is no shorter than this.
const SHORT: f64 = 200.0;

/// A place in `room` for a sheet of this size: the free spot nearest the
/// top right, if need be for a shorter sheet, whose text then scrolls. With
/// no free spot, one that leaves the bars of the others in sight if it can,
/// and covers the least of them. `taken` holds the other sheets.
pub fn place(w: f64, h: f64, taken: &[Rect], room: Rect) -> Rect {
    let whole = spot_for(w, h, taken, room);
    let spots: Vec<Rect> = std::iter::once(whole)
        .chain(
            [0.85, 0.7, 0.55]
                .into_iter()
                .map(|part| h * part)
                .filter(|h| *h >= SHORT)
                .map(|h| spot_for(w, h, taken, room)),
        )
        .collect();
    let bars_in_sight = |spot: &&Rect| taken.iter().all(|t| spot.overlap(&bar(t)) <= 0.0);
    spots
        .iter()
        .find(|spot| is_free(spot, taken))
        .or_else(|| spots.iter().find(bars_in_sight))
        .copied()
        .unwrap_or(whole)
}

/// Whether `spot` covers none of `taken`.
pub fn is_free(spot: &Rect, taken: &[Rect]) -> bool {
    taken.iter().all(|t| spot.overlap(t) <= 0.0)
}

fn bar(sheet: &Rect) -> Rect {
    Rect::new(sheet.x, sheet.y, sheet.w, BAR)
}

fn spot_for(w: f64, h: f64, taken: &[Rect], room: Rect) -> Rect {
    let size = clamp(Rect::new(room.x, room.y, w, h), room);
    let (w, h) = (size.w, size.h);
    // Sheets line up with the room's edges and with each other's.
    let mut xs = vec![room.x + room.w - w - GAP, room.x + GAP];
    let mut ys = vec![room.y + GAP];
    for other in taken {
        xs.extend([
            other.x - GAP - w,
            other.x + other.w + GAP,
            other.x,
            other.x + other.w - w,
        ]);
        ys.extend([
            other.y,
            other.y + other.h + GAP,
            other.y - GAP - h,
            other.y + BAR,
        ]);
    }
    let right = (room.x + room.w - w - GAP).max(room.x);
    let low = (room.y + room.h - h).max(room.y);
    xs.retain(|x| (room.x..=right).contains(x));
    ys.retain(|y| (room.y..=low.max(room.y + GAP)).contains(y));
    if xs.is_empty() {
        xs.push(right);
    }
    if ys.is_empty() {
        ys.push(room.y);
    }
    let mut best: Option<(f64, f64, Rect)> = None;
    for &x in &xs {
        for &y in &ys {
            let spot = Rect::new(x, y, w, h);
            let covered: f64 = taken
                .iter()
                // A hidden title is worse than hidden text.
                .map(|t| spot.grown(GAP / 2.0 - 1.0).overlap(t) + 50.0 * spot.overlap(&bar(t)))
                .sum();
            let far = (right - x) + 1.5 * (y - room.y);
            let better = best.is_none_or(|(least, near, _)| {
                covered < least - 1.0 || (covered <= least + 1.0 && far < near)
            });
            if better {
                best = Some((covered, far, spot));
            }
        }
    }
    let mut spot = best.map_or(size, |(_, _, spot)| spot);
    // Exactly on top of another, it would hide it: step it aside.
    while taken
        .iter()
        .any(|t| (t.x - spot.x).abs() < 4.0 && (t.y - spot.y).abs() < 4.0)
    {
        spot.x -= 28.0;
        spot.y += 28.0;
    }
    clamp(spot, room)
}

/// The most any of these may take for all of them to fit in `space`.
fn share(heights: &[f64], space: f64) -> f64 {
    let mut sorted = heights.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mut left = space;
    for (i, h) in sorted.iter().enumerate() {
        let even = left / (sorted.len() - i) as f64;
        if *h > even {
            return even;
        }
        left -= h;
    }
    f64::INFINITY
}

/// Lays sheets out side by side, in columns, in the order given. Each
/// keeps its height unless its column is too short for them all: then the
/// tall ones share what the short ones leave.
pub fn tidy(heights: &[f64], room: Rect) -> Vec<Rect> {
    let n = heights.len();
    if n == 0 {
        return Vec::new();
    }
    let most = (((room.w - GAP) / (MIN_WIDTH + 60.0 + GAP)).floor() as usize).max(1);
    let columns = n.min(most);
    let w =
        ((room.w - GAP * (columns as f64 + 1.0)) / columns as f64).clamp(MIN_WIDTH, WIDTH * 1.3);
    let left = room.x + (room.w - columns as f64 * (w + GAP) + GAP) / 2.0;
    // Each sheet goes under the shortest column so far.
    let mut stacks: Vec<Vec<usize>> = vec![Vec::new(); columns];
    let mut tall = vec![0.0_f64; columns];
    for (i, h) in heights.iter().enumerate() {
        let c = (0..columns)
            .min_by(|a, b| tall[*a].total_cmp(&tall[*b]))
            .unwrap_or(0);
        stacks[c].push(i);
        tall[c] += h + GAP;
    }
    let mut out = vec![Rect::default(); n];
    for (c, stack) in stacks.iter().enumerate() {
        let space = room.h - GAP * (stack.len() as f64 + 1.0);
        let most = share(
            &stack.iter().map(|&i| heights[i]).collect::<Vec<_>>(),
            space,
        );
        let mut y = room.y + GAP;
        for &i in stack {
            let h = heights[i].min(most).max(MIN_HEIGHT);
            out[i] = clamp(Rect::new(left + c as f64 * (w + GAP), y, w, h), room);
            y += h + GAP;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 1280.0,
        h: 700.0,
    };

    #[test]
    fn new_sheets_take_free_room() {
        let mut taken = Vec::new();
        for _ in 0..3 {
            let spot = place(380.0, 420.0, &taken, ROOM);
            assert!(
                taken.iter().all(|t| spot.overlap(t) == 0.0),
                "{taken:?} {spot:?}"
            );
            taken.push(spot);
        }
        assert!(taken[0].x > 800.0, "the first goes right: {:?}", taken[0]);
        // No room left: it still lands on the canvas, not exactly on another.
        let spot = place(380.0, 420.0, &taken, ROOM);
        assert_eq!(clamp(spot, ROOM), spot);
        assert!(taken.iter().all(|t| (t.x, t.y) != (spot.x, spot.y)));
    }

    #[test]
    fn with_no_room_left_the_titles_stay_in_sight() {
        let mut taken: Vec<Rect> = Vec::new();
        for n in 0..5 {
            let spot = place(344.0, 460.0, &taken, Rect::new(0.0, 0.0, 1120.0, 700.0));
            for other in &taken {
                assert_eq!(spot.overlap(&bar(other)), 0.0, "{n}: {taken:?} {spot:?}");
            }
            taken.push(spot);
        }
    }

    #[test]
    fn a_sheet_can_always_be_reached() {
        for rect in [
            Rect::new(-5000.0, -50.0, 300.0, 300.0),
            Rect::new(9000.0, 9000.0, 300.0, 300.0),
            Rect::new(f64::NAN, f64::INFINITY, f64::NAN, -1.0),
            Rect::new(0.0, 0.0, 99_999.0, 99_999.0),
        ] {
            let fixed = clamp(rect, ROOM);
            assert!(fixed.x + fixed.w >= REACH && fixed.x <= ROOM.w - REACH);
            assert!(fixed.y >= 0.0 && fixed.y <= ROOM.h - 40.0);
            assert!(fixed.w <= ROOM.w && fixed.h <= ROOM.h);
        }
        // Even on a canvas with next to no room.
        clamp(
            Rect::new(0.0, 0.0, 300.0, 300.0),
            Rect::new(0.0, 0.0, 10.0, 10.0),
        );
    }

    #[test]
    fn tidy_lays_them_side_by_side() {
        let laid = tidy(&[300.0, 200.0, 500.0, 250.0, 100.0], ROOM);
        for (i, a) in laid.iter().enumerate() {
            assert!(a.x >= 0.0 && a.x + a.w <= ROOM.w);
            for b in &laid[i + 1..] {
                assert_eq!(a.overlap(b), 0.0, "{laid:?}");
            }
        }
        assert!(tidy(&[], ROOM).is_empty());
    }

    #[test]
    fn a_short_sheet_keeps_its_height_beside_a_tall_one() {
        assert_eq!(share(&[100.0, 700.0], 600.0), 500.0);
        assert_eq!(share(&[400.0, 500.0], 600.0), 300.0);
        assert_eq!(share(&[100.0, 200.0], 600.0), f64::INFINITY);
    }

    #[test]
    fn a_sheet_is_made_shorter_before_it_covers_another() {
        let room = Rect::new(0.0, 0.0, 400.0, 630.0);
        let there = Rect::new(38.0, 18.0, 344.0, 312.0);
        let spot = place(344.0, 330.0, &[there], room);
        assert_eq!(spot.overlap(&there), 0.0);
        assert!(spot.h >= SHORT && spot.y + spot.h <= 630.0);
        // Nothing is free: it keeps its size and covers some.
        let full = Rect::new(18.0, 18.0, 364.0, 590.0);
        assert_eq!(place(344.0, 330.0, &[full], room).h, 330.0);
    }
}
