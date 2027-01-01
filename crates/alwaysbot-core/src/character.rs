//! Character packs: what the pet looks like when it roams the screen.
//!
//! A pack is a folder with a `character.toml` and the pictures it names. The
//! body is a set of parts (head, arms, legs, claws...), each a box placed on
//! the pet and either filled with a color or showing a picture. The page
//! animates parts by their role, so a pack only draws; it never says how to
//! move. The bot's face is always AlwaysBot's own, drawn onto the part the
//! pack names, so every mood works with every character.
//!
//! Packs are data only. Nothing in one is run: the manifest is read into
//! fixed fields and checked, pictures are SVG, PNG or WebP files that the
//! page shows as images (an SVG shown that way cannot run scripts or load
//! anything), and files and packs have size limits. SVG files are also
//! checked for scripts and outside links, so that a shared pack is plainly
//! harmless to anyone reading it.
//!
//! Packs that ship with AlwaysBot live in the repository's `characters/`
//! folder and are built into the program; people add their own under
//! `characters/` in AlwaysBot's folder.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::habits::{self, HabitsFile, HabitsSpec, HABITS};
use crate::lines::{self, LinesFile, LINES};
use crate::media_looks::{self, MediaFile, MediaSpec, MEDIA};
use crate::moves::{self, MoveSpec, MovesFile, Repertoire, Traits, MOVES};
use crate::paths::Paths;
use crate::props::{self, PropsFile, PropsSpec, PROPS};
use crate::roam::Size;
use crate::sheet_style::{self, SheetFile, SHEET};
use crate::states::{self, StatesFile, StatesSpec, STATES};

/// The version of the format this program reads. A pack's own moves and
/// traits live in a separate, optional `moves.toml` (see [`crate::moves`]),
/// so a pack that has them still loads in versions that came before them.
pub const FORMAT: u32 = 1;
/// The character used when none is chosen, or the chosen one is missing.
pub const DEFAULT: &str = "robot";
/// The manifest's file name inside a pack.
pub const MANIFEST: &str = "character.toml";

/// Limits that keep a pack small and quick to load.
pub const MAX_FILE_BYTES: u64 = 256 * 1024;
pub const MAX_PACK_BYTES: u64 = 1024 * 1024;
pub const MAX_PARTS: usize = 48;
pub const MAX_COLORS: usize = 24;
/// The pet's size, in logical pixels.
pub const SMALLEST: f64 = 24.0;
pub const LARGEST: f64 = 160.0;
/// PNG pictures larger than this on either side are refused.
const MAX_PICTURE_SIDE: u32 = 1024;
const MAX_NESTING: usize = 4;

/// What a part does, which decides how it moves. The page animates each
/// role in its own way.
pub const ROLES: &[(&str, &str)] = &[
    ("head", "Carries the face when the pack says so. Bobs while walking, tilts while climbing or asleep. Never mirrored."),
    ("antenna", "Sits on top of the head; wobbles while dancing. Never mirrored."),
    ("torso", "The middle of the body."),
    ("neck", "Joins head and torso."),
    ("arm", "Hangs down from its pivot. Swings while walking, goes up when falling or carried, waves, climbs hand over hand, dances."),
    ("claw", "Held up from its pivot (draw it pointing up). Snips while walking, snaps when carried, waves and dances."),
    ("leg", "Hangs down from its pivot. Swings while walking, flails when falling, folds when sitting."),
    ("foot", "Put it inside a leg (parent) so it moves with the leg."),
    ("light", "A small light. Breathes while the pet sleeps."),
    ("bulb", "A glowing tip, such as an antenna's."),
    ("cheek", "Blushes: shown only when the bot is happy, excited or performing."),
    ("ear", "Put it inside the head (parent) so it moves with it; drawn behind the head. Twitches now and then, perks up when listening or surprised, droops when sad or sleepy, flattens when angry, wiggles while dancing."),
    ("tail", "Moves with the body. Sways while standing, swishes while walking, wags when happy or dancing, lashes when angry, droops when sad and curls down while asleep."),
    ("extra", "Anything else. Moves with the body."),
];

/// Roles that keep their way round when the pet turns.
const UPRIGHT: &[&str] = &["head", "antenna"];

/// A built-in pack's files: name and contents.
type PackFiles = &'static [(&'static str, &'static [u8])];

// The packs in the repository's `characters/` folder (see build.rs).
include!(concat!(env!("OUT_DIR"), "/characters.rs"));

/// Everything wrong with a pack, each said so its author can fix it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problems(pub Vec<String>);

impl fmt::Display for Problems {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join("\n"))
    }
}

impl std::error::Error for Problems {}

/// How the pet sits down and sleeps.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sit {
    /// Legs out in front, like the robot.
    #[default]
    LegsForward,
    /// Legs fold under and the body sinks, like a crab.
    Crouch,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EyeShape {
    /// The window's rounded rectangles.
    #[default]
    Screen,
    Round,
}

/// How the mouth looks when the bot is calm.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MouthShape {
    /// The window's mouth: a line, or a small smile on a body.
    #[default]
    Line,
    /// A cat's mouth, two small curves side by side.
    Cat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Side {
    Left,
    Right,
}

/// A pack's `character.toml`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: u32,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub author: String,
    /// An SPDX license name, such as "CC0-1.0" or "Apache-2.0".
    pub license: String,
    /// Where the art comes from, if it is not the author's own.
    #[serde(default)]
    pub source: Option<String>,
    pub width: f64,
    pub height: f64,
    /// Turn round when walking the other way. A crab walks sideways.
    #[serde(default = "yes")]
    pub mirror: bool,
    #[serde(default)]
    pub sit: Sit,
    /// How far, in pixels, a crouching pet sinks.
    #[serde(default)]
    pub crouch: Option<f64>,
    #[serde(default)]
    pub colors: Colors,
    pub face: Face,
    #[serde(default)]
    pub parts: Vec<Part>,
}

/// Named colors parts can use, with other values for light desktops.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Colors {
    #[serde(default)]
    pub light: BTreeMap<String, String>,
    #[serde(flatten)]
    pub named: BTreeMap<String, String>,
}

/// Where the bot's face goes.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Face {
    /// The part that carries it.
    pub part: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// A screen look (the robot's glow) rather than eyes drawn on the body.
    #[serde(default = "yes")]
    pub screen: bool,
    /// A fixed eye color; otherwise the eyes take the mood's color.
    #[serde(default)]
    pub eyes: Option<String>,
    #[serde(default)]
    pub eye_shape: EyeShape,
    /// A white glint in each eye.
    #[serde(default)]
    pub glint: bool,
    /// The eyes' color when the mood has none of its own (calm, listening);
    /// other moods still color them. Ignored when `eyes` is set.
    #[serde(default)]
    pub rest_eyes: Option<String>,
    /// Dark pupils with a ring of the eye color around them, while the
    /// eyes are open.
    #[serde(default)]
    pub pupils: bool,
    /// A fixed mouth color; otherwise the mouth takes the eyes' color.
    #[serde(default)]
    pub mouth: Option<String>,
    #[serde(default)]
    pub mouth_shape: MouthShape,
}

/// One piece of the body.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub name: String,
    pub role: String,
    #[serde(default)]
    pub side: Option<Side>,
    /// Another part this one sits inside and moves with.
    #[serde(default)]
    pub parent: Option<String>,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// The point it turns around, from its top left; its middle if left out.
    #[serde(default)]
    pub pivot: Option<[f64; 2]>,
    /// A picture in the pack's folder.
    #[serde(default)]
    pub image: Option<String>,
    /// Show the picture mirrored, to use one drawing for both sides.
    #[serde(default)]
    pub flip: bool,
    /// A color: a name from [colors], "#rrggbb", or "eye" for the eyes'.
    #[serde(default)]
    pub fill: Option<String>,
    /// Rounded corners, as in CSS: "4px", "50%", "10px 10px 12px 12px".
    #[serde(default)]
    pub radius: Option<String>,
    /// Glows in the eyes' color.
    #[serde(default)]
    pub glow: bool,
    /// A soft shadow and a thin edge, so it shows on any background.
    #[serde(default)]
    pub shadow: bool,
    /// Only the thin edge.
    #[serde(default)]
    pub edge: bool,
    /// How far behind the others it moves, as a share of a step (0 to 1).
    #[serde(default)]
    pub phase: Option<f64>,
}

fn yes() -> bool {
    true
}

