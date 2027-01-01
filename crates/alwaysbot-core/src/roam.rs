//! How the bot gets about when it roams the screen as a desktop pet: it
//! walks along the bottom of the screen and the tops of windows, steps off
//! their ends and falls, climbs the sides of the screen, sits, naps, rides
//! along when a window it stands on is moved, and stops to pay attention
//! when spoken to.
//!
//! Nothing here touches a window or a clock. Front ends describe the screen
//! as a [`Scene`], call [`Pet::step`] [`STEPS_PER_SECOND`] times a second and
//! draw the [`PetView`] it returns.

use crate::media_looks;
use crate::mood::Mood;
use crate::moves::Repertoire;
use crate::strain::Strain;
use crate::touch::Side;

mod big;
mod hook;

use big::{Balloon, Big, Cannon, Copter, Flag, Hop, Leftover, Shower, Since, Visit, Zip};
pub use big::{Guest, PropView, VisitorView};
use hook::Grapple;

/// The space the pet takes up, in the screen's logical pixels. Each
/// character pack has its own; the robot's is the default.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

impl Size {
    pub const ROBOT: Size = Size {
        width: 76.0,
        height: 104.0,
    };
}

impl Default for Size {
    fn default() -> Self {
        Self::ROBOT
    }
}

/// How big the user wants the pet: its pack's own size is medium. Packs
/// are drawn as vector art or scaled pictures, so every size stays sharp.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PetSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl PetSize {
    pub const ALL: [PetSize; 3] = [PetSize::Small, PetSize::Medium, PetSize::Large];

    /// How much bigger than its pack's own size the pet is drawn.
    pub fn scale(self) -> f64 {
        match self {
            PetSize::Small => 0.75,
            PetSize::Medium => 1.0,
            PetSize::Large => 1.5,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            PetSize::Small => "small",
            PetSize::Medium => "medium",
            PetSize::Large => "large",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|size| size.as_str() == text)
    }
}

impl Size {
    /// This size made `scale` times bigger.
    pub fn scaled(self, scale: f64) -> Size {
        Size {
            width: self.width * scale,
            height: self.height * scale,
        }
    }
}

/// How lively the pet is, from 1 (mostly sits, rarely wanders) to 5 (roams,
/// climbs and shows off a trick now and then). 3 is the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Liveliness(u8);

impl Liveliness {
    pub const CALMEST: u8 = 1;
    pub const LIVELIEST: u8 = 5;

    /// Any number; out of range ones are brought to the nearest end.
    pub fn new(level: u8) -> Self {
        Self(level.clamp(Self::CALMEST, Self::LIVELIEST))
    }

    pub fn level(self) -> u8 {
        self.0
    }

    /// Picks the entry for this level from five, calmest first.
    fn pick<T: Copy>(self, by_level: [T; 5]) -> T {
        by_level[usize::from(self.0 - 1)]
    }
}

/// Which of the pet's extras are allowed. How often they come is up to its
/// [`Liveliness`]; walking, climbing, falling and napping are always on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Extras {
    /// Little surprises: a ta-da after a big drop, delight at a fast ride
    /// on a window, laps on an empty desktop, tricks of its own, now and
    /// then a parachute when let go high up, getting dizzy when shaken,
    /// and, rarely, knocking its head on the glass of the screen.
    pub surprises: bool,
    /// Stunts that take the pet across the screen: the rope swing, being
    /// thrown into the side of the screen, hopping up windows that form steps to plant a flag, the cannon, the
    /// zip line, the balloon ride, the helicopter backpack and the binary
    /// shower.
    pub stunts: bool,
    /// Very rarely, another character from the user's collection walks in,
    /// they wave, and it walks off again.
    pub visitors: bool,
    /// Sweating, fanning itself and panting while the computer works hard
    /// (see [`crate::strain`]).
    pub sweat: bool,
}

impl Default for Extras {
    fn default() -> Self {
        Self {
            surprises: true,
            stunts: true,
            visitors: true,
            sweat: true,
        }
    }
}

impl Default for Liveliness {
    fn default() -> Self {
        Self(3)
    }
}

/// Tricks the pet may show off on its own when it is very lively.
const OWN_TRICKS: [&str; 4] = ["spin", "bounce", "wiggle", "dance"];

pub const STEPS_PER_SECOND: u32 = 20;
const STEP: f64 = 1.0 / STEPS_PER_SECOND as f64;

const WALK_SPEED: f64 = 55.0;
const CLIMB_SPEED: f64 = 45.0;
const GRAVITY: f64 = 1400.0;
const MAX_FALL_SPEED: f64 = 1100.0;
/// Ledges at about the same height and at most this far apart are one path,
/// so the pet steps over the gaps between tiled windows.
const STRIDE: f64 = 28.0;
const SAME_HEIGHT: f64 = 4.0;
/// A window top narrower than this share of the pet's width is no place to
/// stand.
const NARROWEST_LEDGE: f64 = 0.6;
/// Running laps on an empty desktop.
const RUN_SPEED: f64 = 150.0;
/// A drop at least this high may end in a proud "ta-da" pose.
const BIG_DROP: f64 = 380.0;
/// A window that jumps at least this far between two looks while the pet
/// stands on it is being dragged about fast: the pet enjoys the ride.
const FAST_RIDE: f64 = 60.0;

// The rope stunt: the pet shoots a line up to the top of the screen, hauls
// itself up it, swings across and bumps into the far side.
/// How long the line takes to reach the top.
const SHOOT_STEPS: u32 = STEPS_PER_SECOND / 2;
/// How long the pet takes to lean along the line once it starts hauling.
const LEAN_STEPS: u32 = STEPS_PER_SECOND * 2 / 5;
/// How fast the pet hauls itself up the line.
const REEL_SPEED: f64 = 320.0;
/// How far above the floor the lowest point of the swing passes.
const SWING_CLEARANCE: f64 = 24.0;
/// A little push off at the start, in radians a second.
const PUSH: f64 = 0.35;
/// How long the pet stays stuck to the side it bumped into.
const SPLAT_STEPS: u32 = STEPS_PER_SECOND * 3 / 2;

// Throwing: let go of the pet while the pointer still moves and it flies on.
/// Let go faster than this, in pixels a second, the pet is thrown; slower,
/// it just drops.
const THROW_SPEED: f64 = 350.0;
/// The fastest the pet can be thrown.
const MAX_THROW: f64 = 2600.0;
/// What is left of the sideways speed after each step in the air.
const AIR_DRAG: f64 = 0.99;
/// Hitting the side of the screen at least this fast, the pet smacks into
/// it and sticks; slower, it bounces off.
pub const SMACK_SPEED: f64 = 450.0;
/// What is left of the sideways speed after a bounce off a side.
const BOUNCE: f64 = 0.35;
/// How fast the pet slides down the side it smacked into.
const SLIDE_SPEED: f64 = 70.0;
/// How long the pet looks dazed once it is down again.
const DAZED_STEPS: u32 = STEPS_PER_SECOND * 3 / 2;

/// Shaken while carried: how long it wobbles about with swirly eyes once
/// it is down.
const DIZZY_STEPS: u32 = STEPS_PER_SECOND * 3;

// Knocking on the glass: the pet leans up to the screen from the inside and
// bonks it with its head, three times; a smudge fades where it hit. The
// page's animation (pet.css, act-knock) has the same timings.
/// The whole knock, the smudge fading at the end included.
const KNOCK_STEPS: u32 = STEPS_PER_SECOND * 9 / 2;
/// Leaning in and the three bonks; then it rubs its head.
const KNOCK_BONKS_STEPS: u32 = STEPS_PER_SECOND * 5 / 2;
/// How often it knocks on its own, out of a thousand of its choices, by
/// liveliness: rarely.
const KNOCK_ODDS: [u32; 5] = [0, 4, 6, 10, 15];

// Sweating under load (see `crate::strain`).
/// How much slower it walks while hot.
const HOT_PACE: f64 = 0.55;
/// Wiping its brow once the load has gone.
const PHEW_STEPS: u32 = STEPS_PER_SECOND * 2;
/// The sweating shown when asked for: hot for a while, then panting, then
/// the wipe.
const DEMO_HOT_STEPS: u32 = STEPS_PER_SECOND * 6;
const DEMO_STEPS: u32 = DEMO_HOT_STEPS + STEPS_PER_SECOND * 5;
/// While music plays, how often (in percent) it sways along when it picks
/// what to do next, instead of its usual.
const SWAY_ODDS: u32 = 45;
/// A watching pet reaches for the popcorn this long, once in this long.
const MUNCH_SECONDS: u32 = 5;
const MUNCH_EVERY_SECONDS: u32 = 16;
/// While the load stays up it sweats in bouts, this many seconds each,
const SWEAT_BOUT_SECONDS: (u32, u32) = (15, 25);
/// with a pause of this many seconds between, when it carries on as usual,
/// by liveliness: a calm pet rests longer.
const SWEAT_PAUSE_SECONDS: [(u32, u32); 5] = [(90, 150), (60, 120), (45, 90), (35, 70), (25, 50)];

// The parachute: let go high up, the pet may open one and float down.
/// The pet's head must be within this share of the screen from the top.
const CHUTE_HIGH: f64 = 0.3;
/// The pet drops for this long before it pulls the cord,
const CHUTE_FREE_STEPS: u32 = 6;
/// and the canopy takes this long to open.
const CHUTE_OPEN_STEPS: u32 = 10;
/// How fast it floats down once open.
const CHUTE_SPEED: f64 = 80.0;
/// From the feet to the canopy's rim once open, in pet heights.
const CHUTE_LINE: f64 = 1.6;
/// How far it sways under the canopy, either way, in radians.
const CHUTE_SWAY: f64 = 0.2;
/// One sway there and back, in steps.
const CHUTE_SWAY_STEPS: f64 = 2.6 * STEPS_PER_SECOND as f64;
/// How far the breeze may carry the canopy from where the pet was let go,
/// in pet widths.
const CHUTE_DRIFT: f64 = 1.5;
/// The open canopy's width, in pet widths, and its height, in its widths.
const CANOPY_WIDTH: f64 = 1.6;
const CANOPY_HEIGHT: f64 = 0.45;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    fn right(&self) -> f64 {
        self.x + self.width
    }

    fn bottom(&self) -> f64 {
        self.y + self.height
    }
}

/// A window on the screen, in the pet's coordinates: logical pixels from the
/// top left corner of the area the pet roams.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    /// Anything that tells this window from the others and stays the same
    /// while it is moved.
    pub id: u64,
    pub rect: Rect,
}

/// What the pet can see.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scene {
    pub width: f64,
    pub height: f64,
    /// Room kept free at the bottom, such as for a panel; the floor is above.
    pub floor_margin: f64,
    /// The windows from the bottom of the stack to the top.
    pub windows: Vec<Window>,
    /// A window fills the screen, such as a film or a game: the pet keeps
    /// out of sight until it is gone.
    pub fullscreen: bool,
    /// The desktop tells where its windows are. Without this, no windows
    /// does not mean an empty desktop.
    pub sees_windows: bool,
}

/// Somewhere the pet can stand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ledge {
    pub from: f64,
    pub to: f64,
    pub y: f64,
    /// The window whose top this is; `None` for the floor.
    pub window: Option<u64>,
}

impl Ledge {
    fn holds(&self, x: f64) -> bool {
        x >= self.from && x <= self.to
    }
}

impl Scene {
    pub fn floor(&self, pet: Size) -> f64 {
        (self.height - self.floor_margin).max(pet.height)
    }

    /// The floor first, then the parts of window tops that no window higher
    /// in the stack covers.
    pub fn ledges(&self, pet: Size) -> Vec<Ledge> {
        let floor = self.floor(pet);
        let mut ledges = vec![Ledge {
            from: 0.0,
            to: self.width,
            y: floor,
            window: None,
        }];
        for (index, window) in self.windows.iter().enumerate() {
            let rect = window.rect;
            let y = rect.y;
            // The pet would stick out above the screen, or the top is the floor.
            if y < pet.height || y > floor - 8.0 {
                continue;
            }
            let mut spans = vec![(rect.x.max(0.0), rect.right().min(self.width))];
            for above in &self.windows[index + 1..] {
                let cover = above.rect;
                if cover.y <= y && cover.bottom() > y {
                    spans = spans
                        .into_iter()
                        .flat_map(|span| cut(span, (cover.x, cover.right())))
                        .collect();
                }
            }
            ledges.extend(
                spans
                    .into_iter()
                    .filter(|(from, to)| to - from >= NARROWEST_LEDGE * pet.width)
                    .map(|(from, to)| Ledge {
                        from,
                        to,
                        y,
                        window: Some(window.id),
                    }),
            );
        }
        ledges
    }
}

/// What is left of `span` once `hole` is taken out of it.
fn cut(span: (f64, f64), hole: (f64, f64)) -> Vec<(f64, f64)> {
    let mut left = Vec::with_capacity(2);
    if hole.0 > span.0 {
        left.push((span.0, hole.0.min(span.1)));
    }
    if hole.1 < span.1 {
        left.push((hole.1.max(span.0), span.1));
    }
    left.retain(|(from, to)| to > from);
    left
}

/// What the rest of the bot is up to, as far as the pet cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mind {
    /// Nothing going on: the pet does as it likes.
    #[default]
    Free,
    /// The user is talking to the bot or it is answering: stand still and
    /// face them.
    Attending,
    /// The bot has nodded off.
    Sleepy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Stand,
    Walk,
    Sit,
    Sleep,
    Fall,
    /// Just landed; a moment to recover.
    Land,
    Climb,
    Attend,
    /// Being carried by the mouse.
    Held,
    /// Doing a trick, such as a dance.
    Perform,
    /// Running laps along an empty desktop.
    Run,
    /// Arms up after a big drop, as if it meant to do that.
    Tada,
    /// The rope stunt: the line flies up to the top of the screen,
    Shoot,
    /// the pet hauls itself up it,
    Reel,
    /// swings across
    Swing,
    /// and bumps into the far side, where it sticks for a moment.
    Splat,
    /// The grappling hook, up to a window out of reach: it whirls the hook
    /// and throws it,
    Throw,
    /// and hauls itself up the line (see [`hook`]).
    Haul,
    /// Thrown: flying on from the user's hand.
    Thrown,
    /// Thrown into the side of the screen: stuck to it for a moment, looking
    /// the same as the rope's splat,
    Smack,
    /// then sliding down it.
    Slide,
    /// Floating down under a parachute.
    Parachute,
    /// Shaken about while carried: wobbling with swirly eyes.
    Dizzy,
    /// Knocking on the glass of the screen with its head.
    Knock,
    /// Wiping its brow, the computer's hard work over.
    Phew,
    /// A hop from one window top up to the next, up windows that form steps,
    Hop,
    /// and planting a little flag on the highest one.
    Plant,
    /// The cannon: it rolls in behind the pet,
    Roll,
    /// the pet hops into its mouth,
    Load,
    /// out of sight inside while the fuse burns,
    Loaded,
    /// and flies out across the screen, to land with a ta-da.
    Fired,
    /// The zip line: a pole goes up and the line flies to the far end,
    Rig,
    /// and the pet slides down it holding a handle.
    Zip,
    /// The balloon ride: it blows up a balloon,
    Inflate,
    /// floats up past the windows on it,
    Rise,
    /// and the balloon pops near the top; the parachute takes it down.
    Pop,
    /// The helicopter backpack: it straps in while the rotor comes up,
    Strap,
    /// flies about on it until it hits a side of the screen, and splats,
    Copter,
    /// or the top, where it bumps its head and drops.
    Bonk,
    /// The binary shower: it stands under a rain of ones and zeros,
    Shower,
    /// and a hair dryer blows them off it.
    Blowdry,
    /// Another character is visiting: it watches it come and go,
    Greet,
    /// and they wave to each other.
    Wave,
    /// Flicked away: hiding at the side of the screen, peeking out, until
    /// called (see [`Parked`]).
    Hide,
}

impl Act {
    fn name(self) -> &'static str {
        match self {
            Act::Stand => "stand",
            Act::Walk => "walk",
            Act::Sit => "sit",
            Act::Sleep => "sleep",
            Act::Fall => "fall",
            Act::Land => "land",
            Act::Climb => "climb",
            Act::Attend => "attend",
            Act::Held => "held",
            Act::Perform => "perform",
            Act::Run => "run",
            Act::Tada => "tada",
            Act::Shoot | Act::Throw => "shoot",
            Act::Reel | Act::Haul => "reel",
            Act::Swing => "swing",
            Act::Splat | Act::Smack => "splat",
            Act::Thrown => "thrown",
            Act::Slide => "slide",
            Act::Parachute => "parachute",
            Act::Dizzy => "dizzy",
            Act::Knock => "knock",
            Act::Phew => "phew",
            Act::Hop => "hop",
            Act::Plant => "plant",
            Act::Roll => "roll",
            Act::Load => "load",
            Act::Loaded => "loaded",
            Act::Fired => "fired",
            Act::Rig => "rig",
            Act::Zip => "zip",
            Act::Inflate => "inflate",
            Act::Rise => "rise",
            Act::Pop => "pop",
            Act::Shower => "shower",
            Act::Blowdry => "blowdry",
            Act::Strap => "strap",
            Act::Copter => "copter",
            Act::Bonk => "bonk",
            Act::Greet => "stand",
            Act::Wave => "wave",
            Act::Hide => "hide",
        }
    }

    fn grounded(self) -> bool {
        !matches!(self, Act::Fall | Act::Climb | Act::Held | Act::Parachute)
            && !self.on_the_rope()
            && !self.thrown()
            && !self.big()
    }

    /// Part of one of the big stunts in [`big`], or of the climb up the
    /// grappling hook's line, which move the pet themselves and keep it busy
    /// to their end.
    fn big(self) -> bool {
        matches!(
            self,
            Act::Throw
                | Act::Haul
                | Act::Hop
                | Act::Roll
                | Act::Load
                | Act::Loaded
                | Act::Fired
                | Act::Rig
                | Act::Zip
                | Act::Inflate
                | Act::Rise
                | Act::Pop
                | Act::Strap
                | Act::Copter
                | Act::Bonk
                | Act::Shower
                | Act::Blowdry
        )
    }

    /// Thrown, or still getting over hitting the side of the screen.
    fn thrown(self) -> bool {
        matches!(self, Act::Thrown | Act::Smack | Act::Slide)
    }

    fn on_the_rope(self) -> bool {
        matches!(self, Act::Shoot | Act::Reel | Act::Swing | Act::Splat)
    }

    /// The start of a stunt that a character dresses for.
    fn starts_a_stunt(self) -> bool {
        matches!(
            self,
            Act::Shoot | Act::Roll | Act::Rig | Act::Inflate | Act::Strap
        )
    }

    /// Through a stunt and whatever it ends in, until the pet is on its
    /// feet again, it keeps on what it put on for it.
    fn keeps_kit(self) -> bool {
        self.on_the_rope()
            || self.thrown()
            || matches!(self, Act::Fall | Act::Parachute | Act::Land | Act::Tada)
            || (self.big() && !matches!(self, Act::Hop | Act::Shower | Act::Blowdry))
    }

    /// Something it does to the end, whatever else goes on.
    fn runs_to_its_end(self) -> bool {
        matches!(self, Act::Perform | Act::Dizzy | Act::Knock | Act::Phew)
    }

    /// Up and about on its feet, where sweat and a fan show.
    fn shows_strain(self) -> bool {
        self.grounded() && self != Act::Sleep
    }
}

/// The pet's line during the rope stunt.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rope {
    /// Where the line is hooked, at the top of the screen.
    anchor: (f64, f64),
    /// From the hook to the pet's feet once it has hauled itself up.
    length: f64,
    /// Of the line, from straight down; more is further right. Radians.
    angle: f64,
    /// How fast the angle changes, in radians a second.
    spin: f64,
    /// Where the feet are when the pet meets the far side.
    wall: f64,
    /// All the room the stunt takes, from start to end.
    stage: Rect,
}

/// The line, for drawing: from the hook to the pet's hand.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct RopeView {
    pub anchor_x: i32,
    pub anchor_y: i32,
    pub hand_x: i32,
    pub hand_y: i32,
    /// How much of the way up the line has flown, 0 to 1.
    pub shot: f32,
    /// It is the grappling hook's line, up to a window.
    pub grapple: bool,
    /// The length of line the hook is whirled on before the throw; 0 once
    /// it is thrown.
    pub whirl: i32,
}

