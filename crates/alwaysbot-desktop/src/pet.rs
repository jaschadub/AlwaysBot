//! Pet mode: instead of the fixed face, the bot roams the screen with a
//! body, walking on the floor and on top of windows, and stops to talk when
//! clicked or spoken to.
//!
//! The pet lives in a small see-through window that the app moves around
//! with it, with room above or below for the chat. Only the pet and its
//! chat take clicks; the rest of the window lets them through. A window the
//! size of the screen would be simpler but costs far more to draw. On
//! Wayland the window sits on the desktop's overlay layer (see
//! `alwaysbot-layer`), the only way an app may place its own window there;
//! on X11 it is an ordinary window kept on top.
//!
//! How the pet moves is decided in `alwaysbot_core::roam`, on a thread of
//! its own here, and the page only draws it.

use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use alwaysbot_core::autostart::Compositor;
use alwaysbot_core::character::{self, Spec};
use alwaysbot_core::moves::Repertoire;
use alwaysbot_core::paths::Paths;
use alwaysbot_core::roam::{
    Extras, Guest, Liveliness, Mind, Parked, Pet, PetSize, PetView, Rect, Scene, Shake, Size,
    SMACK_SPEED, STEPS_PER_SECOND,
};
use alwaysbot_core::strain::{self, LoadSample, LoadWatch};
use alwaysbot_core::touch::{self, Stroke};
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

use crate::desk::{self, Desk, X11Screen};
use crate::engine::Command;
use crate::idle;
use crate::outputs::{self, Output, Placement};
use crate::Area;

pub const LABEL: &str = "pet";

const STEP: Duration = Duration::from_millis(1000 / STEPS_PER_SECOND as u64);
/// How often to ask the desktop where the pointer is while the pet is
/// carried, when it can say.
const CARRY_STEP: Duration = Duration::from_millis(8);
/// How often to look where the windows are.
const LOOK_EVERY: Duration = Duration::from_millis(250);
/// How often it looks at how hard the computer works, while sweating is on.
const LOAD_EVERY: Duration = Duration::from_secs(5);

/// The pet's window: wide enough for the chat, tall enough for the pet and
/// a speech bubble while it roams, and for the whole chat when open.
const BOX_WIDTH: f64 = 320.0;
const ROAMING_HEIGHT: f64 = 280.0;
const CHATTING_HEIGHT: f64 = 470.0;
/// Room above the pet's head for its antenna.
const HEADROOM: i32 = 8;
/// What the window needs besides the pet and the chat panel: the gap
/// between them, the antenna's headroom and the panel's shadow.
const CHAT_EXTRA: i32 = 8 + HEADROOM + 12;
/// The chat panel can be made no shorter than this by dragging.
const CHAT_MIN: i32 = 150;
/// The window that carries the pet where it cannot cover the screen, and
/// how near its edge the pet may get before it moves.
const CARRY_WIDTH: i32 = 720;
const CARRY_HEIGHT: i32 = 600;
const CARRY_MARGIN: i32 = 150;
/// Taller than any screen: a chat this tall makes the window reach the
/// screen's edge.
const TALLEST_CHAT: i32 = 100_000;
/// How long the pet stands still in its puff of smoke when it appears, as
/// long as the smoke takes to clear (`magic-appear` in pet.css).
const APPEAR: Duration = Duration::from_millis(800);
/// How long a new pet window may take to load its page before the pet
/// appears without waiting for it.
const PAGE_LOAD: Duration = Duration::from_secs(1);
/// The longest the app waits for the pet to vanish before it quits,
/// whether or not the page said it was done: a little more than the puff
/// takes (`magic-vanish` in pet.css).
pub const VANISH_LONGEST: Duration = Duration::from_millis(1300);

/// Where the pet's window is on the screen and how big, in whole logical
/// pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Frame {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    /// No room above the pet: the chat goes below it.
    pub below: bool,
    /// The tallest chat panel that fits between the pet and the edge of
    /// the screen on the chat's side.
    pub chat_room: i32,
}

impl Frame {
    /// A window around a pet this tall whose feet are at `x`, `y` on a
    /// screen this big. The pet stands at the bottom, under room for the
    /// chat, unless it is too close to the top of the screen; then it stands
    /// at the top. `chat` is the height of the open chat's panel, if the
    /// chat is open; a taller panel than usual makes the window taller, as
    /// far as the screen's edge.
    pub fn around(x: i32, y: i32, pet_height: f64, screen: (f64, f64), chat: Option<i32>) -> Self {
        let (screen_width, screen_height) = (screen.0.round() as i32, screen.1.round() as i32);
        let width = (BOX_WIDTH as i32).min(screen_width.max(1));
        let pet_height = pet_height.round() as i32;
        // A pet taller than the robot (a large pet size, a tall pack) needs
        // as much more room, so the speech bubble and chat still fit.
        let taller = (pet_height - Size::ROBOT.height as i32).max(0);
        // Which side the chat goes is decided by the usual size, so that
        // making the chat taller never flips it to the pet's other side.
        let usual = (if chat.is_some() {
            CHATTING_HEIGHT
        } else {
            ROAMING_HEIGHT
        } as i32
            + taller)
            .min(screen_height.max(1));
        let wanted = chat.map_or(usual, |panel| {
            usual.max(panel.max(CHAT_MIN) + pet_height + CHAT_EXTRA)
        });
        let below = y - usual < 0;
        let (top, height) = if below {
            let top = (y - pet_height - HEADROOM).clamp(0, (screen_height - usual).max(0));
            (top, wanted.min((screen_height - top).max(usual)))
        } else {
            let height = wanted.min(y.max(usual));
            (y - height, height)
        };
        let room = if below { screen_height - top } else { y };
        Self {
            left: (x - width / 2).clamp(0, (screen_width - width).max(0)),
            top,
            width,
            height,
            below,
            chat_room: (room - pet_height - CHAT_EXTRA).max(CHAT_MIN),
        }
    }

    /// The window for the pet as `view` shows it. While the user carries
    /// the pet the window covers the whole screen and stays put: a window
    /// that moved under the pointer would turn every mouse position into a
    /// guess about where the window had got to, and the pet would jump
    /// about instead of staying in the hand.
    pub fn for_view(
        view: &PetView,
        pet_height: f64,
        screen: (f64, f64),
        chat: Option<i32>,
    ) -> Self {
        if view.act == "held" {
            return Self::spanning(Rect::new(0.0, 0.0, screen.0, screen.1), screen);
        }
        match view.stage {
            Some(stage) => Self::spanning(stage, screen),
            None => Self::around(view.x, view.y, pet_height, screen, chat),
        }
    }

    /// The window for a pet carried to `x`, `y` where the desktop would not
    /// let the window grow to the whole screen (see [`Input::HoldSmall`]):
    /// a box a good deal bigger than the pet, which stays put while the pet
    /// is well inside it and jumps to center it when it nears an edge. Each
    /// move of the window is a moment where the page cannot tell where the
    /// window is, so it should move seldom.
    pub fn carrying(
        x: i32,
        y: i32,
        pet_height: f64,
        screen: (f64, f64),
        last: Option<Frame>,
    ) -> Self {
        let (screen_width, screen_height) = (screen.0.round() as i32, screen.1.round() as i32);
        let width = CARRY_WIDTH.min(screen_width.max(1));
        let height = CARRY_HEIGHT.min(screen_height.max(1));
        let pet_height = pet_height.round() as i32;
        let margin = CARRY_MARGIN;
        if let Some(last) = last {
            let inside = (last.width, last.height) == (width, height)
                && x - margin >= last.left
                && x + margin <= last.left + last.width
                && y - pet_height - margin >= last.top
                && y + margin <= last.top + last.height;
            if inside {
                return last;
            }
        }
        let middle = y - pet_height / 2;
        Self {
            left: (x - width / 2).clamp(0, (screen_width - width).max(0)),
            top: (middle - height / 2).clamp(0, (screen_height - height).max(0)),
            width,
            height,
            below: true,
            chat_room: CHAT_MIN,
        }
    }

    /// A window over all of `stage`, for a stunt that takes the pet across
    /// the screen. It is sized once for the whole stunt.
    pub fn spanning(stage: Rect, screen: (f64, f64)) -> Self {
        let (screen_width, screen_height) = (screen.0.round() as i32, screen.1.round() as i32);
        let left = (stage.x.floor() as i32).clamp(0, (screen_width - 1).max(0));
        let top = (stage.y.floor() as i32).clamp(0, (screen_height - 1).max(0));
        let right =
            ((stage.x + stage.width).ceil() as i32).clamp(left + 1, screen_width.max(left + 1));
        let bottom =
            ((stage.y + stage.height).ceil() as i32).clamp(top + 1, screen_height.max(top + 1));
        Self {
            left,
            top,
            width: right - left,
            height: bottom - top,
            below: true,
            chat_room: CHAT_MIN,
        }
    }
}

/// What the page is told: the pet in the window's own coordinates, and the
/// window's place.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Shown {
    #[serde(flatten)]
    pub pet: PetView,
    pub frame: Frame,
    /// A puff of smoke to play over the pet, if one plays now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub magic: Option<MagicView>,
}

/// A puff of smoke the page plays over any character: `kind` is "appear"
/// or "vanish", and `take` tells one puff from the next, so the page plays
/// each once however often it is told. Another kind (a sparkle when the
/// character changes, say) needs only a name here and its look in pet.css.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct MagicView {
    pub kind: &'static str,
    pub take: u32,
}

/// Where the pet is with its puffs of smoke.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Magic {
    /// A new window loads its page; the pet appears once it has, or at
    /// this time.
    Waiting(Instant),
    /// The pet appears in a puff and stands still until this time.
    Appear(Instant),
    /// The app is quitting: the pet vanishes in a puff and moves no more.
    Vanish,
}

/// What the pet's thread hears about.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    /// The pet window is up; start moving. Carries the screen's size as far
    /// as the toolkit knows it, and the X11 screen when on X11.
    Start {
        screen: (f64, f64),
        x11: Option<X11Screen>,
        /// The window is new: its page still loads.
        fresh: bool,
    },
    /// The pet's page has loaded and listens; `still` when the desktop
    /// asks for reduced motion, which leaves out the puffs of smoke.
    PageReady {
        still: bool,
    },
    /// Whether the pet comes and goes in a puff of smoke.
    Magic(bool),
    /// The app is quitting: vanish, then say so through [`Leaving`].
    Vanish,
    /// The pet window is gone; stop.
    Stop,
    /// Which monitor and workspace the pet lives on (`[pet]`).
    Placement(alwaysbot_core::placement::PetConfig),
    /// Hyprland said something changed: look again now.
    Desktop(outputs::Event),
    /// The desktop closed the pet's window, as Hyprland does when its
    /// monitor is unplugged: put it on a monitor that is there.
    Lost,
    /// The user picked the pet up, carries it, let it go: screen points.
    /// `grip` is where they took hold, from the middle of the pet's feet.
    Grab {
        x: f64,
        y: f64,
        grip: Option<(f64, f64)>,
    },
    Carry {
        x: f64,
        y: f64,
    },
    /// Let go, the pointer moving this fast, in pixels a second. `pressed`:
    /// the page saw the pointer run into the side of the screen and stop
    /// there, and `speed` is how fast it arrived.
    Drop {
        speed: (f64, f64),
        pressed: bool,
    },
    /// The pet's window did not grow to the screen when the pet was picked
    /// up: carry it in its small window from now on.
    HoldSmall,
    /// The chat bubble's place in the pet's window, while it shows.
    Panel(Option<Area>),
    /// The pet's chat is open.
    Chat(bool),
    /// Something is held over the pet, or it holds what was dropped on it:
    /// it stands still so it is easy to drop on.
    Catching(bool),
    /// The height the user gave the chat's panel, `None` for its usual
    /// size, and whether they are dragging its edge now.
    ChatHeight {
        height: Option<i32>,
        dragging: bool,
    },
    /// The user picked a character of this size (as drawn, the pet size
    /// already applied), with these moves, drawn this many times its
    /// pack's own size.
    Character(Size, Repertoire, f64),
    /// The user's other characters, as drawn at the pet size, who may
    /// come to visit.
    Guests(Vec<Guest>),
    /// Do the character's own move of this name, if it has one.
    Move(String),
    /// How lively the pet should be.
    Liveliness(Liveliness),
    /// Which of the pet's surprises and stunts are on.
    Extras(Extras),
    /// Whether touch commands are on (`bot.pet_gestures`).
    Gestures(bool),
    /// The pointer is over the pet with no button down, at this screen
    /// point: stroking it, perhaps.
    Hover {
        x: f64,
        y: f64,
    },
    /// A click on the pet's body that did not move it, the button down for
    /// this long: a poke, if quick.
    Poke {
        held_ms: f64,
    },
    /// What the rest of the bot is doing, and the trick it started, if any.
    Bot {
        asleep: bool,
        /// Do not disturb is on.
        quiet: bool,
        busy: bool,
        trick: Option<&'static str>,
        /// The face's mood, such as "happy".
        mood: &'static str,
        /// Music plays: dance now and then.
        music: bool,
        /// A video plays: settle down to watch.
        video: bool,
        /// Anything plays at all, whatever the pet is set to do about it:
        /// no big stunts then.
        playing: bool,
        /// The bot waits for the user's yes or no: the pet stays put.
        asking: bool,
    },
}

