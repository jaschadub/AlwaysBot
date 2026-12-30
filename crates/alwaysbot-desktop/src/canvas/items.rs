//! Items the user designs (`alwaysbot_core::canvas::item`) on the canvas:
//! made from their words by the brain, changed by words or in the item's
//! own panel, and read again and again without the brain. A source is read
//! only once the user agreed to it on the sheet itself.

use alwaysbot_brain::items::{self as making, Job};
use alwaysbot_core::canvas::item::{self, data, draw, maker, shape, Kind, Size, Source};
use serde_json::Value;

use super::*;
// The readings of this computer are called items as well.
use alwaysbot_core::canvas::item::live::{self, Found};
use alwaysbot_core::canvas::item::rule::{self, Aim, Rule};
use alwaysbot_core::canvas::item::{own, Item};
use alwaysbot_core::canvas::named;
use alwaysbot_core::home::Home;
use alwaysbot_core::watches::{Watch, WatchKind, Watches};

/// How long "keep it" and "undo" mean the item changed last, in seconds.
const TALKED_ABOUT: i64 = 60;
/// How often the brain fits an item it designed to what its data has.
const FITS: u8 = 2;

/// The sheets of the open board, the one in front first, for what the user
/// says in the chat, which has no window to ask.
static CARDS: Mutex<Vec<Card>> = Mutex::new(Vec::new());

/// A sheet of the open board, as far as words can be about it.
struct Card {
    id: String,
    title: String,
    /// The item on it, its fields, and the names of its numbers.
    item: Option<(Item, Vec<String>, Vec<String>)>,
}

impl Card {
    /// Whether `text` changes its item, without a brain.
    fn shaped_by(&self, text: &str, picked: bool) -> bool {
        self.item.as_ref().is_some_and(|(item, fields, names)| {
            let named = |wish: rule::Wish| names.iter().any(|name| rule::same(name, &wish.about));
            shape::shape(item, text, fields, picked).is_some()
                || rule::wish(text).is_some_and(named)
        })
    }
}

/// What the canvas holds for items.
pub(super) struct Making {
    allowed: item::Allowed,
    /// What each source brought last.
    brought: BTreeMap<String, Brought<Value>>,
    /// Items fresh from the brain, which has not seen the names of their
    /// fields yet, and how often it may correct them.
    fitting: BTreeMap<String, u8>,
    /// The item that changed last, and when.
    changed: Option<(String, i64)>,
    /// The tab and the words each item is searched by.
    found: BTreeMap<String, Found>,
}

impl Making {
    pub(super) fn new(home: &std::path::Path) -> Self {
        Self {
            allowed: item::Allowed::load(home),
            brought: BTreeMap::new(),
            fitting: BTreeMap::new(),
            changed: None,
            found: BTreeMap::new(),
        }
    }
}

/// The same source for two items is read once.
fn key(source: &Source) -> String {
    serde_json::to_string(source).unwrap_or_default()
}

/// What the page needs to draw an item's own panel.
#[derive(Debug, Clone, Serialize)]
pub(super) struct Shown {
    /// What the user is asked before it is read: a question and exactly
    /// what would be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    asks: Option<(String, String)>,
    kept: bool,
    /// It has changes nobody kept yet.
    changed: bool,
    /// The names in its data that it can be sorted by.
    fields: Vec<String>,
    /// How its records can be shown, and how they are.
    kinds: Vec<Kind>,
    kind: Option<Kind>,
    /// The size of its pictures, when it has any.
    size: Option<Size>,
    /// Minutes between two looks.
    every: i64,
    /// The field a kanban board's columns come from.
    by: Option<String>,
    /// Limits the user is told about: number, words, whether passed.
    alerts: Vec<(u64, String, bool)>,
}

/// A change picked in an item's panel.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "set", content = "to", rename_all = "lowercase")]
pub enum Pick {
    Size(Size),
    Sort(String),
    Show(usize),
    Kind(Kind),
    Minutes(usize),
    /// The field that has the tabs; none when empty.
    Tabs(String),
    Search(bool),
    /// The field a kanban board's columns come from.
    By(String),
}

impl Pick {
    fn of(self, item: &Item) -> Item {
        let mut next = item.clone();
        match self {
            Pick::Size(size) => next.pieces.iter_mut().for_each(|piece| piece.size = size),
            Pick::Sort(by) => next.sort_by(&by),
            Pick::Show(n) => next.show_only(n),
            Pick::Kind(kind) => next = shape::with_list(item, kind),
            Pick::Minutes(n) => next.minutes = n,
            Pick::Tabs(field) => next.tabs = field,
            Pick::Search(on) => next.search = on,
            Pick::By(field) => {
                for piece in &mut next.pieces {
                    if piece.kind == Kind::Kanban && !piece.second {
                        piece.by.clone_from(&field);
                        piece.lanes.clear();
                    }
                }
            }
        }
        next
    }
}