impl RopeView {
    /// The same line, moved by this much.
    pub fn shifted(self, dx: i32, dy: i32) -> Self {
        Self {
            anchor_x: self.anchor_x + dx,
            anchor_y: self.anchor_y + dy,
            hand_x: self.hand_x + dx,
            hand_y: self.hand_y + dy,
            ..self
        }
    }
}

/// The parachute while it is out.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Chute {
    /// Where the canopy is across the screen.
    x: f64,
    /// Steps since the pet was let go.
    steps: u32,
    /// Of the sway, in radians.
    phase: f64,
    /// A little breeze, in pixels a second.
    wind: f64,
    /// How far the breeze may carry the canopy, either way.
    from: f64,
    to: f64,
}

/// The parachute, for drawing.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct ChuteView {
    /// The middle of the canopy's rim.
    pub x: i32,
    pub y: i32,
    /// The canopy's width; its height is a share of that.
    pub width: i32,
    pub height: i32,
    /// Where the lines meet at the pet's shoulders.
    pub harness_x: i32,
    pub harness_y: i32,
    /// How far open, 0 to 1.
    pub open: f32,
    /// The most room the parachute ever takes above the pet's feet and to
    /// either side of them, so the window can be sized once for it.
    pub above: i32,
    pub aside: i32,
}

impl ChuteView {
    /// The same parachute, moved by this much.
    pub fn shifted(self, dx: i32, dy: i32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            harness_x: self.harness_x + dx,
            harness_y: self.harness_y + dy,
            ..self
        }
    }
}

/// Where a touch command put the pet away, with do-not-disturb on, until
/// it is called or pulled out (see [`crate::touch`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parked {
    /// Flicked away: it hides at this side of the screen.
    Edge(Side),
    /// Tucked into this bottom corner: it curls up and sleeps.
    Corner(Side),
}

impl Parked {
    /// For the page: "left" or "right" for a side, "corner" for a corner.
    fn name(self) -> &'static str {
        match self {
            Parked::Edge(side) => side.as_str(),
            Parked::Corner(_) => "corner",
        }
    }
}

/// While the bot sleeps, the pet naps and gets up again by turns, so a
/// bot nobody has talked to for a while does not leave the pet asleep for
/// hours. Minutes of a nap, and of being up between naps, by liveliness.
const NAP_MINUTES: [(u32, u32); 5] = [(10, 20), (6, 12), (3, 6), (2, 4), (1, 3)];
const UP_MINUTES: [(u32, u32); 5] = [(1, 2), (2, 4), (3, 6), (4, 8), (5, 10)];

/// The pet's own sleep while the bot sleeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Doze {
    /// The bot is awake.
    Awake,
    /// Napping, for this many more steps.
    Nap(u32),
    /// Up between naps, for this many more steps.
    Up(u32),
}

/// How long the pet shows that it felt a touch command, in steps: a purr
/// when stroked, a boop when poked, a flinch when shaken to stop.
const PURR_STEPS: u32 = STEPS_PER_SECOND * 2;
const BOOP_STEPS: u32 = STEPS_PER_SECOND * 3 / 5;
const HUSH_STEPS: u32 = STEPS_PER_SECOND;

/// Where to draw the pet and what it is doing.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PetView {
    /// The middle of its feet, in whole logical pixels.
    pub x: i32,
    pub y: i32,
    /// stand, walk, sit, sleep, fall, land, climb, attend, held or perform.
    pub act: &'static str,
    /// "left" or "right".
    pub facing: &'static str,
    /// Out of sight, for example while a window is full screen.
    pub hidden: bool,
    /// The face the pet pulls while this lasts, over the bot's own mood:
    /// startled while falling, delighted while carried.
    pub mood: Option<&'static str>,
    /// The trick being performed, such as "dance", or "move" for one of
    /// the character's own moves.
    pub trick: Option<&'static str>,
    /// The character's own move being performed, such as "kick".
    pub signature: Option<String>,
    /// How many moves have started so far, so the page can tell the same
    /// move done twice in a row from one still going.
    pub take: u32,
    /// The line during the rope stunt, or of the grappling hook.
    pub rope: Option<RopeView>,
    /// The parachute, while the pet floats down under one.
    pub chute: Option<ChuteView>,
    /// How far the pet leans, in degrees clockwise about its feet, while it
    /// hangs from its line or parachute, or flies through the air.
    pub tilt: f32,
    /// How the computer's load shows on it: "hot" (sweat drops, a fan),
    /// "extreme" (sitting, panting) or "relief" (wiping its brow).
    pub strain: Option<&'static str>,
    /// What the big stunts set up around the pet, drawn by the page the
    /// same for every character: a cannon, a zip line, a balloon, a
    /// helicopter backpack, a shower, a flag.
    pub props: Vec<PropView>,
    /// Another character visiting, if one is.
    pub visitor: Option<VisitorView>,
    /// A touch command it just felt: "purr" (stroked), "boop" (poked) or
    /// "hush" (shaken to stop).
    pub touch: Option<&'static str>,
    /// Put away by a touch command: "left" or "right" when hiding at that
    /// side, "corner" when curled up in a corner.
    pub parked: Option<&'static str>,
    /// What it enjoys right now (see [`crate::media_looks`]): "video" while
    /// it sits and watches, "music" while it sways along between dances.
    pub media: Option<&'static str>,
    /// Whether it plays that look's loop now. A watching pet reaches for
    /// the popcorn now and then and sits still in between, so the page
    /// does not draw all through a film.
    pub media_moves: bool,
    /// Whether it wears its things for big stunts (see [`crate::habits`]).
    pub kitted: bool,
    /// The pet's size, from its character pack.
    #[serde(skip)]
    pub size: Size,
    /// All the room the current stunt takes, on the screen; the window
    /// showing the pet should cover it until the stunt is over.
    #[serde(skip)]
    pub stage: Option<Rect>,
    /// Off its feet or in the middle of a stunt: falling, floating down,
    /// thrown, on its rope, riding a big stunt, or with a visitor. The
    /// page holds a chat it is asked to open until this is over, since the
    /// window has no room for it meanwhile and the chat would ride along.
    pub aloft: bool,
}

impl PetView {
    /// The area the pet covers, for working out where clicks land.
    pub fn area(&self) -> Rect {
        Rect::new(
            f64::from(self.x) - self.size.width / 2.0,
            f64::from(self.y) - self.size.height,
            self.size.width,
            self.size.height,
        )
    }
}

/// The pet: where it is, what it does, and for how much longer.
#[derive(Debug, Clone)]
pub struct Pet {
    x: f64,
    y: f64,
    fall_speed: f64,
    act: Act,
    /// -1 for left, 1 for right.
    facing: f64,
    /// Steps until the pet picks something new to do.
    left: u32,
    /// What it stands on, and where that window was when last seen.
    footing: Option<(Ledge, f64)>,
    /// The window top the pet is climbing up to, when it climbs a window.
    goal: Option<Ledge>,
    grip: (f64, f64),
    hidden: bool,
    trick: Option<&'static str>,
    random: u64,
    size: Size,
    liveliness: Liveliness,
    /// Where the current drop started.
    drop_from: f64,
    /// Steps left of enjoying a fast ride on a window.
    riding: u32,
    rope: Option<Rope>,
    /// Asked to do the rope stunt; it starts at the next chance.
    wants_rope: bool,
    /// The bot waits for the user's yes or no (see [`Pet::set_asking`]).
    asking: bool,
    extras: Extras,
    /// The character's own moves and traits.
    repertoire: Repertoire,
    /// The move being performed, with `trick` set to "move".
    signature: Option<String>,
    take: u32,
    /// Steps until a mood may start a move again.
    mood_rest: u32,
    /// Sideways speed while thrown, in pixels a second.
    drift: f64,
    /// For desktops where a hard throw always slides after impact.
    slide_on_hit: bool,
    /// Just let go, slowly: it may open a parachute at the next step.
    released: bool,
    chute: Option<Chute>,
    /// Steps left of looking dazed after hitting the side of the screen.
    dazed: u32,
    /// All the room the parachute, or the slide down the side after the
    /// rope swing, takes, so the window can stay still over it.
    stage: Option<Rect>,
    /// How much bigger than its pack's own size the pet is drawn (see
    /// [`Pet::set_scale`]). Its own speeds grow with it.
    scale: f64,
    /// Music plays: it dances now and then (see [`Pet::set_media`]).
    music: bool,
    /// A video plays: it settles down to watch.
    video: bool,
    /// Nobody uses the computer and nothing plays (see
    /// [`Pet::set_desktop`]): the only time it starts big stunts, laps or
    /// a visit by itself.
    desk_free: bool,
    /// Steps until it may dance to the music again.
    groove_rest: u32,
    /// How much longer it sways along to the music where it is.
    sway: u32,
    /// The trick under way is a dance to the music, which stops with it.
    grooving: bool,
    /// Shaken while carried: dizzy once it is down.
    dizzy: bool,
    /// How hard the computer works, as the desktop says.
    strain: Strain,
    /// Steps left of showing off its sweating when asked to.
    demo: u32,
    /// Steps left of the bout of sweating under way, and of the pause
    /// before the next one, while the load stays up.
    sweat_bout: u32,
    sweat_pause: u32,
    /// The strain it showed at the last step, to tell when it eases.
    shown_strain: Strain,
    /// Do not disturb: no knocking, no sweating.
    quiet: bool,
    /// While the bot sleeps, the pet's own naps and the times it is up
    /// between them (see [`Pet::pace_naps`]).
    doze: Doze,
    /// How many steps it has spent putting on what it wears for big
    /// stunts; 0 when it wears nothing.
    kitted: u32,
    /// Whether the user is away from the keyboard and mouse (`None` when
    /// the desktop does not say) and whether anything plays, as last told
    /// (see [`Pet::set_desktop`]); kept to say what holds tricks back.
    desk_idle: Option<bool>,
    desk_playing: bool,
    /// A big stunt the user asked for; it starts at the next chance.
    wanted: Option<Big>,
    /// How long ago each big stunt was, so none comes back too soon.
    since: Since,
    /// The big stunt under way was asked for: it goes on while the user
    /// talks with the pet.
    asked: bool,
    /// Walking to where a big stunt or the grappling hook starts: there,
    /// and which.
    approach: Option<(f64, Big)>,
    grapple: Option<Grapple>,
    /// Steps until it may throw the grappling hook by itself again.
    hook_rest: u32,
    hop: Option<Hop>,
    /// The window tops still to hop up to, nearest first.
    stairs: Vec<Ledge>,
    stairs_way: f64,
    flag: Option<Flag>,
    cannon: Option<Cannon>,
    zip: Option<Zip>,
    balloon: Option<Balloon>,
    shower: Option<Shower>,
    copter: Option<Copter>,
    /// The user's other characters, who may come to visit.
    guests: Vec<Guest>,
    visit: Option<Visit>,
    /// A prop fading away after its stunt, with the room it takes.
    leftover: Option<Leftover>,
    /// Put away by a touch command, until called or pulled out.
    parked: Option<Parked>,
    /// The touch command it shows it felt, and for how many more steps.
    touch: Option<(&'static str, u32)>,
}

/// A mood starts a move at most this often.
const MOOD_MOVE_EVERY: u32 = 20 * STEPS_PER_SECOND;

impl Pet {
    /// A pet that drops in from the top of the screen. `seed` makes its
    /// choices; any number other than zero does.
    pub fn new(scene: &Scene, seed: u64) -> Self {
        Self::sized(scene, seed, Size::default())
    }

    /// The same, for a character of another size.
    pub fn sized(scene: &Scene, seed: u64, size: Size) -> Self {
        Self {
            x: (scene.width * 0.3).max(size.width),
            y: size.height,
            fall_speed: 0.0,
            act: Act::Fall,
            facing: 1.0,
            left: 0,
            footing: None,
            goal: None,
            grip: (0.0, 0.0),
            hidden: false,
            trick: None,
            random: seed.max(1),
            size,
            liveliness: Liveliness::default(),
            drop_from: size.height,
            riding: 0,
            rope: None,
            wants_rope: false,
            extras: Extras::default(),
            repertoire: Repertoire::default(),
            signature: None,
            take: 0,
            mood_rest: 0,
            drift: 0.0,
            slide_on_hit: false,
            released: false,
            chute: None,
            dazed: 0,
            stage: None,
            scale: 1.0,
            music: false,
            video: false,
            desk_free: true,
            groove_rest: 0,
            sway: 0,
            grooving: false,
            dizzy: false,
            strain: Strain::Calm,
            demo: 0,
            sweat_bout: 0,
            sweat_pause: 0,
            shown_strain: Strain::Calm,
            quiet: false,
            doze: Doze::Awake,
            kitted: 0,
            desk_idle: None,
            desk_playing: false,
            wanted: None,
            since: Since::never(),
            asked: false,
            asking: false,
            approach: None,
            grapple: None,
            hook_rest: 0,
            hop: None,
            stairs: Vec::new(),
            stairs_way: 1.0,
            flag: None,
            cannon: None,
            zip: None,
            balloon: None,
            shower: None,
            copter: None,
            guests: Vec::new(),
            visit: None,
            leftover: None,
            parked: None,
            touch: None,
        }
    }

    /// Turns the pet's extras on or off from its next choice on. A stunt
    /// under way is cut short.
    pub fn set_extras(&mut self, extras: Extras) {
        self.extras = extras;
        if !extras.surprises {
            self.riding = 0;
        }
        if !extras.stunts && (self.act.on_the_rope() || self.act.thrown()) {
            self.start_falling();
        }
        if !extras.surprises && self.act == Act::Parachute {
            self.start_falling();
        }
        if !extras.surprises {
            self.dizzy = false;
            if matches!(self.act, Act::Dizzy | Act::Knock) {
                self.stand();
            }
        }
        if !extras.sweat {
            self.demo = 0;
        }
        if !extras.stunts {
            self.end_big_stunts();
        }
        if !extras.visitors {
            self.send_visitor_off();
        }
    }

    /// Tells the pet how hard the computer works (see [`crate::strain`]).
    /// It shows only while sweating is on and nobody asked not to be
    /// disturbed.
    pub fn set_strain(&mut self, strain: Strain) {
        self.strain = strain;
    }

    /// The bot asks the user's permission for something, or no longer
    /// does. Until the answer the pet stays where it is, so the question
    /// is easy to answer: a stunt under way is cut short (it drops to its
    /// feet if up in the air), a dance, move or trick stops, and none
    /// starts again until the question is settled. Step it with
    /// [`Mind::Attending`] meanwhile, so it neither walks nor climbs.
    pub fn set_asking(&mut self, asking: bool) {
        if asking && !self.asking {
            self.wants_rope = false;
            self.end_big_stunts();
            if self.act.on_the_rope() {
                self.start_falling();
            }
            if matches!(self.act, Act::Perform | Act::Knock | Act::Phew | Act::Run) {
                self.grooving = false;
                self.stand();
            }
        }
        self.asking = asking;
    }

    /// Do not disturb is on or off: while on, it does not knock on the
    /// glass or show the computer's load.
    pub fn set_quiet(&mut self, quiet: bool) {
        // Do not disturb turned off elsewhere calls a pet that was put away.
        if self.quiet && !quiet {
            self.parked = None;
        }
        self.quiet = quiet;
        if quiet && self.act == Act::Knock {
            self.stand();
        }
    }

    /// The user shook the pet about while carrying it: it gets dizzy, with
    /// little surprises on. Returns whether it did.
    pub fn shaken(&mut self) -> bool {
        if self.act != Act::Held || !self.extras.surprises {
            return false;
        }
        self.dizzy = true;
        true
    }

    /// Flicked away toward `side`: it flies there, faster than any throw,
    /// and hides at that side until called. Only while carried; returns
    /// whether it did.
    pub fn flick(&mut self, side: Side) -> bool {
        if self.act != Act::Held {
            return false;
        }
        self.let_go(0.0, 0.0);
        self.released = false;
        self.act = Act::Thrown;
        self.drift = side.sign() * MAX_THROW;
        self.fall_speed = -GRAVITY * STEP * 4.0;
        self.facing = side.sign();
        self.parked = Some(Parked::Edge(side));
        true
    }

    /// Tucked into a bottom corner: it drops down there, curls up and
    /// sleeps until pulled out. Only while carried; returns whether it did.
    pub fn tuck(&mut self, side: Side) -> bool {
        if self.act != Act::Held {
            return false;
        }
        self.let_go(0.0, 0.0);
        // No parachute on the way down into its corner.
        self.released = false;
        self.parked = Some(Parked::Corner(side));
        true
    }

    /// Where a touch command put the pet away, if it did.
    pub fn parked(&self) -> Option<Parked> {
        self.parked
    }

    /// Stroked: it purrs and glows for a moment. Not while it is carried,
    /// in the air or put away.
    pub fn stroked(&mut self) -> bool {
        if !self.act.grounded() || self.parked.is_some() {
            return false;
        }
        self.touch = Some(("purr", PURR_STEPS));
        true
    }

    /// Poked: a little boop.
    pub fn poked(&mut self) {
        self.touch = Some(("boop", BOOP_STEPS));
    }

    /// Shaken to stop what the bot was doing: a flinch, and no dizziness.
    pub fn hushed(&mut self) {
        self.dizzy = false;
        self.touch = Some(("hush", HUSH_STEPS));
    }

    /// Back to standing about, the act under way over.
    fn stand(&mut self) {
        self.trick = None;
        self.signature = None;
        self.act = Act::Stand;
        self.left = STEPS_PER_SECOND;
    }

    /// The load as the pet shows it now: none while sweating is off or in
    /// do not disturb, and the made-up one while it shows off sweating.
    fn felt_strain(&self) -> Strain {
        if self.quiet || !self.extras.sweat {
            Strain::Calm
        } else if self.demo > 0 {
            if self.demo > DEMO_STEPS - DEMO_HOT_STEPS {
                Strain::Hot
            } else {
                Strain::Extreme
            }
        } else if self.sweat_bout == 0 {
            // Between bouts it carries on as usual.
            Strain::Calm
        } else {
            self.strain
        }
    }

    /// The computer works hard and the pet is to show it, in a bout of
    /// sweating or not.
    fn under_load(&self) -> bool {
        self.extras.sweat && !self.quiet && self.strain != Strain::Calm
    }

    /// While the bot sleeps, naps come and go: it naps first, gets up after
    /// a while to carry on as usual, tricks included, then naps again. The
    /// next time the bot falls asleep starts with a nap again.
    fn pace_naps(&mut self, mind: Mind) {
        if mind != Mind::Sleepy {
            self.doze = Doze::Awake;
            return;
        }
        let lively = self.liveliness;
        self.doze = match self.doze {
            Doze::Awake | Doze::Up(0) => {
                let (low, high) = lively.pick(NAP_MINUTES);
                Doze::Nap(self.between(low * 60, high * 60) * STEPS_PER_SECOND)
            }
            Doze::Nap(0) => {
                let (low, high) = lively.pick(UP_MINUTES);
                Doze::Up(self.between(low * 60, high * 60) * STEPS_PER_SECOND)
            }
            Doze::Nap(left) => Doze::Nap(left - 1),
            Doze::Up(left) => Doze::Up(left - 1),
        };
    }

    /// Whether it sleeps while the bot does: always in do not disturb,
    /// otherwise during a nap, but not while it watches a video.
    fn napping(&self) -> bool {
        self.quiet || !(self.video || matches!(self.doze, Doze::Up(_)))
    }

    /// What keeps it from doing tricks by itself right now, in a few words
    /// each; empty when nothing does. For finding out why a pet does no
    /// tricks (`ALWAYSBOT_PET_DEBUG=1`).
    pub fn held_back(&self, mind: Mind) -> Vec<&'static str> {
        let mut why = Vec::new();
        if !self.extras.surprises && !self.extras.stunts {
            why.push("little surprises and big stunts are both off");
        } else if !self.extras.surprises {
            why.push("little surprises are off");
        } else if !self.extras.stunts {
            why.push("big stunts are off");
        }
        if self.liveliness.level() == Liveliness::CALMEST {
            why.push("activity is at its calmest: almost no tricks");
        }
        if self.parked.is_some() {
            why.push("put away by a flick or tuck: it stays until the chat opens");
        }
        match mind {
            Mind::Attending => why.push("attending: no tricks"),
            Mind::Sleepy if self.quiet => why.push("do not disturb is on: it sleeps"),
            Mind::Sleepy if self.napping() => {
                why.push("napping while the bot sleeps (nobody talked to it for 5 minutes)")
            }
            _ => {}
        }
        if self.video {
            why.push("a video plays: it sits and watches, no tricks");
        }
        match self.felt_strain() {
            Strain::Extreme => why.push("the computer is close to full: it sits and pants"),
            _ if self.under_load() => {
                why.push("the computer is busy: no big stunts, knocks or laps")
            }
            _ => {}
        }
        if self.extras.stunts {
            if self.desk_idle == Some(false) {
                why.push("keyboard or mouse used in the last 30 seconds: big stunts wait");
            }
            if self.desk_playing {
                why.push("something plays: big stunts wait");
            }
        }
        why
    }

