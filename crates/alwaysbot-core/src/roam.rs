//! How the bot gets about when it roams the screen as a desktop pet: it
//! walks along the bottom of the screen and the tops of windows, steps off
//! their ends and falls, climbs the sides of the screen, sits, naps, rides
//! along when a window it stands on is moved, and stops to pay attention
//! when spoken to.
//!
//! Nothing here touches a window or a clock. Front ends describe the screen
//! as a [`Scene`], call [`Pet::step`] [`STEPS_PER_SECOND`] times a second and
//! draw the [`PetView`] it returns.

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
        }
    }

    fn grounded(self) -> bool {
        !matches!(self, Act::Fall | Act::Climb | Act::Held)
    }
}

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
    /// The trick being performed, such as "dance".
    pub trick: Option<&'static str>,
    /// The pet's size, from its character pack.
    #[serde(skip)]
    pub size: Size,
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
}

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
        }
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

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn view(&self) -> PetView {
        PetView {
            x: self.x.round() as i32,
            y: self.y.round() as i32,
            act: self.act.name(),
            facing: if self.facing < 0.0 { "left" } else { "right" },
            hidden: self.hidden,
            mood: match self.act {
                Act::Fall => Some("surprised"),
                Act::Held => Some("excited"),
                Act::Perform => Some("happy"),
                _ => None,
            },
            trick: (self.act == Act::Perform).then_some(self.trick).flatten(),
            size: self.size,
        }
    }

    /// Starts a trick, such as "dance", when the pet has its feet on
    /// something; in the air it has other worries. A dance lasts a while,
    /// other tricks a moment.
    pub fn perform(&mut self, trick: &'static str) {
        if !self.act.grounded() {
            return;
        }
        let seconds = if trick == "dance" { 8 } else { 3 };
        self.act = Act::Perform;
        self.trick = Some(trick);
        self.left = seconds * STEPS_PER_SECOND;
    }

    /// The user picked the pet up at this point.
    pub fn grab(&mut self, x: f64, y: f64) {
        self.act = Act::Held;
        self.grip = (x - self.x, y - self.y);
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

    /// The user let go.
    pub fn drop_down(&mut self) {
        if self.act == Act::Held {
            self.start_falling();
        }
    }

    /// Moves the pet on by one step.
    pub fn step(&mut self, scene: &Scene, mind: Mind) -> PetView {
        self.hidden = scene.fullscreen;
        if self.hidden || self.act == Act::Held || scene.width <= 0.0 {
            return self.view();
        }
        let half = self.size.width / 2.0;
        self.x = self.x.clamp(half, (scene.width - half).max(half));
        let ledges = scene.ledges(self.size);
        match self.act {
            Act::Fall => self.fall(&ledges, scene),
            Act::Climb => self.climb(&ledges, scene),
            _ => self.on_the_ground(&ledges, scene, mind),
        }
        self.view()
    }

    fn start_falling(&mut self) {
        self.goal = None;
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
        let landing = ledges
            .iter()
            .filter(|ledge| ledge.holds(self.x) && ledge.y >= before && ledge.y <= self.y)
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .copied()
            .or_else(|| (self.y >= scene.floor(self.size)).then(|| ledges[0]));
        if let Some(ledge) = landing {
            self.stand_on(ledge, scene);
            self.fall_speed = 0.0;
            self.act = Act::Land;
            self.left = STEPS_PER_SECOND / 2;
        }
    }

    fn climb(&mut self, ledges: &[Ledge], scene: &Scene) {
        self.y -= CLIMB_SPEED * STEP;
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

        // A trick runs to its end, whatever else is going on.
        if self.act == Act::Perform {
            self.left = self.left.saturating_sub(1);
            if self.left == 0 {
                self.trick = None;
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
            Mind::Sleepy => {
                self.act = Act::Sleep;
                return;
            }
            Mind::Free => {
                if matches!(self.act, Act::Attend | Act::Sleep) {
                    self.act = Act::Stand;
                    self.left = STEPS_PER_SECOND;
                }
            }
        }

        if self.act == Act::Walk {
            self.walk(ledge, ledges, scene);
            if !self.act.grounded() {
                return;
            }
        }

        self.left = self.left.saturating_sub(1);
        if self.left == 0 {
            self.decide();
        }
    }

    fn walk(&mut self, ledge: Ledge, ledges: &[Ledge], scene: &Scene) {
        let before = self.x;
        self.x += self.facing * WALK_SPEED * STEP;
        if let Some(side) = self.window_side(before, ledges, scene) {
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
            .find(|other| self.x >= other.from - STRIDE && self.x <= other.to + STRIDE)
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
            // Within reach: the window comes down to about where the feet are.
            let reachable =
                top.y < self.y - 10.0 && rect.bottom() >= self.y - self.size.height / 2.0;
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

    fn decide(&mut self) {
        let lively = self.liveliness;
        let show_off = lively.pick([0, 0, 0, 4, 8]);
        if show_off > 0 && self.chance(show_off) {
            let trick = OWN_TRICKS[self.between(0, OWN_TRICKS.len() as u32 - 1) as usize];
            self.perform(trick);
            return;
        }
        // Out of 100: this many walk, then this many stand; the rest sit.
        let walks = lively.pick([15, 30, 55, 65, 75]);
        let stands = lively.pick([30, 30, 25, 23, 19]);
        let roll = self.between(0, 99);
        let (act, seconds) = if roll < walks {
            // Mostly keep going the same way.
            if self.chance(35) {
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
}
