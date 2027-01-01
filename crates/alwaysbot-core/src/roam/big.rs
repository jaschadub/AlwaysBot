//! The pet's big stunts, beyond the rope swing: hopping up windows that form steps to plant a flag on the
//! highest, the cannon, the zip line, the balloon ride and the
//! helicopter backpack and the binary shower, and, very rarely, a visit from
//! another character in the user's collection.
//!
//! Each prop (cannon, line, balloon, backpack, shower, flag) is described here and drawn by
//! the page the same way for every character, at any size. A stunt that
//! takes the pet across the screen says how much room it needs from start
//! to end, so the pet's window is sized once for all of it.

use super::*;

/// Chance per decision, in percent by liveliness, of a big stunt (the rope
/// swing among them) when the pet is free and calm.
pub(super) const STUNT_ODDS: [u32; 5] = [0, 1, 2, 4, 6];
/// Chance per decision, per thousand by liveliness, of a visitor.
pub(super) const VISIT_ODDS: [u32; 5] = [0, 1, 2, 3, 4];
/// Minutes by liveliness from the start of one big stunt or visit until the
/// pet starts another by itself,
const ANY_REST: [u32; 5] = [6, 6, 3, 2, 1];
/// and until it does the same one again. Where it stands may rule most of
/// them out (high up on a window there is no room for the balloon), and
/// without this the few that fit would come over and over.
const SAME_REST: [u32; 5] = [45, 45, 30, 20, 15];

/// Of a hop, the shortest; a higher step takes longer.
const HOP_STEPS: f64 = 0.45 * STEPS_PER_SECOND as f64;
const PLANT_STEPS: u32 = STEPS_PER_SECOND * 6 / 5;
/// A planted flag stays this long while the pet is near it.
const FLAG_STEPS: u32 = 45 * STEPS_PER_SECOND;
const ROLL_STEPS: u32 = STEPS_PER_SECOND * 4 / 5;
const LOAD_STEPS: u32 = STEPS_PER_SECOND / 2;
const FUSE_STEPS: u32 = STEPS_PER_SECOND;
/// How long the smoke from the cannon's mouth shows.
const BOOM_STEPS: u32 = STEPS_PER_SECOND * 4 / 5;
const CANNON_ANGLE: f64 = 50.0;
const TADA_STEPS: u32 = STEPS_PER_SECOND * 3 / 2;
const RIG_STEPS: u32 = STEPS_PER_SECOND * 6 / 5;
/// Of the rig, the part where the pole goes up; then the line flies.
const POLE_STEPS: u32 = STEPS_PER_SECOND * 2 / 5;
const ZIP_TOP_SPEED: f64 = 520.0;
const INFLATE_STEPS: u32 = STEPS_PER_SECOND * 8 / 5;
const RISE_SPEED: f64 = 95.0;
const POP_STEPS: u32 = STEPS_PER_SECOND * 2 / 5;
const FADE_STEPS: u32 = STEPS_PER_SECOND * 3 / 5;
// The helicopter backpack.
/// Getting it on: the pack, its mast and blades, then the handles.
const STRAP_STEPS: u32 = STEPS_PER_SECOND * 12 / 5;
const COPTER_SPEED: f64 = 400.0;
/// How fast it goes once it has lost control, on its way to the crash.
const CRASH_SPEED: f64 = 640.0;
/// How much of the way to the speed it wants it gets in one step.
const COPTER_STEERING: f64 = 0.12;
/// A leg of the flight that takes longer than this is over.
const LEG_STEPS: u32 = 5 * STEPS_PER_SECOND;
/// From its feet up to the rotor, in pet heights (pet.js draws it there).
const ROTOR_UP: f64 = 1.36;
/// Stuck to the top of the screen, before it drops.
const BONK_STEPS: u32 = STEPS_PER_SECOND * 4 / 5;
/// How much of the screen, in square pixels, it flies about in at most. The
/// pet's window covers all of that for the whole flight, and what it costs to
/// show goes by its size.
const COPTER_STAGE: f64 = 1_500_000.0;
/// How long the pieces of the backpack fly about (pet.js, WRECK_SECONDS).
const WRECK_STEPS: u32 = STEPS_PER_SECOND * 7 / 2;
/// The shower: its arm comes out of the side of the screen, the ones and
/// zeros pour, and it goes back while the pet drips.
const ARM_STEPS: u32 = STEPS_PER_SECOND * 7 / 10;
const POUR_STEPS: u32 = STEPS_PER_SECOND * 18 / 5;
const DRIP_STEPS: u32 = STEPS_PER_SECOND * 4 / 5;
const SHOWER_STEPS: u32 = ARM_STEPS + POUR_STEPS + DRIP_STEPS;
/// The hair dryer: it comes out at the same side, waits a beat, blows, and
/// goes back once the last digits are gone.
const NOZZLE_STEPS: u32 = STEPS_PER_SECOND / 2;
const BEAT_STEPS: u32 = STEPS_PER_SECOND * 2 / 5;
const BLOW_STEPS: u32 = STEPS_PER_SECOND * 13 / 5;
const DRYER_STEPS: u32 = NOZZLE_STEPS + BEAT_STEPS + BLOW_STEPS + NOZZLE_STEPS;
const WAVE_STEPS: u32 = STEPS_PER_SECOND * 5 / 2;
const VISITOR_SPEED: f64 = 90.0;

/// A big stunt, as the user asks for it or the pet picks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Big {
    Stairs,
    Cannon,
    Zip,
    Balloon,
    Copter,
    Shower,
    /// The grappling hook up to a window (see [`super::hook`]): no stunt but
    /// a way up, asked for and walked to like one.
    Hook,
    Visit,
}

/// How long ago each big stunt last started, in steps, asked for or not:
/// one place for each [`Big`] and the last for the rope swing.
#[derive(Debug, Clone, Copy)]
pub(super) struct Since([u32; Since::KINDS]);

impl Since {
    const KINDS: usize = Big::Visit as usize + 2;

    /// None of them yet.
    pub(super) fn never() -> Self {
        Self([u32::MAX; Self::KINDS])
    }

    /// `None` is the rope swing.
    fn place(stunt: Option<Big>) -> usize {
        stunt.map_or(Self::KINDS - 1, |big| big as usize)
    }

    pub(super) fn started(&mut self, stunt: Option<Big>) {
        self.0[Self::place(stunt)] = 0;
    }

    pub(super) fn tick(&mut self) {
        for steps in &mut self.0 {
            *steps = steps.saturating_add(1);
        }
    }

    /// Whether the last one, whichever it was, is long enough ago.
    pub(super) fn rested(&self, lively: Liveliness) -> bool {
        let rest = lively.pick(ANY_REST) * 60 * STEPS_PER_SECOND;
        self.0.iter().all(|steps| *steps >= rest)
    }

    /// Whether this one is long enough ago to do again.
    pub(super) fn fresh(&self, stunt: Option<Big>, lively: Liveliness) -> bool {
        self.0[Self::place(stunt)] >= lively.pick(SAME_REST) * 60 * STEPS_PER_SECOND
    }
}

impl Big {
    /// The stunt a trick's name asks for (see [`crate::mood::Trick`]).
    pub(super) fn named(trick: &str) -> Option<Big> {
        Some(match trick {
            "stairs" => Big::Stairs,
            "cannon" => Big::Cannon,
            "zipline" => Big::Zip,
            "balloon" => Big::Balloon,
            "shower" => Big::Shower,
            "copter" => Big::Copter,
            "grapple" => Big::Hook,
            "visit" => Big::Visit,
            _ => return None,
        })
    }
}

/// A hop up to the next window top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Hop {
    from: (f64, f64),
    to: (f64, f64),
    ledge: Ledge,
    steps: u32,
    length: u32,
    /// How far above the straight line from start to end the arc rises.
    arc: f64,
}

/// The little flag on top of the highest step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Flag {
    x: f64,
    y: f64,
    window: Option<u64>,
    window_x: f64,
    /// How far up the pole the flag is, 0 to 1.
    raised: f64,
    left: u32,
}

/// The cannon and the flight out of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Cannon {
    /// Where its wheels stand.
    axle: (f64, f64),
    way: f64,
    length: f64,
    steps: u32,
    /// Steps since it went off, once it has.
    fired: Option<u32>,
    /// The speed it fires the pet at.
    speed: (f64, f64),
    stage: Rect,
}

impl Cannon {
    fn radians() -> f64 {
        CANNON_ANGLE.to_radians()
    }

    /// The middle of the cannon's mouth, where the pet's feet go in.
    fn mouth(&self) -> (f64, f64) {
        let wheel = 0.22 * self.length;
        let angle = Self::radians();
        (
            self.axle.0 + self.way * self.length * angle.cos(),
            self.axle.1 - wheel - self.length * angle.sin(),
        )
    }

    fn view(&self, phase: &'static str, size: Size) -> PropView {
        let roll = (f64::from(self.steps) / f64::from(ROLL_STEPS)).min(1.0);
        PropView {
            kind: "cannon",
            phase,
            points: vec![point(self.axle)],
            size: self.length.round() as i32,
            angle: CANNON_ANGLE as f32,
            facing: facing(self.way),
            t: if phase == "roll" { roll as f32 } else { 1.0 },
            u: self.fired.map_or(0.0, |steps| {
                (f64::from(steps) / f64::from(BOOM_STEPS)).min(1.0)
            }) as f32,
            fade: 1.0,
            scale: (size.height / Size::ROBOT.height) as f32,
        }
    }
}

/// The zip line, from a pole on the window top it starts on to one on the
/// window top it ends on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Zip {
    /// Where the line is tied at either end, at the tops of the poles.
    start: (f64, f64),
    end: (f64, f64),
    pole: f64,
    way: f64,
    steps: u32,
    /// How far along the line the handle is, and how fast it goes.
    along: f64,
    speed: f64,
    stage: Rect,
}

impl Zip {
    fn length(&self) -> f64 {
        (self.end.0 - self.start.0).hypot(self.end.1 - self.start.1)
    }

    fn handle(&self) -> (f64, f64) {
        let length = self.length().max(1.0);
        let along = self.along / length;
        (
            self.start.0 + (self.end.0 - self.start.0) * along,
            self.start.1 + (self.end.1 - self.start.1) * along,
        )
    }

    fn view(&self, phase: &'static str, size: Size) -> PropView {
        let pole = (f64::from(self.steps) / f64::from(POLE_STEPS)).min(1.0);
        let line =
            f64::from(self.steps.saturating_sub(POLE_STEPS)) / f64::from(RIG_STEPS - POLE_STEPS);
        PropView {
            kind: "zipline",
            phase,
            points: vec![point(self.start), point(self.end), point(self.handle())],
            size: self.pole.round() as i32,
            angle: 0.0,
            facing: facing(self.way),
            t: if phase == "rig" {
                line.clamp(0.0, 1.0) as f32
            } else {
                1.0
            },
            u: if phase == "rig" { pole as f32 } else { 1.0 },
            fade: 1.0,
            scale: (size.height / Size::ROBOT.height) as f32,
        }
    }
}

/// The balloon ride, up to the top of the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Balloon {
    steps: u32,
    /// How far the breeze may carry it, either way, and the breeze.
    from: f64,
    to: f64,
    wind: f64,
    /// Of the sway, in radians.
    phase: f64,
    radius: f64,
    string: f64,
    stage: Rect,
}

/// The flight on the helicopter backpack.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Copter {
    /// Steps into the current part: strapping in, a leg, the crash.
    steps: u32,
    /// Steps since it started, for the wobble.
    clock: u32,
    /// Where it is headed.
    target: (f64, f64),
    /// Steps it flies before it loses control at the next turn.
    fuel: u32,
    crash: Option<Crash>,
    velocity: (f64, f64),
    /// Half the rotor's width.
    span: f64,
    /// Where the feet may go while all is well.
    room: Rect,
    /// The sides of the stage; one of them may be the screen's.
    stage: Rect,
}

/// What it flies into in the end.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Crash {
    Top,
    /// A side: -1 for the left, 1 for the right.
    Side(f64),
}

/// The binary shower at a side of the screen: a shower head over the pet,
/// then a hair dryer, both out of that side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Shower {
    /// Which side of the screen: -1 left, 1 right.
    side: f64,
    /// Where the pet stands under it.
    spot: (f64, f64),
    /// What the sizes of the props go by.
    unit: f64,
    /// Steps into the act under way.
    steps: u32,
    stage: Rect,
}

impl Shower {
    fn pouring(&self, act: Act) -> bool {
        act == Act::Shower && (ARM_STEPS..ARM_STEPS + POUR_STEPS).contains(&self.steps)
    }

    /// How long the dryer has blown, in steps; 0 before it does.
    fn blown(&self, act: Act) -> u32 {
        if act != Act::Blowdry {
            return 0;
        }
        self.steps
            .saturating_sub(NOZZLE_STEPS + BEAT_STEPS)
            .min(BLOW_STEPS)
    }