    /// While the load stays up, sweating comes and goes: a bout of it, then
    /// a pause of carrying on as usual, then another bout. The first bout
    /// starts as soon as the load is up; once it is down, the next time
    /// starts with a bout again.
    fn pace_sweating(&mut self) {
        if self.strain == Strain::Calm {
            self.sweat_bout = 0;
            self.sweat_pause = 0;
            return;
        }
        if self.sweat_bout > 0 {
            self.sweat_bout -= 1;
            if self.sweat_bout == 0 {
                let (low, high) = self.liveliness.pick(SWEAT_PAUSE_SECONDS);
                self.sweat_pause = self.between(low, high) * STEPS_PER_SECOND;
            }
        } else if self.sweat_pause > 0 {
            self.sweat_pause -= 1;
        } else {
            let (low, high) = SWEAT_BOUT_SECONDS;
            self.sweat_bout = self.between(low, high) * STEPS_PER_SECOND;
        }
    }

    /// Tells the pet whether music or a video plays, as far as the user
    /// wants it to notice. With music it dances now and then, mixed with
    /// what it usually does, and never for long; the dance stops when the
    /// music does. With a video it settles down to watch: no stunts or
    /// tricks, mostly sitting.
    pub fn set_media(&mut self, music: bool, video: bool) {
        if music && !self.music {
            // Join in a moment after the music starts, so it shows it heard.
            self.groove_rest = self.between(1, 2) * STEPS_PER_SECOND;
        }
        if !music && self.grooving {
            self.grooving = false;
            if self.act == Act::Perform {
                self.trick = None;
                self.signature = None;
                self.act = Act::Stand;
                self.left = STEPS_PER_SECOND;
            }
        }
        if !music || video {
            self.sway = 0;
        }
        if video && !self.video && self.act == Act::Sleep && !self.quiet {
            // Up for the film.
            self.act = Act::Stand;
            self.left = STEPS_PER_SECOND;
        }
        self.music = music;
        self.video = video;
    }

    /// Tells the pet whether the desktop is free for a show: the user has
    /// not touched the keyboard or mouse for a while (`idle`, `None` when
    /// the desktop does not say) and no music, video or other sound plays,
    /// whatever the pet is set to do about them. Only then does it start a
    /// big stunt, laps or a visit by itself; asked for, they run any time.
    /// When the user comes back, a stunt under way finishes, one it was
    /// walking up to is dropped and a visitor heads off.
    pub fn set_desktop(&mut self, idle: Option<bool>, playing: bool) {
        self.desk_free = idle.unwrap_or(true) && !playing;
        self.desk_idle = idle;
        self.desk_playing = playing;
    }

    /// Makes the pet calmer or livelier from its next choice on.
    pub fn set_liveliness(&mut self, liveliness: Liveliness) {
        self.liveliness = liveliness;
    }

    /// Takes on another character's size, for example after the user picked
    /// a new one. The feet stay where they are; the pet looks for footing
    /// again.
    pub fn resize(&mut self, size: Size) {
        if size == self.size {
            return;
        }
        self.size = size;
        if self.act != Act::Held {
            self.start_falling();
        }
    }

    /// Puts the pet straight onto the floor of `scene`, standing, as far
    /// along it as `share` of its width. For a move to another monitor,
    /// which must be seamless: no drop, no landing, no puff.
    pub fn settle_on(&mut self, scene: &Scene, share: f64) {
        self.start_falling();
        self.trick = None;
        let share = if share.is_finite() {
            share.clamp(0.0, 1.0)
        } else {
            0.3
        };
        let low = self.size.width.min(scene.width / 2.0);
        let high = (scene.width - self.size.width).max(low);
        self.x = (scene.width * share).clamp(low, high);
        let floor = scene.ledges(self.size)[0];
        self.stand_on(floor, scene);
        self.act = Act::Stand;
        self.left = 0;
    }