/// A checked pack, ready to show.
#[derive(Debug, Clone)]
pub struct Pack {
    /// The folder's name.
    pub id: String,
    pub manifest: Manifest,
    pub built_in: bool,
    /// Its own moves and traits, from `moves.toml`; empty without one.
    pub moves: MovesFile,
    /// Its looks while listening, speaking and working, and floating.
    pub states: StatesFile,
    /// What it says in its own words, from `lines.toml`; empty without one.
    pub lines: LinesFile,
    /// How its Info Sheet looks, from `sheet.toml`; none without one.
    pub sheet: SheetFile,
    /// Its props and the scenes it plays with them, from `props.toml`;
    /// none without one.
    pub props: PropsFile,
    /// How it enjoys music and films, from `media.toml`.
    pub media: MediaFile,
    /// Open eyes, and what it wears for big stunts, from `habits.toml`.
    pub habits: HabitsFile,
    files: BTreeMap<String, Vec<u8>>,
}

/// What the settings window and `alwaysbot character list` show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Summary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub license: String,
    pub source: Option<String>,
    pub built_in: bool,
}

/// What the page gets: plain values and pictures as data: URLs.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Spec {
    pub id: String,
    pub name: String,
    pub width: f64,
    pub height: f64,
    pub mirror: bool,
    pub sit: Sit,
    pub crouch: Option<f64>,
    pub face: FaceSpec,
    pub parts: Vec<PartSpec>,
    /// Its own moves, for the page to play.
    pub moves: Vec<MoveSpec>,
    pub traits: Traits,
    /// Its looks while listening, speaking and working, and floating.
    pub states: StatesSpec,
    /// Its props and scenes.
    pub props: PropsSpec,
    /// What it does during music and films.
    pub media: MediaSpec,
    /// Open eyes, and what it wears for big stunts.
    pub habits: HabitsSpec,
    /// How much bigger than the sizes above the page draws the pet: 1 as
    /// the pack is, more or less for the user's pet size. Every size and
    /// place above stays in the pack's own units.
    pub scale: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FaceSpec {
    pub part: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub screen: bool,
    pub eyes: Option<String>,
    pub eye_shape: EyeShape,
    pub glint: bool,
    pub rest_eyes: Option<String>,
    pub pupils: bool,
    pub mouth: Option<String>,
    pub mouth_shape: MouthShape,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PartSpec {
    pub name: String,
    pub role: String,
    pub side: Option<Side>,
    pub parent: Option<String>,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub pivot: [f64; 2],
    pub image: Option<String>,
    pub flip: bool,
    pub fill: Option<String>,
    pub fill_light: Option<String>,
    pub radius: Option<String>,
    pub glow: bool,
    pub shadow: bool,
    pub edge: bool,
    pub phase: Option<f64>,
}

impl Pack {
    /// Checks a pack from its manifest's text and the files it names.
    pub fn parse(
        id: &str,
        manifest: &str,
        files: BTreeMap<String, Vec<u8>>,
        built_in: bool,
    ) -> Result<Self, Problems> {
        let mut problems = Vec::new();
        check_id(id, &mut problems);
        let mut total = manifest.len() as u64;
        let manifest: Manifest = toml::from_str(manifest)
            .map_err(|error| Problems(vec![format!("{MANIFEST}: {}", error.message())]))?;
        check_manifest(&manifest, &mut problems);
        let mut own_moves = MovesFile::default();
        if let Some(bytes) = files.get(MOVES) {
            total += bytes.len() as u64;
            match std::str::from_utf8(bytes)
                .map_err(|_| "it is not UTF-8 text".to_string())
                .and_then(|text| {
                    toml::from_str::<MovesFile>(text).map_err(|e| e.message().to_string())
                }) {
                Ok(parsed) => {
                    let names: Vec<&str> = manifest.parts.iter().map(|p| p.name.as_str()).collect();
                    moves::check_file(&parsed, &names, &mut problems);
                    own_moves = parsed;
                }
                Err(error) => problems.push(format!("{MOVES}: {error}")),
            }
        }
        let mut own_lines = LinesFile::default();
        if let Some(bytes) = files.get(LINES) {
            total += bytes.len() as u64;
            match std::str::from_utf8(bytes)
                .map_err(|_| "it is not UTF-8 text".to_string())
                .and_then(|text| {
                    toml::from_str::<LinesFile>(text).map_err(|e| e.message().to_string())
                }) {
                Ok(parsed) => {
                    lines::check_file(&parsed, &mut problems);
                    own_lines = parsed;
                }
                Err(error) => problems.push(format!("{LINES}: {error}")),
            }
        }
        let mut own_sheet = SheetFile::default();
        if let Some(bytes) = files.get(SHEET) {
            total += bytes.len() as u64;
            match std::str::from_utf8(bytes)
                .map_err(|_| "it is not UTF-8 text".to_string())
                .and_then(|text| {
                    toml::from_str::<SheetFile>(text).map_err(|e| e.message().to_string())
                }) {
                Ok(parsed) => {
                    sheet_style::check_file(&parsed, &mut problems);
                    own_sheet = parsed;
                }
                Err(error) => problems.push(format!("{SHEET}: {error}")),
            }
        }
        let mut own_states = StatesFile::default();
        if let Some(bytes) = files.get(STATES) {
            total += bytes.len() as u64;
            match std::str::from_utf8(bytes)
                .map_err(|_| "it is not UTF-8 text".to_string())
                .and_then(|text| {
                    toml::from_str::<StatesFile>(text).map_err(|e| e.message().to_string())
                }) {
                Ok(parsed) => {
                    let parts: Vec<(&str, bool)> = manifest
                        .parts
                        .iter()
                        .map(|p| (p.name.as_str(), p.parent.is_some()))
                        .collect();
                    let colors: Vec<&str> =
                        manifest.colors.named.keys().map(String::as_str).collect();
                    states::check_file(&parsed, &parts, &colors, &mut problems);
                    own_states = parsed;
                }
                Err(error) => problems.push(format!("{STATES}: {error}")),
            }
        }
        let mut own_props = PropsFile::default();
        if let Some(bytes) = files.get(PROPS) {
            total += bytes.len() as u64;
            match std::str::from_utf8(bytes)
                .map_err(|_| "it is not UTF-8 text".to_string())
                .and_then(|text| {
                    toml::from_str::<PropsFile>(text).map_err(|e| e.message().to_string())
                }) {
                Ok(parsed) => {
                    let parts: Vec<&str> = manifest.parts.iter().map(|p| p.name.as_str()).collect();
                    let moves: Vec<&str> =
                        own_moves.moves.iter().map(|m| m.name.as_str()).collect();
                    let fit = props::Fit {
                        width: manifest.width,
                        height: manifest.height,
                        parts: &parts,
                        moves: &moves,
                    };
                    props::check_file(&parsed, &fit, &mut problems);
                    let named: BTreeSet<&str> = manifest
                        .parts
                        .iter()
                        .filter_map(|p| p.image.as_deref())
                        .collect();
                    for image in parsed.pictures() {
                        // A picture a part uses too is counted with the parts.
                        if named.contains(image) || !picture_name_ok(image) {
                            continue;
                        }
                        match files.get(image) {
                            None => {
                                problems.push(format!("{PROPS}: the picture {image} is missing"))
                            }
                            Some(bytes) => {
                                total += bytes.len() as u64;
                                check_picture(image, bytes, &mut problems);
                            }
                        }
                    }
                    own_props = parsed;
                }
                Err(error) => problems.push(format!("{PROPS}: {error}")),
            }
        }
        let mut own_media = MediaFile::default();
        if let Some(bytes) = files.get(MEDIA) {
            total += bytes.len() as u64;
            match std::str::from_utf8(bytes)
                .map_err(|_| "it is not UTF-8 text".to_string())
                .and_then(|text| {
                    toml::from_str::<MediaFile>(text).map_err(|e| e.message().to_string())
                }) {
                Ok(parsed) => {
                    let parts: Vec<&str> = manifest.parts.iter().map(|p| p.name.as_str()).collect();
                    let taken: Vec<&str> =
                        own_props.props.iter().map(|p| p.name.as_str()).collect();
                    let fit = props::Fit {
                        width: manifest.width,
                        height: manifest.height,
                        parts: &parts,
                        moves: &[],
                    };
                    media_looks::check_file(&parsed, &fit, &taken, &mut problems);
                    // Pictures the parts or the scenes show are counted there.
                    let mut counted: BTreeSet<&str> = manifest
                        .parts
                        .iter()
                        .filter_map(|p| p.image.as_deref())
                        .chain(own_props.pictures())
                        .collect();
                    for image in parsed.pictures() {
                        if !picture_name_ok(image) || !counted.insert(image) {
                            continue;
                        }
                        match files.get(image) {
                            None => {
                                problems.push(format!("{MEDIA}: the picture {image} is missing"))
                            }
                            Some(bytes) => {
                                total += bytes.len() as u64;
                                check_picture(image, bytes, &mut problems);
                            }
                        }
                    }
                    own_media = parsed;
                }
                Err(error) => problems.push(format!("{MEDIA}: {error}")),
            }
        }
        let mut own_habits = HabitsFile::default();
        if let Some(bytes) = files.get(HABITS) {
            total += bytes.len() as u64;
            match std::str::from_utf8(bytes)
                .map_err(|_| "it is not UTF-8 text".to_string())
                .and_then(|text| {
                    toml::from_str::<HabitsFile>(text).map_err(|e| e.message().to_string())
                }) {
                Ok(parsed) => {
                    let parts: Vec<&str> = manifest.parts.iter().map(|p| p.name.as_str()).collect();
                    let taken: Vec<&str> = own_props
                        .props
                        .iter()
                        .chain(&own_media.props)
                        .map(|p| p.name.as_str())
                        .collect();
                    let fit = props::Fit {
                        width: manifest.width,
                        height: manifest.height,
                        parts: &parts,
                        moves: &[],
                    };
                    habits::check_file(&parsed, &fit, &taken, &mut problems);
                    // Pictures shown elsewhere are counted there.
                    let mut counted: BTreeSet<&str> = manifest
                        .parts
                        .iter()
                        .filter_map(|p| p.image.as_deref())
                        .chain(own_props.pictures())
                        .chain(own_media.pictures())
                        .collect();
                    for image in parsed.pictures() {
                        if !picture_name_ok(image) || !counted.insert(image) {
                            continue;
                        }
                        match files.get(image) {
                            None => {
                                problems.push(format!("{HABITS}: the picture {image} is missing"))
                            }
                            Some(bytes) => {
                                total += bytes.len() as u64;
                                check_picture(image, bytes, &mut problems);
                            }
                        }
                    }
                    own_habits = parsed;
                }
                Err(error) => problems.push(format!("{HABITS}: {error}")),
            }
        }
        for part in &manifest.parts {
            let Some(image) = &part.image else { continue };
            match files.get(image) {
                None => problems.push(format!(
                    "part \"{}\": the picture {image} is missing",
                    part.name
                )),
                Some(bytes) => {
                    total += bytes.len() as u64;
                    check_picture(image, bytes, &mut problems);
                }
            }
        }
        if total > MAX_PACK_BYTES {
            problems.push(format!(
                "the pictures add up to {} KB; keep a pack under {} KB",
                total / 1024,
                MAX_PACK_BYTES / 1024
            ));
        }
        problems.dedup();
        if problems.is_empty() {
            Ok(Self {
                id: id.to_string(),
                manifest,
                built_in,
                moves: own_moves,
                states: own_states,
                lines: own_lines,
                sheet: own_sheet,
                props: own_props,
                media: own_media,
                habits: own_habits,
                files,
            })
        } else {
            Err(Problems(problems))
        }
    }

    /// Reads and checks the pack in `folder`. Only the manifest and the
    /// pictures it names are read; links are not followed.
    pub fn load(folder: &Path) -> Result<Self, Problems> {
        let id = folder
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        let manifest = read_small(&folder.join(MANIFEST), MANIFEST)?;
        let text = String::from_utf8(manifest)
            .map_err(|_| Problems(vec![format!("{MANIFEST} is not UTF-8 text")]))?;
        // Read the pictures the manifest names, if it can be read at all;
        // its own problems are reported by `parse`.
        let mut files = BTreeMap::new();
        let mut problems = Vec::new();
        if let Ok(parsed) = toml::from_str::<Manifest>(&text) {
            let names: BTreeSet<_> = parsed
                .parts
                .iter()
                .filter_map(|part| part.image.clone())
                .collect();
            for name in names {
                if !picture_name_ok(&name) {
                    continue;
                }
                match read_small(&folder.join(&name), &name) {
                    Ok(bytes) => {
                        files.insert(name, bytes);
                    }
                    Err(Problems(found)) => problems.extend(found),
                }
            }
        }
        // The pack's own moves and state looks, if it has any.
        for extra in [MOVES, STATES, LINES, SHEET, PROPS, MEDIA, HABITS] {
            if fs::symlink_metadata(folder.join(extra)).is_ok() {
                match read_small(&folder.join(extra), extra) {
                    Ok(bytes) => {
                        files.insert(extra.to_string(), bytes);
                    }
                    Err(Problems(found)) => problems.extend(found),
                }
            }
        }
        // The pictures its props show, once its props can be read.
        let props = files
            .get(PROPS)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .and_then(|text| toml::from_str::<PropsFile>(text).ok());
        let media = files
            .get(MEDIA)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .and_then(|text| toml::from_str::<MediaFile>(text).ok());
        let habits = files
            .get(HABITS)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .and_then(|text| toml::from_str::<HabitsFile>(text).ok());
        let shown = props.iter().flat_map(|file| file.pictures());
        let shown = shown.chain(media.iter().flat_map(|file| file.pictures()));
        for name in shown.chain(habits.iter().flat_map(|file| file.pictures())) {
            if !picture_name_ok(name) || files.contains_key(name) {
                continue;
            }
            // A missing picture is reported by `parse`.
            if fs::symlink_metadata(folder.join(name)).is_err() {
                continue;
            }
            match read_small(&folder.join(name), name) {
                Ok(bytes) => {
                    files.insert(name.to_string(), bytes);
                }
                Err(Problems(found)) => problems.extend(found),
            }
        }
        match Self::parse(&id, &text, files, false) {
            Ok(pack) if problems.is_empty() => Ok(pack),
            Ok(_) => Err(Problems(problems)),
            Err(Problems(mut more)) => {
                problems.append(&mut more);
                problems.dedup();
                Err(Problems(problems))
            }
        }
    }

    /// The pictures the pack uses, by file name.
    pub fn pictures(&self) -> &BTreeMap<String, Vec<u8>> {
        &self.files
    }

    pub fn size(&self) -> Size {
        Size {
            width: self.manifest.width,
            height: self.manifest.height,
        }
    }

    pub fn summary(&self) -> Summary {
        let manifest = &self.manifest;
        Summary {
            id: self.id.clone(),
            name: manifest.name.clone(),
            description: manifest.description.clone(),
            author: manifest.author.clone(),
            license: manifest.license.clone(),
            source: manifest.source.clone(),
            built_in: self.built_in,
        }
    }

    /// Files in a pack's folder that the manifest does not use. License and
    /// read-me files are welcome.
    pub fn unused(&self, folder: &Path) -> Vec<String> {
        let mut unused = Vec::new();
        let Ok(entries) = fs::read_dir(folder) else {
            return unused;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let upper = name.to_ascii_uppercase();
            let welcome = name == MANIFEST
                || name == MOVES
                || name == STATES
                || name == LINES
                || name == SHEET
                || name == PROPS
                || name == MEDIA
                || name == HABITS
                || self.files.contains_key(&name)
                || upper.starts_with("LICENSE")
                || upper.starts_with("README")
                || upper.starts_with("PREVIEW");
            if !welcome {
                unused.push(name);
            }
        }
        unused.sort();
        unused
    }

    /// What the page needs to draw the pack.
    /// The accent color the pack suggests for the chat, from the color
    /// named `accent` in its `[colors]` (and `[colors.light]`), already
    /// checked as `#rrggbb`. None when it names none.
    pub fn accent(&self) -> Option<(&str, Option<&str>)> {
        let colors = &self.manifest.colors;
        let dark = colors.named.get(crate::look::PACK_COLOR)?;
        let light = colors.light.get(crate::look::PACK_COLOR);
        Some((dark.as_str(), light.map(String::as_str)))
    }

    /// The Info Sheet style the pack names, if it names one this version
    /// knows.
    pub fn sheet_style(&self) -> Option<&str> {
        self.sheet
            .style
            .as_deref()
            .filter(|style| sheet_style::known(style))
    }

    /// Both themes' tints for the chat with this pack and the user's accent
    /// choice.
    pub fn palette(&self, choice: &str) -> crate::look::Palette {
        let (dark, light) = crate::look::seeds(choice, self.accent());
        crate::look::palette(&dark, &light)
    }

    pub fn spec(&self) -> Spec {
        let manifest = &self.manifest;
        let colors = &manifest.colors;
        let fills: Vec<(&str, Option<&str>)> = manifest
            .parts
            .iter()
            .map(|p| (p.name.as_str(), p.fill.as_deref()))
            .collect();
        let resolve = |fill: &str, light: bool| -> String {
            if fill == "eye" || fill.starts_with('#') {
                return fill.to_string();
            }
            let named = light.then(|| colors.light.get(fill)).flatten();
            named
                .or_else(|| colors.named.get(fill))
                .cloned()
                .unwrap_or_default()
        };
        let parts = manifest
            .parts
            .iter()
            .map(|part| PartSpec {
                name: part.name.clone(),
                role: part.role.clone(),
                side: part.side,
                parent: part.parent.clone(),
                x: part.x,
                y: part.y,
                width: part.width,
                height: part.height,
                pivot: part.pivot.unwrap_or([part.width / 2.0, part.height / 2.0]),
                image: part.image.as_ref().and_then(|name| {
                    let bytes = self.files.get(name)?;
                    Some(format!(
                        "data:{};base64,{}",
                        media_type(name),
                        base64(bytes)
                    ))
                }),
                flip: part.flip,
                fill: part.fill.as_deref().map(|fill| resolve(fill, false)),
                fill_light: part.fill.as_deref().map(|fill| resolve(fill, true)),
                radius: part.radius.clone(),
                glow: part.glow,
                shadow: part.shadow,
                edge: part.edge,
                phase: part.phase,
            })
            .collect();
        let face = &manifest.face;
        Spec {
            id: self.id.clone(),
            name: manifest.name.clone(),
            width: manifest.width,
            height: manifest.height,
            mirror: manifest.mirror,
            sit: manifest.sit,
            crouch: manifest.crouch,
            face: FaceSpec {
                part: face.part.clone(),
                x: face.x,
                y: face.y,
                width: face.width,
                height: face.height,
                screen: face.screen,
                eyes: face.eyes.clone(),
                eye_shape: face.eye_shape,
                glint: face.glint,
                rest_eyes: face.rest_eyes.clone(),
                pupils: face.pupils,
                mouth: face.mouth.clone(),
                mouth_shape: face.mouth_shape,
            },
            parts,
            moves: moves::specs(&self.moves.moves),
            traits: self.moves.traits.unwrap_or_default(),
            states: self.states.spec(&fills),
            props: {
                let picture = |name: &str| {
                    let bytes = self.files.get(name)?;
                    Some(format!(
                        "data:{};base64,{}",
                        media_type(name),
                        base64(bytes)
                    ))
                };
                let mut props = self.props.spec(picture);
                props.props.extend(self.media.prop_specs(picture));
                props
            },
            media: {
                let parts: Vec<(&str, &str)> = manifest
                    .parts
                    .iter()
                    .map(|p| (p.name.as_str(), p.role.as_str()))
                    .collect();
                self.media.spec(&parts)
            },
            habits: self.habits.spec(|name| {
                let bytes = self.files.get(name)?;
                Some(format!(
                    "data:{};base64,{}",
                    media_type(name),
                    base64(bytes)
                ))
            }),
            scale: 1.0,
        }
    }

    /// The lines it announces its own moves with; empty for the neutral
    /// ones (see [`lines::move_line`]).
    pub fn move_lines(&self) -> Vec<String> {
        self.lines.moves.clone()
    }

    /// What the pet's roaming needs: its moves and traits.
    pub fn repertoire(&self) -> Repertoire {
        let mut repertoire = moves::repertoire(&self.moves.moves, self.moves.traits);
        repertoire.moves.extend(self.props.signatures());
        repertoire.wake_seconds = self
            .props
            .sleep_scene()
            .map_or(0.0, props::Scene::wake_seconds);
        repertoire.restless = self.media.restless;
        repertoire.kit_seconds = self.habits.kit_seconds();
        repertoire
    }

    /// Pictures only its props use. Versions of AlwaysBot from before props
    /// would count them as files the pack does not use, so the store sends
    /// them apart from the rest (see [`crate::store`]).
    pub fn prop_only_pictures(&self) -> Vec<&str> {
        let named: BTreeSet<&str> = self
            .manifest
            .parts
            .iter()
            .filter_map(|p| p.image.as_deref())
            .collect();
        self.props
            .pictures()
            .into_iter()
            .filter(|name| !named.contains(name) && self.files.contains_key(*name))
            .collect()
    }

    /// Pictures only its music and film looks use, for the same reason.
    pub fn media_only_pictures(&self) -> Vec<&str> {
        let named: BTreeSet<&str> = self
            .manifest
            .parts
            .iter()
            .filter_map(|p| p.image.as_deref())
            .chain(self.props.pictures())
            .collect();
        self.media
            .pictures()
            .into_iter()
            .filter(|name| !named.contains(name) && self.files.contains_key(*name))
            .collect()
    }

    /// Pictures only its stunt wear uses, for the same reason.
    pub fn habit_only_pictures(&self) -> Vec<&str> {
        let named: BTreeSet<&str> = self
            .manifest
            .parts
            .iter()
            .filter_map(|p| p.image.as_deref())
            .chain(self.props.pictures())
            .chain(self.media.pictures())
            .collect();
        self.habits
            .pictures()
            .into_iter()
            .filter(|name| !named.contains(name) && self.files.contains_key(*name))
            .collect()
    }
}

/// The packs that ship with AlwaysBot.
pub fn built_in() -> Vec<Pack> {
    BUILT_IN
        .iter()
        .filter_map(|(id, files)| built_in_pack(id, files).ok())
        .collect()
}

fn built_in_pack(id: &str, files: &[(&str, &[u8])]) -> Result<Pack, Problems> {
    let manifest = files
        .iter()
        .find(|(name, _)| *name == MANIFEST)
        .and_then(|(_, bytes)| std::str::from_utf8(bytes).ok())
        .ok_or_else(|| Problems(vec![format!("{id}: no {MANIFEST}")]))?;
    let pictures = files
        .iter()
        .filter(|(name, _)| *name != MANIFEST)
        .map(|(name, bytes)| (name.to_string(), bytes.to_vec()))
        .collect();
    Pack::parse(id, manifest, pictures, true)
}

/// The folder for the user's own packs.
pub fn user_folder(paths: &Paths) -> PathBuf {
    paths.home.join("characters")
}

/// A pack that could not be loaded, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken {
    pub folder: PathBuf,
    pub problems: Problems,
}