/// The way to the pet's thread.
pub struct PetLink {
    sender: Sender<Input>,
    leaving: Arc<Leaving>,
}

impl PetLink {
    pub fn tell(&self, input: Input) {
        // A closed channel means the app is shutting down.
        let _ = self.sender.send(input);
    }

    /// Has the pet vanish in a puff of smoke, if it shows and puffs are on.
    /// [`PetLink::wait_until_gone`] then waits for it.
    pub fn vanish(&self) {
        self.leaving.begin();
        if self.sender.send(Input::Vanish).is_err() {
            self.leaving.done();
        }
    }

    /// Waits until the pet has vanished, never longer than
    /// [`VANISH_LONGEST`] after it began; at once when it never began.
    pub fn wait_until_gone(&self) {
        self.leaving.wait(VANISH_LONGEST);
    }
}

/// Whether the pet is vanishing before the app quits, and since when.
#[derive(Default)]
pub struct Leaving {
    /// When it began, and whether it is done.
    state: Mutex<Option<(Instant, bool)>>,
    changed: Condvar,
}

impl Leaving {
    fn begin(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.is_none() {
            *state = Some((Instant::now(), false));
        }
    }

    fn done(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, done)) = state.as_mut() {
            *done = true;
            self.changed.notify_all();
        }
    }

    fn wait(&self, longest: Duration) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while let Some((began, false)) = *state {
            let left = (began + longest).saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            state = self
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

pub fn spawn(app: AppHandle) -> PetLink {
    let (sender, receiver) = channel();
    let leaving = Arc::new(Leaving::default());
    let told = Arc::clone(&leaving);
    let events = sender.clone();
    std::thread::spawn(move || run(app, receiver, told, events));
    PetLink { sender, leaving }
}

/// Which parts of the pet window take clicks.
#[derive(Debug, Clone, PartialEq)]
enum Shape {
    /// All of it, while the pet is being carried.
    Everything,
    /// Only these areas; none at all when the list is empty.
    Only(Vec<Rect>),
}

#[derive(Default)]
struct Roaming {
    scene: Scene,
    pet: Option<Pet>,
    /// A fixed seed for the pet's choices, so tests do not depend on the
    /// clock; `None` seeds from the time.
    seed: Option<u64>,
    size: Size,
    /// How many times its pack's own size the pet is drawn.
    scale: Option<f64>,
    repertoire: Repertoire,
    guests: Vec<Guest>,
    liveliness: Liveliness,
    extras: Extras,
    mood: &'static str,
    desk: Option<Box<dyn Desk>>,
    active: bool,
    chat: bool,
    catching: bool,
    chat_height: Option<i32>,
    resizing: bool,
    asleep: bool,
    busy: bool,
    /// The bot asks the user's permission and waits for the answer.
    asking: bool,
    trick: Option<&'static str>,
    /// Music and a video playing, as the pet should act on them.
    media: (bool, bool),
    /// Anything playing at all.
    playing: bool,
    /// Whether the user is away from the keyboard and mouse, as far as the
    /// desktop says; started with the first look at the desktop.
    idle: Option<idle::Watch>,
    panel: Option<Area>,
    shown: Option<Shown>,
    shape: Option<Shape>,
    hold_small: bool,
    /// The pet is carried by the pointer as the desktop reports it, not as
    /// the page works it out.
    follows_pointer: bool,
    /// Where the desktop's pointer was lately while the pet is carried,
    /// newest last, for how fast it is thrown.
    trail: std::collections::VecDeque<(Instant, f64, f64)>,
    /// Puffs of smoke are on.
    magic_on: bool,
    /// The desktop asks for reduced motion.
    still: bool,
    magic: Option<Magic>,
    /// How many puffs have played, to tell one from the next.
    magic_take: u32,
    /// Told when the pet has vanished and the app may quit.
    leaving: Option<Arc<Leaving>>,
    /// Whether the pet is being shaken while carried, and since when it
    /// has been carried.
    shake: Shake,
    carried_since: Option<Instant>,
    /// How hard the computer works, from looks at /proc, and the last
    /// processor reading with its time.
    load: LoadWatch,
    /// For the debug lines on tricks: what held them back at the last
    /// step, and a tally of what it did since the last summary.
    held_back: Vec<String>,
    tally: Tally,
    cpu_before: Option<((u64, u64), Instant)>,
    /// Do not disturb is on.
    quiet: bool,
    /// Which monitor and workspace the pet lives on.
    placement: Placement,
    /// The pet goes to this monitor at this time.
    moving: Option<(Output, Instant)>,
    /// Keeps out of sight: another workspace than its own is shown.
    away: bool,
    /// For Hyprland's events, which are listened to once the pet starts.
    events: Option<Sender<Input>>,
    /// The desktop closed the window: it must be shown again even on the
    /// monitor it was on.
    remap: bool,
    /// Touch commands are on.
    gestures: bool,
    /// Whether the pointer going over the pet makes a stroke.
    stroke: Stroke,
    /// The clock the stroke is measured by.
    hover_since: Option<Instant>,
    /// Where a touch command put the pet away, as of the last look.
    parked: Option<Parked>,
    /// Do-not-disturb was turned on by putting the pet away, so pulling it
    /// out turns it off again.
    dnd_by_touch: bool,
    /// What the rest of the app should do, for the pet's thread to pass on.
    requests: Vec<Command>,
}

impl Roaming {
    fn mind(&self) -> Mind {
        if self.chat || self.busy || self.catching || self.asking {
            Mind::Attending
        } else if self.asleep && !self.media.0 {
            // Music wakes the pet up to dance, though the bot dozes on.
            Mind::Sleepy
        } else {
            Mind::Free
        }
    }

    /// The pointer, with no button down, is at `x` over the pet at `now`.
    /// Taking the time as an argument keeps stroke tests free of sleeps.
    fn hover(&mut self, x: f64, now: Instant) {
        let since = *self.hover_since.get_or_insert(now);
        let seconds = now.saturating_duration_since(since).as_secs_f64();
        let stroked = self.gestures
            && self.stroke.feed(seconds, x)
            && self.pet.as_mut().is_some_and(Pet::stroked);
        if stroked && debugging() {
            eprintln!("Pet mode debug: stroked");
        }
    }

    fn hear(&mut self, input: Input) {
        match input {
            Input::Start { screen, x11, fresh } => {
                if !self.active && self.puffs() && self.magic != Some(Magic::Vanish) {
                    let now = Instant::now();
                    self.magic = Some(if fresh {
                        Magic::Waiting(now + PAGE_LOAD)
                    } else {
                        self.start_appearing(now)
                    });
                }
                if self.desk.is_none() {
                    let found = desk::find(crate::control::on_wayland(), x11);
                    eprintln!("Pet mode: finding windows through {}.", found.name());
                    self.desk = Some(found);
                    if let (Some(sender), Some(socket)) =
                        (self.events.take(), outputs::event_socket())
                    {
                        outputs::listen(socket, sender, Input::Desktop);
                    }
                }
                if !self.active {
                    self.placement.restart();
                    self.moving = None;
                }
                if self.idle.is_none() {
                    self.idle = Some(idle::Watch::start(crate::control::on_wayland()));
                }
                if self.scene.width <= 0.0 {
                    (self.scene.width, self.scene.height) = screen;
                }
                self.active = true;
            }
            Input::PageReady { still } => {
                self.still = still;
                // Whatever was sent before the page listened is lost (a
                // slow first load of a new version, or no puff to wait
                // for). Sending it all again keeps a pet that stands
                // still from staying unseen until pet mode is switched.
                self.shown = None;
                self.shape = None;
                if matches!(self.magic, Some(Magic::Waiting(_))) {
                    self.magic = if still {
                        None
                    } else {
                        Some(self.start_appearing(Instant::now()))
                    };
                }
            }
            Input::Magic(on) => {
                self.magic_on = on;
                if !on && self.magic != Some(Magic::Vanish) {
                    self.magic = None;
                }
            }
            Input::Vanish => {
                let showing =
                    self.active && self.shown.as_ref().is_some_and(|shown| !shown.pet.hidden);
                if self.puffs() && showing {
                    self.magic_take += 1;
                    self.magic = Some(Magic::Vanish);
                } else {
                    self.vanished();
                }
            }
            Input::Placement(pet) => {
                self.placement.set(pet.monitor_choice(), pet.workspace);
            }
            Input::Desktop(_) => {}
            Input::Lost => {
                // Placed again from scratch, at once and without a puff.
                self.placement.restart();
                self.moving = None;
                self.remap = true;
            }
            Input::Stop => {
                if self.magic == Some(Magic::Vanish) {
                    self.vanished();
                }
                self.magic = None;
                self.active = false;
                self.shown = None;
                self.shape = None;
            }
            Input::Grab { x, y, grip } => {
                if self.magic == Some(Magic::Vanish) {
                    return;
                }
                // Picked up as it appears: no need to stand still any more.
                if matches!(self.magic, Some(Magic::Appear(_) | Magic::Waiting(_))) {
                    self.magic = None;
                }
                // The desktop knows where the pointer is for certain; the
                // page only guesses where its window is.
                let pointer = self.desk.as_mut().and_then(|desk| desk.pointer());
                self.follows_pointer = pointer.is_some();
                self.trail.clear();
                self.shake.reset();
                self.stroke.start_over();
                self.carried_since = Some(Instant::now());
                if let Some((x, y)) = pointer {
                    self.trail.push_back((Instant::now(), x, y));
                }
                let (x, y) = pointer.unwrap_or((x, y));
                if debugging() {
                    eprintln!(
                        "Pet mode debug: grab at {x:.0},{y:.0}, grip {grip:?}, {}",
                        if pointer.is_some() {
                            "following the desktop's pointer"
                        } else {
                            "following the page"
                        }
                    );
                }
                if let Some(pet) = &mut self.pet {
                    match grip {
                        Some(grip) => pet.grab_by(x, y, grip),
                        None => pet.grab(x, y),
                    }
                }
            }
            Input::Carry { x, y } => {
                if self.follows_pointer {
                    return;
                }
                self.note_shake(x, y);
                if let Some(pet) = &mut self.pet {
                    pet.carry(x, y);
                }
            }
            Input::Drop { speed, pressed } => {
                self.follow_pointer();
                // The desktop's own pointer tells how fast it was going far
                // better than the page's guesses.
                let page = speed;
                let (speed, pressed) = if self.follows_pointer {
                    match pressed_into_side(&self.trail, self.scene.width) {
                        Some(arrived) => (arrived, true),
                        None => (throw_speed(&self.trail), false),
                    }
                } else {
                    (page, pressed)
                };
                // Carried hard into the side of the screen, the pointer stops
                // there while the hand still pushes: let go, the pet hits the
                // side as fast as it got there. Not a flick or a tuck.
                let pressed = pressed && speed.0.abs() >= SMACK_SPEED;
                if debugging() {
                    eprintln!(
                        "Pet mode debug: let go at {:.0},{:.0} px/s{}{} (the page said {:.0},{:.0})",
                        speed.0,
                        speed.1,
                        if self.follows_pointer {
                            " by the desktop's pointer"
                        } else {
                            ""
                        },
                        if pressed { ", pressed into the side" } else { "" },
                        page.0,
                        page.1
                    );
                }
                self.follows_pointer = false;
                self.trail.clear();
                let (gestures, scene) = (self.gestures, &self.scene);
                if let Some(pet) = &mut self.pet {
                    let view = pet.view();
                    let size = pet.size();
                    let gestures = gestures && !pressed;
                    let flick = touch::flick(f64::from(view.x), scene.width, size.width, speed)
                        .filter(|_| gestures && !cfg!(windows));
                    let tuck = touch::tuck(
                        (f64::from(view.x), f64::from(view.y)),
                        speed,
                        scene.width,
                        scene.floor(size),
                        (size.width, size.height),
                    )
                    .filter(|_| gestures);
                    let touched = match (flick, tuck) {
                        (Some(side), _) => pet.flick(side),
                        (None, Some(side)) => pet.tuck(side),
                        (None, None) => false,
                    };
                    if !touched && cfg!(windows) {
                        pet.let_go_and_slide(speed.0, speed.1);
                    } else if !touched {
                        pet.let_go(speed.0, speed.1);
                    } else if debugging() {
                        eprintln!("Pet mode debug: put away ({:?})", pet.parked());
                    }
                }
            }
            Input::Gestures(on) => {
                self.gestures = on;
                self.stroke.start_over();
            }
            Input::Hover { x, .. } => self.hover(x, Instant::now()),
            Input::Poke { held_ms } => {
                // A click that opens the chat or closes it is not a poke
                // while the chat is open.
                if self.gestures && touch::is_poke(held_ms) && !self.chat {
                    if let Some(pet) = &mut self.pet {
                        pet.poked();
                    }
                    self.requests.push(Command::Poke);
                }
            }
            Input::HoldSmall => self.hold_small = true,
            Input::Panel(area) => self.panel = area,
            Input::Chat(open) => {
                self.chat = open;
                if !open {
                    self.resizing = false;
                }
            }
            Input::Catching(on) => self.catching = on,
            Input::ChatHeight { height, dragging } => {
                self.chat_height = height;
                self.resizing = dragging;
            }
            Input::Character(size, repertoire, scale) => {
                self.size = size;
                self.scale = Some(scale);
                if let Some(pet) = &mut self.pet {
                    pet.set_scale(scale);
                    pet.resize(size);
                    if self.repertoire != repertoire {
                        pet.set_repertoire(repertoire.clone());
                    }
                }
                self.repertoire = repertoire;
            }
            Input::Guests(guests) => {
                if let Some(pet) = &mut self.pet {
                    pet.set_guests(guests.clone());
                }
                self.guests = guests;
            }
            Input::Move(name) => {
                if let Some(pet) = &mut self.pet {
                    pet.perform_move(&name);
                }
            }
            Input::Liveliness(liveliness) => {
                self.liveliness = liveliness;
                if let Some(pet) = &mut self.pet {
                    pet.set_liveliness(liveliness);
                }
            }
            Input::Extras(extras) => {
                self.extras = extras;
                if !extras.sweat {
                    self.load.reset();
                    self.cpu_before = None;
                }
                if let Some(pet) = &mut self.pet {
                    pet.set_extras(extras);
                    pet.set_strain(self.load.strain());
                }
            }
            Input::Bot {
                asleep,
                quiet,
                busy,
                trick,
                mood,
                music,
                video,
                playing,
                asking,
            } => {
                self.playing = playing;
                if asking != self.asking {
                    self.asking = asking;
                    if let Some(pet) = &mut self.pet {
                        pet.set_asking(asking);
                    }
                }
                if (music, video) != self.media {
                    self.media = (music, video);
                    if let Some(pet) = &mut self.pet {
                        pet.set_media(music, video);
                    }
                }
                self.asleep = asleep;
                if quiet != self.quiet {
                    self.quiet = quiet;
                    if let Some(pet) = &mut self.pet {
                        pet.set_quiet(quiet);
                    }
                }
                self.busy = busy;
                // A move made for a mood plays when the mood starts.
                if mood != self.mood {
                    self.mood = mood;
                    if let (Some(pet), Ok(mood)) =
                        (&mut self.pet, mood.parse::<alwaysbot_core::Mood>())
                    {
                        pet.mood_changed(mood);
                    }
                }
                // A trick starts once, however often the face is redrawn.
                if trick.is_some() && trick != self.trick {
                    if let (Some(pet), Some(name)) = (&mut self.pet, trick) {
                        pet.perform(name);
                    }
                }
                self.trick = trick;
            }
        }
    }

    /// Moves a carried pet to where the desktop says the pointer is.
    fn follow_pointer(&mut self) {
        if !self.follows_pointer {
            return;
        }
        let Some((x, y)) = self.desk.as_mut().and_then(|desk| desk.pointer()) else {
            return;
        };
        self.trail.push_back((Instant::now(), x, y));
        while self.trail.len() > THROW_SAMPLES {
            self.trail.pop_front();
        }
        self.note_shake(x, y);
        if let Some(pet) = &mut self.pet {
            pet.carry(x, y);
        }
    }

    /// The carried pet is at this point now: shaken about, it gets dizzy.
    fn note_shake(&mut self, x: f64, y: f64) {
        let since = *self.carried_since.get_or_insert_with(Instant::now);
        let seconds = since.elapsed().as_secs_f64();
        if self.shake.feed(seconds, x, y) {
            let stop = self.gestures && self.busy;
            if let Some(pet) = &mut self.pet {
                if stop {
                    // Shaken while it answers, talks or listens: stop, like
                    // the stop button. With nothing to stop it gets dizzy.
                    pet.hushed();
                    self.requests.push(Command::Cancel);
                    if debugging() {
                        eprintln!("Pet mode debug: shaken, stop");
                    }
                } else if pet.shaken() && debugging() {
                    eprintln!("Pet mode debug: shaken, dizzy once it is down");
                }
            }
        }
    }

    /// Turns do-not-disturb on when a touch command put the pet away, and
    /// off again when it comes out, if it was the one that turned it on.
    fn follow_parking(&mut self) {
        let now = self.pet.as_ref().and_then(Pet::parked);
        match (self.parked, now) {
            (None, Some(_)) if !self.quiet => {
                self.dnd_by_touch = true;
                self.requests.push(Command::Dnd(true));
            }
            (Some(_), None) if self.dnd_by_touch => {
                self.dnd_by_touch = false;
                self.requests.push(Command::Dnd(false));
            }
            _ => {}
        }
        self.parked = now;
    }

    /// What the rest of the app should do, oldest first.
    fn take_requests(&mut self) -> Vec<Command> {
        self.follow_parking();
        std::mem::take(&mut self.requests)
    }

    /// Looks at how hard the computer works, while sweating is on: the
    /// processor's busy share since the last look and how full memory and
    /// swap are, as totals only (see `alwaysbot_core::strain`).
    fn sense_load(&mut self) {
        if !self.extras.sweat {
            return;
        }
        let now = Instant::now();
        let (Some(cpu), Some((memory, swap))) = (cpu_ticks(), memory_use()) else {
            // Nothing to read here: it never sweats.
            return;
        };
        let before = self.cpu_before.replace((cpu, now));
        let Some((cpu_then, then)) = before else {
            return;
        };
        let sample = LoadSample {
            cpu: strain::cpu_share(cpu_then, cpu),
            memory,
            swap,
        };
        let was = self.load.strain();
        let felt = self
            .load
            .feed(sample, now.duration_since(then).as_secs_f64());
        if debugging() && felt != was {
            eprintln!(
                "Pet mode debug: load {:.0}% processor, {:.0}% memory, {:.0}% swap: {felt:?}",
                sample.cpu * 100.0,
                sample.memory * 100.0,
                sample.swap * 100.0
            );
        }
        if let Some(pet) = &mut self.pet {
            pet.set_strain(felt);
        }
    }

    fn look(&mut self) {
        let Some(sighting) = self.desk.as_mut().and_then(|desk| desk.look()) else {
            return;
        };
        self.scene.windows = sighting.windows;
        self.scene.sees_windows = true;
        self.scene.fullscreen = sighting.fullscreen;
        self.place_on_outputs();
        self.scene.fullscreen |= self.away;
        desk::FULL_SCREEN.store(sighting.fullscreen, std::sync::atomic::Ordering::Relaxed);
        self.scene.floor_margin = sighting.floor_margin;
        if let Some((width, height)) = sighting.screen {
            self.scene.width = width;
            self.scene.height = height;
        }
    }

    fn step(&mut self) -> Option<Shown> {
        if self.scene.width <= 0.0 {
            return None;
        }
        let mind = self.mind();
        let scene = &self.scene;
        let size = self.size;
        let liveliness = self.liveliness;
        let extras = self.extras;
        let (music, video) = self.media;
        let idle = self.idle.as_ref().and_then(idle::Watch::idle);
        let playing = self.playing;
        let (quiet, strain) = (self.quiet, self.load.strain());
        let asking = self.asking;
        let repertoire = &self.repertoire;
        let guests = &self.guests;
        let scale = self.scale.unwrap_or(1.0);
        let fixed = self.seed;
        let pet = self.pet.get_or_insert_with(|| {
            let mut pet = Pet::sized(scene, fixed.unwrap_or_else(seed), size);
            pet.set_scale(scale);
            pet.set_liveliness(liveliness);
            pet.set_extras(extras);
            pet.set_repertoire(repertoire.clone());
            pet.set_guests(guests.clone());
            pet.set_media(music, video);
            pet.set_quiet(quiet);
            pet.set_strain(strain);
            pet.set_asking(asking);
            pet
        });
        pet.set_desktop(idle, playing);
        let view = pet.step(scene, mind);
        if debugging() {
            let mut why: Vec<String> = Vec::new();
            if view.hidden {
                why.push(if self.away {
                    "hidden: it is away (another workspace or monitor)".into()
                } else {
                    "hidden: something is full screen".into()
                });
            }
            if mind == Mind::Attending {
                let mut who = Vec::new();
                if self.chat {
                    who.push("the chat is open");
                }
                if self.busy {
                    who.push("the bot is busy (listening, thinking, talking or a reply under way)");
                }
                if self.catching {
                    who.push("something is being dropped on it");
                }
                if self.asking {
                    who.push("a permission question is open");
                }
                why.push(format!("attending: {}", who.join(", ")));
            }
            why.extend(
                pet.held_back(mind)
                    .into_iter()
                    .filter(|w| !w.starts_with("attending"))
                    .map(String::from),
            );
            if why != self.held_back {
                if why.is_empty() {
                    eprintln!("Pet mode debug: tricks: nothing holds them back");
                } else {
                    eprintln!("Pet mode debug: tricks held back: {}", why.join("; "));
                }
                self.held_back = why;
            }
            if let Some(summary) = self.tally.count(view.act, Instant::now()) {
                eprintln!("Pet mode debug: last 10 minutes: {summary}");
            }
        }
        let screen = (scene.width, scene.height);
        // While the user drags the chat's edge the window is as tall as the
        // chat can get and stays so; only the panel inside it changes. A
        // window that resized under the pointer made the edge jump about.
        let chat = self.chat.then(|| {
            if self.resizing {
                TALLEST_CHAT
            } else {
                self.chat_height.unwrap_or(0)
            }
        });
        let frame = if view.act == "held" && self.hold_small {
            let last = self.shown.as_ref().map(|shown| shown.frame);
            Frame::carrying(view.x, view.y, size.height, screen, last)
        } else {
            Frame::for_view(&view, size.height, screen, chat)
        };
        Some(Shown {
            pet: PetView {
                x: view.x - frame.left,
                y: view.y - frame.top,
                rope: view.rope.map(|rope| rope.shifted(-frame.left, -frame.top)),
                chute: view
                    .chute
                    .map(|chute| chute.shifted(-frame.left, -frame.top)),
                props: view
                    .props
                    .into_iter()
                    .map(|prop| prop.shifted(-frame.left, -frame.top))
                    .collect(),
                visitor: view
                    .visitor
                    .map(|visitor| visitor.shifted(-frame.left, -frame.top)),
                ..view
            },
            frame,
            magic: self.magic_view(),
        })
    }

    /// Follows `[pet] monitor` and `workspace` where the desktop says
    /// where its monitors are (Hyprland): moves it to another monitor at
    /// once and with no animation, and hides the pet while another
    /// workspace than its own is shown.
    fn place_on_outputs(&mut self) {
        let Some(found) = self.desk.as_ref().map(|desk| desk.outputs()) else {
            return;
        };
        if found.is_empty() || self.moving.is_some() {
            return;
        }
        let held = self
            .shown
            .as_ref()
            .is_some_and(|shown| shown.pet.act == "held");
        let free = self.mind() == Mind::Free && !held && self.magic.is_none();
        let first = self.placement.current.is_none();
        let now = Instant::now();
        let decision = self.placement.decide(&found, free);
        self.away = decision.away;
        let Some(target) = decision.move_to else {
            return;
        };
        if first && target.focused && !std::mem::take(&mut self.remap) {
            // A new layer window opens on the focused monitor already.
            self.placement.moved(&target.name, target.workspace);
            if let Some(desk) = self.desk.as_mut() {
                desk.use_output(&target.name);
            }
            return;
        }
        // Desktop switches are always seamless: no puff, no wait.
        self.moving = Some((target, now));
    }

    /// The monitor the pet should go to now.
    fn due_move(&self, now: Instant) -> Option<Output> {
        self.moving
            .as_ref()
            .filter(|(_, at)| now >= *at)
            .map(|(output, _)| output.clone())
    }

    /// The pet's window is on `output` now: the pet stands on its floor at
    /// once, as far along as it was, with no drop and no puff, so a desktop
    /// switch is seamless.
    fn arrived(&mut self, output: &Output) {
        let share = self.pet.as_ref().map(|pet| pet.share_of(&self.scene));
        self.moving = None;
        self.placement.moved(&output.name, output.workspace);
        if let Some(desk) = self.desk.as_mut() {
            desk.use_output(&output.name);
        }
        self.scene.width = output.width;
        self.scene.height = output.height;
        self.scene.windows.clear();
        if let (Some(pet), Some(share)) = (self.pet.as_mut(), share) {
            pet.settle_on(&self.scene, share);
        }
        self.shown = None;
        self.shape = None;
        if debugging() {
            eprintln!(
                "Pet mode debug: now on monitor {} ({}x{})",
                output.name, output.width, output.height
            );
        }
    }

    /// Whether the pet comes and goes in puffs of smoke.
    fn puffs(&self) -> bool {
        self.magic_on && !self.still
    }

    fn start_appearing(&mut self, now: Instant) -> Magic {
        self.magic_take += 1;
        Magic::Appear(now + APPEAR)
    }

    fn magic_view(&self) -> Option<MagicView> {
        let kind = match self.magic? {
            Magic::Waiting(_) => return None,
            Magic::Appear(_) => "appear",
            Magic::Vanish => "vanish",
        };
        Some(MagicView {
            kind,
            take: self.magic_take,
        })
    }

    /// Whether the pet stands still for its puff of smoke now, rather than
    /// take a step: once the page has been told of the puff, until it
    /// clears; and for good once it has vanished.
    fn held_by_magic(&mut self, now: Instant) -> bool {
        let told = self.magic_view().is_some()
            && self.shown.as_ref().and_then(|shown| shown.magic) == self.magic_view();
        match self.magic {
            None => false,
            Some(Magic::Waiting(deadline)) => {
                if now < deadline {
                    return true;
                }
                self.magic = Some(self.start_appearing(now));
                false
            }
            Some(Magic::Appear(until)) => {
                if now >= until {
                    self.magic = None;
                    return false;
                }
                told
            }
            Some(Magic::Vanish) => told,
        }
    }

    /// The pet has gone, or had nothing to vanish from: the app may quit.
    fn vanished(&self) {
        if let Some(leaving) = &self.leaving {
            leaving.done();
        }
    }

    fn wanted_shape(&self, shown: &Shown) -> Shape {
        // While carried or while the chat's edge is dragged the pointer may
        // leave the pet and the chat; the window keeps it all the same.
        if shown.magic.is_some_and(|magic| magic.kind == "vanish") {
            return Shape::Only(Vec::new());
        }
        if shown.pet.act == "held" || self.resizing {
            return Shape::Everything;
        }
        if shown.pet.hidden {
            return Shape::Only(Vec::new());
        }
        let pet = shown.pet.area();
        let mut areas = vec![pet];
        if let Some(panel) = self.panel {
            let panel = Rect::new(panel.x, panel.y, panel.width, panel.height);
            areas.push(panel);
            areas.extend(bridge(pet, panel));
        }
        Shape::Only(areas)
    }
}

/// Enough pointer samples, taken every few milliseconds, for the last
/// tenth of a second of a carry.
const THROW_SAMPLES: usize = 64;
/// How far back a throw's speed is measured.
const THROW_WINDOW: Duration = Duration::from_millis(100);
/// A step between two samples faster than this, in pixels a second, is no
/// hand's doing and is left out.
const FASTEST_HAND: f64 = 8000.0;

/// How fast the pointer was going over the last moment of `trail`, in
/// pixels a second. A pointer that held still at the end gives nothing.
fn throw_speed(trail: &std::collections::VecDeque<(Instant, f64, f64)>) -> (f64, f64) {
    let Some(&(last, _, _)) = trail.back() else {
        return (0.0, 0.0);
    };
    let (mut dx, mut dy, mut seconds) = (0.0, 0.0, 0.0);
    for (from, to) in trail.iter().zip(trail.iter().skip(1)) {
        if last.duration_since(from.0) > THROW_WINDOW {
            continue;
        }
        let step = to.0.duration_since(from.0).as_secs_f64();
        if step <= 0.0 {
            continue;
        }
        let (sx, sy) = (to.1 - from.1, to.2 - from.2);
        if sx.hypot(sy) / step > FASTEST_HAND {
            continue;
        }
        dx += sx;
        dy += sy;
        seconds += step;
    }
    if seconds < 0.01 {
        return (0.0, 0.0);
    }
    (dx / seconds, dy / seconds)
}

/// How long after the pointer ran into the side of the screen letting go
/// still throws the pet into it. Longer, and it was set down there.
const PRESS_WINDOW: Duration = Duration::from_millis(400);
/// How near the side of the screen, in pixels, the pointer stops.
const AT_THE_SIDE: f64 = 2.0;

/// The pointer was carried into a side of a screen `width` wide and is
/// still held there: how fast it was going as it got there, in pixels a
/// second. The desktop stops the pointer at the side, so the last moment
/// before letting go shows no movement, however hard the hand pushes on.
/// Nothing if it is not at a side, came there slowly, or has rested there
/// a while.
fn pressed_into_side(
    trail: &std::collections::VecDeque<(Instant, f64, f64)>,
    width: f64,
) -> Option<(f64, f64)> {
    let &(last, x, _) = trail.back()?;
    let right = width - 1.0 - AT_THE_SIDE;
    let sign = if x <= AT_THE_SIDE {
        -1.0
    } else if x >= right && width > 0.0 {
        1.0
    } else {
        return None;
    };
    let at_side = |x: f64| {
        if sign < 0.0 {
            x <= AT_THE_SIDE
        } else {
            x >= right
        }
    };
    // The first sample of the stay at the side.
    let arrived = trail.iter().rposition(|&(_, x, _)| !at_side(x))? + 1;
    if last.duration_since(trail[arrived].0) > PRESS_WINDOW {
        return None;
    }
    let before: std::collections::VecDeque<_> = trail.iter().take(arrived + 1).copied().collect();
    let speed = throw_speed(&before);
    (speed.0 * sign > 0.0).then_some(speed)
}

/// The strip between the pet and its chat. Without it the pointer crosses
/// a gap on its way to the chat, and a desktop where focus follows the mouse
/// hands the keyboard to the window underneath.
fn bridge(pet: Rect, panel: Rect) -> Option<Rect> {
    let (top, bottom) = if panel.y + panel.height <= pet.y {
        (panel.y + panel.height, pet.y)
    } else if panel.y >= pet.y + pet.height {
        (pet.y + pet.height, panel.y)
    } else {
        return None;
    };
    Some(Rect::new(pet.x, top, pet.width, bottom - top))
}

fn seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64)
}

