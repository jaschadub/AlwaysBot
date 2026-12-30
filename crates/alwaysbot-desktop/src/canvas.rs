//! The canvas window: answers stay on it as sheets, beside sheets from this
//! computer, ones that keep fetching (`alwaysbot_brain::feeds`) and the
//! user's own notes and lists (`alwaysbot_core::canvas`).
//!
//! The window is the switch. While it is open a long answer lands on it
//! instead of the Info Sheet, and the brain is told what makes a good
//! sheet; while it is closed nothing changes. The page only draws and
//! reports what the user did. Permission questions are never answered
//! here: they stay in the bot's own chat.
//!
//! It is a window like the Info Sheet: without a frame, beside the bot, and
//! resized from the page. The bot stays where it is and says its replies
//! there; the canvas has no second one.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use alwaysbot_brain::feeds as fetching;
use alwaysbot_brain::watch::{Bridge, Days};
use alwaysbot_core::canvas::arrange;
use alwaysbot_core::canvas::ask::{self, Ask, Place};
use alwaysbot_core::canvas::board::{Board, Origin, Page, Sheet, Shelf};
use alwaysbot_core::canvas::boards::{self, Boards};
use alwaysbot_core::canvas::chart;
use alwaysbot_core::canvas::compose;
use alwaysbot_core::canvas::facts::{self, Item, Load, Topic};
use alwaysbot_core::canvas::feeds::{self, Feed, Fetched, Offer, Trouble};
use alwaysbot_core::canvas::glance::{self, Glance};
use alwaysbot_core::canvas::item::monitor::{self, Monitor};
use alwaysbot_core::canvas::item::Check;
use alwaysbot_core::canvas::layout::{self, Rect};
use alwaysbot_core::canvas::look::{self, Changes, Wish};
use alwaysbot_core::canvas::means::{self, Brain, Means};
use alwaysbot_core::canvas::music::{Card, Part};
use alwaysbot_core::canvas::since::{self, Seen};
use alwaysbot_core::canvas::surface::{Slot, Surface};
use alwaysbot_core::handed::{Handed, Kind};
use alwaysbot_core::paths::Paths;
use alwaysbot_core::reach::Reach;
use alwaysbot_core::watches::Watch;
use alwaysbot_core::{activity, hours, strain, Config};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::engine::{ChatEvent, Command};

pub mod items;
pub mod music;
pub mod panels;
pub mod tiling;

const LABEL: &str = "canvas";
const TITLE: &str = "AlwaysBot canvas";
/// How often a sheet being written is drawn again.
const DRAW_EVERY: Duration = Duration::from_millis(90);
/// Samples of the processor kept for its line.
const MAX_SAMPLES: usize = 90;
/// How long to wait after a fetch that failed, in seconds, unless the
/// service named a time.
const AFTER_TROUBLE: i64 = 120;
/// How often the marks for "what is new" are saved, in seconds, for an app
/// that is ended with the canvas open.
const MARK_EVERY: i64 = 300;
/// What was fetched this lately is not fetched again on request.
const FRESH: i64 = 10;

/// Read by the engine, which has no window to ask.
static OPEN: AtomicBool = AtomicBool::new(false);
/// A look is shown and waits to be kept.
static TRYING: AtomicBool = AtomicBool::new(false);

/// The user's boards, for reading what is said about them.
static BOARDS: Mutex<Boards> = Mutex::new(Boards {
    names: Vec::new(),
    open: 0,
});

/// Whether the canvas window is open.
pub fn is_open() -> bool {
    OPEN.load(Ordering::Relaxed)
}

/// What the user wrote about just now.
#[derive(Default)]
struct Talk {
    /// The last address, which a later "it" can mean.
    address: Option<(Check, Instant)>,
    /// What the last message began to look after; "put it on the canvas"
    /// is about that.
    monitor: Option<Monitor>,
}

static TALK: Mutex<Talk> = Mutex::new(Talk {
    address: None,
    monitor: None,
});
/// How long an address is what "it" means.
const TALKED_OF: Duration = Duration::from_secs(30 * 60);

/// A request to look after an address, in the light of the ones before.
/// `only_asking` leaves no trace of it: the words are still being typed.
fn monitored(text: &str, place: Place, only_asking: bool) -> Option<Monitor> {
    let mut talk = TALK.lock().unwrap_or_else(|e| e.into_inner());
    if only_asking {
        let last = talk.address.as_ref();
        let last = last.filter(|(_, at)| at.elapsed() < TALKED_OF);
        return monitor::asked(text, last.map(|(check, _)| check));
    }
    let before = talk.monitor.take();
    if let Some(check) = monitor::address(text) {
        talk.address = Some((check, Instant::now()));
    }
    let last = talk.address.as_ref();
    let last = last.filter(|(_, at)| at.elapsed() < TALKED_OF);
    let mut found = monitor::asked(text, last.map(|(check, _)| check));
    if found.is_none() && ask::understand(text, place) == Some(Ask::Last) {
        found = before.map(|before| Monitor {
            card: true,
            ..before
        });
    }
    let mut found = found?;
    found.card |= place.on_canvas || place.open;
    talk.monitor = Some(found.clone());
    Some(found)
}

/// Does what an answer to `ask` promises, and says it.
pub fn answer(ask: &Ask) -> String {
    let monitor = match ask {
        Ask::Monitor(monitor) => monitor,
        Ask::On(_, ask) | Ask::To(_, _, ask) => return answer(ask),
        ask => return line(ask),
    };
    let kept = Paths::discover()
        .map_err(|e| e.to_string())
        .and_then(|paths| crate::watches::keep(&paths, Watch::monitor(monitor, now())));
    match kept {
        Ok(_) => monitor.line(),
        Err(why) => sentence(&why),
    }
}

/// What a message in the chat, or something said aloud, wants of the
/// canvas.
pub fn wanted(text: &str) -> Option<Ask> {
    let place = Place {
        on_canvas: false,
        open: is_open(),
        trying: TRYING.load(Ordering::Relaxed),
    };
    let named = text.to_lowercase().contains("canvas");
    understand(text, place, named, false)
}

/// What `text` wants, the tools the user turned on included.
/// `may_name_a_tool` is unset for words that are not about the canvas, and
/// `only_asking` is set while they are still being typed.
fn understand(text: &str, place: Place, may_name_a_tool: bool, only_asking: bool) -> Option<Ask> {
    if place.on_canvas || place.open {
        if let Some(ask) = items::to_a_named_one(text, place.on_canvas) {
            return Some(ask);
        }
    }
    if let Some(monitor) = monitored(text, place, only_asking) {
        return Some(Ask::Monitor(monitor));
    }
    let boards = BOARDS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(wish) = boards.understand(text, place.on_canvas, place.open) {
        return Some(Ask::Board(wish));
    }
    let kanban = text.to_lowercase().contains("kanban");
    if place.on_canvas || place.open || may_name_a_tool || kanban {
        if let Some((board, rest)) = boards.landing(text) {
            // Read as if it were for the canvas, which it is.
            let ask = on_open_board(&format!("{rest} on the canvas"), place, true);
            return ask.map(|ask| Ask::On(board, Box::new(ask)));
        }
    }
    on_open_board(text, place, may_name_a_tool).or_else(|| {
        // Nothing else is called that.
        let name = boards.names.iter();
        let mut name = name.filter(|name| name.to_lowercase() == text.trim().to_lowercase());
        let name = name.next().filter(|_| place.on_canvas)?;
        Some(Ask::Board(boards::Wish::Switch(name.clone())))
    })
}

fn on_open_board(text: &str, place: Place, may_name_a_tool: bool) -> Option<Ask> {
    let ask = ask::understand(text, place);
    if place.open && matches!(ask, None | Some(Ask::Write { .. })) && items::shapes_front(text) {
        return Some(Ask::Shape(text.to_string()));
    }
    // "Add the volume to this card" is for the brain to work out, on the
    // card and not as an answer.
    let of_a_card = || {
        let lower = text.to_lowercase();
        ["this card", "the card", "that card", "this sheet"]
            .iter()
            .any(|name| lower.contains(name))
    };
    if place.open && ask.is_none() && of_a_card() && is_a_change(text) && items::in_front() {
        return Some(Ask::Shape(text.to_string()));
    }
    if !may_name_a_tool || !matches!(ask, None | Some(Ask::Write { .. })) {
        return ask;
    }
    let subject = ask::subject(text);
    if items::known(&subject).is_some() {
        return Some(Ask::Item(subject));
    }
    match feeds::named(&subject, &offers()) {
        Some(offer) => Some(Ask::Live(offer.feed.clone())),
        None => ask,
    }
}

/// Whether the words sound like a change to something that is there.
fn is_a_change(text: &str) -> bool {
    const VERBS: &[&str] = &[
        "make",
        "show",
        "add",
        "remove",
        "without",
        "with",
        "use",
        "change",
        "put",
        "hide",
        "sort",
        "order",
        "group",
        "only",
        "in",
        "as",
        "turn",
        "swap",
        "replace",
        "include",
        "leave",
        "draw",
        "label",
        "highlight",
        "round",
        "no",
        "more",
        "fewer",
        "less",
        "split",
        "call",
        "rename",
        "update",
        "refresh",
        "drop",
        "take",
        "switch",
        "set",
        "color",
    ];
    let lower = text.to_lowercase();
    let mut words = lower
        .split_whitespace()
        .skip_while(|word| matches!(*word, "please" | "can" | "could" | "you" | "now" | "also"));
    !text.trim_end().ends_with('?') && words.next().is_some_and(|word| VERBS.contains(&word))
}

/// What words typed on the canvas come to.
#[derive(Debug, Clone, PartialEq)]
enum Typed {
    Ask(Ask),
    /// A change to this item, with words of its own.
    Change(String),
    /// A change to it that the brain has to work out.
    Work(String),
    /// A question about this sheet, which goes along.
    About(String),
    /// Watch a number.
    Limit,
    /// For the bot, as if typed in its chat.
    Talk,
}

/// Reads what was typed on the canvas. `picked` is the sheet the user has
/// selected, which the words are about first of all.
fn typed(app: &AppHandle, text: &str, picked: Option<&str>, only_asking: bool) -> Typed {
    let place = Place {
        on_canvas: true,
        open: true,
        trying: TRYING.load(Ordering::Relaxed),
    };
    if let Some(done) = picked.and_then(|id| about_picked(app, text, id)) {
        return done;
    }
    let ask = understand(text, place, true, only_asking);
    if let Some(id) = picked {
        let may_be = matches!(ask, None | Some(Ask::Write { .. }));
        let (item, askable) = state(app).map_or((false, false), |state| {
            let sheet = state.shelf.board().sheet(id);
            let may = sheet.is_some_and(|sheet| state.sheet(sheet).can_ask);
            (state.is_item(id), may)
        });
        if may_be && item && is_a_change(text) {
            return Typed::Work(id.to_string());
        }
        let lower = format!(" {} ", text.to_lowercase().replace(['?', ',', '.'], " "));
        let names_it = [" this ", " it ", " the card ", " these ", " that "]
            .iter()
            .any(|name| lower.contains(name));
        if ask.is_none() && askable && names_it {
            return Typed::About(id.to_string());
        }
    }
    match ask {
        Some(ask) => Typed::Ask(ask),
        None if limit(text).is_some() => Typed::Limit,
        None => Typed::Talk,
    }
}