/// Every pack there is to choose from: the built-in ones, then the user's,
/// sorted by name. Packs that fail their checks are returned apart.
pub fn available(paths: &Paths) -> (Vec<Pack>, Vec<Broken>) {
    let mut packs = built_in();
    let mut broken = Vec::new();
    let folder = user_folder(paths);
    let mut folders: Vec<PathBuf> = fs::read_dir(&folder)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    folders.sort();
    for folder in folders {
        let is_folder = fs::symlink_metadata(&folder).is_ok_and(|meta| meta.is_dir());
        // Names starting with a dot are AlwaysBot's own work folders.
        let hidden = folder
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with('.'));
        if !is_folder || hidden {
            continue;
        }
        match Pack::load(&folder) {
            Ok(pack) if packs.iter().any(|known| known.id == pack.id) => broken.push(Broken {
                folder,
                problems: Problems(vec![format!(
                    "a character called \"{}\" ships with AlwaysBot; rename the folder",
                    pack.id
                )]),
            }),
            Ok(pack) => packs.push(pack),
            Err(problems) => broken.push(Broken { folder, problems }),
        }
    }
    let (mut mine, mut theirs): (Vec<_>, Vec<_>) =
        packs.into_iter().partition(|pack| pack.built_in);
    // The default first, then the rest by name.
    mine.sort_by(|a, b| {
        (a.id != DEFAULT, &a.manifest.name).cmp(&(b.id != DEFAULT, &b.manifest.name))
    });
    theirs.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
    let mut packs = mine;
    packs.append(&mut theirs);
    (packs, broken)
}