// CSS only animates the contents of the webview. On Windows spread the
// window's short horizontal strides over the same 50 ms physics tick.
#[cfg(windows)]
fn walk_frames(
    last: Option<Frame>,
    target: Frame,
    act: &str,
    end: Instant,
) -> Vec<(Instant, Frame)> {
    let Some(from) = last else { return Vec::new() };
    let dx = target.left - from.left;
    if act != "walk"
        || !(2..=8).contains(&dx.abs())
        || (Frame {
            left: target.left,
            ..from
        }) != target
    {
        return Vec::new();
    }
    let count = dx.abs().min(3);
    (1..=count)
        .map(|i| {
            let left = from.left + (dx * i + dx.signum() * (count / 2)) / count;
            (
                end - STEP * (count + 1 - i) as u32 / count as u32,
                Frame { left, ..target },
            )
        })
        .collect()
}

fn run(app: AppHandle, inputs: Receiver<Input>, leaving: Arc<Leaving>, events: Sender<Input>) {
    let mut roaming = Roaming {
        leaving: Some(leaving),
        events: Some(events),
        ..Roaming::default()
    };
    let mut next_step = Instant::now();
    let mut next_look = Instant::now();
    let mut next_load = Instant::now();
    #[cfg(windows)]
    let mut stride = Vec::<(Instant, Frame)>::new();
    // On X11, where the window last went after a change of size, and when
    // to send it there once more (see `settle_after_resize`).
    let mut settle: Option<(Instant, Frame)> = None;
    loop {
        // Asleep until the pet window opens; then a step every 50 ms. A step
        // is a little arithmetic; the window only hears of it when the pet
        // looks different.
        let input = if roaming.active {
            let wake = next_step;
            #[cfg(windows)]
            let wake = stride.first().map_or(wake, |&(due, _)| due.min(wake));
            match inputs.recv_timeout(wake.saturating_duration_since(Instant::now())) {
                Ok(input) => Some(input),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match inputs.recv() {
                Ok(input) => Some(input),
                Err(_) => return,
            }
        };
        if let Some(input) = input {
            if matches!(input, Input::Desktop(_) | Input::Lost) {
                next_look = Instant::now();
            }
            // Follow the mouse at once rather than at the next step.
            let carried = matches!(
                input,
                Input::Grab { .. }
                    | Input::Carry { .. }
                    | Input::Drop { .. }
                    | Input::HoldSmall
                    | Input::ChatHeight { .. }
            );
            #[cfg(windows)]
            if carried || matches!(input, Input::Desktop(_) | Input::Lost) {
                stride.clear();
            }
            roaming.hear(input);
            tell_app(&app, roaming.take_requests());
            if !carried {
                continue;
            }
        } else {
            let now = Instant::now();
            #[cfg(windows)]
            if !stride.is_empty() {
                // Skip missed frames if the desktop was busy.
                let ready = stride.partition_point(|&(due, _)| due <= now);
                if let Some((_, frame)) = stride.drain(..ready).next_back() {
                    if let Some(window) = app.get_webview_window(LABEL) {
                        move_window(&window, frame);
                    }
                }
                if now < next_step {
                    continue;
                }
            }
            if now >= next_look {
                roaming.look();
                next_look = now + LOOK_EVERY;
            }
            if now >= next_load {
                roaming.sense_load();
                next_load = now + LOAD_EVERY;
            }
            roaming.follow_pointer();
            if let Some((due, frame)) = settle {
                if now >= due {
                    settle = None;
                    let current = roaming.shown.as_ref().map(|shown| shown.frame);
                    if current == Some(frame) {
                        if let Some(window) = app.get_webview_window(LABEL) {
                            move_window(&window, frame);
                        }
                    }
                }
            }
            if let Some(output) = roaming.due_move(now) {
                if let Some(window) = app.get_webview_window(LABEL) {
                    move_to_output(&window, &output);
                }
                roaming.arrived(&output);
            }
            next_step = now
                + if roaming.follows_pointer {
                    CARRY_STEP
                } else {
                    STEP
                };
        }
        if !roaming.active || roaming.held_by_magic(Instant::now()) {
            continue;
        }
        let shown = roaming.step();
        tell_app(&app, roaming.take_requests());
        let Some(shown) = shown else {
            continue;
        };
        let Some(window) = app.get_webview_window(LABEL) else {
            continue;
        };
        let last_frame = roaming.shown.as_ref().map(|shown| shown.frame);
        if last_frame != Some(shown.frame) {
            if debugging() {
                eprintln!(
                    "Pet mode debug: window to {}x{} at {},{} ({}; screen {}x{})",
                    shown.frame.width,
                    shown.frame.height,
                    shown.frame.left,
                    shown.frame.top,
                    shown.pet.act,
                    roaming.scene.width,
                    roaming.scene.height,
                );
            }
            let frame = shown.frame;
            #[cfg(windows)]
            let frame = {
                stride = walk_frames(last_frame, frame, shown.pet.act, next_step);
                if stride.is_empty() {
                    frame
                } else {
                    stride.remove(0).1
                }
            };
            place(&window, last_frame, frame);
            if settle_after_resize(last_frame, shown.frame) {
                settle = Some((Instant::now() + SETTLE, shown.frame));
            }
        }
        if roaming.shown.as_ref() != Some(&shown) {
            let _ = app.emit_to(LABEL, "pet", &shown);
        }
        let shape = roaming.wanted_shape(&shown);
        if roaming.shape.as_ref() != Some(&shape) {
            set_shape(&window, shape.clone());
            roaming.shape = Some(shape);
        }
        roaming.shown = Some(shown);
    }
}

/// The processor's busy and total time so far, from `/proc/stat` on Linux
/// and the kernel's counters on a Mac.
pub(crate) fn cpu_ticks() -> Option<(u64, u64)> {
    #[cfg(target_os = "macos")]
    let ticks = alwaysbot_layer::macos::cpu_ticks();
    #[cfg(not(target_os = "macos"))]
    let ticks = std::fs::read_to_string("/proc/stat")
        .ok()
        .and_then(|text| strain::parse_cpu(&text));
    ticks
}

/// The shares of memory and swap in use, from `/proc/meminfo` on Linux and
/// the kernel's memory pressure figure on a Mac.
pub(crate) fn memory_use() -> Option<(f64, f64)> {
    #[cfg(target_os = "macos")]
    let used = alwaysbot_layer::macos::memory();
    #[cfg(not(target_os = "macos"))]
    let used = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| strain::parse_memory(&text));
    used
}

