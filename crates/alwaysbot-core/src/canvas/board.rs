//! What is on the canvas: the sheets, where they lie, what the user wrote
//! on them, and the file that keeps it all.
//!
//! The user can have several boards, such as one for work. [`Board`] is the
//! open one, with the others folded away in it: whatever goes over its
//! sheets, such as reading them again, leaves the folded ones alone.
//!
//! `canvas.json` is the one saved copy. Every change loads it, changes it
//! and saves it while holding a lock file, because more than the app
//! writes it: `alwaysbot canvas put`, and forgetting. Three kinds of sheet
//! are never in it: one made in a private conversation, one still being
//! written, and the contents of one filled from this computer (its load,
//! the calendar) or fetched, of which only the subject is saved.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use super::arrange::How;
use super::cut;
use super::facts::Topic;
use super::feeds::Feed;
use super::item::Item;
use super::layout::{self, Rect};
use super::look::Looks;
use super::surface::{Check, Message, Refusal, Slot, Surface, MAX_CHECK, MAX_CHECKS};

/// The most sheets on the canvas.
pub const MAX_SHEETS: usize = 12;
/// The longest note a user keeps on a sheet.
const MAX_NOTE: usize = 20_000;
/// Closed sheets that can be brought back while the app runs.
const MAX_CLOSED: usize = 5;
/// The most boards.
pub const MAX_BOARDS: usize = 8;
/// The longest name of a board.
pub const MAX_NAME: usize = 24;
/// What a board without a name is called.
const UNNAMED: &str = "Main";

/// What the user did on a sheet, kept apart from what it came with, so
/// that new contents do not undo it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Edits {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    notes: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    checks: BTreeMap<String, BTreeMap<String, bool>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    added: BTreeMap<String, Vec<Check>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    picks: BTreeMap<String, String>,
    /// Cards of a kanban board that stand elsewhere than their source says:
    /// piece, card, column.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    carried: BTreeMap<String, BTreeMap<String, String>>,
}

/// The most cards of one piece that are remembered as moved.
const MAX_CARRIED: usize = 500;

impl Edits {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn note(&self, part: &str) -> Option<&str> {
        self.notes.get(part).map(String::as_str)
    }

    pub fn ticked(&self, part: &str, key: &str) -> Option<bool> {
        self.checks.get(part)?.get(key).copied()
    }

    pub fn added(&self, part: &str) -> &[Check] {
        self.added.get(part).map_or(&[], Vec::as_slice)
    }

    pub fn picked(&self, part: &str) -> Option<&str> {
        self.picks.get(part).map(String::as_str)
    }

    pub fn tick(&mut self, part: &str, key: &str, done: bool) {
        let checks = self.checks.entry(part.to_string()).or_default();
        checks.insert(key.to_string(), done);
    }

    pub fn write(&mut self, part: &str, text: &str) {
        let text: String = text.chars().take(MAX_NOTE).collect();
        self.notes.insert(part.to_string(), text);
    }

    pub fn pick(&mut self, part: &str, key: &str) {
        self.picks.insert(part.to_string(), key.to_string());
    }

    /// Puts a card of the piece `at` into another column, on this sheet only.
    pub fn carry(&mut self, at: &str, key: &str, lane: &str) {
        let cards = self.carried.entry(at.to_string()).or_default();
        if cards.len() < MAX_CARRIED || cards.contains_key(key) {
            cards.insert(key.to_string(), lane.to_string());
        }
    }

    /// Adds the user's own entry to a checklist.
    pub fn add_check(&mut self, part: &str, label: &str) -> Result<(), String> {
        let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
        if label.is_empty() {
            return Err("There is nothing to add.".to_string());
        }
        let list = self.added.entry(part.to_string()).or_default();
        if list.len() >= MAX_CHECKS {
            return Err("This list is full.".to_string());
        }
        let next = list
            .iter()
            .filter_map(|c| c.key.strip_prefix("own_")?.parse::<usize>().ok())
            .max()
            .map_or(0, |n| n + 1);
        list.push(Check {
            key: format!("own_{next}"),
            label: cut(&label, MAX_CHECK),
            done: false,
        });
        Ok(())
    }

    /// Removes an entry the user added.
    pub fn remove_check(&mut self, part: &str, key: &str) {
        if let Some(list) = self.added.get_mut(part) {
            list.retain(|c| c.key != key);
        }
        if let Some(checks) = self.checks.get_mut(part) {
            checks.remove(key);
        }
    }

    /// Drops what refers to parts or choices `surface` no longer has. Notes
    /// stay whatever happens: they are the user's words.
    fn fit(&mut self, surface: &Surface) {
        let list = |part: &str| matches!(surface.slot(part), Some(Slot::Checklist { .. }));
        self.checks.retain(|part, _| list(part));
        self.added.retain(|part, _| list(part));
        self.picks.retain(|part, key| match surface.slot(part) {
            Some(Slot::Choice { items, .. }) => items.iter().any(|item| item.key == *key),
            // The column it is sorted by, and "down" if it is.
            Some(Slot::Table { columns, .. }) => key
                .split(' ')
                .next()
                .and_then(|column| column.parse().ok())
                .is_some_and(|column: usize| column < columns.len()),
            _ => false,
        });
    }
}

/// Who a sheet comes from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "from", rename_all = "lowercase")]
pub enum Origin {
    /// Put together from what this computer knows, with no brain involved.
    Computer { topics: Vec<Topic> },
    /// Fetched again and again, with no brain involved.
    Live { feed: Feed },
    /// An item the user designed, read again and again like a live one.
    Item {
        item: Box<Item>,
        /// What it was before a change that is not kept yet.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<Box<Item>>,
        /// The user keeps it, so it is among their items.
        #[serde(default)]
        kept: bool,
    },
    /// Written by a brain, named, and whether that is off this computer.
    Bot { by: String, away: bool },
    /// Put there by a program on this computer.
    Program,
    /// The user's own notes or list.
    You,
}

/// A page the contents came from, as the tool that read it declared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub label: String,
    pub url: String,
}

/// A sheet on the canvas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    pub origin: Origin,
    /// Left out of the file for a sheet that is read or fetched again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<Surface>,
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Edits::is_empty")]
    pub edits: Edits,
    /// Where the user, or the first free spot, put it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Rect>,
    /// The user put it there, so it is not moved to make room.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub moved: bool,
    /// The user gave it its size, so it no longer follows its text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sized: bool,
    /// Shown in its small form: the one thing to know, or to press.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub small: bool,
    /// It is small only for want of room, and opens again when there is some.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    tucked: bool,
    /// The width and height it needs to show everything in full.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full: Option<(f64, f64)>,
    /// Higher lies in front.
    #[serde(default)]
    pub z: u64,
    /// Stays in front and where it is when the others are tidied.
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub rolled: bool,
    /// When it was made and last changed, seconds since 1970.
    pub made: i64,
    #[serde(default)]
    pub changed: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<Page>,
    /// Still being written.
    #[serde(skip)]
    pub busy: bool,
    /// Made in a private conversation: gone with the app.
    #[serde(skip)]
    pub private: bool,
}

impl Sheet {
    fn transient(&self) -> bool {
        self.busy || self.private
    }

    /// The least height it is still of use at. Text can scroll; a button
    /// that is cut off cannot be pressed.
    fn needs(&self, room: Rect) -> f64 {
        let whole = match (self.small, self.full, self.place) {
            (true, ..) => return layout::MIN_HEIGHT,
            (_, Some((_, h)), _) => h,
            (_, None, place) => place.map_or(layout::MIN_HEIGHT, |place| place.h),
        };
        let reads = matches!(
            &self.origin,
            Origin::Bot { .. }
                | Origin::Program
                | Origin::You
                | Origin::Computer { .. }
                | Origin::Live {
                    feed: Feed::Log { .. } | Feed::Issues { .. } | Feed::News { .. }
                }
        );
        let part = if reads { 0.6 } else { 1.0 };
        whole.min(room.h - 2.0 * layout::GAP) * part
    }

    /// Its text with the user's edits, for copying and for a note.
    pub fn markdown(&self) -> String {
        self.surface
            .as_ref()
            .map(|surface| super::compose::markdown(surface, &self.edits))
            .unwrap_or_default()
    }

    /// Everything on it that is words, for finding a mention.
    fn words(&self) -> String {
        let notes: Vec<&str> = self.edits.notes.values().map(String::as_str).collect();
        let hidden: Vec<&str> = self
            .surface
            .iter()
            .flat_map(|s| s.reading())
            .flat_map(|(_, label, slot)| {
                let mut words = vec![label];
                if let Slot::Choice { items, .. } = slot {
                    words.extend(items.iter().map(|item| item.label.as_str()));
                }
                if let Slot::Notes { initial } = slot {
                    words.push(initial);
                }
                words
            })
            .collect();
        let fetched = match &self.origin {
            Origin::Live { feed } => feed.words(),
            Origin::Item { item, before, .. } => {
                let before = before.as_ref().map(|old| old.to_text());
                item.to_text() + &before.unwrap_or_default()
            }
            _ => self.page.iter().map(|page| page.label.as_str()).collect(),
        };
        format!(
            "{}\n{fetched}\n{}\n{}\n{}",
            self.title,
            self.markdown(),
            notes.join("\n"),
            hidden.join("\n")
        )
    }
}

/// A board that is not open.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Folded {
    name: String,
    sheets: Vec<Sheet>,
    looks: Looks,
}

/// What can be brought back.
#[derive(Debug, Clone, PartialEq)]
enum Closed {
    Sheet(Box<Sheet>),
    Board(Box<Folded>),
}

/// The canvas as saved: the open board, and the others.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Board {
    /// Empty until the user names it.
    #[serde(skip_serializing_if = "String::is_empty")]
    name: String,
    pub sheets: Vec<Sheet>,
    pub looks: Looks,
    /// Counts up for new sheets' names and for what lies in front.
    counter: u64,
    /// The other boards in their order, and where the open one is in it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    others: Vec<Folded>,
    #[serde(skip_serializing_if = "is_first")]
    at: usize,
    #[serde(skip)]
    closed: Vec<Closed>,
}

/// Puts a sheet into its small form, and remembers its size.
fn fold(sheet: &mut Sheet) {
    sheet.small = true;
    if let Some(place) = &mut sheet.place {
        // One the user sized opens at that size again.
        if sheet.sized || sheet.full.is_none() {
            sheet.full = Some((place.w, place.h));
        }
        place.w = place.w.min(layout::WIDTH);
        place.h = layout::MIN_HEIGHT;
    }
}