/// The pack called `id`, or the default when there is none by that name
/// or it is broken.
pub fn chosen(paths: &Paths, id: &str) -> Pack {
    let (packs, _) = available(paths);
    let mut fallback = None;
    for pack in packs {
        if pack.id == id {
            return pack;
        }
        if pack.id == DEFAULT {
            fallback = Some(pack);
        }
    }
    fallback.unwrap_or_else(|| {
        built_in_pack(
            DEFAULT,
            BUILT_IN
                .iter()
                .find(|(id, _)| *id == DEFAULT)
                .map_or(&[], |(_, files)| files),
        )
        .expect("the built-in robot passes its checks")
    })
}

fn read_small(path: &Path, label: &str) -> Result<Vec<u8>, Problems> {
    let meta =
        fs::symlink_metadata(path).map_err(|_| Problems(vec![format!("{label} is missing")]))?;
    if !meta.is_file() {
        return Err(Problems(vec![format!(
            "{label} must be a plain file, not a link or folder"
        )]));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(Problems(vec![format!(
            "{label} is {} KB; keep each file under {} KB",
            meta.len() / 1024,
            MAX_FILE_BYTES / 1024
        )]));
    }
    fs::read(path).map_err(|error| Problems(vec![format!("{label} could not be read: {error}")]))
}