/// Puts the pet's layer window on the GTK monitor that matches `output`,
/// found by its place in the layout, else by its model; the desktop
/// decides when none matches. The window is shown again there.
#[cfg(not(target_os = "linux"))]
fn move_to_output(_window: &WebviewWindow, output: &Output) {
    // The Mac port moves the window to the display's frame here.
    eprintln!(
        "Pet mode: moving the pet to {} is not available on this system yet.",
        output.name
    );
}

/// Puts the pet's layer window on the GTK monitor that matches `output`,
/// found by its place in the layout, else by its model; the desktop
/// decides when none matches. The window is shown again there.
#[cfg(target_os = "linux")]
fn move_to_output(window: &WebviewWindow, output: &Output) {
    if !crate::control::on_wayland() {
        return;
    }
    let target = window.clone();
    let output = output.clone();
    let _ = window.run_on_main_thread(move || {
        use gtk::prelude::{Cast, MonitorExt, WidgetExt};
        let Ok(gtk_window) = target.gtk_window() else {
            return;
        };
        let monitors: Vec<gtk::gdk::Monitor> = gtk::gdk::Display::default()
            .map(|display| {
                (0..display.n_monitors())
                    .filter_map(|at| display.monitor(at))
                    .collect()
            })
            .unwrap_or_default();
        let (x, y) = (output.x.round() as i32, output.y.round() as i32);
        let monitor = monitors
            .iter()
            .find(|m| {
                let area = m.geometry();
                (area.x() - x).abs() <= 1 && (area.y() - y).abs() <= 1
            })
            .or_else(|| {
                monitors.iter().find(|m| {
                    !output.model.is_empty() && m.model().as_deref() == Some(output.model.as_str())
                })
            });
        let window: &gtk::Window = gtk_window.upcast_ref();
        window.hide();
        if let Err(e) = alwaysbot_layer::set_monitor(window, monitor) {
            eprintln!("Pet mode: could not move the pet to {}: {e}", output.name);
        }
        window.show();
    });
}