    /// How far out a prop is that takes `steps` to come out and is back in
    /// after `total`.
    fn out(&self, steps: u32, total: u32) -> f32 {
        let step = |n: u32| f64::from(n) / f64::from(steps);
        ease(step(self.steps).min(step(total.saturating_sub(self.steps)))) as f32
    }

    fn view(&self, act: Act, size: Size) -> PropView {
        let (x, y) = self.spot;
        let (head, dryer, phase) = if act == Act::Shower {
            let phase = if self.pouring(act) {
                "pour"
            } else if self.steps < ARM_STEPS {
                "ready"
            } else {
                "drip"
            };
            (self.out(ARM_STEPS, SHOWER_STEPS), 0.0, phase)
        } else {
            let blown = self.blown(act);
            let phase = if blown == 0 {
                "drip"
            } else if blown < BLOW_STEPS {
                "blow"
            } else {
                "calm"
            };
            (0.0, self.out(NOZZLE_STEPS, DRYER_STEPS), phase)
        };
        PropView {
            kind: "shower",
            phase,
            points: vec![
                point((x, y - size.height - 0.3 * self.unit)),
                point((
                    x + self.side * (0.5 * size.width + 0.25 * self.unit),
                    y - 0.52 * size.height,
                )),
                point((x + self.side * self.reach(size), y)),
            ],
            size: self.unit.round() as i32,
            angle: 0.0,
            facing: facing(self.side),
            t: head,
            u: dryer,
            fade: 1.0,
            scale: (size.height / Size::ROBOT.height) as f32,
        }
    }

    /// From the middle of the pet to the side of the screen.
    fn reach(&self, size: Size) -> f64 {
        Self::room(size, self.unit)
    }

    fn room(size: Size, unit: f64) -> f64 {
        0.5 * size.width + 0.85 * unit
    }
}

/// Another character on a visit.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Visit {
    guest: Guest,
    /// Where its feet are, across the floor.
    x: f64,
    y: f64,
    way: f64,
    /// Where it stops to wave, and the edge it came from and goes back to.
    meet: f64,
    edge: f64,
    phase: Phase,
    steps: u32,
    stage: Rect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    In,
    Wave,
    Out,
}

/// One of the user's other characters: its pack's id and its size as
/// drawn, at the same pet size as the pet.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Guest {
    pub id: String,
    pub size: Size,
}

/// A prop fading away after its stunt.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Leftover {
    prop: PropView,
    left: u32,
    total: u32,
    stage: Rect,
}

/// A prop, for drawing. What the points are depends on the kind:
///
/// - `cannon`: where its wheels stand. `size` is the barrel's length,
///   `angle` how far up it points, in degrees; `t` how far it has rolled
///   in, `u` how far the smoke from its mouth has blown, 0 before it fires.
///   `phase` is roll, load, fuse, fire or done.
/// - `zipline`: the tops of the two poles, then the handle. `size` is a
///   pole's height; `u` how far the first pole is up, `t` how far the line
///   has flown to the other one.
/// - `balloon`: the end of the string in the pet's hand, then the middle of
///   the balloon. `size` is its radius; `t` how far it is blown up, `u`
///   how far it has burst, 0 while whole.
/// - `copter`: the pet's feet, then the middle of the rotor. `size` is half
///   the rotor's width, `angle` the lean of the pet and its backpack about
///   the feet, in degrees; `t` how far the backpack has unfolded. `phase`
///   is strap, copter, or broken-top or broken-side by what it hit; `u` is
///   how far it has lost control, and once broken, how far its pieces
///   have flown.
/// - `shower`: the underside of the shower head, the mouth of the hair
///   dryer, then the side of the screen at the pet's feet. `facing` is that
///   side, `size` what the props' sizes go by; `t` how far the shower's arm
///   is out, `u` how far the dryer is. `phase` is ready, pour, drip, blow or
///   calm (the dryer goes back).
/// - `flag`: the foot of its pole. `size` is the pole's height, `t` how far
///   up the flag is.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PropView {
    pub kind: &'static str,
    pub phase: &'static str,
    pub points: Vec<[i32; 2]>,
    pub size: i32,
    pub angle: f32,
    /// "left" or "right", the way the stunt goes.
    pub facing: &'static str,
    pub t: f32,
    pub u: f32,
    /// 1 while it shows, down to 0 as it fades away.
    pub fade: f32,
    /// The pet's height over the robot's, for line widths and the like.
    pub scale: f32,
}

impl PropView {
    /// The same prop, moved by this much.
    pub fn shifted(mut self, dx: i32, dy: i32) -> Self {
        for point in &mut self.points {
            point[0] += dx;
            point[1] += dy;
        }
        self
    }
}

/// A visiting character, for drawing.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct VisitorView {
    /// Its character pack.
    pub id: String,
    /// The middle of its feet.
    pub x: i32,
    pub y: i32,
    pub facing: &'static str,
    /// walk, wave or stand.
    pub act: &'static str,
}

impl VisitorView {
    pub fn shifted(self, dx: i32, dy: i32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            ..self
        }
    }
}

fn point((x, y): (f64, f64)) -> [i32; 2] {
    [x.round() as i32, y.round() as i32]
}

fn facing(way: f64) -> &'static str {
    if way < 0.0 {
        "left"
    } else {
        "right"
    }
}