/// Whether `id` can name a pack: 1 to 32 lowercase letters, digits or
/// dashes.
pub fn id_ok(id: &str) -> bool {
    slug_ok(id, 32)
}

fn check_id(id: &str, problems: &mut Vec<String>) {
    if !id_ok(id) {
        problems.push(format!(
            "the folder name \"{id}\" must be 1 to 32 lowercase letters, digits or dashes"
        ));
    }
}

fn slug_ok(text: &str, max: usize) -> bool {
    !text.is_empty()
        && text.len() <= max
        && text.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn check_text(field: &str, text: &str, max: usize, required: bool, problems: &mut Vec<String>) {
    if required && text.trim().is_empty() {
        problems.push(format!("{field} is empty"));
    }
    if text.chars().count() > max {
        problems.push(format!("{field} is longer than {max} characters"));
    }
    if text.chars().any(char::is_control) {
        problems.push(format!("{field} has control characters"));
    }
}

fn check_range(field: &str, value: f64, low: f64, high: f64, problems: &mut Vec<String>) {
    if !value.is_finite() || value < low || value > high {
        problems.push(format!("{field} must be between {low} and {high}"));
    }
}

/// "#rgb" or "#rrggbb".
pub fn color_ok(text: &str) -> bool {
    let Some(hex) = text.strip_prefix('#') else {
        return false;
    };
    matches!(hex.len(), 3 | 6) && hex.chars().all(|c| c.is_ascii_hexdigit())
}

/// One to four lengths in px or %, as CSS border-radius takes them.
fn radius_ok(text: &str) -> bool {
    let words: Vec<_> = text.split_whitespace().collect();
    (1..=4).contains(&words.len())
        && words.iter().all(|word| {
            let number = word
                .strip_suffix("px")
                .or_else(|| word.strip_suffix('%'))
                .unwrap_or(word);
            (word.ends_with("px") || word.ends_with('%') || *word == "0")
                && !number.is_empty()
                && number.len() <= 6
                && number.chars().all(|c| c.is_ascii_digit() || c == '.')
                && number.parse::<f64>().is_ok()
        })
}

pub(crate) fn picture_name_ok(name: &str) -> bool {
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return false;
    };
    matches!(extension, "svg" | "png" | "webp")
        && !stem.is_empty()
        && stem.len() <= 48
        && stem.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && stem
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn media_type(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, extension)| extension) {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        _ => "image/svg+xml",
    }
}

fn check_manifest(manifest: &Manifest, problems: &mut Vec<String>) {
    if manifest.format != FORMAT {
        problems.push(format!(
            "format is {}; this version of AlwaysBot reads format {FORMAT}",
            manifest.format
        ));
    }
    check_text("name", &manifest.name, 32, true, problems);
    check_text("description", &manifest.description, 200, false, problems);
    check_text("author", &manifest.author, 160, true, problems);
    check_text("license", &manifest.license, 64, true, problems);
    if let Some(source) = &manifest.source {
        check_text("source", source, 200, true, problems);
        if !source.starts_with("https://") || source.contains(char::is_whitespace) {
            problems.push("source must be an https:// address".into());
        }
    }
    check_range("width", manifest.width, SMALLEST, LARGEST, problems);
    check_range("height", manifest.height, SMALLEST, LARGEST, problems);
    if let Some(crouch) = manifest.crouch {
        check_range("crouch", crouch, 0.0, 40.0, problems);
    }

    let colors = &manifest.colors;
    if colors.named.len() + colors.light.len() > MAX_COLORS {
        problems.push(format!("use at most {MAX_COLORS} colors"));
    }
    for (name, value) in &colors.named {
        if !slug_ok(name, 24) || name == "eye" {
            problems.push(format!("color name \"{name}\" must be lowercase letters, digits or dashes, and not \"eye\""));
        }
        if !color_ok(value) {
            problems.push(format!("color {name} = \"{value}\" must look like #rrggbb"));
        }
    }
    for (name, value) in &colors.light {
        if !colors.named.contains_key(name) {
            problems.push(format!(
                "colors.light.{name} has no color of that name to change"
            ));
        }
        if !color_ok(value) {
            problems.push(format!(
                "color light.{name} = \"{value}\" must look like #rrggbb"
            ));
        }
    }

    let parts = &manifest.parts;
    if parts.is_empty() {
        problems.push("a pack needs at least one [[parts]]".into());
    }
    if parts.len() > MAX_PARTS {
        problems.push(format!("use at most {MAX_PARTS} parts"));
    }
    let roles: Vec<&str> = ROLES.iter().map(|(role, _)| *role).collect();
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for part in parts {
        let label = format!("part \"{}\"", part.name);
        if !slug_ok(&part.name, 32) {
            problems.push(format!(
                "{label}: a name is 1 to 32 lowercase letters, digits or dashes"
            ));
        }
        if seen.contains_key(part.name.as_str()) {
            problems.push(format!("{label}: two parts have this name"));
        }
        if !roles.contains(&part.role.as_str()) {
            problems.push(format!(
                "{label}: role \"{}\" is not one of {}",
                part.role,
                roles.join(", ")
            ));
        }
        let depth = match &part.parent {
            None => 0,
            Some(parent) => match seen.get(parent.as_str()) {
                Some(depth) => depth + 1,
                None => {
                    problems.push(format!(
                        "{label}: its parent \"{parent}\" must be a part listed before it"
                    ));
                    0
                }
            },
        };
        if depth > MAX_NESTING {
            problems.push(format!("{label}: parts nest at most {MAX_NESTING} deep"));
        }
        if part.parent.is_some() && UPRIGHT.contains(&part.role.as_str()) {
            problems.push(format!(
                "{label}: a {} cannot sit inside another part",
                part.role
            ));
        }
        check_range(
            &format!("{label}: x"),
            part.x,
            -LARGEST,
            2.0 * LARGEST,
            problems,
        );
        check_range(
            &format!("{label}: y"),
            part.y,
            -LARGEST,
            2.0 * LARGEST,
            problems,
        );
        check_range(
            &format!("{label}: width"),
            part.width,
            1.0,
            2.0 * LARGEST,
            problems,
        );
        check_range(
            &format!("{label}: height"),
            part.height,
            1.0,
            2.0 * LARGEST,
            problems,
        );
        if let Some([x, y]) = part.pivot {
            check_range(
                &format!("{label}: pivot x"),
                x,
                -LARGEST,
                2.0 * LARGEST,
                problems,
            );
            check_range(
                &format!("{label}: pivot y"),
                y,
                -LARGEST,
                2.0 * LARGEST,
                problems,
            );
        }
        if let Some(phase) = part.phase {
            check_range(&format!("{label}: phase"), phase, 0.0, 1.0, problems);
        }
        match (&part.image, &part.fill) {
            (None, None) => problems.push(format!("{label}: give it an image or a fill")),
            (Some(_), Some(_)) => {
                problems.push(format!("{label}: give it an image or a fill, not both"))
            }
            _ => {}
        }
        if let Some(image) = &part.image {
            if !picture_name_ok(image) {
                problems.push(format!(
                    "{label}: the picture \"{image}\" must be a .svg, .png or .webp file in the pack's folder, named in lowercase letters, digits, - or _"
                ));
            }
        }
        if part.flip && part.image.is_none() {
            problems.push(format!("{label}: flip only works on a picture"));
        }
        if let Some(fill) = &part.fill {
            if fill != "eye" && !color_ok(fill) && !colors.named.contains_key(fill) {
                problems.push(format!(
                    "{label}: fill \"{fill}\" is not #rrggbb, \"eye\" or a color from [colors]"
                ));
            }
        }
        if let Some(radius) = &part.radius {
            if !radius_ok(radius) {
                problems.push(format!(
                    "{label}: radius \"{radius}\" must be one to four sizes in px or %"
                ));
            }
        }
        seen.insert(&part.name, depth);
    }

    let face = &manifest.face;
    if !seen.contains_key(face.part.as_str()) {
        problems.push(format!(
            "face: part \"{}\" is not one of the parts",
            face.part
        ));
    }
    check_range("face: x", face.x, -LARGEST, 2.0 * LARGEST, problems);
    check_range("face: y", face.y, -LARGEST, 2.0 * LARGEST, problems);
    check_range("face: width", face.width, 8.0, 208.0, problems);
    check_range("face: height", face.height, 6.0, 150.0, problems);
    for (field, value) in [
        ("eyes", &face.eyes),
        ("rest_eyes", &face.rest_eyes),
        ("mouth", &face.mouth),
    ] {
        if let Some(value) = value {
            if !color_ok(value) {
                problems.push(format!("face: {field} \"{value}\" must look like #rrggbb"));
            }
        }
    }
}