/// Whether `text`, said anywhere, is about the item in front.
pub(super) fn shapes_front(text: &str) -> bool {
    let cards = CARDS.lock().unwrap_or_else(|e| e.into_inner());
    cards
        .first()
        .is_some_and(|card| card.shaped_by(text, false))
}

/// Whether an item is in front.
pub(super) fn in_front() -> bool {
    let cards = CARDS.lock().unwrap_or_else(|e| e.into_inner());
    cards.first().is_some_and(|card| card.item.is_some())
}

/// What `text` does to a sheet that it calls by its name. `loose` is set
/// for words typed on the canvas itself.
pub(super) fn to_a_named_one(text: &str, loose: bool) -> Option<Ask> {
    let cards = CARDS.lock().unwrap_or_else(|e| e.into_inner());
    let titles = cards.iter().map(|card| card.title.as_str());
    let (at, rest) = named::find(text, titles, loose)?;
    let card = &cards[at];
    // "Add the volume to the bitcoin card" is for the brain to work out.
    let works = || card.item.is_some() && super::is_a_change(&rest);
    let ask = if card.shaped_by(&rest, true) {
        Ask::Shape(rest)
    } else if let Some(ask) = named::does(&rest) {
        ask
    } else if works() {
        Ask::Shape(rest)
    } else {
        return None;
    };
    Some(Ask::To(card.id.clone(), card.title.clone(), Box::new(ask)))
}

impl State {
    pub(super) fn is_item(&self, id: &str) -> bool {
        self.item(id).is_some()
    }

    pub(super) fn has_value(&self, id: &str) -> bool {
        self.item(id).is_some_and(|item| self.value(item).is_some())
    }

    /// Whether the words, about this item, change it without a brain.
    pub(super) fn can_shape(&self, id: &str, text: &str) -> bool {
        let Some(item) = self.item(id) else {
            return false;
        };
        let watched = |wish: rule::Wish| {
            let names = self.value(item).map(|value| rule::known(value, &item.list));
            names.is_some_and(|names| names.iter().any(|name| rule::same(name, &wish.about)))
        };
        shape::shape(item, text, &self.fields(item), true).is_some()
            || rule::wish(text).is_some_and(watched)
    }

    /// Changes to pick for a sheet: for an item its own, for any other what
    /// every sheet can do.
    pub(super) fn ideas(&self, sheet: &Sheet) -> Vec<String> {
        let mut ideas = match &sheet.origin {
            Origin::Item { item, .. } => shape::ideas(item, &self.fields(item)),
            _ => Vec::new(),
        };
        for idea in ["bigger", "smaller", "calmer colors"] {
            if ideas.len() < 6 {
                ideas.push(idea.to_string());
            }
        }
        ideas
    }

    fn item(&self, id: &str) -> Option<&Item> {
        match &self.shelf.board().sheet(id)?.origin {
            Origin::Item { item, .. } => Some(item),
            _ => None,
        }
    }

    fn value(&self, item: &Item) -> Option<&Value> {
        let brought = self.making.brought.get(&key(&item.source))?;
        brought.fetched.as_ref()
    }

    fn fields(&self, item: &Item) -> Vec<String> {
        self.value(item)
            .map(|value| data::fields(&data::records(value, &item.list)))
            .unwrap_or_default()
    }

    /// Remembers what is in front, and whether there is a change to keep.
    pub(super) fn note_front(&self) {
        let board = self.shelf.board();
        let names = |item: &Item| {
            self.value(item)
                .map(|value| rule::known(value, &item.list))
                .unwrap_or_default()
        };
        // The one in front comes first.
        let front = board.front().map(|sheet| sheet.id.clone());
        let mut sheets: Vec<&Sheet> = board.sheets.iter().collect();
        sheets.sort_by_key(|sheet| {
            (
                Some(&sheet.id) != front.as_ref(),
                std::cmp::Reverse(sheet.z),
            )
        });
        let cards = sheets.into_iter().map(|sheet| Card {
            id: sheet.id.clone(),
            title: sheet.title.clone(),
            item: self
                .item(&sheet.id)
                .map(|item| (item.clone(), self.fields(item), names(item))),
        });
        // With none in front, "this" means none.
        let cards = match front {
            Some(_) => cards.collect(),
            None => Vec::new(),
        };
        *CARDS.lock().unwrap_or_else(|e| e.into_inner()) = cards;
        let trying = board.looks.trial.is_some() || self.undecided().is_some();
        TRYING.store(trying, Ordering::Relaxed);
        *BOARDS.lock().unwrap_or_else(|e| e.into_inner()) = Boards {
            names: board.names(),
            open: board.at(),
        };
    }