fn is_first(at: &usize) -> bool {
    *at == 0
}

fn called(name: &str) -> &str {
    if name.is_empty() {
        UNNAMED
    } else {
        name
    }
}

/// A name as it is kept: one line, not too long, with a capital.
fn tidy_name(name: &str) -> String {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = name.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    cut(&(first.unwrap_or_default() + chars.as_str()), MAX_NAME)
}

/// The boards, for the tabs.
impl Board {
    /// The boards' names in their order.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .others
            .iter()
            .map(|b| called(&b.name).to_string())
            .collect();
        names.insert(self.at.min(names.len()), self.name().to_string());
        names
    }

    /// How many sheets each board has, in the same order.
    pub fn counts(&self) -> Vec<usize> {
        let mut counts: Vec<usize> = self.others.iter().map(|b| b.sheets.len()).collect();
        counts.insert(self.at.min(counts.len()), self.sheets.len());
        counts
    }

    /// The open board's name, and its place among them.
    pub fn name(&self) -> &str {
        called(&self.name)
    }

    pub fn at(&self) -> usize {
        self.at.min(self.others.len())
    }

    fn find(&self, name: &str) -> Result<usize, String> {
        let wanted = name.trim().to_lowercase();
        self.names()
            .iter()
            .position(|name| name.to_lowercase() == wanted)
            .ok_or_else(|| format!("There is no board called {}.", name.trim()))
    }

    /// Where the board at `at` is among the folded ones.
    fn folded(&self, at: usize) -> usize {
        if at < self.at() {
            at
        } else {
            at - 1
        }
    }

    fn turn_to(&mut self, to: usize) {
        if to == self.at() {
            return;
        }
        // A look nobody kept is not left behind on trial.
        self.looks.trial = None;
        let open = Folded {
            name: std::mem::take(&mut self.name),
            sheets: std::mem::take(&mut self.sheets),
            looks: std::mem::take(&mut self.looks),
        };
        self.others.insert(self.at(), open);
        let next = self.others.remove(to);
        self.at = to;
        (self.name, self.sheets, self.looks) = (next.name, next.sheets, next.looks);
    }

    /// Opens the board called `name`.
    pub fn switch(&mut self, name: &str) -> Result<(), String> {
        self.turn_to(self.find(name)?);
        Ok(())
    }

    /// Does `change` to the board called `name`; the open one stays open.
    pub fn on<R>(&mut self, name: &str, change: impl FnOnce(&mut Self) -> R) -> Result<R, String> {
        let open = self.at();
        self.switch(name)?;
        let out = change(self);
        self.turn_to(open);
        Ok(out)
    }

    /// Opens a new, empty board that looks like this one, or the one that
    /// has the name already. Without a name it gets a number.
    pub fn new_board(&mut self, name: &str) -> Result<(), String> {
        let mut name = tidy_name(name);
        if let Ok(there) = self.find(&name) {
            self.turn_to(there);
            return Ok(());
        }
        if self.others.len() + 1 >= MAX_BOARDS {
            return Err(format!(
                "The canvas has {MAX_BOARDS} boards. Remove one first."
            ));
        }
        if name.is_empty() {
            name = self.numbered();
        }
        let mut looks = Looks::default();
        looks.canvas.clone_from(&self.looks.canvas);
        self.others.push(Folded {
            name,
            looks,
            ..Folded::default()
        });
        self.turn_to(self.others.len());
        Ok(())
    }

    fn numbered(&self) -> String {
        (self.others.len() + 2..)
            .map(|n| format!("Board {n}"))
            .find(|name| self.find(name).is_err())
            .unwrap_or_default()
    }

    pub fn rename_board(&mut self, name: &str, to: &str) -> Result<(), String> {
        let at = self.find(name)?;
        let to = tidy_name(to);
        if to.is_empty() {
            return Err("A board needs a name.".to_string());
        }
        if self.find(&to).is_ok_and(|other| other != at) {
            return Err(format!("There is a board called {to} already."));
        }
        if at == self.at() {
            self.name = to;
        } else {
            let folded = self.folded(at);
            self.others[folded].name = to;
        }
        Ok(())
    }

    /// Takes a board away with its sheets. It can be brought back while the
    /// app runs.
    pub fn remove_board(&mut self, name: &str) -> Result<(), String> {
        let at = self.find(name)?;
        if self.others.is_empty() {
            return Err("It is the only board.".to_string());
        }
        if at == self.at() {
            self.turn_to(if at == 0 { 1 } else { at - 1 });
        }
        let gone = self.others.remove(self.folded(at));
        if at < self.at {
            self.at -= 1;
        }
        self.put_aside(Closed::Board(Box::new(gone)));
        Ok(())
    }

    /// Moves a sheet, with its look, to the board called `name`. It gets a
    /// place there when that board is opened.
    pub fn move_sheet(&mut self, id: &str, name: &str) -> Result<(), String> {
        let to = self.find(name)?;
        if self.whereabouts(id).ok_or("That sheet is gone.")? == to {
            return Ok(());
        }
        if self.counts()[to] >= MAX_SHEETS {
            return Err(format!("{} holds {MAX_SHEETS} sheets.", self.names()[to]));
        }
        let look = self.holder(id).and_then(|(_, l)| l.sheets.get(id).cloned());
        let mut sheet = self.take_out(id).ok_or("That sheet is gone.")?;
        sheet.place = None;
        sheet.moved = false;
        sheet.sized = false;
        sheet.z = self.next();
        let (sheets, looks) = if to == self.at() {
            (&mut self.sheets, &mut self.looks)
        } else {
            let folded = self.folded(to);
            let board = &mut self.others[folded];
            (&mut board.sheets, &mut board.looks)
        };
        sheets.push(sheet);
        if let Some(look) = look {
            looks.sheets.insert(id.to_string(), look);
        }
        Ok(())
    }

    /// Which board the sheet `id` is on.
    fn whereabouts(&self, id: &str) -> Option<usize> {
        if self.has(id) {
            return Some(self.at());
        }
        let on = |board: &Folded| board.sheets.iter().any(|sheet| sheet.id == id);
        let at = self.others.iter().position(on)?;
        Some(if at < self.at() { at } else { at + 1 })
    }

    /// The sheets and looks of the board that has the sheet `id`.
    fn holder(&mut self, id: &str) -> Option<(&mut Vec<Sheet>, &mut Looks)> {
        let open = (&mut self.sheets, &mut self.looks);
        let others = self.others.iter_mut();
        std::iter::once(open)
            .chain(others.map(|board| (&mut board.sheets, &mut board.looks)))
            .find(|(sheets, _)| sheets.iter().any(|sheet| sheet.id == id))
    }

    /// The sheets of every board.
    pub fn everywhere(&self) -> impl Iterator<Item = &Sheet> {
        let others = self.others.iter().flat_map(|board| &board.sheets);
        self.sheets.iter().chain(others)
    }

    fn everywhere_mut(&mut self) -> impl Iterator<Item = &mut Sheet> {
        let others = self.others.iter_mut().flat_map(|board| &mut board.sheets);
        self.sheets.iter_mut().chain(others)
    }

    fn put_aside(&mut self, closed: Closed) {
        self.closed.push(closed);
        let extra = self.closed.len().saturating_sub(MAX_CLOSED);
        self.closed.drain(..extra);
    }
}

impl Board {
    /// The sheet `id`, on whichever board it is.
    pub fn sheet(&self, id: &str) -> Option<&Sheet> {
        self.everywhere().find(|sheet| sheet.id == id)
    }

    pub fn sheet_mut(&mut self, id: &str) -> Option<&mut Sheet> {
        self.everywhere_mut().find(|sheet| sheet.id == id)
    }

    /// Whether the sheet `id` is on the open board.
    pub fn has(&self, id: &str) -> bool {
        self.sheets.iter().any(|sheet| sheet.id == id)
    }

    /// The sheet the user means by "this one".
    pub fn front(&self) -> Option<&Sheet> {
        self.sheets
            .iter()
            .filter(|sheet| !sheet.rolled)
            .max_by_key(|sheet| (sheet.pinned, sheet.z))
    }

    pub fn can_bring_back(&self) -> bool {
        !self.closed.is_empty()
    }

    /// Whether what would be brought back is a whole board.
    pub fn brings_back_board(&self) -> bool {
        matches!(self.closed.last(), Some(Closed::Board(_)))
    }