/// What the words change on the selected sheet, when that is plain.
fn about_picked(app: &AppHandle, text: &str, id: &str) -> Option<Typed> {
    if state(app)?.can_shape(id, text) {
        return Some(Typed::Change(id.to_string()));
    }
    let plain = text.trim().trim_end_matches(['.', '!']).to_lowercase();
    // "Bigger" and "to the left" are enough on a selected card.
    let sized = ["", "make it ", "move it "]
        .iter()
        .find_map(|start| arrange::understand(&format!("{start}{plain}")));
    if let Some(arrange) = sized {
        return Some(Typed::Ask(Ask::Arrange(arrange)));
    }
    let whole = ["canvas", "everything", "all", "whole"];
    match look::understand(text)? {
        look::Said::Look(mut wish) => {
            wish.this_sheet = !plain.split(' ').any(|word| whole.contains(&word));
            Some(Typed::Ask(Ask::Look(wish)))
        }
        look::Said::MustStay => Some(Typed::Ask(Ask::MustStay)),
    }
}

/// The user's tools that can be a sheet.
fn offers() -> Vec<Offer> {
    Paths::discover()
        .map(|paths| fetching::offers(&paths, &Bridge::new(&paths.home)))
        .unwrap_or_default()
}

/// Said when the sheets cannot be laid side by side.
const NO_ROOM: &str = "There is no room for them all side by side, so they stand in rows. \
    Roll some up, or make the window larger.";

/// An answer on its way onto a sheet.
struct Stream {
    id: String,
    text: String,
    drawn: Instant,
    /// The chats already have a line that names its sheet.
    named: bool,
}

/// The last reading of a topic.
struct Reading {
    at: i64,
    items: Vec<Item>,
}

/// What a live sheet's feed, or an item's source, brought.
struct Brought<T> {
    /// When it was last fetched well, and that.
    at: i64,
    fetched: Option<T>,
    /// Why the last try brought nothing.
    trouble: Option<String>,
    /// When to fetch again.
    next: i64,
    /// The service asked to be left alone until then.
    held: i64,
    fetching: bool,
}

impl<T> Default for Brought<T> {
    fn default() -> Self {
        Self {
            at: 0,
            fetched: None,
            trouble: None,
            next: 0,
            held: 0,
            fetching: false,
        }
    }
}

impl<T> Brought<T> {
    /// `every` is how long this is good for, in seconds.
    fn take(&mut self, every: i64, result: Result<T, Trouble>, now: i64) {
        self.fetching = false;
        match result {
            Ok(fetched) => {
                self.at = now;
                self.next = now + every;
                self.fetched = Some(fetched);
                self.trouble = None;
            }
            Err(Trouble { why, wait }) => {
                self.next = now + wait.unwrap_or(AFTER_TROUBLE);
                self.held = wait.map_or(0, |wait| now + wait);
                self.trouble = Some(why);
            }
        }
    }

    /// The user asked to fetch now.
    fn hurry(&mut self, now: i64) {
        if now - self.at >= FRESH && now >= self.held {
            self.next = now;
        }
    }
}

/// What the user missed.
struct Away {
    before: Seen,
    /// The sheets they have looked at since.
    seen: std::collections::BTreeSet<String>,
}

pub struct Canvas(Mutex<State>);

struct State {
    shelf: Shelf,
    paths: Paths,
    /// The part of the page sheets may lie on.
    room: Rect,
    stream: Option<Stream>,
    /// The last answer, and the one coming in, for "put that on the
    /// canvas".
    answer: String,
    coming: String,
    /// Who wrote the last answer, and whether off this computer.
    answered: (String, bool),
    /// The next line the bot says is about the canvas, not an answer.
    aside: bool,
    /// The bot waits for a yes or no in its chat, which nothing typed here
    /// may give.
    asking: bool,
    /// How the canvas was when the user last saw it, a while ago.
    away: Option<Away>,
    /// When the marks for the next time were saved.
    marked: i64,
    /// The sheet that is open while the others are small, in a window with
    /// no room for places.
    opened: Option<String>,
    private: bool,
    readings: BTreeMap<Topic, Reading>,
    brought: BTreeMap<Feed, Brought<Fetched>>,
    making: items::Making,
    /// The calendar is being read.
    reading_day: bool,
    ticks: Option<(u64, u64)>,
    samples: Vec<f64>,
}

fn state(app: &AppHandle) -> Option<MutexGuard<'_, State>> {
    let canvas = app.try_state::<Canvas>()?;
    Some(canvas.inner().0.lock().unwrap_or_else(|e| e.into_inner()))
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Loads the canvas and starts what keeps its sheets fresh while the
/// window is open.
pub fn start(app: &AppHandle, paths: &Paths) {
    app.manage(Canvas(Mutex::new(State {
        shelf: Shelf::open(&paths.home),
        paths: paths.clone(),
        room: Rect::new(0.0, 0.0, 1080.0, 600.0),
        stream: None,
        answer: String::new(),
        coming: String::new(),
        answered: (String::new(), false),
        aside: false,
        asking: false,
        away: None,
        marked: 0,
        opened: None,
        private: alwaysbot_core::memory::private_at(&paths.memory()),
        readings: BTreeMap::new(),
        brought: BTreeMap::new(),
        making: items::Making::new(&paths.home),
        reading_day: false,
        ticks: None,
        samples: Vec::new(),
    })));
    if let Some(state) = state(app) {
        state.note_front();
    }
    let app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        if is_open() {
            freshen(&app);
        }
    });
}

/// Opens the window, or brings it forward.
pub fn open(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    if let Some(mut state) = state(app) {
        state.come_back();
    }
    let work = app
        .get_webview_window("main")
        .and_then(|window| crate::work_height(&window));
    let size = Paths::discover()
        .map(|paths| WindowSize::load(&paths.home))
        .unwrap_or_default()
        .clamped(work);
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("canvas.html".into()))
        .title("AlwaysBot canvas")
        .inner_size(size.width, size.height);
    let window = if tiling::on_opening() {
        window.min_inner_size(tiling::SMALLEST.0, tiling::SMALLEST.1)
    } else {
        // As for the Info Sheet: a window that is always exactly its own
        // size is floated by tiling desktops, and resized from the page.
        window
            .min_inner_size(size.width, size.height)
            .max_inner_size(size.width, size.height)
    };
    let built = window
        .resizable(true)
        .maximizable(false)
        .decorations(false)
        .transparent(true)
        .build();
    match built {
        Ok(window) => {
            OPEN.store(true, Ordering::Relaxed);
            if let Some(place) = crate::sheet::beside_the_bot(app, size.width, size.height) {
                // Desktops that place windows themselves (Wayland) ignore this.
                let _ = window.set_position(place);
            }
            // The user asked for it. A Mac leaves a new window of an app
            // that is not in front behind the others.
            let _ = window.set_focus();
            let app = app.clone();
            window.on_window_event(move |event| {
                if let WindowEvent::Destroyed = event {
                    OPEN.store(false, Ordering::Relaxed);
                    if let Some(mut state) = state(&app) {
                        state.mark_seen();
                        state.away = None;
                    }
                    panels::forget_copies();
                }
            });
        }
        Err(e) => eprintln!("The canvas could not open: {e}"),
    }
}

/// Changes the canvas, saves it and draws it.
fn change<R>(app: &AppHandle, change: impl FnOnce(&mut State) -> R) -> Option<R> {
    let (out, view) = {
        let mut state = state(app)?;
        let out = change(&mut state);
        state.note_front();
        (out, state.view())
    };
    let _ = app.emit_to(LABEL, "canvas", view);
    Some(out)
}

impl State {
    fn board<R>(&mut self, change: impl FnOnce(&mut Board) -> R) -> R {
        self.shelf.change(change)
    }

    /// A new sheet, kept out of the file while the conversation is private.
    fn add(
        &mut self,
        title: &str,
        origin: Origin,
        make: impl FnOnce(&str) -> Option<Surface>,
    ) -> Result<String, String> {
        let private = self.private;
        self.board(|board| {
            let id = board.add(title, origin, make, now())?;
            if let Some(sheet) = board.sheet_mut(&id) {
                sheet.private = private;
            }
            Ok(id)
        })
    }

    fn show(&mut self, topics: &[Topic]) -> Result<String, String> {
        let private = self.private;
        let before: Vec<String> = self.names();
        let id = self.board(|b| b.show_topics(&facts::title(topics), topics, now()))?;
        if !before.contains(&id) {
            self.board(|board| {
                if let Some(sheet) = board.sheet_mut(&id) {
                    sheet.private = private;
                }
            });
        }
        // What is there already is drawn at once; the rest follows.
        self.fill(&id);
        Ok(id)
    }

    /// Puts a sheet that keeps fetching `feed` in front.
    fn show_live(&mut self, feed: &Feed) -> Result<(), String> {
        let private = self.private;
        let (id, new) = self.board(|board| {
            let (id, new) = board.show_feed(feed, now())?;
            if let Some(sheet) = board.sheet_mut(&id).filter(|_| new) {
                sheet.private = private;
            }
            Ok::<_, String>((id, new))
        })?;
        if new {
            // Once for the sheet, not each time it is fetched again.
            let reach = match feed {
                Feed::Weather { .. }
                | Feed::Issues { .. }
                | Feed::Builds { .. }
                | Feed::News { .. } => Reach::Cloud,
                Feed::Home => Reach::MyServer,
                _ => Reach::ThisComputer,
            };
            let kind = match (reach, feed) {
                (Reach::ThisComputer, Feed::Tool { .. }) => activity::Kind::Tool,
                (Reach::ThisComputer, _) => activity::Kind::Read,
                _ => activity::Kind::Tool,
            };
            let entry = activity::Entry::new(kind, "put a live sheet up")
                .target(feed.source().to_string())
                .allowed_by(activity::AllowedBy::YouAsked)
                .reach(reach);
            activity::record(&self.paths, entry);
        }
        self.fill_live(&id);
        Ok(())
    }

    /// The canvas opens again: after a while away, what is new is told.
    fn come_back(&mut self) {
        let before = Seen::load(&self.paths.home);
        let long = before.at > 0 && now() - before.at >= since::AWAY;
        self.away = long.then(|| Away {
            before,
            seen: Default::default(),
        });
        self.marked = now();
    }

    /// Whether what the sheet shows was read by now.
    fn is_there(&self, sheet: &Sheet) -> bool {
        match &sheet.origin {
            Origin::Computer { topics } => topics.iter().all(|t| self.readings.contains_key(t)),
            Origin::Live { feed } => {
                let brought = self.brought.get(feed);
                brought.is_some_and(|b| b.fetched.is_some())
            }
            Origin::Item { .. } => self.has_value(&sheet.id),
            _ => true,
        }
    }