    /// The item "keep it" and "undo" are about.
    pub(super) fn undecided(&self) -> Option<String> {
        let (id, at) = self.making.changed.as_ref()?;
        if now() - at > TALKED_ABOUT {
            return None;
        }
        let board = self.shelf.board();
        match &board.sheet(id).filter(|_| board.has(id))?.origin {
            Origin::Item { before, kept, .. } if before.is_some() || !kept => Some(id.clone()),
            _ => None,
        }
    }

    /// Puts an item in front.
    pub(super) fn show_item(&mut self, item: Item, kept: bool) -> Result<String, String> {
        let private = self.private;
        let before = self.names();
        let id = self.board(|board| {
            let id = board.show_item(item, kept, now())?;
            if let Some(sheet) = board
                .sheet_mut(&id)
                .filter(|sheet| !before.contains(&sheet.id))
            {
                sheet.private = private;
            }
            Ok::<_, String>(id)
        })?;
        self.fill_item(&id);
        Ok(id)
    }

    /// Changes the item on the sheet `id`, and draws it from what was read
    /// already.
    pub(super) fn change_item(&mut self, id: &str, next: Item) -> Result<(), String> {
        self.board(|board| board.change_item(id, next))?;
        self.making.changed = Some((id.to_string(), now()));
        self.fill_item(id);
        Ok(())
    }

    /// Changes the item as the words say, if that needs no brain.
    pub(super) fn shape(&mut self, id: &str, text: &str, own: bool) -> Option<Result<(), String>> {
        let item = self.item(id)?;
        let (next, _) = shape::shape(item, text, &self.fields(item), own)?;
        Some(self.change_item(id, next))
    }

    pub(super) fn keep_item(&mut self, id: &str) -> Result<(), String> {
        if self
            .shelf
            .board()
            .sheet(id)
            .is_some_and(|sheet| sheet.private)
        {
            return Err("Nothing from a private conversation is saved.".to_string());
        }
        let mut item = self.item(id).ok_or("That sheet is not an item.")?.clone();
        let home = self.paths.home.clone();
        // Another item of the user's by that name is not written over.
        let own = match &self.shelf.board().sheet(id).map(|sheet| &sheet.origin) {
            Some(Origin::Item { before, kept, .. }) if *kept => {
                Some(before.as_deref().unwrap_or(&item).slug())
            }
            _ => None,
        };
        let taken: Vec<String> = item::kept(&home).iter().map(Item::slug).collect();
        let free =
            |item: &Item| !taken.contains(&item.slug()) || own.as_ref() == Some(&item.slug());
        let name = item.name.clone();
        for n in 2..100 {
            if free(&item) {
                break;
            }
            item.name = format!("{} {n}", name.chars().take(56).collect::<String>());
        }
        if item.name != name {
            self.replace_item(id, item);
        }
        let (item, old) = self
            .board(|board| board.keep_item(id))
            .ok_or("That sheet is not an item.")?;
        self.making.changed = None;
        item::keep(&home, &item, old.as_ref().filter(|_| own.is_some()))
    }

    pub(super) fn undo_item(&mut self, id: &str) -> bool {
        let done = self.board(|board| board.undo_item(id));
        self.making.changed = None;
        self.fill_item(id);
        done
    }

    /// The user agrees to the source of the item `id`, from now on.
    pub(super) fn allow_item(&mut self, id: &str) -> Result<(), String> {
        // The one it asked about; another may be asked about after it.
        let item = self.item(id).ok_or("That item is gone.")?;
        let source = self.not_agreed(item).ok_or("There is nothing to allow.")?;
        // One that cannot be saved still counts until the app quits.
        let saved = self.making.allowed.add(&self.paths.home, &source);
        // Once, not each time it is read again.
        let away = matches!(
            source,
            Source::Web { .. }
                | Source::Prices { .. }
                | Source::Rates { .. }
                | Source::Checks { .. }
        );
        let entry = activity::Entry::new(activity::Kind::Tool, "let items on the canvas read")
            .target(source.who())
            .allowed_by(activity::AllowedBy::YouAsked)
            .reach(if away {
                Reach::Cloud
            } else {
                Reach::ThisComputer
            });
        activity::record(&self.paths, entry);
        for id in self.names() {
            if self.item(&id).is_none() {
                continue;
            }
            self.fill_item(&id);
            // The question was smaller than what comes in its place.
            let allowed = self
                .item(&id)
                .is_some_and(|item| self.not_agreed(item).is_none());
            let empty = self
                .item(&id)
                .is_some_and(|item| self.value(item).is_none());
            self.edit(&id, |sheet| {
                if allowed && empty && !sheet.moved && !sheet.pinned {
                    sheet.place = None;
                }
            });
        }
        saved
    }