/// Checks one picture the way a pack's pictures are checked.
pub fn check_picture(name: &str, bytes: &[u8], problems: &mut Vec<String>) {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        problems.push(format!(
            "{name} is {} KB; keep each file under {} KB",
            bytes.len() / 1024,
            MAX_FILE_BYTES / 1024
        ));
        return;
    }
    match media_type(name) {
        "image/png" => check_png(name, bytes, problems),
        "image/webp" => {
            if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
                problems.push(format!("{name} is not a WebP picture"));
            }
        }
        _ => check_svg(name, bytes, problems),
    }
}

fn check_png(name: &str, bytes: &[u8], problems: &mut Vec<String>) {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || &bytes[..8] != SIGNATURE || &bytes[12..16] != b"IHDR" {
        problems.push(format!("{name} is not a PNG picture"));
        return;
    }
    let side =
        |at: usize| u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let (width, height) = (side(16), side(20));
    if width > MAX_PICTURE_SIDE || height > MAX_PICTURE_SIDE {
        problems.push(format!(
            "{name} is {width}x{height}; keep pictures at most {MAX_PICTURE_SIDE} pixels a side"
        ));
    }
}

/// What a picture in a pack may be drawn with. Everything else is refused,
/// so nothing slips in under a name nobody thought of.
const SVG_ELEMENTS: &[&str] = &[
    "svg",
    "g",
    "defs",
    "symbol",
    "use",
    "title",
    "desc",
    "metadata",
    "style",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "text",
    "tspan",
    "textPath",
    "linearGradient",
    "radialGradient",
    "stop",
    "pattern",
    "clipPath",
    "mask",
    "marker",
    "image",
    "switch",
    "view",
    "filter",
    "feBlend",
    "feColorMatrix",
    "feComponentTransfer",
    "feComposite",
    "feConvolveMatrix",
    "feDiffuseLighting",
    "feDisplacementMap",
    "feDistantLight",
    "feDropShadow",
    "feFlood",
    "feFuncA",
    "feFuncB",
    "feFuncG",
    "feFuncR",
    "feGaussianBlur",
    "feMerge",
    "feMergeNode",
    "feMorphology",
    "feOffset",
    "fePointLight",
    "feSpecularLighting",
    "feSpotLight",
    "feTile",
    "feTurbulence",
    "animate",
    "animateMotion",
    "animateTransform",
    "mpath",
];

/// SVG pictures are shown as images, where scripts never run, but a pack
/// that people share should not even look like it tries. The picture is read
/// as XML, so another way of writing the same thing is still seen.
fn check_svg(name: &str, bytes: &[u8], problems: &mut Vec<String>) {
    let Ok(text) = std::str::from_utf8(bytes) else {
        problems.push(format!("{name} is not UTF-8 text"));
        return;
    };
    let mut found = Vec::new();
    match read_svg(text, &mut found) {
        Err(why) => problems.push(format!("{name} is not an SVG picture ({why})")),
        Ok(()) => {
            found.sort();
            found.dedup();
            problems.extend(found.into_iter().map(|what| format!("{name} {what}")));
        }
    }
}

/// Reads the picture and notes what a plain drawing does not have.
fn read_svg(text: &str, found: &mut Vec<String>) -> Result<(), String> {
    use quick_xml::events::Event;

    const PLAIN: &str = "pictures must be plain drawings";
    let mut reader = quick_xml::Reader::from_str(text);
    let mut open: Vec<String> = Vec::new();
    let mut any = false;
    // Style text may come in pieces, so it is judged whole.
    let mut style = String::new();
    loop {
        let event = reader.read_event().map_err(|e| e.to_string())?;
        let (tag, empty) = match event {
            Event::Eof => break,
            Event::Start(tag) => (tag, false),
            Event::Empty(tag) => (tag, true),
            Event::End(_) => {
                if open.pop().as_deref() == Some("style") {
                    check_style(&style, found);
                    style.clear();
                }
                continue;
            }
            Event::DocType(_) => {
                found.push(format!("has a DOCTYPE; {PLAIN}"));
                continue;
            }
            Event::PI(_) => {
                found.push(format!(
                    "has a style sheet link or other instruction; {PLAIN}"
                ));
                continue;
            }
            Event::Text(piece) => {
                if open.last().is_some_and(|name| name == "style") {
                    style.push_str(&piece);
                }
                continue;
            }
            Event::CData(piece) => {
                if open.last().is_some_and(|name| name == "style") {
                    style.push_str(&piece);
                }
                continue;
            }
            Event::GeneralRef(name) => {
                let name = name.to_string();
                let known = ["amp", "lt", "gt", "quot", "apos"].contains(&name.as_str());
                if !known && !name.starts_with('#') {
                    found.push(format!("has an entity; {PLAIN}"));
                } else if open.last().is_some_and(|name| name == "style") {
                    found.push(format!("has an escaped letter in its style; {PLAIN}"));
                }
                continue;
            }
            Event::Comment(_) | Event::Decl(_) => continue,
        };
        let element = tag.name().as_ref().to_string();
        // Drawing programs leave notes of their own under a prefix, such as
        // `sodipodi:namedview`; browsers do not draw them.
        let own = element.strip_prefix("svg:").unwrap_or(&element);
        let note = ["sodipodi:", "inkscape:", "rdf:", "cc:", "dc:"]
            .iter()
            .any(|prefix| element.starts_with(prefix));
        if !any && own != "svg" {
            return Err(format!("it starts with <{element}>"));
        }
        any = true;
        if !note && !SVG_ELEMENTS.contains(&own) {
            let what = if own.eq_ignore_ascii_case("script") {
                "a script".to_string()
            } else {
                format!("<{}>", own.chars().take(40).collect::<String>())
            };
            found.push(format!("has {what}; {PLAIN}"));
        }
        for attribute in tag.attributes() {
            let attribute = attribute.map_err(|e| e.to_string())?;
            let key = attribute.key.as_ref().to_ascii_lowercase();
            let Ok(value) = attribute.normalized_value(quick_xml::XmlVersion::Implicit1_0) else {
                found.push(format!("has an entity; {PLAIN}"));
                continue;
            };
            let local = key.rsplit(':').next().unwrap_or(&key);
            if local.starts_with("on") {
                found.push(format!("has an on... event attribute; {PLAIN}"));
            } else if key.starts_with("xmlns") {
                if note_prefix_taken(&key, &value) {
                    found.push(format!("gives {key} another meaning; {PLAIN}"));
                }
            } else if ["href", "src"].contains(&local) {
                if !value.trim().starts_with('#') {
                    found.push(OUTSIDE.to_string());
                }
            } else if local == "base" {
                found.push(OUTSIDE.to_string());
            } else if local == "attributename" {
                // An animation may move and color things, not set links.
                let target = value.trim().to_ascii_lowercase();
                if target.ends_with("href") || target.starts_with("on") {
                    found.push(OUTSIDE.to_string());
                }
            } else {
                check_style(&value, found);
            }
        }
        if !empty {
            open.push(own.to_string());
        }
    }
    if !any {
        return Err("it has no <svg>".to_string());
    }
    if !open.is_empty() {
        return Err(format!("<{}> is not closed", open.join("><")));
    }
    Ok(())
}

const OUTSIDE: &str =
    "links to something outside the picture; only #id links inside it are allowed";

/// Whether a namespace line would make a drawing program's prefix, or the
/// plain names, mean something else.
fn note_prefix_taken(key: &str, value: &str) -> bool {
    let value = value.trim();
    match key {
        "xmlns" | "xmlns:svg" => value != "http://www.w3.org/2000/svg",
        _ => value == "http://www.w3.org/2000/svg" || value == "http://www.w3.org/1999/xhtml",
    }
}

/// Checks a style, or an attribute that may hold one: no imports, no
/// escapes that could hide one, and links only to #id.
fn check_style(value: &str, found: &mut Vec<String>) {
    let lower = value.to_ascii_lowercase();
    if lower.contains("@import") || lower.contains("javascript:") {
        found.push(OUTSIDE.to_string());
    }
    let mut rest = lower.as_str();
    let mut links = false;
    for marker in ["url(", "src(", "image("] {
        while let Some(at) = rest.find(marker) {
            links = true;
            rest = &rest[at + marker.len()..];
            let target = rest.trim_start().trim_start_matches(['"', '\'']);
            if !target.trim_start().starts_with('#') {
                found.push(OUTSIDE.to_string());
                break;
            }
        }
        rest = lower.as_str();
    }
    if lower.contains('\\') || (links && lower.contains("/*")) {
        found.push("has an escape in its style; pictures must be plain drawings".to_string());
    }
}