    fn next(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    /// Room for one more: a full canvas closes the oldest sheet that is
    /// neither pinned nor the user's own.
    fn make_room(&mut self) -> Result<(), String> {
        if self.sheets.len() < MAX_SHEETS {
            return Ok(());
        }
        let oldest = self
            .sheets
            .iter()
            .filter(|s| !s.pinned && !s.busy && s.edits.is_empty() && s.origin != Origin::You)
            .min_by_key(|s| s.z)
            .map(|s| s.id.clone());
        match oldest {
            Some(id) => {
                self.close(&id);
                Ok(())
            }
            None => Err(format!(
                "The canvas holds {MAX_SHEETS} sheets. Close one first."
            )),
        }
    }

    /// Puts a new sheet in front and returns its name.
    pub fn add(
        &mut self,
        title: &str,
        origin: Origin,
        make: impl FnOnce(&str) -> Option<Surface>,
        now: i64,
    ) -> Result<String, String> {
        self.make_room()?;
        let z = self.next();
        // `alwaysbot canvas put` makes no name with two of these in a row.
        let mut id = format!("s__{z}");
        while self.sheet(&id).is_some() {
            id.push('x');
        }
        self.sheets.push(Sheet {
            origin,
            surface: make(&id),
            title: cut(title.trim(), super::surface::MAX_TITLE),
            edits: Edits::default(),
            place: None,
            moved: false,
            sized: false,
            small: false,
            tucked: false,
            full: None,
            z,
            pinned: false,
            rolled: false,
            made: now,
            changed: now,
            page: None,
            busy: false,
            private: false,
            id: id.clone(),
        });
        Ok(id)
    }

    /// Puts a sheet about `topics` on the canvas, or brings forward the
    /// one that is there.
    pub fn show_topics(
        &mut self,
        title: &str,
        topics: &[Topic],
        now: i64,
    ) -> Result<String, String> {
        let there = self
            .sheets
            .iter()
            .find(|s| matches!(&s.origin, Origin::Computer { topics: t } if t == topics));
        if let Some(id) = there.map(|s| s.id.clone()) {
            self.raise(&id);
            return Ok(id);
        }
        let origin = Origin::Computer {
            topics: topics.to_vec(),
        };
        self.add(title, origin, |_| None, now)
    }

    /// Puts a sheet that keeps fetching `feed` on the canvas, or brings
    /// forward the one that is there. True when it is new.
    pub fn show_feed(&mut self, feed: &Feed, now: i64) -> Result<(String, bool), String> {
        feed.check()?;
        let there = self
            .sheets
            .iter()
            .find(|s| matches!(&s.origin, Origin::Live { feed: f } if f == feed));
        if let Some(id) = there.map(|s| s.id.clone()) {
            self.raise(&id);
            return Ok((id, false));
        }
        let origin = Origin::Live { feed: feed.clone() };
        let id = self.add(&feed.title(), origin, |_| None, now)?;
        if let Some(sheet) = self.sheet_mut(&id) {
            sheet.page = feed.page();
        }
        Ok((id, true))
    }

    /// Puts `item` on the canvas, or brings forward the sheet of a kept one
    /// that is there.
    pub fn show_item(&mut self, item: Item, kept: bool, now: i64) -> Result<String, String> {
        item.check()?;
        let there = self.sheets.iter().find(|s| {
            matches!(&s.origin, Origin::Item { item: i, before: None, kept: k } if **i == item && *k == kept)
        });
        if let Some(id) = there.map(|s| s.id.clone()) {
            self.raise(&id);
            return Ok(id);
        }
        let title = item.name.clone();
        let origin = Origin::Item {
            item: Box::new(item),
            before: None,
            kept,
        };
        self.add(&title, origin, |_| None, now)
    }

    /// Changes the item on the sheet `id`. The last one that was kept stays
    /// until this one is.
    pub fn change_item(&mut self, id: &str, next: Item) -> Result<(), String> {
        next.check()?;
        let sheet = self.sheet_mut(id).ok_or("That item is gone.")?;
        let Origin::Item { item, before, .. } = &mut sheet.origin else {
            return Err("That sheet is not an item.".to_string());
        };
        sheet.title = next.name.clone();
        let old = std::mem::replace(item, Box::new(next));
        before.get_or_insert(old);
        // Changed all the way back, there is nothing to decide.
        if before.as_ref() == Some(item) {
            *before = None;
        }
        Ok(())
    }

    /// The change is good, and so is the item. Returns it, and the one it
    /// takes the place of.
    pub fn keep_item(&mut self, id: &str) -> Option<(Item, Option<Item>)> {
        let Origin::Item { item, before, kept } = &mut self.sheet_mut(id)?.origin else {
            return None;
        };
        *kept = true;
        Some(((**item).clone(), before.take().map(|old| *old)))
    }

    /// The item called `name` is no longer among the user's.
    pub fn unkeep_item(&mut self, name: &str) {
        for sheet in self.everywhere_mut() {
            if let Origin::Item { item, kept, .. } = &mut sheet.origin {
                *kept = *kept && item.name != name;
            }
        }
    }

    /// Takes the last changes of an item back. False when there are none.
    pub fn undo_item(&mut self, id: &str) -> bool {
        let Some(sheet) = self.sheet_mut(id) else {
            return false;
        };
        let Origin::Item { item, before, .. } = &mut sheet.origin else {
            return false;
        };
        let Some(old) = before.take() else {
            return false;
        };
        *item = old;
        sheet.title = item.name.clone();
        true
    }

    /// Unrolled and in front.
    pub fn raise(&mut self, id: &str) {
        let z = self.next();
        if let Some(sheet) = self.sheet_mut(id) {
            sheet.z = z;
            sheet.rolled = false;
        }
    }

    /// Something to read until the contents of a sheet are there: what the
    /// user did on them waits too.
    pub fn fill_meanwhile(&mut self, id: &str, surface: Surface, now: i64) {
        if let Some(sheet) = self.sheet_mut(id) {
            sheet.title = surface.title().to_string();
            sheet.surface = Some(surface);
            sheet.changed = now;
        }
    }

    /// New contents for a sheet; the user's edits stay where they fit.
    pub fn fill(&mut self, id: &str, surface: Surface, now: i64) {
        if let Some(sheet) = self.sheet_mut(id) {
            if sheet.surface.as_ref() != Some(&surface) {
                sheet.edits.fit(&surface);
                sheet.title = surface.title().to_string();
                sheet.surface = Some(surface);
            }
            sheet.changed = now;
        }
    }

    fn take_out(&mut self, id: &str) -> Option<Sheet> {
        let (sheets, looks) = self.holder(id)?;
        let at = sheets.iter().position(|sheet| sheet.id == id)?;
        looks.forget_sheet(id);
        Some(sheets.remove(at))
    }

    pub fn close(&mut self, id: &str) -> bool {
        let Some(sheet) = self.take_out(id) else {
            return false;
        };
        self.put_aside(Closed::Sheet(Box::new(sheet)));
        true
    }

    /// The private conversation is over: what was made in it goes, closed
    /// sheets too. True when there was any.
    pub fn end_private(&mut self) -> bool {
        self.closed.retain_mut(|closed| match closed {
            Closed::Sheet(sheet) => !sheet.private,
            Closed::Board(board) => {
                board.sheets.retain(|sheet| !sheet.private);
                true
            }
        });
        let gone: Vec<String> = self
            .everywhere()
            .filter(|sheet| sheet.private)
            .map(|sheet| sheet.id.clone())
            .collect();
        for id in &gone {
            self.take_out(id);
        }
        !gone.is_empty()
    }

    /// Takes a sheet nothing was written on away for good.
    pub fn discard(&mut self, id: &str) {
        self.take_out(id);
    }

    /// Puts the last closed sheet on the open board, or opens the board that
    /// was removed last.
    pub fn bring_back(&mut self) -> Result<(), String> {
        if self.brings_back_board() && self.others.len() + 1 >= MAX_BOARDS {
            return Err(format!(
                "The canvas has {MAX_BOARDS} boards. Remove one first."
            ));
        }
        if !self.brings_back_board() && self.sheets.len() >= MAX_SHEETS {
            return Err(format!(
                "The canvas holds {MAX_SHEETS} sheets. Close one first."
            ));
        }
        match self.closed.pop().ok_or("There is no closed sheet.")? {
            Closed::Sheet(mut sheet) => {
                sheet.busy = false;
                let id = sheet.id.clone();
                self.sheets.push(*sheet);
                self.raise(&id);
            }
            Closed::Board(mut board) => {
                // Another has its name by now.
                if self.find(called(&board.name)).is_ok() {
                    board.name = self.numbered();
                }
                for sheet in &mut board.sheets {
                    sheet.busy = false;
                }
                self.others.push(*board);
                self.turn_to(self.others.len());
            }
        }
        Ok(())
    }

    /// Lays the open sheets side by side in `room`, around the pinned ones.
    pub fn tidy(&mut self, room: Rect) {
        // From here on they lie where they were put for the user.
        for sheet in &mut self.sheets {
            sheet.moved = false;
            sheet.sized = false;
        }
        for i in 0..self.sheets.len() {
            if !self.sheets[i].rolled && !self.sheets[i].pinned {
                let h = self.sheets[i].place.map_or(320.0, |p| p.h);
                let new = Rect::new(room.x, room.y, layout::WIDTH, h);
                self.sheets[i].place.get_or_insert(new);
            }
        }
        self.make_all_fit(room, None);
    }

    /// Asks for all the height each sheet needs.
    fn unsqueeze(&mut self, room: Rect) {
        for sheet in &mut self.sheets {
            if sheet.small || sheet.moved || sheet.pinned || sheet.rolled {
                continue;
            }
            if let (Some(place), Some((_, h))) = (&mut sheet.place, sheet.full) {
                place.h = h.min(room.h - 2.0 * layout::GAP).max(layout::MIN_HEIGHT);
            }
        }
    }

    /// Lays the sheets out when all of them get what they need as they are.
    /// False, with nothing changed, when there is no room for that.
    fn spread(&mut self, room: Rect) -> bool {
        let places: Vec<Option<Rect>> = self.sheets.iter().map(|sheet| sheet.place).collect();
        self.unsqueeze(room);
        if self.fits(room) {
            self.lay_out(room);
            return true;
        }
        for (sheet, place) in self.sheets.iter_mut().zip(places) {
            sheet.place = place;
        }
        false
    }

    /// Lays the sheets out so that none is squeezed until it is of no use:
    /// when there is no room for them all in full, the ones not used for the
    /// longest take their small form. `keep` stays as it is.
    fn make_all_fit(&mut self, room: Rect, keep: Option<&str>) {
        self.unsqueeze(room);
        while !self.fits(room) {
            let oldest = self
                .sheets
                .iter_mut()
                .filter(|s| !s.small && !s.rolled && !s.pinned && !s.moved && !s.busy)
                .filter(|s| s.place.is_some() && keep != Some(s.id.as_str()))
                .min_by_key(|s| s.z);
            match oldest {
                Some(sheet) => {
                    fold(sheet);
                    sheet.tucked = true;
                }
                None => break,
            }
        }
        self.lay_out(room);
    }

    /// The window has another size: what would be cut off takes its small
    /// form, and what was made small for want of room opens again.
    pub fn fit_room(&mut self, room: Rect) {
        let (places, crowded) = self.shown(room);
        let cut = |(sheet, place): (&Sheet, &Option<Rect>)| {
            let own = sheet.moved || sheet.pinned || sheet.rolled;
            let short = |place: &Rect| place.h + 1.0 < sheet.needs(room);
            !own && place.as_ref().is_some_and(short)
        };
        if crowded || self.sheets.iter().zip(&places).any(cut) {
            self.make_all_fit(room, None);
            return;
        }
        let mut tucked: Vec<(u64, usize)> = self
            .sheets
            .iter()
            .enumerate()
            .filter(|(_, sheet)| sheet.tucked && sheet.small)
            .map(|(at, sheet)| (sheet.z, at))
            .collect();
        tucked.sort_unstable();
        while let Some((_, at)) = tucked.pop() {
            let before = self.sheets.clone();
            let sheet = &mut self.sheets[at];
            let (w, h) = sheet.full.unwrap_or((layout::WIDTH, 320.0));
            (sheet.small, sheet.tucked) = (false, false);
            if let Some(place) = &mut sheet.place {
                (place.w, place.h) = (w, h.min(room.h - 2.0 * layout::GAP));
            }
            if !self.fits(room) {
                self.sheets = before;
                return;
            }
            self.lay_out(room);
        }
    }

    /// Whether every sheet gets the height it needs, side by side.
    fn fits(&self, room: Rect) -> bool {
        self.arranged(room).is_some_and(|spots| {
            let enough = |(at, spot): &(usize, Rect)| spot.h + 1.0 >= self.sheets[*at].needs(room);
            spots.iter().all(enough)
        })
    }

    /// Shows a sheet small, or in full. Opened, it stays where it is if it
    /// can, and others make room if they must.
    pub fn set_small(&mut self, id: &str, small: bool, room: Rect) {
        if !small {
            self.raise(id);
        }
        // Asked for, it stays small when there is room again.
        if let Some(sheet) = self.sheet_mut(id).filter(|_| small) {
            sheet.tucked = false;
        }
        let taken = self.others(id, room);
        let Some(sheet) = self.sheet_mut(id).filter(|sheet| sheet.small != small) else {
            return;
        };
        if small {
            fold(sheet);
            return;
        }
        sheet.small = false;
        sheet.tucked = false;
        let Some(place) = sheet.place else {
            return;
        };
        let (w, h) = sheet.full.unwrap_or((layout::WIDTH, 320.0));
        let h = h.min(room.h - 2.0 * layout::GAP);
        let own = sheet.moved || sheet.pinned;
        let free = layout::near((place.x, place.y), w, h, &taken, room);
        let there = free.filter(|spot| (spot.x - place.x).abs() < layout::MIN_WIDTH);
        if there.is_none() && !own && self.fit_column(id, h, room, true) {
            return;
        }
        let Some(sheet) = self.sheet_mut(id) else {
            return;
        };
        match free {
            Some(spot) => sheet.place = Some(spot),
            None if own => {
                let open = Rect::new(place.x, place.y, w, h);
                sheet.place = Some(layout::within(open, room));
            }
            None => {
                sheet.place = Some(Rect { w, h, ..place });
                self.make_all_fit(room, Some(id));
            }
        }
    }

    /// What the page measured: all of the sheet needs this much. When it did
    /// not get it, the others make room.
    pub fn measured(&mut self, id: &str, w: f64, h: f64, room: Rect) {
        let Some(sheet) = self.sheet_mut(id).filter(|sheet| !sheet.small) else {
            return;
        };
        if !w.is_finite() || !h.is_finite() || sheet.sized {
            return;
        }
        sheet.full = Some((w, h.max(layout::MIN_HEIGHT)));
        let short = sheet
            .place
            .is_some_and(|place| place.h + 1.0 < sheet.needs(room));
        let own = sheet.moved || sheet.pinned || sheet.rolled;
        if !short || own || !self.has(id) {
            return;
        }
        // It grows where it is if it can, down and then up.
        let taken = self.others(id, room);
        if let Some(sheet) = self.sheet_mut(id) {
            if let Some(place) = sheet.place {
                let high = h.min(room.h - 2.0 * layout::GAP).max(layout::MIN_HEIGHT);
                let lowest = room.y + room.h - layout::GAP - high;
                let y = place.y.min(lowest).max(room.y);
                let grown = Rect::new(place.x, y, place.w, high);
                if layout::is_free(&grown, &taken) {
                    sheet.place = Some(grown);
                    return;
                }
            }
        }
        // Another turns small only when moving them all is no help either.
        let moved = self.fit_column(id, h, room, false) || self.spread(room);
        if !moved && !self.fit_column(id, h, room, true) {
            self.make_all_fit(room, Some(id));
        }
    }

    /// Gives a sheet the height `h` by moving only what stands above and
    /// below it, so that the rest of the canvas stays as the user knows it.
    /// `fold_others` says whether others there may turn small for it. False, with
    /// nothing changed, when that column has no room for it.
    fn fit_column(&mut self, id: &str, h: f64, room: Rect, fold_others: bool) -> bool {
        let Some(own) = self.sheet(id).and_then(|sheet| sheet.place) else {
            return false;
        };
        let most = room.h - 2.0 * layout::GAP;
        let mut column: Vec<(usize, Rect)> = Vec::new();
        let mut rest: Vec<Rect> = Vec::new();
        for (at, sheet) in self.sheets.iter().enumerate() {
            let Some(place) = sheet.place.filter(|_| !sheet.rolled) else {
                continue;
            };
            if place.x >= own.x + own.w || own.x >= place.x + place.w {
                rest.push(place);
                continue;
            }
            if sheet.moved || sheet.pinned {
                return false;
            }
            column.push((at, place));
        }
        column.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
        let gaps = layout::GAP * (column.len() as f64 - 1.0);
        let is_own = |board: &Self, at: usize| board.sheets[at].id == id;
        let least = |board: &Self, at: usize, folded: &[usize]| match () {
            () if is_own(board, at) => h.min(most),
            () if folded.contains(&at) => layout::MIN_HEIGHT,
            () => board.sheets[at].needs(room),
        };
        let mut folded = Vec::new();
        let spare = loop {
            let used: f64 = column.iter().map(|(at, _)| least(self, *at, &folded)).sum();
            if used + gaps <= most {
                break most - used - gaps;
            }
            let oldest = column
                .iter()
                .map(|(at, _)| *at)
                .filter(|at| !is_own(self, *at) && !folded.contains(at))
                .filter(|at| !self.sheets[*at].small && !self.sheets[*at].busy)
                .min_by_key(|at| self.sheets[*at].z);
            match oldest {
                Some(at) if fold_others => folded.push(at),
                _ => return false,
            }
        };
        let (mut y, mut spare) = (room.y + layout::GAP, spare);
        let mut spots = Vec::new();
        for (at, place) in column {
            let least = least(self, at, &folded);
            let sheet = &self.sheets[at];
            // One whose text scrolls gets what is left, up to all it needs.
            let wants = match sheet.small || folded.contains(&at) {
                true => least,
                false => sheet.full.map_or(least, |(_, full)| full.min(most)),
            };
            let more = (wants - least).clamp(0.0, spare);
            spare -= more;
            let spot = Rect::new(place.x, y.round(), place.w, (least + more).round());
            // A wide one also stands in the next column.
            if !layout::is_free(&spot, &rest) {
                return false;
            }
            spots.push((at, spot));
            y += least + more + layout::GAP;
        }
        for (at, spot) in spots {
            let sheet = &mut self.sheets[at];
            if folded.contains(&at) {
                fold(sheet);
                sheet.tucked = true;
            }
            sheet.place = Some(spot);
        }
        true
    }

    /// Changes the size or the place of a sheet as the user's words say.
    pub fn arrange(&mut self, id: &str, how: How, room: Rect) {
        match how {
            How::Small => self.set_small(id, true, room),
            How::Open => self.set_small(id, false, room),
            How::Pin | How::Unpin => {
                if let Some(sheet) = self.sheet_mut(id) {
                    sheet.pinned = how == How::Pin;
                }
            }
            How::Bigger if self.sheet(id).is_some_and(|sheet| sheet.small) => {
                self.set_small(id, false, room);
            }
            how => {
                let place = self.sheet(id).and_then(|sheet| sheet.place);
                if let Some(next) = place.and_then(|place| how.moved(place, room)) {
                    self.put(id, next, room);
                }
            }
        }
    }

    /// Where the sheets other than `id` are seen.
    fn others(&self, id: &str, room: Rect) -> Vec<Rect> {
        self.sheets
            .iter()
            .zip(self.shown(room).0)
            .filter(|(s, _)| s.id != id && !s.rolled)
            .filter_map(|(_, place)| place)
            .collect()
    }

    /// Lays out anew what the user has not put where it is. With no room
    /// for them all, their places stay as they were.
    fn lay_out(&mut self, room: Rect) {
        for (i, spot) in self.arranged(room).unwrap_or_default() {
            self.sheets[i].place = Some(spot);
        }
    }

    /// The open sheets that have a place, with their numbers.
    fn open(&self) -> impl Iterator<Item = (usize, &Sheet, Rect)> {
        let open = |(i, sheet): (usize, _)| {
            let sheet: &Sheet = sheet;
            sheet.place.filter(|_| !sheet.rolled).map(|p| (i, sheet, p))
        };
        self.sheets.iter().enumerate().filter_map(open)
    }

    /// New places side by side for the open sheets, around the ones the user
    /// has moved or pinned. None when there is no room for them all.
    fn arranged(&self, room: Rect) -> Option<Vec<(usize, Rect)>> {
        let (kept, mut others): (Vec<_>, Vec<_>) =
            self.open().partition(|(_, s, _)| s.moved || s.pinned);
        others.sort_by_key(|(_, sheet, _)| sheet.made);
        let own: Vec<Rect> = kept.iter().map(|k| k.2).collect();
        let seen: Vec<Rect> = own.iter().map(|p| layout::within(*p, room)).collect();
        let apart = |all: &[Rect]| (1..all.len()).all(|n| layout::is_free(&all[n], &all[..n]));
        // Pushed onto each other by a smaller window, they are laid out too.
        let (seen, all) = if apart(&own) && !apart(&seen) {
            let mut all = kept;
            all.extend(others);
            (Vec::new(), all)
        } else {
            (seen, others)
        };
        let heights: Vec<f64> = all.iter().map(|sheet| sheet.2.h).collect();
        let spots = layout::tidy(&heights, &seen, room)?;
        Some(all.iter().map(|sheet| sheet.0).zip(spots).collect())
    }

    /// The sheets' own places, with those that grew past the bottom of
    /// `room` in a larger window cut back to it. None when that does not
    /// bring them all into sight.
    fn cut_back(&self, room: Rect) -> Option<Vec<Option<Rect>>> {
        let mut places: Vec<Option<Rect>> = self.sheets.iter().map(|s| s.place).collect();
        for (i, sheet, place) in self.open() {
            let mut cut = place;
            // The page lets a sheet grow down to here.
            let bottom = room.y + room.h - layout::GAP;
            if !sheet.moved && !sheet.pinned && place.y + place.h > bottom {
                cut.h = bottom - place.y;
            }
            if cut.h < layout::MIN_HEIGHT || layout::within(cut, room) != cut {
                return None;
            }
            places[i] = Some(cut);
        }
        Some(places)
    }

    /// Where each sheet is drawn in `room`: its own place, moved into sight
    /// if need be. When the window has become too small for that, or sheets
    /// the user did not move lie on each other, they are laid out side by
    /// side. Their own places are kept for when the window grows again.
    ///
    /// Also whether there is no room for them all: then the page shows them
    /// in rows that scroll, and no places.
    pub fn shown(&self, room: Rect) -> (Vec<Option<Rect>>, bool) {
        let mut shown: Vec<Option<Rect>> = self
            .sheets
            .iter()
            .map(|sheet| sheet.place.map(|p| layout::within(p, room)))
            .collect();
        let fits = self.open().all(|(_, _, p)| layout::within(p, room) == p);
        let unmoved: Vec<Rect> = self
            .open()
            .filter(|(_, sheet, _)| !sheet.moved)
            .map(|(_, _, place)| place)
            .collect();
        let apart = (1..unmoved.len()).all(|n| layout::is_free(&unmoved[n], &unmoved[..n]));
        if let Some(places) = self.cut_back(room).filter(|_| apart) {
            return (places, false);
        }
        if fits && apart {
            return (shown, false);
        }
        let Some(spots) = self.arranged(room) else {
            return (shown, true);
        };
        for (i, spot) in spots {
            shown[i] = Some(spot);
        }
        (shown, false)
    }

    /// The user put a sheet at `place`. The others stay where they are seen.
    pub fn put(&mut self, id: &str, place: Rect, room: Rect) {
        for (sheet, seen) in self.shown(room).0.into_iter().enumerate() {
            self.sheets[sheet].place = seen;
        }
        if let Some(sheet) = self.sheet_mut(id) {
            let place = layout::clamp(place, room);
            sheet.sized |= sheet
                .place
                .is_some_and(|was| (was.w, was.h) != (place.w, place.h));
            sheet.place = Some(place);
            sheet.moved = true;
        }
    }

    /// The page let a sheet follow the height of its text. It may have
    /// asked before it heard that the sheet was made small or put elsewhere;
    /// then the sheet stays as it is now.
    pub fn follow(&mut self, id: &str, place: Rect, room: Rect) {
        let Some(sheet) = self.sheet_mut(id).filter(|sheet| !sheet.small) else {
            return;
        };
        let place = layout::clamp(place, room);
        let same = |was: Rect| (was.x - place.x).abs() < 1.0 && (was.w - place.w).abs() < 1.0;
        if sheet.place.is_some_and(same) {
            sheet.place = Some(place);
        }
    }

    /// Finds a spot of this size for a sheet that has none yet. When none
    /// is free, the open sheets are laid out anew to make room, around the
    /// ones the user has moved or pinned, some in their small form. `at` is
    /// where the user typed what made it.
    pub fn settle(&mut self, id: &str, w: f64, h: f64, at: Option<(f64, f64)>, room: Rect) {
        let taken = self.others(id, room);
        if let Some(sheet) = self.sheet_mut(id).filter(|s| s.place.is_none()) {
            sheet.full = Some((w, h));
            if sheet.small {
                let w = w.min(layout::WIDTH);
                let spot = layout::place(w, layout::MIN_HEIGHT, &taken, room);
                sheet.place = Some(spot);
                return;
            }
            let there = at
                .filter(|(x, y)| x.is_finite() && y.is_finite())
                .and_then(|at| layout::near(at, w, h, &taken, room));
            let spot = there.unwrap_or_else(|| layout::place(w, h, &taken, room));
            sheet.place = Some(spot);
            let short = spot.h + 1.0 < sheet.needs(room);
            if short || !layout::is_free(&spot, &taken) {
                self.make_all_fit(room, Some(id));
            }
        }
    }

    /// A message from a program on this computer. Programs may only change
    /// and remove sheets that a program made.
    pub fn take(&mut self, message: Message, now: i64) -> Result<String, Refusal> {
        let refuse = |code, why: &str| {
            Err(Refusal {
                code,
                at: "/surfaceId".to_string(),
                why: why.to_string(),
            })
        };
        let id = message.surface_id().to_string();
        let theirs = self.sheet(&id).map(|sheet| sheet.origin == Origin::Program);
        match (&message, theirs) {
            (_, Some(false)) => {
                return refuse("wrong_owner", "a program may change only programs' sheets")
            }
            (Message::Create(_), Some(true)) => {
                return refuse("invalid_graph", "this sheet is on the canvas already")
            }
            (Message::Create(_), None) => {}
            (_, None) => return refuse("unknown_surface", "no sheet has this name"),
            _ => {}
        }
        match message {
            Message::Create(surface) => {
                let title = surface.title().to_string();
                let made = self
                    .add(&title, Origin::Program, |_| None, now)
                    .or_else(|why| refuse("quota_exceeded", &why))?;
                if let Some(sheet) = self.sheet_mut(&made) {
                    sheet.id = id.clone();
                    sheet.surface = Some(surface);
                }
            }
            Message::Delete { .. } => {
                self.close(&id);
            }
            change => {
                let Some(Some(old)) = self.sheet(&id).map(|sheet| sheet.surface.as_ref()) else {
                    return refuse("unknown_surface", "the sheet is empty");
                };
                let next = old.apply(&change)?;
                self.fill(&id, next, now);
            }
        }
        Ok(id)
    }

    /// What goes in the file.
    fn saved(&self) -> Board {
        let mut out = self.clone();
        let boards = out.others.iter_mut().map(|b| (&mut b.sheets, &mut b.looks));
        for (sheets, looks) in std::iter::once((&mut out.sheets, &mut out.looks)).chain(boards) {
            for sheet in sheets.iter().filter(|sheet| sheet.transient()) {
                looks.forget_sheet(&sheet.id);
            }
            sheets.retain(|sheet| !sheet.transient());
        }
        for sheet in out.everywhere_mut() {
            if matches!(
                sheet.origin,
                Origin::Computer { .. } | Origin::Live { .. } | Origin::Item { .. }
            ) {
                // Read or fetched again soon: nothing to save each time.
                sheet.surface = None;
                sheet.changed = sheet.made;
            }
        }
        out
    }
}

fn load(path: &Path) -> std::io::Result<Board> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(std::io::Error::other),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Board::default()),
        Err(e) => Err(e),
    }
}