/// Passes what the pet's touch commands ask for to the engine.
fn tell_app(app: &AppHandle, requests: Vec<Command>) {
    for command in requests {
        app.state::<crate::Link>().tell(command);
    }
}

/// How long after a change of size the X11 window is moved once more.
const SETTLE: Duration = Duration::from_millis(150);

/// Whether the window must be moved again a moment after this change. On
/// X11 a window that shrinks and moves down in one go (the chat closing)
/// can keep its old top: the window manager (GNOME's, at least) handles
/// the move while the window still has its old height, which would reach
/// below the screen, and holds it up there. Sent again once the new size
/// has taken, the move lands. Layer windows on Wayland are placed another
/// way and are left alone.
fn settle_after_resize(last: Option<Frame>, frame: Frame) -> bool {
    let Some(last) = last else {
        return false;
    };
    let resized = (last.width, last.height) != (frame.width, frame.height);
    resized && !crate::control::on_wayland() && cfg!(target_os = "linux")
}

/// Moves the window without changing its size.
fn move_window(window: &WebviewWindow, frame: Frame) {
    let _ = window.set_position(LogicalPosition::new(
        f64::from(frame.left),
        f64::from(frame.top),
    ));
}

/// Moves and sizes the pet's window.
fn place(window: &WebviewWindow, last: Option<Frame>, frame: Frame) {
    let resized = last.is_none_or(|last| (last.width, last.height) != (frame.width, frame.height));
    #[cfg(target_os = "linux")]
    if crate::control::on_wayland() {
        crate::native::place_on_layer(window, resized, frame);
        return;
    }
    if resized {
        let _ = crate::fix_size(window, (f64::from(frame.width), f64::from(frame.height)));
    }
    move_window(window, frame);
}

/// Lets clicks through everywhere except where the pet and its chat are.
fn set_shape(window: &WebviewWindow, shape: Shape) {
    let areas = match shape {
        Shape::Everything => None,
        Shape::Only(areas) => Some(
            areas
                .iter()
                .map(|area| Area {
                    x: area.x,
                    y: area.y,
                    width: area.width,
                    height: area.height,
                })
                .collect(),
        ),
    };
    let _ = crate::native::set_click_areas(window, areas);
}

/// The size of the screen the pet starts on, in logical pixels, and on X11
/// where that screen is.
fn screen_of(app: &AppHandle, wayland: bool) -> Result<((f64, f64), Option<X11Screen>), String> {
    let monitor = match app.primary_monitor().map_err(|e| e.to_string())? {
        Some(monitor) => monitor,
        None => app
            .available_monitors()
            .map_err(|e| e.to_string())?
            .into_iter()
            .next()
            .ok_or("no screen was found")?,
    };
    let scale = monitor.scale_factor();
    let (position, size) = (monitor.position(), monitor.size());
    let logical = (
        f64::from(size.width) / scale,
        f64::from(size.height) / scale,
    );
    // Room the desktop keeps at the bottom, such as a Mac's Dock: the
    // difference between the screen and the part apps may use.
    let work = monitor.work_area();
    let floor_margin = (f64::from(position.y) + f64::from(size.height)
        - (f64::from(work.position.y) + f64::from(work.size.height)))
        / scale;
    let x11 = (!wayland).then_some(X11Screen {
        x: f64::from(position.x),
        y: f64::from(position.y),
        scale,
        width: logical.0,
        height: logical.1,
        floor_margin: floor_margin.max(0.0),
    });
    Ok((logical, x11))
}

/// Opens the pet's window, or shows it again. Exactly one of `shown` and
/// `failed` is called: `shown` once the pet's window is really on screen,
/// `failed` with the reason when this desktop cannot have it. Either may
/// run before this returns (when called on the GTK thread) or after it.
/// An `Err` means neither was called.
pub fn open(
    app: &AppHandle,
    title: &str,
    shown: impl FnOnce() + Send + 'static,
    failed: impl FnOnce(String) + Send + 'static,
) -> Result<(), String> {
    let wayland = crate::control::on_wayland();
    let (screen, x11) = screen_of(app, wayland)?;
    let link = app.state::<PetLink>();
    if let Some(window) = app.get_webview_window(LABEL) {
        window.show().map_err(|e| e.to_string())?;
        link.tell(Input::Start {
            screen,
            x11,
            fresh: false,
        });
        shown();
        return Ok(());
    }
    let size = LogicalSize::new(BOX_WIDTH, ROAMING_HEIGHT);
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("pet.html".into()))
        .title(title)
        .decorations(false)
        .transparent(true)
        // Files and links dropped from other programs arrive as the
        // window's drop event (drop.js takes them); selected text still
        // reaches the page.
        .shadow(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .resizable(true)
        .focused(false)
        .visible(false)
        .inner_size(size.width, size.height)
        .build()
        .map_err(|e| e.to_string())?;
    // Hyprland closes a layer window whose monitor is unplugged. The pet
    // keeps its window and goes to a monitor that is there.
    if wayland {
        let lost = app.clone();
        window.on_window_event(move |event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                lost.state::<PetLink>().tell(Input::Lost);
            }
        });
    }
    let app = app.clone();
    let target = window.clone();
    window
        .run_on_main_thread(move || {
            let result = (|| {
                crate::native::make_overlay(&target, wayland)?;
                target.show().map_err(|e| e.to_string())
            })();
            match result {
                Ok(()) => {
                    app.state::<PetLink>().tell(Input::Start {
                        screen,
                        x11,
                        fresh: true,
                    });
                    shown();
                }
                Err(reason) => {
                    let _ = target.destroy();
                    failed(reason);
                }
            }
        })
        .map_err(|e| e.to_string())
}

pub fn close(app: &AppHandle) {
    app.state::<PetLink>().tell(Input::Stop);
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.hide();
    }
}

/// The monitors the pet can be put on, by name, for the settings window.
/// Empty where the desktop does not say (anything but Hyprland).
#[tauri::command]
pub async fn pet_outputs() -> Vec<String> {
    tauri::async_runtime::spawn_blocking(|| {
        desk::hyprland_outputs()
            .into_iter()
            .map(|output| output.name)
            .collect()
    })
    .await
    .unwrap_or_default()
}

/// The chosen character, or `id` for a preview, as the page draws it. The
/// pet's own page asks without an id; its size goes to the pet's thread.
#[tauri::command]
pub fn character(link: State<'_, PetLink>, id: Option<String>) -> Result<Spec, String> {
    let (paths, config) = crate::load_config()?;
    let preview = id.is_some();
    let pack = character::chosen(&paths, id.as_deref().unwrap_or(&config.bot.character));
    if preview {
        return Ok(pack.spec());
    }
    link.tell(told(&pack, config.bot.pet_size));
    link.tell(guests(&paths, &pack, config.bot.pet_size));
    Ok(drawn(&pack, config.bot.pet_size))
}

/// The user's characters other than `pack`, who may visit, at `size`.
pub fn guests(paths: &Paths, pack: &character::Pack, size: PetSize) -> Input {
    let (packs, _) = character::available(paths);
    Input::Guests(
        packs
            .iter()
            .filter(|other| other.id != pack.id)
            .map(|other| Guest {
                id: other.id.clone(),
                size: other.size().scaled(size.scale()),
            })
            .collect(),
    )
}

/// What the pet's thread is told about `pack` drawn at `size`.
pub fn told(pack: &character::Pack, size: PetSize) -> Input {
    let scale = size.scale();
    Input::Character(pack.size().scaled(scale), pack.repertoire(), scale)
}

/// What the pet's page draws for `pack` at `size`.
fn drawn(pack: &character::Pack, size: PetSize) -> Spec {
    Spec {
        scale: size.scale(),
        ..pack.spec()
    }
}

/// Shows the character in `config` on the pet at the pet size there,
/// after the settings changed.
pub fn show_character(app: &AppHandle, paths: &Paths, id: &str, size: PetSize) {
    let pack = character::chosen(paths, id);
    app.state::<PetLink>().tell(told(&pack, size));
    app.state::<PetLink>().tell(guests(paths, &pack, size));
    let _ = app.emit_to(LABEL, "character", drawn(&pack, size));
}

#[tauri::command]
pub fn pet_grab(
    link: State<'_, PetLink>,
    x: f64,
    y: f64,
    grip_x: Option<f64>,
    grip_y: Option<f64>,
) {
    let grip = grip_x.zip(grip_y);
    link.tell(Input::Grab { x, y, grip });
}

/// The pointer moved over the pet with no button down.
#[tauri::command]
pub fn pet_hover(link: State<'_, PetLink>, x: f64, y: f64) {
    if x.is_finite() && y.is_finite() {
        link.tell(Input::Hover { x, y });
    }
}

/// A click on the pet's body that did not carry it.
#[tauri::command]
pub fn pet_poke(link: State<'_, PetLink>, ms: f64) {
    link.tell(Input::Poke { held_ms: ms });
}

#[tauri::command]
pub fn pet_carry(link: State<'_, PetLink>, x: f64, y: f64) {
    link.tell(Input::Carry { x, y });
}

#[tauri::command]
pub fn pet_drop(link: State<'_, PetLink>, vx: Option<f64>, vy: Option<f64>, pressed: Option<bool>) {
    let speed = (vx.unwrap_or(0.0), vy.unwrap_or(0.0));
    link.tell(Input::Drop {
        speed,
        pressed: pressed.unwrap_or(false),
    });
}

/// The page found that the window did not grow to the screen for a
/// carried pet; `detail` says what it saw.
#[tauri::command]
pub fn pet_hold_small(link: State<'_, PetLink>, detail: String) {
    eprintln!(
        "Pet mode: the pet's window did not grow to the whole screen when picked up \
         ({detail}); carrying it in its small window instead."
    );
    link.tell(Input::HoldSmall);
}

/// Whether the pet's page should report what it does, and the line it
/// reports when it should.
#[tauri::command]
pub fn pet_log(text: Option<String>) -> bool {
    let on = debugging();
    if let (true, Some(text)) = (on, text) {
        eprintln!("Pet mode debug: {text}");
    }
    on
}

/// `ALWAYSBOT_PET_DEBUG=1` prints where the pet's window goes and what the
/// page sees while the pet is carried.
/// What the pet did over the last while, for a debug line every ten
/// minutes: the share of time in each act and how many tricks it started.
#[derive(Default)]
struct Tally {
    since: Option<Instant>,
    steps: std::collections::BTreeMap<&'static str, u32>,
    started: std::collections::BTreeMap<&'static str, u32>,
    last: &'static str,
}

impl Tally {
    const EVERY: Duration = Duration::from_secs(600);
    /// Acts that are not tricks: counted for time only.
    const PLAIN: [&'static str; 10] = [
        "stand", "walk", "sit", "sleep", "fall", "land", "climb", "attend", "held", "hide",
    ];

    /// Counts one step; returns the summary once ten minutes are up.
    fn count(&mut self, act: &'static str, now: Instant) -> Option<String> {
        let since = *self.since.get_or_insert(now);
        *self.steps.entry(act).or_default() += 1;
        if act != self.last && !Self::PLAIN.contains(&act) {
            *self.started.entry(act).or_default() += 1;
        }
        self.last = act;
        if now.saturating_duration_since(since) < Self::EVERY {
            return None;
        }
        let total: u32 = self.steps.values().sum::<u32>().max(1);
        let mut shares: Vec<(&str, u32)> = self.steps.iter().map(|(a, n)| (*a, *n)).collect();
        shares.sort_by_key(|share| std::cmp::Reverse(share.1));
        let time = shares
            .iter()
            .map(|(act, n)| format!("{act} {}%", n * 100 / total))
            .collect::<Vec<_>>()
            .join(", ");
        let tricks = if self.started.is_empty() {
            "none".to_string()
        } else {
            self.started
                .iter()
                .map(|(act, n)| format!("{act} x{n}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        *self = Self {
            last: act,
            ..Self::default()
        };
        Some(format!("time: {time}; tricks started: {tricks}"))
    }
}

fn debugging() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("ALWAYSBOT_PET_DEBUG").is_some_and(|v| v != "0"))
}

/// The pet's page has loaded: a pet that waits for it may appear.
#[tauri::command]
pub fn pet_ready(link: State<'_, PetLink>, still: Option<bool>) {
    link.tell(Input::PageReady {
        still: still.unwrap_or(false),
    });
}

/// The pet's page has played its puff and the pet is gone.
#[tauri::command]
pub fn pet_vanished(link: State<'_, PetLink>) {
    link.leaving.done();
}

#[tauri::command]
pub fn pet_panel(link: State<'_, PetLink>, area: Option<Area>) {
    link.tell(Input::Panel(area));
}

#[tauri::command]
pub fn pet_chat(link: State<'_, PetLink>, open: bool) {
    link.tell(Input::Chat(open));
}

/// Something is held over the pet or in its hands: it stands still.
#[tauri::command]
pub fn pet_catching(link: State<'_, PetLink>, on: bool) {
    link.tell(Input::Catching(on));
}