    /// How far along the screen the pet is, from 0 at the left to 1.
    pub fn share_of(&self, scene: &Scene) -> f64 {
        if scene.width > 0.0 {
            (self.x / scene.width).clamp(0.0, 1.0)
        } else {
            0.3
        }
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// How much bigger the pet is drawn than its pack's own size, 1 for as
    /// the pack is. [`Pet::resize`] takes the drawn size; this makes the
    /// pet's own movement (walking, climbing, running, sliding, sinking
    /// under its parachute, its reach to the next ledge) keep pace with
    /// it, so a big pet does not crawl and a small one does not race. What
    /// the screen does to it, such as falling and being thrown, stays the
    /// same at any size.
    pub fn set_scale(&mut self, scale: f64) {
        self.scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
    }

    /// Takes on a character's own moves and traits. A move of the old
    /// character still going is cut short.
    pub fn set_repertoire(&mut self, repertoire: Repertoire) {
        if self.signature.is_some() && self.act == Act::Perform {
            self.act = Act::Stand;
            self.left = STEPS_PER_SECOND;
            self.trick = None;
        }
        self.signature = None;
        self.repertoire = repertoire;
    }

    /// Starts the character's own move called `name`, when it has one and
    /// its feet are on something. Returns whether it started.
    pub fn perform_move(&mut self, name: &str) -> bool {
        if self.asking || !self.act.grounded() || self.parked.is_some() {
            return false;
        }
        let Some(signature) = self.repertoire.get(name) else {
            return false;
        };
        let steps = (signature.seconds * f64::from(STEPS_PER_SECOND)).ceil() as u32;
        self.signature = Some(signature.name.clone());
        self.take = self.take.wrapping_add(1);
        self.act = Act::Perform;
        self.trick = Some("move");
        // A beat to land in the end pose before anything else.
        self.left = steps.max(1) + STEPS_PER_SECOND / 4;
        true
    }

    /// The bot's mood changed to `mood`: a move made for it may play, now
    /// and then, while the pet is free and standing about.
    pub fn mood_changed(&mut self, mood: Mood) {
        if self.mood_rest > 0 || !self.extras.surprises {
            return;
        }
        if !matches!(self.act, Act::Stand | Act::Walk | Act::Sit | Act::Attend) {
            return;
        }
        let fitting: Vec<String> = self
            .repertoire
            .moves
            .iter()
            .filter(|m| m.moods.contains(&mood))
            .map(|m| m.name.clone())
            .collect();
        if fitting.is_empty() {
            return;
        }
        let pick = self.between(0, fitting.len() as u32 - 1) as usize;
        if self.perform_move(&fitting[pick]) {
            self.mood_rest = MOOD_MOVE_EVERY;
        }
    }

    /// Putting on what it wears for big stunts, with one about to start.
    fn kitting_up(&self) -> bool {
        let steps = (self.repertoire.kit_seconds * f64::from(STEPS_PER_SECOND)).ceil() as u32;
        self.act.starts_a_stunt() && self.kitted < steps
    }

    pub fn view(&self) -> PetView {
        let rope = self.rope.filter(|_| self.act.on_the_rope());
        let hanging = matches!(self.act, Act::Reel | Act::Swing);
        let tilt = match rope {
            Some(rope) if hanging => {
                // Leaning in bit by bit as it starts hauling itself up.
                let lean = if self.act == Act::Reel {
                    1.0 - f64::from(self.left) / f64::from(LEAN_STEPS)
                } else {
                    1.0
                };
                (-rope.angle.to_degrees() * lean.clamp(0.0, 1.0)) as f32
            }
            _ => match (self.act, self.chute) {
                (Act::Parachute, Some(chute)) => -self.chute_angle(chute).to_degrees() as f32,
                // Leaning into the throw.
                (Act::Thrown, _) => (self.drift / 60.0).clamp(-20.0, 20.0) as f32,
                _ => self.big_tilt(),
            },
        };
        let stage = rope
            .map(|rope| rope.stage)
            .or(self.stage.filter(|_| {
                matches!(self.act, Act::Parachute) || self.act.thrown() || self.act.big()
            }))
            .or(self.big_stage());
        let media = self.enjoying();
        // The stunt is not under way yet, so nothing of it shows.
        let kitting = self.kitting_up();
        PetView {
            x: self.x.round() as i32,
            y: self.y.round() as i32,
            act: if kitting { "stand" } else { self.act.name() },
            facing: if self.facing < 0.0 { "left" } else { "right" },
            hidden: self.hidden,
            mood: match self.act {
                _ if kitting => Some("happy"),
                _ if self.touch.is_some_and(|(name, _)| name == "purr") => Some("happy"),
                _ if self.touch.is_some_and(|(name, _)| name == "boop") => Some("surprised"),
                Act::Thrown | Act::Fall | Act::Run if self.parked.is_some() => Some("happy"),
                Act::Held | Act::Fall | Act::Thrown if self.dizzy => Some("dizzy"),
                Act::Dizzy => Some("dizzy"),
                Act::Knock if self.left > KNOCK_STEPS - KNOCK_BONKS_STEPS => Some("excited"),
                Act::Knock => Some("confused"),
                Act::Phew => Some("happy"),
                Act::Fall if self.dazed > 0 => Some("confused"),
                Act::Fall => Some("surprised"),
                Act::Held | Act::Reel | Act::Swing | Act::Thrown | Act::Throw | Act::Haul => {
                    Some("excited")
                }
                Act::Perform | Act::Run | Act::Tada => Some("happy"),
                Act::Splat | Act::Smack | Act::Slide => Some("confused"),
                Act::Parachute => match self.chute {
                    Some(chute) if chute.steps > CHUTE_FREE_STEPS + CHUTE_OPEN_STEPS => {
                        Some("happy")
                    }
                    _ => Some("surprised"),
                },
                Act::Roll | Act::Load | Act::Loaded | Act::Fired | Act::Zip => Some("excited"),
                Act::Hop | Act::Plant | Act::Rig | Act::Inflate | Act::Rise | Act::Strap => {
                    Some("happy")
                }
                Act::Greet | Act::Wave => Some("happy"),
                Act::Copter if self.in_trouble() => Some("surprised"),
                Act::Copter => Some("excited"),
                Act::Pop | Act::Bonk => Some("surprised"),
                Act::Shower | Act::Blowdry => self.shower_mood(),
                Act::Land if self.dazed > 0 => Some("confused"),
                Act::Stand | Act::Walk | Act::Sit | Act::Land if self.riding > 0 => Some("excited"),
                // Up between naps: awake, whatever the bot's sleepy face,
                // until it is off the wall it climbs and lies down.
                act if self.doze != Doze::Awake && act != Act::Sleep && !self.quiet => {
                    Some("neutral")
                }
                _ => None,
            },
            trick: (self.act == Act::Perform).then_some(self.trick).flatten(),
            signature: (self.act == Act::Perform && self.trick == Some("move"))
                .then(|| self.signature.clone())
                .flatten(),
            take: self.take,
            rope: rope
                .filter(|_| self.act != Act::Splat && !kitting)
                .map(|rope| self.rope_view(rope))
                .or(self.hook_view()),
            chute: self
                .chute
                .filter(|_| self.act == Act::Parachute)
                .map(|chute| self.chute_view(chute)),
            tilt,
            strain: if self.act == Act::Phew {
                Some("relief")
            } else if self.act.shows_strain() {
                match self.felt_strain() {
                    Strain::Calm => None,
                    Strain::Hot => Some("hot"),
                    Strain::Extreme => Some("extreme"),
                }
            } else {
                None
            },
            props: if kitting { Vec::new() } else { self.props() },
            visitor: self.visitor_view(),
            touch: self.touch.map(|(name, _)| name),
            parked: self.parked.map(Parked::name),
            media,
            media_moves: media.is_some_and(|look| look == media_looks::MUSIC || self.munching()),
            kitted: self.kitted > 0 || self.kitting_up(),
            size: self.size,
            aloft: stage.is_some()
                || matches!(self.act, Act::Fall | Act::Parachute)
                || self.act.on_the_rope()
                || self.act.thrown()
                || self.act.big(),
            stage,
        }
    }

    /// The line from its hook to the hand, which is a body's length up the
    /// line from the feet, or straight above them before the pet hangs.
    fn rope_view(&self, rope: Rope) -> RopeView {
        let (hand_x, hand_y) = if self.act == Act::Shoot {
            (self.x, self.y - self.size.height)
        } else {
            let (dx, dy) = (rope.anchor.0 - self.x, rope.anchor.1 - self.y);
            let reach = dx.hypot(dy).max(1.0);
            let up = self.size.height.min(reach);
            (self.x + dx / reach * up, self.y + dy / reach * up)
        };
        let shot = if self.act == Act::Shoot {
            1.0 - f64::from(self.left) / f64::from(SHOOT_STEPS)
        } else {
            1.0
        };
        RopeView {
            anchor_x: rope.anchor.0.round() as i32,
            anchor_y: rope.anchor.1.round() as i32,
            hand_x: hand_x.round() as i32,
            hand_y: hand_y.round() as i32,
            shot: shot.clamp(0.0, 1.0) as f32,
            grapple: false,
            whirl: 0,
        }
    }

    /// How far open the parachute is, 0 to 1.
    fn chute_open(chute: Chute) -> f64 {
        let opening = f64::from(chute.steps.saturating_sub(CHUTE_FREE_STEPS));
        (opening / f64::from(CHUTE_OPEN_STEPS)).clamp(0.0, 1.0)
    }

    /// From the feet to the canopy's rim; the lines pay out as it opens.
    fn chute_line(&self, open: f64) -> f64 {
        self.size.height * (0.5 + (CHUTE_LINE - 0.5) * open)
    }

    /// How far the pet hangs out from under the canopy, from straight down;
    /// more is further right.
    fn chute_angle(&self, chute: Chute) -> f64 {
        CHUTE_SWAY * chute.phase.sin() * Self::chute_open(chute)
    }

    fn chute_view(&self, chute: Chute) -> ChuteView {
        let open = Self::chute_open(chute);
        let line = self.chute_line(open);
        let angle = self.chute_angle(chute);
        let full_width = self.size.width * CANOPY_WIDTH;
        // A bundle on its back that blooms into the canopy.
        let width = full_width * (0.25 + 0.75 * open);
        let rim_y = self.y - line * angle.cos();
        // The lines meet a little below the top of the head.
        let shoulder = 0.8 * self.size.height;
        let full_line = self.chute_line(1.0);
        let reach = full_line * CHUTE_SWAY.sin();
        ChuteView {
            x: chute.x.round() as i32,
            y: rim_y.round() as i32,
            width: width.round() as i32,
            height: (width * CANOPY_HEIGHT).round() as i32,
            harness_x: (self.x - shoulder * angle.sin()).round() as i32,
            harness_y: (self.y - shoulder * angle.cos()).round() as i32,
            open: open as f32,
            above: (full_line + full_width * CANOPY_HEIGHT + 6.0).ceil() as i32,
            aside: (full_width / 2.0 + reach + 6.0).ceil() as i32,
        }
    }

    /// Starts a trick, such as "dance", when the pet has its feet on
    /// something; in the air it has other worries. A dance lasts a while,
    /// other tricks a moment.
    pub fn perform(&mut self, trick: &'static str) {
        if self.asking || !self.act.grounded() || self.parked.is_some() {
            return;
        }
        if trick == "swing" {
            // It needs to see the screen first; see `on_the_ground`.
            self.wants_rope = true;
            return;
        }
        if let Some(big) = Big::named(trick) {
            self.wanted = Some(big);
            return;
        }
        match trick {
            "dizzy" => {
                self.act = Act::Dizzy;
                self.left = DIZZY_STEPS;
                return;
            }
            "knock" => {
                self.act = Act::Knock;
                self.left = KNOCK_STEPS;
                return;
            }
            "sweat" => {
                // Shown even with sweating off: the user asked to see it.
                self.demo = DEMO_STEPS;
                return;
            }
            _ => {}
        }
        let seconds = if trick == "dance" { 8 } else { 3 };
        self.act = Act::Perform;
        self.trick = Some(trick);
        self.signature = None;
        self.left = seconds * STEPS_PER_SECOND;
    }

    /// The user picked the pet up at this point.
    pub fn grab(&mut self, x: f64, y: f64) {
        self.grab_by(x, y, (x - self.x, y - self.y));
    }

    /// The user picked the pet up, the pointer now at this point and `grip`
    /// from the middle of the pet's feet, as the user saw the pet when they
    /// took hold. The pet may have walked on a little since the page drew
    /// it; it goes back under the pointer.
    pub fn grab_by(&mut self, x: f64, y: f64, grip: (f64, f64)) {
        self.act = Act::Held;
        self.dizzy = false;
        self.drop_big_stunts();
        // Pulled out of where it was put away.
        self.parked = None;
        self.rope = None;
        self.chute = None;
        self.stage = None;
        self.drift = 0.0;
        self.dazed = 0;
        self.released = false;
        self.grip = grip;
        self.x = x - grip.0;
        self.y = y - grip.1;
        self.footing = None;
        self.fall_speed = 0.0;
    }

    /// The user carries the pet to this point.
    pub fn carry(&mut self, x: f64, y: f64) {
        if self.act == Act::Held {
            self.x = x - self.grip.0;
            self.y = y - self.grip.1;
        }
    }

    /// The user let go without moving the pointer.
    pub fn drop_down(&mut self) {
        self.let_go(0.0, 0.0);
    }

    /// The user let go, the pointer moving at this speed in pixels a second
    /// (down and right are more). Let go fast enough, with stunts on, the
    /// pet is thrown and flies on; otherwise it drops, and if that is high
    /// up it may open a parachute.
    pub fn let_go(&mut self, vx: f64, vy: f64) {
        self.release(vx, vy, false);
    }

    /// Like let_go, but a hard wall impact always leads to a slide.
    pub fn let_go_and_slide(&mut self, vx: f64, vy: f64) {
        self.release(vx, vy, true);
    }

    fn release(&mut self, vx: f64, vy: f64, slide_on_hit: bool) {
        if self.act != Act::Held {
            return;
        }
        self.slide_on_hit = slide_on_hit;
        // Carried up against the top of the screen, it may have been held
        // partly above it.
        self.y = self.y.max(self.size.height);
        self.start_falling();
        let (vx, vy) = (finite(vx), finite(vy));
        if self.extras.stunts && vx.hypot(vy) >= THROW_SPEED {
            self.act = Act::Thrown;
            self.drift = vx.clamp(-MAX_THROW, MAX_THROW);
            self.fall_speed = vy.clamp(-MAX_THROW, MAX_FALL_SPEED);
            if vx.abs() > 50.0 {
                self.facing = vx.signum();
            }
        } else {
            self.released = true;
        }
    }

    /// Moves the pet on by one step.
    pub fn step(&mut self, scene: &Scene, mind: Mind) -> PetView {
        if let Some((_, left)) = &mut self.touch {
            *left = left.saturating_sub(1);
            if *left == 0 {
                self.touch = None;
            }
        }
        self.hidden = scene.fullscreen;
        if self.hidden || self.act == Act::Held || scene.width <= 0.0 {
            return self.view();
        }
        let half = self.size.width / 2.0;
        self.x = self.x.clamp(half, (scene.width - half).max(half));
        let ledges = scene.ledges(self.size);
        self.riding = self.riding.saturating_sub(1);
        self.mood_rest = self.mood_rest.saturating_sub(1);
        self.groove_rest = self.groove_rest.saturating_sub(1);
        self.sway = self.sway.saturating_sub(1);
        self.since.tick();
        self.hook_rest = self.hook_rest.saturating_sub(1);
        // Dazed from the time it hits the side until a moment after it is
        // down again.
        if self.act.grounded() {
            self.dazed = self.dazed.saturating_sub(1);
        }
        self.demo = self.demo.saturating_sub(1);
        self.pace_naps(mind);
        self.pace_sweating();
        self.follow_strain(mind);
        self.big_tick(scene, mind);
        let released = std::mem::take(&mut self.released);
        if released && self.act == Act::Fall && self.wants_parachute(scene, mind) {
            let half = self.size.width / 2.0;
            let room = CHUTE_DRIFT * self.size.width;
            let chute = Chute {
                x: self.x,
                steps: 0,
                phase: 0.0,
                wind: f64::from(self.between(0, 30)) - 15.0,
                from: (self.x - room).max(half),
                to: (self.x + room).min((scene.width - half).max(half)),
            };
            // One still window over all the way down: a window moved every
            // step lags behind the page, and the pet stutters as it sinks.
            let view = self.chute_view(Chute {
                steps: CHUTE_FREE_STEPS + CHUTE_OPEN_STEPS,
                ..chute
            });
            let aside = f64::from(view.aside);
            let left = (chute.from - aside).max(0.0);
            let right = (chute.to + aside).min(scene.width);
            let top = (self.y - f64::from(view.above)).max(0.0);
            self.stage = Some(Rect::new(left, top, right - left, scene.height - top));
            self.chute = Some(chute);
            self.act = Act::Parachute;
        }
        if self.kitting_up() {
            self.kitted += 1;
            return self.view();
        }
        match self.act {
            Act::Fall => self.fall(&ledges, scene),
            Act::Climb => self.climb(&ledges, scene, mind),
            Act::Thrown => self.fly(&ledges, scene),
            Act::Smack | Act::Slide => self.against_the_side(&ledges, scene),
            Act::Parachute => self.float(&ledges, scene),
            act if act.on_the_rope() => self.rope_step(),
            act if act.big() || act == Act::Plant => self.big_step(&ledges, scene),
            _ => self.on_the_ground(&ledges, scene, mind),
        }
        if !self.act.keeps_kit() {
            self.kitted = 0;
        }
        self.view()
    }

    fn start_falling(&mut self) {
        self.goal = None;
        self.rope = None;
        self.chute = None;
        self.stage = None;
        self.drift = 0.0;
        self.drop_from = self.y;
        self.act = Act::Fall;
        self.footing = None;
        self.fall_speed = 0.0;
    }

    fn stand_on(&mut self, ledge: Ledge, scene: &Scene) {
        self.y = ledge.y;
        let window_x = window_x(scene, ledge.window);
        self.footing = Some((ledge, window_x));
    }

    fn fall(&mut self, ledges: &[Ledge], scene: &Scene) {
        let before = self.y;
        self.fall_speed = (self.fall_speed + GRAVITY * STEP).min(MAX_FALL_SPEED);
        self.y += self.fall_speed * STEP;
        self.land_if_down(before, ledges, scene);
    }

    /// What the pet lands on, if anything, having come down from `before`
    /// to where it is now.
    fn landing(&self, before: f64, ledges: &[Ledge], scene: &Scene) -> Option<Ledge> {
        ledges
            .iter()
            .filter(|ledge| ledge.holds(self.x) && ledge.y >= before && ledge.y <= self.y)
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .copied()
            .or_else(|| (self.y >= scene.floor(self.size)).then(|| ledges[0]))
    }

    /// Lands, if it came down on something on its way from `before`.
    fn land_if_down(&mut self, before: f64, ledges: &[Ledge], scene: &Scene) -> bool {
        let Some(ledge) = self.landing(before, ledges, scene) else {
            return false;
        };
        let floated = self.act == Act::Parachute;
        self.stand_on(ledge, scene);
        self.fall_speed = 0.0;
        self.drift = 0.0;
        self.chute = None;
        self.stage = None;
        let proud = self.liveliness.pick([15, 25, 35, 45, 55]);
        let big = self.y - self.drop_from >= BIG_DROP;
        if std::mem::take(&mut self.dizzy) {
            // The world still turns.
            self.act = Act::Dizzy;
            self.dazed = 0;
            self.left = DIZZY_STEPS;
        } else if self.dazed > 0 {
            // Getting over the bump.
            self.act = Act::Land;
            self.dazed = DAZED_STEPS;
            self.left = DAZED_STEPS;
        } else if self.extras.surprises && big && !floated && self.chance(proud) {
            self.act = Act::Tada;
            self.left = STEPS_PER_SECOND * 3 / 2;
        } else {
            self.act = Act::Land;
            self.left = STEPS_PER_SECOND / 2;
        }
        true
    }

    /// Let go high up, with surprises on: now and then it opens a parachute.
    fn wants_parachute(&mut self, scene: &Scene, mind: Mind) -> bool {
        let high = self.y - self.size.height <= CHUTE_HIGH * scene.height;
        let far = scene.floor(self.size) - self.y >= BIG_DROP;
        let odds = self.liveliness.pick([20, 30, 40, 50, 60]);
        self.extras.surprises
            && mind != Mind::Attending
            && !self.dizzy
            && high
            && far
            && self.chance(odds)
    }

    /// Floating down under the parachute, swaying a little.
    fn float(&mut self, ledges: &[Ledge], scene: &Scene) {
        let Some(mut chute) = self.chute else {
            self.start_falling();
            return;
        };
        let before = self.y;
        chute.steps += 1;
        if chute.steps <= CHUTE_FREE_STEPS {
            self.fall_speed = (self.fall_speed + GRAVITY * STEP).min(MAX_FALL_SPEED);
        } else {
            // The canopy catches the air.
            self.fall_speed += (CHUTE_SPEED * self.scale - self.fall_speed) * 0.3;
        }
        self.y += self.fall_speed * STEP;
        let open = Self::chute_open(chute);
        chute.phase += std::f64::consts::TAU / CHUTE_SWAY_STEPS * open;
        let half = self.size.width / 2.0;
        chute.x = (chute.x + chute.wind * open * STEP).clamp(chute.from, chute.to.max(chute.from));
        let line = self.chute_line(open);
        self.x = (chute.x + line * self.chute_angle(chute).sin())
            .clamp(half, (scene.width - half).max(half));
        self.chute = Some(chute);
        self.land_if_down(before, ledges, scene);
    }

    /// Flying on after a throw: it bounces off the top of the screen and off
    /// a side it hits gently, and smacks into a side it hits hard.
    fn fly(&mut self, ledges: &[Ledge], scene: &Scene) {
        let before = self.y;
        self.fall_speed = (self.fall_speed + GRAVITY * STEP).min(MAX_FALL_SPEED);
        self.y += self.fall_speed * STEP;
        if self.y - self.size.height < 0.0 {
            self.y = self.size.height;
            self.fall_speed = self.fall_speed.abs() * BOUNCE;
        }
        self.drift *= AIR_DRAG;
        let half = self.size.width / 2.0;
        let (low, high) = (half, (scene.width - half).max(half));
        // Let go below the floor, it is down at once.
        if self.y >= scene.floor(self.size) {
            self.x = self.x.clamp(low, high);
            self.land_if_down(before, ledges, scene);
            return;
        }
        self.x += self.drift * STEP;
        if self.x <= low || self.x >= high {
            self.x = self.x.clamp(low, high);
            if let Some(Parked::Edge(side)) = self.parked {
                // Flicked away: no splat; it drops down along the side to
                // hide there.
                self.facing = side.sign();
                self.start_falling();
                return;
            }
            if self.drift.abs() >= SMACK_SPEED {
                self.facing = self.drift.signum();
                self.drift = 0.0;
                self.fall_speed = 0.0;
                self.act = Act::Smack;
                self.left = SPLAT_STEPS;
                self.dazed = DAZED_STEPS;
                return;
            }
            self.drift = -self.drift * BOUNCE;
            if self.drift.abs() > 1.0 {
                self.facing = self.drift.signum();
            }
        }
        if self.fall_speed >= 0.0 {
            self.land_if_down(before, ledges, scene);
        }
    }

    /// Stuck to the side it smacked into; then it slides down it, or peels
    /// off and drops.
    fn against_the_side(&mut self, ledges: &[Ledge], scene: &Scene) {
        if self.act == Act::Smack {
            self.left = self.left.saturating_sub(1);
            if self.left == 0 {
                if self.slide_on_hit || self.chance(50) {
                    self.act = Act::Slide;
                } else {
                    self.peel_off();
                }
            }
            return;
        }
        let before = self.y;
        self.y += SLIDE_SPEED * self.scale * STEP;
        if let Some(ledge) = self.landing(before, ledges, scene) {
            self.peel_off();
            self.y = ledge.y;
            self.land_if_down(before, ledges, scene);
        }
    }

    /// Away from the side it hit, facing away from it, and down.
    fn peel_off(&mut self) {
        self.facing = -self.facing;
        self.x += self.facing * 6.0;
        self.start_falling();
        self.dazed = DAZED_STEPS;
    }

    /// Climbing up the side of a window or of the screen. While the user
    /// talks with it (its chat is open, or it is listening or answering)
    /// it holds on where it is and goes on once they are done.
    fn climb(&mut self, ledges: &[Ledge], scene: &Scene, mind: Mind) {
        let holding_on = mind == Mind::Attending;
        if !holding_on {
            self.y -= CLIMB_SPEED * self.repertoire.traits.walk_speed * self.scale * STEP;
        }
        if let Some(goal) = self.goal {
            // Up the side of a window, as long as it is still there.
            let Some(top) = ledges
                .iter()
                .find(|l| l.window == goal.window && (l.y - goal.y).abs() < 1.0)
                .copied()
            else {
                self.goal = None;
                self.start_falling();
                return;
            };
            if self.y <= top.y {
                self.goal = None;
                self.x = (self.x + self.facing * self.size.width / 2.0).clamp(top.from, top.to);
                self.stand_on(top, scene);
                self.act = Act::Land;
                self.left = STEPS_PER_SECOND / 2;
            }
            return;
        }
        if holding_on {
            return;
        }
        self.left = self.left.saturating_sub(1);
        if self.left == 0 || self.y - self.size.height <= 0.0 {
            // Let go and drop, facing away from the wall.
            self.facing = -self.facing;
            self.x += self.facing * 6.0;
            self.start_falling();
        }
        self.x = self
            .x
            .clamp(self.size.width / 2.0, scene.width - self.size.width / 2.0);
    }

    /// The ledge the pet stands on, where it is now. A window that was
    /// moved takes the pet with it.
    fn find_footing(&mut self, ledges: &[Ledge], scene: &Scene) -> Option<Ledge> {
        let Some((ledge, last_x)) = self.footing else {
            // Somehow on the ground without footing: the floor will do if
            // the pet is on it.
            return ((self.y - scene.floor(self.size)).abs() < 1.0).then(|| ledges[0]);
        };
        let Some(id) = ledge.window else {
            return Some(ledges[0]);
        };
        let now_x = window_x(scene, Some(id));
        if now_x.is_finite() && last_x.is_finite() {
            self.x += now_x - last_x;
            if self.extras.surprises && (now_x - last_x).abs() >= FAST_RIDE {
                self.riding = STEPS_PER_SECOND;
            }
        }
        ledges
            .iter()
            .find(|candidate| candidate.window == Some(id) && candidate.holds(self.x))
            .copied()
    }

    fn on_the_ground(&mut self, ledges: &[Ledge], scene: &Scene, mind: Mind) {
        let Some(ledge) = self.find_footing(ledges, scene) else {
            // The window closed or moved away underneath.
            self.start_falling();
            return;
        };
        self.stand_on(ledge, scene);

        if let Some(parked) = self.parked {
            if mind == Mind::Attending {
                // Called: it comes out.
                self.parked = None;
                self.stand();
            } else {
                self.trick = None;
                self.signature = None;
                self.grooving = false;
                match parked {
                    Parked::Corner(_) => self.act = Act::Sleep,
                    Parked::Edge(side) => {
                        let half = self.size.width / 2.0;
                        let wall = match side {
                            Side::Left => half,
                            Side::Right => (scene.width - half).max(half),
                        };
                        if (self.x - wall).abs() < 1.0 {
                            // Peeking back out from the side.
                            self.facing = -side.sign();
                            self.act = Act::Hide;
                        } else {
                            self.facing = side.sign();
                            // Landed short of the side: it scurries there.
                            self.act = Act::Run;
                            self.walk(ledge, ledges, scene);
                        }
                    }
                }
                return;
            }
        }

        if std::mem::take(&mut self.wants_rope) && self.act.grounded() {
            if !(self.extras.stunts && self.start_rope(scene)) {
                // No room for it here: a bounce will have to do.
                self.perform("bounce");
            }
            return;
        }
        if let Some(big) = self.wanted.take() {
            let started = self.start_big(big, ledge, ledges, scene, true)
                // No window to throw the hook at: the top of the screen.
                || (big == Big::Hook && self.extras.stunts && self.start_rope(scene));
            if !started {
                self.perform("bounce");
            }
            return;
        }
        if let Some((to, big)) = self.approach {
            self.go_to_stunt(to, big, ledge, ledges, scene, mind);
            return;
        }
        // Watching a visitor come and go, unless the user wants it.
        if matches!(self.act, Act::Greet | Act::Wave) && mind != Mind::Attending {
            return;
        }

        // A trick runs to its end, whatever else is going on.
        if self.act.runs_to_its_end() {
            self.left = self.left.saturating_sub(1);
            if self.left == 0 {
                self.trick = None;
                self.signature = None;
                self.grooving = false;
                self.act = Act::Stand;
                self.left = STEPS_PER_SECOND;
            }
            return;
        }

        match mind {
            Mind::Attending => {
                self.act = Act::Attend;
                return;
            }
            Mind::Sleepy if self.napping() => {
                self.act = Act::Sleep;
                return;
            }
            Mind::Sleepy | Mind::Free => {
                if matches!(self.act, Act::Attend | Act::Sleep) {
                    // Out of a sleep scene (a locker, a tent), it stays put
                    // until it is all the way out.
                    let waking = if self.act == Act::Sleep {
                        (self.repertoire.wake_seconds * f64::from(STEPS_PER_SECOND)).ceil() as u32
                    } else {
                        0
                    };
                    self.act = Act::Stand;
                    self.left = STEPS_PER_SECOND.max(waking + STEPS_PER_SECOND / 4);
                }
            }
        }

        // Time for another dance to the music: whatever calm thing it is
        // doing stops for it, so the first dance comes right after the
        // music starts and the rest come after a rest from dancing.
        if self.music
            && !self.video
            && self.groove_rest == 0
            && matches!(self.act, Act::Stand | Act::Sit | Act::Walk)
            && self.felt_strain() != Strain::Extreme
        {
            self.groove();
            if self.act == Act::Perform {
                return;
            }
        }

        if matches!(self.act, Act::Walk | Act::Run) {
            self.walk(ledge, ledges, scene);
            if !self.act.grounded() {
                return;
            }
        }

        self.left = self.left.saturating_sub(1);
        if self.left == 0 {
            self.decide(scene);
        }
    }

    /// Starts the rope stunt toward the side of the screen with more room,
    /// when the screen is big enough for it. The line hooks on to the top
    /// of the screen a little past halfway to that side, so that the swing
    /// carries the pet all the way across.
    fn start_rope(&mut self, scene: &Scene) -> bool {
        let half = self.size.width / 2.0;
        let (left_room, right_room) = (self.x - half, scene.width - half - self.x);
        self.facing = if right_room >= left_room { 1.0 } else { -1.0 };
        let wall = if self.facing > 0.0 {
            scene.width - half
        } else {
            half
        };
        let room = (wall - self.x).abs();
        if room < 4.0 * self.size.width {
            return false;
        }
        let across = 0.62 * room;
        let anchor = (self.x + self.facing * across, 0.0);
        let reach = across.hypot(self.y - anchor.1);
        let length = (scene.floor(self.size) - SWING_CLEARANCE - anchor.1).min(reach - 20.0);
        // Long enough to swing, not so slanted that it looks wrong, and
        // reaching the far side.
        let fits = length >= 2.0 * self.size.height + 80.0
            && across / reach <= 0.85
            && across * (1.0 + length / reach) >= room;
        if !fits {
            return false;
        }
        let (low, high) = (self.x.min(wall), self.x.max(wall));
        let margin = self.size.height;
        let left = (low - margin).max(0.0);
        let right = (high + margin).min(scene.width);
        // Down to the bottom, for the slide down the far side at the end.
        let bottom = scene.height;
        self.rope = Some(Rope {
            anchor,
            length,
            angle: (self.x - anchor.0).atan2(self.y - anchor.1),
            spin: 0.0,
            wall,
            stage: Rect::new(left, 0.0, right - left, bottom),
        });
        self.footing = None;
        self.trick = None;
        self.act = Act::Shoot;
        self.left = SHOOT_STEPS;
        self.since.started(None);
        true
    }

    fn rope_step(&mut self) {
        let Some(mut rope) = self.rope else {
            self.start_falling();
            return;
        };
        match self.act {
            Act::Shoot => {
                self.left = self.left.saturating_sub(1);
                if self.left == 0 {
                    self.act = Act::Reel;
                    self.left = LEAN_STEPS;
                }
            }
            Act::Reel => {
                self.left = self.left.saturating_sub(1);
                let (dx, dy) = (self.x - rope.anchor.0, self.y - rope.anchor.1);
                let reach = dx.hypot(dy);
                let next = (reach - REEL_SPEED * STEP).max(rope.length);
                self.x = rope.anchor.0 + dx / reach * next;
                self.y = rope.anchor.1 + dy / reach * next;
                if next <= rope.length {
                    rope.spin = self.facing * PUSH;
                    self.act = Act::Swing;
                }
            }
            Act::Swing => {
                // A pendulum, in a few small steps for a smooth arc.
                const PARTS: u32 = 4;
                let dt = STEP / f64::from(PARTS);
                for _ in 0..PARTS {
                    rope.spin -= GRAVITY / rope.length * rope.angle.sin() * dt;
                    rope.angle += rope.spin * dt;
                }
                self.x = rope.anchor.0 + rope.length * rope.angle.sin();
                self.y = rope.anchor.1 + rope.length * rope.angle.cos();
                if (self.x - rope.wall) * self.facing >= 0.0 {
                    // Bump.
                    self.x = rope.wall;
                    self.act = Act::Splat;
                    self.left = SPLAT_STEPS;
                } else if rope.spin * self.facing < 0.0 {
                    // It never made it across: let go on the way back.
                    self.start_falling();
                    return;
                }
            }
            _ => {
                self.left = self.left.saturating_sub(1);
                if self.left == 0 {
                    // Slide down the side, as after a hard throw, with the
                    // window as it was until the pet is down: a window that
                    // changed size at the side lagged behind the page.
                    self.stage = Some(rope.stage);
                    self.rope = None;
                    self.act = Act::Slide;
                    self.dazed = DAZED_STEPS;
                    return;
                }
            }
        }
        self.rope = Some(rope);
    }

    fn walk(&mut self, ledge: Ledge, ledges: &[Ledge], scene: &Scene) {
        let before = self.x;
        let speed = if self.act == Act::Run {
            RUN_SPEED * self.scale
        } else {
            WALK_SPEED * self.repertoire.traits.walk_speed * self.scale
        } * if self.felt_strain() == Strain::Calm {
            1.0
        } else {
            HOT_PACE
        };
        self.x += self.facing * speed * STEP;
        let parking = self.parked.is_some();
        if let Some(side) = self.window_side(before, ledges, scene).filter(|_| !parking) {
            if self.chance(self.liveliness.pick([10, 25, 50, 65, 80])) {
                self.x = side.0;
                self.goal = Some(side.1);
                self.footing = None;
                self.act = Act::Climb;
                return;
            }
        }
        let half = self.size.width / 2.0;
        let at_wall = self.x <= half || self.x >= scene.width - half;
        if at_wall {
            self.x = self.x.clamp(half, scene.width - half);
            if parking {
                return;
            }
            let climb = self.liveliness.pick([5, 20, 40, 55, 70]);
            let hop = self.liveliness.pick([20, 35, 50, 60, 70]);
            if ledge.window.is_none() && self.chance(climb) {
                self.act = Act::Climb;
                self.footing = None;
                self.left = self.between(2, 6) * STEPS_PER_SECOND;
            } else if ledge.window.is_some() && self.chance(hop) {
                // A window top that runs to the edge of the screen: hop down.
                self.start_falling();
            } else {
                self.facing = -self.facing;
            }
            return;
        }
        if ledge.holds(self.x) {
            return;
        }
        // At the end of the ledge: step across a small gap, or off the edge.
        let next = ledges
            .iter()
            .filter(|other| **other != ledge && (other.y - ledge.y).abs() <= SAME_HEIGHT)
            .find(|other| {
                let stride = STRIDE * self.scale;
                self.x >= other.from - stride && self.x <= other.to + stride
            })
            .copied();
        match next {
            Some(other) => {
                self.x = self.x.clamp(other.from, other.to);
                self.stand_on(other, scene);
            }
            None => self.start_falling(),
        }
    }

    /// The side of a window the pet has just walked up to and could climb:
    /// where that side is and the top it leads to.
    fn window_side(&self, before: f64, ledges: &[Ledge], scene: &Scene) -> Option<(f64, Ledge)> {
        ledges.iter().find_map(|top| {
            let id = top.window?;
            let rect = scene.windows.iter().find(|w| w.id == id)?.rect;
            // Within reach: the window comes down to where its hands get.
            let reachable =
                top.y < self.y - 10.0 && rect.bottom() >= self.y - hook::REACH * self.size.height;
            let edge = if self.facing > 0.0 { top.from } else { top.to };
            let crossed = (before - edge) * (self.x - edge) <= 0.0 && before != edge;
            // Only a real side of the window, not a gap cut out by another.
            let side = if self.facing > 0.0 {
                rect.x
            } else {
                rect.right()
            };
            (reachable && crossed && (edge - side).abs() < 1.0).then_some((edge, *top))
        })
    }

    fn decide(&mut self, scene: &Scene) {
        let lively = self.liveliness;
        if self.video {
            self.watch();
            return;
        }
        let strain = self.felt_strain();
        if self.music && strain == Strain::Calm && self.chance(SWAY_ODDS) {
            // Sways along where it is until the next dance.
            self.act = if self.chance(50) {
                Act::Sit
            } else {
                Act::Stand
            };
            self.left = self.between(5, 9) * STEPS_PER_SECOND;
            self.sway = self.left;
            return;
        }
        if strain == Strain::Extreme {
            // Too hot to do anything but sit and pant.
            self.act = Act::Sit;
            self.left = self.between(4, 8) * STEPS_PER_SECOND;
            return;
        }
        // Between bouts of sweating it carries on as usual, but leaves the
        // stunts, laps, knocks and visitors until the load is gone.
        let calm = strain == Strain::Calm && !self.under_load();
        // Big stunts, visits and laps are kept for a desktop nobody uses.
        let show = calm && self.desk_free;
        // And they rest a while after each one.
        let rested = self.since.rested(lively);
        // Now and then, when nothing else is going on, a big stunt: the
        // rope swing or one of the others, whichever fits where it is.
        let stunt = lively.pick(big::STUNT_ODDS);
        if show
            && rested
            && self.extras.stunts
            && stunt > 0
            && self.chance(stunt)
            && self.any_big_stunt(scene)
        {
            return;
        }
        // Very rarely, a visitor.
        let visit = lively.pick(big::VISIT_ODDS);
        let can_visit = show
            && rested
            && self.since.fresh(Some(Big::Visit), lively)
            && self.extras.visitors
            && !self.guests.is_empty();
        if can_visit && self.between(0, 999) < visit && self.start_visit(scene, false) {
            return;
        }
        // A window that hangs too high to climb: now and then the hook.
        if calm && self.may_hook(scene) {
            return;
        }
        // Rarely, it knocks on the glass of the screen from the inside.
        let knock = lively.pick(KNOCK_ODDS);
        if calm && self.extras.surprises && !self.quiet && self.between(0, 999) < knock {
            self.perform("knock");
            return;
        }
        // With every window out of the way, laps.
        let laps = lively.pick([10, 20, 30, 40, 50]);
        let empty = scene.sees_windows && scene.windows.is_empty();
        if show && self.extras.surprises && empty && self.chance(laps) {
            if self.chance(50) {
                self.facing = -self.facing;
            }
            self.act = Act::Run;
            self.left = self.between(3, 6) * STEPS_PER_SECOND;
            return;
        }
        // A character with moves of its own shows off a little at the
        // middle setting too.
        // Scenes with props only come on while nobody uses the computer.
        let desk_free = self.desk_free;
        let own: Vec<String> = self
            .repertoire
            .moves
            .iter()
            .filter(|m| m.idle && (desk_free || !m.props))
            .map(|m| m.name.clone())
            .collect();
        let usual = if own.is_empty() {
            lively.pick([0, 0, 0, 4, 8])
        } else {
            lively.pick([0, 0, 2, 5, 9])
        };
        let show_off = (f64::from(usual) * self.repertoire.traits.show_off).round() as u32;
        if self.extras.surprises && show_off > 0 && self.chance(show_off) {
            // Its own moves come up more often than the usual tricks.
            let count = OWN_TRICKS.len() + 2 * own.len();
            let pick = self.between(0, count as u32 - 1) as usize;
            if pick < OWN_TRICKS.len() {
                self.perform(OWN_TRICKS[pick]);
            } else {
                let name = own[(pick - OWN_TRICKS.len()) / 2].clone();
                self.perform_move(&name);
            }
            return;
        }
        // Out of 100: this many walk, then this many stand; the rest sit.
        let walks = lively.pick([15, 30, 55, 65, 75]);
        let stands = lively.pick([30, 30, 25, 23, 19]);
        let roll = self.between(0, 99);
        let (act, seconds) = if roll < walks {
            // Mostly keep going the same way, and not straight back off the
            // end of a window top it has only just climbed.
            let behind = self.footing.map_or(f64::MAX, |(ledge, _)| {
                if ledge.window.is_none() {
                    f64::MAX
                } else if self.facing > 0.0 {
                    self.x - ledge.from
                } else {
                    ledge.to - self.x
                }
            });
            if self.chance(35) && behind > self.size.width {
                self.facing = -self.facing;
            }
            let (low, high) = lively.pick([(1, 3), (2, 5), (2, 7), (3, 8), (4, 10)]);
            (Act::Walk, self.between(low, high))
        } else if roll < walks + stands {
            (Act::Stand, self.between(1, 4))
        } else {
            let (low, high) = lively.pick([(15, 40), (8, 20), (4, 12), (3, 8), (2, 5)]);
            (Act::Sit, self.between(low, high))
        };
        self.act = act;
        self.left = seconds * STEPS_PER_SECOND;
    }

    /// Shows the computer's load as it changes: it sits down to pant as
    /// soon as the load gets close to full, and wipes its brow once it is
    /// over, if it is free to.
    fn follow_strain(&mut self, mind: Mind) {
        let now = self.felt_strain();
        let before = std::mem::replace(&mut self.shown_strain, now);
        if now == before || mind != Mind::Free || !self.act.grounded() {
            return;
        }
        let free = matches!(
            self.act,
            Act::Stand | Act::Walk | Act::Sit | Act::Land | Act::Run
        );
        if now == Strain::Extreme && free {
            self.act = Act::Sit;
            self.left = self.between(4, 8) * STEPS_PER_SECOND;
        } else if now == Strain::Calm && free && !self.quiet {
            self.act = Act::Phew;
            self.left = PHEW_STEPS;
        }
    }

    /// Dances along to the music for a while: mostly the dance, now and
    /// then a bounce or a wiggle, or one of the character's own moves. Then
    /// it rests from dancing for a good while, so it never dances all the
    /// time.
    fn groove(&mut self) {
        // Not a scene with props: those are for quiet moments.
        let own: Vec<String> = self
            .repertoire
            .moves
            .iter()
            .filter(|m| m.idle && !m.props)
            .map(|m| m.name.clone())
            .collect();
        let roll = self.between(0, 99);
        if !own.is_empty() && roll < 25 {
            let pick = self.between(0, own.len() as u32 - 1) as usize;
            self.perform_move(&own[pick]);
        } else if roll < 45 {
            let nod = if self.chance(50) { "bounce" } else { "wiggle" };
            self.perform(nod);
        } else {
            self.perform("dance");
        }
        self.grooving = self.act == Act::Perform;
        let (low, high) = self
            .liveliness
            .pick([(40, 70), (30, 55), (20, 45), (15, 35), (12, 25)]);
        self.groove_rest = self.between(low, high) * STEPS_PER_SECOND;
    }

    /// Settles down while a video plays: mostly sits, now and then stands
    /// or takes a few steps; no stunts, laps or tricks. A restless
    /// character sits less and wanders farther.
    fn watch(&mut self) {
        let restless = self.repertoire.restless;
        let (sit, stand) = if restless { (35, 50) } else { (65, 85) };
        let roll = self.between(0, 99);
        let (act, seconds) = if roll < sit {
            (Act::Sit, self.between(10, 30))
        } else if roll < stand {
            (Act::Stand, self.between(2, 5))
        } else {
            if self.chance(50) {
                self.facing = -self.facing;
            }
            let (low, high) = if restless { (3, 8) } else { (1, 3) };
            (Act::Walk, self.between(low, high))
        };
        self.act = act;
        self.left = seconds * STEPS_PER_SECOND;
    }

    /// Which of its music and film looks shows, if one does.
    fn enjoying(&self) -> Option<&'static str> {
        if self.parked.is_some() || self.demo > 0 {
            None
        } else if self.video {
            (self.act == Act::Sit).then_some(media_looks::VIDEO)
        } else {
            (self.sway > 0 && matches!(self.act, Act::Sit | Act::Stand))
                .then_some(media_looks::MUSIC)
        }
    }