    /// Draws the item on the sheet `id` from what was read last.
    pub(super) fn fill_item(&mut self, id: &str) {
        let Some(item) = self.item(id).cloned() else {
            return;
        };
        let brought = self.making.brought.get(&key(&item.source));
        let second = item.second.as_ref().map(|second| {
            let brought = self.making.brought.get(&key(&second.source));
            let trouble = brought.and_then(|b| b.trouble.as_deref());
            match brought.and_then(|b| b.fetched.as_ref()) {
                Some(value) => Ok(value),
                None => Err(trouble.unwrap_or("One moment…")),
            }
        });
        let waits = self.not_agreed(&item).is_some();
        let items = match self.value(&item).filter(|_| !waits) {
            Some(value) => {
                let marked: Vec<draw::Marked> = self
                    .alerts(&item)
                    .into_iter()
                    .filter(|(_, _, passed)| *passed)
                    .map(|(_, rule, _)| draw::Marked {
                        field: rule.field,
                        name: rule.name,
                    })
                    .collect();
                let seen = draw::Seen {
                    answer: Some(value),
                    second,
                    found: self.making.found.get(id),
                    alerts: &marked,
                };
                draw::draw_all(&item, seen, chrono::Local::now())
            }
            None => {
                let text = if waits {
                    // The page asks in its place.
                    String::new()
                } else {
                    let trouble = brought.and_then(|b| b.trouble.as_ref());
                    trouble.map_or("One moment…".to_string(), |why| sentence(why))
                };
                vec![(item.name.clone(), Slot::Text { text })]
            }
        };
        let there = self.value(&item).is_some() && !waits;
        let surface = facts::sheet(id, &item.name, items);
        self.board(|board| match there {
            true => board.fill(id, surface, now()),
            false => board.fill_meanwhile(id, surface, now()),
        });
    }

    /// The sources to read now, each marked as being read. Items without a
    /// drawing get one: they are not saved with it.
    pub(super) fn items_due(&mut self) -> (Vec<Source>, bool) {
        let mut due = Vec::new();
        let mut filled = false;
        for id in self.names() {
            let Some(sheet) = self.shelf.board().sheet(&id) else {
                continue;
            };
            let (rolled, empty) = (sheet.rolled, sheet.surface.is_none());
            let Some(item) = self.item(&id) else {
                continue;
            };
            let sources: Vec<Source> = item.sources().into_iter().cloned().collect();
            if empty {
                self.fill_item(&id);
                filled = true;
            }
            for source in sources {
                if rolled || !self.making.allowed.has(&source) {
                    continue;
                }
                let brought = self.making.brought.entry(key(&source)).or_default();
                if !brought.fetching && brought.next <= now() {
                    brought.fetching = true;
                    due.push(source);
                }
            }
        }
        (due, filled)
    }

    pub(super) fn hurry_item(&mut self, id: &str) {
        let keys = |item: &Item| item.sources().into_iter().map(key).collect::<Vec<_>>();
        for key in self.item(id).map(keys).unwrap_or_default() {
            self.making.brought.entry(key).or_default().hurry(now());
        }
    }

    /// How the sheet's last line and panel read, when it is an item.
    pub(super) fn item_view(&self, sheet: &Sheet) -> Option<(Shown, String, Option<String>, bool)> {
        let Origin::Item { item, before, kept } = &sheet.origin else {
            return None;
        };
        let brought = self.making.brought.get(&key(&item.source));
        let there = self.value(item).is_some();
        let asks = self.not_agreed(item);
        let allowed = asks.is_none();
        let sample = matches!(item.source, Source::Sample { .. });
        let source = match brought.filter(|_| there && !sample) {
            Some(b) => format!("From {} · {}", item.source.who(), clock(b.at)),
            None => format!("From {}", item.source.who()),
        };
        let source = match &item.second {
            Some(second) => format!("{source} · and {}", second.source.who()),
            None if matches!(item.source, Source::Nothing {}) => String::new(),
            None => source,
        };
        let pieces = match self.value(item) {
            Some(value) => draw::fitted(item, &data::records(value, &item.list)).0,
            None => item.pieces.clone(),
        };
        let pictures = |piece: &&item::Piece| {
            piece.kind == Kind::Pictures || piece.kind == Kind::Cards && !piece.picture.is_empty()
        };
        let shown = Shown {
            asks: asks.map(|source| source.question()),
            kept: *kept,
            changed: before.is_some(),
            fields: self.fields(item),
            kinds: Kind::ALL.into_iter().filter(|kind| kind.lists()).collect(),
            kind: pieces.iter().map(|p| p.kind).find(|kind| kind.lists()),
            size: pieces.iter().find(pictures).map(|piece| piece.size),
            every: item.every() / 60,
            by: pieces
                .iter()
                .find(|piece| piece.kind == Kind::Kanban)
                .map(|piece| piece.by.clone()),
            alerts: self
                .alerts(item)
                .into_iter()
                .map(|(id, rule, passed)| (id, rule.label(), passed))
                .collect(),
        };
        let stale = brought.filter(|_| there).and_then(|b| b.trouble.clone());
        let waiting = allowed && brought.is_none_or(|b| !there && b.trouble.is_none());
        Some((shown, source, stale, waiting))
    }