/// The user resized the chat: `height` is its panel's height, `None` for
/// the usual size. Once they let go, the height is remembered.
#[tauri::command]
pub fn pet_chat_height(link: State<'_, PetLink>, height: Option<f64>, dragging: bool) {
    let height = height.map(|height| height.round().max(f64::from(CHAT_MIN)) as i32);
    link.tell(Input::ChatHeight { height, dragging });
    if !dragging {
        if let Ok(paths) = Paths::discover() {
            remember_chat_height(&paths.home, height);
        }
    }
}

/// The chat height the user chose last, if they chose one.
#[tauri::command]
pub fn pet_chat_height_saved(link: State<'_, PetLink>) -> Option<i32> {
    let height = Paths::discover()
        .ok()
        .and_then(|paths| remembered_chat_height(&paths.home));
    link.tell(Input::ChatHeight {
        height,
        dragging: false,
    });
    height
}

/// After how many quiet minutes the page puts the chat away; 0 is never.
#[tauri::command]
pub fn pet_chat_auto_hide() -> u8 {
    crate::load_config().map_or(0, |(_, config)| config.bot.pet_chat_minutes())
}

/// Tells the pet's page after how many quiet minutes to put the chat away.
pub fn tell_chat_auto_hide(app: &AppHandle, minutes: u8) {
    let _ = app.emit_to(LABEL, "pet-chat-auto-hide", minutes);
}

/// Remembers the chat's height in a file of its own, like the mode below:
/// a window size is not configuration, and older builds should not see it.
fn remember_chat_height(home: &std::path::Path, height: Option<i32>) {
    let file = home.join("pet-chat-height");
    let _ = match height {
        Some(height) => std::fs::write(file, format!("{height}\n")),
        None => std::fs::remove_file(file),
    };
}

fn remembered_chat_height(home: &std::path::Path) -> Option<i32> {
    std::fs::read_to_string(home.join("pet-chat-height"))
        .ok()?
        .trim()
        .parse::<i32>()
        .ok()
        .map(|height| height.max(CHAT_MIN))
}

/// Remembers whether the bot starts as a pet. Kept in a file of its own so
/// the configuration file stays readable by builds without pet mode.
/// A pet that roams through XWayland in a Wayland session is remembered as
/// `pet-x11`, so the next start goes on XWayland by itself.
pub fn remember(home: &std::path::Path, on: bool) {
    let mode = mode_word(on, crate::control::on_xwayland());
    let _ = alwaysbot_core::private::write(&home.join("desktop-mode"), format!("{mode}\n"));
}

/// Remembers pet mode on XWayland, for a restart that goes there (see
/// `restart.rs`) from a copy that runs on Wayland itself.
pub fn remember_pet_on_xwayland(home: &std::path::Path) -> std::io::Result<()> {
    let mode = mode_word(true, true);
    alwaysbot_core::private::write(&home.join("desktop-mode"), format!("{mode}\n"))
}

fn mode_word(pet: bool, xwayland: bool) -> &'static str {
    match (pet, xwayland) {
        (false, _) => "face",
        (true, false) => "pet",
        (true, true) => "pet-x11",
    }
}

fn read_mode(home: &std::path::Path) -> String {
    std::fs::read_to_string(home.join("desktop-mode"))
        .map(|mode| mode.trim().to_string())
        .unwrap_or_default()
}

pub fn remembered(home: &std::path::Path) -> bool {
    matches!(read_mode(home).as_str(), "pet" | "pet-x11")
}

/// How the bot starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    Pet,
    Window,
    /// In the window, though a new install would start as the pet: why not.
    WindowBecause(String),
}

/// As the pet or in its window: what the user had last, and the pet on a
/// new install, unless `unfit` says why this desktop would show it badly.
pub fn first_look(remembered: bool, new_install: bool, unfit: Option<String>) -> Start {
    match (remembered, new_install, unfit) {
        (true, _, _) | (false, true, None) => Start::Pet,
        (false, true, Some(reason)) => Start::WindowBecause(reason),
        (false, false, _) => Start::Window,
    }
}

