//! The pet's way up to a window that hangs too high to climb from where it
//! stands, as windows do where they float instead of being tiled: it walks
//! under a side of the window, whirls a grappling hook, throws it up to the
//! window's bottom edge, hauls itself up the line and climbs on up the side
//! as usual.
//!
//! This is getting about, like walking and climbing, and no big stunt: it
//! does not wait for a free desktop or go with the big stunts' switch.

use super::*;

/// How far up the pet reaches, in pet heights: a window side that comes
/// down to here it climbs straight away, one that ends higher up takes the
/// hook.
pub(super) const REACH: f64 = 1.15;
/// Chance per decision, in percent by liveliness, of going for a window it
/// cannot reach,
const ODDS: [u32; 5] = [2, 6, 12, 16, 20];
/// and minutes by liveliness until it does so again by itself.
const REST: [u32; 5] = [15, 8, 4, 3, 2];
/// Whirling the hook: whole turns of 0.4 seconds (pet.css, egg-whirl).
const WHIRL_STEPS: u32 = STEPS_PER_SECOND * 6 / 5;
/// The length of line it whirls the hook on, in pet heights.
const WHIRL_LINE: f64 = 0.4;
/// How fast the hook flies up.
const HOOK_SPEED: f64 = 1000.0;
/// A tug at the line, to see that it holds.
const TUG_STEPS: u32 = STEPS_PER_SECOND * 2 / 5;
/// How fast the pet hauls itself up, on average: in pulls, one each
const HAUL_SPEED: f64 = 110.0;
/// so many steps.
const PULL_STEPS: f64 = 10.0;
/// How far it sways on the line, in radians, and how long a sway takes.
const SWAY: f64 = 0.05;
const SWAY_STEPS: f64 = 1.8 * STEPS_PER_SECOND as f64;
/// The hook catches the window this far in from its side.
const INSET: f64 = 8.0;

/// A side of a window to throw the hook at.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Spot {
    /// Where that side is, and the way to face, toward the window.
    x: f64,
    way: f64,
    /// Where the hook catches.
    catch: (f64, f64),
    /// The top the side leads to, and the window's place.
    top: Ledge,
    rect: Rect,
}

/// The hook and its line, while the pet throws it and climbs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Grapple {
    spot: Spot,
    /// Steps into the throw, then into the climb.
    steps: u32,
    /// From the hook down to the feet when the climb starts.
    drop: f64,
    stage: Rect,
}

impl Grapple {
    fn flight(&self, size: Size) -> u32 {
        let way = (self.drop - size.height).max(0.0);
        (way / HOOK_SPEED * f64::from(STEPS_PER_SECOND)).ceil() as u32 + 1
    }
}

impl Pet {
    /// The window sides above `ledge` that only the hook gets it up to.
    fn spots(&self, ledge: Ledge, ledges: &[Ledge], scene: &Scene) -> Vec<Spot> {
        let half = self.size.width / 2.0;
        let mut spots = Vec::new();
        for top in ledges {
            let Some(index) = scene
                .windows
                .iter()
                .position(|window| Some(window.id) == top.window)
            else {
                continue;
            };
            let rect = scene.windows[index].rect;
            if rect.bottom() >= ledge.y - REACH * self.size.height {
                continue;
            }
            for (way, x, side) in [(1.0, top.from, rect.x), (-1.0, top.to, rect.right())] {
                let catch = (x + way * INSET, rect.bottom());
                // A real side of the window, not a gap cut out by another,
                // with a corner that shows, and the pet fits under it.
                let fits = (x - side).abs() < 1.0
                    && ledge.holds(x)
                    && x >= half
                    && x <= scene.width - half
                    && !scene.windows[index + 1..].iter().any(|above| {
                        let cover = above.rect;
                        (cover.x..=cover.right()).contains(&catch.0)
                            && (cover.y..=cover.bottom()).contains(&(catch.1 - 1.0))
                    });
                if fits {
                    spots.push(Spot {
                        x,
                        way,
                        catch,
                        top: *top,
                        rect,
                    });
                }
            }
        }
        spots
    }