    pub(super) fn item_may_go(&self, sheet: &Sheet) -> bool {
        match &sheet.origin {
            Origin::Item { item, .. } => {
                self.value(item).is_some() && item.sources().iter().all(|s| s.may_be_asked_about())
            }
            _ => true,
        }
    }
}

/// Reads `source` and draws the items that show it.
pub(super) fn fetch(app: &AppHandle, source: &Source) {
    let Some(paths) = state(app).map(|state| state.paths.clone()) else {
        return;
    };
    let result = making::fetch(&paths, source);
    if let Err(trouble) = &result {
        eprintln!("{} brought nothing: {}", source.who(), trouble.why);
    }
    let refits = change(app, |state| {
        let mut every = i64::MAX;
        let mut shown = Vec::new();
        for id in state.names() {
            if let Some(item) = state
                .item(&id)
                .filter(|item| item.sources().contains(&source))
            {
                every = every.min(item.every());
                shown.push(id);
            }
        }
        let brought = state.making.brought.entry(key(source)).or_default();
        brought.take(every.min(24 * 3600), result, now());
        let mut refits = Vec::new();
        for id in shown {
            refits.extend(state.unfitted(&id));
            state.fill_item(&id);
        }
        refits
    });
    for (id, job) in refits.unwrap_or_default() {
        design(app, id, job);
    }
}

impl State {
    /// What the brain is asked when an item it designed names fields its
    /// data does not have.
    fn unfitted(&mut self, id: &str) -> Option<(String, Job)> {
        let item = self.item(id)?.clone();
        let value = self.value(&item)?;
        let records = data::records(value, &item.list);
        let (_, unknown) = draw::fitted(&item, &records);
        let fields = data::fields(&records);
        let left = self.making.fitting.get(id).copied()?;
        if unknown.is_empty() || fields.is_empty() || left == 0 {
            self.making.fitting.remove(id);
            return None;
        }
        self.making.fitting.insert(id.to_string(), left - 1);
        Some((id.to_string(), Job::Refit(Box::new(item), unknown, fields)))
    }
}

/// The user's item called `name`, or one of the ready ones, and whether it
/// is theirs.
pub(super) fn known(name: &str) -> Option<(Item, bool)> {
    let home = Paths::discover().ok()?.home;
    let plain = |name: &str| {
        let name = name.trim().to_lowercase();
        name.strip_prefix("my ").unwrap_or(&name).to_string()
    };
    let wanted = plain(name);
    let mine = item::kept(&home).into_iter().map(|item| (item, true));
    let ready = item::ready_made().into_iter().map(|item| (item, false));
    mine.chain(ready)
        .find(|(item, _)| plain(&item.name) == wanted)
}

/// A button for one of the devices the user picked.
fn button(wish: &str) -> Option<Item> {
    let home = Home::load(&Paths::discover().ok()?.home).ok()?;
    maker::home_button(wish, &home)
}

/// Puts up an item that the user's own words made. A sheet that already
/// shows the same only takes on its pace.
pub(super) fn put_up(app: &AppHandle, item: Item) -> Result<(), String> {
    let there = change(app, |state| {
        let board = state.shelf.board();
        let ids: Vec<String> = board.sheets.iter().map(|sheet| sheet.id.clone()).collect();
        let id = ids.into_iter().find(|id| {
            let shown = state.item(id);
            shown.is_some_and(|shown| shown.source == item.source)
        })?;
        let next = Item {
            minutes: item.minutes,
            ..state.item(&id)?.clone()
        };
        Some(state.change_item(&id, next))
    });
    if let Some(done) = there.flatten() {
        return done;
    }
    put(app, item, false)
}

fn put(app: &AppHandle, item: Item, kept: bool) -> Result<(), String> {
    change(app, |state| {
        // They named the list, or what to look at, just now: nobody else is
        // behind it.
        if !kept && matches!(item.source, Source::Mine { .. } | Source::Checks { .. }) {
            let home = state.paths.home.clone();
            let _ = state.making.allowed.add(&home, &item.source);
        }
        let id = state.show_item(item, kept)?;
        state.making.changed = Some((id, now()));
        Ok::<_, String>(())
    })
    .unwrap_or(Ok(()))?;
    freshen(app);
    Ok(())
}