/// Whether the pet last roamed through XWayland, so this start should too.
/// Never on Hyprland or Sway: there an XWayland pet is an ordinary window,
/// which they tile, and the overlay layer is on offer. One start with
/// `--x11` must not leave the pet in a tile on every later one.
pub fn starts_on_xwayland(home: &std::path::Path, tiler: Option<Compositor>) -> bool {
    tiler.is_none() && read_mode(home) == "pet-x11"
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_tally_sums_up_ten_minutes() {
        let start = Instant::now();
        let mut tally = Tally::default();
        assert_eq!(tally.count("walk", start), None);
        assert_eq!(tally.count("perform", start), None);
        assert_eq!(tally.count("perform", start), None);
        assert_eq!(tally.count("sit", start), None);
        let summary = tally.count("knock", start + Tally::EVERY).unwrap();
        assert!(summary.contains("perform 40%"), "{summary}");
        assert!(
            summary.contains("tricks started: knock x1, perform x1"),
            "{summary}"
        );
        assert_eq!(tally.count("walk", start + Tally::EVERY), None);
    }
    use super::*;

    const SCREEN: (f64, f64) = (1920.0, 1080.0);

    #[cfg(windows)]
    #[test]
    fn short_walks_keep_their_deadline_and_finish_at_the_exact_pixel() {
        let end = Instant::now() + STEP;
        let start = Frame::around(500, 1032, Size::ROBOT.height, SCREEN, None);
        for dx in [-4, -3, -2, 2, 3, 4] {
            let target = Frame {
                left: start.left + dx,
                ..start
            };
            let frames = walk_frames(Some(start), target, "walk", end);
            assert_eq!(frames[0].0, end - STEP);
            assert_eq!(frames.last().unwrap().1, target);
            let mut left = start.left;
            for (time, frame) in frames {
                assert!(time < end);
                assert!((1..=2).contains(&((frame.left - left) * dx.signum())));
                left = frame.left;
            }
            assert!(walk_frames(Some(start), target, "held", end).is_empty());
            let moved = Frame {
                top: start.top - 1,
                ..target
            };
            assert!(walk_frames(Some(start), moved, "walk", end).is_empty());
        }
    }

    /// A pet on a screen, with puffs on, and no desktop to ask.
    fn roaming_with_puffs() -> Roaming {
        Roaming {
            desk: Some(Box::new(desk::Blind)),
            magic_on: true,
            leaving: Some(Arc::new(Leaving::default())),
            ..Roaming::default()
        }
    }

    /// Takes a step as the pet's thread does, and keeps what was shown.
    fn show(roaming: &mut Roaming) -> Shown {
        let shown = roaming.step().expect("a pet on a screen is shown");
        roaming.shown = Some(shown.clone());
        shown
    }

    fn start(roaming: &mut Roaming, fresh: bool) {
        roaming.hear(Input::Start {
            screen: SCREEN,
            x11: None,
            fresh,
        });
    }

    /// A desktop with two monitors whose state the test changes.
    struct TwoMonitors(Arc<Mutex<Vec<Output>>>);

    impl Desk for TwoMonitors {
        fn look(&mut self) -> Option<desk::Sighting> {
            Some(desk::Sighting::default())
        }
        fn name(&self) -> &'static str {
            "two monitors"
        }
        fn outputs(&self) -> Vec<Output> {
            self.0.lock().unwrap().clone()
        }
    }

    fn monitor(name: &str, x: f64, focused: bool, workspace: i64) -> Output {
        Output {
            id: x as i64,
            name: name.to_string(),
            x,
            y: 0.0,
            width: 1280.0,
            height: 720.0,
            focused,
            workspace: Some(workspace),
            model: String::new(),
        }
    }

    fn on_two_monitors() -> (Roaming, Arc<Mutex<Vec<Output>>>) {
        let shared = Arc::new(Mutex::new(vec![
            monitor("eDP-1", 0.0, true, 1),
            monitor("DP-1", 1280.0, false, 2),
        ]));
        let mut roaming = Roaming {
            desk: Some(Box::new(TwoMonitors(Arc::clone(&shared)))),
            ..roaming_with_puffs()
        };
        roaming.hear(Input::PageReady { still: false });
        start(&mut roaming, false);
        roaming.magic = None;
        roaming.look();
        show(&mut roaming);
        (roaming, shared)
    }

    #[test]
    fn the_pet_is_simply_there_on_the_focused_monitor_with_no_puff_or_wait() {
        let (mut roaming, shared) = on_two_monitors();
        assert_eq!(roaming.placement.current.as_deref(), Some("eDP-1"));
        assert!(
            roaming.moving.is_none(),
            "it starts where the window opened"
        );
        {
            let mut monitors = shared.lock().unwrap();
            monitors[0].focused = false;
            monitors[1].focused = true;
        }
        roaming.look();
        let shown = show(&mut roaming);
        assert_eq!(shown.magic, None, "no puff for a desktop switch");
        let output = roaming
            .due_move(Instant::now())
            .expect("it goes at once, with no wait");
        roaming.arrived(&output);
        assert_eq!(roaming.placement.current.as_deref(), Some("DP-1"));
        assert_eq!((roaming.scene.width, roaming.scene.height), (1280.0, 720.0));
        let shown = show(&mut roaming);
        assert_eq!(shown.magic, None, "and none when it is there");
        assert_ne!(shown.pet.act, "fall", "it stands, it does not drop in");
    }

    #[test]
    fn a_pet_that_stays_hides_on_other_workspaces() {
        let (mut roaming, shared) = on_two_monitors();
        roaming.hear(Input::Placement(alwaysbot_core::placement::PetConfig {
            workspace: alwaysbot_core::placement::WorkspaceChoice::Stay,
            ..Default::default()
        }));
        roaming.look();
        assert!(!show(&mut roaming).pet.hidden);
        shared.lock().unwrap()[0].workspace = Some(7);
        roaming.look();
        assert!(show(&mut roaming).pet.hidden);
        shared.lock().unwrap()[0].workspace = Some(1);
        roaming.look();
        assert!(!show(&mut roaming).pet.hidden);
    }

    #[test]
    fn a_page_that_loads_late_is_told_everything_again() {
        let mut roaming = Roaming {
            magic_on: false,
            ..roaming_with_puffs()
        };
        start(&mut roaming, true);
        // No puff to wait for: the pet is sent before the page listens.
        show(&mut roaming);
        assert!(roaming.shown.is_some());
        roaming.hear(Input::PageReady { still: false });
        assert!(roaming.shown.is_none(), "the next step sends it all again");
        assert!(roaming.shape.is_none(), "and the window's click areas");
    }

    #[test]
    fn a_new_pet_appears_in_a_puff_once_its_page_listens() {
        let mut roaming = roaming_with_puffs();
        start(&mut roaming, true);
        // The page still loads: nothing is shown it could miss.
        assert!(roaming.held_by_magic(Instant::now()));
        roaming.hear(Input::PageReady { still: false });
        assert!(!roaming.held_by_magic(Instant::now()));
        let shown = show(&mut roaming);
        let magic = shown.magic.expect("the puff is shown with the pet");
        assert_eq!(magic.kind, "appear");
        // It stands still in the smoke, then goes about its business.
        assert!(roaming.held_by_magic(Instant::now()));
        assert!(!roaming.held_by_magic(Instant::now() + APPEAR));
        assert_eq!(show(&mut roaming).magic, None);
    }

    #[test]
    fn a_page_that_never_says_it_listens_does_not_keep_the_pet_away() {
        let mut roaming = roaming_with_puffs();
        start(&mut roaming, true);
        assert!(!roaming.held_by_magic(Instant::now() + PAGE_LOAD));
        assert_eq!(
            show(&mut roaming).magic.map(|magic| magic.kind),
            Some("appear")
        );
    }

    #[test]
    fn a_pet_shown_again_appears_at_once_and_each_puff_is_new() {
        let mut roaming = roaming_with_puffs();
        start(&mut roaming, true);
        roaming.hear(Input::PageReady { still: false });
        let first = show(&mut roaming).magic.unwrap();
        roaming.hear(Input::Stop);
        start(&mut roaming, false);
        assert!(!roaming.held_by_magic(Instant::now()));
        let again = show(&mut roaming).magic.unwrap();
        assert_eq!(again.kind, "appear");
        assert_ne!(again.take, first.take);
    }

    #[test]
    fn without_puffs_or_with_reduced_motion_the_pet_just_shows() {
        let mut off = Roaming {
            magic_on: false,
            ..roaming_with_puffs()
        };
        start(&mut off, true);
        assert!(!off.held_by_magic(Instant::now()));
        assert_eq!(show(&mut off).magic, None);

        let mut still = roaming_with_puffs();
        start(&mut still, true);
        still.hear(Input::PageReady { still: true });
        assert!(!still.held_by_magic(Instant::now()));
        assert_eq!(show(&mut still).magic, None);
    }

    #[test]
    fn on_quit_the_pet_vanishes_and_moves_no_more() {
        let mut roaming = roaming_with_puffs();
        start(&mut roaming, true);
        roaming.hear(Input::PageReady { still: false });
        show(&mut roaming);
        roaming.hear(Input::Vanish);
        // The page hears of the puff once; then the pet holds still, and
        // clicks go through it.
        assert!(!roaming.held_by_magic(Instant::now()));
        let shown = show(&mut roaming);
        assert_eq!(shown.magic.map(|magic| magic.kind), Some("vanish"));
        assert_eq!(roaming.wanted_shape(&shown), Shape::Only(Vec::new()));
        assert!(roaming.held_by_magic(Instant::now() + Duration::from_secs(60)));
        // Picking it up as it goes does nothing.
        roaming.hear(Input::Grab {
            x: 10.0,
            y: 10.0,
            grip: None,
        });
        assert_ne!(roaming.pet.as_ref().map(|pet| pet.view().act), Some("held"));
    }

    #[test]
    fn a_pet_that_is_not_showing_lets_the_app_quit_at_once() {
        let mut roaming = roaming_with_puffs();
        let leaving = Arc::clone(roaming.leaving.as_ref().unwrap());
        leaving.begin();
        roaming.hear(Input::Vanish);
        let began = Instant::now();
        leaving.wait(Duration::from_secs(5));
        assert!(began.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn quitting_waits_for_the_puff_but_never_long() {
        // Never begun: no wait at all.
        let leaving = Arc::new(Leaving::default());
        let began = Instant::now();
        leaving.wait(Duration::from_secs(5));
        assert!(began.elapsed() < Duration::from_millis(100));

        // Done from the page's side: the wait ends then.
        leaving.begin();
        let page = Arc::clone(&leaving);
        let done = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            page.done();
        });
        let began = Instant::now();
        leaving.wait(Duration::from_secs(5));
        assert!(began.elapsed() < Duration::from_secs(2));
        done.join().unwrap();

        // Never done: it gives up in time.
        let stuck = Leaving::default();
        stuck.begin();
        let began = Instant::now();
        stuck.wait(Duration::from_millis(80));
        let waited = began.elapsed();
        assert!(waited >= Duration::from_millis(70) && waited < Duration::from_secs(2));
    }

    #[test]
    fn the_gap_between_pet_and_chat_takes_clicks_too() {
        let pet = Rect::new(122.0, 176.0, 76.0, 104.0);
        let above = Rect::new(10.0, 20.0, 300.0, 148.0);
        assert_eq!(bridge(pet, above), Some(Rect::new(122.0, 168.0, 76.0, 8.0)));
        let below = Rect::new(10.0, 288.0, 300.0, 150.0);
        assert_eq!(bridge(pet, below), Some(Rect::new(122.0, 280.0, 76.0, 8.0)));
        assert_eq!(bridge(pet, Rect::new(0.0, 200.0, 10.0, 10.0)), None);
    }

    #[test]
    fn a_new_install_starts_as_the_pet_and_others_as_they_were() {
        let unfit = || Some("no compositor".to_string());
        assert_eq!(first_look(false, true, None), Start::Pet);
        assert_eq!(first_look(false, false, None), Start::Window);
        assert_eq!(first_look(false, false, unfit()), Start::Window);
        assert_eq!(first_look(true, false, None), Start::Pet);
        // Someone who chose the pet keeps it.
        assert_eq!(first_look(true, false, unfit()), Start::Pet);
        assert_eq!(
            first_look(false, true, unfit()),
            Start::WindowBecause("no compositor".to_string())
        );
    }

    #[test]
    fn a_setup_in_the_terminal_starts_the_app_as_the_pet() {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        paths.start_as_pet().unwrap();
        assert!(remembered(home.path()));
        assert!(!starts_on_xwayland(home.path(), None));
    }

    #[test]
    fn a_desktop_that_would_tile_the_pet_never_starts_it_on_xwayland_again() {
        let home = tempfile::tempdir().unwrap();
        remember_pet_on_xwayland(home.path()).unwrap();
        assert!(remembered(home.path()));
        assert!(starts_on_xwayland(home.path(), None));
        for tiler in [Compositor::Hyprland, Compositor::Sway] {
            assert!(!starts_on_xwayland(home.path(), Some(tiler)));
        }
    }

    #[test]
    fn the_mode_is_remembered() {
        let home = tempfile::tempdir().unwrap();
        assert!(!remembered(home.path()));
        remember(home.path(), true);
        assert!(remembered(home.path()));
        remember(home.path(), false);
        assert!(!remembered(home.path()));
    }

    #[test]
    fn the_window_sits_over_the_pet_with_room_above() {
        let frame = Frame::around(1000, 1080, Size::ROBOT.height, SCREEN, None);
        assert_eq!(
            frame,
            Frame {
                left: 840,
                top: 800,
                width: 320,
                height: 280,
                below: false,
                chat_room: 1080 - 104 - CHAT_EXTRA,
            }
        );
        // Opening the chat makes room above.
        let frame = Frame::around(1000, 1080, Size::ROBOT.height, SCREEN, Some(0));
        assert_eq!((frame.top, frame.height, frame.below), (610, 470, false));
    }

    #[test]
    fn a_large_pet_gets_as_much_more_room_above_it() {
        let usual = Frame::around(1000, 1080, Size::ROBOT.height, SCREEN, None);
        let large = Size::ROBOT.scaled(PetSize::Large.scale());
        let frame = Frame::around(1000, 1080, large.height, SCREEN, None);
        let more = (large.height - Size::ROBOT.height).round() as i32;
        assert_eq!(frame.height, usual.height + more);
        let small = Size::ROBOT.scaled(PetSize::Small.scale());
        let frame = Frame::around(1000, 1080, small.height, SCREEN, None);
        assert_eq!((frame.top, frame.height), (usual.top, usual.height));
        let chatting = Frame::around(1000, 1080, large.height, SCREEN, Some(0));
        let usual_chat = Frame::around(1000, 1080, Size::ROBOT.height, SCREEN, Some(0));
        assert_eq!(chatting.height, usual_chat.height + more);
    }

    /// A pet standing on the screen, gestures on or off, the bot busy or not.
    /// The pet's seed in touch tests: it stands on the ground after its
    /// first three seconds, so it can be stroked.
    const TOUCH_SEED: u64 = 1;

    fn touchable(gestures: bool, busy: bool) -> Roaming {
        let mut roaming = Roaming {
            desk: Some(Box::new(desk::Blind)),
            leaving: Some(Arc::new(Leaving::default())),
            seed: Some(TOUCH_SEED),
            ..Roaming::default()
        };
        start(&mut roaming, false);
        roaming.hear(Input::Gestures(gestures));
        roaming.hear(bot(busy, false));
        for _ in 0..3 * STEPS_PER_SECOND {
            roaming.step();
        }
        roaming.take_requests();
        roaming
    }

    fn bot(busy: bool, quiet: bool) -> Input {
        Input::Bot {
            asleep: false,
            quiet,
            busy,
            trick: None,
            mood: "neutral",
            music: false,
            video: false,
            playing: false,
            asking: false,
        }
    }

    #[test]
    fn while_the_bot_asks_permission_the_pet_stays_put() {
        let mut roaming = Roaming::default();
        assert_eq!(roaming.mind(), Mind::Free);
        let mut asking = bot(false, false);
        if let Input::Bot { asking, .. } = &mut asking {
            *asking = true;
        }
        roaming.hear(asking);
        assert_eq!(roaming.mind(), Mind::Attending);
        roaming.hear(bot(false, false));
        assert_eq!(roaming.mind(), Mind::Free);
    }

    fn grab(roaming: &mut Roaming, x: f64, y: f64) {
        roaming.hear(Input::Grab { x, y, grip: None });
    }

    fn shake(roaming: &mut Roaming) {
        for i in 0..12 {
            std::thread::sleep(Duration::from_millis(15));
            let x = if i % 2 == 0 { 560.0 } else { 440.0 };
            roaming.hear(Input::Carry { x, y: 600.0 });
        }
    }

    #[test]
    fn shaken_while_busy_it_stops_the_bot_and_otherwise_gets_dizzy() {
        let mut roaming = touchable(true, true);
        grab(&mut roaming, 500.0, 600.0);
        shake(&mut roaming);
        let asked = roaming.take_requests();
        assert!(matches!(asked.as_slice(), [Command::Cancel]), "{asked:?}");
        assert_eq!(roaming.step().unwrap().pet.touch, Some("hush"));

        // Nothing to stop: the old surprise, and nothing asked of the app.
        let mut roaming = touchable(true, false);
        grab(&mut roaming, 500.0, 600.0);
        shake(&mut roaming);
        assert!(roaming.take_requests().is_empty());
        assert_eq!(roaming.step().unwrap().pet.mood, Some("dizzy"));

        // Gestures off: dizzy even while busy.
        let mut roaming = touchable(false, true);
        grab(&mut roaming, 500.0, 600.0);
        shake(&mut roaming);
        assert!(roaming.take_requests().is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn hard_throws_slide_down_either_wall_without_turning_on_do_not_disturb() {
        for vx in [-2600.0, 2600.0] {
            let mut roaming = touchable(true, false);
            roaming.hear(Input::Grab {
                x: 960.0,
                y: 500.0,
                grip: Some((0.0, 0.0)),
            });
            roaming.hear(Input::Drop {
                speed: (vx, -100.0),
                pressed: false,
            });
            let mut hit = false;
            let mut slid = false;
            for _ in 0..10 * STEPS_PER_SECOND {
                let view = roaming.step().unwrap().pet;
                match view.act {
                    "splat" => hit = true,
                    "slide" => {
                        assert!(hit);
                        slid = true;
                    }
                    "land" => break,
                    _ => {}
                }
            }
            assert!(slid);
            assert_eq!(roaming.pet.as_ref().and_then(Pet::parked), None);
            assert!(roaming.take_requests().is_empty());
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn a_flick_hides_it_with_do_not_disturb_until_it_is_picked_up() {
        let mut roaming = touchable(true, false);
        grab(&mut roaming, 960.0, 500.0);
        roaming.hear(Input::Drop {
            speed: (2600.0, -100.0),
            pressed: false,
        });
        let asked = roaming.take_requests();
        assert!(
            matches!(asked.as_slice(), [Command::Dnd(true)]),
            "{asked:?}"
        );
        roaming.hear(bot(false, true));
        let mut last = None;
        for _ in 0..10 * STEPS_PER_SECOND {
            last = roaming.step();
        }
        assert_eq!(last.unwrap().pet.act, "hide");
        // Picked up again: do-not-disturb goes off with it.
        grab(&mut roaming, 1900.0, 1000.0);
        let asked = roaming.take_requests();
        assert!(
            matches!(asked.as_slice(), [Command::Dnd(false)]),
            "{asked:?}"
        );
    }

    #[test]
    fn ordinary_throws_and_fast_throws_with_gestures_off_still_fly() {
        // An ordinary throw is still a throw, and with gestures off a flick
        // is one too.
        for (gestures, speed) in [(true, (900.0, -100.0)), (false, (2600.0, -100.0))] {
            let mut roaming = touchable(gestures, false);
            grab(&mut roaming, 960.0, 500.0);
            roaming.hear(Input::Drop {
                speed,
                pressed: false,
            });
            assert!(roaming.take_requests().is_empty());
            assert_eq!(roaming.step().unwrap().pet.act, "thrown");
        }
    }

    #[test]
    fn gently_setting_it_in_a_corner_still_requests_do_not_disturb() {
        let mut roaming = touchable(true, false);
        roaming.hear(Input::Grab {
            x: 30.0,
            y: 1070.0,
            grip: Some((0.0, 0.0)),
        });
        roaming.hear(Input::Drop {
            speed: (10.0, 0.0),
            pressed: false,
        });
        assert_eq!(
            roaming.pet.as_ref().and_then(Pet::parked),
            Some(Parked::Corner(touch::Side::Left))
        );
        assert!(matches!(
            roaming.take_requests().as_slice(),
            [Command::Dnd(true)]
        ));
    }

    #[test]
    fn put_away_under_do_not_disturb_it_leaves_it_on() {
        let mut roaming = touchable(true, false);
        roaming.hear(bot(false, true));
        // Held by the feet and set down in the bottom left corner.
        roaming.hear(Input::Grab {
            x: 30.0,
            y: 1070.0,
            grip: Some((0.0, 0.0)),
        });
        roaming.hear(Input::Drop {
            speed: (0.0, 0.0),
            pressed: false,
        });
        assert_eq!(
            roaming.pet.as_ref().and_then(Pet::parked),
            Some(Parked::Corner(touch::Side::Left))
        );
        assert!(roaming.take_requests().is_empty());
        grab(&mut roaming, 30.0, 900.0);
        assert!(roaming.take_requests().is_empty());
    }

    #[test]
    fn a_quick_click_pokes_and_a_stroke_purrs() {
        let mut roaming = touchable(true, false);
        roaming.hear(Input::Poke { held_ms: 1200.0 });
        assert!(roaming.take_requests().is_empty());
        roaming.hear(Input::Poke { held_ms: 120.0 });
        let asked = roaming.take_requests();
        assert!(matches!(asked.as_slice(), [Command::Poke]), "{asked:?}");
        // Not while the chat is open: that click closes it.
        roaming.hear(Input::Chat(true));
        roaming.hear(Input::Poke { held_ms: 120.0 });
        assert!(roaming.take_requests().is_empty());
        roaming.hear(Input::Chat(false));

        let x = f64::from(roaming.step().unwrap().pet.x);
        // The pointer moves every 20 ms on a made-up clock, so a slow
        // machine cannot stretch the stroke past its time limits.
        let start = Instant::now();
        for i in 0..40u32 {
            let dx = if (i / 4) % 2 == 0 { 8.0 } else { -8.0 } * f64::from(i % 4);
            roaming.hover(x + dx, start + Duration::from_millis(20 * u64::from(i + 1)));
        }
        assert!(roaming.take_requests().is_empty(), "a stroke sends nothing");
        assert_eq!(roaming.step().unwrap().pet.touch, Some("purr"));
    }

    #[test]
    fn carried_hard_into_the_side_it_smacks_into_it_instead_of_hiding() {
        // Thrown hard at the side it is next to, or pressed into the side
        // (the page saw the pointer stop there), gestures on, near the
        // bottom corner: a splat, no do-not-disturb, not put away.
        for (x, speed, pressed) in [
            (1700.0, (2600.0, 0.0), false),
            (1900.0, (2600.0, 0.0), true),
            (1900.0, (900.0, 0.0), true),
            (20.0, (-2000.0, 50.0), true),
        ] {
            let mut roaming = touchable(true, false);
            // Held by the feet.
            roaming.hear(Input::Grab {
                x,
                y: 1050.0,
                grip: Some((0.0, 0.0)),
            });
            roaming.hear(Input::Drop { speed, pressed });
            let asked = roaming.take_requests();
            assert!(asked.is_empty(), "{x} {speed:?} {asked:?}");
            assert_eq!(roaming.pet.as_ref().and_then(Pet::parked), None);
            let acts: Vec<&str> = (0..STEPS_PER_SECOND)
                .filter_map(|_| roaming.step().map(|update| update.pet.act))
                .collect();
            assert!(acts.contains(&"splat"), "{x} {speed:?} {acts:?}");
        }
        // Pressed in only gently, it is set down there: a tuck.
        let mut roaming = touchable(true, false);
        roaming.hear(Input::Grab {
            x: 1900.0,
            y: 1050.0,
            grip: Some((0.0, 0.0)),
        });
        roaming.hear(Input::Drop {
            speed: (200.0, 0.0),
            pressed: true,
        });
        assert!(roaming.pet.as_ref().and_then(Pet::parked).is_some());
    }

    #[test]
    fn a_pointer_pressed_into_the_side_keeps_the_speed_it_arrived_with() {
        let start = Instant::now();
        let at = |ms: u64, x: f64| (start + Duration::from_millis(ms), x, 500.0);
        // Right at 2000 px/s, every 8 ms, until the side of a 1920 wide
        // screen stops it at 1919; then 200 ms more pushing on.
        let mut trail: std::collections::VecDeque<_> = std::collections::VecDeque::new();
        let mut x = 1400.0;
        let mut ms = 0;
        while ms <= 480 {
            trail.push_back(at(ms, x));
            x = f64::min(x + 16.0, 1919.0);
            ms += 8;
            if trail.len() > THROW_SAMPLES {
                trail.pop_front();
            }
        }
        assert_eq!(
            throw_speed(&trail),
            (0.0, 0.0),
            "the end alone shows nothing"
        );
        let (vx, _) = pressed_into_side(&trail, 1920.0).unwrap();
        assert!((vx - 2000.0).abs() < 200.0, "{vx}");
        // Held there for longer than a moment: set down, not thrown.
        let mut rested = trail.clone();
        for i in 1..=60 {
            rested.push_back(at(480 + i * 8, 1919.0));
            rested.pop_front();
        }
        assert_eq!(pressed_into_side(&rested, 1920.0), None);
        // Not at a side.
        let middle: std::collections::VecDeque<_> = (0..30)
            .map(|i| at(i * 8, 900.0 + f64::from(i as u32) * 16.0))
            .collect();
        assert_eq!(pressed_into_side(&middle, 1920.0), None);
        // At the left side, having come there moving left.
        let left: std::collections::VecDeque<_> = (0..40)
            .map(|i| at(i * 8, f64::max(400.0 - f64::from(i as u32) * 16.0, 0.0)))
            .collect();
        let (vx, _) = pressed_into_side(&left, 1920.0).unwrap();
        assert!((vx + 2000.0).abs() < 200.0, "{vx}");
    }

    #[test]
    fn a_throw_is_measured_from_the_last_moment_of_the_pointer() {
        let start = Instant::now();
        let at = |ms: u64, x: f64, y: f64| (start + Duration::from_millis(ms), x, y);
        // Slow at first, then a quick flick right and up, every 8 ms.
        let mut trail: std::collections::VecDeque<_> = (0..40)
            .map(|i| at(i * 8, f64::from(i as u32), 500.0))
            .collect();
        let base = 39.0;
        for i in 1..=13u32 {
            trail.push_back(at(
                312 + u64::from(i) * 8,
                base + f64::from(i) * 16.0,
                500.0 - f64::from(i) * 4.0,
            ));
        }
        let (vx, vy) = throw_speed(&trail);
        assert!(
            (vx - 2000.0).abs() < 150.0 && (vy + 500.0).abs() < 60.0,
            "{vx} {vy}"
        );

        // Held still for the last tenth of a second: no throw.
        let still: std::collections::VecDeque<_> =
            (0..30).map(|i| at(i * 8, 900.0, 400.0)).collect();
        assert_eq!(throw_speed(&still), (0.0, 0.0));

        // One misread point thousands of pixels off is left out.
        let mut glitch: std::collections::VecDeque<_> =
            (0..20).map(|i| at(i * 8, 900.0, 400.0)).collect();
        glitch.push_back(at(160, 6099.0, 1417.0));
        glitch.push_back(at(168, 900.0, 400.0));
        assert_eq!(throw_speed(&glitch), (0.0, 0.0));
        assert_eq!(throw_speed(&std::collections::VecDeque::new()), (0.0, 0.0));
    }

    #[test]
    fn a_parachute_gets_a_window_of_one_size_with_the_canopy_inside() {
        let scene = Scene {
            width: SCREEN.0,
            height: SCREEN.1,
            sees_windows: true,
            ..Scene::default()
        };
        let mut sizes = std::collections::BTreeSet::new();
        let mut floated = false;
        for seed in 1..=40 {
            let mut pet = Pet::new(&scene, seed);
            for _ in 0..60 {
                pet.step(&scene, Mind::Free);
            }
            pet.grab(900.0, 1040.0);
            pet.carry(900.0, 150.0);
            pet.drop_down();
            for _ in 0..(20 * STEPS_PER_SECOND) {
                let view = pet.step(&scene, Mind::Free);
                let Some(chute) = view.chute else { continue };
                floated = true;
                let frame = Frame::for_view(&view, Size::ROBOT.height, SCREEN, None);
                sizes.insert((frame.width, frame.height));
                let inside = |x: i32, y: i32| {
                    x >= frame.left
                        && x <= frame.left + frame.width
                        && y >= frame.top
                        && y <= frame.top + frame.height
                };
                assert!(inside(view.x, view.y), "{view:?} {frame:?}");
                let half = chute.width / 2;
                assert!(inside(chute.x - half, chute.y) && inside(chute.x + half, chute.y));
                // Clipped only by the top of the screen.
                assert!(chute.y - chute.height >= frame.top || frame.top == 0);
            }
        }
        assert!(floated);
        assert_eq!(sizes.len(), 1, "{sizes:?}");
    }

    #[test]
    fn a_stunt_gets_one_window_over_its_whole_stage() {
        let frame = Frame::spanning(Rect::new(-20.0, 0.0, 1200.0, 2000.0), SCREEN);
        assert_eq!((frame.left, frame.top), (0, 0));
        assert_eq!((frame.width, frame.height), (1180, 1080));
    }

    #[test]
    fn the_window_stays_on_the_screen() {
        let frame = Frame::around(10, 1080, Size::ROBOT.height, SCREEN, None);
        assert_eq!(frame.left, 0);
        let frame = Frame::around(1915, 1080, Size::ROBOT.height, SCREEN, None);
        assert_eq!(frame.left, 1600);
    }

    #[test]
    fn near_the_top_the_chat_goes_below_the_pet() {
        let frame = Frame::around(500, 300, Size::ROBOT.height, SCREEN, Some(0));
        assert!(frame.below);
        assert_eq!(frame.top, 300 - Size::ROBOT.height as i32 - HEADROOM);
        assert!(frame.top + frame.height <= 1080);
    }

    #[test]
    fn a_taller_chat_grows_the_window_up_to_the_screen_edge() {
        // Above the pet: the window grows upward, its bottom stays at the
        // pet's feet, and it stops at the top of the screen.
        let frame = Frame::around(1000, 1080, Size::ROBOT.height, SCREEN, Some(600));
        assert!(!frame.below);
        assert_eq!(frame.height, 600 + 104 + CHAT_EXTRA);
        assert_eq!(frame.top + frame.height, 1080);
        let frame = Frame::around(1000, 1080, Size::ROBOT.height, SCREEN, Some(5000));
        assert_eq!((frame.top, frame.height, frame.below), (0, 1080, false));
        // Below the pet: it grows downward and stops at the bottom.
        let frame = Frame::around(500, 300, Size::ROBOT.height, SCREEN, Some(5000));
        assert!(frame.below);
        assert_eq!(frame.top, 300 - 104 - HEADROOM);
        assert_eq!(frame.top + frame.height, 1080);
        assert_eq!(frame.chat_room, 1080 - frame.top - 104 - CHAT_EXTRA);
        // A short chat never makes the window smaller than usual.
        let frame = Frame::around(1000, 1080, Size::ROBOT.height, SCREEN, Some(10));
        assert_eq!(frame.height, CHATTING_HEIGHT as i32);
    }

    #[test]
    fn a_carried_pet_has_the_whole_screen_and_the_window_stays_put() {
        let scene = Scene {
            width: SCREEN.0,
            height: SCREEN.1,
            ..Scene::default()
        };
        let mut pet = Pet::sized(&scene, 7, Size::ROBOT);
        let walking = pet.step(&scene, Mind::Free);
        let roaming = Frame::for_view(&walking, Size::ROBOT.height, SCREEN, None);
        assert_eq!(roaming.width, BOX_WIDTH as i32);
        pet.grab(f64::from(walking.x), f64::from(walking.y) - 40.0);
        let mut frames = Vec::new();
        for (x, y) in [
            (10.0, 60.0),
            (960.0, 540.0),
            (1910.0, 1070.0),
            (1500.0, 5.0),
        ] {
            pet.carry(x, y);
            let held = pet.step(&scene, Mind::Free);
            frames.push(Frame::for_view(&held, Size::ROBOT.height, SCREEN, Some(0)));
        }
        let whole = Frame {
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
            below: true,
            chat_room: CHAT_MIN,
        };
        assert!(frames.iter().all(|frame| *frame == whole), "{frames:?}");
        // Where the window would not grow, a smaller one carries the pet; it
        // stays put for small moves and catches up when the pet nears an edge.
        let first = Frame::carrying(960, 540, Size::ROBOT.height, SCREEN, None);
        assert_eq!((first.width, first.height), (CARRY_WIDTH, CARRY_HEIGHT));
        let nudged = Frame::carrying(1000, 560, Size::ROBOT.height, SCREEN, Some(first));
        assert_eq!(nudged, first);
        let far = Frame::carrying(1500, 560, Size::ROBOT.height, SCREEN, Some(first));
        assert_ne!(far, first);
        assert!(far.left + CARRY_MARGIN <= 1500 && 1500 + CARRY_MARGIN <= far.left + far.width);
        let corner = Frame::carrying(5, 1080, Size::ROBOT.height, SCREEN, Some(far));
        assert_eq!((corner.left, corner.top + corner.height), (0, 1080));
        // Without the parachute, which has a window of its own.
        pet.set_extras(Extras {
            surprises: false,
            stunts: true,
            visitors: true,
            sweat: true,
        });
        pet.drop_down();
        let falling = pet.step(&scene, Mind::Free);
        let after = Frame::for_view(&falling, Size::ROBOT.height, SCREEN, None);
        assert_eq!(after.width, BOX_WIDTH as i32);
    }

    #[test]
    fn the_window_holds_still_while_the_chat_edge_is_dragged() {
        // Whatever height the chat is dragged to, the window already
        // reaches the screen's edge, and the pet's side stays where it is.
        for (x, y) in [(1000, 1080), (500, 300)] {
            let resting = Frame::around(x, y, Size::ROBOT.height, SCREEN, Some(0));
            let held = Frame::around(x, y, Size::ROBOT.height, SCREEN, Some(TALLEST_CHAT));
            assert_eq!(held.below, resting.below);
            assert_eq!(held.chat_room, resting.chat_room);
            if held.below {
                assert_eq!((held.top, held.top + held.height), (resting.top, 1080));
            } else {
                assert_eq!((held.top, held.top + held.height), (0, y));
            }
        }
    }

    #[test]
    fn a_taller_chat_never_moves_it_to_the_other_side() {
        // Room for the usual chat above, not for a tall one: the chat stays
        // above and gets as tall as fits.
        let frame = Frame::around(500, 600, Size::ROBOT.height, SCREEN, Some(900));
        assert!(!frame.below);
        assert_eq!((frame.top, frame.height), (0, 600));
        assert_eq!(frame.chat_room, 600 - 104 - CHAT_EXTRA);
    }

    #[test]
    fn the_chat_height_is_remembered() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(remembered_chat_height(home.path()), None);
        remember_chat_height(home.path(), Some(420));
        assert_eq!(remembered_chat_height(home.path()), Some(420));
        remember_chat_height(home.path(), None);
        assert_eq!(remembered_chat_height(home.path()), None);
    }
}