    /// Keeps a mark of every sheet, for telling what is new the next time.
    fn mark_seen(&mut self) {
        let old = Seen::load(&self.paths.home);
        let mut marks: BTreeMap<String, since::Mark> = BTreeMap::new();
        for (id, mark) in old.marks {
            // Those on other boards, and those not read this time.
            if self.shelf.board().sheet(&id).is_some() {
                marks.insert(id, mark);
            }
        }
        for sheet in &self.shelf.board().sheets {
            if !self.is_there(sheet) {
                continue;
            }
            match since::mark(sheet) {
                Some(mark) => marks.insert(sheet.id.clone(), mark),
                None => marks.remove(&sheet.id),
            };
        }
        self.marked = now();
        let seen = Seen { at: now(), marks };
        if let Err(e) = seen.save(&self.paths.home) {
            eprintln!("could not remember what was seen on the canvas: {e}");
        }
    }

    /// What is new on the sheet since the user was here.
    fn news(&self, sheet: &Sheet) -> Option<String> {
        let away = self.away.as_ref()?;
        if away.seen.contains(&sheet.id) || !self.is_there(sheet) {
            return None;
        }
        since::news(away.before.marks.get(&sheet.id)?, sheet)
    }

    /// Whether the sheets stand in rows, for want of room.
    fn in_rows(&self) -> bool {
        self.room.w < layout::NARROW || self.shelf.board().shown(self.room).1
    }

    /// Whether the sheet is drawn in its small form. In rows only one of
    /// many is open.
    fn is_small(&self, sheet: &Sheet) -> bool {
        let board = self.shelf.board();
        let many = board.sheets.iter().filter(|sheet| !sheet.rolled).count() > 3;
        if sheet.small || !many || !self.in_rows() {
            return sheet.small;
        }
        let there = self.opened.as_deref().filter(|id| board.has(id));
        let open = there.or(board.front().map(|front| front.id.as_str()));
        open != Some(sheet.id.as_str())
    }

    fn feed(&self, id: &str) -> Option<Feed> {
        match &self.shelf.board().sheet(id)?.origin {
            Origin::Live { feed } => Some(feed.clone()),
            _ => None,
        }
    }

    /// Puts what was last fetched on the sheet `id`.
    fn fill_live(&mut self, id: &str) {
        let Some(feed) = self.feed(id) else {
            return;
        };
        let brought = self.brought.get(&feed);
        let fetched = brought.and_then(|b| b.fetched.as_ref());
        let title = fetched
            .and_then(|f| f.title.clone())
            .unwrap_or_else(|| feed.title());
        let items = match (fetched, brought.and_then(|b| b.trouble.as_ref())) {
            (Some(fetched), _) => fetched.items.clone(),
            (None, trouble) => {
                let text = trouble.map_or("One moment…".to_string(), |why| sentence(why));
                vec![(title.clone(), Slot::Text { text })]
            }
        };
        let there = fetched.is_some();
        let surface = facts::sheet(id, &title, items);
        self.board(|board| match there {
            true => board.fill(id, surface, now()),
            false => board.fill_meanwhile(id, surface, now()),
        });
    }

    /// The feeds to fetch now: on a sheet that is open, and due. Each is
    /// marked as being fetched.
    fn due(&mut self) -> Vec<Feed> {
        let shown: Vec<Feed> = self
            .shelf
            .board()
            .sheets
            .iter()
            .filter(|sheet| !sheet.rolled)
            .filter_map(|sheet| match &sheet.origin {
                Origin::Live { feed } => Some(feed.clone()),
                _ => None,
            })
            .collect();
        let mut due = Vec::new();
        for feed in shown {
            let brought = self.brought.entry(feed.clone()).or_default();
            if !brought.fetching && brought.next <= now() {
                brought.fetching = true;
                due.push(feed);
            }
        }
        due
    }

    fn names(&self) -> Vec<String> {
        let sheets = &self.shelf.board().sheets;
        sheets.iter().map(|sheet| sheet.id.clone()).collect()
    }

    fn topics(&self, id: &str) -> Vec<Topic> {
        match self.shelf.board().sheet(id).map(|sheet| &sheet.origin) {
            Some(Origin::Computer { topics }) => topics.clone(),
            _ => Vec::new(),
        }
    }

    /// Puts the last readings on the sheet `id`.
    fn fill(&mut self, id: &str) {
        let topics = self.topics(id);
        let mut items = Vec::new();
        for topic in &topics {
            match self.readings.get(topic) {
                Some(reading) => items.extend(reading.items.clone()),
                None => items.push((
                    topic.title().to_string(),
                    Slot::Text {
                        text: "One moment…".to_string(),
                    },
                )),
            }
        }
        let surface = facts::sheet(id, &facts::title(&topics), items);
        self.board(|board| board.fill(id, surface, now()));
    }

    /// The canvas as the page draws it.
    fn view(&self) -> View {
        let board = self.shelf.board();
        let front = board.front().map(|sheet| sheet.id.clone());
        let news: Vec<String> = board.sheets.iter().filter_map(|s| self.news(s)).collect();
        let since = self.away.as_ref().and_then(|away| {
            let at = chrono::DateTime::from_timestamp(away.before.at, 0)?;
            since::line(
                at.with_timezone(&chrono::Local),
                chrono::Local::now(),
                &news,
            )
        });
        View {
            since,
            boards: board
                .names()
                .into_iter()
                .zip(board.counts())
                .map(|(name, sheets)| Tab { name, sheets })
                .collect(),
            board: board.at(),
            sheets: board.sheets.iter().map(|sheet| self.sheet(sheet)).collect(),
            front,
            look: Dressed::new(board.looks.shown(None)),
            trial: board.looks.trial.as_ref().map(|trial| Trial {
                words: trial.words.clone(),
                sheet: trial.sheet.clone(),
                seconds: (trial.until - now()).max(0),
            }),
            closed: board.can_bring_back(),
            closed_board: board.brings_back_board(),
            private: self.private,
            crowded: board.shown(self.room).1,
            room: self.room,
        }
    }

    /// Whether `topic` is yet to be read. How busy the processor is, and
    /// its line, take a few looks.
    fn waits_for(&self, topic: Topic) -> bool {
        let first_looks =
            topic == Topic::Computer && self.ticks.is_some() && self.samples.len() < 2;
        first_looks || !self.readings.contains_key(&topic)
    }

    fn sheet(&self, sheet: &Sheet) -> SheetView {
        let topics = match &sheet.origin {
            Origin::Computer { topics } => topics.as_slice(),
            _ => &[],
        };
        let live = match &sheet.origin {
            Origin::Live { feed } => Some((feed, self.brought.get(feed))),
            _ => None,
        };
        let brought = live.and_then(|(_, brought)| brought);
        let there = brought.is_some_and(|b| b.fetched.is_some());
        let (item, from, item_stale, item_waits) = match self.item_view(sheet) {
            Some((item, from, stale, waits)) => (Some(item), Some(from), stale, waits),
            None => (None, None, None, false),
        };
        let board = self.shelf.board();
        let mut drawn = sheet.clone();
        drawn.place = board
            .sheets
            .iter()
            .position(|s| s.id == sheet.id)
            .and_then(|at| board.shown(self.room).0[at]);
        drawn.small = self.is_small(sheet);
        SheetView {
            glance: sheet
                .surface
                .as_ref()
                .map(|surface| glance::glance(surface, &sheet.edits))
                .unwrap_or_default(),
            news: self.news(sheet),
            ideas: self.ideas(sheet),
            elsewhere: drawn.place != sheet.place,
            source: live
                .map(|(feed, _)| match brought.filter(|_| there) {
                    Some(b) => format!("From {} · {}", feed.source(), clock(b.at)),
                    None => format!("From {}", feed.source()),
                })
                .or(from),
            stale: brought
                .filter(|_| there)
                .and_then(|b| b.trouble.clone())
                .or(item_stale),
            item,
            sheet: drawn,
            busy: sheet.busy,
            private: sheet.private,
            waiting: topics.iter().any(|topic| self.waits_for(*topic))
                || item_waits
                || live.is_some() && brought.is_none_or(|b| !there && b.trouble.is_none()),
            look: Dressed::new(board.looks.shown(Some(&sheet.id))),
            can_ask_event: !sheet.busy
                && self.item_may_go(sheet)
                && topics.iter().all(|topic| topic.may_be_asked_about())
                && live.is_none_or(|(feed, _)| matches!(feed, Feed::Log { .. })),
            can_ask: !sheet.busy
                && self.item_may_go(sheet)
                && topics.iter().all(|topic| topic.may_be_asked_about())
                && live.is_none_or(|(feed, _)| there && feed.may_be_asked_about()),
        }
    }
}

/// The time of day of `at`, as the user writes it.
fn clock(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0)
        .map(|at| hours::time(&at.with_timezone(&chrono::Local)))
        .unwrap_or_default()
}

/// A reason as a sentence.
fn sentence(why: &str) -> String {
    let mut chars = why.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    let end = if why.ends_with('.') { "" } else { "." };
    format!("{}{}{end}", first.unwrap_or_default(), chars.as_str())
}

/// A look with the colors worked out from its accent.
#[derive(Debug, Clone, Serialize)]
struct Dressed {
    #[serde(flatten)]
    changes: Changes,
    #[serde(skip_serializing_if = "Option::is_none")]
    palette: Option<alwaysbot_core::look::Palette>,
}