/// The item for `wish` that needs no designing, and whether it is one the
/// user keeps.
pub(super) fn at_once(wish: &str) -> Option<(Item, bool)> {
    known(wish).or_else(|| Some((maker::quick(wish).or_else(|| button(wish))?, false)))
}

/// Starts a new item for `wish`: at once when it is a common one, or on a
/// sheet that waits for the brain.
pub(super) fn begin(app: &AppHandle, wish: &str) -> Result<(), String> {
    if let Some((item, kept)) = at_once(wish) {
        return put(app, item, kept);
    }
    let id = change(app, |state| {
        let origin = Origin::Bot {
            by: String::new(),
            away: false,
        };
        let id = state.add("New item", origin, |_| None)?;
        state.edit(&id, |sheet| sheet.busy = true);
        let text = "Working out where to get that and how to show it…".to_string();
        let surface = facts::sheet(
            &id,
            "New item",
            vec![("New item".to_string(), Slot::Text { text })],
        );
        state.board(|board| board.fill_meanwhile(&id, surface, now()));
        Ok::<_, String>(id)
    })
    .ok_or("The canvas is not ready.")??;
    design(app, id, Job::New(wish.to_string()));
    Ok(())
}

/// Changes the item `id` as `text` says. True when the brain has to work
/// it out.
pub(super) fn reshape(app: &AppHandle, id: &str, text: &str, own: bool) -> Result<bool, String> {
    let job = change(app, |state| {
        if let Some(done) = state.watch_number(id, text) {
            return done.map(|()| None);
        }
        if let Some(done) = state.shape(id, text, own) {
            return done.map(|()| None);
        }
        let item = state.item(id).ok_or("That item is gone.")?.clone();
        if state
            .shelf
            .board()
            .sheet(id)
            .is_some_and(|sheet| sheet.busy)
        {
            return Err("I am still on the last change.".to_string());
        }
        state.edit(id, |sheet| sheet.busy = true);
        let fields = state.fields(&item);
        Ok(Some(Job::Change(Box::new(item), text.to_string(), fields)))
    })
    .ok_or("The canvas is not ready.")??;
    let Some(job) = job else {
        return Ok(false);
    };
    design(app, id.to_string(), job);
    Ok(true)
}

/// Has the brain do `job` for the sheet `id`, on a thread of its own.
fn design(app: &AppHandle, id: String, job: Job) {
    let app = app.clone();
    std::thread::spawn(move || {
        let Some(paths) = state(&app).map(|state| state.paths.clone()) else {
            return;
        };
        let made = work(&paths, &job);
        let refit = matches!(job, Job::Refit(..));
        let failed = change(&app, |state| {
            state.edit(&id, |sheet| sheet.busy = false);
            match (made, &job) {
                // Closed meanwhile.
                _ if state.shelf.board().sheet(&id).is_none() => None,
                (Ok(item), Job::New(_)) => {
                    state.edit(&id, |sheet| {
                        sheet.title.clone_from(&item.name);
                        sheet.origin = Origin::Item {
                            item: Box::new(item),
                            before: None,
                            kept: false,
                        };
                        // It is measured and placed as what it is.
                        if !sheet.moved {
                            sheet.place = None;
                        }
                    });
                    state.making.fitting.insert(id.clone(), FITS);
                    state.making.changed = Some((id.clone(), now()));
                    state.fill_item(&id);
                    None
                }
                (Ok(item), Job::Refit(old, ..)) => {
                    // The user may have changed or kept it since.
                    if state.item(&id) == Some(&**old) {
                        state.replace_item(&id, item);
                    }
                    None
                }
                (Ok(item), Job::Change(..)) => {
                    let done = state.change_item(&id, item);
                    state.making.fitting.insert(id.clone(), FITS);
                    done.err()
                }
                (Err(why), Job::New(_)) => {
                    state.board(|board| board.discard(&id));
                    Some(why)
                }
                (Err(why), _) => Some(why),
            }
        });
        // A drawing that fits less well is better than a complaint.
        match failed.flatten() {
            Some(why) if refit => eprintln!("An item could not be fitted to its data: {why}"),
            Some(why) => trouble(&app, &sentence(&why)),
            None => {}
        }
        freshen(&app);
    });
}

fn work(paths: &Paths, job: &Job) -> Result<Item, String> {
    let config = Config::load(&paths.config()).map_err(|e| e.to_string())?;
    let brain = alwaysbot_brain::build(&config.brain);
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(making::design(&*brain, paths, job))
}