    /// Whether a watching pet is at its popcorn rather than still: a few
    /// seconds out of every quarter of a minute.
    fn munching(&self) -> bool {
        self.left % (MUNCH_EVERY_SECONDS * STEPS_PER_SECOND) < MUNCH_SECONDS * STEPS_PER_SECOND
    }

    fn next_random(&mut self) -> u64 {
        // xorshift64: plenty for a pet's whims.
        let mut x = self.random;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.random = x;
        x
    }

    /// A whole number from `low` to `high`, both included.
    fn between(&mut self, low: u32, high: u32) -> u32 {
        let span = u64::from(high - low) + 1;
        low + (self.next_random() % span) as u32
    }

    fn chance(&mut self, percent: u32) -> bool {
        self.between(0, 99) < percent
    }
}

/// Tells a shake from a carry: the pointer going back and forth, a good
/// way each time, several times within a moment. Fed the pointer's places
/// while the pet is carried.
#[derive(Debug, Clone, Default)]
pub struct Shake {
    /// Per axis: which way it goes (-1, 0 or 1) and the farthest point
    /// reached that way.
    axes: [(f64, f64); 2],
    /// Where it started, before it went either way.
    start: Option<(f64, f64)>,
    /// When it turned back, in seconds.
    turns: Vec<f64>,
}

/// A turn counts once the pointer has come back this far, in pixels,
const SHAKE_SWING: f64 = 35.0;
/// and this many turns within
const SHAKE_TURNS: usize = 5;
/// this many seconds make a shake.
const SHAKE_SECONDS: f64 = 1.2;

impl Shake {
    /// Starts over, for a new carry.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The pointer is at `x`, `y` at `seconds` (any clock that goes on).
    /// Returns true once, when this makes a shake.
    pub fn feed(&mut self, seconds: f64, x: f64, y: f64) -> bool {
        let start = *self.start.get_or_insert((x, y));
        for (axis, (at, from)) in [(x, start.0), (y, start.1)].into_iter().enumerate() {
            let (way, far) = &mut self.axes[axis];
            if *way == 0.0 {
                if (at - from).abs() >= SHAKE_SWING {
                    *way = (at - from).signum();
                    *far = at;
                }
            } else if (at - *far) * *way > 0.0 {
                *far = at;
            } else if (*far - at) * *way >= SHAKE_SWING {
                *way = -*way;
                *far = at;
                self.turns.push(seconds);
            }
        }
        self.turns.retain(|turn| seconds - turn <= SHAKE_SECONDS);
        if self.turns.len() >= SHAKE_TURNS {
            self.reset();
            return true;
        }
        false
    }
}

/// A speed from the page, or nothing if it is not a number.
fn finite(speed: f64) -> f64 {
    if speed.is_finite() {
        speed
    } else {
        0.0
    }
}