impl Dressed {
    fn new(changes: Changes) -> Self {
        Self {
            palette: changes.palette(),
            changes,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
struct Trial {
    words: String,
    sheet: Option<String>,
    seconds: i64,
}

#[derive(Debug, Clone, Serialize)]
struct SheetView {
    #[serde(flatten)]
    sheet: Sheet,
    /// What its small form shows.
    glance: Glance,
    /// What is new on it since the user was last here.
    #[serde(skip_serializing_if = "Option::is_none")]
    news: Option<String>,
    /// Changes to pick, in words that can also be typed or said.
    ideas: Vec<String>,
    busy: bool,
    private: bool,
    /// What it shows about this computer is still being read, so its size
    /// says nothing yet.
    waiting: bool,
    /// It is not drawn at its own place, for which there is no room now.
    elsewhere: bool,
    look: Dressed,
    /// Whether "Ask about this" is offered.
    can_ask: bool,
    /// Whether one event of the log on it can be asked about. A log as a
    /// whole stays on this computer.
    can_ask_event: bool,
    /// Whom a live sheet is from, and when it was fetched.
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    /// Why what a live sheet shows is no longer fresh.
    #[serde(skip_serializing_if = "Option::is_none")]
    stale: Option<String>,
    /// How an item can be shaped, and what it waits for.
    #[serde(skip_serializing_if = "Option::is_none")]
    item: Option<items::Shown>,
}

/// A board, as its tab shows it.
#[derive(Debug, Clone, Serialize)]
struct Tab {
    name: String,
    sheets: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct View {
    boards: Vec<Tab>,
    /// Which of them is open. The sheets are that one's.
    board: usize,
    sheets: Vec<SheetView>,
    /// The sheet "this one" means.
    front: Option<String>,
    look: Dressed,
    trial: Option<Trial>,
    /// A closed sheet can be brought back.
    closed: bool,
    /// It is a whole board.
    closed_board: bool,
    private: bool,
    /// There is no room for all the sheets, so they scroll.
    crowded: bool,
    /// What is new since the user was last here, in a sentence.
    #[serde(skip_serializing_if = "Option::is_none")]
    since: Option<String>,
    /// The room the places are for. The page's own can be ahead of it.
    room: Rect,
}

/// Something the page cannot show in place, such as a full canvas.
fn trouble(app: &AppHandle, why: &str) {
    let _ = app.emit_to(LABEL, "canvas-said", why);
}

/// What the bot says as it does this. It does not announce what this
/// computer cannot show; the sheet then says why.
pub fn line(ask: &Ask) -> String {
    match ask {
        Ask::Live(Feed::Log { path }) if path.is_empty() && !fetching::has_journal() => {
            "This computer has no log I can read by itself.".to_string()
        }
        Ask::Show(topics)
            if topics.as_slice() == [Topic::Computer] && crate::pet::memory_use().is_none() =>
        {
            "I can't tell how busy this computer is.".to_string()
        }
        Ask::On(_, ask) | Ask::To(_, _, ask) => line(ask),
        ask => ask.line(),
    }
}

/// Does what was asked in words. The bot says [`line`] for it.
pub fn act(app: &AppHandle, ask: Ask) {
    if ask == Ask::Close {
        if let Some(window) = app.get_webview_window(LABEL) {
            let _ = window.close();
        }
        return;
    }
    if let Ask::On(board, ask) = ask {
        // Its board opens first, so everything lands there.
        change(app, |state| state.turn_to(&board));
        return act(app, *ask);
    }
    if let Ask::To(id, _, ask) = ask {
        change(app, |state| state.pick_out(&id));
        if let Ask::Shape(text) = *ask {
            if let Err(why) = items::reshape(app, &id, &text, true) {
                trouble(app, &why);
            }
            return freshen(app);
        }
        return act(app, *ask);
    }
    if let Ask::Monitor(monitor) = &ask {
        // What looks after it is saved by then; this is only its card.
        if monitor.card {
            open(app);
            if let Err(why) = items::put_up(app, monitor.item()) {
                trouble(app, &why);
            }
        }
        return;
    }
    // Everything else is to be seen. A change to what is there leaves the
    // cursor in the chat, for the next one.
    let changes = matches!(ask, Ask::Shape(_) | Ask::Look(_) | Ask::Arrange(_));
    if !(changes && is_open()) {
        open(app);
    }
    let made = match &ask {
        Ask::Item(wish) => Some(items::begin(app, wish)),
        Ask::Shape(text) => Some(shape_front(app, text)),
        _ => None,
    };
    if let Some(made) = made {
        if let Some(mut state) = state(app) {
            state.aside = true;
        }
        if let Err(why) = made {
            trouble(app, &why);
        }
        return;
    }
    let done = change(app, |state| {
        state.aside = !matches!(ask, Ask::Write { .. });
        state.act(ask)
    });
    if let Some(Err(why)) = done {
        trouble(app, &why);
    }
    if is_open() {
        freshen(app);
    }
}

/// Changes the item in front as the words say.
fn shape_front(app: &AppHandle, text: &str) -> Result<(), String> {
    let front = state(app).and_then(|s| s.shelf.board().front().map(|sheet| sheet.id.clone()));
    items::reshape(app, &front.ok_or("There is no open sheet.")?, text, false).map(|_| ())
}

impl State {
    fn act(&mut self, ask: Ask) -> Result<(), String> {
        let front = self.shelf.board().front().map(|sheet| sheet.id.clone());
        let room = self.room;
        match ask {
            Ask::Open
            | Ask::Close
            | Ask::MustStay
            | Ask::WhichRepository
            | Ask::WhichBuilds
            | Ask::Write { .. } => {}
            // The brain may be needed, so these are begun apart.
            Ask::Item(_) | Ask::Shape(_) | Ask::Monitor(_) => {}
            Ask::On(board, ask) => {
                self.turn_to(&board)?;
                self.act(*ask)?;
            }
            Ask::To(id, _, ask) => {
                self.pick_out(&id);
                self.act(*ask)?;
            }
            Ask::Board(wish) => self.boards(wish)?,
            Ask::Live(feed) => self.show_live(&feed)?,
            Ask::Tidy => {
                self.board(|board| board.tidy(room));
                if room.w < layout::NARROW || self.shelf.board().shown(room).1 {
                    return Err(NO_ROOM.to_string());
                }
            }
            Ask::Show(topics) => {
                self.show(&topics)?;
            }
            Ask::Notes(title) => {
                self.own(&title, "Notes", |_| Slot::Notes {
                    initial: String::new(),
                })?;
            }
            Ask::List(title) => {
                self.own(&title, "To do", |_| Slot::Checklist { items: Vec::new() })?;
            }
            Ask::Last => {
                let text = self.answer.clone();
                if text.trim().is_empty() {
                    return Err("There is no answer to put here yet.".to_string());
                }
                let title = text
                    .lines()
                    .map(|line| line.trim_start_matches(['#', '*', '-', ' ']).trim())
                    .find(|line| !line.is_empty())
                    .unwrap_or("Answer");
                let title: String = title.chars().take(60).collect();
                let (by, away) = self.answered.clone();
                let origin = Origin::Bot { by, away };
                self.add(&title, origin, |id| Some(compose::sheet(id, &title, &text)))?;
            }
            Ask::Arrange(arrange) => {
                let ids: Vec<String> = match arrange.all {
                    true => self.names(),
                    false => vec![front.ok_or("There is no open sheet.")?],
                };
                for id in ids {
                    self.arrange(&id, arrange.how);
                }
                if arrange.all {
                    self.board(|board| board.fit_room(room));
                }
            }
            Ask::Look(wish) => {
                let sheet = front.filter(|_| wish.this_sheet);
                self.board(|b| b.looks.preview(sheet.as_deref(), &wish, now()));
            }
            Ask::Keep => {
                let trial = self.shelf.board().looks.trial.is_some();
                match self.undecided().filter(|_| !trial) {
                    Some(id) => self.keep_item(&id)?,
                    None => {
                        self.board(|board| board.looks.keep());
                    }
                }
            }
            Ask::Undo => {
                let trial = self.shelf.board().looks.trial.is_some();
                if let Some(id) = self.undecided().filter(|_| !trial) {
                    // A new one has nothing to go back to: it goes.
                    if !self.undo_item(&id) {
                        self.board(|board| board.close(&id));
                    }
                    return Ok(());
                }
                if !self.board(|board| board.looks.undo()) {
                    return Err("There is no change to undo.".to_string());
                }
            }
            Ask::ResetLook => {
                self.board(|board| board.looks.reset(None));
            }
            Ask::BringBack => {
                self.board(|board| board.bring_back())?;
                self.refill();
            }
            Ask::CloseSheet => {
                let id = front.ok_or("There is no open sheet.")?;
                self.board(|board| board.close(&id));
            }
            Ask::RollUp => {
                let id = front.ok_or("There is no open sheet.")?;
                self.board(|board| roll(board, &id));
            }
            Ask::RollUpAll => self.board(|board| {
                for sheet in board.sheets.iter_mut().filter(|sheet| !sheet.pinned) {
                    sheet.rolled = true;
                }
            }),
        }
        Ok(())
    }

    fn arrange(&mut self, id: &str, how: arrange::How) {
        let room = self.room;
        match how {
            arrange::How::Open => self.opened = Some(id.to_string()),
            arrange::How::Small if self.opened.as_deref() == Some(id) => self.opened = None,
            _ => {}
        }
        self.board(|board| board.arrange(id, how, room));
    }

    /// Opens a board, with what is known by now on its sheets.
    fn turn_to(&mut self, name: &str) -> Result<(), String> {
        self.board(|board| board.switch(name))?;
        self.refill();
        Ok(())
    }

    /// The sheets of a board that was folded away were not kept up to date.
    fn refill(&mut self) {
        for id in self.names() {
            let topics = self.topics(&id);
            if !topics.is_empty() && topics.iter().all(|t| self.readings.contains_key(t)) {
                self.fill(&id);
            }
            self.fill_live(&id);
            self.fill_item(&id);
        }
    }

    fn boards(&mut self, wish: boards::Wish) -> Result<(), String> {
        use boards::Wish;
        let kept_out = || {
            if self.private {
                return Err("A board's name is saved, and nothing is in a private \
                     conversation. Do it afterwards."
                    .to_string());
            }
            Ok(())
        };
        match wish {
            Wish::Switch(name) => self.turn_to(&name)?,
            Wish::New(name) => {
                kept_out()?;
                self.board(|board| board.new_board(&name))?;
                self.refill();
            }
            Wish::Rename { board, to } => {
                kept_out()?;
                self.board(|b| b.rename_board(&board, &to))?;
            }
            Wish::Remove(name) => {
                self.board(|board| board.remove_board(&name))?;
                self.refill();
            }
            Wish::Move { sheet, to } => {
                let board = self.shelf.board();
                let found = match &sheet {
                    None => board.front(),
                    Some(title) => board.sheets.iter().find(|sheet| {
                        let there = sheet.title.to_lowercase();
                        there == *title || there.split(' ').any(|word| word == title)
                    }),
                };
                let id = found.map(|sheet| sheet.id.clone()).ok_or(match sheet {
                    None => "There is no open sheet.".to_string(),
                    Some(title) => format!("There is no sheet called {title} on this board."),
                })?;
                self.board(|board| board.move_sheet(&id, &to))?;
            }
            Wish::Which(_) | Wish::Missing(_) => {}
        }
        Ok(())
    }

    /// A sheet with one part of the user's own.
    fn own(
        &mut self,
        title: &str,
        label: &str,
        make: impl FnOnce(&str) -> Slot,
    ) -> Result<String, String> {
        self.add(title, Origin::You, |id| {
            let slot = make(id);
            Some(Surface::new(
                id,
                title,
                vec![("own".to_string(), label.to_string(), slot)],
            ))
        })
    }
}

fn roll(board: &mut Board, id: &str) {
    if let Some(sheet) = board.sheet_mut(id) {
        sheet.rolled = true;
    }
}

/// Takes a chat event that belongs on the canvas. True when no other
/// window is to have it: the text of a sheet that is on the canvas.
pub fn took(app: &AppHandle, event: &ChatEvent) -> bool {
    if let ChatEvent::Ask { .. } | ChatEvent::Asked { .. } = event {
        if let Some(mut state) = state(app) {
            state.asking = matches!(event, ChatEvent::Ask { .. });
        }
    }
    match event {
        ChatEvent::You { .. } => {
            if let Some(mut state) = state(app) {
                state.coming.clear();
            }
            false
        }
        ChatEvent::Bot { text } | ChatEvent::Shown { text } => {
            if let Some(mut state) = state(app) {
                let mark = if matches!(event, ChatEvent::Shown { .. }) {
                    "\n"
                } else {
                    " "
                };
                if !state.coming.is_empty() {
                    state.coming.push_str(mark);
                }
                state.coming.push_str(text);
            }
            false
        }
        ChatEvent::Sheet { title } => {
            if !is_open() {
                return false;
            }
            // Another message of the same answer writes the same sheet over;
            // one with another title is a sheet of its own.
            let again = state(app).and_then(|mut state| {
                let state = &mut *state;
                let stream = state.stream.as_mut()?;
                let same = state.shelf.board().sheet(&stream.id)?.title == *title;
                if same {
                    stream.named = !stream.text.trim().is_empty() || stream.named;
                    stream.text.clear();
                }
                Some(same)
            });
            if again == Some(true) {
                return true;
            }
            let started = change(app, |state| {
                state.finish();
                let origin = Origin::Bot {
                    by: String::new(),
                    away: false,
                };
                let id = state.add(title, origin, |_| None)?;
                state.board(|board| {
                    if let Some(sheet) = board.sheet_mut(&id) {
                        sheet.busy = true;
                    }
                });
                state.stream = Some(Stream {
                    id,
                    text: String::new(),
                    drawn: Instant::now(),
                    named: false,
                });
                Ok::<(), String>(())
            });
            match started {
                Some(Ok(())) => true,
                // No room: the Info Sheet takes it.
                Some(Err(why)) => {
                    trouble(app, &why);
                    false
                }
                None => false,
            }
        }
        ChatEvent::SheetText { text } => {
            let (view, begun) = {
                let Some(mut state) = state(app) else {
                    return false;
                };
                let Some(stream) = state.stream.as_mut() else {
                    // It is on the Info Sheet; "put that on the canvas"
                    // still finds it.
                    state.coming.push_str(text);
                    return false;
                };
                let empty = stream.text.trim().is_empty();
                stream.text.push_str(text);
                let begun = empty && !stream.text.trim().is_empty() && !stream.named;
                if !begun && stream.drawn.elapsed() < DRAW_EVERY {
                    return true;
                }
                stream.drawn = Instant::now();
                let (id, text) = (stream.id.clone(), stream.text.clone());
                let title = state.shelf.board().sheet(&id).map(|s| s.title.clone());
                state.write(&id, &text);
                let board = state.shelf.board();
                let view = board.sheet(&id).map(|sheet| state.sheet(sheet));
                (view, title.filter(|_| begun))
            };
            // The chats get a line that names the sheet, now that there is
            // something on it.
            if let Some(title) = begun {
                let line = serde_json::json!({
                    "kind": "sheet", "title": title, "canvas": true,
                });
                let _ = app.emit("chat", line);
            }
            if let Some(view) = view {
                let _ = app.emit_to(LABEL, "canvas-sheet", view);
            }
            true
        }
        ChatEvent::SheetSource { label, url } => {
            let streaming = state(app).and_then(|s| s.stream.as_ref().map(|s| s.id.clone()));
            let Some(id) = streaming else {
                return false;
            };
            if crate::sheet::openable(url) {
                let page = Page {
                    label: label.clone(),
                    url: url.clone(),
                };
                change(app, |state| {
                    state.board(|board| {
                        if let Some(sheet) = board.sheet_mut(&id) {
                            sheet.page = Some(page);
                        }
                    })
                });
            }
            true
        }
        ChatEvent::Answered { by, away } => {
            if let Some(mut state) = state(app) {
                state.answered = (by.clone(), *away);
                let id = state.stream.as_ref().map(|stream| stream.id.clone());
                if let Some(id) = id {
                    let origin = Origin::Bot {
                        by: by.clone(),
                        away: *away,
                    };
                    state.board(|board| {
                        if let Some(sheet) = board.sheet_mut(&id) {
                            sheet.origin = origin;
                        }
                    });
                }
            }
            false
        }
        // Its sheet goes away again, so the canvas says why.
        ChatEvent::Failed { text } => {
            if state(app).is_some_and(|state| state.stream.is_some()) {
                trouble(app, text);
            }
            true
        }
        ChatEvent::Done => {
            let streaming = state(app).is_some_and(|mut state| {
                let coming = match &state.stream {
                    Some(stream) => stream.text.clone(),
                    None => std::mem::take(&mut state.coming),
                };
                let aside = std::mem::take(&mut state.aside);
                if !aside && !coming.trim().is_empty() {
                    state.answer = coming;
                }
                state.stream.is_some()
            });
            if streaming {
                change(app, State::finish);
            }
            false
        }
        _ => false,
    }
}

impl State {
    /// Makes the sheet `id` again from the answer so far.
    fn write(&mut self, id: &str, text: &str) {
        let title = self
            .shelf
            .board()
            .sheet(id)
            .map(|sheet| sheet.title.clone())
            .unwrap_or_default();
        let surface = compose::sheet(id, &title, text);
        self.board(|board| board.fill(id, surface, now()));
    }

    /// The answer is whole. A sheet nothing came for goes away again.
    fn finish(&mut self) {
        let Some(stream) = self.stream.take() else {
            return;
        };
        if stream.text.trim().is_empty() {
            self.board(|board| board.discard(&stream.id));
            return;
        }
        self.board(|board| {
            if let Some(sheet) = board.sheet_mut(&stream.id) {
                if let Some(title) = chart::headed(&sheet.title, &stream.text) {
                    sheet.title = title;
                }
            }
        });
        self.write(&stream.id, &stream.text);
        self.board(|board| {
            if let Some(sheet) = board.sheet_mut(&stream.id) {
                sheet.busy = false;
            }
        });
    }
}

/// Follows the private conversation: what is made in one is not saved, and
/// goes when it ends.
pub fn private(app: &AppHandle, on: bool) {
    let changed = state(app).is_some_and(|state| state.private != on);
    if !changed {
        return;
    }
    change(app, |state| {
        state.private = on;
        if !on {
            state.board(|board| board.end_private());
            state.answer.clear();
            state.coming.clear();
        }
    });
}

/// Reads again what has grown old on the sheets from this computer, takes
/// in changes to the file, and takes back a look nobody kept.
fn freshen(app: &AppHandle) {
    let mut whole = false;
    let mut views = Vec::new();
    let mut read_day = false;
    let mut due = Vec::new();
    let mut sources = Vec::new();
    if let Some(mut state) = state(app) {
        whole |= state.shelf.sync();
        if state.shelf.board().looks.trial.is_some() {
            whole |= state.board(|board| board.looks.expire(now()));
        }
        let wanted: Vec<(String, Vec<Topic>)> = state
            .names()
            .into_iter()
            .map(|id| (id.clone(), state.topics(&id)))
            .filter(|(_, topics)| !topics.is_empty())
            .collect();
        let mut fresh = Vec::new();
        for topic in Topic::ALL {
            let shown = wanted.iter().any(|(_, topics)| topics.contains(&topic));
            let due = state
                .readings
                .get(&topic)
                .is_none_or(|reading| now() - reading.at >= topic.every());
            if !shown || !due {
                continue;
            }
            if topic == Topic::Day {
                read_day = !std::mem::replace(&mut state.reading_day, true);
                continue;
            }
            let items = state.read(topic);
            let old = state.readings.insert(topic, Reading { at: now(), items });
            let changed = old.is_none_or(|old| state.readings[&topic].items != old.items);
            if changed {
                fresh.push(topic);
            }
        }
        for (id, topics) in &wanted {
            let empty = state
                .shelf
                .board()
                .sheet(id)
                .is_some_and(|sheet| sheet.surface.is_none());
            if empty || topics.iter().any(|topic| fresh.contains(topic)) {
                state.fill(id);
                let board = state.shelf.board();
                views.extend(board.sheet(id).map(|sheet| state.sheet(sheet)));
            }
        }
        // The line about what is new follows what comes in.
        whole |= state.away.is_some() && !views.is_empty();
        if state.away.is_none() && now() - state.marked >= MARK_EVERY {
            state.mark_seen();
        }
        due = state.due();
        let (items, filled) = state.items_due();
        sources = items;
        whole |= filled;
        state.note_front();
        if whole {
            let view = state.view();
            drop(state);
            let _ = app.emit_to(LABEL, "canvas", view);
            views.clear();
        }
    }
    for view in views {
        let _ = app.emit_to(LABEL, "canvas-sheet", view);
    }
    if read_day {
        let app = app.clone();
        std::thread::spawn(move || day(&app));
    }
    for feed in due {
        let app = app.clone();
        std::thread::spawn(move || fetch(&app, &feed));
    }
    for source in sources {
        let app = app.clone();
        std::thread::spawn(move || items::fetch(&app, &source));
    }
}

/// Fetches `feed` and puts it on its sheets.
fn fetch(app: &AppHandle, feed: &Feed) {
    let Some(paths) = state(app).map(|state| state.paths.clone()) else {
        return;
    };
    let result = match feed {
        Feed::Music { player } => music::read(player).map(Card::fetched),
        Feed::Controls => panels::controls(&paths),
        Feed::Clips => panels::clips(),
        feed => fetching::fetch(&paths, feed),
    };
    // A song that goes on is not drawn again every two seconds.
    if let (Some(mut state), Ok(fetched)) = (state(app), &result) {
        if let Some(brought) = state.brought.get_mut(feed) {
            // Nor is a card that is looked at every few seconds.
            let same = feed.every() <= 5 && brought.fetched.as_ref() == Some(fetched);
            let goes_on = same || music::goes_on(brought.fetched.as_ref(), fetched);
            if brought.trouble.is_none() && goes_on {
                brought.fetching = false;
                brought.next = now() + feed.every();
                return;
            }
        }
    }
    if let Err(trouble) = &result {
        eprintln!("{} brought nothing: {}", feed.source(), trouble.why);
    }
    change(app, |state| {
        let brought = state.brought.entry(feed.clone()).or_default();
        brought.take(feed.every(), result, now());
        for id in state.names() {
            if state.feed(&id).as_ref() == Some(feed) {
                state.fill_live(&id);
            }
        }
    });
}

impl State {
    fn read(&mut self, topic: Topic) -> Vec<Item> {
        match topic {
            Topic::Computer => {
                let ticks = crate::pet::cpu_ticks();
                let cpu = match (self.ticks, ticks) {
                    (Some(before), Some(now)) => Some(strain::cpu_share(before, now) * 100.0),
                    _ => None,
                };
                self.ticks = ticks;
                self.samples.extend(cpu);
                let extra = self.samples.len().saturating_sub(MAX_SAMPLES);
                self.samples.drain(..extra);
                let load = Load {
                    cpu,
                    memory: crate::pet::memory_use().map(|(memory, _)| memory * 100.0),
                };
                facts::computer(load, &self.samples)
            }
            Topic::Reminders => {
                let saved = alwaysbot_core::reminders::Reminders::load(&self.paths.reminders());
                facts::reminders(&saved, chrono::Local::now())
            }
            Topic::Watches => {
                let path = self.paths.home.join(alwaysbot_core::watches::FILE);
                facts::watches(&alwaysbot_core::watches::Watches::load(&path))
            }
            Topic::Activity => facts::activity(&activity::today(&self.paths), chrono::Local::now()),
            // Read apart, because it may take a while.
            Topic::Day => Vec::new(),
        }
    }
}

/// Reads the calendar and puts it on the sheets about the day.
fn day(app: &AppHandle) {
    let Some(paths) = state(app).map(|state| state.paths.clone()) else {
        return;
    };
    let read = || -> Result<Vec<Item>, String> {
        let config = Config::load(&paths.config()).map_err(|e| e.to_string())?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        Ok(
            match runtime.block_on(crate::agenda::read(&paths, &config))? {
                Days::Known { today, tomorrow } => {
                    facts::day(&today, &tomorrow, &|t| hours::time(&t))
                }
                Days::Text(text) => {
                    let text = text.chars().take(4000).collect();
                    vec![("Calendar".to_string(), Slot::Text { text })]
                }
            },
        )
    };
    let items = read().unwrap_or_else(|why| facts::trouble(Topic::Day, &why));
    change(app, |state| {
        state.reading_day = false;
        state
            .readings
            .insert(Topic::Day, Reading { at: now(), items });
        for id in state.names() {
            if state.topics(&id).contains(&Topic::Day) {
                state.fill(&id);
            }
        }
    });
}

/// What the user did on the page.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
pub enum Deed {
    /// The part of the page sheets may lie on.
    Room {
        room: Rect,
    },
    Show {
        topics: Vec<Topic>,
    },
    /// Keep fetching this on a sheet.
    Live {
        feed: Feed,
    },
    /// Put up one of the user's items, or one to start from.
    Item {
        name: String,
        kept: bool,
    },
    /// An item from a file.
    Import {
        text: String,
    },
    /// Take a kept item off the menu.
    Forget {
        name: String,
    },
    /// A button on the music card.
    Music {
        id: String,
        button: String,
    },
    /// Something on a card that can be pressed: a button, a switch, a
    /// slider, or text typed into its box.
    Press {
        id: String,
        key: String,
        #[serde(default)]
        value: alwaysbot_core::canvas::panel::Value,
    },
    /// Show this player on the music card.
    Player {
        id: String,
        player: String,
    },
    /// Put the song on the card, its album or artist in the notes.
    KeepMusic {
        id: String,
        part: Part,
    },
    /// The user agrees to what an item reads.
    Allow {
        id: String,
    },
    /// A choice in an item's panel.
    Shape {
        id: String,
        pick: items::Pick,
    },
    /// A tap, a typed entry or a moved card on an item's piece.
    Entry {
        id: String,
        at: usize,
        touch: items::Touch,
    },
    /// A button of an item. The bot asks before anything happens.
    Run {
        id: String,
        at: usize,
    },
    /// Stop telling about a limit of an item's number.
    Unwatch {
        id: String,
        watch: u64,
    },
    /// The tab and the words an item is searched by.
    Find {
        id: String,
        tab: String,
        text: String,
    },
    KeepItem {
        id: String,
    },
    UndoItem {
        id: String,
    },
    /// Open the board of this name.
    Board {
        name: String,
    },
    NewBoard {
        name: String,
    },
    RenameBoard {
        name: String,
        to: String,
    },
    RemoveBoard {
        name: String,
    },
    /// Put a sheet on another board.
    MoveTo {
        id: String,
        board: String,
    },
    Notes,
    List,
    Tidy,
    /// Bring back the last closed sheet or removed board.
    Back,
    Raise {
        id: String,
    },
    Roll {
        id: String,
    },
    Close {
        id: String,
    },
    Pin {
        id: String,
        on: bool,
    },
    /// A new sheet was drawn at this size and needs a place: near `at`,
    /// where the user typed what made it.
    Settle {
        id: String,
        w: f64,
        h: f64,
        #[serde(default)]
        at: Option<(f64, f64)>,
    },
    /// All of the sheet needs this much room.
    Measured {
        id: String,
        w: f64,
        h: f64,
    },
    /// Show a sheet small, or open it.
    Small {
        id: String,
        on: bool,
    },
    /// The user has looked at what is new on it.
    Seen {
        id: String,
    },
    /// `by_user` is unset when a sheet follows the length of its text.
    Move {
        id: String,
        place: Rect,
        #[serde(default)]
        by_user: bool,
    },
    /// Read a sheet from this computer again.
    Refresh {
        id: String,
    },
    Tick {
        id: String,
        part: String,
        key: String,
        done: bool,
    },
    Add {
        id: String,
        part: String,
        label: String,
    },
    Remove {
        id: String,
        part: String,
        key: String,
    },
    Write {
        id: String,
        part: String,
        text: String,
    },
    Pick {
        id: String,
        part: String,
        key: String,
    },
    /// Show a look picked in the Look panel.
    Look {
        sheet: Option<String>,
        changes: Changes,
        words: String,
    },
    Keep,
    Undo,
    Reset {
        sheet: Option<String>,
    },
}

/// What the page draws when it opens.
#[tauri::command]
pub fn canvas_now(app: AppHandle) -> Option<View> {
    state(&app).map(|state| state.view())
}

#[tauri::command]
pub fn canvas_do(app: AppHandle, deed: Deed) -> Result<(), String> {
    let reads = matches!(
        deed,
        Deed::Show { .. }
            | Deed::Live { .. }
            | Deed::Player { .. }
            | Deed::Refresh { .. }
            | Deed::Item { .. }
            | Deed::Import { .. }
            | Deed::Allow { .. }
            | Deed::Board { .. }
            | Deed::RemoveBoard { .. }
            | Deed::Back
    );
    // The sheets are drawn elsewhere when the window becomes too small.
    if let Deed::Room { room } = deed {
        let seen = |state: &State| state.shelf.board().shown(state.room);
        let moved = state(&app).is_some_and(|mut state| {
            let before = seen(&state);
            let _ = state.does(Deed::Room { room });
            state.board(|board| board.fit_room(room));
            before != seen(&state)
        });
        if moved {
            change(&app, |_| ());
        }
        return Ok(());
    }
    if let Deed::Music { id, button } = &deed {
        return music::press(&app, id, button);
    }
    if let Deed::Run { id, at } = &deed {
        let action = state(&app)
            .ok_or("The canvas is not ready.")?
            .action(id, *at)?;
        app.state::<crate::Link>().tell(Command::Press(action));
        crate::show_bot(&app);
        return Ok(());
    }
    if let Deed::Press { id, key, value } = deed {
        return panels::press(&app, &id, key, value);
    }
    // Typing and moving are on the page already; drawing them again would
    // only get in the way.
    let quiet = matches!(deed, Deed::Write { .. } | Deed::Move { .. });
    if quiet {
        return state(&app).map_or(Ok(()), |mut state| state.does(deed));
    }
    change(&app, |state| state.does(deed)).unwrap_or(Ok(()))?;
    if reads {
        freshen(&app);
    }
    Ok(())
}

impl State {
    /// Makes the sheet the one that "this" means.
    fn pick_out(&mut self, id: &str) {
        if self.shelf.board().front().map(|sheet| sheet.id.as_str()) != Some(id) {
            self.board(|board| board.raise(id));
        }
    }

    fn edit(&mut self, id: &str, edit: impl FnOnce(&mut Sheet)) {
        self.board(|board| {
            if let Some(sheet) = board.sheet_mut(id) {
                edit(sheet);
            }
        });
    }

    fn does(&mut self, deed: Deed) -> Result<(), String> {
        let room = self.room;
        match deed {
            Deed::Room { room } => {
                if room.w.is_finite() && room.h.is_finite() && room.w > 0.0 && room.h > 0.0 {
                    self.room = room;
                }
            }
            Deed::Show { topics } => {
                self.show(&topics)?;
            }
            Deed::Live { feed } => self.show_live(&feed)?,
            // It only steers the player, before anything here changes.
            Deed::Music { .. } | Deed::Press { .. } | Deed::Run { .. } => {}
            Deed::Entry { id, at, touch } => self.touch(&id, at, touch)?,
            Deed::Unwatch { id, watch } => self.unwatch(&id, watch)?,
            Deed::Find { id, tab, text } => self.look_for(&id, tab, text),
            Deed::Player { id, player } => self.turn_to_player(&id, player)?,
            Deed::KeepMusic { id, part } => {
                let song = self.song(&id).ok_or("That sheet has no music.")?;
                music::keep(song, part)?;
            }
            Deed::Item { name, kept } => self.put_item(&name, kept)?,
            Deed::Import { text } => {
                let item = alwaysbot_core::canvas::item::Item::read(&text)?;
                self.show_item(item, false)?;
            }
            Deed::Forget { name } => {
                alwaysbot_core::canvas::item::remove(&self.paths.home, &name)
                    .map_err(|e| format!("The item could not be removed: {e}"))?;
                self.board(|board| board.unkeep_item(&name));
            }
            Deed::Allow { id } => self.allow_item(&id)?,
            Deed::Shape { id, pick } => self.pick(&id, pick)?,
            Deed::KeepItem { id } => self.keep_item(&id)?,
            Deed::UndoItem { id } => {
                self.undo_item(&id);
            }
            Deed::Board { name } => self.turn_to(&name)?,
            Deed::NewBoard { name } => self.boards(boards::Wish::New(name))?,
            Deed::RenameBoard { name: board, to } => {
                self.boards(boards::Wish::Rename { board, to })?;
            }
            Deed::RemoveBoard { name } => self.boards(boards::Wish::Remove(name))?,
            Deed::MoveTo { id, board } => self.board(|b| b.move_sheet(&id, &board))?,
            Deed::Notes => self.act(Ask::Notes("Notes".to_string()))?,
            Deed::List => self.act(Ask::List("List".to_string()))?,
            Deed::Tidy => self.act(Ask::Tidy)?,
            Deed::Back => self.act(Ask::BringBack)?,
            Deed::Raise { id } => self.board(|board| board.raise(&id)),
            Deed::Roll { id } => self.board(|board| roll(board, &id)),
            Deed::Close { id } => {
                if self.feed(&id) == Some(Feed::Clips) {
                    panels::forget_copies();
                    self.brought.remove(&Feed::Clips);
                }
                self.board(|board| board.close(&id));
            }
            Deed::Pin { id, on } => self.edit(&id, |sheet| sheet.pinned = on),
            Deed::Settle { id, w, h, at } => {
                self.board(|board| board.settle(&id, w, h, at, room));
            }
            Deed::Measured { id, w, h } => self.board(|board| board.measured(&id, w, h, room)),
            Deed::Small { id, on } => {
                let how = match on {
                    true => arrange::How::Small,
                    false => arrange::How::Open,
                };
                self.arrange(&id, how);
            }
            Deed::Seen { id } => {
                if let Some(away) = &mut self.away {
                    away.seen.insert(id);
                }
            }
            Deed::Move { id, place, by_user } => {
                if by_user {
                    self.board(|board| board.put(&id, place, room));
                } else {
                    self.board(|board| board.follow(&id, place, room));
                }
            }
            Deed::Refresh { id } => {
                for topic in self.topics(&id) {
                    if let Some(reading) = self.readings.get_mut(&topic) {
                        reading.at = 0;
                    }
                }
                if let Some(feed) = self.feed(&id) {
                    self.brought.entry(feed).or_default().hurry(now());
                }
                self.hurry_item(&id);
            }
            Deed::Tick {
                id,
                part,
                key,
                done,
            } => self.edit(&id, |sheet| sheet.edits.tick(&part, &key, done)),
            Deed::Add { id, part, label } => {
                let mut said = Ok(());
                self.edit(&id, |sheet| said = sheet.edits.add_check(&part, &label));
                said?;
            }
            Deed::Remove { id, part, key } => {
                self.edit(&id, |sheet| sheet.edits.remove_check(&part, &key));
            }
            Deed::Write { id, part, text } => {
                self.edit(&id, |sheet| sheet.edits.write(&part, &text));
            }
            Deed::Pick { id, part, key } => {
                self.edit(&id, |sheet| sheet.edits.pick(&part, &key));
            }
            Deed::Look {
                sheet,
                changes,
                words,
            } => {
                changes.check()?;
                let wish = Wish {
                    changes,
                    words: vec![words],
                    ..Wish::default()
                };
                self.board(|b| b.looks.preview(sheet.as_deref(), &wish, now()));
            }
            Deed::Keep => self.act(Ask::Keep)?,
            Deed::Undo => self.act(Ask::Undo)?,
            Deed::Reset { sheet } => {
                self.board(|board| board.looks.reset(sheet.as_deref()));
            }
        }
        Ok(())
    }
}

/// What became of something typed on the canvas.
#[derive(Debug, Default, Serialize)]
pub struct Said {
    /// The bot's line for what the canvas did itself.
    line: Option<String>,
    /// The bot is hidden, so the page shows its reply.
    alone: bool,
}

/// What waits in the chat's box when the canvas opens the chat.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Fill {
    text: String,
    /// The sheet the next message is about.
    about: Option<About>,
}

#[derive(Debug, Clone, Serialize)]
struct About {
    id: String,
    title: String,
    /// One event of a log, which goes along instead of the whole sheet.
    event: Option<String>,
    /// Where it goes once it is sent, when that is not this computer.
    to: Option<String>,
}

/// The longest event that can be asked about.
const MAX_EVENT: usize = 8_000;

/// "claude-code (cloud)", unless the brain runs here.
fn goes_to() -> Option<String> {
    let paths = Paths::discover().ok()?;
    let config = Config::load(&paths.config()).ok()?;
    let config = config.with_live_changes(&paths.config());
    let reach = config.brain.reach(config.brain.kind);
    (reach != Reach::ThisComputer)
        .then(|| format!("{} ({})", config.brain.kind.as_str(), reach.label()))
}

/// "Tell me when bitcoin drops below 80,000".
fn limit(text: &str) -> Option<alwaysbot_core::watches::Watch> {
    use alwaysbot_core::watches::{self, Watch};
    match watches::understand(text)? {
        watches::Asked::Number { aim, out_loud } => {
            let mut watch = Watch::number(*aim, chrono::Utc::now().timestamp());
            watch.out_loud = out_loud;
            Some(watch)
        }
        _ => None,
    }
}

/// Who would answer, for saying so before anything is sent.
fn brain() -> Brain {
    let config = Paths::discover()
        .ok()
        .and_then(|paths| Some((Config::load(&paths.config()).ok()?, paths)))
        .map(|(config, paths)| config.with_live_changes(&paths.config()).into_owned())
        .unwrap_or_default();
    Brain {
        by: match config.brain.kind {
            // These name a way to reach a model, not who answers.
            alwaysbot_core::config::BrainKind::Direct
            | alwaysbot_core::config::BrainKind::Symbiont => "The model".to_string(),
            kind => kind.as_str().to_string(),
        },
        away: config.brain.reach(config.brain.kind) != Reach::ThisComputer,
        bot: config.bot.name,
    }
}

/// What Enter would do with the words typed so far. Nothing happens, and
/// nothing is remembered. `sheet` is the selected one.
#[tauri::command]
pub async fn canvas_means(app: AppHandle, text: String, sheet: Option<String>) -> Option<Means> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let read = typed(&app, text, sheet.as_deref(), true);
    let title = |id: Option<&str>| {
        let state = state(&app)?;
        let board = state.shelf.board();
        let sheet = id.map_or_else(|| board.front(), |id| board.sheet(id));
        sheet.map(|sheet| sheet.title.clone())
    };
    let brain = brain();
    Some(match read {
        Typed::Ask(ask) => {
            let wish = match &ask {
                Ask::On(_, ask) => ask,
                ask => ask,
            };
            let item = match wish {
                Ask::Item(wish) => items::at_once(wish).map(|(item, _)| item),
                _ => None,
            };
            let front = title(sheet.as_deref());
            means::of(&ask, item.as_ref(), front.as_deref(), &brain)
        }
        Typed::Change(id) => {
            let front = title(Some(&id));
            means::of(&Ask::Shape(String::new()), None, front.as_deref(), &brain)
        }
        Typed::Work(id) => brain.changes(&title(Some(&id)).unwrap_or_default()),
        Typed::About(id) => {
            let mut means = brain.talk();
            let title = title(Some(&id)).unwrap_or_default();
            means.does = format!("Asks {} about {title}.", brain.bot);
            if means.away {
                means.how = format!("{} answers, so the card leaves this computer.", brain.by);
            }
            means
        }
        Typed::Limit => Means {
            does: format!("{} tells you when it happens.", brain.bot),
            how: "No brain is asked.".to_string(),
            ..Means::default()
        },
        Typed::Talk => brain.talk(),
    })
}

/// Something typed on the canvas. What the canvas can do itself is done;
/// anything else goes to the bot at once, which answers where it stands.
/// `busy` is set while the bot is on another reply, and `sheet` is the
/// selected one, which the words are about first of all.
#[tauri::command]
pub fn canvas_say(
    app: AppHandle,
    text: String,
    busy: bool,
    sheet: Option<String>,
) -> Result<Said, String> {
    let text = text.trim().to_string();
    if text.is_empty() {
        return Ok(Said::default());
    }
    let done = |line: String| {
        Ok(Said {
            line: Some(line),
            alone: false,
        })
    };
    let ask = match typed(&app, &text, sheet.as_deref(), false) {
        Typed::Ask(ask) => ask,
        Typed::Change(id) | Typed::Work(id) => {
            let works = items::reshape(&app, &id, &text, true)?;
            freshen(&app);
            return done(if works { "On it." } else { "Like this?" }.to_string());
        }
        Typed::About(id) => {
            let command = asked_about(&app, &id, text, None)?;
            return to_the_bot(&app, command, busy);
        }
        Typed::Limit => {
            let paths = Paths::discover().map_err(|e| e.to_string())?;
            let watch = limit(&text).ok_or("There is nothing to watch.")?;
            return done(crate::watches::save(&paths, watch));
        }
        Typed::Talk => return to_the_bot(&app, Command::Send(text), busy),
    };
    // "This one" is the selected sheet, or the one that was named.
    let (sheet, ask) = match ask {
        Ask::To(id, _, ask) => (Some(id), *ask),
        ask => (sheet, ask),
    };
    if let Some(id) = &sheet {
        change(&app, |state| state.pick_out(id));
    }
    let (board, ask) = match ask {
        Ask::On(board, ask) => (Some(board), *ask),
        ask => (None, ask),
    };
    // What goes to the bot is read again there, board and all.
    if let Some(board) = board.filter(|_| !matches!(ask, Ask::Write { .. })) {
        change(&app, |state| state.turn_to(&board)).unwrap_or(Ok(()))?;
    }
    match ask {
        // The chat reads this one the same way.
        Ask::Write { .. } => to_the_bot(&app, Command::Send(text), busy),
        Ask::Close => {
            act(&app, Ask::Close);
            Ok(Said::default())
        }
        ask @ Ask::Monitor(_) => {
            let line = answer(&ask);
            act(&app, ask);
            done(line)
        }
        Ask::Item(ref wish) => {
            items::begin(&app, wish)?;
            done(line(&ask))
        }
        Ask::Shape(ref words) => {
            match &sheet {
                Some(id) => items::reshape(&app, id, words, true).map(|_| ())?,
                None => shape_front(&app, words)?,
            }
            freshen(&app);
            done(line(&ask))
        }
        ask => {
            let line = line(&ask);
            change(&app, |state| state.act(ask)).unwrap_or(Ok(()))?;
            freshen(&app);
            done(line)
        }
    }
}

/// Hands something typed on the canvas to the bot, as if it were typed in
/// its chat.
fn to_the_bot(app: &AppHandle, command: Command, busy: bool) -> Result<Said, String> {
    // "Yes" typed here must never be the answer to a permission question.
    if state(app).is_some_and(|state| state.asking) {
        crate::show_bot(app);
        return Err("I have a question for you in my chat. Answer it there first.".to_string());
    }
    if busy {
        return Err("I am still on the last one. Try again in a moment.".to_string());
    }
    let in_sight = ["pet", "main"]
        .iter()
        .filter_map(|label| app.get_webview_window(label))
        .any(|window| window.is_visible().unwrap_or(false));
    app.state::<crate::Link>().tell(command);
    Ok(Said {
        line: None,
        alone: !in_sight,
    })
}

/// The sheet `id`, when it may go to a brain.
fn askable(app: &AppHandle, id: &str, event: bool) -> Result<Sheet, String> {
    let state = state(app).ok_or("The canvas is not ready.")?;
    let sheet = state.shelf.board().sheet(id).ok_or("That sheet is gone.")?;
    let seen = state.sheet(sheet);
    if !(if event {
        seen.can_ask_event
    } else {
        seen.can_ask
    }) {
        return Err("This sheet stays on this computer.".to_string());
    }
    Ok(sheet.clone())
}

/// Opens the chat for a question about the sheet `id`, or about one `event`
/// of the log on it, with `text` typed in. Nothing is sent.
#[tauri::command]
pub fn canvas_to_chat(
    app: AppHandle,
    id: String,
    text: String,
    event: Option<String>,
) -> Result<(), String> {
    let title = askable(&app, &id, event.is_some())?.title;
    let event = event.map(|event| event.trim().chars().take(MAX_EVENT).collect::<String>());
    let fill = Fill {
        text,
        about: Some(About {
            id,
            title,
            to: event.is_some().then(goes_to).flatten(),
            event,
        }),
    };
    crate::fill_chat(&app, Some(fill));
    Ok(())
}

/// A message from the chat about the sheet `id`, which goes along with it,
/// or about the one `event` that the chat showed above the message.
#[tauri::command]
pub fn canvas_ask(
    app: AppHandle,
    id: String,
    text: String,
    event: Option<String>,
) -> Result<(), String> {
    let command = asked_about(&app, &id, text, event)?;
    app.state::<crate::Link>().tell(command);
    Ok(())
}

fn asked_about(
    app: &AppHandle,
    id: &str,
    text: String,
    event: Option<String>,
) -> Result<Command, String> {
    let sheet = askable(app, id, event.is_some())?;
    let item = match event {
        Some(event) => Handed::new(Kind::Event { log: sheet.title }, &event),
        None => {
            let kind = Kind::File {
                name: sheet.title.clone(),
            };
            Handed::new(kind, &sheet.markdown())
        }
    }
    .map_err(|e| e.to_string())?;
    Ok(Command::AskAbout(item, text))
}

/// What the menu beside the box offers besides the canvas's own sheets.
#[derive(Debug, Default, Serialize)]
pub struct Offers {
    /// A place is set for the weather.
    place: bool,
    /// The system keeps a log that can be read.
    journal: bool,
    /// There are agents to watch.
    agents: bool,
    /// Music players can be seen and steered.
    music: bool,
    /// Home Assistant is connected and has devices picked.
    home: bool,
    tools: Vec<Offer>,
    /// The user's own items, and ones to start from.
    items: Vec<String>,
    ready: Vec<String>,
}

#[tauri::command]
pub async fn canvas_offers() -> Offers {
    let read = || {
        let paths = Paths::discover().ok()?;
        let config = Config::load(&paths.config()).unwrap_or_default();
        let (items, ready) = items::names(&paths.home);
        Some(Offers {
            items,
            ready,
            place: !config.brief.place(&config.bot.location).is_empty(),
            journal: fetching::has_journal(),
            agents: fetching::has_agents(&paths, &config),
            music: cfg!(target_os = "linux"),
            home: alwaysbot_core::home::Home::load(&paths.home).is_ok_and(|home| home.ready()),
            tools: offers(),
        })
    };
    read().unwrap_or_default()
}

/// The sheet as text, with the user's edits, for copying.
#[tauri::command]
pub fn canvas_text(app: AppHandle, id: String) -> Result<String, String> {
    let state = state(&app).ok_or("The canvas is not ready.")?;
    let sheet = state
        .shelf
        .board()
        .sheet(&id)
        .ok_or("That sheet is gone.")?;
    Ok(sheet.markdown())
}

/// Saves the sheet as a note. Returns where it went.
#[tauri::command]
pub fn canvas_save(app: AppHandle, id: String) -> Result<String, String> {
    let (title, text) = {
        let state = state(&app).ok_or("The canvas is not ready.")?;
        let sheet = state
            .shelf
            .board()
            .sheet(&id)
            .ok_or("That sheet is gone.")?;
        (sheet.title.clone(), sheet.markdown())
    };
    crate::sheet::save_note(&title, &text)
}

/// Opens the page the sheet's contents came from: the address kept with
/// the sheet, never one sent by the page.
#[tauri::command]
pub fn canvas_page(app: AppHandle, id: String) -> Result<(), String> {
    let url = {
        let state = state(&app).ok_or("The canvas is not ready.")?;
        let sheet = state
            .shelf
            .board()
            .sheet(&id)
            .ok_or("That sheet is gone.")?;
        let page = sheet.page.as_ref();
        page.map(|page| page.url.clone())
            .ok_or("This sheet has no page to open.")?
    };
    crate::sheet::sheet_open_link(url)
}

#[tauri::command]
pub fn canvas_close(app: AppHandle) {
    act(&app, Ask::Close);
}

/// Pinned: the canvas stays in front of other windows, the way the Info
/// Sheet does (`sheet_pin_kind` says what this desktop can do).
#[tauri::command]
pub fn canvas_pin(window: tauri::WebviewWindow, on: bool) -> Result<(), String> {
    use crate::desk::{pin_own_window, pinning, Pinning};
    match pinning(crate::control::on_wayland()) {
        Pinning::OnTop => window.set_always_on_top(on).map_err(|e| e.to_string()),
        Pinning::Unavailable => {
            Err("This desktop does not let apps keep a window in front.".to_string())
        }
        kind => {
            let tiled = tiling::is_tiled(&window);
            pin_own_window(kind, TITLE, on)?;
            tiling::pinned(&window, on, tiled)
        }
    }
}

/// An edge or the corner is dragged: the size wanted, or none for the
/// usual size. Once `done` it is remembered.
#[tauri::command]
pub fn canvas_resize(
    window: tauri::WebviewWindow,
    size: Option<WindowSize>,
    done: bool,
) -> Result<(), String> {
    if tiling::is_tiled(&window) {
        // Its size is the desktop's to choose.
        return Ok(());
    }
    let usual = size.is_none();
    let size = size
        .unwrap_or_default()
        .clamped(crate::work_height(&window));
    crate::fix_size(&window, (size.width, size.height)).map_err(|e| e.to_string())?;
    if usual {
        into_sight(&window, size);
    }
    if done && tiling::is_on() {
        tiling::settle(&window, size, true);
    } else if done {
        size.remember();
    }
    Ok(())
}

/// Moves the window so that all of it is on its screen, where the desktop
/// lets an app say where its window is.
fn into_sight(window: &tauri::WebviewWindow, size: WindowSize) {
    let Some(monitor) = window.current_monitor().ok().flatten() else {
        return;
    };
    let Ok(at) = window.outer_position() else {
        return;
    };
    let area = monitor.work_area();
    let pixels = |length: f64| (length * monitor.scale_factor()).round() as i32;
    let next = tauri::PhysicalPosition::new(
        within(at.x, pixels(size.width), area.position.x, area.size.width),
        within(at.y, pixels(size.height), area.position.y, area.size.height),
    );
    if next != at {
        let _ = window.set_position(next);
    }
}

/// Where something `long` starts so that it ends on a screen that starts
/// at `from`; its start stays in sight when it is longer than the screen.
fn within(at: i32, long: i32, from: i32, screen: u32) -> i32 {
    at.min(from + screen as i32 - long).max(from)
}

/// The window's size in logical pixels, kept in a file of its own: a
/// window size is not configuration.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowSize {
    width: f64,
    height: f64,
}

const SIZE_FILE: &str = "canvas-size";

impl Default for WindowSize {
    /// Three sheets side by side.
    fn default() -> Self {
        Self {
            width: 1144.0,
            height: 764.0,
        }
    }
}

impl WindowSize {
    fn clamped(self, work_height: Option<f64>) -> Self {
        let usual = Self::default();
        let fine = |n: f64, usual: f64| if n.is_finite() { n } else { usual };
        let tallest = work_height.map_or(4000.0, |work| (work - 48.0).max(320.0));
        Self {
            width: fine(self.width, usual.width).clamp(400.0, 4000.0).round(),
            height: fine(self.height, usual.height)
                .clamp(320.0, tallest)
                .round(),
        }
    }