impl State {
    /// Puts the brain's correction in the place of an item, which is no
    /// change of the user's.
    fn replace_item(&mut self, id: &str, next: Item) {
        self.edit(id, |sheet| {
            if let Origin::Item { item, .. } = &mut sheet.origin {
                sheet.title.clone_from(&next.name);
                **item = next;
            }
        });
        self.fill_item(id);
    }
}

/// The items in the menu: the user's own, and ones to start from.
pub(super) fn names(home: &std::path::Path) -> (Vec<String>, Vec<String>) {
    let names = |items: Vec<Item>| items.into_iter().map(|item| item.name).collect();
    (names(item::kept(home)), names(item::ready_made()))
}

impl State {
    /// Puts up a kept item, or one of the ready ones.
    pub(super) fn put_item(&mut self, name: &str, kept: bool) -> Result<(), String> {
        let all = match kept {
            true => item::kept(&self.paths.home),
            false => item::ready_made(),
        };
        let item = all
            .into_iter()
            .find(|item| item.name == name)
            .ok_or("That item is gone.")?;
        self.show_item(item, kept).map(|_| ())
    }

    pub(super) fn pick(&mut self, id: &str, pick: Pick) -> Result<(), String> {
        let next = pick.of(self.item(id).ok_or("That item is gone.")?);
        self.change_item(id, next)
    }
}

impl State {
    /// The limits on numbers this item shows: the watch, its rule and
    /// whether the number is past it now.
    fn alerts(&self, item: &Item) -> Vec<(u64, Rule, bool)> {
        let saved = Watches::load(&crate::watches::file(&self.paths));
        let answer = self.value(item);
        let mut all = Vec::new();
        for watch in saved.watches {
            let WatchKind::Number {
                source, list, rule, ..
            } = watch.kind
            else {
                continue;
            };
            if !Aim::shown_by(&source, &list, item) {
                continue;
            }
            let number = answer.and_then(|answer| rule.number(answer, &item.list));
            // A coin this item does not show.
            if number.is_none() && *source != item.source {
                continue;
            }
            let passed = number.is_some_and(|number| rule.passed(number));
            all.push((watch.id, rule, passed));
        }
        all
    }

    /// "Tell me when groceries go over 600", about this item. `None` when
    /// the words ask for no such thing.
    fn watch_number(&mut self, id: &str, text: &str) -> Option<Result<(), String>> {
        let wish = rule::wish(text)?;
        let item = self.item(id)?.clone();
        let done = match self.value(&item) {
            Some(answer) => wish.on(&item, answer),
            None => Err("There is nothing to watch here yet.".to_string()),
        };
        let done = done.and_then(|aim| {
            if matches!(aim.source, Source::Sample { .. }) {
                return Err("These numbers are made up, so they never change.".to_string());
            }
            crate::watches::add(&self.paths, Watch::number(aim, now()))
        });
        self.fill_item(id);
        Some(done.map(|_| ()))
    }

    pub(super) fn unwatch(&mut self, id: &str, watch: u64) -> Result<(), String> {
        crate::watches::drop_one(&self.paths, watch)?;
        self.fill_item(id);
        Ok(())
    }
}

/// What the user does on an item's own pieces.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "what", rename_all = "lowercase")]
pub enum Touch {
    /// One of a log's taps.
    Tap { tap: usize },
    /// Something typed into a log, or a new card for a kanban board.
    Add {
        text: String,
        #[serde(default)]
        lane: String,
    },
    /// Take the log's newest entry back.
    Untap,
    /// A card dropped into a column, in front of another one or last.
    Move {
        key: String,
        lane: String,
        #[serde(default)]
        before: Option<String>,
    },
    /// Take a card off the user's own board.
    Drop { key: String },
}

impl State {
    /// The first source of an item the user has not agreed to.
    fn not_agreed(&self, item: &Item) -> Option<Source> {
        let mut sources = item.sources().into_iter();
        let new = sources.find(|source| !self.making.allowed.has(source));
        new.cloned()
    }