    /// Now and then, when a window hangs out of reach, it goes for it.
    /// Returns whether it does.
    pub(super) fn may_hook(&mut self, scene: &Scene) -> bool {
        let Some((ledge, _)) = self.footing.filter(|_| self.hook_rest == 0) else {
            return false;
        };
        let ledges = scene.ledges(self.size);
        !self.spots(ledge, &ledges, scene).is_empty()
            && self.chance(self.liveliness.pick(ODDS))
            && self.plan_hook(ledge, &ledges, scene)
    }

    /// Sets off to the nearest window side to throw the hook at.
    pub(super) fn plan_hook(&mut self, ledge: Ledge, ledges: &[Ledge], scene: &Scene) -> bool {
        let gap = |spot: &Spot| (spot.x - self.x).abs();
        let nearest = self
            .spots(ledge, ledges, scene)
            .into_iter()
            .min_by(|a, b| gap(a).total_cmp(&gap(b)));
        self.approach = nearest.map(|spot| (spot.x, Big::Hook));
        self.approach.is_some()
    }

    /// Under the window side it set off to: starts whirling the hook.
    pub(super) fn begin_hook(&mut self, ledge: Ledge, ledges: &[Ledge], scene: &Scene) -> bool {
        let Some(spot) = self
            .spots(ledge, ledges, scene)
            .into_iter()
            .find(|spot| (spot.x - self.x).abs() < 1.0)
        else {
            // It was moved meanwhile.
            return false;
        };
        let height = self.size.height;
        // Room for the whirl at either side, and over its head.
        let aside = 0.6 * self.size.width + 0.85 * height;
        let left = (spot.x - aside).max(0.0);
        let right = (spot.x + aside).min(scene.width);
        let top = (spot.catch.1 - 0.3 * height)
            .min(ledge.y - 1.7 * height)
            .max(0.0);
        let bottom = (ledge.y + 0.2 * height).min(scene.height);
        let stage = Rect::new(left, top, right - left, bottom - top);
        self.facing = spot.way;
        self.grapple = Some(Grapple {
            spot,
            steps: 0,
            drop: ledge.y - spot.catch.1,
            stage,
        });
        self.stage = Some(stage);
        self.trick = None;
        self.hook_rest = self.liveliness.pick(REST) * 60 * STEPS_PER_SECOND;
        self.act = Act::Throw;
        true
    }

    pub(super) fn hook_step(&mut self, ledges: &[Ledge], scene: &Scene) {
        let Some(mut grapple) = self.grapple else {
            self.start_falling();
            return;
        };
        let spot = grapple.spot;
        // Once the window moves, shrinks, closes or is covered, the hook
        // is off.
        let holds = scene
            .windows
            .iter()
            .any(|window| Some(window.id) == spot.top.window && window.rect == spot.rect)
            && ledges.contains(&spot.top);
        grapple.steps += 1;
        if self.act == Act::Throw {
            let at = self.x;
            let Some(ledge) = self.find_footing(ledges, scene) else {
                self.end_hook();
                self.start_falling();
                return;
            };
            self.stand_on(ledge, scene);
            if !holds || (self.x - at).abs() > 0.5 || ledge.y - spot.catch.1 != grapple.drop {
                self.end_hook();
                self.stand();
                return;
            }
            if grapple.steps >= WHIRL_STEPS + grapple.flight(self.size) + TUG_STEPS {
                grapple.steps = 0;
                self.footing = None;
                self.act = Act::Haul;
            }
            self.grapple = Some(grapple);
            return;
        }
        if !holds {
            self.end_hook();
            self.start_falling();
            return;
        }
        let pull = f64::from(grapple.steps) / PULL_STEPS * std::f64::consts::TAU;
        let speed = HAUL_SPEED * self.repertoire.traits.walk_speed * self.scale;
        self.y -= speed * (1.0 - 0.7 * pull.cos()) * STEP;
        // Hand on the edge, and no higher up the line than that: from here
        // the side of the window is in reach.
        let end = spot.catch.1 + self.size.height / 2.0;
        if self.y <= end {
            self.x = spot.x;
            self.end_hook();
            self.goal = Some(spot.top);
            self.act = Act::Climb;
            return;
        }
        // It sways less and less on its way up, and not at all at the top.
        let left = (self.y - end) / (grapple.drop - self.size.height / 2.0);
        let phase = f64::from(grapple.steps) / SWAY_STEPS * std::f64::consts::TAU;
        let sway = SWAY * (self.y - spot.catch.1) * left * phase.sin();
        let most = 0.25 * self.size.width;
        self.x = spot.x + sway.clamp(-most, most);
        self.grapple = Some(grapple);
    }