fn ease(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Pet {
    /// Tells the pet about the user's other characters, who may visit.
    pub fn set_guests(&mut self, guests: Vec<Guest>) {
        if let Some(visit) = &self.visit {
            if !guests.iter().any(|g| g.id == visit.guest.id) {
                self.visit = None;
                if matches!(self.act, Act::Greet | Act::Wave) {
                    self.stand();
                }
            }
        }
        self.guests = guests;
    }

    /// Big stunts switched off: whatever is under way stops, and a pet in
    /// the air drops.
    pub(super) fn end_big_stunts(&mut self) {
        let airborne = matches!(
            self.act,
            Act::Hop
                | Act::Fired
                | Act::Zip
                | Act::Rise
                | Act::Pop
                | Act::Copter
                | Act::Bonk
                | Act::Haul
        );
        let busy = self.act.big() || self.act == Act::Plant;
        self.clear_big();
        if airborne {
            self.start_falling();
        } else if busy {
            self.stand();
        }
    }

    /// Picked up: every stunt is off, the visitor gone.
    pub(super) fn drop_big_stunts(&mut self) {
        self.clear_big();
        self.visit = None;
    }

    fn clear_big(&mut self) {
        self.wanted = None;
        self.approach = None;
        self.grapple = None;
        self.hop = None;
        self.stairs.clear();
        self.cannon = None;
        self.zip = None;
        self.balloon = None;
        self.copter = None;
        self.shower = None;
        self.leftover = None;
        self.asked = false;
        if self.act.big() {
            self.stage = None;
        }
    }

    /// Visitors switched off, or the pet is wanted: the visitor heads off.
    pub(super) fn send_visitor_off(&mut self) {
        if let Some(visit) = &mut self.visit {
            if visit.phase != Phase::Out {
                visit.phase = Phase::Out;
                visit.way = -visit.way;
                visit.steps = 0;
            }
        }
    }

    /// Starts one of the big stunts that fit where the pet is, the rope
    /// swing among them, in a random order, leaving out those it did not
    /// long ago. Returns whether one started.
    pub(super) fn any_big_stunt(&mut self, scene: &Scene) -> bool {
        let Some((ledge, _)) = self.footing else {
            return false;
        };
        let ledges = scene.ledges(self.size);
        let mut order = [
            None,
            Some(Big::Cannon),
            Some(Big::Balloon),
            Some(Big::Copter),
            Some(Big::Shower),
            Some(Big::Zip),
            Some(Big::Stairs),
        ];
        for i in (1..order.len()).rev() {
            let j = self.between(0, i as u32) as usize;
            order.swap(i, j);
        }
        for pick in order {
            if !self.since.fresh(pick, self.liveliness) {
                continue;
            }
            let started = match pick {
                None => self.start_rope(scene),
                Some(big) => self.start_big(big, ledge, &ledges, scene, false),
            };
            if started {
                return true;
            }
        }
        false
    }

    /// Starts `big` from `ledge`, if it fits there and is switched on.
    pub(super) fn start_big(
        &mut self,
        big: Big,
        ledge: Ledge,
        ledges: &[Ledge],
        scene: &Scene,
        asked: bool,
    ) -> bool {
        if big == Big::Visit {
            return self.extras.visitors && self.start_visit(scene, asked);
        }
        if big == Big::Hook {
            self.asked = asked && self.plan_hook(ledge, ledges, scene);
            return self.asked;
        }
        if !self.extras.stunts {
            return false;
        }
        self.asked = asked;
        let started = match big {
            Big::Stairs => self.plan_stairs(ledge, ledges),
            Big::Cannon => self.start_cannon(ledge, scene),
            Big::Zip => self.plan_zip(ledge, ledges, scene),
            Big::Balloon => self.start_balloon(scene),
            Big::Shower => self.plan_shower(ledge, scene),
            Big::Copter => self.start_copter(scene),
            Big::Hook | Big::Visit => false,
        };
        if !started {
            self.asked = false;
        } else if self.approach.is_none() {
            // One it first walks to counts once it starts there.
            self.since.started(Some(big));
        }
        started
    }

    /// Walks along its ledge to where the stunt starts, then starts it.
    pub(super) fn go_to_stunt(
        &mut self,
        to: f64,
        big: Big,
        ledge: Ledge,
        ledges: &[Ledge],
        scene: &Scene,
        mind: Mind,
    ) {
        if mind == Mind::Attending && !self.asked {
            self.approach = None;
            self.stairs.clear();
            self.act = Act::Attend;
            return;
        }
        if !self.desk_free && !self.asked && big != Big::Hook {
            // The user is back: this one can wait for another time.
            self.approach = None;
            self.stairs.clear();
            self.stand();
            return;
        }
        // Eager: a brisk walk to where it starts.
        let speed = 1.5 * WALK_SPEED * self.repertoire.traits.walk_speed * self.scale * STEP;
        let gap = to - self.x;
        if gap.abs() > speed {
            self.facing = gap.signum();
            self.x = (self.x + self.facing * speed).clamp(ledge.from, ledge.to);
            self.act = Act::Walk;
            self.left = STEPS_PER_SECOND;
            if (self.x - to).abs() > gap.abs() - speed / 2.0 {
                // Stuck at the end of its ledge: give up.
                self.approach = None;
                self.stairs.clear();
                self.stand();
            }
            return;
        }
        self.x = to;
        self.approach = None;
        let started = match big {
            Big::Stairs => self.begin_hop(ledge, ledges),
            Big::Zip => self.begin_zip(ledge, ledges, scene),
            Big::Shower => self.begin_shower(ledge, scene) || self.step_off(ledge, scene),
            Big::Hook => self.begin_hook(ledge, ledges, scene),
            _ => false,
        };
        if started {
            if big != Big::Hook {
                self.since.started(Some(big));
            }
        } else {
            self.stairs.clear();
            self.asked = false;
            self.stand();
        }
    }

    // ---- Up the steps to plant a flag.

    /// Finds windows that form steps up from `here`, at least two hops,
    /// and sets off up them.
    fn plan_stairs(&mut self, here: Ledge, ledges: &[Ledge]) -> bool {
        let mut best: Option<(Vec<Ledge>, f64)> = None;
        for way in [1.0, -1.0] {
            let chain = self.longest_climb(here, self.x, ledges, way, 0);
            let better = match &best {
                None => true,
                Some((steps, _)) => {
                    chain.len() > steps.len()
                        || (chain.len() == steps.len()
                            && chain.last().map(|l| l.y) < steps.last().map(|l| l.y))
                }
            };
            if better {
                best = Some((chain, way));
            }
        }
        let Some((steps, way)) = best.filter(|(steps, _)| steps.len() >= 2) else {
            return false;
        };
        let (takeoff, _) = self.takeoff(here, steps[0], way);
        self.stairs = steps;
        self.stairs_way = way;
        self.approach = Some((takeoff, Big::Stairs));
        true
    }

    /// The most steps up from `from` going `way`.
    /// The most steps up from `from`, standing at `at`, going `way`; never
    /// back the way it came.
    fn longest_climb(
        &self,
        from: Ledge,
        at: f64,
        ledges: &[Ledge],
        way: f64,
        depth: usize,
    ) -> Vec<Ledge> {
        if depth >= 8 {
            return Vec::new();
        }
        let mut best = Vec::new();
        for next in ledges {
            if !self.step_up(from, *next, way) {
                continue;
            }
            let (takeoff, landing) = self.takeoff(from, *next, way);
            if (takeoff - at) * way < -self.size.width {
                continue;
            }
            let mut chain = vec![*next];
            chain.extend(self.longest_climb(*next, landing, ledges, way, depth + 1));
            if chain.len() > best.len() {
                best = chain;
            }
        }
        best
    }

    /// Whether the pet can hop from `a` up to `b`, going `way`.
    fn step_up(&self, a: Ledge, b: Ledge, way: f64) -> bool {
        let (w, h) = (self.size.width, self.size.height);
        let rise = a.y - b.y;
        let (takeoff, landing) = self.takeoff(a, b, way);
        // The next step reaches on past where it lands.
        let onward = if way > 0.0 {
            b.to > landing + 0.3 * w
        } else {
            b.from < landing - 0.3 * w
        };
        rise >= (0.25 * h).max(20.0)
            && rise <= (2.2 * h + 40.0).max(240.0)
            && b.to - b.from >= 0.8 * w
            && onward
            && (landing - takeoff).abs() <= 2.5 * w
            && (landing - takeoff) * way >= -0.2 * w
    }

    /// Where on `a` to hop from, and where on `b` it lands.
    fn takeoff(&self, a: Ledge, b: Ledge, way: f64) -> (f64, f64) {
        let (w, half) = (self.size.width, self.size.width / 2.0);
        let near = if way > 0.0 { b.from } else { b.to };
        let takeoff = (near - way * 0.5 * w)
            .clamp(a.from + 0.25 * w, (a.to - 0.25 * w).max(a.from + 0.25 * w));
        let landing = (takeoff + way * w).clamp(b.from + half, (b.to - half).max(b.from + half));
        (takeoff, landing)
    }

    fn begin_hop(&mut self, ledge: Ledge, ledges: &[Ledge]) -> bool {
        let Some(next) = self.stairs.first().copied() else {
            return false;
        };
        // The window may have moved or closed since the plan.
        let Some(next) = ledges
            .iter()
            .find(|l| l.window == next.window && (l.y - next.y).abs() < 1.0)
            .copied()
        else {
            return false;
        };
        let way = self.stairs_way;
        if !self.step_up(ledge, next, way) {
            return false;
        }
        let (_, landing) = self.takeoff(ledge, next, way);
        let rise = (self.y - next.y).max(0.0);
        let length = (HOP_STEPS + rise / 900.0 * f64::from(STEPS_PER_SECOND)).round() as u32;
        self.hop = Some(Hop {
            from: (self.x, self.y),
            to: (landing, next.y),
            ledge: next,
            steps: 0,
            length: length.max(4),
            arc: 0.35 * rise + 0.45 * self.size.height,
        });
        self.facing = way;
        self.footing = None;
        self.act = Act::Hop;
        true
    }

    fn hop_step(&mut self, ledges: &[Ledge], scene: &Scene) {
        let Some(mut hop) = self.hop else {
            self.start_falling();
            return;
        };
        hop.steps += 1;
        let t = (f64::from(hop.steps) / f64::from(hop.length)).min(1.0);
        self.x = hop.from.0 + (hop.to.0 - hop.from.0) * t;
        self.y = hop.from.1 + (hop.to.1 - hop.from.1) * t - 4.0 * hop.arc * t * (1.0 - t);
        self.hop = Some(hop);
        if t < 1.0 {
            return;
        }
        self.hop = None;
        let found = ledges
            .iter()
            .find(|l| {
                l.window == hop.ledge.window && (l.y - hop.ledge.y).abs() < 1.0 && l.holds(self.x)
            })
            .copied();
        let Some(ledge) = found else {
            self.stairs.clear();
            self.asked = false;
            self.start_falling();
            return;
        };
        self.stand_on(ledge, scene);
        if !self.stairs.is_empty() {
            self.stairs.remove(0);
        }
        match self.stairs.first().copied() {
            Some(next) => {
                let (takeoff, _) = self.takeoff(ledge, next, self.stairs_way);
                self.approach = Some((takeoff, Big::Stairs));
                self.act = Act::Land;
                self.left = STEPS_PER_SECOND / 4;
            }
            None => {
                // The top: plant the flag a little ahead.
                let x = (self.x + self.facing * 0.55 * self.size.width)
                    .clamp(ledge.from + 4.0, (ledge.to - 4.0).max(ledge.from + 4.0));
                self.flag = Some(Flag {
                    x,
                    y: ledge.y,
                    window: ledge.window,
                    window_x: window_x(scene, ledge.window),
                    raised: 0.0,
                    left: FLAG_STEPS,
                });
                self.act = Act::Plant;
                self.left = PLANT_STEPS;
            }
        }
    }

    fn plant_step(&mut self) {
        self.left = self.left.saturating_sub(1);
        if let Some(flag) = &mut self.flag {
            flag.raised = 1.0 - f64::from(self.left) / f64::from(PLANT_STEPS);
        }
        if self.left == 0 {
            self.asked = false;
            self.act = Act::Tada;
            self.left = TADA_STEPS;
        }
    }

    /// The flag stays while the pet stays near it on the same window top.
    fn flag_step(&mut self, scene: &Scene) {
        let Some(mut flag) = self.flag else { return };
        let now_x = window_x(scene, flag.window);
        if now_x.is_finite() && flag.window_x.is_finite() {
            flag.x += now_x - flag.window_x;
        }
        flag.window_x = now_x;
        flag.left = flag.left.saturating_sub(1);
        let here = matches!(self.footing, Some((ledge, _)) if ledge.window == flag.window
            && (ledge.y - flag.y).abs() < 1.0);
        let near = (self.x - flag.x).abs() < 110.0;
        let planting = self.act == Act::Plant;
        self.flag = (planting || (here && near && flag.left > 0)).then_some(flag);
    }

    // ---- The cannon.

    fn start_cannon(&mut self, ledge: Ledge, scene: &Scene) -> bool {
        let (w, h) = (self.size.width, self.size.height);
        let length = (0.95 * h).max(0.8 * w);
        let angle = Cannon::radians();
        let (left_room, right_room) = (self.x, scene.width - self.x);
        let way = if right_room >= left_room { 1.0 } else { -1.0 };
        let room = left_room.max(right_room);
        if room < (7.0 * w).max(500.0) {
            return false;
        }
        let axle = (self.x - way * length * angle.cos(), ledge.y);
        // The back of the cannon stays on the screen.
        if axle.0 - 0.5 * length < 0.0 || axle.0 + 0.5 * length > scene.width {
            return false;
        }
        let mut cannon = Cannon {
            axle,
            way,
            length,
            steps: 0,
            fired: None,
            speed: (0.0, 0.0),
            stage: Rect::new(0.0, 0.0, 0.0, 0.0),
        };
        let mouth = cannon.mouth();
        // Aim at a spot on the pet's own level, short of the far side; the
        // flight may not go above the top of the screen.
        let mut distance = ((room - 2.0 * w) * 0.75).clamp(4.0 * w, 1400.0);
        let drop = ledge.y - mouth.1;
        let mut speed = 0.0;
        let mut apex = 0.0;
        for _ in 0..12 {
            let squared = GRAVITY * distance * distance
                / (2.0 * angle.cos().powi(2) * (drop + distance * angle.tan()));
            speed = squared.sqrt();
            apex = squared * angle.sin().powi(2) / (2.0 * GRAVITY);
            if mouth.1 - apex - h >= 8.0 {
                break;
            }
            distance *= 0.85;
        }
        if mouth.1 - apex - h < 8.0 || distance < 3.0 * w {
            return false;
        }
        cannon.speed = (way * speed * angle.cos(), -speed * angle.sin());
        // Where it comes down, by flying the flight here first.
        let (mut x, mut y, mut vy) = (mouth.0, mouth.1, cannon.speed.1);
        let floor = scene.floor(self.size);
        while y < floor && vy.abs() < 1e5 {
            vy += GRAVITY * STEP;
            y += vy * STEP;
            x += cannon.speed.0 * STEP;
        }
        let half = w / 2.0;
        if x - half < 0.0 || x + half > scene.width {
            return false;
        }
        let low = (axle.0 - length).min(x - w).max(0.0);
        let high = (axle.0 + length).max(x + w).min(scene.width);
        let top = (mouth.1 - apex - h - 24.0).max(0.0);
        cannon.stage = Rect::new(low, top, high - low, scene.height - top);
        self.cannon = Some(cannon);
        self.stage = Some(cannon.stage);
        self.facing = way;
        self.footing = None;
        self.trick = None;
        self.act = Act::Roll;
        true
    }

    fn cannon_step(&mut self, ledges: &[Ledge], scene: &Scene) {
        let Some(mut cannon) = self.cannon else {
            self.start_falling();
            return;
        };
        cannon.steps += 1;
        if let Some(fired) = &mut cannon.fired {
            *fired += 1;
        }
        self.cannon = Some(cannon);
        match self.act {
            Act::Roll => {
                if cannon.steps >= ROLL_STEPS {
                    cannon.steps = 0;
                    self.cannon = Some(cannon);
                    self.act = Act::Load;
                }
            }
            Act::Load => {
                // A hop up into its mouth.
                let t = (f64::from(cannon.steps) / f64::from(LOAD_STEPS)).min(1.0);
                let start = (
                    cannon.axle.0 + cannon.way * cannon.length * Cannon::radians().cos(),
                    cannon.axle.1,
                );
                let mouth = cannon.mouth();
                self.x = start.0 + (mouth.0 - start.0) * t;
                self.y = start.1 + (mouth.1 - start.1) * t
                    - 4.0 * 0.4 * self.size.height * t * (1.0 - t);
                if t >= 1.0 {
                    cannon.steps = 0;
                    self.cannon = Some(cannon);
                    self.act = Act::Loaded;
                }
            }
            Act::Loaded => {
                if cannon.steps >= FUSE_STEPS {
                    cannon.steps = 0;
                    cannon.fired = Some(1);
                    self.cannon = Some(cannon);
                    let mouth = cannon.mouth();
                    self.x = mouth.0;
                    self.y = mouth.1;
                    self.drift = cannon.speed.0;
                    self.fall_speed = cannon.speed.1;
                    self.drop_from = self.y;
                    self.act = Act::Fired;
                }
            }
            _ => {
                // Flying.
                let before = self.y;
                self.fall_speed = (self.fall_speed + GRAVITY * STEP).min(MAX_FALL_SPEED);
                self.y += self.fall_speed * STEP;
                let half = self.size.width / 2.0;
                self.x = (self.x + self.drift * STEP).clamp(half, (scene.width - half).max(half));
                if self.fall_speed >= 0.0 && self.land_if_down(before, ledges, scene) {
                    // As if it meant to land just like that.
                    self.dazed = 0;
                    self.act = Act::Tada;
                    self.left = TADA_STEPS;
                    self.asked = false;
                    self.cannon = None;
                    self.leave(cannon.view("done", self.size), TADA_STEPS, cannon.stage);
                }
            }
        }
    }

    // ---- The zip line.

    /// Finds a lower window top across from the end of the one it stands
    /// on, then walks to that end to set up the line.
    fn plan_zip(&mut self, ledge: Ledge, ledges: &[Ledge], scene: &Scene) -> bool {
        let Some(zip) = self.find_zip(ledge, ledges, scene) else {
            return false;
        };
        let stand = zip.start.0 - zip.way * 0.45 * self.size.width;
        self.approach = Some((stand.clamp(ledge.from, ledge.to), Big::Zip));
        true
    }

    fn find_zip(&self, ledge: Ledge, ledges: &[Ledge], scene: &Scene) -> Option<Zip> {
        ledge.window?;
        let (w, h) = (self.size.width, self.size.height);
        let pole = 1.3 * h;
        let mut best: Option<(f64, Zip)> = None;
        for way in [1.0, -1.0] {
            let edge = if way > 0.0 { ledge.to } else { ledge.from };
            let pole_x = edge - way * 0.25 * w;
            if (pole_x - ledge.from) < 0.3 * w && (ledge.to - pole_x) < 0.3 * w {
                continue;
            }
            let start = (pole_x, ledge.y - pole);
            if start.1 < 4.0 {
                continue;
            }
            for end in ledges {
                if end == &ledge {
                    continue;
                }
                let drop = end.y - ledge.y;
                if drop < (0.7 * h).max(70.0) {
                    continue;
                }
                let wanted = (drop / 0.35).clamp(4.0 * w, 0.75 * scene.width);
                let low = end.from + 0.4 * w;
                let high = (end.to - 0.4 * w).max(low);
                let end_x = (pole_x + way * wanted)
                    .clamp(low, high)
                    .clamp(0.4 * w, scene.width - 0.4 * w);
                let across = (end_x - pole_x) * way;
                if across < 4.0 * w || across > 0.8 * scene.width {
                    continue;
                }
                let slope = drop / across;
                if !(0.1..=0.9).contains(&slope) {
                    continue;
                }
                // A window top is nicer to land on than the floor.
                let score = (slope - 0.35).abs() + if end.window.is_none() { 0.5 } else { 0.0 };
                let finish = (end_x, end.y - pole);
                let left = (pole_x.min(end_x) - w).max(0.0);
                let right = (pole_x.max(end_x) + w).min(scene.width);
                let top = (start.1 - 0.4 * h).max(0.0);
                let bottom = (end.y + 8.0).min(scene.height);
                let zip = Zip {
                    start,
                    end: finish,
                    pole,
                    way,
                    steps: 0,
                    along: 0.0,
                    speed: 0.0,
                    stage: Rect::new(left, top, right - left, bottom - top),
                };
                if best.as_ref().is_none_or(|(s, _)| score < *s) {
                    best = Some((score, zip));
                }
            }
        }
        best.map(|(_, zip)| zip)
    }

    fn begin_zip(&mut self, ledge: Ledge, ledges: &[Ledge], scene: &Scene) -> bool {
        let Some(zip) = self.find_zip(ledge, ledges, scene) else {
            return false;
        };
        self.facing = zip.way;
        self.zip = Some(zip);
        self.stage = Some(zip.stage);
        self.footing = None;
        self.act = Act::Rig;
        true
    }

    fn zip_step(&mut self) {
        let Some(mut zip) = self.zip else {
            self.start_falling();
            return;
        };
        zip.steps += 1;
        if self.act == Act::Rig {
            self.zip = Some(zip);
            if zip.steps >= RIG_STEPS {
                // Takes hold of the handle and steps off.
                zip.along = 0.3 * self.size.width;
                zip.speed = 60.0 * self.scale;
                self.zip = Some(zip);
                self.act = Act::Zip;
                self.place_on_line();
            }
            return;
        }
        let length = zip.length();
        let sin = (zip.end.1 - zip.start.1) / length.max(1.0);
        let top = ZIP_TOP_SPEED * self.scale.max(0.75);
        zip.speed = (zip.speed + 900.0 * sin * STEP).min(top);
        zip.along += zip.speed * STEP;
        let arrived = zip.along >= length - 0.35 * self.size.width;
        zip.along = zip.along.min(length);
        self.zip = Some(zip);
        self.place_on_line();
        if arrived {
            // Lets go just above the far window top and drops on to it.
            self.zip = None;
            self.asked = false;
            self.start_falling();
            self.leave(zip.view("done", self.size), FADE_STEPS, zip.stage);
        }
    }

    fn place_on_line(&mut self) {
        let Some(zip) = self.zip else { return };
        let (x, y) = zip.handle();
        self.x = x;
        self.y = y + 1.05 * self.size.height;
    }

    // ---- The balloon ride.

    fn start_balloon(&mut self, scene: &Scene) -> bool {
        let (w, h) = (self.size.width, self.size.height);
        let radius = 0.42 * w.max(0.8 * h);
        let string = 0.8 * h;
        // Where its feet are when the balloon pops near the top.
        let popped = 6.0 + 2.0 * radius + string + 1.05 * h;
        let floor = scene.floor(self.size);
        if self.y - popped < 200.0 || floor - popped < BIG_DROP {
            return false;
        }
        let half = w / 2.0;
        let room = CHUTE_DRIFT * w;
        let from = (self.x - room).max(half);
        let to = (self.x + room).min((scene.width - half).max(half));
        let wind = f64::from(self.between(0, 30)) - 15.0;
        let chute = self.chute_view(Chute {
            x: self.x,
            steps: CHUTE_FREE_STEPS + CHUTE_OPEN_STEPS,
            phase: 0.0,
            wind,
            from,
            to,
        });
        let aside = f64::from(chute.aside).max(radius + 8.0);
        let left = (from - aside).max(0.0);
        let right = (to + aside).min(scene.width);
        let stage = Rect::new(left, 0.0, right - left, scene.height);
        self.balloon = Some(Balloon {
            steps: 0,
            from,
            to,
            wind,
            phase: 0.0,
            radius,
            string,
            stage,
        });
        self.stage = Some(stage);
        self.footing = None;
        self.trick = None;
        self.act = Act::Inflate;
        true
    }

    fn balloon_step(&mut self) {
        let Some(mut balloon) = self.balloon else {
            self.start_falling();
            return;
        };
        balloon.steps += 1;
        match self.act {
            Act::Inflate => {
                if balloon.steps >= INFLATE_STEPS {
                    balloon.steps = 0;
                    self.act = Act::Rise;
                    self.fall_speed = 0.0;
                }
            }
            Act::Rise => {
                let speed = RISE_SPEED * self.scale.max(0.75);
                self.fall_speed += (-speed - self.fall_speed) * 0.08;
                self.y += self.fall_speed * STEP;
                balloon.phase += std::f64::consts::TAU / (3.0 * f64::from(STEPS_PER_SECOND));
                let sway = 0.6 * balloon.phase.cos() * 0.3 * self.size.width * STEP * 4.0;
                self.x = (self.x + balloon.wind * STEP + sway).clamp(balloon.from, balloon.to);
                let top = self.y - 1.05 * self.size.height - balloon.string - 2.0 * balloon.radius;
                if top <= 6.0 {
                    balloon.steps = 0;
                    self.act = Act::Pop;
                    self.fall_speed = 0.0;
                }
            }
            _ => {
                // Popped: the parachute takes it down from here.
                if balloon.steps >= POP_STEPS {
                    self.balloon = None;
                    self.asked = false;
                    self.chute = Some(Chute {
                        x: self.x,
                        steps: 0,
                        phase: 0.0,
                        wind: balloon.wind,
                        from: balloon.from,
                        to: balloon.to,
                    });
                    self.drop_from = self.y;
                    self.fall_speed = 0.0;
                    self.stage = Some(balloon.stage);
                    self.act = Act::Parachute;
                    return;
                }
            }
        }
        self.balloon = Some(balloon);
    }

    fn balloon_view(&self, balloon: Balloon) -> PropView {
        let (w, h) = (self.size.width, self.size.height);
        let grown = if self.act == Act::Inflate {
            ease(f64::from(balloon.steps) / f64::from(INFLATE_STEPS))
        } else {
            1.0
        };
        // Held up high in one hand while it floats; at the side while
        // it blows it up.
        let hand = if self.act == Act::Inflate {
            (self.x + self.facing * 0.35 * w, self.y - 0.7 * h)
        } else {
            (self.x, self.y - 1.05 * h)
        };
        let sway = if self.act == Act::Inflate {
            0.0
        } else {
            0.25 * balloon.radius * balloon.phase.sin()
        };
        let radius = balloon.radius * (0.15 + 0.85 * grown);
        let string = balloon.string * (0.3 + 0.7 * grown);
        let middle = (hand.0 + sway, hand.1 - string - radius);
        PropView {
            kind: "balloon",
            phase: self.act.name(),
            points: vec![point(hand), point(middle)],
            size: radius.round() as i32,
            angle: 0.0,
            facing: facing(self.facing),
            t: grown as f32,
            u: if self.act == Act::Pop {
                (f64::from(balloon.steps) / f64::from(POP_STEPS)).min(1.0) as f32
            } else {
                0.0
            },
            fade: 1.0,
            scale: (h / Size::ROBOT.height) as f32,
        }
    }

    // ---- The helicopter backpack.

    fn start_copter(&mut self, scene: &Scene) -> bool {
        let (w, h) = (self.size.width, self.size.height);
        let span = (0.8 * h).max(0.7 * w);
        let up = ROTOR_UP * h;
        // Clear of the edges, leaning included, until it crashes.
        let aside = span + 0.4 * up + 10.0;
        // Not the whole of a big screen, but up to the nearer side of it if
        // that is not too far off.
        let wide = (COPTER_STAGE / scene.height.max(1.0))
            .max(2.0 * aside + 5.0 * w)
            .min(scene.width);
        let nearer = if self.x < scene.width / 2.0 {
            0.0
        } else {
            scene.width - wide
        };
        let low =
            if self.x - aside >= nearer && self.x + aside <= nearer + wide || wide >= scene.width {
                nearer
            } else {
                (self.x - wide / 2.0).clamp(0.0, scene.width - wide)
            };
        let stage = Rect::new(low, 0.0, wide, scene.height);
        let above = up + 30.0;
        let below = scene.floor(self.size) - 0.3 * h;
        let room = Rect::new(
            stage.x + aside,
            above,
            stage.width - 2.0 * aside,
            below - above,
        );
        if room.width < 4.0 * w || room.height < 1.5 * h || self.y - up < 4.0 {
            return false;
        }
        if self.x - span < stage.x || self.x + span > stage.right() {
            return false;
        }
        self.copter = Some(Copter {
            steps: 0,
            clock: 0,
            // Straight up first.
            target: (self.x, (self.y - 0.35 * scene.height).max(room.y)),
            fuel: self.between(6, 9) * STEPS_PER_SECOND,
            crash: None,
            velocity: (0.0, 0.0),
            span,
            room,
            stage,
        });
        self.stage = Some(stage);
        self.footing = None;
        self.trick = None;
        self.act = Act::Strap;
        true
    }

    /// Lost control of the helicopter backpack, about to crash.
    pub(super) fn in_trouble(&self) -> bool {
        self.copter.is_some_and(|copter| copter.crash.is_some())
    }

    /// The next place to fly to: over to the other half of the screen, high
    /// and low by turns; after the last one, into the top or a side.
    fn next_leg(&mut self, copter: &mut Copter, scene: &Scene) {
        copter.steps = 0;
        let room = copter.room;
        let share = |pick: u32| f64::from(pick) / 100.0;
        if copter.fuel == 0 {
            let to_left = self.x - copter.stage.x;
            let to_right = copter.stage.right() - self.x;
            let way = if to_right > to_left { 1.0 } else { -1.0 };
            let wall = if way > 0.0 {
                copter.stage.right()
            } else {
                copter.stage.x
            };
            let is_edge = wall <= 0.5 || wall >= scene.width - 0.5;
            if is_edge && self.chance(50) {
                let y = room.y + room.height * share(self.between(20, 50));
                copter.crash = Some(Crash::Side(way));
                copter.target = (wall + way * 2.0 * self.size.width, y);
            } else {
                let x = room.x + room.width * share(self.between(25, 75));
                copter.crash = Some(Crash::Top);
                copter.target = (x, -2.0 * self.size.height);
            }
            return;
        }
        let across = share(self.between(5, 35));
        let across = if self.x < room.x + room.width / 2.0 {
            1.0 - across
        } else {
            across
        };
        let down = share(self.between(5, 35));
        let down = if self.y < room.y + room.height / 2.0 {
            1.0 - down
        } else {
            down
        };
        copter.target = (room.x + room.width * across, room.y + room.height * down);
    }

    /// The middle of the rotor, above the pet as it leans.
    fn rotor(&self) -> (f64, f64) {
        let lean = f64::from(self.big_tilt()).to_radians();
        let up = ROTOR_UP * self.size.height;
        (self.x + up * lean.sin(), self.y - up * lean.cos())
    }

    fn copter_step(&mut self, scene: &Scene) {
        let Some(mut copter) = self.copter else {
            self.start_falling();
            return;
        };
        copter.steps += 1;
        copter.clock += 1;
        match self.act {
            Act::Strap => {
                if copter.steps >= STRAP_STEPS {
                    self.act = Act::Copter;
                    copter.steps = 0;
                }
            }
            Act::Copter => {
                copter.fuel = copter.fuel.saturating_sub(1);
                let scale = self.scale.clamp(0.9, 1.2);
                let speed = scale
                    * if copter.crash.is_some() {
                        CRASH_SPEED
                    } else {
                        COPTER_SPEED
                    };
                let (dx, dy) = (copter.target.0 - self.x, copter.target.1 - self.y);
                let far = dx.hypot(dy);
                // It turns toward the next place a little before it is there.
                let near = speed * STEP / COPTER_STEERING;
                if copter.crash.is_none() && (far <= near || copter.steps > LEG_STEPS) {
                    self.next_leg(&mut copter, scene);
                } else {
                    let far = far.max(1.0);
                    let (vx, vy) = &mut copter.velocity;
                    *vx += (dx / far * speed - *vx) * COPTER_STEERING;
                    *vy += (dy / far * speed - *vy) * COPTER_STEERING;
                }
                let bob = 26.0 * scale * (f64::from(copter.clock) * 0.45).sin();
                let before = (self.x, self.y);
                self.x += copter.velocity.0 * STEP;
                self.y += (copter.velocity.1 + bob) * STEP;
                // It leans the way it flies but does not turn round: with
                // its face to the front, all a turn did was swap its sides,
                // and with them whatever it holds in one hand, back and forth.
                let room = copter.room;
                match copter.crash {
                    Some(Crash::Top) => self.x = self.x.clamp(room.x, room.right()),
                    // Up or down the side, but not into the top as well.
                    Some(Crash::Side(_)) => self.y = self.y.clamp(room.y, room.bottom()),
                    // Started outside its room, on the floor or by a side,
                    // it gets no further out.
                    None => {
                        self.x = self
                            .x
                            .clamp(room.x.min(before.0), room.right().max(before.0));
                        self.y = self
                            .y
                            .clamp(room.y.min(before.1), room.bottom().max(before.1));
                    }
                }
                self.copter = Some(copter);
                let (x, y) = self.rotor();
                let wall = |way: f64| {
                    if way > 0.0 {
                        copter.stage.right()
                    } else {
                        copter.stage.x
                    }
                };
                match copter.crash {
                    Some(Crash::Top) if y <= 4.0 => {
                        self.wreck(copter);
                        copter.steps = 0;
                        self.act = Act::Bonk;
                    }
                    Some(Crash::Side(way)) if (x + way * copter.span - wall(way)) * way >= 0.0 => {
                        // The rotor hits first and goes to pieces; the pet
                        // flies on into the side, as if thrown there.
                        self.wreck(copter);
                        self.copter = None;
                        self.asked = false;
                        self.act = Act::Thrown;
                        self.slide_on_hit = true;
                        self.drop_from = self.y;
                        self.drift = way * (CRASH_SPEED * scale).max(1.5 * SMACK_SPEED);
                        self.fall_speed = -3.0 * GRAVITY * STEP;
                        self.facing = way;
                        return;
                    }
                    _ => {}
                }
            }
            _ => {
                // On up into the top of the screen, head first.
                self.y = (self.y - CRASH_SPEED * STEP).max(self.size.height);
                if copter.steps >= BONK_STEPS {
                    self.copter = None;
                    self.asked = false;
                    self.start_falling();
                    self.dazed = DAZED_STEPS;
                    return;
                }
            }
        }
        self.copter = Some(copter);
    }

    /// The backpack goes to pieces, which fly about and drop.
    fn wreck(&mut self, copter: Copter) {
        let mut prop = self.copter_view(copter);
        prop.phase = match copter.crash {
            Some(Crash::Side(_)) => "broken-side",
            _ => "broken-top",
        };
        // Pieces start on the screen, however hard it hit.
        prop.points[1][1] = prop.points[1][1].max(0);
        self.leave(prop, WRECK_STEPS, copter.stage);
    }

    fn copter_view(&self, copter: Copter) -> PropView {
        let strapping = self.act == Act::Strap;
        PropView {
            kind: "copter",
            phase: self.act.name(),
            points: vec![point((self.x, self.y)), point(self.rotor())],
            size: copter.span.round() as i32,
            angle: self.big_tilt(),
            facing: facing(self.facing),
            t: if strapping {
                (f64::from(copter.steps) / f64::from(STRAP_STEPS)).min(1.0) as f32
            } else {
                1.0
            },
            u: if copter.crash.is_some() {
                (f64::from(copter.steps) / f64::from(STEPS_PER_SECOND)).min(1.0) as f32
            } else {
                0.0
            },
            fade: 1.0,
            scale: (self.size.height / Size::ROBOT.height) as f32,
        }
    }

    // ---- The binary shower.

    /// Walks to the nearer side of the screen its ledge reaches. Asked for
    /// it on a window that reaches neither, it hops down first.
    fn plan_shower(&mut self, ledge: Ledge, scene: &Scene) -> bool {
        let spot = [-1.0, 1.0]
            .into_iter()
            .filter_map(|side| self.find_shower(side, ledge, scene))
            .map(|shower| shower.spot.0)
            .min_by(|a, b| (a - self.x).abs().total_cmp(&(b - self.x).abs()));
        let to = match spot {
            Some(x) => x,
            None if self.asked => match self.way_down(ledge, scene) {
                Some(end) => end,
                None => return false,
            },
            None => return false,
        };
        self.approach = Some((to, Big::Shower));
        true
    }

    /// The shower at `side`, if `ledge` reaches it with room overhead.
    fn find_shower(&self, side: f64, ledge: Ledge, scene: &Scene) -> Option<Shower> {
        let (w, h) = (self.size.width, self.size.height);
        let unit = h.max(0.8 * w).min(1.3 * h);
        let reach = Shower::room(self.size, unit);
        let edge = if side < 0.0 { 0.0 } else { scene.width };
        let x = edge - side * reach;
        // Room the other way for the digits to blow off to.
        let across = reach + 0.5 * w + 3.0 * unit;
        let top = ledge.y - h - 0.85 * unit;
        if !ledge.holds(x) || top < 0.0 || across > scene.width {
            return None;
        }
        let left = if side < 0.0 { 0.0 } else { edge - across };
        let bottom = (ledge.y + 6.0).min(scene.height);
        Some(Shower {
            side,
            spot: (x, ledge.y),
            unit,
            steps: 0,
            stage: Rect::new(left, top, across, bottom - top),
        })
    }

    /// The nearer end of a window top the pet can step off.
    fn way_down(&self, ledge: Ledge, scene: &Scene) -> Option<f64> {
        ledge.window?;
        let half = self.size.width / 2.0;
        [ledge.from, ledge.to]
            .into_iter()
            .filter(|end| (half + 2.0..=scene.width - half - 2.0).contains(end))
            .min_by(|a, b| (a - self.x).abs().total_cmp(&(b - self.x).abs()))
    }

    /// Off the end of the window top it walked to, to look for a shower
    /// again from wherever it lands.
    fn step_off(&mut self, ledge: Ledge, scene: &Scene) -> bool {
        if !self.asked || self.way_down(ledge, scene) != Some(self.x) {
            return false;
        }
        self.x += if self.x > (ledge.from + ledge.to) / 2.0 {
            1.0
        } else {
            -1.0
        };
        self.start_falling();
        self.wanted = Some(Big::Shower);
        true
    }

    fn begin_shower(&mut self, ledge: Ledge, scene: &Scene) -> bool {
        let found = [-1.0, 1.0]
            .into_iter()
            .filter_map(|side| self.find_shower(side, ledge, scene))
            .find(|shower| (shower.spot.0 - self.x).abs() < 1.0);
        let Some(shower) = found else {
            return false;
        };
        self.facing = shower.side;
        self.shower = Some(shower);
        self.stage = Some(shower.stage);
        self.trick = None;
        self.act = Act::Shower;
        true
    }

    fn shower_step(&mut self, ledges: &[Ledge], scene: &Scene) {
        let Some(mut shower) = self.shower else {
            self.stand();
            return;
        };
        // The window it stands on closed or moved: the shower is over.
        let before = self.x;
        let ledge = self.find_footing(ledges, scene);
        let still = ledge
            .is_some_and(|l| (l.y - shower.spot.1).abs() < 1.0 && (self.x - before).abs() < 1.0);
        if !still {
            self.shower = None;
            self.stage = None;
            self.asked = false;
            match ledge {
                Some(ledge) => {
                    self.stand_on(ledge, scene);
                    self.stand();
                }
                None => self.start_falling(),
            }
            return;
        }
        shower.steps += 1;
        self.shower = Some(shower);
        if self.act == Act::Shower {
            if shower.steps >= SHOWER_STEPS {
                shower.steps = 0;
                self.shower = Some(shower);
                self.act = Act::Blowdry;
            }
            return;
        }
        // The wind pushes it back a little.
        let push = ease(f64::from(shower.blown(self.act)) / f64::from(BLOW_STEPS));
        let x = shower.spot.0 - shower.side * 0.25 * shower.unit * push;
        if ledge.is_some_and(|l| l.holds(x)) {
            self.x = x;
        }
        if shower.steps >= DRYER_STEPS {
            self.shower = None;
            self.stage = None;
            self.asked = false;
            self.act = Act::Tada;
            self.left = TADA_STEPS;
        }
    }

    pub(super) fn shower_mood(&self) -> Option<&'static str> {
        let shower = self.shower?;
        Some(match self.act {
            Act::Shower if shower.steps < ARM_STEPS + POUR_STEPS => "happy",
            Act::Shower => "confused",
            _ if shower.steps < NOZZLE_STEPS + BEAT_STEPS + BLOW_STEPS => "surprised",
            _ => "happy",
        })
    }

    // ---- A visitor.

    pub(super) fn start_visit(&mut self, scene: &Scene, asked: bool) -> bool {
        if self.guests.is_empty() || self.visit.is_some() || !self.act.grounded() {
            return false;
        }
        let Some((ledge, _)) = self.footing else {
            return false;
        };
        if ledge.window.is_some() {
            return false;
        }
        let pick = self.between(0, self.guests.len() as u32 - 1) as usize;
        let guest = self.guests[pick].clone();
        let (w, gw) = (self.size.width, guest.size.width);
        let gap = 0.5 * w + 0.5 * gw + 0.45 * w.max(gw);
        // From the nearer side, if there is room to meet there.
        let nearer = if self.x < scene.width / 2.0 {
            -1.0
        } else {
            1.0
        };
        let mut chosen = None;
        for side in [nearer, -nearer] {
            let meet = self.x + side * gap;
            if meet - gw / 2.0 >= 0.0 && meet + gw / 2.0 <= scene.width {
                chosen = Some((side, meet));
                break;
            }
        }
        let Some((side, meet)) = chosen else {
            return false;
        };
        let edge = if side < 0.0 {
            -gw / 2.0
        } else {
            scene.width + gw / 2.0
        };
        let tall = self.size.height.max(guest.size.height);
        let floor = scene.floor(self.size);
        let low = edge.min(self.x - w).max(0.0);
        let high = edge.max(self.x + w).min(scene.width);
        let top = (floor - tall - 0.6 * tall - 20.0).max(0.0);
        let stage = Rect::new(low, top, high - low, scene.height - top);
        self.since.started(Some(Big::Visit));
        self.visit = Some(Visit {
            guest,
            x: edge,
            y: floor,
            way: -side,
            meet,
            edge,
            phase: Phase::In,
            steps: 0,
            stage,
        });
        self.asked = asked;
        self.facing = side;
        self.trick = None;
        self.signature = None;
        self.act = Act::Greet;
        true
    }

    fn visit_step(&mut self, mind: Mind) {
        let Some(mut visit) = self.visit.take() else {
            return;
        };
        let wanted = (mind == Mind::Attending || !self.desk_free) && !self.asked;
        let busy = !matches!(self.act, Act::Greet | Act::Wave);
        if (wanted || busy) && visit.phase != Phase::Out {
            visit.phase = Phase::Out;
            visit.way = -visit.way;
            visit.steps = 0;
        }
        visit.steps += 1;
        let speed = VISITOR_SPEED * self.scale * STEP;
        match visit.phase {
            Phase::In => {
                visit.x += visit.way * speed;
                if (visit.meet - visit.x) * visit.way <= 0.0 {
                    visit.x = visit.meet;
                    visit.phase = Phase::Wave;
                    visit.steps = 0;
                    if self.act == Act::Greet {
                        self.act = Act::Wave;
                    }
                }
            }
            Phase::Wave => {
                if visit.steps >= WAVE_STEPS {
                    visit.phase = Phase::Out;
                    visit.way = -visit.way;
                    visit.steps = 0;
                }
            }
            Phase::Out => {
                visit.x += visit.way * speed;
                // A last wave as it goes.
                if self.act == Act::Wave && visit.steps > STEPS_PER_SECOND {
                    self.act = Act::Greet;
                }
                if (visit.edge - visit.x) * visit.way <= 0.0 {
                    if matches!(self.act, Act::Greet | Act::Wave) {
                        self.stand();
                    }
                    self.asked = false;
                    return;
                }
            }
        }
        self.visit = Some(visit);
    }

    pub(super) fn visitor_view(&self) -> Option<VisitorView> {
        let visit = self.visit.as_ref()?;
        Some(VisitorView {
            id: visit.guest.id.clone(),
            x: visit.x.round() as i32,
            y: visit.y.round() as i32,
            facing: facing(visit.way),
            act: match visit.phase {
                Phase::Wave => "wave",
                _ => "walk",
            },
        })
    }

    // ---- Shared.

    /// Leaves `prop` on the screen to fade away over `steps`.
    fn leave(&mut self, prop: PropView, steps: u32, stage: Rect) {
        self.leftover = Some(Leftover {
            prop,
            left: steps,
            total: steps,
            stage,
        });
    }

    /// Every step, whatever the pet does: the visitor walks, the flag and
    /// a prop left behind fade.
    pub(super) fn big_tick(&mut self, scene: &Scene, mind: Mind) {
        self.visit_step(mind);
        self.flag_step(scene);
        if let Some(leftover) = &mut self.leftover {
            leftover.left = leftover.left.saturating_sub(1);
            if leftover.left == 0 {
                self.leftover = None;
            }
        }
    }

    /// One step of a big stunt under way.
    pub(super) fn big_step(&mut self, ledges: &[Ledge], scene: &Scene) {
        match self.act {
            Act::Throw | Act::Haul => self.hook_step(ledges, scene),
            Act::Hop => self.hop_step(ledges, scene),
            Act::Plant => self.plant_step(),
            Act::Roll | Act::Load | Act::Loaded | Act::Fired => self.cannon_step(ledges, scene),
            Act::Rig | Act::Zip => self.zip_step(),
            Act::Inflate | Act::Rise | Act::Pop => self.balloon_step(),
            Act::Shower | Act::Blowdry => self.shower_step(ledges, scene),
            Act::Strap | Act::Copter | Act::Bonk => self.copter_step(scene),
            _ => {}
        }
    }

    pub(super) fn big_tilt(&self) -> f32 {
        match self.act {
            Act::Haul => self.hook_tilt(),
            Act::Zip => {
                let Some(zip) = self.zip else { return 0.0 };
                // Legs trailing behind as it picks up speed.
                (-zip.way * (6.0 + zip.speed / 40.0).min(18.0)) as f32
            }
            Act::Rise | Act::Pop => {
                let Some(balloon) = self.balloon else {
                    return 0.0;
                };
                (5.0 * balloon.phase.sin()) as f32
            }
            Act::Blowdry => {
                let Some(shower) = self.shower else {
                    return 0.0;
                };
                // Leaning away from the wind, and back up once it is over.
                let blowing = (1..BLOW_STEPS).contains(&shower.blown(self.act));
                if blowing {
                    (-shower.side * 9.0) as f32
                } else {
                    0.0
                }
            }
            Act::Copter => {
                let Some(copter) = self.copter else {
                    return 0.0;
                };
                // Leaning the way it flies, and all over the place once it
                // has lost control.
                let lean = copter.velocity.0 / COPTER_SPEED * 14.0;
                let shake = if copter.crash.is_some() {
                    9.0 * (f64::from(copter.clock) * 0.9).sin()
                } else {
                    2.0 * (f64::from(copter.clock) * 0.3).sin()
                };
                (lean.clamp(-20.0, 20.0) + shake) as f32
            }
            _ => 0.0,
        }
    }

    pub(super) fn props(&self) -> Vec<PropView> {
        let mut props = Vec::new();
        if let Some(flag) = self.flag {
            props.push(PropView {
                kind: "flag",
                phase: "up",
                points: vec![point((flag.x, flag.y))],
                size: (0.8 * self.size.height.max(0.8 * self.size.width)).round() as i32,
                angle: 0.0,
                facing: facing(self.facing),
                t: flag.raised as f32,
                u: 0.0,
                fade: 1.0,
                scale: (self.size.height / Size::ROBOT.height) as f32,
            });
        }
        if let Some(cannon) = self.cannon {
            let phase = match self.act {
                Act::Roll => Some("roll"),
                Act::Load => Some("load"),
                Act::Loaded => Some("fuse"),
                Act::Fired => Some("fire"),
                _ => None,
            };
            if let Some(phase) = phase {
                props.push(cannon.view(phase, self.size));
            }
        }
        if let Some(zip) = self.zip {
            if matches!(self.act, Act::Rig | Act::Zip) {
                props.push(zip.view(self.act.name(), self.size));
            }
        }
        if let Some(balloon) = self.balloon {
            if matches!(self.act, Act::Inflate | Act::Rise | Act::Pop) {
                props.push(self.balloon_view(balloon));
            }
        }
        if let Some(copter) = self.copter {
            if matches!(self.act, Act::Strap | Act::Copter) {
                props.push(self.copter_view(copter));
            }
        }
        if let Some(shower) = self.shower {
            if matches!(self.act, Act::Shower | Act::Blowdry) {
                props.push(shower.view(self.act, self.size));
            }
        }
        if let Some(leftover) = &self.leftover {
            props.push(PropView {
                fade: (f64::from(leftover.left) / f64::from(FADE_STEPS.max(TADA_STEPS))).min(1.0)
                    as f32,
                u: if leftover.prop.kind == "copter" {
                    1.0 - leftover.left as f32 / leftover.total.max(1) as f32
                } else {
                    leftover.prop.u
                },
                ..leftover.prop.clone()
            });
        }
        props
    }

    /// The room a visit or a prop left behind takes, while the pet is
    /// inside it.
    pub(super) fn big_stage(&self) -> Option<Rect> {
        let pet = Rect::new(
            self.x - self.size.width / 2.0,
            self.y - self.size.height,
            self.size.width,
            self.size.height,
        );
        let holds = |stage: &Rect| {
            pet.x >= stage.x - 1.0
                && pet.right() <= stage.right() + 1.0
                && pet.y >= stage.y - 1.0
                && pet.bottom() <= stage.bottom() + 1.0
        };
        if self.act == Act::Held {
            return None;
        }
        self.visit
            .as_ref()
            .map(|visit| visit.stage)
            .filter(holds)
            .or(self.leftover.as_ref().map(|l| l.stage).filter(holds))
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

    /// A pet dropped in at `x`, landed on whatever is below, at `scale`.
    fn landed(scene: &Scene, x: f64, seed: u64, scale: f64) -> Pet {
        let mut pet = Pet::sized(scene, seed, Size::ROBOT.scaled(scale));
        pet.set_scale(scale);
        pet.x = x;
        for _ in 0..3 * STEPS_PER_SECOND {
            pet.step(scene, Mind::Attending);
        }
        pet.facing = 1.0;
        pet.act = Act::Stand;
        pet.left = 30 * STEPS_PER_SECOND;
        pet
    }

    /// Asks for `trick` and runs the pet until it has done it and stands
    /// about again, or `seconds` pass. Every view on the way.
    fn asked(pet: &mut Pet, scene: &Scene, trick: &'static str, seconds: u32) -> Vec<PetView> {
        pet.perform(trick);
        let mut views = Vec::new();
        let mut started = false;
        for _ in 0..seconds * STEPS_PER_SECOND {
            let view = pet.step(scene, Mind::Free);
            started |= view.act != "stand" || pet.approach.is_some();
            let done = started
                && matches!(view.act, "stand" | "walk" | "sit" | "run")
                && pet.approach.is_none()
                && pet.visit.is_none()
                && !pet.act.big();
            views.push(view);
            if done {
                break;
            }
            // Keep it from wandering off on its own once done.
            if !pet.act.big() && pet.approach.is_none() && pet.act == Act::Stand {
                pet.left = pet.left.max(2);
            }
        }
        views
    }

    /// What it does, but for the grappling hook, which looks like the rope
    /// swing's start and is no stunt.
    fn stunt_act(view: &PetView) -> &'static str {
        if view.rope.is_some_and(|rope| rope.grapple) {
            "climb"
        } else {
            view.act
        }
    }

    fn acts(views: &[PetView]) -> Vec<&'static str> {
        let mut acts: Vec<&'static str> = Vec::new();
        for view in views {
            if acts.last() != Some(&view.act) {
                acts.push(view.act);
            }
        }
        acts
    }

    fn inside(area: Rect, stage: Rect) -> bool {
        area.x >= stage.x - 1.5
            && area.x + area.width <= stage.x + stage.width + 1.5
            && area.y >= stage.y - 1.5
            && area.y + area.height <= stage.y + stage.height + 1.5
    }

    /// The pet stays on the screen and, while a stunt holds the window
    /// still, inside that window, and so do its props' points.
    fn stays_in_view(views: &[PetView], scene: &Scene) {
        for view in views {
            let area = view.area();
            assert!(area.y >= -1.0, "above the screen: {view:?}");
            assert!(
                area.x >= -1.0 && area.x + area.width <= scene.width + 1.0,
                "{view:?}"
            );
            if let Some(stage) = view.stage {
                if view.act != "loaded" {
                    assert!(inside(area, stage), "out of its stage: {view:?}");
                }
                for prop in &view.props {
                    for [x, y] in &prop.points {
                        let spot = Rect::new(f64::from(*x), f64::from(*y), 0.0, 0.0);
                        assert!(inside(spot, stage), "{} out of the stage", prop.kind);
                    }
                }
            }
        }
    }

    fn steps_scene() -> Scene {
        // Three windows like steps, up to the right.
        screen(vec![
            window(1, 300.0, 880.0, 500.0, 300.0),
            window(2, 650.0, 760.0, 500.0, 400.0),
            window(3, 1000.0, 640.0, 500.0, 500.0),
        ])
    }

    #[test]
    fn it_hops_up_windows_that_form_steps_and_plants_a_flag_on_top() {
        let scene = steps_scene();
        for scale in [0.75, 1.0, 1.5] {
            let mut pet = landed(&scene, 150.0, 5, scale);
            assert_eq!(pet.y, scene.floor(pet.size));
            let views = asked(&mut pet, &scene, "stairs", 30);
            let acts = acts(&views);
            let hops = views
                .windows(2)
                .filter(|w| w[0].act != "hop" && w[1].act == "hop")
                .count();
            assert!(hops >= 3, "{scale}: {acts:?}");
            assert_eq!(pet.y, 640.0, "on the top step at {scale}");
            assert!(
                acts.contains(&"plant") && acts.contains(&"tada"),
                "{acts:?}"
            );
            let last = views.last().unwrap();
            let flag = last
                .props
                .iter()
                .find(|p| p.kind == "flag")
                .expect("a flag");
            assert_eq!(flag.points[0][1], 640);
            assert!(flag.t >= 0.99);
            stays_in_view(&views, &scene);
        }
    }

    #[test]
    fn without_steps_there_is_no_flag() {
        let scene = screen(vec![window(1, 300.0, 300.0, 500.0, 300.0)]);
        let mut pet = landed(&scene, 1500.0, 5, 1.0);
        pet.perform("stairs");
        let view = pet.step(&scene, Mind::Free);
        assert_eq!(view.trick, Some("bounce"));
    }

    #[test]
    fn it_fires_itself_out_of_a_cannon_and_lands_with_a_ta_da() {
        let scene = screen(vec![]);
        for scale in [0.75, 1.0, 1.5] {
            for x in [300.0, 1600.0] {
                let mut pet = landed(&scene, x, 9, scale);
                let views = asked(&mut pet, &scene, "cannon", 20);
                let acts = acts(&views);
                let wanted = ["roll", "load", "loaded", "fired", "tada"];
                let found: Vec<_> = acts
                    .iter()
                    .filter(|a| wanted.contains(a))
                    .copied()
                    .collect();
                assert_eq!(found, wanted, "{scale} {x}: {acts:?}");
                assert!(
                    (pet.x - x).abs() >= 4.0 * pet.size.width,
                    "flew far: {}",
                    pet.x
                );
                assert_eq!(pet.y, scene.floor(pet.size));
                // The cannon shows from the start, smokes once fired and
                // fades after.
                let cannon = |v: &PetView| v.props.iter().find(|p| p.kind == "cannon").cloned();
                assert!(views
                    .iter()
                    .filter(|v| v.act == "roll")
                    .all(|v| cannon(v).is_some()));
                assert!(views
                    .iter()
                    .filter(|v| v.act == "fired")
                    .all(|v| cannon(v).unwrap().u > 0.0));
                stays_in_view(&views, &scene);
            }
        }
    }

    fn zip_scene() -> Scene {
        screen(vec![
            window(1, 200.0, 300.0, 500.0, 500.0),
            window(2, 1300.0, 650.0, 500.0, 400.0),
        ])
    }

    #[test]
    fn it_zips_down_a_line_to_a_lower_window() {
        let scene = zip_scene();
        for scale in [0.75, 1.0, 1.5] {
            let mut pet = landed(&scene, 400.0, 11, scale);
            assert_eq!(pet.y, 300.0);
            let views = asked(&mut pet, &scene, "zipline", 25);
            let acts = acts(&views);
            assert!(acts.contains(&"rig") && acts.contains(&"zip"), "{acts:?}");
            assert_eq!(pet.y, 650.0, "on the lower window at {scale}: {acts:?}");
            let line = views
                .iter()
                .find_map(|v| v.props.iter().find(|p| p.kind == "zipline").cloned())
                .unwrap();
            assert!(line.points[1][0] > line.points[0][0] && line.points[1][1] > line.points[0][1]);
            // It hangs under the line all the way.
            for view in views.iter().filter(|v| v.act == "zip") {
                let prop = view.props.iter().find(|p| p.kind == "zipline").unwrap();
                let [hx, hy] = prop.points[2];
                assert_eq!(view.x, hx);
                assert!(view.y > hy);
            }
            stays_in_view(&views, &scene);
        }
    }

    #[test]
    fn every_big_stunt_is_aloft_until_it_is_over() {
        let stunts = [
            ("stairs", steps_scene(), 150.0, 5),
            ("cannon", screen(vec![]), 300.0, 9),
            ("zipline", zip_scene(), 400.0, 11),
            (
                "balloon",
                screen(vec![window(1, 900.0, 200.0, 500.0, 300.0)]),
                400.0,
                13,
            ),
            ("shower", screen(vec![]), 400.0, 13),
            ("copter", screen(vec![]), 400.0, 13),
        ];
        for (trick, scene, x, seed) in stunts {
            let mut pet = landed(&scene, x, seed, 1.0);
            let views = asked(&mut pet, &scene, trick, 40);
            for view in &views {
                let riding = matches!(
                    view.act,
                    "hop"
                        | "roll"
                        | "load"
                        | "loaded"
                        | "fired"
                        | "rig"
                        | "zip"
                        | "inflate"
                        | "rise"
                        | "pop"
                        | "shower"
                        | "blowdry"
                        | "strap"
                        | "copter"
                        | "bonk"
                        | "thrown"
                        | "splat"
                        | "slide"
                        | "parachute"
                        | "fall"
                );
                assert!(!riding || view.aloft, "{trick}: {} is not aloft", view.act);
            }
            assert!(
                views.iter().any(|v| v.aloft),
                "{trick}: never left the ground"
            );
            assert!(
                !views.last().unwrap().aloft,
                "{trick}: still aloft once over"
            );
        }
    }

    #[test]
    fn it_flies_about_on_a_helicopter_backpack_until_it_crashes() {
        let (mut sides, mut tops) = (0, 0);
        for (width, height) in [(1920.0, 1080.0), (1280.0, 720.0), (3840.0, 1600.0)] {
            let scene = Scene {
                width,
                height,
                ..screen(vec![])
            };
            for scale in [0.75, 1.0, 1.5] {
                for seed in 1..=12 {
                    let x = if seed % 2 == 0 { 300.0 } else { width - 300.0 };
                    let mut pet = landed(&scene, x, seed, scale);
                    let views = asked(&mut pet, &scene, "copter", 60);
                    let case = format!("{width} {scale} {seed}");
                    let acts = acts(&views);
                    let flown: Vec<_> =
                        acts.iter().copied().skip_while(|a| *a != "strap").collect();
                    if flown.contains(&"bonk") {
                        tops += 1;
                        assert_eq!(flown[..5], ["strap", "copter", "bonk", "fall", "land"]);
                    } else {
                        sides += 1;
                        assert_eq!(
                            flown[..5],
                            ["strap", "copter", "thrown", "splat", "slide"],
                            "{case}"
                        );
                        let hit = views.iter().find(|v| v.act == "splat").unwrap();
                        let half = pet.size.width / 2.0;
                        let from_side = f64::from(hit.x).min(width - f64::from(hit.x));
                        assert!((from_side - half).abs() < 1.5, "{case}: {from_side}");
                    }
                    assert_eq!(pet.y, scene.floor(pet.size), "{case}");
                    // About the desktop: far across and high up.
                    let flight: Vec<_> = views.iter().filter(|v| v.act == "copter").collect();
                    // It never turns round in flight.
                    assert!(flight.windows(2).all(|w| w[0].facing == w[1].facing));
                    let seconds = flight.len() as u32 / STEPS_PER_SECOND;
                    assert!((6..=16).contains(&seconds), "{case}: {seconds} s");
                    let xs = flight.iter().map(|v| v.x);
                    let across = xs.clone().max().unwrap() - xs.min().unwrap();
                    assert!(
                        f64::from(across) > 0.3 * width.min(1.5e6 / height),
                        "{case}"
                    );
                    // The rotor stays clear of the edges until the crash.
                    for view in &flight {
                        let prop = view.props.iter().find(|p| p.kind == "copter").unwrap();
                        let [rx, ry] = prop.points[1];
                        if prop.u == 0.0 {
                            assert!(rx - prop.size >= 0, "{case} {view:?}");
                            assert!(f64::from(rx + prop.size) <= width, "{case} {view:?}");
                            assert!(ry > 0, "{case} {view:?}");
                        }
                    }
                    // The pieces go on flying after the crash, then are gone.
                    assert!(views.iter().any(|v| v
                        .props
                        .iter()
                        .any(|p| p.phase.starts_with("broken") && p.u > 0.5)));
                    // One window from strapping in until it is down.
                    let stages: Vec<_> = views
                        .iter()
                        .filter(|v| {
                            matches!(
                                v.act,
                                "strap" | "copter" | "bonk" | "thrown" | "splat" | "slide" | "fall"
                            )
                        })
                        .map(|v| v.stage)
                        .collect();
                    let stage = stages[0].expect("a stage");
                    assert!(stage.width * stage.height <= 1.65e6, "{case}: {stage:?}");
                    assert!(stages.windows(2).all(|w| w[0] == w[1]), "{case}");
                    stays_in_view(&views, &scene);
                }
            }
        }
        assert!(sides >= 20 && tops >= 20, "{sides} sides, {tops} tops");
    }

    #[test]
    fn it_puts_its_helmet_on_before_a_big_stunt() {
        for (trick, first) in [
            ("copter", "strap"),
            ("cannon", "roll"),
            ("zipline", "rig"),
            ("balloon", "inflate"),
            ("swing", "shoot"),
        ] {
            let scene = if trick == "zipline" {
                zip_scene()
            } else {
                screen(vec![])
            };
            let mut pet = landed(&scene, 400.0, 11, 1.0);
            pet.set_repertoire(crate::moves::Repertoire {
                kit_seconds: 1.0,
                ..Default::default()
            });
            assert!(!pet.step(&scene, Mind::Free).kitted);
            pet.perform(trick);
            let views: Vec<_> = (0..90 * STEPS_PER_SECOND)
                .map(|_| pet.step(&scene, Mind::Free))
                .collect();
            let starts = views.iter().position(|v| v.act == first).expect(trick);
            let waits = starts.min(STEPS_PER_SECOND as usize);
            assert_eq!(waits, STEPS_PER_SECOND as usize, "{trick}");
            for view in &views[starts - waits..starts] {
                assert!(view.kitted && view.act == "stand", "{trick}: {view:?}");
                assert!(view.props.is_empty() && view.rope.is_none(), "{trick}");
            }
            // On until it has landed, then off again.
            let down = views[starts..]
                .iter()
                .position(|v| matches!(v.act, "stand" | "walk" | "sit"))
                .expect(trick);
            assert!(
                views[starts..starts + down].iter().all(|v| v.kitted),
                "{trick}"
            );
            assert!(!views[starts + down].kitted, "{trick}");
        }
    }

    #[test]
    fn without_headroom_for_the_rotor_it_stays_down() {
        let scene = screen(vec![window(1, 300.0, 110.0, 900.0, 300.0)]);
        let mut pet = landed(&scene, 600.0, 5, 1.0);
        assert_eq!(pet.y, 110.0);
        pet.perform("copter");
        assert_eq!(pet.step(&scene, Mind::Free).trick, Some("bounce"));
    }

    #[test]
    fn it_floats_up_on_a_balloon_and_comes_down_by_parachute() {
        let scene = screen(vec![window(1, 900.0, 200.0, 500.0, 300.0)]);
        for scale in [0.75, 1.0, 1.5] {
            let mut pet = landed(&scene, 400.0, 13, scale);
            let views = asked(&mut pet, &scene, "balloon", 40);
            let acts = acts(&views);
            let wanted = ["inflate", "rise", "pop", "parachute"];
            let found: Vec<_> = acts
                .iter()
                .filter(|a| wanted.contains(a))
                .copied()
                .collect();
            assert_eq!(found, wanted, "{scale}: {acts:?}");
            let top = views.iter().map(|v| v.y).min().unwrap();
            assert!(f64::from(top) < 400.0, "rose high: {top}");
            assert_eq!(pet.y, scene.floor(pet.size));
            for view in views.iter().filter(|v| v.act == "rise") {
                let balloon = view.props.iter().find(|p| p.kind == "balloon").unwrap();
                assert!(
                    balloon.points[1][1] - balloon.size >= 0,
                    "balloon on the screen"
                );
            }
            // One window for all of it: the rise and the parachute alike.
            let stages: Vec<_> = views
                .iter()
                .filter(|v| matches!(v.act, "inflate" | "rise" | "pop" | "parachute"))
                .map(|v| v.stage)
                .collect();
            assert!(stages.windows(2).all(|w| w[0] == w[1]) && stages[0].is_some());
            stays_in_view(&views, &scene);
        }
    }

    #[test]
    fn it_showers_at_the_nearer_side_and_is_blown_dry() {
        let scene = screen(vec![]);
        for (x, side) in [(400.0, "left"), (1500.0, "right")] {
            for scale in [0.75, 1.0, 1.5] {
                let mut pet = landed(&scene, x, 13, scale);
                let views = asked(&mut pet, &scene, "shower", 40);
                let acts = acts(&views);
                let from = acts.iter().position(|a| *a == "shower").unwrap();
                assert_eq!(&acts[from..from + 3], ["shower", "blowdry", "tada"]);
                assert!(acts[..from].contains(&"walk"), "{acts:?}");

                let props: Vec<_> = views.iter().flat_map(|v| v.props.clone()).collect();
                let mut phases: Vec<_> = props.iter().map(|p| p.phase).collect();
                phases.dedup();
                assert_eq!(phases, ["ready", "pour", "drip", "blow", "calm"]);
                for prop in &props {
                    assert_eq!((prop.kind, prop.facing), ("shower", side));
                    // Never both out, and out all the way while they run.
                    assert!(prop.t == 0.0 || prop.u == 0.0);
                    assert!(prop.phase != "pour" || prop.t == 1.0);
                    assert!(prop.phase != "blow" || prop.u == 1.0);
                }
                // One small window for all of it, against that side.
                let stages: Vec<_> = views
                    .iter()
                    .filter(|v| matches!(v.act, "shower" | "blowdry"))
                    .map(|v| v.stage.unwrap())
                    .collect();
                assert!(stages.windows(2).all(|w| w[0] == w[1]));
                let stage = stages[0];
                assert!(stage.width * stage.height < 0.15 * scene.width * scene.height);
                match side {
                    "left" => assert_eq!(stage.x, 0.0),
                    _ => assert!((stage.right() - scene.width).abs() < 0.01),
                }
                stays_in_view(&views, &scene);
            }
        }
    }

    #[test]
    fn asked_on_a_window_it_hops_down_to_shower() {
        let scene = screen(vec![window(1, 600.0, 500.0, 500.0, 300.0)]);
        let mut pet = landed(&scene, 800.0, 13, 1.0);
        assert_eq!(pet.y, 500.0);
        let mut acts = Vec::new();
        for _ in 0..40 * STEPS_PER_SECOND {
            let act = pet.step(&scene, Mind::Free).act;
            if acts.is_empty() {
                pet.perform("shower");
            }
            acts.push(act);
        }
        let first = |act| acts.iter().position(|a| *a == act);
        assert!(first("fall") < first("shower") && first("shower").is_some());

        // By itself it does not leave its window for one.
        let mut pet = landed(&scene, 800.0, 13, 1.0);
        let ledges = scene.ledges(pet.size);
        let ledge = pet.footing.unwrap().0;
        assert!(!pet.start_big(Big::Shower, ledge, &ledges, &scene, false));
    }

    #[test]
    fn a_window_that_goes_away_ends_the_shower() {
        let on = screen(vec![window(1, 0.0, 500.0, 700.0, 300.0)]);
        for (after, act) in [
            (screen(vec![]), "fall"),
            (screen(vec![window(1, 0.0, 460.0, 700.0, 300.0)]), "stand"),
        ] {
            let mut pet = landed(&on, 300.0, 13, 1.0);
            pet.perform("shower");
            while pet.act != Act::Shower {
                pet.step(&on, Mind::Free);
            }
            let view = pet.step(&after, Mind::Free);
            assert_eq!(view.act, act);
            assert!(view.props.is_empty() && view.stage.is_none());
        }
    }

    #[test]
    fn asking_permission_ends_the_shower() {
        let scene = screen(vec![]);
        let mut pet = landed(&scene, 300.0, 13, 1.0);
        pet.perform("shower");
        while pet.act != Act::Shower {
            pet.step(&scene, Mind::Free);
        }
        pet.set_asking(true);
        let view = pet.step(&scene, Mind::Attending);
        assert_eq!(view.act, "attend");
        assert!(view.props.is_empty() && view.stage.is_none());
    }

    fn guest() -> Guest {
        Guest {
            id: "cat".to_string(),
            size: Size {
                width: 90.0,
                height: 80.0,
            },
        }
    }

    #[test]
    fn a_visitor_walks_in_they_wave_and_it_walks_off() {
        let scene = screen(vec![]);
        for x in [300.0, 1000.0, 1800.0] {
            let mut pet = landed(&scene, x, 17, 1.0);
            pet.set_guests(vec![guest()]);
            let views = asked(&mut pet, &scene, "visit", 60);
            let seen: Vec<_> = views.iter().filter_map(|v| v.visitor.clone()).collect();
            assert!(!seen.is_empty());
            assert!(seen.iter().all(|v| v.id == "cat"));
            assert!(seen.iter().any(|v| v.act == "wave"));
            assert!(views.iter().any(|v| v.act == "wave"));
            // In from off the screen and back out again.
            let off = |v: &VisitorView| v.x < 0 || f64::from(v.x) > scene.width;
            assert!(seen.first().is_some_and(off) && seen.last().is_some_and(off));
            assert!(pet.visit.is_none() && views.last().unwrap().visitor.is_none());
            // Facing each other while they wave.
            let waving = views.iter().find(|v| v.act == "wave").unwrap();
            let visitor = waving.visitor.clone().unwrap();
            assert_eq!(waving.facing == "right", visitor.x > waving.x);
            assert_ne!(waving.facing, visitor.facing);
            assert!((visitor.x - waving.x).abs() > 60);
            stays_in_view(&views, &scene);
        }
    }

    #[test]
    fn no_visit_without_other_characters_or_with_visitors_off() {
        let scene = screen(vec![]);
        let mut pet = landed(&scene, 900.0, 17, 1.0);
        pet.perform("visit");
        assert_eq!(pet.step(&scene, Mind::Free).trick, Some("bounce"));

        let mut pet = landed(&scene, 900.0, 17, 1.0);
        pet.set_guests(vec![guest()]);
        pet.set_extras(Extras {
            visitors: false,
            ..Extras::default()
        });
        pet.perform("visit");
        let view = pet.step(&scene, Mind::Free);
        assert_eq!(view.trick, Some("bounce"));
        assert!(view.visitor.is_none());
    }

    #[test]
    fn opening_the_chat_sends_the_visitor_off() {
        let scene = screen(vec![]);
        let mut pet = landed(&scene, 900.0, 19, 1.0);
        pet.set_guests(vec![guest()]);
        assert!(pet.start_visit(&scene, false));
        for _ in 0..STEPS_PER_SECOND {
            pet.step(&scene, Mind::Free);
        }
        let coming = pet.visit.as_ref().unwrap().x;
        for _ in 0..STEPS_PER_SECOND / 4 {
            assert_eq!(pet.step(&scene, Mind::Attending).act, "attend");
        }
        let visit = pet.visit.as_ref().unwrap();
        assert_eq!(visit.phase, Phase::Out);
        assert!((visit.x - visit.edge).abs() < (coming - visit.edge).abs());
    }

    #[test]
    fn picking_it_up_ends_any_stunt_and_the_visit() {
        let scene = zip_scene();
        for (trick, x) in [
            ("cannon", 1000.0),
            ("zipline", 400.0),
            ("balloon", 1000.0),
            ("copter", 1000.0),
            ("shower", 150.0),
        ] {
            let mut pet = landed(&scene, x, 23, 1.0);
            pet.perform(trick);
            let mut busy = false;
            for _ in 0..6 * STEPS_PER_SECOND {
                pet.step(&scene, Mind::Free);
                if pet.act.big() {
                    busy = true;
                    break;
                }
            }
            assert!(busy, "{trick} started");
            pet.grab(pet.x, pet.y - 20.0);
            let view = pet.view();
            assert!(
                view.props.is_empty() && view.stage.is_none(),
                "{trick}: {view:?}"
            );
            pet.drop_down();
            let views: Vec<_> = (0..4 * STEPS_PER_SECOND)
                .map(|_| pet.step(&scene, Mind::Free))
                .collect();
            assert!(
                views
                    .iter()
                    .all(|v| !matches!(v.act, "fired" | "zip" | "rise" | "copter" | "shower")),
                "{trick}"
            );
        }
    }

    /// Which big stunts a pet does by itself over `minutes`.
    fn by_itself(
        scene: &Scene,
        extras: Extras,
        mind: Mind,
        lively: u8,
        minutes: u32,
    ) -> Vec<&'static str> {
        let mut done = Vec::new();
        for seed in 1..=4 {
            let mut pet = landed(scene, 400.0, seed, 1.0);
            pet.set_liveliness(Liveliness::new(lively));
            pet.set_extras(extras);
            pet.set_guests(vec![guest()]);
            for _ in 0..minutes * 60 * STEPS_PER_SECOND {
                let view = pet.step(scene, mind);
                let big = matches!(
                    stunt_act(&view),
                    "hop" | "roll" | "rig" | "inflate" | "shower" | "shoot" | "wave"
                );
                if big && done.last() != Some(&view.act) {
                    done.push(view.act);
                }
                if view.act == "held" {
                    break;
                }
            }
        }
        done
    }

    #[test]
    fn a_lively_pet_does_big_stunts_by_itself_and_never_with_them_off() {
        let scene = zip_scene();
        let lively = by_itself(&scene, Extras::default(), Mind::Free, 5, 20);
        assert!(lively.len() >= 4, "{lively:?}");
        let kinds: std::collections::BTreeSet<_> = lively.iter().collect();
        assert!(kinds.len() >= 3, "{kinds:?}");

        let off = Extras {
            stunts: false,
            visitors: false,
            ..Extras::default()
        };
        assert_eq!(
            by_itself(&scene, off, Mind::Free, 5, 10),
            Vec::<&str>::new()
        );
        // Nor while the user talks with it.
        assert_eq!(
            by_itself(&scene, Extras::default(), Mind::Attending, 5, 5),
            Vec::<&str>::new()
        );
        // A calm pet keeps still.
        assert_eq!(
            by_itself(&scene, Extras::default(), Mind::Free, 1, 10),
            Vec::<&str>::new()
        );
    }

    /// When each big stunt a pet does by itself in `hours` starts: the step
    /// and its first act (hops up the same steps are one).
    fn starts(
        scene: &Scene,
        scale: f64,
        lively: u8,
        seed: u64,
        hours: u32,
    ) -> Vec<(u32, &'static str)> {
        let mut pet = landed(scene, 400.0, seed, scale);
        pet.set_liveliness(Liveliness::new(lively));
        pet.set_guests(vec![guest()]);
        let mut starts: Vec<(u32, &'static str)> = Vec::new();
        let mut before = "";
        for step in 0..hours * 3600 * STEPS_PER_SECOND {
            let act = stunt_act(&pet.step(scene, Mind::Free));
            let first = matches!(
                act,
                "hop" | "roll" | "rig" | "inflate" | "strap" | "shower" | "shoot" | "wave"
            );
            let same_steps = starts.last().is_some_and(|(then, last)| {
                act == "hop" && *last == act && step - then < 30 * STEPS_PER_SECOND
            });
            if first && act != before && !same_steps {
                starts.push((step, act));
            }
            before = act;
        }
        starts
    }

    #[test]
    fn it_rests_after_a_stunt_and_does_not_do_the_same_one_again_soon() {
        // High up on a window hardly any but the backpack fit a big pet.
        let high = screen(vec![window(1, 0.0, 250.0, 1920.0, 830.0)]);
        let mut done = Vec::new();
        for lively in 2..=5 {
            // The walk up to a visitor comes before its wave.
            let slack = 30 * STEPS_PER_SECOND;
            let minutes = |rest: [u32; 5]| rest[usize::from(lively) - 1] * 60 * STEPS_PER_SECOND;
            let mut count = 0;
            for scene in [&high, &zip_scene()] {
                for seed in 1..=3 {
                    let starts = starts(scene, 1.6, lively, seed, 3);
                    count += starts.len();
                    for (i, (step, act)) in starts.iter().enumerate() {
                        if let Some((next, _)) = starts.get(i + 1) {
                            assert!(
                                next - step + slack >= minutes(ANY_REST),
                                "{lively}: {starts:?}"
                            );
                        }
                        if let Some((next, _)) = starts[i + 1..].iter().find(|(_, a)| a == act) {
                            assert!(
                                next - step + slack >= minutes(SAME_REST),
                                "{lively}: {starts:?}"
                            );
                        }
                    }
                }
            }
            done.push(count);
        }
        // Livelier still means more of them.
        assert!(done.windows(2).all(|pair| pair[0] < pair[1]), "{done:?}");
    }

    #[test]
    fn asked_for_the_same_stunt_again_it_does_it_at_once() {
        let scene = screen(vec![]);
        let mut pet = landed(&scene, 1000.0, 3, 1.0);
        for _ in 0..2 {
            pet.perform("cannon");
            let acts: Vec<_> = (0..12 * STEPS_PER_SECOND)
                .map(|_| pet.step(&scene, Mind::Free).act)
                .collect();
            assert!(acts.contains(&"fired"), "{acts:?}");
        }
    }

    #[test]
    fn only_on_a_desktop_nobody_uses_does_it_start_big_stunts_by_itself() {
        let scene = zip_scene();
        // In use, or something playing: none, over the same time in which
        // a lively pet otherwise does several.
        for (idle, playing) in [(Some(false), false), (Some(true), true), (None, true)] {
            for seed in 1..=4 {
                let mut pet = landed(&scene, 400.0, seed, 1.0);
                pet.set_liveliness(Liveliness::new(5));
                pet.set_guests(vec![guest()]);
                pet.set_desktop(idle, playing);
                for _ in 0..10 * 60 * STEPS_PER_SECOND {
                    let view = pet.step(&scene, Mind::Free);
                    assert!(
                        !matches!(
                            stunt_act(&view),
                            "hop"
                                | "roll"
                                | "rig"
                                | "inflate"
                                | "shower"
                                | "shoot"
                                | "wave"
                                | "run"
                        ),
                        "{idle:?} {playing} {view:?}"
                    );
                }
            }
        }
        // Asked for, it still does one.
        let mut pet = landed(&scene, 400.0, 3, 1.0);
        pet.set_desktop(Some(false), true);
        pet.perform("cannon");
        let acts: Vec<_> = (0..10 * STEPS_PER_SECOND)
            .map(|_| pet.step(&scene, Mind::Free).act)
            .collect();
        assert!(acts.contains(&"fired"), "{acts:?}");
    }

    #[test]
    fn when_the_user_comes_back_a_stunt_finishes_and_a_visitor_leaves() {
        let scene = zip_scene();
        let mut pet = landed(&scene, 1000.0, 3, 1.0);
        pet.set_desktop(Some(true), false);
        pet.perform("cannon");
        pet.asked = false;
        let mut acts = Vec::new();
        for step in 0..12 * STEPS_PER_SECOND {
            if step == 2 * STEPS_PER_SECOND {
                pet.set_desktop(Some(false), false);
            }
            acts.push(pet.step(&scene, Mind::Free).act);
        }
        assert!(acts.contains(&"fired"), "{acts:?}");

        let scene = screen(vec![]);
        let mut pet = landed(&scene, 900.0, 19, 1.0);
        pet.set_guests(vec![guest()]);
        assert!(pet.start_visit(&scene, false));
        for _ in 0..STEPS_PER_SECOND {
            pet.step(&scene, Mind::Free);
        }
        pet.set_desktop(Some(false), false);
        pet.step(&scene, Mind::Free);
        assert_eq!(pet.visit.as_ref().unwrap().phase, Phase::Out);
    }

    #[test]
    fn under_load_it_does_no_big_stunts_by_itself() {
        let scene = zip_scene();
        let mut pet = landed(&scene, 400.0, 29, 1.0);
        pet.set_liveliness(Liveliness::new(5));
        pet.set_strain(crate::strain::Strain::Hot);
        for _ in 0..10 * 60 * STEPS_PER_SECOND {
            let view = pet.step(&scene, Mind::Free);
            assert!(
                !matches!(
                    view.act,
                    "roll" | "rig" | "inflate" | "shower" | "hop" | "shoot"
                ),
                "{view:?}"
            );
        }
    }

    #[test]
    fn switching_stunts_off_mid_air_drops_it() {
        let scene = screen(vec![]);
        let mut pet = landed(&scene, 400.0, 31, 1.0);
        pet.perform("balloon");
        for _ in 0..4 * STEPS_PER_SECOND {
            pet.step(&scene, Mind::Free);
        }
        assert_eq!(pet.act, Act::Rise);
        pet.set_extras(Extras {
            stunts: false,
            ..Extras::default()
        });
        let view = pet.step(&scene, Mind::Free);
        assert_eq!(view.act, "fall");
        assert!(view.props.is_empty());
    }

    #[test]
    fn asking_permission_cuts_a_balloon_ride_short_and_holds_it_still() {
        let scene = screen(vec![window(1, 900.0, 200.0, 500.0, 300.0)]);
        let mut pet = landed(&scene, 400.0, 13, 1.0);
        pet.perform("balloon");
        let mut rising = false;
        for _ in 0..10 * STEPS_PER_SECOND {
            if pet.step(&scene, Mind::Free).act == "rise" {
                rising = true;
                break;
            }
        }
        assert!(rising, "the ride started");
        pet.set_asking(true);
        let views: Vec<PetView> = (0..10 * STEPS_PER_SECOND)
            .map(|_| pet.step(&scene, Mind::Attending))
            .collect();
        assert!(views
            .iter()
            .all(|v| !v.act.starts_with("ri") && v.act != "parachute"));
        let last = views.last().unwrap();
        assert_eq!(
            (last.act, f64::from(last.y)),
            ("attend", scene.floor(pet.size))
        );
        assert!(last.props.is_empty(), "no balloon left: {:?}", last.props);
        // Asked for another stunt meanwhile: it waits for the answer.
        pet.perform("cannon");
        let later = (0..5 * STEPS_PER_SECOND)
            .map(|_| pet.step(&scene, Mind::Attending))
            .last()
            .unwrap();
        assert_eq!((later.act, later.x), ("attend", last.x));
    }
}