    /// Changes the user's own list behind the piece `at` of an item, or
    /// where a card from elsewhere stands on this sheet.
    pub(super) fn touch(&mut self, id: &str, at: usize, touch: Touch) -> Result<(), String> {
        let item = self.item(id).ok_or("That item is gone.")?.clone();
        let piece = item.pieces.get(at).ok_or("That piece is gone.")?.clone();
        if self.not_agreed(&item).is_some() {
            return Err("Allow this item first.".to_string());
        }
        let Some(list) = item.list_of(&piece).map(str::to_string) else {
            let Touch::Move { key, lane, .. } = touch else {
                return Err("Only a list of your own can be changed.".to_string());
            };
            // Its source stays as it is; the page says so.
            self.edit(id, |sheet| sheet.edits.carry(&at.to_string(), &key, &lane));
            return Ok(());
        };
        if self
            .shelf
            .board()
            .sheet(id)
            .is_some_and(|sheet| sheet.private)
        {
            return Err("Nothing from a private conversation is saved.".to_string());
        }
        let home = self.paths.home.clone();
        let by = match piece.by.as_str() {
            "" => "lane",
            by => by,
        };
        let title = match piece.title.as_str() {
            "" => "card",
            title => title,
        };
        match touch {
            Touch::Tap { tap } => {
                let tap = piece.taps.get(tap).ok_or("There is no such button.")?;
                let what = if tap.what.is_empty() {
                    &tap.label
                } else {
                    &tap.what
                };
                own::log(&home, &list, what, &tap.amount, chrono::Local::now())?;
            }
            Touch::Add { text, .. } if piece.kind == Kind::Log => {
                let (what, amount) = live::typed(&text).ok_or("There is nothing to add.")?;
                own::log(&home, &list, &what, &amount, chrono::Local::now())?;
            }
            Touch::Add { text, lane } => {
                if text.trim().is_empty() {
                    return Err("There is nothing to add.".to_string());
                }
                let day = chrono::Local::now().format("%Y-%m-%d").to_string();
                let values = [(title, text.as_str()), (by, lane.as_str()), ("added", &day)];
                own::add(&home, &list, own::CARDS, &values)?;
            }
            Touch::Untap => {
                let rows = own::read(&home, &list)?;
                let newest = rows.as_array().into_iter().flatten().max_by_key(|row| {
                    let id = row["id"].as_str().and_then(|id| id.parse::<u64>().ok());
                    (row["when"].as_str().unwrap_or_default().to_string(), id)
                });
                let key = newest.and_then(|row| row["id"].as_str());
                own::remove(&home, &list, key.ok_or("There is nothing to take back.")?)?;
            }
            Touch::Move { key, lane, before } => {
                own::place(&home, &list, &key, (by, &lane), before.as_deref())?;
            }
            Touch::Drop { key } => own::remove(&home, &list, &key)?,
        }
        self.wrote(&list);
        Ok(())
    }

    /// Draws every item that shows the user's list `list` again.
    fn wrote(&mut self, list: &str) {
        let source = Source::Mine {
            list: list.to_string(),
        };
        let read = own::read(&self.paths.home, list).map_err(Trouble::from);
        let every = source.minutes() as i64 * 60;
        let brought = self.making.brought.entry(key(&source)).or_default();
        brought.take(every, read, now());
        for id in self.names() {
            let shows = |item: &Item| item.sources().contains(&&source);
            if self.item(&id).is_some_and(shows) {
                self.fill_item(&id);
            }
        }
    }

    /// Shows only what fits the tab and the words.
    pub(super) fn look_for(&mut self, id: &str, tab: String, text: String) {
        let text = text.chars().take(200).collect();
        self.making
            .found
            .insert(id.to_string(), Found { tab, text });
        self.fill_item(id);
    }

    /// What the button at `at` does.
    pub(super) fn action(&self, id: &str, at: usize) -> Result<item::Action, String> {
        let item = self.item(id).ok_or("That item is gone.")?;
        let piece = item.pieces.get(at).ok_or("That piece is gone.")?;
        piece.run.clone().ok_or("That is no button.".to_string())
    }
}

/// Saves the item as a file to hand to somebody. Returns where it went.
#[tauri::command]
pub fn canvas_export(app: AppHandle, id: String) -> Result<String, String> {
    let item = {
        let state = state(&app).ok_or("The canvas is not ready.")?;
        state.item(&id).ok_or("That item is gone.")?.clone()
    };
    let dirs = directories::UserDirs::new();
    let home = dirs.as_ref().map(directories::UserDirs::home_dir);
    let folder = dirs
        .as_ref()
        .and_then(|dirs| dirs.download_dir().or(home))
        .ok_or("There is no folder to save it in.")?;
    let name = |n: usize| match n {
        0 => format!("{}.item.json", item.slug()),
        n => format!("{}-{}.item.json", item.slug(), n + 1),
    };
    // Never over a file that is there.
    for path in (0..100).map(|n| folder.join(name(n))) {
        let file = std::fs::File::create_new(&path);
        match file {
            Ok(mut file) => {
                std::io::Write::write_all(&mut file, item.to_share(home).as_bytes())
                    .map_err(|e| format!("The file could not be saved: {e}"))?;
                return Ok(path.display().to_string());
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("The file could not be saved: {e}")),
        }
    }
    Err("There are too many files of that name.".to_string())
}