    fn load(home: &std::path::Path) -> Self {
        std::fs::read_to_string(home.join(SIZE_FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn save(&self, home: &std::path::Path) -> std::io::Result<()> {
        std::fs::write(home.join(SIZE_FILE), serde_json::to_string(self)?)
    }

    /// Saves it; a failure only costs remembering it.
    fn remember(&self) {
        let saved = Paths::discover()
            .map_err(|e| e.to_string())
            .and_then(|paths| self.save(&paths.home).map_err(|e| e.to_string()));
        if let Err(e) = saved {
            eprintln!("could not remember the canvas's size: {e}");
        }
    }

    /// Whether a window of this size is `width` by `height`, give or take
    /// what a fractional scale rounds away.
    fn is_about(&self, width: f64, height: f64) -> bool {
        (self.width - width).abs() <= 2.0 && (self.height - height).abs() <= 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_size_ends_up_on_the_screen() {
        // 1920 x 1080 with a taskbar, as in the report from Windows.
        assert_eq!(within(841, 1144, 0, 1920), 776);
        assert_eq!(within(332, 764, 0, 1032), 268);
        assert_eq!(within(100, 764, 0, 1032), 100);
        // A second screen to the left, and a window wider than its screen.
        assert_eq!(within(-300, 1144, -1920, 1920), -1144);
        assert_eq!(within(50, 1144, 0, 1024), 0);
    }

    #[test]
    fn a_fetch_that_fails_keeps_what_was_there_and_waits() {
        let feed = Feed::Weather {
            place: "Oslo".into(),
        };
        let mut brought = Brought {
            fetching: true,
            ..Brought::default()
        };
        let fetched = Fetched {
            title: None,
            items: Vec::new(),
        };
        brought.take(feed.every(), Ok(fetched), 1000);
        assert_eq!((brought.next, brought.fetching), (1900, false));
        // Just fetched: asking again changes nothing.
        brought.hurry(1005);
        assert_eq!(brought.next, 1900);
        brought.hurry(1100);
        assert_eq!(brought.next, 1100);
        brought.take(feed.every(), Err("no network".to_string().into()), 1100);
        assert!(brought.fetched.is_some() && brought.trouble.is_some());
        assert_eq!(brought.next, 1100 + AFTER_TROUBLE);
        brought.hurry(1101);
        assert_eq!(brought.next, 1101);
        // A service that asked to wait is left alone until then.
        let busy = Trouble {
            why: "busy".into(),
            wait: Some(600),
        };
        brought.take(feed.every(), Err(busy), 1200);
        brought.hurry(1300);
        assert_eq!(brought.next, 1800);
    }

    #[test]
    fn the_window_keeps_the_size_it_was_dragged_to() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(WindowSize::load(home.path()), WindowSize::default());
        let size = WindowSize {
            width: 1300.0,
            height: 900.0,
        };
        size.save(home.path()).unwrap();
        assert_eq!(WindowSize::load(home.path()), size);
        // A smaller screen limits its height, and it never gets too small
        // to use or to take hold of.
        assert_eq!(size.clamped(Some(800.0)).height, 752.0);
        let tiny = WindowSize {
            width: 1.0,
            height: f64::NAN,
        };
        assert_eq!(tiny.clamped(None).width, 400.0);
        assert_eq!(tiny.clamped(None).height, 764.0);
        // A tile of another size is not taken for the size asked for.
        assert!(size.is_about(1299.2, 901.0));
        assert!(!size.is_about(1300.0, 1040.0));
    }

    #[test]
    fn a_change_is_told_from_a_question() {
        for text in ["add the volume", "Please use bars", "without the date"] {
            assert!(is_a_change(text), "{text}");
        }
        for text in ["why did it fall", "what is staking", "add what?", ""] {
            assert!(!is_a_change(text), "{text}");
        }
    }

    #[test]
    fn a_request_says_which_board_it_is_for() {
        *BOARDS.lock().unwrap() = Boards {
            names: vec!["Main".to_string(), "Work".to_string()],
            open: 0,
        };
        let place = Place {
            on_canvas: true,
            open: true,
            trying: false,
        };
        let read = |text: &str| understand(text, place, true, false);
        let on_work = |ask| Some(Ask::On("Work".to_string(), Box::new(ask)));
        let weather = Ask::Live(Feed::Weather {
            place: "Lisbon".into(),
        });
        assert_eq!(
            read("weather in Lisbon on my work board"),
            on_work(weather.clone())
        );
        assert_eq!(read("weather in Lisbon"), Some(weather));
        assert_eq!(read("put that on the work board"), on_work(Ask::Last));
        assert!(matches!(
            read("compare three tents on my work board"),
            Some(Ask::On(_, ask)) if matches!(*ask, Ask::Write { .. })
        ));
        let switch = Ask::Board(boards::Wish::Switch("Work".to_string()));
        assert_eq!(read("work"), Some(switch));
    }
}