/// Standard base64, for data: addresses.
pub fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TINY: &str = r##"
format = 1
name = "Blob"
author = "Someone"
license = "CC0-1.0"
width = 40
height = 40

[face]
part = "body"
x = 0
y = 0
width = 40
height = 30

[[parts]]
name = "body"
role = "head"
x = 0
y = 0
width = 40
height = 40
fill = "#336699"
radius = "50%"
"##;

    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><circle cx="5" cy="5" r="4" fill="#f74c00"/></svg>"##;

    fn with_picture(svg: &str) -> Result<Pack, Problems> {
        let manifest = TINY.replace("fill = \"#336699\"", "image = \"body.svg\"");
        let files = BTreeMap::from([("body.svg".to_string(), svg.as_bytes().to_vec())]);
        Pack::parse("blob", &manifest, files, false)
    }

    fn problems(result: Result<Pack, Problems>) -> String {
        result.expect_err("should be refused").to_string()
    }

    #[test]
    fn ferris_brings_the_terminal_sheet_and_the_others_none() {
        let packs = built_in();
        let style = |id: &str| {
            packs
                .iter()
                .find(|p| p.id == id)
                .and_then(|p| p.sheet_style())
        };
        assert_eq!(style("ferris"), Some("terminal"));
        assert_eq!(style("robot"), None);
    }

    #[test]
    fn a_pack_suggests_its_accent_as_a_named_color() {
        let plain = Pack::parse("blob", TINY, BTreeMap::new(), false).unwrap();
        assert_eq!(plain.accent(), None);
        assert_eq!(
            plain.palette("character"),
            crate::look::palette("#5fd6e6", "#5fd6e6")
        );
        let manifest = TINY.replace(
            "[face]",
            "[colors]\naccent = \"#4b5bd6\"\n\n[colors.light]\naccent = \"#333399\"\n\n[face]",
        );
        let pack = Pack::parse("blob", &manifest, BTreeMap::new(), false).unwrap();
        assert_eq!(pack.accent(), Some(("#4b5bd6", Some("#333399"))));
        assert_eq!(
            pack.palette("character"),
            crate::look::palette("#4b5bd6", "#333399")
        );
        assert_eq!(
            pack.palette("green"),
            crate::look::palette("#5fd68a", "#5fd68a")
        );
        // Anything else is refused like any other color.
        let bad = TINY.replace("[face]", "[colors]\naccent = \"red; x: y\"\n\n[face]");
        assert!(problems(Pack::parse("blob", &bad, BTreeMap::new(), false)).contains("#rrggbb"));
    }

    #[test]
    fn the_built_in_packs_pass_their_checks() {
        for (id, files) in BUILT_IN {
            let pack =
                built_in_pack(id, files).unwrap_or_else(|problems| panic!("{id}:\n{problems}"));
            assert!(pack.built_in);
            // Every character shows listening, speaking and working.
            assert!(
                pack.states.missing().is_empty(),
                "{id}: {:?}",
                pack.states.missing()
            );
        }
        let ids: Vec<_> = built_in().into_iter().map(|pack| pack.id).collect();
        assert!(ids.contains(&DEFAULT.to_string()), "{ids:?}");
        assert!(ids.contains(&"ferris".to_string()), "{ids:?}");
    }

    #[test]
    fn moves_come_from_their_own_file_and_reach_the_spec() {
        let moves = "[traits]\nwalk_speed = 0.5\n\n[[moves]]\nname = \"wobble\"\nseconds = 1\nmoods = [\"happy\"]\n[[moves.poses]]\nat = 0.5\nbody = { turn = 10 }\nparts.body = { scale = [1.2, 0.8] }\n";
        let with = |text: &str| BTreeMap::from([(MOVES.to_string(), text.as_bytes().to_vec())]);
        let pack = Pack::parse("blob", TINY, with(moves), false).expect("passes");
        let spec = pack.spec();
        assert_eq!(spec.moves[0].name, "wobble");
        assert_eq!(spec.traits.walk_speed, 0.5);
        assert_eq!(pack.repertoire().names(), ["wobble"]);
        let wrong = moves.replace("parts.body", "parts.tail");
        assert!(problems(Pack::parse("blob", TINY, with(&wrong), false))
            .contains("moves.toml: move \"wobble\", pose 1: there is no part called \"tail\""));
        assert!(
            problems(Pack::parse("blob", TINY, with("script = 1"), false))
                .starts_with("moves.toml: unknown field")
        );
        // The manifest itself has no moves: older versions read it as before.
        let inline = format!("{TINY}\n{moves}");
        assert!(Pack::parse("blob", &inline, BTreeMap::new(), false).is_err());
        // Packs without moves have none and the usual traits.
        let plain = Pack::parse("blob", TINY, BTreeMap::new(), false).unwrap();
        assert!(plain.spec().moves.is_empty());
        assert_eq!(plain.repertoire(), Repertoire::default());
    }

    #[test]
    fn state_looks_come_from_their_own_file_and_reach_the_spec() {
        let manifest = TINY.replace("fill = \"#336699\"", "fill = \"skin\"")
            + "\n[colors]\nskin = \"#336699\"\n";
        let states = "[float]\nbob = 2\n\n[working]\nseconds = 1\neyes = \"#ffb547\"\ncolors = { skin = \"#ffb547\" }\n[[working.poses]]\nat = 0.5\nparts.body = { turn = 10 }\n";
        let with = |text: &str| BTreeMap::from([(STATES.to_string(), text.as_bytes().to_vec())]);
        let pack = Pack::parse("blob", &manifest, with(states), false).expect("passes");
        let spec = pack.spec();
        let working = &spec.states.looks["working"];
        assert_eq!(working.colors[0].part, "body");
        assert_eq!(working.colors[0].fill, "#ffb547");
        assert_eq!(spec.states.float.as_ref().unwrap().bob, 2.0);
        assert!(!spec.states.looks.contains_key("listening"));
        assert!(
            problems(Pack::parse("blob", &manifest, with("[thinking]\n"), false))
                .starts_with("states.toml: unknown field")
        );
        let wrong = states.replace("skin = ", "hide = ");
        assert!(
            problems(Pack::parse("blob", &manifest, with(&wrong), false))
                .contains("no color called \"hide\"")
        );
        // A pack without the file has no looks and stands.
        let plain = Pack::parse("blob", TINY, BTreeMap::new(), false).unwrap();
        assert_eq!(plain.spec().states, StatesSpec::default());
    }

    #[test]
    fn the_robot_keeps_its_size() {
        let robot = built_in()
            .into_iter()
            .find(|pack| pack.id == DEFAULT)
            .expect("robot");
        assert_eq!(robot.size(), Size::ROBOT);
    }

    #[test]
    fn a_small_pack_passes_and_becomes_a_spec() {
        let pack = Pack::parse("blob", TINY, BTreeMap::new(), false).expect("valid");
        let spec = pack.spec();
        assert_eq!(spec.parts[0].pivot, [20.0, 20.0]);
        assert_eq!(spec.parts[0].fill.as_deref(), Some("#336699"));
        assert!(spec.face.screen);
    }

    #[test]
    fn named_colors_have_light_versions() {
        let manifest = TINY
            .replace("fill = \"#336699\"", "fill = \"shell\"")
            .replace(
                "[face]",
                "[colors]\nshell = \"#111111\"\n[colors.light]\nshell = \"#eeeeee\"\n\n[face]",
            );
        let pack = Pack::parse("blob", &manifest, BTreeMap::new(), false).expect("valid");
        let part = &pack.spec().parts[0];
        assert_eq!(part.fill.as_deref(), Some("#111111"));
        assert_eq!(part.fill_light.as_deref(), Some("#eeeeee"));
    }

    #[test]
    fn pictures_become_data_addresses() {
        let pack = with_picture(SVG).expect("valid");
        let image = pack.spec().parts[0].image.clone().expect("picture");
        assert!(
            image.starts_with("data:image/svg+xml;base64,PHN2Zy"),
            "{image}"
        );
    }

    #[test]
    fn unknown_fields_and_roles_are_refused() {
        assert!(problems(Pack::parse(
            "blob",
            &TINY.replace("height = 40\n\n", "height = 40\nscript = \"x\"\n\n"),
            BTreeMap::new(),
            false
        ))
        .contains("script"));
        assert!(problems(Pack::parse(
            "blob",
            &TINY.replace("role = \"head\"", "role = \"wing\""),
            BTreeMap::new(),
            false
        ))
        .contains("not one of"));
    }

    #[test]
    fn values_that_land_in_styles_are_checked() {
        let bad_fill = TINY.replace("#336699", "red; background: url(https://example.com)");
        assert!(problems(Pack::parse("blob", &bad_fill, BTreeMap::new(), false)).contains("fill"));
        let bad_radius = TINY.replace("\"50%\"", "\"4px; color: red\"");
        assert!(
            problems(Pack::parse("blob", &bad_radius, BTreeMap::new(), false)).contains("radius")
        );
        let too_big = TINY.replace(
            "width = 40\nheight = 40\n\n[face]",
            "width = 900\nheight = 40\n\n[face]",
        );
        assert!(problems(Pack::parse("blob", &too_big, BTreeMap::new(), false)).contains("width"));
        assert!(
            problems(Pack::parse("Bad Name", TINY, BTreeMap::new(), false)).contains("folder name")
        );
    }

    #[test]
    fn face_colors_and_ears_are_checked() {
        let cat = TINY.replace(
            "height = 30\n",
            "height = 30\nrest_eyes = \"#8fd14f\"\npupils = true\nmouth = \"#ff9fc4\"\nmouth_shape = \"cat\"\n",
        ) + "\n[[parts]]\nname = \"ear\"\nparent = \"body\"\nrole = \"ear\"\nside = \"left\"\nx = 0\ny = -8\nwidth = 10\nheight = 10\nfill = \"#336699\"\n";
        let pack = Pack::parse("blob", &cat, BTreeMap::new(), false).expect("valid");
        let face = pack.spec().face;
        assert_eq!(face.rest_eyes.as_deref(), Some("#8fd14f"));
        assert_eq!(face.mouth.as_deref(), Some("#ff9fc4"));
        assert!(face.pupils);
        assert_eq!(face.mouth_shape, MouthShape::Cat);
        for field in ["rest_eyes", "mouth"] {
            let bad = cat.replace(&format!("{field} = \""), &format!("{field} = \"red;"));
            assert!(problems(Pack::parse("blob", &bad, BTreeMap::new(), false)).contains(field));
        }
        let bad = cat.replace("mouth_shape = \"cat\"", "mouth_shape = \"beak\"");
        assert!(Pack::parse("blob", &bad, BTreeMap::new(), false).is_err());
    }

    #[test]
    fn radius_takes_css_lengths_only() {
        for good in ["4px", "50%", "0", "10px 10px 12px 12px", "3.5px"] {
            assert!(radius_ok(good), "{good}");
        }
        for bad in [
            "",
            "4",
            "4em",
            "1px 1px 1px 1px 1px",
            "calc(1px)",
            "4px;",
            "-4px",
        ] {
            assert!(!radius_ok(bad), "{bad}");
        }
    }

    #[test]
    fn svg_with_scripts_or_outside_links_is_refused() {
        for (svg, expected) in [
            (r#"<svg><script>alert(1)</script></svg>"#, "script"),
            (r#"<svg onload="alert(1)"></svg>"#, "event"),
            (
                r#"<svg><image href="https://example.com/a.png"/></svg>"#,
                "outside",
            ),
            (
                r#"<svg><rect style="fill:url(https://example.com/x)"/></svg>"#,
                "outside",
            ),
            (r#"<!DOCTYPE svg [<!ENTITY x "y">]><svg></svg>"#, "DOCTYPE"),
            (r#"<svg><svg:script>x()</svg:script></svg>"#, "script"),
            (r#"<svg><set attributeName="fill"/></svg>"#, "<set>"),
            (
                r#"<svg><use href="&#104;ttps://example.com/a#b"/></svg>"#,
                "outside",
            ),
            (
                r#"<svg><use href = "https://example.com/a#b"/></svg>"#,
                "outside",
            ),
            (
                r#"<svg><rect style="fill:u\72l(//example.com)"/></svg>"#,
                "escape",
            ),
            (
                r#"<svg><style><![CDATA[@im]]><![CDATA[port "x";]]></style></svg>"#,
                "outside",
            ),
            (r#"<svg><g></svg>"#, "not an SVG"),
            (
                r#"<svg xmlns:cc="http://www.w3.org/1999/xhtml"><cc:script/></svg>"#,
                "another meaning",
            ),
            (
                r#"<svg><foreignObject></foreignObject></svg>"#,
                "foreignObject",
            ),
            ("not a picture", "not an SVG"),
        ] {
            let found = problems(with_picture(svg));
            assert!(found.contains(expected), "{svg}: {found}");
        }
        // Links inside the picture are fine, and so are words with "on" in them.
        let fine = r##"<svg><defs><linearGradient id="g"/></defs><rect fill="url(#g)"/><use href="#g"/><text font="mono">on</text></svg>"##;
        with_picture(fine).expect("allowed");
    }

    #[test]
    fn missing_or_oversized_pictures_are_refused() {
        let manifest = TINY.replace("fill = \"#336699\"", "image = \"body.svg\"");
        assert!(
            problems(Pack::parse("blob", &manifest, BTreeMap::new(), false)).contains("missing")
        );
        let huge = format!("<svg>{}</svg>", " ".repeat(MAX_FILE_BYTES as usize));
        assert!(problems(with_picture(&huge)).contains("KB"));
        let bad_name = TINY.replace("fill = \"#336699\"", "image = \"../secret.svg\"");
        assert!(
            problems(Pack::parse("blob", &bad_name, BTreeMap::new(), false))
                .contains("pack's folder")
        );
    }

    #[test]
    fn png_pictures_are_checked() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(64u32.to_be_bytes());
        png.extend(64u32.to_be_bytes());
        let mut problems = Vec::new();
        check_png("a.png", &png, &mut problems);
        assert!(problems.is_empty(), "{problems:?}");
        png[16..20].copy_from_slice(&5000u32.to_be_bytes());
        check_png("a.png", &png, &mut problems);
        assert_eq!(problems.len(), 1);
        check_png("a.png", b"GIF89a", &mut problems);
        assert_eq!(problems.len(), 2);
    }

    #[test]
    fn parents_come_first() {
        let manifest = format!(
            "{TINY}\n[[parts]]\nname = \"spot\"\nparent = \"later\"\nrole = \"extra\"\nx = 1\ny = 1\nwidth = 2\nheight = 2\nfill = \"eye\"\n"
        );
        assert!(
            problems(Pack::parse("blob", &manifest, BTreeMap::new(), false))
                .contains("listed before")
        );
    }

    #[test]
    fn user_packs_load_from_their_folder_and_cannot_replace_built_in_ones() {
        let home = tempfile::tempdir().expect("temp dir");
        let paths = Paths {
            home: home.path().to_path_buf(),
        };
        let mine = user_folder(&paths).join("blob");
        fs::create_dir_all(&mine).expect("folder");
        fs::write(
            mine.join(MANIFEST),
            TINY.replace("fill = \"#336699\"", "image = \"body.svg\""),
        )
        .expect("write");
        fs::write(mine.join("body.svg"), SVG).expect("write");
        fs::write(mine.join("notes.txt"), "hi").expect("write");
        let robot = user_folder(&paths).join(DEFAULT);
        fs::create_dir_all(&robot).expect("folder");
        fs::write(robot.join(MANIFEST), TINY).expect("write");
        let broken = user_folder(&paths).join("broken");
        fs::create_dir_all(&broken).expect("folder");
        fs::write(broken.join(MANIFEST), "format = 2").expect("write");

        let (packs, refused) = available(&paths);
        let ids: Vec<_> = packs.iter().map(|pack| pack.id.as_str()).collect();
        assert_eq!(ids.first(), Some(&DEFAULT), "{ids:?}");
        assert_eq!(ids.last(), Some(&"blob"), "{ids:?}");
        assert_eq!(refused.len(), 2, "{refused:?}");
        assert_eq!(chosen(&paths, "blob").id, "blob");
        assert_eq!(chosen(&paths, "nobody").id, DEFAULT);
        assert!(chosen(&paths, DEFAULT).built_in);

        let pack = Pack::load(&mine).expect("valid");
        assert_eq!(pack.unused(&mine), vec!["notes.txt".to_string()]);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed() {
        let home = tempfile::tempdir().expect("temp dir");
        let pack = home.path().join("blob");
        fs::create_dir_all(&pack).expect("folder");
        fs::write(
            pack.join(MANIFEST),
            TINY.replace("fill = \"#336699\"", "image = \"body.svg\""),
        )
        .expect("write");
        fs::write(home.path().join("elsewhere.svg"), SVG).expect("write");
        std::os::unix::fs::symlink(home.path().join("elsewhere.svg"), pack.join("body.svg"))
            .expect("link");
        assert!(problems(Pack::load(&pack)).contains("plain file"));
    }

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }
}