fn window_x(scene: &Scene, id: Option<u64>) -> f64 {
    id.and_then(|id| scene.windows.iter().find(|w| w.id == id))
        .map_or(f64::NAN, |w| w.rect.x)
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

    fn run(pet: &mut Pet, scene: &Scene, mind: Mind, steps: u32) -> PetView {
        let mut view = pet.view();
        for _ in 0..steps {
            view = pet.step(scene, mind);
        }
        view
    }

    #[test]
    fn the_floor_is_always_a_ledge() {
        let scene = Scene {
            floor_margin: 40.0,
            ..screen(vec![])
        };
        let ledges = scene.ledges(Size::ROBOT);
        assert_eq!(ledges.len(), 1);
        assert_eq!(ledges[0].y, 1040.0);
        assert_eq!(ledges[0].window, None);
    }

    #[test]
    fn a_window_above_hides_part_of_a_top() {
        let scene = screen(vec![
            window(1, 100.0, 300.0, 800.0, 500.0),
            window(2, 400.0, 200.0, 200.0, 400.0),
        ]);
        let tops: Vec<(f64, f64, f64)> = scene
            .ledges(Size::ROBOT)
            .iter()
            .filter(|l| l.window == Some(1))
            .map(|l| (l.from, l.to, l.y))
            .collect();
        assert_eq!(tops, vec![(100.0, 400.0, 300.0), (600.0, 900.0, 300.0)]);
    }

    #[test]
    fn tops_too_high_narrow_or_off_screen_are_left_out() {
        let scene = screen(vec![
            window(1, 0.0, 10.0, 800.0, 500.0),
            window(2, 0.0, 400.0, 20.0, 100.0),
            window(3, 1900.0, 500.0, 400.0, 100.0),
        ]);
        assert_eq!(scene.ledges(Size::ROBOT).len(), 1);
    }

    #[test]
    fn it_drops_in_and_lands_on_the_floor() {
        let scene = screen(vec![]);
        let mut pet = Pet::new(&scene, 7);
        let view = run(&mut pet, &scene, Mind::Free, 3 * STEPS_PER_SECOND);
        assert_eq!(view.y, 1080);
        assert_ne!(view.act, "fall");
    }

    #[test]
    fn it_lands_on_a_window_below() {
        let scene = screen(vec![window(1, 0.0, 600.0, 1200.0, 400.0)]);
        let mut pet = Pet::new(&scene, 7);
        let view = run(&mut pet, &scene, Mind::Attending, 2 * STEPS_PER_SECOND);
        assert_eq!(view.y, 600);
        assert_eq!(view.act, "attend");
    }

    #[test]
    fn it_rides_a_window_that_moves_and_falls_when_it_goes() {
        let mut scene = screen(vec![window(1, 0.0, 600.0, 1200.0, 400.0)]);
        let mut pet = Pet::new(&scene, 7);
        let before = run(&mut pet, &scene, Mind::Attending, 2 * STEPS_PER_SECOND);
        scene.windows[0].rect.x += 100.0;
        scene.windows[0].rect.y -= 50.0;
        let after = pet.step(&scene, Mind::Attending);
        assert_eq!(after.x, before.x + 100);
        assert_eq!(after.y, 550);

        scene.windows.clear();
        assert_eq!(pet.step(&scene, Mind::Attending).act, "fall");
        let landed = run(&mut pet, &scene, Mind::Attending, 2 * STEPS_PER_SECOND);
        assert_eq!(landed.y, 1080);
    }

    /// Steps a pet for 30 simulated minutes; how many steps it spent on
    /// each act.
    fn day_of(lively: u8) -> std::collections::BTreeMap<&'static str, u32> {
        let scene = screen(vec![window(1, 200.0, 500.0, 700.0, 500.0)]);
        let mut pet = Pet::new(&scene, 7);
        pet.set_liveliness(Liveliness::new(lively));
        let mut time = std::collections::BTreeMap::new();
        for _ in 0..(30 * 60 * STEPS_PER_SECOND) {
            *time.entry(pet.step(&scene, Mind::Free).act).or_default() += 1;
        }
        time
    }

    #[test]
    fn a_calm_pet_sits_more_and_a_lively_one_moves_more() {
        let calm = day_of(1);
        let usual = day_of(3);
        let lively = day_of(5);
        let moving = |t: &std::collections::BTreeMap<&str, u32>| {
            t.get("walk").copied().unwrap_or(0) + t.get("climb").copied().unwrap_or(0)
        };
        assert!(calm["sit"] > usual["sit"] && usual["sit"] > lively["sit"]);
        assert!(moving(&calm) < moving(&usual) && moving(&usual) < moving(&lively));
        // Only a very lively pet shows off on its own.
        assert!(!calm.contains_key("perform") && !usual.contains_key("perform"));
        assert!(lively.contains_key("perform"), "{lively:?}");
    }

    #[test]
    fn liveliness_stays_in_range() {
        assert_eq!(Liveliness::new(0).level(), 1);
        assert_eq!(Liveliness::new(9).level(), 5);
        assert_eq!(Liveliness::default().level(), 3);
    }

    #[test]
    fn it_wanders_and_stays_on_the_screen() {
        let scene = screen(vec![
            window(1, 200.0, 500.0, 700.0, 500.0),
            window(2, 1000.0, 300.0, 700.0, 780.0),
        ]);
        let mut pet = Pet::new(&scene, 42);
        let mut acts = std::collections::BTreeSet::new();
        let mut places = std::collections::BTreeSet::new();
        for _ in 0..(30 * 60 * STEPS_PER_SECOND) {
            let view = pet.step(&scene, Mind::Free);
            assert!(view.x >= 38 && view.x <= 1882, "{view:?}");
            assert!(
                view.y >= Size::ROBOT.height as i32 && view.y <= 1080,
                "{view:?}"
            );
            acts.insert(view.act);
            places.insert(view.y);
        }
        for act in ["walk", "stand", "sit", "fall", "land"] {
            assert!(acts.contains(act), "never did {act}: {acts:?}");
        }
        // It got around: on the windows and on the floor.
        assert!(
            places.contains(&500) && places.contains(&300) && places.contains(&1080),
            "{places:?}"
        );
    }

    #[test]
    fn a_wide_low_character_keeps_to_its_own_size() {
        let crab = Size {
            width: 112.0,
            height: 72.0,
        };
        let scene = screen(vec![window(1, 200.0, 80.0, 700.0, 500.0)]);
        let mut pet = Pet::sized(&scene, 7, crab);
        let mut tops = std::collections::BTreeSet::new();
        for _ in 0..(10 * 60 * STEPS_PER_SECOND) {
            let view = pet.step(&scene, Mind::Free);
            assert!(view.x >= 56 && view.x <= 1864, "{view:?}");
            assert!(view.y >= 72, "{view:?}");
            assert_eq!(view.area().width, 112.0);
            tops.insert(view.y);
        }
        // A window top 80 pixels down has room for the crab, not the robot.
        assert!(tops.contains(&80), "{tops:?}");
        assert!(scene
            .ledges(Size::ROBOT)
            .iter()
            .all(|ledge| ledge.y != 80.0));
    }

    #[test]
    fn a_new_size_sends_it_looking_for_footing() {
        let scene = screen(Vec::new());
        let mut pet = Pet::new(&scene, 3);
        run(&mut pet, &scene, Mind::Free, 200);
        pet.resize(Size {
            width: 112.0,
            height: 72.0,
        });
        assert_eq!(pet.view().act, "fall");
        let view = run(&mut pet, &scene, Mind::Free, 100);
        assert_eq!(view.y, 1080);
        assert_eq!(pet.size().height, 72.0);
    }

    #[test]
    fn it_steps_over_the_gap_between_tiled_windows() {
        let scene = screen(vec![
            window(1, 0.0, 500.0, 950.0, 500.0),
            window(2, 970.0, 500.0, 950.0, 500.0),
        ]);
        let mut pet = Pet::new(&scene, 3);
        run(&mut pet, &scene, Mind::Attending, 2 * STEPS_PER_SECOND);
        pet.x = 940.0;
        pet.facing = 1.0;
        pet.act = Act::Walk;
        pet.left = 10 * STEPS_PER_SECOND;
        let view = run(&mut pet, &scene, Mind::Free, STEPS_PER_SECOND);
        assert_eq!(view.y, 500);
        assert_eq!(view.act, "walk");
        assert!(view.x > 970);
    }

    #[test]
    fn it_climbs_a_window_to_its_top() {
        let scene = screen(vec![window(1, 600.0, 400.0, 600.0, 680.0)]);
        let mut climbs = 0;
        // Whether it climbs is up to chance: walk up to the window often.
        for seed in 1..20 {
            let mut pet = Pet::new(&scene, seed);
            pet.x = 300.0;
            run(&mut pet, &scene, Mind::Attending, 3 * STEPS_PER_SECOND);
            pet.facing = 1.0;
            pet.act = Act::Walk;
            pet.left = 60 * STEPS_PER_SECOND;
            let mut climbing = false;
            for _ in 0..(30 * STEPS_PER_SECOND) {
                let view = pet.step(&scene, Mind::Free);
                if view.act == "climb" && view.x == 600 {
                    climbing = true;
                } else if climbing {
                    assert_eq!(view.y, 400);
                    assert!(view.x > 600);
                    climbs += 1;
                    break;
                }
            }
        }
        assert!(climbs > 3, "climbed {climbs} times");
    }

    #[test]
    fn it_holds_on_while_its_chat_is_open_and_climbs_on_after() {
        let scene = screen(vec![window(1, 600.0, 400.0, 600.0, 680.0)]);
        let mut pet = Pet::new(&scene, 3);
        run(&mut pet, &scene, Mind::Attending, 3 * STEPS_PER_SECOND);
        let top = scene
            .ledges(Size::ROBOT)
            .into_iter()
            .find(|l| l.window == Some(1))
            .unwrap();
        pet.act = Act::Climb;
        pet.x = 600.0;
        pet.y = 900.0;
        pet.goal = Some(top);
        pet.footing = None;
        let held = run(&mut pet, &scene, Mind::Attending, 20 * STEPS_PER_SECOND);
        assert_eq!((held.act, held.x, held.y), ("climb", 600, 900));
        let on = run(&mut pet, &scene, Mind::Free, 2 * STEPS_PER_SECOND);
        assert!(on.y < 900);

        // Up the side of the screen too: it does not let go while held up.
        let mut pet = Pet::new(&scene, 3);
        run(&mut pet, &scene, Mind::Attending, 3 * STEPS_PER_SECOND);
        pet.act = Act::Climb;
        pet.x = Size::ROBOT.width / 2.0;
        pet.y = 800.0;
        pet.footing = None;
        pet.left = STEPS_PER_SECOND;
        let held = run(&mut pet, &scene, Mind::Attending, 10 * STEPS_PER_SECOND);
        assert_eq!((held.act, held.y), ("climb", 800));
    }

    #[test]
    fn it_climbs_the_side_and_lets_go() {
        let scene = screen(vec![]);
        let mut pet = Pet::new(&scene, 3);
        run(&mut pet, &scene, Mind::Attending, 3 * STEPS_PER_SECOND);
        pet.act = Act::Climb;
        pet.x = Size::ROBOT.width / 2.0;
        pet.facing = -1.0;
        pet.left = 2 * STEPS_PER_SECOND;
        let up = run(&mut pet, &scene, Mind::Free, STEPS_PER_SECOND);
        assert_eq!(up.act, "climb");
        assert!(up.y < 1080);
        let down = run(&mut pet, &scene, Mind::Free, STEPS_PER_SECOND + 1);
        assert_eq!(down.act, "fall");
        assert_eq!(down.facing, "right");
    }

    #[test]
    fn it_stays_where_it_was_taken_hold_of() {
        let scene = screen(vec![]);
        let mut pet = Pet::new(&scene, 3);
        let seen = run(&mut pet, &scene, Mind::Free, 3 * STEPS_PER_SECOND);
        // It walked on a little after the page drew it; the grip is from
        // where it was drawn, and puts it back under the pointer.
        run(&mut pet, &scene, Mind::Free, 5);
        let grip = (10.0, -60.0);
        let (x, y) = (f64::from(seen.x) + 14.0, f64::from(seen.y) - 63.0);
        pet.grab_by(x, y, grip);
        let held = pet.step(&scene, Mind::Free);
        assert_eq!((held.x, held.y, held.act), (seen.x + 4, seen.y - 3, "held"));
        // Carried across the whole screen, it keeps the grip all the way.
        for step in 0..=40 {
            let to = (
                1900.0 - f64::from(step) * 47.0,
                900.0 - f64::from(step) * 20.0,
            );
            pet.carry(to.0, to.1);
            let view = pet.step(&scene, Mind::Free);
            assert_eq!(
                (f64::from(view.x), f64::from(view.y)),
                ((to.0 - grip.0).round(), (to.1 - grip.1).round())
            );
        }
        pet.drop_down();
        let landed = (0..3 * STEPS_PER_SECOND)
            .map(|_| pet.step(&scene, Mind::Free))
            .find(|view| view.act != "fall")
            .unwrap();
        assert!(
            landed.x < 100,
            "it lands where it was dropped: {}",
            landed.x
        );
    }

    #[test]
    fn shaken_while_carried_it_lands_dizzy_and_wobbles_a_while() {
        let scene = screen(vec![]);
        let mut pet = Pet::new(&scene, 3);
        run(&mut pet, &scene, Mind::Free, 3 * STEPS_PER_SECOND);
        pet.grab(500.0, 900.0);
        let mut shake = Shake::default();
        let mut dizzy = false;
        // Back and forth, 80 px each way, ten times a second.
        for i in 0..12 {
            let x = if i % 2 == 0 { 540.0 } else { 460.0 };
            pet.carry(x, 700.0);
            if shake.feed(f64::from(i) * 0.1, x, 700.0) {
                dizzy = pet.shaken();
            }
        }
        assert!(dizzy);
        assert_eq!(pet.step(&scene, Mind::Free).mood, Some("dizzy"));
        pet.drop_down();
        let down = (0..3 * STEPS_PER_SECOND)
            .map(|_| pet.step(&scene, Mind::Free))
            .find(|view| view.act != "fall")
            .unwrap();
        assert_eq!((down.act, down.mood), ("dizzy", Some("dizzy")));
        // It wobbles a while even while spoken to, then it is itself again.
        let still = run(&mut pet, &scene, Mind::Attending, 2 * STEPS_PER_SECOND);
        assert_eq!(still.act, "dizzy");
        let after = run(&mut pet, &scene, Mind::Attending, 2 * STEPS_PER_SECOND);
        assert_eq!((after.act, after.mood), ("attend", None));
    }

    #[test]
    fn carrying_it_about_is_no_shake() {
        let mut shake = Shake::default();
        // A long carry across the screen, with a wobble of the hand.
        for i in 0..100 {
            let t = f64::from(i) * 0.02;
            let wobble = if i % 2 == 0 { 6.0 } else { -6.0 };
            assert!(!shake.feed(t, 100.0 + f64::from(i) * 12.0, 500.0 + wobble));
        }
        // Back and forth, but slowly: a turn every second.
        let mut shake = Shake::default();
        for i in 0..10 {
            let x = if i % 2 == 0 { 600.0 } else { 400.0 };
            assert!(!shake.feed(f64::from(i), x, 500.0));
        }
        // Shaking with surprises off does nothing.
        let scene = screen(vec![]);
        let mut pet = Pet::new(&scene, 3);
        pet.set_extras(Extras {
            surprises: false,
            ..Extras::default()
        });
        pet.grab(500.0, 500.0);
        assert!(!pet.shaken());
    }

    #[test]
    fn while_the_bot_sleeps_the_pet_naps_and_gets_up_by_turns() {
        let scene = screen(vec![]);
        let mut pet = Pet::new(&scene, 7);
        pet.set_liveliness(Liveliness::new(3));
        run(&mut pet, &scene, Mind::Free, 2 * STEPS_PER_SECOND);
        // It naps first: at the middle setting, for three minutes at least.
        let mut acts = Vec::new();
        for _ in 0..(3 * 60 * STEPS_PER_SECOND - 1) {
            acts.push(pet.step(&scene, Mind::Sleepy).act);
        }
        assert!(acts[STEPS_PER_SECOND as usize..]
            .iter()
            .all(|a| *a == "sleep"));
        // Over an hour it is up for a good part of it, with tricks, and
        // naps again in between.
        let (mut up, mut tricks, mut naps, mut was) = (0, 0, 0, "sleep");
        for _ in 0..(60 * 60 * STEPS_PER_SECOND) {
            let view = pet.step(&scene, Mind::Sleepy);
            if view.act != "sleep" {
                up += 1;
                assert_ne!(view.mood, None, "up between naps it looks awake");
            }
            let plain = [
                "sleep", "stand", "walk", "sit", "fall", "land", "climb", "attend",
            ];
            if !plain.contains(&view.act) && plain.contains(&was) {
                tricks += 1;
            }
            if view.act == "sleep" && was != "sleep" {
                naps += 1;
            }
            was = view.act;
        }
        let hour = 60 * 60 * STEPS_PER_SECOND;
        assert!(
            up > hour / 4 && up < hour * 3 / 4,
            "up {up} of {hour} steps"
        );
        assert!(tricks > 0, "no tricks in an hour");
        assert!(naps >= 2, "{naps} naps");
        // In do not disturb it sleeps throughout.
        pet.set_quiet(true);
        let quiet = run(&mut pet, &scene, Mind::Sleepy, 2 * STEPS_PER_SECOND);
        assert_eq!(quiet.act, "sleep");
        // Awake again, and asleep the next time: a nap comes first.
        run(&mut pet, &scene, Mind::Free, 2 * STEPS_PER_SECOND);
        pet.set_quiet(false);
        run(&mut pet, &scene, Mind::Free, 2 * STEPS_PER_SECOND);
        assert_eq!(
            run(&mut pet, &scene, Mind::Sleepy, 2 * STEPS_PER_SECOND).act,
            "sleep"
        );
    }

    #[test]
    fn it_says_what_holds_its_tricks_back() {
        let scene = screen(vec![]);
        let mut pet = Pet::new(&scene, 3);
        run(&mut pet, &scene, Mind::Free, STEPS_PER_SECOND);
        assert!(pet.held_back(Mind::Free).is_empty());
        pet.set_desktop(Some(false), false);
        assert_eq!(pet.held_back(Mind::Free).len(), 1);
        pet.set_desktop(Some(true), true);
        assert!(pet.held_back(Mind::Free)[0].contains("plays"));
        pet.set_desktop(None, false);
        run(&mut pet, &scene, Mind::Sleepy, STEPS_PER_SECOND);
        assert!(pet.held_back(Mind::Sleepy)[0].contains("napping"));
        pet.set_quiet(true);
        assert!(pet.held_back(Mind::Sleepy)[0].contains("do not disturb"));
        pet.set_quiet(false);
        pet.set_strain(Strain::Hot);
        run(&mut pet, &scene, Mind::Free, STEPS_PER_SECOND);
        assert!(pet.held_back(Mind::Free).iter().any(|w| w.contains("busy")));
        assert!(pet.held_back(Mind::Attending)[0].contains("attending"));
        pet.set_media(false, true);
        assert!(pet
            .held_back(Mind::Free)
            .iter()
            .any(|w| w.contains("video")));
    }

    #[test]
    fn it_knocks_on_the_glass_now_and_then_but_not_when_it_should_not() {
        let scene = screen(vec![window(1, 900.0, 300.0, 600.0, 500.0)]);
        let count = |setup: &dyn Fn(&mut Pet), mind: Mind| {
            let mut knocks = 0;
            for seed in 1..=40 {
                let mut pet = Pet::new(&scene, seed);
                pet.set_liveliness(Liveliness::new(5));
                setup(&mut pet);
                let mut was = "";
                for _ in 0..(10 * 60 * STEPS_PER_SECOND) {
                    let view = pet.step(&scene, mind);
                    if view.act == "knock" && was != "knock" {
                        knocks += 1;
                    }
                    was = view.act;
                }
            }
            knocks
        };
        let usual = count(&|_| {}, Mind::Free);
        // Rare: a few in ten minutes of a lively pet, not dozens.
        assert!((10..=200).contains(&usual), "{usual} knocks");
        assert_eq!(count(&|pet| pet.set_quiet(true), Mind::Free), 0);
        // Asleep in do not disturb, it never knocks.
        assert_eq!(count(&|pet| pet.set_quiet(true), Mind::Sleepy), 0);
        let off = |pet: &mut Pet| {
            pet.set_extras(Extras {
                surprises: false,
                ..Extras::default()
            })
        };
        assert_eq!(count(&off, Mind::Free), 0);
    }

    #[test]
    fn asked_to_knock_it_bonks_then_rubs_its_head_standing_still() {
        let scene = screen(vec![]);
        let mut pet = standing(&scene, 400.0, 5);
        pet.perform("knock");
        let views: Vec<PetView> = (0..KNOCK_STEPS - 1)
            .map(|_| pet.step(&scene, Mind::Free))
            .collect();
        assert!(views.iter().all(|v| v.act == "knock" && v.x == 400));
        assert_eq!(views[5].mood, Some("excited"));
        assert_eq!(views.last().unwrap().mood, Some("confused"));
        assert_ne!(pet.step(&scene, Mind::Free).act, "knock");
    }

    #[test]
    fn under_load_it_sweats_slows_down_pants_and_wipes_its_brow() {
        let scene = screen(vec![]);
        let mut pet = standing(&scene, 400.0, 5);
        pet.set_strain(Strain::Hot);
        let view = pet.step(&scene, Mind::Free);
        assert_eq!(view.strain, Some("hot"));
        // Slower on its feet.
        pet.act = Act::Walk;
        pet.facing = 1.0;
        pet.left = 10 * STEPS_PER_SECOND;
        let from = pet.x;
        run(&mut pet, &scene, Mind::Free, STEPS_PER_SECOND);
        let hot_pace = pet.x - from;
        assert!((hot_pace - WALK_SPEED * HOT_PACE).abs() < 1.0, "{hot_pace}");
        // Close to full: it sits down at once and pants.
        pet.set_strain(Strain::Extreme);
        let view = pet.step(&scene, Mind::Free);
        assert_eq!((view.act, view.strain), ("sit", Some("extreme")));
        // For the rest of the bout (at least 15 s in all).
        for _ in 0..(10 * STEPS_PER_SECOND) {
            let view = pet.step(&scene, Mind::Free);
            assert!(matches!(view.act, "sit"), "{}", view.act);
        }
        // The load goes: a wipe of the brow, then nothing shows.
        pet.set_strain(Strain::Calm);
        let view = pet.step(&scene, Mind::Free);
        assert_eq!((view.act, view.strain), ("phew", Some("relief")));
        let view = run(&mut pet, &scene, Mind::Free, PHEW_STEPS + 1);
        assert_eq!(view.strain, None);
    }

    #[test]
    fn under_a_lasting_load_it_sweats_in_bouts_with_pauses_between() {
        let scene = screen(vec![]);
        for level in 1..=5 {
            let mut pet = standing(&scene, 400.0, 11);
            pet.set_liveliness(Liveliness::new(level));
            pet.set_strain(Strain::Hot);
            // Ten minutes of load: lengths of the runs with and without sweat.
            let mut runs: Vec<(bool, u32)> = Vec::new();
            for _ in 0..(10 * 60 * STEPS_PER_SECOND) {
                pet.step(&scene, Mind::Free);
                // Shown whenever it is on its feet (not while it climbs).
                let sweating = pet.felt_strain() == Strain::Hot;
                match runs.last_mut() {
                    Some((was, steps)) if *was == sweating => *steps += 1,
                    _ => runs.push((sweating, 1)),
                }
            }
            assert!(runs[0].0, "it starts sweating at once");
            let seconds = |steps: u32| steps / STEPS_PER_SECOND;
            let (bouts, pauses): (Vec<_>, Vec<_>) = runs[..runs.len() - 1]
                .iter()
                .partition(|(sweating, _)| *sweating);
            assert!(bouts.len() >= 3, "level {level}: {runs:?}");
            for (_, steps) in &bouts {
                assert!((14..=25).contains(&seconds(*steps)), "{runs:?}");
            }
            let (low, high) = Liveliness::new(level).pick(SWEAT_PAUSE_SECONDS);
            for (_, steps) in &pauses {
                assert!((low..=high + 1).contains(&seconds(*steps)), "{runs:?}");
            }
        }
        // Once the load is gone and back, the next time starts with a bout.
        let mut pet = standing(&scene, 400.0, 11);
        pet.set_strain(Strain::Hot);
        run(&mut pet, &scene, Mind::Free, 40 * STEPS_PER_SECOND);
        pet.set_strain(Strain::Calm);
        run(&mut pet, &scene, Mind::Free, 5 * STEPS_PER_SECOND);
        pet.set_strain(Strain::Hot);
        let view = run(&mut pet, &scene, Mind::Free, 2);
        assert_eq!(view.strain, Some("hot"));
    }

    #[test]
    fn the_load_shows_only_with_sweating_on_and_never_in_do_not_disturb() {
        let scene = screen(vec![]);
        let mut pet = standing(&scene, 400.0, 5);
        pet.set_strain(Strain::Hot);
        pet.set_quiet(true);
        assert_eq!(pet.step(&scene, Mind::Free).strain, None);
        pet.set_quiet(false);
        pet.set_extras(Extras {
            sweat: false,
            ..Extras::default()
        });
        assert_eq!(pet.step(&scene, Mind::Free).strain, None);
        // Asked to show it, it does, hot and then panting, and wipes its
        // brow at the end.
        let mut pet = standing(&scene, 400.0, 5);
        pet.perform("sweat");
        let views: Vec<PetView> = (0..DEMO_STEPS + 2)
            .map(|_| pet.step(&scene, Mind::Free))
            .collect();
        assert_eq!(views[2].strain, Some("hot"));
        assert!(views
            .iter()
            .any(|v| v.strain == Some("extreme") && v.act == "sit"));
        assert_eq!(views.last().unwrap().act, "phew");
    }

    #[test]
    fn it_can_be_carried_and_dropped() {
        let scene = screen(vec![]);
        let mut pet = Pet::new(&scene, 3);
        let start = run(&mut pet, &scene, Mind::Free, 3 * STEPS_PER_SECOND);
        let (gx, gy) = (f64::from(start.x), f64::from(start.y) - 50.0);
        pet.grab(gx, gy);
        pet.carry(gx + 300.0, gy - 400.0);
        let held = pet.step(&scene, Mind::Free);
        assert_eq!(
            (held.x, held.y, held.act),
            (start.x + 300, start.y - 400, "held")
        );
        assert_eq!(held.mood, Some("excited"));
        pet.drop_down();
        let falling = pet.step(&scene, Mind::Free);
        assert_eq!((falling.act, falling.mood), ("fall", Some("surprised")));
        let landed = run(&mut pet, &scene, Mind::Free, 3 * STEPS_PER_SECOND);
        assert_eq!(landed.mood, None);
    }

    /// The share of `minutes` the pet spends doing tricks, and how many it
    /// started, with the given music and video.
    fn tricks_over(seed: u64, music: bool, video: bool, minutes: u32) -> (f64, u32) {
        let scene = screen(vec![window(1, 300.0, 600.0, 800.0, 400.0)]);
        let mut pet = Pet::new(&scene, seed);
        run(&mut pet, &scene, Mind::Free, 3 * STEPS_PER_SECOND);
        pet.set_media(music, video);
        let steps = minutes * 60 * STEPS_PER_SECOND;
        let (mut busy, mut started, mut was) = (0u32, 0u32, false);
        for _ in 0..steps {
            let view = pet.step(&scene, Mind::Free);
            let now = view.trick.is_some();
            busy += u32::from(now);
            started += u32::from(now && !was);
            was = now;
        }
        (f64::from(busy) / f64::from(steps), started)
    }

    #[test]
    fn it_dances_now_and_then_to_music_but_not_all_the_time() {
        for seed in [3, 11, 42, 97] {
            let (quiet, _) = tricks_over(seed, false, false, 20);
            let (music, dances) = tricks_over(seed, true, false, 20);
            assert!(quiet < 0.02, "seed {seed}: {quiet} without music");
            assert!(
                (0.08..0.4).contains(&music),
                "seed {seed}: dancing {music} of the time"
            );
            // Roughly one dance every half minute to a minute and a half.
            assert!((12..=45).contains(&dances), "seed {seed}: {dances} dances");
        }
    }

    #[test]
    fn it_starts_dancing_right_after_the_music_starts_even_mid_nap() {
        for level in 1..=5 {
            let scene = screen(vec![]);
            let mut pet = Pet::new(&scene, 21);
            pet.set_liveliness(Liveliness::new(level));
            run(&mut pet, &scene, Mind::Free, 3 * STEPS_PER_SECOND);
            // A long sit that would otherwise last half a minute.
            pet.act = Act::Sit;
            pet.left = 30 * STEPS_PER_SECOND;
            pet.set_media(true, false);
            let mut first = None;
            for step in 0..3 * STEPS_PER_SECOND {
                if pet.step(&scene, Mind::Free).trick.is_some() {
                    first = Some(step);
                    break;
                }
            }
            assert!(first.is_some(), "level {level}: no dance within 3 s");
        }
    }

    #[test]
    fn the_dance_stops_with_the_music_and_a_video_calms_it() {
        let scene = screen(vec![]);
        let mut pet = Pet::new(&scene, 5);
        run(&mut pet, &scene, Mind::Free, 3 * STEPS_PER_SECOND);
        pet.set_media(true, false);
        pet.groove_rest = 0;
        pet.left = 1;
        let mut danced = false;
        for _ in 0..60 * STEPS_PER_SECOND {
            if pet.step(&scene, Mind::Free).trick.is_some() {
                danced = true;
                break;
            }
        }
        assert!(danced && pet.grooving);
        pet.set_media(false, false);
        let view = pet.step(&scene, Mind::Free);
        assert_eq!((view.trick, view.act), (None, "stand"));
        assert!(!pet.grooving);

        // A trick asked for by the bot is not cut short by music stopping.
        pet.set_media(true, false);
        pet.perform("spin");
        pet.set_media(false, false);
        assert_eq!(pet.step(&scene, Mind::Free).trick, Some("spin"));

        // Watching a video: no tricks, mostly sitting.
        let (watching, _) = tricks_over(8, true, true, 10);
        assert_eq!(watching, 0.0);
        let mut pet = Pet::new(&scene, 8);
        pet.set_liveliness(Liveliness::new(5));
        pet.set_media(false, true);
        let (mut sat, steps) = (0, 10 * 60 * STEPS_PER_SECOND);
        for _ in 0..steps {
            sat += u32::from(pet.step(&scene, Mind::Free).act == "sit");
        }
        assert!(sat * 2 > steps, "sat {sat} of {steps} steps");
    }

    #[test]
    fn it_sways_between_dances_and_munches_now_and_then_at_a_film() {
        let scene = screen(vec![]);
        let steps = 10 * 60 * STEPS_PER_SECOND;
        let mut pet = Pet::new(&scene, 8);
        run(&mut pet, &scene, Mind::Free, 3 * STEPS_PER_SECOND);
        assert_eq!(pet.view().media, None);
        pet.set_media(true, false);
        let mut swayed = 0;
        for _ in 0..steps {
            let view = pet.step(&scene, Mind::Free);
            if view.media.is_some() {
                assert_eq!((view.media, view.media_moves), (Some("music"), true));
                assert!(matches!(view.act, "sit" | "stand"), "{}", view.act);
                assert_eq!(view.trick, None);
                swayed += 1;
            }
        }
        assert!((steps / 10..steps * 2 / 3).contains(&swayed), "{swayed}");
        pet.set_media(false, false);
        assert_eq!(pet.view().media, None);

        // A film keeps it up, though nobody talks to the bot, and it moves
        // only a part of the time.
        pet.set_media(false, true);
        let (mut watched, mut munched) = (0, 0);
        for _ in 0..steps {
            let view = pet.step(&scene, Mind::Sleepy);
            assert_ne!(view.act, "sleep");
            watched += u32::from(view.media == Some("video"));
            munched += u32::from(view.media_moves);
        }
        assert!(watched * 2 > steps, "{watched}");
        assert!(munched * 2 < watched && munched * 6 > watched, "{munched}");
    }

    #[test]
    fn a_restless_character_wanders_off_during_a_film() {
        let scene = screen(vec![]);
        let sat = |restless: bool| {
            let mut pet = Pet::new(&scene, 8);
            pet.repertoire.restless = restless;
            pet.set_media(false, true);
            (0..20 * 60 * STEPS_PER_SECOND)
                .filter(|_| pet.step(&scene, Mind::Free).act == "sit")
                .count()
        };
        assert!(sat(true) * 5 < sat(false) * 4);
    }

    #[test]
    fn it_dances_to_the_end_and_not_in_the_air() {
        let scene = screen(vec![]);
        let mut pet = Pet::new(&scene, 3);
        pet.perform("dance");
        assert_eq!(pet.step(&scene, Mind::Free).act, "fall");
        run(&mut pet, &scene, Mind::Free, 3 * STEPS_PER_SECOND);
        pet.perform("dance");
        let dancing = run(&mut pet, &scene, Mind::Attending, 7 * STEPS_PER_SECOND);
        assert_eq!(
            (dancing.act, dancing.trick, dancing.mood),
            ("perform", Some("dance"), Some("happy"))
        );
        let done = run(&mut pet, &scene, Mind::Attending, STEPS_PER_SECOND + 1);
        assert_eq!((done.act, done.trick), ("attend", None));
    }

    #[test]
    fn it_hides_while_a_window_is_full_screen_and_sleeps_when_sleepy() {
        let mut scene = screen(vec![]);
        let mut pet = Pet::new(&scene, 3);
        run(&mut pet, &scene, Mind::Free, 3 * STEPS_PER_SECOND);
        scene.fullscreen = true;
        assert!(pet.step(&scene, Mind::Free).hidden);
        scene.fullscreen = false;
        let view = pet.step(&scene, Mind::Sleepy);
        assert!(!view.hidden);
        assert_eq!(view.act, "sleep");
    }

    /// A pet standing on the floor at `x`, facing right.
    fn standing(scene: &Scene, x: f64, seed: u64) -> Pet {
        let mut pet = Pet::new(scene, seed);
        run(&mut pet, scene, Mind::Attending, 2 * STEPS_PER_SECOND);
        pet.x = x;
        pet.facing = 1.0;
        pet.act = Act::Stand;
        pet.left = 10 * STEPS_PER_SECOND;
        pet
    }

    #[test]
    fn at_every_size_the_swing_ends_sliding_down_the_side() {
        let scene = screen(vec![]);
        for size in PetSize::ALL {
            let mut pet = Pet::new(&scene, 7);
            pet.set_scale(size.scale());
            pet.resize(Size::ROBOT.scaled(size.scale()));
            run(&mut pet, &scene, Mind::Attending, 3 * STEPS_PER_SECOND);
            pet.x = 1500.0;
            pet.act = Act::Stand;
            pet.left = 10 * STEPS_PER_SECOND;
            pet.perform("swing");
            let wall = (Size::ROBOT.width * size.scale() / 2.0).round() as i32;
            let mut acts = Vec::new();
            for _ in 0..30 * STEPS_PER_SECOND {
                let view = pet.step(&scene, Mind::Attending);
                if acts.last() != Some(&view.act) {
                    acts.push(view.act);
                }
                if view.act == "slide" {
                    assert_eq!(view.x, wall, "{size:?}");
                }
                if view.act == "land" || view.act == "attend" {
                    break;
                }
            }
            assert_eq!(
                acts,
                ["shoot", "reel", "swing", "splat", "slide", "land"],
                "{size:?}"
            );
            assert_eq!(pet.view().y, 1080, "{size:?}");
        }
    }

    #[test]
    fn it_swings_across_on_a_rope_and_bumps_into_the_far_side() {
        let scene = screen(vec![window(1, 700.0, 500.0, 600.0, 400.0)]);
        // Nearer the right: it swings to the left, where there is more room.
        let mut pet = standing(&scene, 1500.0, 7);
        pet.perform("swing");
        let mut acts = Vec::new();
        let mut lowest = 0;
        let mut stage = None;
        for _ in 0..30 * STEPS_PER_SECOND {
            let view = pet.step(&scene, Mind::Free);
            if acts.last() != Some(&view.act) {
                acts.push(view.act);
            }
            if view.act == "swing" {
                lowest = lowest.max(view.y);
                let rope = view.rope.expect("a line while swinging");
                assert_eq!(rope.anchor_y, 0);
                assert!(view.tilt.abs() < 60.0, "{}", view.tilt);
            }
            if let Some(area) = view.stage {
                stage.get_or_insert(area);
                assert_eq!(Some(area), stage, "the stage stays put");
                let pet_area = view.area();
                assert!(pet_area.x >= area.x - 1.0 && pet_area.right() <= area.right() + 1.0);
                assert!(f64::from(view.y) <= area.bottom() + 1.0);
            }
            if view.act == "splat" || view.act == "slide" {
                assert_eq!(view.x, 38, "against the left side");
                assert_eq!(view.mood, Some("confused"));
                assert!(view.rope.is_none());
            }
            if view.act == "slide" {
                // The window stays as it was for the swing until it is down.
                assert_eq!(view.stage, stage, "the stage stays put");
            }
            if acts.len() > 5 && view.act != "slide" {
                break;
            }
        }
        // It slides down the side, as after a hard throw, and is dazed.
        assert_eq!(
            &acts[..6],
            ["shoot", "reel", "swing", "splat", "slide", "land"]
        );
        let down = pet.view();
        assert_eq!(
            (down.y, down.facing, down.mood),
            (1080, "right", Some("confused"))
        );
        assert!(lowest <= 1080 - SWING_CLEARANCE as i32 + 1, "{lowest}");
        // Back on the floor and back to its small self.
        let view = run(&mut pet, &scene, Mind::Free, 3 * STEPS_PER_SECOND);
        assert!(view.stage.is_none() && view.rope.is_none());
    }

    #[test]
    fn without_room_for_the_rope_it_bounces() {
        let scene = Scene {
            width: 300.0,
            ..screen(vec![])
        };
        let mut pet = standing(&scene, 150.0, 7);
        pet.perform("swing");
        let view = pet.step(&scene, Mind::Free);
        assert_eq!(view.act, "perform");
        assert_eq!(view.trick, Some("bounce"));
    }

    #[test]
    fn picking_it_up_ends_the_rope_stunt() {
        let scene = screen(vec![]);
        let mut pet = standing(&scene, 300.0, 7);
        pet.perform("swing");
        let view = run(&mut pet, &scene, Mind::Free, 2 * STEPS_PER_SECOND);
        assert!(view.rope.is_some());
        pet.grab(400.0, 400.0);
        let view = pet.step(&scene, Mind::Free);
        assert_eq!(view.act, "held");
        assert!(view.rope.is_none() && view.stage.is_none());
    }

    #[test]
    fn a_lively_pet_does_the_rope_stunt_on_its_own() {
        let scene = screen(vec![]);
        // One of several stunts it picks from, so not every pet gets to it.
        let roped = (11..=14).any(|seed| {
            let mut pet = standing(&scene, 300.0, seed);
            pet.set_liveliness(Liveliness::new(Liveliness::LIVELIEST));
            (0..20 * 60 * STEPS_PER_SECOND).any(|_| pet.step(&scene, Mind::Free).act == "shoot")
        });
        assert!(roped);
        let mut calm = standing(&scene, 300.0, 11);
        calm.set_liveliness(Liveliness::new(Liveliness::CALMEST));
        assert!(
            !(0..20 * 60 * STEPS_PER_SECOND).any(|_| calm.step(&scene, Mind::Free).act == "shoot")
        );
    }

    #[test]
    fn a_big_drop_sometimes_ends_in_a_ta_da() {
        let scene = screen(vec![]);
        let tadas = (1..40)
            .filter(|&seed| {
                let mut pet = standing(&scene, 500.0, seed);
                pet.grab(500.0, 1080.0);
                pet.carry(500.0, 200.0);
                pet.drop_down();
                (0..3 * STEPS_PER_SECOND).any(|_| pet.step(&scene, Mind::Free).act == "tada")
            })
            .count();
        assert!(tadas > 0 && tadas < 39, "{tadas}");
        // A short hop down never does.
        let mut pet = standing(&scene, 500.0, 1);
        pet.grab(500.0, 1080.0);
        pet.carry(500.0, 1000.0);
        pet.drop_down();
        assert!(!(0..3 * STEPS_PER_SECOND).any(|_| pet.step(&scene, Mind::Free).act == "tada"));
    }

    #[test]
    fn a_fast_ride_on_a_window_is_exciting() {
        let mut scene = screen(vec![window(1, 600.0, 500.0, 600.0, 400.0)]);
        let mut pet = Pet::new(&scene, 3);
        pet.x = 900.0;
        let view = run(&mut pet, &scene, Mind::Attending, 2 * STEPS_PER_SECOND);
        assert_eq!(view.y, 500);
        pet.act = Act::Stand;
        pet.left = 10 * STEPS_PER_SECOND;
        scene.windows[0].rect.x += 20.0;
        assert_eq!(
            pet.step(&scene, Mind::Free).mood,
            None,
            "a slow move is no ride"
        );
        scene.windows[0].rect.x += 150.0;
        assert_eq!(pet.step(&scene, Mind::Free).mood, Some("excited"));
        let view = run(&mut pet, &scene, Mind::Free, 2 * STEPS_PER_SECOND);
        assert_eq!(view.mood, None, "and it calms down again");
    }

    #[test]
    fn it_runs_laps_on_an_empty_desktop_it_can_see() {
        let scene = screen(vec![]);
        let mut pet = standing(&scene, 500.0, 5);
        let ran = (0..5 * 60 * STEPS_PER_SECOND).any(|_| pet.step(&scene, Mind::Free).act == "run");
        assert!(ran);
        let blind = Scene {
            sees_windows: false,
            ..screen(vec![])
        };
        let mut pet = standing(&blind, 500.0, 5);
        assert!(!(0..5 * 60 * STEPS_PER_SECOND).any(|_| pet.step(&blind, Mind::Free).act == "run"));
    }

    #[test]
    fn with_stunts_off_it_never_swings() {
        let scene = screen(vec![]);
        let off = Extras {
            stunts: false,
            ..Extras::default()
        };
        let mut asked = standing(&scene, 300.0, 7);
        asked.set_extras(off);
        asked.perform("swing");
        let view = asked.step(&scene, Mind::Free);
        assert_eq!(view.trick, Some("bounce"));

        let mut pet = standing(&scene, 300.0, 11);
        pet.set_liveliness(Liveliness::new(Liveliness::LIVELIEST));
        pet.set_extras(off);
        assert!(
            !(0..20 * 60 * STEPS_PER_SECOND).any(|_| pet.step(&scene, Mind::Free).act == "shoot")
        );

        // Turned off mid-swing, it lets go.
        let mut pet = standing(&scene, 300.0, 7);
        pet.perform("swing");
        let view = run(&mut pet, &scene, Mind::Free, 2 * STEPS_PER_SECOND);
        assert!(view.rope.is_some());
        pet.set_extras(off);
        let view = pet.step(&scene, Mind::Free);
        assert!(view.rope.is_none() && view.stage.is_none());
    }

    #[test]
    fn with_surprises_off_it_only_walks_climbs_and_rests() {
        let scene = screen(vec![]);
        // Big stunts off too: the cannon ends in a ta-da of its own.
        let off = Extras {
            surprises: false,
            stunts: false,
            ..Extras::default()
        };
        let mut pet = standing(&scene, 500.0, 5);
        pet.set_liveliness(Liveliness::new(Liveliness::LIVELIEST));
        pet.set_extras(off);
        for _ in 0..10 * 60 * STEPS_PER_SECOND {
            let view = pet.step(&scene, Mind::Free);
            assert!(
                !matches!(view.act, "run" | "tada" | "perform"),
                "{}",
                view.act
            );
        }
        for seed in 1..20 {
            let mut pet = standing(&scene, 500.0, seed);
            pet.set_extras(off);
            pet.grab(500.0, 1080.0);
            pet.carry(500.0, 200.0);
            pet.drop_down();
            assert!(!(0..3 * STEPS_PER_SECOND).any(|_| pet.step(&scene, Mind::Free).act == "tada"));
        }
        let mut scene = screen(vec![window(1, 600.0, 500.0, 600.0, 400.0)]);
        let mut pet = Pet::new(&scene, 3);
        pet.x = 900.0;
        run(&mut pet, &scene, Mind::Attending, 2 * STEPS_PER_SECOND);
        pet.set_extras(off);
        pet.act = Act::Stand;
        pet.left = 10 * STEPS_PER_SECOND;
        scene.windows[0].rect.x += 150.0;
        assert_eq!(pet.step(&scene, Mind::Free).mood, None);
    }

    fn kicker() -> Repertoire {
        use crate::moves::{Signature, Traits};
        Repertoire {
            restless: false,
            moves: vec![Signature {
                name: "kick".into(),
                seconds: 1.0,
                idle: true,
                moods: vec![Mood::Happy],
                props: false,
            }],
            traits: Traits {
                walk_speed: 0.5,
                show_off: 1.0,
            },
            wake_seconds: 0.0,
            kit_seconds: 0.0,
        }
    }

    /// A character with props: one idle scene, and a sleep scene that
    /// takes three seconds to come out of.
    fn locker_owner() -> Repertoire {
        use crate::moves::{Signature, Traits};
        Repertoire {
            restless: false,
            kit_seconds: 0.0,
            moves: vec![Signature {
                name: "hide-and-seek".into(),
                seconds: 2.0,
                idle: true,
                moods: Vec::new(),
                props: true,
            }],
            traits: Traits::default(),
            wake_seconds: 3.0,
        }
    }

    #[test]
    fn scenes_with_props_wait_for_a_free_desktop() {
        let scene = screen(vec![]);
        let played = |seed: u64, away: bool| {
            let mut pet = Pet::new(&scene, seed);
            pet.set_repertoire(locker_owner());
            pet.set_liveliness(Liveliness::new(Liveliness::LIVELIEST));
            pet.set_desktop(Some(away), false);
            let mut seen = 0;
            for _ in 0..(20 * 60 * STEPS_PER_SECOND) {
                if pet.step(&scene, Mind::Free).signature.is_some() {
                    seen += 1;
                }
            }
            seen
        };
        let mut away = Vec::new();
        for seed in 11..=16 {
            assert_eq!(
                played(seed, false),
                0,
                "not while the user is at the computer"
            );
            away.push(played(seed, true));
        }
        // Chance may leave it out of one stretch, not of most of them.
        let some = away.iter().filter(|seen| **seen > 0).count();
        assert!(some >= 4, "now and then while they are away: {away:?}");
        // Asked for, it plays whatever the desktop is doing.
        let mut pet = Pet::new(&scene, 11);
        pet.set_repertoire(locker_owner());
        pet.set_desktop(Some(false), false);
        run(&mut pet, &scene, Mind::Free, 3 * STEPS_PER_SECOND);
        assert!(pet.perform_move("hide-and-seek"));
    }

    #[test]
    fn it_stays_put_while_it_comes_out_of_its_sleep_scene() {
        let scene = screen(vec![]);
        let mut pet = Pet::new(&scene, 5);
        pet.set_repertoire(locker_owner());
        pet.set_liveliness(Liveliness::new(Liveliness::LIVELIEST));
        pet.set_quiet(true);
        assert_eq!(
            run(&mut pet, &scene, Mind::Sleepy, 4 * STEPS_PER_SECOND).act,
            "sleep"
        );
        pet.set_quiet(false);
        let woke = pet.step(&scene, Mind::Free);
        assert_eq!(woke.act, "stand");
        for _ in 0..(3 * STEPS_PER_SECOND) {
            let view = pet.step(&scene, Mind::Free);
            assert_eq!((view.act, view.x), ("stand", woke.x), "still coming out");
        }
    }

    #[test]
    fn it_does_its_own_moves_when_asked() {
        let scene = screen(vec![]);
        let mut pet = Pet::new(&scene, 3);
        pet.set_repertoire(kicker());
        assert!(!pet.perform_move("kick"), "not while falling");
        run(&mut pet, &scene, Mind::Attending, 3 * STEPS_PER_SECOND);
        assert!(!pet.perform_move("flurry"), "only moves it has");
        assert!(pet.perform_move("kick"));
        let kicking = pet.step(&scene, Mind::Attending);
        assert_eq!(kicking.act, "perform");
        assert_eq!(kicking.trick, Some("move"));
        assert_eq!(kicking.signature.as_deref(), Some("kick"));
        let take = kicking.take;
        let done = run(&mut pet, &scene, Mind::Attending, 2 * STEPS_PER_SECOND);
        assert_eq!((done.act, done.signature), ("attend", None));
        pet.perform_move("kick");
        assert_eq!(pet.view().take, take + 1, "a second kick is a new take");
        pet.perform("spin");
        assert_eq!(pet.view().signature, None);
    }

    #[test]
    fn a_mood_starts_a_move_now_and_then() {
        let scene = screen(vec![]);
        let mut pet = Pet::new(&scene, 3);
        pet.set_repertoire(kicker());
        run(&mut pet, &scene, Mind::Attending, 3 * STEPS_PER_SECOND);
        pet.mood_changed(Mood::Sad);
        assert_eq!(pet.view().act, "attend");
        pet.mood_changed(Mood::Happy);
        assert_eq!(pet.view().signature.as_deref(), Some("kick"));
        run(&mut pet, &scene, Mind::Attending, 2 * STEPS_PER_SECOND);
        pet.mood_changed(Mood::Happy);
        assert_eq!(pet.view().act, "attend", "not again so soon");
        run(&mut pet, &scene, Mind::Attending, MOOD_MOVE_EVERY);
        pet.mood_changed(Mood::Happy);
        assert_eq!(pet.view().act, "perform");

        let mut quiet = Pet::new(&scene, 3);
        quiet.set_repertoire(kicker());
        quiet.set_extras(Extras {
            surprises: false,
            stunts: true,
            visitors: true,
            sweat: true,
        });
        run(&mut quiet, &scene, Mind::Attending, 3 * STEPS_PER_SECOND);
        quiet.mood_changed(Mood::Happy);
        assert_eq!(quiet.view().act, "attend", "surprises are off");
    }

    #[test]
    fn a_slow_character_walks_slowly_and_shows_off_on_its_own() {
        let scene = screen(vec![]);
        let mut usual = Pet::new(&scene, 5);
        let mut slow = Pet::new(&scene, 5);
        slow.set_repertoire(kicker());
        for pet in [&mut usual, &mut slow] {
            run(pet, &scene, Mind::Attending, 3 * STEPS_PER_SECOND);
            pet.act = Act::Walk;
            pet.left = 10 * STEPS_PER_SECOND;
        }
        let start = (usual.x, slow.x);
        run(&mut usual, &scene, Mind::Free, STEPS_PER_SECOND);
        run(&mut slow, &scene, Mind::Free, STEPS_PER_SECOND);
        let went = ((usual.x - start.0).abs(), (slow.x - start.1).abs());
        assert!((went.1 * 2.0 - went.0).abs() < 1.0, "{went:?}");

        let mut lively = Pet::new(&scene, 11);
        lively.set_repertoire(kicker());
        lively.set_liveliness(Liveliness::new(5));
        let mut kicks = 0;
        for _ in 0..(20 * 60 * STEPS_PER_SECOND) {
            let view = lively.step(&scene, Mind::Free);
            if view.signature.is_some() {
                kicks += 1;
            }
        }
        assert!(kicks > 0, "a lively pet kicks on its own");
    }

    #[test]
    fn a_bigger_pet_walks_as_much_faster_and_falls_as_fast() {
        let scene = screen(vec![]);
        let mut usual = Pet::new(&scene, 5);
        let mut large = Pet::new(&scene, 5);
        large.set_scale(PetSize::Large.scale());
        large.resize(Size::ROBOT.scaled(PetSize::Large.scale()));
        for pet in [&mut usual, &mut large] {
            run(pet, &scene, Mind::Attending, 3 * STEPS_PER_SECOND);
            pet.act = Act::Walk;
            pet.left = 10 * STEPS_PER_SECOND;
        }
        let start = (usual.x, large.x);
        run(&mut usual, &scene, Mind::Free, STEPS_PER_SECOND);
        run(&mut large, &scene, Mind::Free, STEPS_PER_SECOND);
        let went = ((usual.x - start.0).abs(), (large.x - start.1).abs());
        assert!((went.1 - went.0 * 1.5).abs() < 1.0, "{went:?}");

        // Dropped from the same height, both land at the same moment.
        let landing = |pet: &mut Pet| {
            pet.start_falling();
            pet.y = 200.0;
            (1..200).find(|_| pet.step(&scene, Mind::Attending).act != "fall")
        };
        assert_eq!(landing(&mut usual), landing(&mut large));

        let mut odd = Pet::new(&scene, 5);
        odd.set_scale(f64::NAN);
        assert_eq!(odd.scale, 1.0);
    }

    /// A pet picked up off the floor and carried to this point.
    fn carried_to(scene: &Scene, seed: u64, x: f64, y: f64) -> Pet {
        let mut pet = Pet::new(scene, seed);
        run(&mut pet, scene, Mind::Free, 3 * STEPS_PER_SECOND);
        let view = pet.view();
        pet.grab(f64::from(view.x), f64::from(view.y) - 40.0);
        pet.carry(x, y);
        pet
    }

    /// Steps until the pet stands again; every view on the way.
    fn until_down(pet: &mut Pet, scene: &Scene) -> Vec<PetView> {
        let mut views = Vec::new();
        for _ in 0..(20 * STEPS_PER_SECOND) {
            let view = pet.step(scene, Mind::Free);
            let done = view.act == "land" || view.act == "tada";
            views.push(view);
            if done {
                break;
            }
        }
        views
    }

    #[test]
    fn flicked_away_it_hides_at_that_side_until_called() {
        let scene = screen(vec![window(1, 300.0, 700.0, 400.0, 300.0)]);
        let half = (Size::ROBOT.width / 2.0).round() as i32;
        for (seed, side, wall) in [(1, Side::Right, 1920 - half), (2, Side::Left, half)] {
            let mut pet = carried_to(&scene, seed, 960.0, 500.0);
            assert!(pet.flick(side));
            assert_eq!(pet.parked(), Some(Parked::Edge(side)));
            let views: Vec<PetView> = (0..10 * STEPS_PER_SECOND)
                .map(|_| pet.step(&scene, Mind::Free))
                .collect();
            // No splat against the side: it is a flick, not a throw.
            assert!(views.iter().all(|v| v.act != "splat" && v.act != "climb"));
            let hidden = views.last().unwrap();
            assert_eq!((hidden.act, hidden.x, hidden.y), ("hide", wall, 1080));
            assert_eq!(hidden.parked, Some(side.as_str()));
            // Nothing it usually does gets it out: not sleepiness, not tricks.
            pet.perform("dance");
            assert_eq!(run(&mut pet, &scene, Mind::Sleepy, 60).act, "hide");
            // Called (the chat opens, or the bot listens): it comes out.
            let out = run(&mut pet, &scene, Mind::Attending, 2);
            assert_eq!((out.act, out.parked), ("attend", None));
        }
    }

    #[test]
    fn tucked_into_a_corner_it_sleeps_there_until_pulled_out() {
        let scene = screen(vec![]);
        let mut pet = carried_to(&scene, 4, 1880.0, 1070.0);
        assert!(pet.tuck(Side::Right));
        let curled = run(&mut pet, &scene, Mind::Free, 20 * STEPS_PER_SECOND);
        assert_eq!((curled.act, curled.parked), ("sleep", Some("corner")));
        assert!(curled.x > 1800);
        pet.grab(1880.0, 1000.0);
        assert_eq!(pet.parked(), None);
        // Turning do-not-disturb off elsewhere brings it out too.
        let mut pet = carried_to(&scene, 4, 40.0, 1070.0);
        pet.set_quiet(true);
        pet.tuck(Side::Left);
        run(&mut pet, &scene, Mind::Free, STEPS_PER_SECOND);
        pet.set_quiet(false);
        assert_eq!(pet.parked(), None);
        // Only a carried pet can be flicked or tucked.
        assert!(!pet.tuck(Side::Left) && !pet.flick(Side::Left));
    }

    #[test]
    fn touch_reactions_show_for_a_moment() {
        let scene = screen(vec![]);
        let mut pet = Pet::new(&scene, 5);
        run(&mut pet, &scene, Mind::Free, 3 * STEPS_PER_SECOND);
        assert!(pet.stroked());
        let view = pet.step(&scene, Mind::Free);
        assert_eq!((view.touch, view.mood), (Some("purr"), Some("happy")));
        let later = run(&mut pet, &scene, Mind::Free, 3 * STEPS_PER_SECOND);
        assert_eq!(later.touch, None);
        // Shaken to stop: a flinch, and it does not land dizzy.
        pet.grab(500.0, 600.0);
        pet.shaken();
        pet.hushed();
        assert_eq!(pet.step(&scene, Mind::Free).touch, Some("hush"));
        pet.drop_down();
        let down = until_down(&mut pet, &scene);
        assert!(down
            .iter()
            .all(|v| v.act != "dizzy" && v.mood != Some("dizzy")));
        // In the air it has other worries than being stroked.
        pet.grab(500.0, 600.0);
        assert!(!pet.stroked());
    }

    #[test]
    fn let_go_high_up_it_sometimes_floats_down_on_a_parachute() {
        let scene = screen(vec![]);
        let (mut floated, mut dropped) = (0, 0);
        for seed in 1..=60 {
            let mut pet = carried_to(&scene, seed, 900.0, 150.0);
            pet.drop_down();
            let views = until_down(&mut pet, &scene);
            assert_eq!(views.last().unwrap().y, 1080, "it lands on the floor");
            if views.iter().any(|v| v.act == "parachute") {
                floated += 1;
                // Slowly: a fall from here takes about a second.
                assert!(
                    views.len() > 5 * STEPS_PER_SECOND as usize,
                    "{}",
                    views.len()
                );
                let open = views
                    .iter()
                    .filter(|v| v.chute.is_some_and(|c| c.open >= 1.0));
                let sways: Vec<f32> = open.map(|v| v.tilt).collect();
                assert!(sways.iter().any(|t| *t > 5.0) && sways.iter().any(|t| *t < -5.0));
                let canopy = views.iter().find_map(|v| v.chute).unwrap();
                assert!(canopy.y < views[0].y, "the canopy is above the pet");
                assert!(views.last().unwrap().chute.is_none());
            } else {
                dropped += 1;
            }
        }
        // Sometimes, not always.
        assert!(
            floated > 5 && dropped > 5,
            "{floated} floated, {dropped} dropped"
        );
    }

    #[test]
    fn let_go_low_or_with_surprises_off_it_just_drops() {
        let scene = screen(vec![]);
        for seed in 1..=30 {
            let mut low = carried_to(&scene, seed, 900.0, 700.0);
            low.drop_down();
            assert!(until_down(&mut low, &scene)
                .iter()
                .all(|v| v.act != "parachute"));

            let mut plain = carried_to(&scene, seed, 900.0, 150.0);
            plain.set_extras(Extras {
                surprises: false,
                stunts: true,
                visitors: true,
                sweat: true,
            });
            plain.drop_down();
            assert!(until_down(&mut plain, &scene)
                .iter()
                .all(|v| v.act != "parachute"));
        }
    }

    #[test]
    fn off_its_feet_it_is_aloft_until_it_lands_and_a_chat_does_not_stop_the_float() {
        let scene = screen(vec![]);
        // Dropped or thrown, it is aloft all the way down and not once down.
        for seed in 1..=20 {
            let mut pet = carried_to(&scene, seed, 900.0, 150.0);
            pet.let_go(if seed % 2 == 0 { 600.0 } else { 0.0 }, 0.0);
            let views = until_down(&mut pet, &scene);
            let (landed, flight) = views.split_last().unwrap();
            assert!(
                flight.iter().all(|v| v.aloft),
                "{:?}",
                flight.iter().find(|v| !v.aloft)
            );
            assert!(!landed.aloft, "{}", landed.act);
        }
        // The chat asked for halfway down waits: the pet floats on to the
        // floor under its parachute, then stands to listen.
        let floating = (1..=60).find_map(|seed| {
            let mut pet = carried_to(&scene, seed, 900.0, 150.0);
            pet.drop_down();
            let view = run(&mut pet, &scene, Mind::Free, 2 * STEPS_PER_SECOND);
            (view.act == "parachute").then_some(pet)
        });
        let mut pet = floating.expect("a parachute in 60 tries");
        let mut acts = Vec::new();
        for _ in 0..(20 * STEPS_PER_SECOND) {
            let view = pet.step(&scene, Mind::Attending);
            acts.push(view.act);
            if !view.aloft {
                assert_eq!(view.y, 1080, "on the floor");
                break;
            }
        }
        assert!(
            acts[..acts.len() - 1].iter().all(|a| *a == "parachute"),
            "{acts:?}"
        );
        assert!(!run(&mut pet, &scene, Mind::Attending, STEPS_PER_SECOND).aloft);
    }

    #[test]
    fn a_parachute_lands_on_a_window_below() {
        let scene = screen(vec![window(1, 600.0, 700.0, 800.0, 300.0)]);
        let landed = (1..=60).find_map(|seed| {
            let mut pet = carried_to(&scene, seed, 900.0, 150.0);
            pet.drop_down();
            let views = until_down(&mut pet, &scene);
            views
                .iter()
                .any(|v| v.act == "parachute")
                .then(|| views.last().unwrap().y)
        });
        assert_eq!(landed, Some(700));
    }

    #[test]
    fn picking_it_up_folds_the_parachute() {
        let scene = screen(vec![]);
        for seed in 1..=60 {
            let mut pet = carried_to(&scene, seed, 900.0, 150.0);
            pet.drop_down();
            let view = run(&mut pet, &scene, Mind::Free, STEPS_PER_SECOND);
            if view.act == "parachute" {
                pet.grab(f64::from(view.x), f64::from(view.y) - 40.0);
                let held = pet.step(&scene, Mind::Free);
                assert_eq!(held.act, "held");
                assert!(held.chute.is_none());
                return;
            }
        }
        panic!("no parachute in 60 tries");
    }

    #[test]
    fn thrown_hard_at_the_side_it_smacks_into_it_and_comes_down_dazed() {
        let scene = screen(vec![]);
        let (mut slid, mut peeled) = (0, 0);
        for seed in 1..=20 {
            let mut pet = carried_to(&scene, seed, 1200.0, 600.0);
            pet.let_go(1800.0, -300.0);
            let views = until_down(&mut pet, &scene);
            let smack = views
                .iter()
                .position(|v| v.act == "splat")
                .expect("it smacks");
            assert!(views[..smack].iter().all(|v| v.act == "thrown"));
            let wall = 1920 - Size::ROBOT.width as i32 / 2;
            assert_eq!(views[smack].x, wall);
            assert_eq!(views[smack].facing, "right");
            assert_eq!(views[smack].mood, Some("confused"));
            if views.iter().any(|v| v.act == "slide") {
                slid += 1;
            } else {
                peeled += 1;
            }
            let down = views.last().unwrap();
            assert_eq!((down.act, down.y, down.facing), ("land", 1080, "left"));
            assert_eq!(down.mood, Some("confused"));
        }
        assert!(slid > 0 && peeled > 0, "{slid} slid, {peeled} peeled off");
    }

    #[test]
    fn thrown_gently_it_bounces_off_the_side() {
        let scene = screen(vec![]);
        let mut pet = carried_to(&scene, 3, 1700.0, 700.0);
        pet.let_go(400.0, -600.0);
        let views = until_down(&mut pet, &scene);
        assert!(views.iter().all(|v| v.act != "splat"));
        let wall = 1920 - Size::ROBOT.width as i32 / 2;
        let hit = views
            .iter()
            .position(|v| v.x == wall)
            .expect("it reaches the side");
        let down = views.last().unwrap();
        assert!(down.x < wall, "{}", down.x);
        assert_eq!((down.y, down.facing), (1080, "left"));
        assert!(hit < views.len() - 1);
    }

    #[test]
    fn thrown_up_it_bounces_off_the_top_and_stays_on_the_screen() {
        let scene = screen(vec![]);
        let mut pet = carried_to(&scene, 3, 900.0, 600.0);
        pet.let_go(0.0, -2600.0);
        for view in until_down(&mut pet, &scene) {
            assert!(f64::from(view.y) >= Size::ROBOT.height, "{}", view.y);
            assert_ne!(view.act, "parachute", "a throw is not a drop");
        }
    }

    #[test]
    fn with_stunts_off_letting_go_fast_just_drops() {
        let scene = screen(vec![]);
        let mut pet = carried_to(&scene, 3, 1200.0, 600.0);
        pet.set_extras(Extras {
            surprises: true,
            stunts: false,
            visitors: true,
            sweat: true,
        });
        pet.let_go(1800.0, 0.0);
        let views = until_down(&mut pet, &scene);
        assert!(views.iter().all(|v| v.act == "fall" || v.act == "land"));
        assert_eq!(views.last().unwrap().x, 1200);
    }

    #[test]
    fn however_it_is_let_go_it_stays_on_the_screen() {
        let scene = screen(vec![window(1, 300.0, 500.0, 700.0, 300.0)]);
        let speeds = [-1e9, -5000.0, -900.0, 0.0, 300.0, 2600.0, 1e9, f64::NAN];
        let places = [
            (0.0, 0.0),
            (1920.0, 1080.0),
            (-500.0, 2000.0),
            (960.0, 100.0),
        ];
        for (seed, &(x, y)) in (1..).zip(&places) {
            for &vx in &speeds {
                for &vy in &speeds {
                    let mut pet = carried_to(&scene, seed, x, y);
                    pet.let_go(vx, vy);
                    let views = until_down(&mut pet, &scene);
                    for view in &views {
                        let half = (Size::ROBOT.width / 2.0) as i32;
                        assert!((half..=1920 - half).contains(&view.x), "{view:?}");
                        assert!(f64::from(view.y) >= Size::ROBOT.height, "{view:?}");
                        assert!(view.y <= 1080, "{view:?}");
                    }
                    assert!(matches!(views.last().unwrap().act, "land" | "tada"));
                }
            }
        }
    }

    #[test]
    fn a_slow_let_go_is_no_throw() {
        let scene = screen(vec![]);
        let mut pet = carried_to(&scene, 3, 1200.0, 600.0);
        pet.let_go(200.0, 100.0);
        let views = until_down(&mut pet, &scene);
        assert!(views.iter().all(|v| v.act != "thrown"));
        pet.let_go(f64::NAN, f64::INFINITY);
    }

    #[test]
    fn asking_permission_it_stays_put_until_answered() {
        let scene = screen(vec![window(1, 200.0, 500.0, 700.0, 500.0)]);
        let mut pet = Pet::new(&scene, 7);
        pet.set_liveliness(Liveliness::new(Liveliness::LIVELIEST));
        pet.set_media(true, false);
        run(&mut pet, &scene, Mind::Free, 3 * STEPS_PER_SECOND);
        pet.perform("dance");
        assert_eq!(pet.step(&scene, Mind::Free).act, "perform");

        pet.set_asking(true);
        let first = pet.step(&scene, Mind::Attending);
        assert_eq!((first.act, first.trick), ("attend", None));
        for _ in 0..60 * STEPS_PER_SECOND {
            // Moods change and moves are asked for; it waits all the same.
            pet.mood_changed(crate::Mood::Happy);
            assert!(!pet.perform_move("anything"));
            let view = pet.step(&scene, Mind::Attending);
            assert_eq!((view.x, view.y, view.act), (first.x, first.y, "attend"));
        }

        // Answered: about its business again.
        pet.set_asking(false);
        let moved = (0..120 * STEPS_PER_SECOND)
            .map(|_| pet.step(&scene, Mind::Free))
            .any(|view| view.x != first.x || view.act != "attend");
        assert!(moved);
    }

    #[test]
    fn asking_permission_it_can_still_be_carried() {
        let scene = screen(vec![]);
        let mut pet = Pet::new(&scene, 7);
        run(&mut pet, &scene, Mind::Free, 3 * STEPS_PER_SECOND);
        pet.set_asking(true);
        pet.grab(500.0, 500.0);
        pet.carry(800.0, 400.0);
        assert_eq!(pet.step(&scene, Mind::Attending).act, "held");
        pet.let_go(0.0, 0.0);
        let down = run(&mut pet, &scene, Mind::Attending, 3 * STEPS_PER_SECOND);
        assert_eq!((down.act, down.y), ("attend", 1080));
        let later = run(&mut pet, &scene, Mind::Attending, 10 * STEPS_PER_SECOND);
        assert_eq!((later.x, later.act), (down.x, "attend"));
    }
}