fn save(path: &Path, board: &Board) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(&board.saved()).map_err(std::io::Error::other)?;
    let partial = path.with_extension("json.partial");
    crate::private::write(&partial, text)?;
    std::fs::rename(&partial, path)
}

/// Keeps other processes from changing the file until it is dropped.
fn lock(path: &Path) -> std::io::Result<std::fs::File> {
    let beside = path.with_extension("lock");
    if !beside.exists() {
        crate::private::write(&beside, "")?;
    }
    let held = std::fs::File::options().write(true).open(&beside)?;
    held.lock()?;
    Ok(held)
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// The canvas in memory, with its file.
#[derive(Debug)]
pub struct Shelf {
    path: PathBuf,
    board: Board,
    seen: Option<(SystemTime, u64)>,
    /// Another process's change was taken in and not told of yet.
    news: bool,
}

impl Shelf {
    /// The canvas kept in `folder`. A file that cannot be read is put
    /// aside as `canvas.json.broken`, and the canvas starts empty.
    pub fn open(folder: &Path) -> Self {
        let path = folder.join(super::FILE);
        let seen = stamp(&path);
        let board = load(&path).unwrap_or_else(|e| {
            eprintln!("the canvas could not be read and starts empty: {e}");
            let _ = std::fs::rename(&path, path.with_extension("json.broken"));
            Board::default()
        });
        Self {
            path,
            board,
            seen,
            news: false,
        }
    }

    pub fn board(&self) -> &Board {
        &self.board
    }

    /// Takes in what another process changed in the file. True when it did
    /// since the last time this was asked, also when a change made here in
    /// between already took it in.
    pub fn sync(&mut self) -> bool {
        self.take_in();
        std::mem::take(&mut self.news)
    }

    fn take_in(&mut self) {
        // Before reading, so that a change right after is not missed.
        let now = stamp(&self.path);
        if now == self.seen {
            return;
        }
        // Read halfway or broken by hand: what is in memory stays.
        if let Ok(file) = load(&self.path) {
            self.seen = now;
            self.merge(file);
            self.news = true;
        }
    }

    /// The file's sheets, with what only memory has. Closed sheets are
    /// dropped: the change may have been to forget what is on one.
    fn merge(&mut self, mut file: Board) {
        let mut old = std::mem::take(&mut self.board);
        if old.name == file.name {
            file.looks.trial = old.looks.trial.take();
        }
        let open = old.at();
        for (at, name) in old.names().into_iter().enumerate() {
            let (sheets, looks) = if at == open {
                (std::mem::take(&mut old.sheets), &old.looks)
            } else {
                let board = old.folded(at);
                let board = &mut old.others[board];
                (std::mem::take(&mut board.sheets), &board.looks)
            };
            for sheet in sheets {
                match file.sheet_mut(&sheet.id) {
                    Some(new) if new.surface.is_none() => new.surface = sheet.surface,
                    None if sheet.transient() => {
                        let add = |board: &mut Board| {
                            if let Some(look) = looks.sheets.get(&sheet.id) {
                                board.looks.sheets.insert(sheet.id.clone(), look.clone());
                            }
                            board.sheets.push(sheet);
                        };
                        // Its board may have been removed or renamed.
                        let there = file.find(&name).is_ok();
                        let name = if there {
                            name.clone()
                        } else {
                            file.name().to_string()
                        };
                        let trial = file.looks.trial.take();
                        let _ = file.on(&name, add);
                        file.looks.trial = trial;
                    }
                    _ => {}
                }
            }
        }
        file.counter = file.counter.max(old.counter);
        self.board = file;
    }

    /// Changes the canvas and saves it, while no other process can. When
    /// it cannot be saved, the change still stands until the app ends, and
    /// the reason is printed.
    pub fn change<R>(&mut self, change: impl FnOnce(&mut Board) -> R) -> R {
        let held = lock(&self.path);
        self.take_in();
        let before = self.board.saved();
        let out = change(&mut self.board);
        if self.board.saved() != before {
            let saved = held.and_then(|_held| {
                save(&self.path, &self.board)?;
                self.seen = stamp(&self.path);
                Ok(())
            });
            if let Err(e) = saved {
                eprintln!("the canvas could not be saved: {e}");
            }
        }
        out
    }
}

/// Changes the file in `folder` from outside the app.
pub fn change_in<R>(folder: &Path, change: impl FnOnce(&mut Board) -> R) -> std::io::Result<R> {
    let path = folder.join(super::FILE);
    let _held = lock(&path)?;
    let mut board = load(&path)?;
    let out = change(&mut board);
    // Sheets from this computer have no contents in the file; `save`
    // leaves them that way.
    save(&path, &board)?;
    Ok(out)
}

/// The canvas saved in `folder`, for looking at.
pub fn read_in(folder: &Path) -> std::io::Result<Board> {
    load(&folder.join(super::FILE))
}

/// Takes sheets off the saved canvas whose words `mentioned` finds, whole:
/// a table without the row that was forgotten would still tell. Returns
/// how many; with `apply` unset it only counts.
pub fn redact_in(
    folder: &Path,
    apply: bool,
    mentioned: impl Fn(&str) -> bool,
) -> std::io::Result<usize> {
    let hits = |board: &Board| -> Vec<String> {
        board
            .everywhere()
            .filter(|sheet| sheet.words().lines().any(&mentioned))
            .map(|sheet| sheet.id.clone())
            .collect()
    };
    if apply {
        // An unreadable copy put aside earlier cannot be searched.
        let _ = std::fs::remove_file(folder.join(super::FILE).with_extension("json.broken"));
    }
    let named = |board: &Board| -> Vec<String> {
        let others = board.others.iter().map(|board| &board.name);
        let mut names: Vec<String> = others.chain([&board.name]).cloned().collect();
        names.retain(|name| !name.is_empty() && mentioned(name));
        names
    };
    let saved = read_in(folder)?;
    let found = hits(&saved);
    // Written also when nothing is found: an app that runs then drops the
    // closed sheets it could bring back, which are not in the file.
    if !apply || !folder.join(super::FILE).exists() {
        return Ok(found.len() + named(&saved).len());
    }
    change_in(folder, |board| {
        let found = hits(board);
        for id in &found {
            board.close(id);
        }
        // A board stays, under another name.
        let names = named(board);
        for name in &names {
            let _ = board.rename_board(name, &board.numbered());
        }
        found.len() + names.len()
    })
}

/// Takes the sheets a brain wrote off the saved canvas, when the
/// conversation they came from is erased. Returns how many.
pub fn wipe_in(folder: &Path) -> std::io::Result<usize> {
    super::since::wipe_in(folder);
    let _ = std::fs::remove_file(folder.join(super::FILE).with_extension("json.broken"));
    if !folder.join(super::FILE).exists() {
        return Ok(0);
    }
    change_in(folder, |board| {
        let ids: Vec<String> = board
            .everywhere()
            .filter(|sheet| matches!(sheet.origin, Origin::Bot { .. }))
            .map(|sheet| sheet.id.clone())
            .collect();
        ids.iter().filter(|id| board.close(id)).count()
    })
}

#[cfg(test)]
mod tests {
    use super::super::compose;
    use super::super::look::Changes;
    use super::super::surface::decode;
    use super::*;

    fn bot() -> Origin {
        Origin::Bot {
            by: "ollama".to_string(),
            away: false,
        }
    }

    fn written(board: &mut Board, title: &str, text: &str) -> String {
        board
            .add(title, bot(), |id| Some(compose::sheet(id, title, text)), 1)
            .unwrap()
    }

    /// Cards of prices, as many as `n`, each needing 300 units.
    fn full_board(n: usize, room: Rect) -> Board {
        let mut board = Board::default();
        for at in 0..n {
            let mut item = super::super::item::price_chart("ETH", "USD");
            item.name = format!("Card {at}");
            let id = board.show_item(item, false, at as i64).unwrap();
            board.settle(&id, 344.0, 300.0, None, room);
        }
        board
    }

    #[test]
    fn ten_cards_fit_and_none_is_cut_off() {
        let room = Rect::new(0.0, 0.0, 1120.0, 660.0);
        let mut board = full_board(3, room);
        assert!(board.sheets.iter().all(|sheet| !sheet.small));
        board = full_board(10, room);
        let whole = |board: &Board| {
            let (places, crowded) = board.shown(room);
            assert!(!crowded);
            for (at, place) in places.iter().enumerate() {
                let place = place.unwrap();
                assert!(
                    place.h + 1.0 >= board.sheets[at].needs(room),
                    "{at}: {place:?}"
                );
                for other in places[..at].iter().flatten() {
                    assert!(layout::is_free(&place, &[*other]), "{place:?} {other:?}");
                }
            }
        };
        whole(&board);
        // The newest is there in full; the oldest went small.
        assert!(!board.sheets[9].small && board.sheets[0].small);
        let first = board.sheets[0].id.clone();
        board.set_small(&first, false, room);
        assert!(!board.sheets[0].small);
        whole(&board);
        board.tidy(room);
        whole(&board);
        board.arrange(&first, How::Small, room);
        assert!(board.sheets[0].small);
        assert_eq!(board.sheets[0].full, Some((344.0, 300.0)));
    }

    #[test]
    fn opening_a_card_moves_only_its_own_column() {
        let room = Rect::new(0.0, 0.0, 1120.0, 668.0);
        let mut board = full_board(8, room);
        let before = board.sheets.clone();
        let id = board.sheets[0].id.clone();
        let own = before[0].place.unwrap();
        board.set_small(&id, false, room);
        assert!(!board.sheets[0].small);
        assert_eq!(board.sheets[0].place.unwrap().x, own.x);
        for (was, is) in before.iter().zip(&board.sheets).skip(1) {
            if was.place.unwrap().x != own.x {
                assert_eq!((was.place, was.small), (is.place, is.small));
            }
        }
    }

    #[test]
    fn a_card_that_grows_stays_where_it_was_put() {
        let room = Rect::new(0.0, 0.0, 1120.0, 668.0);
        let mut board = Board::default();
        let id = board.add("One", Origin::You, |_| None, 1).unwrap();
        board.settle(&id, 400.0, 300.0, Some((60.0, 340.0)), room);
        let before = board.sheet(&id).unwrap().place.unwrap();
        board.measured(&id, 400.0, 600.0, room);
        let after = board.sheet(&id).unwrap().place.unwrap();
        assert_eq!((after.x, after.w, after.h), (before.x, before.w, 600.0));
        assert!(after.y + after.h <= room.h, "{after:?}");
    }

    #[test]
    fn no_card_turns_small_while_there_is_room_beside() {
        let room = Rect::new(0.0, 0.0, 1100.0, 640.0);
        let mut board = full_board(2, room);
        // Both typed into one column, and then the second one's contents come.
        board.sheets[0].place = Some(Rect::new(385.0, 18.0, 349.0, 300.0));
        board.sheets[1].place = Some(Rect::new(385.0, 336.0, 349.0, 286.0));
        let id = board.sheets[1].id.clone();
        board.measured(&id, 349.0, 420.0, room);
        assert!(board.sheets.iter().all(|sheet| !sheet.small));
        assert_eq!(board.sheets[1].place.unwrap().h, 420.0);
        assert_eq!(board.sheets[0].place.unwrap().h, 300.0);
    }

    #[test]
    fn a_card_asked_to_be_small_stays_so() {
        let room = Rect::new(0.0, 0.0, 1100.0, 640.0);
        let mut board = full_board(8, room);
        assert!(board.sheets.iter().any(|sheet| sheet.tucked));
        let ids: Vec<String> = board.sheets.iter().map(|s| s.id.clone()).collect();
        for id in &ids {
            board.arrange(id, How::Small, room);
        }
        board.fit_room(room);
        assert!(board.sheets.iter().all(|sheet| sheet.small));
    }

    #[test]
    fn a_late_word_on_its_height_does_not_stretch_a_small_card() {
        let room = Rect::new(0.0, 0.0, 1100.0, 640.0);
        let mut board = full_board(2, room);
        let id = board.sheets[0].id.clone();
        let place = board.sheets[0].place.unwrap();
        board.follow(&id, Rect { h: 320.0, ..place }, room);
        assert_eq!(board.sheets[0].place.unwrap().h, 320.0);
        board.set_small(&id, true, room);
        board.follow(&id, Rect { h: 303.0, ..place }, room);
        assert_eq!(board.sheets[0].place.unwrap().h, layout::MIN_HEIGHT);
        // Nor does it bring back a place the sheet has left.
        let other = board.sheets[1].id.clone();
        let there = board.sheets[1].place;
        board.follow(&other, Rect::new(0.0, 0.0, 200.0, 300.0), room);
        assert_eq!(board.sheets[1].place, there);
    }

    #[test]
    fn cards_open_again_when_the_window_grows() {
        let large = Rect::new(0.0, 0.0, 1120.0, 660.0);
        let mut board = full_board(6, large);
        let small = |board: &Board| board.sheets.iter().filter(|sheet| sheet.small).count();
        assert_eq!(small(&board), 0);
        board.fit_room(Rect::new(0.0, 0.0, 760.0, 500.0));
        assert!(small(&board) > 2, "{}", small(&board));
        let first = board.sheets[0].id.clone();
        // This one the user wants small.
        board.set_small(&first, false, large);
        board.set_small(&first, true, large);
        board.fit_room(large);
        assert_eq!(small(&board), 1);
        assert!(board.sheets[0].small);
    }

    #[test]
    fn a_card_that_grows_makes_the_others_give_way() {
        let room = Rect::new(0.0, 0.0, 720.0, 660.0);
        let mut board = full_board(4, room);
        assert!(board.sheets.iter().all(|sheet| !sheet.small));
        let last = board.sheets[3].id.clone();
        board.measured(&last, 344.0, 460.0, room);
        assert!(!board.sheets[3].small);
        assert!(board.sheets[3].place.unwrap().h >= 460.0);
        assert!(board.sheets[..3].iter().any(|sheet| sheet.small));
        // One the user put somewhere is left alone.
        let mut board = full_board(4, room);
        let first = board.sheets[0].id.clone();
        let place = board.sheets[0].place.unwrap();
        board.put(
            &first,
            Rect {
                x: place.x + 4.0,
                ..place
            },
            room,
        );
        board.measured(&last, 344.0, 460.0, room);
        assert!(!board.sheets[0].small);
    }

    #[test]
    fn a_full_canvas_makes_room_but_leaves_what_the_user_placed() {
        let room = Rect::new(0.0, 0.0, 1120.0, 700.0);
        let mut board = Board::default();
        let ids: Vec<String> = (0..6)
            .map(|n| written(&mut board, &format!("Sheet {n}"), "text"))
            .collect();
        let place = |board: &Board, n: usize| board.sheet(&ids[n]).unwrap().place;
        for id in &ids[..5] {
            board.settle(id, 344.0, 460.0, None, room);
        }
        assert_eq!(place(&board, 5), None);
        let laid: Vec<Rect> = (0..5).filter_map(|n| place(&board, n)).collect();
        for (n, spot) in laid.iter().enumerate() {
            assert!(layout::is_free(spot, &laid[n + 1..]), "{laid:?}");
        }
        board.sheet_mut(&ids[0]).unwrap().moved = true;
        board.settle(&ids[5], 344.0, 460.0, None, room);
        assert_eq!(place(&board, 0), Some(laid[0]));
        let laid: Vec<Rect> = (0..6).filter_map(|n| place(&board, n)).collect();
        for (n, spot) in laid.iter().enumerate() {
            assert!(layout::is_free(spot, &laid[n + 1..]), "{laid:?}");
        }
        // The same with a pinned one.
        board.sheet_mut(&ids[0]).unwrap().pinned = true;
        board.tidy(room);
        assert_eq!(place(&board, 0), Some(laid[0]));
        assert_eq!(
            board.shown(room),
            (board.sheets.iter().map(|s| s.place).collect(), false)
        );
    }

    #[test]
    fn a_smaller_window_keeps_every_sheet_in_sight() {
        let room = Rect::new(0.0, 0.0, 1120.0, 640.0);
        let small = Rect::new(0.0, 0.0, 780.0, 480.0);
        let mut board = Board::default();
        for n in 0..3 {
            let id = written(&mut board, &format!("Sheet {n}"), "text");
            board.settle(&id, 344.0, 400.0, None, room);
        }
        let own: Vec<_> = board.sheets.iter().map(|s| s.place).collect();
        assert_eq!(board.shown(room), (own.clone(), false));
        let inside = |spots: &[Rect]| {
            spots
                .iter()
                .all(|s| s.x >= 0.0 && s.y >= 0.0 && s.x + s.w <= 780.0 && s.y + s.h <= 480.0)
        };
        let seen: Vec<Rect> = board.shown(small).0.into_iter().flatten().collect();
        assert!(inside(&seen), "{seen:?}");
        for (n, spot) in seen.iter().enumerate() {
            assert!(layout::is_free(spot, &seen[n + 1..]), "{seen:?}");
        }
        // Its own places are kept, until the user moves one.
        assert_eq!(board.shown(room), (own.clone(), false));
        let id = board.sheets[0].id.clone();
        board.put(&id, Rect::new(10.0, 10.0, 300.0, 200.0), small);
        let after: Vec<Rect> = board.shown(small).0.into_iter().flatten().collect();
        assert_eq!(after[0], Rect::new(10.0, 10.0, 300.0, 200.0));
        assert!(board.sheets[0].sized);
        // Only moved, it still follows its text.
        let other = board.sheets[1].id.clone();
        let mut only_moved = board.clone();
        let place = Rect {
            x: 30.0,
            ..after[1]
        };
        only_moved.put(&other, place, small);
        assert!(only_moved.sheets[1].moved && !only_moved.sheets[1].sized);
        assert_eq!(after[1..], seen[1..]);
        // Too small for them all: they are to scroll.
        assert!(board.shown(Rect::new(0.0, 0.0, 730.0, 200.0)).1);
    }

    #[test]
    fn a_sheet_that_grew_in_a_larger_window_moves_no_other() {
        let room = Rect::new(0.0, 0.0, 1066.0, 600.0);
        let mut board = Board::default();
        for (n, h) in [266.0, 300.0, 420.0, 232.0, 380.0, 260.0, 340.0]
            .into_iter()
            .enumerate()
        {
            let id = written(&mut board, &format!("Sheet {n}"), "text");
            board.settle(&id, 344.0, h, None, room);
        }
        board.sheets[0].pinned = true;
        board.tidy(room);
        let before = board.shown(room);
        assert!(!before.1);
        // The lowest sheets grow into what a larger window adds.
        for sheet in &mut board.sheets {
            let place = sheet.place.as_mut().unwrap();
            if !sheet.pinned && place.y + place.h > 570.0 {
                place.h += 64.0;
            }
        }
        let own: Vec<_> = board.sheets.iter().map(|s| s.place).collect();
        assert_eq!(board.shown(Rect::new(0.0, 0.0, 1146.0, 700.0)).0, own);
        assert_eq!(board.shown(room), before);
    }

    #[test]
    fn a_table_keeps_its_order_while_it_has_the_column() {
        let mut board = Board::default();
        let id = written(
            &mut board,
            "Costs",
            "| Item | Price |\n|---|---|\n| Tent | 2 |",
        );
        let surface = board.sheet(&id).unwrap().surface.clone().unwrap();
        let part = surface
            .reading()
            .into_iter()
            .find(|(_, _, slot)| matches!(slot, Slot::Table { .. }))
            .map(|(part, _, _)| part.to_string())
            .unwrap();
        board.sheet_mut(&id).unwrap().edits.pick(&part, "1 down");
        let more = "| Item | Price |\n|---|---|\n| Tent | 2 |\n| Map | 1 |";
        let more = crate::canvas::compose::sheet(&id, "Costs", more);
        board.fill(&id, more, 2);
        let picked = |board: &Board| board.sheet(&id).unwrap().edits.picked(&part).is_some();
        assert!(picked(&board));
        let less = crate::canvas::compose::sheet(&id, "Costs", "| Item |\n|---|\n| Tent |");
        board.fill(&id, less, 3);
        assert!(!picked(&board));
    }

    #[test]
    fn the_canvas_comes_back_as_it_was() {
        let folder = tempfile::tempdir().unwrap();
        let mut shelf = Shelf::open(folder.path());
        let id = shelf.change(|b| written(b, "Trip", "- [ ] pack\n- [ ] book"));
        let part = shelf
            .board()
            .sheet(&id)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .reading()[0]
            .0
            .to_string();
        shelf.change(|b| {
            let sheet = b.sheet_mut(&id).unwrap();
            let Some(Slot::Checklist { items }) = sheet.surface.as_ref().unwrap().slot(&part)
            else {
                panic!()
            };
            let key = items[0].key.clone();
            sheet.edits.tick(&part, &key, true);
            sheet.pinned = true;
        });
        let again = Shelf::open(folder.path());
        assert_eq!(again.board().sheets, shelf.board().sheets);
        assert!(again
            .board()
            .sheet(&id)
            .unwrap()
            .markdown()
            .contains("[x] pack"));
    }

    #[test]
    fn what_must_not_be_saved_is_not() {
        let folder = tempfile::tempdir().unwrap();
        let mut shelf = Shelf::open(folder.path());
        shelf.change(|b| {
            let id = written(b, "Secret plan", "whisper");
            b.sheet_mut(&id).unwrap().private = true;
            let day = b.show_topics("My day", &[Topic::Day], 1).unwrap();
            b.fill(&day, compose::sheet(&day, "My day", "dentist at nine"), 2);
        });
        let text = std::fs::read_to_string(folder.path().join(super::super::FILE)).unwrap();
        assert!(
            !text.contains("Secret") && !text.contains("whisper"),
            "{text}"
        );
        assert!(!text.contains("dentist"), "{text}");
        assert!(text.contains("My day"));
        // All are still there while the app runs, also after a change
        // from outside.
        change_in(folder.path(), |b| written(b, "Other", "x")).unwrap();
        assert!(shelf.sync());
        assert!(!shelf.sync());
        assert_eq!(shelf.board().sheets.len(), 3);
        let day = shelf.board().sheets.iter().find(|s| s.title == "My day");
        assert!(day.unwrap().markdown().contains("dentist"));
        assert!(shelf.change(|b| b.end_private()));
        assert!(!shelf
            .board()
            .sheets
            .iter()
            .any(|s| s.title == "Secret plan"));
    }

    #[test]
    fn two_writers_do_not_undo_each_other() {
        let folder = tempfile::tempdir().unwrap();
        let mut shelf = Shelf::open(folder.path());
        shelf.change(|b| written(b, "One", "a"));
        change_in(folder.path(), |b| written(b, "Two", "b")).unwrap();
        shelf.change(|b| written(b, "Three", "c"));
        let titles: Vec<String> = read_in(folder.path())
            .unwrap()
            .sheets
            .into_iter()
            .map(|s| s.title)
            .collect();
        assert_eq!(titles, ["One", "Two", "Three"]);
    }

    #[test]
    fn a_program_touches_only_programs_sheets() {
        let mut board = Board::default();
        let mine = written(&mut board, "Mine", "text");
        let made = decode(super::super::surface::tests::OPS).unwrap();
        assert_eq!(board.take(made.clone(), 1).unwrap(), "s_ops");
        assert_eq!(board.take(made, 1).unwrap_err().code, "invalid_graph");
        let delete = |id: &str| Message::Delete {
            surface: id.to_string(),
        };
        assert_eq!(
            board.take(delete(&mine), 1).unwrap_err().code,
            "wrong_owner"
        );
        assert_eq!(
            board.take(delete("s_no"), 1).unwrap_err().code,
            "unknown_surface"
        );
        let fresh = decode(include_bytes!("fixtures/02-refresh.json")).unwrap();
        board
            .sheet_mut("s_ops")
            .unwrap()
            .edits
            .write("notes", "mine");
        board.take(fresh, 9).unwrap();
        let ops = board.sheet("s_ops").unwrap();
        assert_eq!((ops.changed, ops.edits.note("notes")), (9, Some("mine")));
        board.take(delete("s_ops"), 1).unwrap();
        assert!(board.sheet("s_ops").is_none());
        board.bring_back().unwrap();
        assert!(board.sheet("s_ops").is_some());
    }

    #[test]
    fn a_full_canvas_lets_go_of_the_oldest_only() {
        let mut board = Board::default();
        let first = written(&mut board, "First", "a");
        board.sheet_mut(&first).unwrap().pinned = true;
        for n in 0..MAX_SHEETS {
            written(&mut board, &format!("Sheet {n}"), "a");
        }
        assert_eq!(board.sheets.len(), MAX_SHEETS);
        assert!(board.sheet(&first).is_some());
        assert!(!board.sheets.iter().any(|s| s.title == "Sheet 0"));
        for sheet in &mut board.sheets {
            sheet.pinned = true;
        }
        assert!(board.add("More", Origin::You, |_| None, 1).is_err());
    }

    #[test]
    fn forgetting_takes_the_sheet() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(redact_in(folder.path(), true, |_| true).unwrap(), 0);
        let mut shelf = Shelf::open(folder.path());
        shelf.change(|b| {
            written(
                b,
                "Drinks",
                "| Who | What |\n|---|---|\n| Sam | green tea |",
            );
            written(b, "Other", "coffee");
        });
        let tea = |text: &str| text.contains("green tea");
        assert_eq!(redact_in(folder.path(), false, tea).unwrap(), 1);
        assert_eq!(redact_in(folder.path(), true, tea).unwrap(), 1);
        shelf.sync();
        assert_eq!(shelf.board().sheets.len(), 1);
        assert!(!shelf.board().can_bring_back());
        let text = std::fs::read_to_string(folder.path().join(super::super::FILE)).unwrap();
        assert!(!text.contains("tea"));
    }

    #[test]
    fn a_broken_file_is_put_aside() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join(super::super::FILE), "{ nope").unwrap();
        assert!(Shelf::open(folder.path()).board().sheets.is_empty());
        assert!(folder.path().join("canvas.json.broken").exists());
    }

    #[test]
    fn a_fetched_sheet_saves_only_what_to_fetch() {
        let home = tempfile::tempdir().unwrap();
        let feed = Feed::Issues {
            repo: "dana/recipes".into(),
        };
        let mut shelf = Shelf::open(home.path());
        let (id, new) = shelf.change(|b| b.show_feed(&feed, 1)).unwrap();
        assert!(new);
        let surface = super::super::compose::sheet(&id, "Issues", "a secret plan");
        shelf.change(|b| b.fill(&id, surface, 2));
        let text = std::fs::read_to_string(home.path().join(super::super::FILE)).unwrap();
        assert!(text.contains("dana/recipes") && !text.contains("secret plan"));
        assert_eq!(shelf.change(|b| b.show_feed(&feed, 3)), Ok((id, false)));
        let bad = Feed::Issues { repo: "x".into() };
        assert!(shelf.change(|b| b.show_feed(&bad, 3)).is_err());
        // Its name is a mention, though its contents are not in the file.
        let named = read_in(home.path()).unwrap();
        assert!(named.sheets[0].words().contains("dana/recipes"));
    }

    #[test]
    fn a_change_from_outside_is_told_of_once_whoever_took_it_in() {
        let folder = tempfile::tempdir().unwrap();
        let mut shelf = Shelf::open(folder.path());
        let id = shelf.change(|b| written(b, "Trip", "pack"));
        assert!(!shelf.sync());
        change_in(folder.path(), |b| written(b, "Other", "text")).unwrap();
        // Typing on a sheet takes it in too, and draws nothing.
        shelf.change(|b| b.sheet_mut(&id).unwrap().edits.write("own", "a"));
        assert_eq!(shelf.board().sheets.len(), 2);
        assert!(shelf.sync());
        assert!(!shelf.sync());
    }

    #[test]
    fn forgetting_reaches_a_closed_sheet_of_the_running_app() {
        let folder = tempfile::tempdir().unwrap();
        let mut shelf = Shelf::open(folder.path());
        let id = shelf.change(|b| written(b, "Tea", "green tea"));
        shelf.change(|b| b.close(&id));
        assert!(shelf.board().can_bring_back());
        let tea = |text: &str| text.contains("tea");
        assert_eq!(redact_in(folder.path(), true, tea).unwrap(), 0);
        // The file is as long as before, and Windows may give two writes this
        // close together the same time. By hand they are further apart.
        let later = shelf.seen.unwrap().0 + std::time::Duration::from_secs(1);
        let file = std::fs::File::options().write(true).open(&shelf.path);
        file.unwrap().set_modified(later).unwrap();
        assert!(shelf.sync());
        assert!(!shelf.board().can_bring_back());
    }

    #[test]
    fn ticks_outlast_the_wait_for_fresh_contents() {
        let mut board = Board::default();
        let id = written(&mut board, "Trip", "- [ ] pack\n- [ ] book");
        let whole = board.sheet(&id).unwrap().surface.clone().unwrap();
        let part = whole.reading()[0].0.to_string();
        board.sheet_mut(&id).unwrap().edits.tick(&part, "a", true);
        let wait = compose::sheet(&id, "Trip", "One moment");
        board.fill_meanwhile(&id, wait, 2);
        board.fill(&id, whole, 3);
        assert_eq!(
            board.sheet(&id).unwrap().edits.ticked(&part, "a"),
            Some(true)
        );
    }

    #[test]
    fn a_changed_item_goes_back_or_is_kept_and_its_contents_are_not_saved() {
        let home = tempfile::tempdir().unwrap();
        let item = super::super::item::price_chart("BTC", "USD");
        let mut shelf = Shelf::open(home.path());
        let id = shelf
            .change(|b| b.show_item(item.clone(), false, 1))
            .unwrap();
        // The same one is not put up twice.
        assert_eq!(
            shelf.change(|b| b.show_item(item.clone(), false, 2)),
            Ok(id.clone())
        );
        let surface = compose::sheet(&id, "Bitcoin price", "a secret price");
        shelf.change(|b| b.fill(&id, surface, 2));
        let renamed = |name: &str| Item {
            name: name.to_string(),
            ..item.clone()
        };
        shelf
            .change(|b| b.change_item(&id, renamed("One")))
            .unwrap();
        shelf
            .change(|b| b.change_item(&id, renamed("Two")))
            .unwrap();
        assert_eq!(shelf.board().sheet(&id).unwrap().title, "Two");
        // Back to the last one that was fine, not to the one before.
        assert!(shelf.change(|b| b.undo_item(&id)));
        assert_eq!(shelf.board().sheet(&id).unwrap().title, "Bitcoin price");
        assert!(!shelf.change(|b| b.undo_item(&id)));
        shelf
            .change(|b| b.change_item(&id, renamed("Coin")))
            .unwrap();
        let (now, old) = shelf.change(|b| b.keep_item(&id)).unwrap();
        assert_eq!((now.name.as_str(), old), ("Coin", Some(item.clone())));
        let text = std::fs::read_to_string(home.path().join(super::super::FILE)).unwrap();
        assert!(text.contains("BTC") && !text.contains("secret price"));
        let bad = renamed("");
        assert!(shelf.change(|b| b.change_item(&id, bad)).is_err());
    }

    #[test]
    fn boards_keep_their_order_sheets_and_look() {
        let mut board = Board::default();
        let tent = written(&mut board, "Tent", "text");
        assert_eq!(board.names(), ["Main"]);
        board.rename_board("main", "personal").unwrap();
        board.new_board("  work ").unwrap();
        board.new_board("").unwrap();
        assert_eq!(board.names(), ["Personal", "Work", "Board 3"]);
        assert_eq!((board.name(), board.at()), ("Board 3", 2));
        board.switch("WORK").unwrap();
        assert!(board.sheets.is_empty());
        let plan = written(&mut board, "Plan", "text");
        assert_eq!(board.names(), ["Personal", "Work", "Board 3"]);
        assert_eq!(board.counts(), [1, 1, 0]);
        // A sheet on a folded board is still found, but not in front.
        assert!(board.sheet(&tent).is_some() && !board.has(&tent));
        assert_eq!(board.front().unwrap().id, plan);
        // A name is not used twice.
        assert!(board.rename_board("Work", "personal").is_err());
        assert!(board.switch("Travel").is_err());
        board.new_board("Personal").unwrap();
        assert_eq!(board.at(), 0);
        let on = board.on("Work", |b| b.sheets.len());
        assert_eq!((on, board.name()), (Ok(1), "Personal"));
        for n in 0..10 {
            let _ = board.new_board(&format!("More {n}"));
        }
        assert_eq!(board.names().len(), MAX_BOARDS);
    }

    #[test]
    fn a_sheet_moves_with_its_look_and_a_removed_board_comes_back() {
        let mut board = Board::default();
        let id = written(&mut board, "Tent", "text");
        board.sheet_mut(&id).unwrap().place = Some(Rect::new(0.0, 0.0, 300.0, 200.0));
        let look = Changes {
            font_scale: Some(130),
            ..Changes::default()
        };
        board.looks.sheets.insert(id.clone(), look.clone());
        board.new_board("Work").unwrap();
        board.move_sheet(&id, "Work").unwrap();
        assert_eq!(board.counts(), [0, 1]);
        assert_eq!(board.sheet(&id).unwrap().place, None);
        assert_eq!(board.looks.sheets.get(&id), Some(&look));
        // From the open board to a folded one, too.
        board.move_sheet(&id, "Main").unwrap();
        assert_eq!((board.counts(), board.name()), (vec![1, 0], "Work"));
        assert!(board.looks.sheets.is_empty());

        board.remove_board("Main").unwrap();
        assert_eq!((board.names(), board.at()), (vec!["Work".to_string()], 0));
        assert!(board.remove_board("Work").is_err());
        assert!(board.sheet(&id).is_none() && board.brings_back_board());
        board.bring_back().unwrap();
        assert_eq!((board.names().len(), board.name()), (2, "Main"));
        assert!(board.has(&id));
        // The open one goes: the one beside it opens.
        board.remove_board("Main").unwrap();
        assert_eq!(board.name(), "Work");
    }

    #[test]
    fn every_board_is_saved_merged_and_forgotten_from() {
        let folder = tempfile::tempdir().unwrap();
        let mut shelf = Shelf::open(folder.path());
        let (dana, secret) = shelf.change(|board| {
            let dana = written(board, "Tent", "Ask Dana");
            let secret = written(board, "Secret", "x");
            board.sheet_mut(&secret).unwrap().private = true;
            board.new_board("Dana").unwrap();
            (dana, secret)
        });
        let saved = read_in(folder.path()).unwrap();
        assert_eq!((saved.names().len(), saved.at()), (2, 1));
        assert!(saved.sheet(&dana).is_some() && saved.sheet(&secret).is_none());

        let mentioned = |line: &str| line.contains("Dana");
        assert_eq!(redact_in(folder.path(), false, mentioned).unwrap(), 2);
        assert_eq!(redact_in(folder.path(), true, mentioned).unwrap(), 2);
        assert!(shelf.sync());
        assert_eq!(shelf.board().names(), ["Main", "Board 3"]);
        assert!(shelf.board().sheet(&dana).is_none());
        // What only memory has is still on its own board.
        assert!(shelf.board().sheet(&secret).is_some() && !shelf.board().has(&secret));
        assert!(shelf.change(Board::end_private));
        assert!(shelf.board().sheet(&secret).is_none());

        let bot = shelf.change(|board| {
            let origin = Origin::Bot {
                by: String::new(),
                away: false,
            };
            let id = board.add("Answer", origin, |_| None, 0).unwrap();
            board.switch("Main").unwrap();
            id
        });
        assert_eq!(wipe_in(folder.path()).unwrap(), 1);
        assert!(read_in(folder.path()).unwrap().sheet(&bot).is_none());
    }
}