    /// The hook is gone, with the room it took.
    pub(super) fn end_hook(&mut self) {
        self.grapple = None;
        self.stage = None;
        self.asked = false;
    }

    /// Leaning along the line, in degrees.
    pub(super) fn hook_tilt(&self) -> f32 {
        let Some(grapple) = self.grapple.filter(|_| self.act == Act::Haul) else {
            return 0.0;
        };
        let (dx, dy) = (self.x - grapple.spot.x, self.y - grapple.spot.catch.1);
        -dx.atan2(dy.max(1.0)).to_degrees() as f32
    }

    /// The line from the hand to the hook.
    pub(super) fn hook_view(&self) -> Option<RopeView> {
        let grapple = self
            .grapple
            .filter(|_| matches!(self.act, Act::Throw | Act::Haul))?;
        let throwing = self.act == Act::Throw;
        let height = self.size.height;
        let catch = grapple.spot.catch;
        let hand = if throwing {
            // Whirled at its side, clear of the head; then the line comes
            // round over the head while it tugs at it.
            let over = grapple
                .steps
                .saturating_sub(WHIRL_STEPS + grapple.flight(self.size));
            let out = 1.0 - (f64::from(over) / f64::from(TUG_STEPS)).min(1.0);
            (
                self.x + out * 0.46 * self.size.width,
                self.y - height * (1.0 - 0.5 * out),
            )
        } else {
            let (dx, dy) = (catch.0 - self.x, catch.1 - self.y);
            let reach = dx.hypot(dy).max(1.0);
            let up = height.min(reach);
            (self.x + dx / reach * up, self.y + dy / reach * up)
        };
        let whirling = throwing && grapple.steps < WHIRL_STEPS;
        let flown = f64::from(grapple.steps.saturating_sub(WHIRL_STEPS))
            / f64::from(grapple.flight(self.size));
        Some(RopeView {
            anchor_x: catch.0.round() as i32,
            anchor_y: catch.1.round() as i32,
            hand_x: hand.0.round() as i32,
            hand_y: hand.1.round() as i32,
            shot: if throwing { flown.min(1.0) as f32 } else { 1.0 },
            grapple: true,
            whirl: if whirling {
                (WHIRL_LINE * height).round() as i32
            } else {
                0
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(windows: Vec<Window>) -> Scene {
        Scene {
            width: 1920.0,
            height: 1080.0,
            floor_margin: 0.0,
            windows,
            fullscreen: false,
            sees_windows: true,
        }
    }

    fn window(id: u64, x: f64, y: f64, width: f64, height: f64) -> Window {
        Window {
            id,
            rect: Rect::new(x, y, width, height),
        }
    }

    /// One window, its bottom 480 pixels above the floor.
    fn floating() -> Scene {
        screen(vec![window(1, 700.0, 250.0, 600.0, 350.0)])
    }

    fn standing(scene: &Scene, x: f64, scale: f64) -> Pet {
        let mut pet = Pet::sized(scene, 7, Size::ROBOT.scaled(scale));
        pet.set_scale(scale);
        pet.x = x;
        for _ in 0..3 * STEPS_PER_SECOND {
            pet.step(scene, Mind::Attending);
        }
        pet.act = Act::Stand;
        pet.left = 60 * STEPS_PER_SECOND;
        pet
    }

    /// Steps the pet until it does `act`, every view on the way.
    fn until(pet: &mut Pet, scene: &Scene, act: &str) -> Vec<PetView> {
        let mut views = Vec::new();
        for _ in 0..60 * STEPS_PER_SECOND {
            views.push(pet.step(scene, Mind::Free));
            if views.last().unwrap().act == act {
                return views;
            }
        }
        panic!("never came to {act}: at {:?}", views.last());
    }

    #[test]
    fn it_hooks_a_window_out_of_reach_and_ends_up_on_top() {
        let scene = floating();
        for (size, from, side) in [
            (PetSize::Small, 300.0, 700),
            (PetSize::Medium, 300.0, 700),
            (PetSize::Medium, 1700.0, 1300),
            (PetSize::Large, 300.0, 700),
        ] {
            let mut pet = standing(&scene, from, size.scale());
            pet.perform("grapple");
            let views = until(&mut pet, &scene, "land");
            let mut acts: Vec<&str> = views.iter().map(|view| view.act).collect();
            acts.dedup();
            assert_eq!(
                acts,
                ["stand", "walk", "shoot", "reel", "climb", "land"],
                "{size:?}"
            );
            assert_eq!(views.last().unwrap().y, 250);

            let stage = views.iter().find_map(|view| view.stage).unwrap();
            let mut last = 1080;
            for view in &views {
                let roped = matches!(view.act, "shoot" | "reel");
                assert_eq!(view.rope.is_some(), roped);
                assert_eq!(view.aloft, roped);
                let Some(rope) = view.rope else { continue };
                assert_eq!(view.stage, Some(stage), "the stage stays put");
                let area = view.area();
                assert!(area.x >= stage.x && area.right() <= stage.right());
                assert!(f64::from(view.y) <= stage.bottom());
                assert_eq!(rope.anchor_y, 600, "at the bottom edge");
                assert!(rope.hand_y >= rope.anchor_y);
                assert!((view.x - side).abs() <= 30);
                assert!(view.y <= last, "never slips");
                last = view.y;
            }
            let climb = views.iter().find(|view| view.act == "climb").unwrap();
            assert_eq!(climb.x, side);
        }
    }

    #[test]
    fn what_it_can_climb_or_not_get_hold_of_it_leaves_alone() {
        for (scene, why) in [
            (
                screen(vec![window(1, 700.0, 500.0, 600.0, 500.0)]),
                "in reach",
            ),
            (
                screen(vec![window(1, 700.0, 50.0, 600.0, 350.0)]),
                "no room on top",
            ),
            (
                screen(vec![window(1, 0.0, 250.0, 1920.0, 350.0)]),
                "sides at the screen's own",
            ),
            (
                screen(vec![
                    window(1, 700.0, 250.0, 600.0, 350.0),
                    window(2, 650.0, 500.0, 700.0, 200.0),
                ]),
                "another window over the corners",
            ),
        ] {
            let pet = standing(&scene, 300.0, 1.0);
            let ledges = scene.ledges(pet.size);
            let spots = pet.spots(ledges[0], &ledges, &scene);
            assert!(
                spots.iter().all(|spot| spot.top.window != Some(1)),
                "{why}: {spots:?}"
            );
        }
    }

    #[test]
    fn a_window_in_arms_reach_needs_no_hook() {
        // Its bottom is a pet's height above the floor.
        let scene = screen(vec![window(1, 700.0, 400.0, 600.0, 580.0)]);
        let pet = standing(&scene, 695.0, 1.0);
        let ledges = scene.ledges(pet.size);
        assert!(pet.spots(ledges[0], &ledges, &scene).is_empty());
        let mut walker = pet.clone();
        walker.facing = 1.0;
        walker.x = 702.0;
        assert!(walker.window_side(698.0, &ledges, &scene).is_some());
    }

    #[test]
    fn when_the_window_goes_or_moves_so_does_the_hook() {
        for next in [
            screen(vec![]),
            screen(vec![window(1, 760.0, 250.0, 600.0, 350.0)]),
        ] {
            let scene = floating();
            let mut pet = standing(&scene, 600.0, 1.0);
            pet.perform("grapple");
            until(&mut pet, &scene, "shoot");
            let view = pet.step(&next, Mind::Free);
            assert_eq!((view.act, view.y), ("stand", 1080));
            assert!(view.rope.is_none() && view.stage.is_none());

            let mut pet = standing(&scene, 600.0, 1.0);
            pet.perform("grapple");
            until(&mut pet, &scene, "reel");
            for _ in 0..STEPS_PER_SECOND {
                pet.step(&scene, Mind::Free);
            }
            let view = pet.step(&next, Mind::Free);
            assert_eq!(view.act, "fall");
            assert!(view.rope.is_none() && view.stage.is_none());
        }
    }

    #[test]
    fn picking_it_up_or_asking_permission_ends_the_climb() {
        let scene = floating();
        let mut pet = standing(&scene, 600.0, 1.0);
        pet.perform("grapple");
        until(&mut pet, &scene, "reel");
        for _ in 0..2 * STEPS_PER_SECOND {
            pet.step(&scene, Mind::Free);
        }
        let mut held = pet.clone();
        held.grab(700.0, 900.0);
        let view = held.step(&scene, Mind::Free);
        assert_eq!(view.act, "held");
        assert!(view.rope.is_none() && view.stage.is_none());

        pet.set_asking(true);
        let view = pet.step(&scene, Mind::Attending);
        assert_eq!(view.act, "fall");
        assert!(view.rope.is_none() && view.stage.is_none());
    }

    #[test]
    fn without_a_window_to_hook_it_swings_as_asked_before() {
        let scene = screen(vec![]);
        let mut pet = standing(&scene, 300.0, 1.0);
        pet.perform("grapple");
        until(&mut pet, &scene, "swing");
    }

    /// Minutes until each of a few pets, left alone on the floor, first
    /// stands on the floating window.
    fn minutes_to_the_top(lively: u8, desk_in_use: bool, hook: bool) -> Vec<f64> {
        let scene = floating();
        (1..=12)
            .map(|seed| {
                let mut pet = Pet::new(&scene, seed);
                pet.set_liveliness(Liveliness::new(lively));
                pet.set_extras(Extras {
                    stunts: false,
                    visitors: false,
                    ..Extras::default()
                });
                pet.set_desktop(Some(!desk_in_use), false);
                let limit = 60 * 60 * STEPS_PER_SECOND;
                let steps = (0..limit)
                    .find(|_| {
                        if !hook {
                            pet.hook_rest = 2;
                        }
                        let view = pet.step(&scene, Mind::Free);
                        view.y == 250 && view.act != "fall"
                    })
                    .unwrap_or(limit);
                f64::from(steps) / f64::from(60 * STEPS_PER_SECOND)
            })
            .collect()
    }

    #[test]
    fn left_alone_it_gets_up_to_a_floating_window_in_a_while() {
        // With the desktop in use and big stunts off: this is getting about.
        let mut minutes = minutes_to_the_top(3, true, true);
        minutes.sort_by(f64::total_cmp);
        assert!(minutes[6] < 5.0, "{minutes:?}");
        // Without the hook it hardly ever does.
        let mut before = minutes_to_the_top(3, true, false);
        before.sort_by(f64::total_cmp);
        assert!(before[6] > 2.0 * minutes[6], "{before:?} {minutes:?}");
    }

    #[test]
    fn it_rests_between_throws_and_leaves_it_while_attending() {
        let scene = floating();
        let mut pet = standing(&scene, 300.0, 1.0);
        pet.set_extras(Extras {
            stunts: false,
            ..Extras::default()
        });
        pet.set_liveliness(Liveliness::new(5));
        let mut thrown = Vec::new();
        let mut last = "";
        for step in 0..60 * 60 * STEPS_PER_SECOND {
            let view = pet.step(&scene, Mind::Free);
            if view.act == "shoot" && last != "shoot" {
                thrown.push(step);
            }
            last = view.act;
        }
        assert!(thrown.len() >= 3, "{thrown:?}");
        let rest = 2 * 60 * STEPS_PER_SECOND;
        assert!(thrown.windows(2).all(|pair| pair[1] - pair[0] >= rest));

        let mut pet = standing(&scene, 300.0, 1.0);
        for _ in 0..10 * 60 * STEPS_PER_SECOND {
            assert_ne!(pet.step(&scene, Mind::Attending).act, "shoot");
        }
    }
}
