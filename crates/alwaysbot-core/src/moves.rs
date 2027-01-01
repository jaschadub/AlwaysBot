//! A character's own moves and traits: signature moves such as a kick, how
//! fast it walks and how often it shows off.
//!
//! A move is a list of poses in time order. Each pose says how far some of
//! the pack's parts turn, shift and stretch at a point in the move, and the
//! page eases from one pose to the next. Before the first pose and after the
//! last, every part is back where it rests, so a move always ends where it
//! started. Moves are plain numbers with fixed limits: nothing in them is
//! run, and nothing lands in a style except numbers checked here.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::mood::{Mood, Trick};

/// The file beside `character.toml` that holds a pack's own moves and
/// traits. It is separate so that versions of AlwaysBot from before moves,
/// which read only the manifest and its pictures, load the pack as before.
pub const MOVES: &str = "moves.toml";

/// A pack's `moves.toml`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MovesFile {
    /// How it carries itself.
    #[serde(default)]
    pub traits: Option<Traits>,
    /// Its own signature moves, as `[[moves]]`.
    #[serde(default)]
    pub moves: Vec<Move>,
}

/// Checks a `moves.toml` against the pack's part names.
pub fn check_file(file: &MovesFile, parts: &[&str], problems: &mut Vec<String>) {
    let mut found = Vec::new();
    if let Some(traits) = &file.traits {
        check_traits(traits, &mut found);
    }
    check_moves(&file.moves, parts, &mut found);
    problems.extend(
        found
            .into_iter()
            .map(|problem| format!("{MOVES}: {problem}")),
    );
}

/// At most this many moves in a pack.
pub const MAX_MOVES: usize = 8;
/// At most this many poses in a move.
pub const MAX_POSES: usize = 16;
/// How long a move may last, in seconds.
pub const SHORTEST: f64 = 0.3;
pub const LONGEST: f64 = 6.0;
/// How far the whole body may turn (two full spins), and a part.
pub(crate) const BODY_TURN: f64 = 720.0;
pub(crate) const PART_TURN: f64 = 360.0;
/// How far the whole body may shift: sideways either way, up (negative y)
/// and a little down. It stays inside the pet's window.
pub(crate) const BODY_SIDEWAYS: f64 = 80.0;
pub(crate) const BODY_UP: f64 = -100.0;
pub(crate) const BODY_DOWN: f64 = 10.0;
/// How far a part may shift either way.
const PART_SHIFT: f64 = 60.0;
/// How much anything may grow; a negative scale flips it, so going from
/// 1 to -1 and back looks like a turn on the spot.
const LARGEST_SCALE: f64 = 2.5;
/// Walking speed, as a share of the usual.
const SLOWEST_WALK: f64 = 0.25;
const FASTEST_WALK: f64 = 2.0;
/// Showing off, as a share of the usual.
const MOST_SHOW_OFF: f64 = 3.0;

/// How a character carries itself.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Traits {
    /// Walking and climbing speed, as a share of the usual: 0.5 is half as
    /// fast. Legs swing slower or faster to match.
    #[serde(default = "one")]
    pub walk_speed: f64,
    /// How often it shows off on its own (its moves and the usual tricks),
    /// as a share of the usual: 0 never, 2 twice as often.
    #[serde(default = "one")]
    pub show_off: f64,
}

impl Default for Traits {
    fn default() -> Self {
        Self {
            walk_speed: 1.0,
            show_off: 1.0,
        }
    }
}

fn one() -> f64 {
    1.0
}

fn yes() -> bool {
    true
}

/// One signature move, as `[[moves]]` in `character.toml`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Move {
    /// What it is called, such as "kick": lowercase letters, digits and
    /// dashes. The user asks for it by this name, and so can the brain.
    pub name: String,
    /// How long it lasts.
    pub seconds: f64,
    /// It may do this on its own now and then.
    #[serde(default = "yes")]
    pub idle: bool,
    /// It also does this when the bot turns one of these moods, such as
    /// "happy".
    #[serde(default)]
    pub moods: Vec<String>,
    pub poses: Vec<Pose>,
}

/// Where the parts are at one point of a move.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pose {
    /// When, as a share of the move: 0 is its start, 1 its end.
    pub at: f64,
    /// How it eases into this pose from the one before.
    #[serde(default)]
    pub ease: Ease,
    /// The whole character, about its feet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<Shift>,
    /// Parts by name, each about its own pivot.
    #[serde(default)]
    pub parts: BTreeMap<String, Shift>,
}

/// How far something turns, shifts and stretches from where it rests.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Shift {
    /// Degrees, clockwise for a character facing right.
    #[serde(default)]
    pub turn: f64,
    /// Pixels: [right, down] for a character facing right.
    #[serde(default, rename = "move")]
    pub offset: [f64; 2],
    /// [wide, tall], where 1 is its own size and -1 its mirror image.
    #[serde(default = "same_size")]
    pub scale: [f64; 2],
}

fn same_size() -> [f64; 2] {
    [1.0, 1.0]
}

/// How a pose is reached.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ease {
    /// Slow at both ends.
    #[default]
    InOut,
    /// Starts slow, arrives fast: a strike landing.
    In,
    /// Starts fast, settles: a snap into place.
    Out,
    /// Even all the way.
    Linear,
    /// No easing at all: jumps to the pose at its time.
    Snap,
}

/// What the page needs for one move.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MoveSpec {
    pub name: String,
    pub seconds: f64,
    pub poses: Vec<Pose>,
}

/// What the pet's roaming needs to know about a character's moves.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Repertoire {
    pub moves: Vec<Signature>,
    pub traits: Traits,
    /// How long it takes to come out of its sleep scene, in seconds; 0
    /// without one. The pet stays put that long after waking.
    pub wake_seconds: f64,
    /// The type to wander off during a film (`media.toml`).
    pub restless: bool,
    /// How long it takes to put on what it wears for big stunts
    /// (`habits.toml`), in seconds; 0 for nothing. The stunt waits.
    pub kit_seconds: f64,
}

/// One move, as roaming sees it: how long it takes and when it is done.
#[derive(Debug, Clone, PartialEq)]
pub struct Signature {
    pub name: String,
    pub seconds: f64,
    pub idle: bool,
    pub moods: Vec<Mood>,
    /// A scene with props (see [`crate::props`]): it only starts by
    /// itself while nobody uses the computer, and never as a dance.
    pub props: bool,
}

impl Repertoire {
    pub fn get(&self, name: &str) -> Option<&Signature> {
        self.moves.iter().find(|signature| signature.name == name)
    }

    pub fn names(&self) -> Vec<String> {
        self.moves.iter().map(|m| m.name.clone()).collect()
    }
}

/// Builds what roaming needs from checked moves and traits.
pub fn repertoire(moves: &[Move], traits: Option<Traits>) -> Repertoire {
    Repertoire {
        moves: moves
            .iter()
            .map(|m| Signature {
                name: m.name.clone(),
                seconds: m.seconds,
                idle: m.idle,
                moods: m
                    .moods
                    .iter()
                    .filter_map(|mood| mood.parse().ok())
                    .collect(),
                props: false,
            })
            .collect(),
        traits: traits.unwrap_or_default(),
        wake_seconds: 0.0,
        restless: false,
        kit_seconds: 0.0,
    }
}

/// Whether `name` can name a move: 1 to 24 lowercase letters, digits or
/// dashes, starting with a letter.
pub fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 24
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

pub(crate) fn in_range(value: f64, low: f64, high: f64) -> bool {
    value.is_finite() && value >= low && value <= high
}

/// Checks traits, adding a line to `problems` for each thing wrong.
pub fn check_traits(traits: &Traits, problems: &mut Vec<String>) {
    if !in_range(traits.walk_speed, SLOWEST_WALK, FASTEST_WALK) {
        problems.push(format!(
            "traits: walk_speed must be between {SLOWEST_WALK} and {FASTEST_WALK}"
        ));
    }
    if !in_range(traits.show_off, 0.0, MOST_SHOW_OFF) {
        problems.push(format!(
            "traits: show_off must be between 0 and {MOST_SHOW_OFF}"
        ));
    }
}

/// Checks moves against the pack's part names, adding a line to `problems`
/// for each thing wrong.
pub fn check_moves(moves: &[Move], parts: &[&str], problems: &mut Vec<String>) {
    if moves.len() > MAX_MOVES {
        problems.push(format!("use at most {MAX_MOVES} moves"));
    }
    let mut names = Vec::new();
    for signature in moves {
        let label = format!("move \"{}\"", signature.name);
        if !name_ok(&signature.name) {
            problems.push(format!(
                "{label}: a name is 1 to 24 lowercase letters, digits or dashes, starting with a letter"
            ));
        }
        if signature.name.parse::<Trick>().is_ok() || signature.name == "move" {
            problems.push(format!(
                "{label}: that name belongs to one of AlwaysBot's own tricks; pick another"
            ));
        }
        if names.contains(&signature.name.as_str()) {
            problems.push(format!("{label}: two moves have this name"));
        }
        names.push(&signature.name);
        if !in_range(signature.seconds, SHORTEST, LONGEST) {
            problems.push(format!(
                "{label}: seconds must be between {SHORTEST} and {LONGEST}"
            ));
        }
        if signature.moods.len() > 4 {
            problems.push(format!("{label}: give it at most 4 moods"));
        }
        for mood in &signature.moods {
            let known = mood
                .parse::<Mood>()
                .is_ok_and(|m| Mood::REPLY_MOODS.contains(&m));
            if !known {
                let moods: Vec<_> = Mood::REPLY_MOODS.iter().map(|m| m.as_str()).collect();
                problems.push(format!(
                    "{label}: mood \"{mood}\" is not one of {}",
                    moods.join(", ")
                ));
            }
        }
        if signature.poses.is_empty() {
            problems.push(format!("{label}: give it at least one [[moves.poses]]"));
        }
        check_poses(&label, &signature.poses, parts, problems);
    }
}

/// Checks a list of poses against the pack's part names: time order, how
/// many, and every shift within its limits.
pub fn check_poses(label: &str, poses: &[Pose], parts: &[&str], problems: &mut Vec<String>) {
    if poses.len() > MAX_POSES {
        problems.push(format!("{label}: use at most {MAX_POSES} poses"));
    }
    let mut last = -1.0;
    for (number, pose) in poses.iter().enumerate() {
        let label = format!("{label}, pose {}", number + 1);
        if !in_range(pose.at, 0.0, 1.0) {
            problems.push(format!("{label}: at must be between 0 and 1"));
        } else if pose.at <= last {
            problems.push(format!(
                "{label}: poses go in time order; at must be later than the pose before"
            ));
        }
        last = pose.at;
        if let Some(body) = &pose.body {
            check_shift(
                &format!("{label}, body"),
                body,
                BODY_TURN,
                [(-BODY_SIDEWAYS, BODY_SIDEWAYS), (BODY_UP, BODY_DOWN)],
                problems,
            );
        }
        for (part, shift) in &pose.parts {
            if !parts.contains(&part.as_str()) {
                problems.push(format!("{label}: there is no part called \"{part}\""));
            }
            check_shift(
                &format!("{label}, {part}"),
                shift,
                PART_TURN,
                [(-PART_SHIFT, PART_SHIFT), (-PART_SHIFT, PART_SHIFT)],
                problems,
            );
        }
    }
}

pub(crate) fn check_shift(
    label: &str,
    shift: &Shift,
    turn: f64,
    offset: [(f64, f64); 2],
    problems: &mut Vec<String>,
) {
    if !in_range(shift.turn, -turn, turn) {
        problems.push(format!("{label}: turn must be between -{turn} and {turn}"));
    }
    for (value, (low, high), axis) in [
        (shift.offset[0], offset[0], "across"),
        (shift.offset[1], offset[1], "down"),
    ] {
        if !in_range(value, low, high) {
            problems.push(format!(
                "{label}: move {axis} must be between {low} and {high}"
            ));
        }
    }
    if !shift
        .scale
        .iter()
        .all(|value| in_range(*value, -LARGEST_SCALE, LARGEST_SCALE))
    {
        problems.push(format!(
            "{label}: scale must be between -{LARGEST_SCALE} and {LARGEST_SCALE}"
        ));
    }
}

/// What the page needs for these moves.
pub fn specs(moves: &[Move]) -> Vec<MoveSpec> {
    moves
        .iter()
        .map(|m| MoveSpec {
            name: m.name.clone(),
            seconds: m.seconds,
            poses: m.poses.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kick() -> Move {
        toml::from_str(
            r#"
name = "kick"
seconds = 1.2
moods = ["happy"]

[[poses]]
at = 0.3
ease = "out"
body = { turn = -8, move = [-4, 0] }
parts.leg = { turn = -100 }

[[poses]]
at = 0.7
parts.leg = { turn = -100, scale = [1, 1.2] }
"#,
        )
        .unwrap()
    }

    fn problems(moves: &[Move]) -> Vec<String> {
        let mut problems = Vec::new();
        check_moves(moves, &["leg", "arm"], &mut problems);
        problems
    }

    #[test]
    fn a_kick_passes() {
        let kick = kick();
        assert_eq!(kick.poses[0].ease, Ease::Out);
        assert_eq!(kick.poses[1].ease, Ease::InOut);
        assert_eq!(kick.poses[1].parts["leg"].scale, [1.0, 1.2]);
        assert_eq!(kick.poses[0].parts["leg"].scale, [1.0, 1.0]);
        assert!(problems(&[kick]).is_empty());
    }

    #[test]
    fn limits_are_kept() {
        let mut far = kick();
        far.poses[0].body = Some(Shift {
            turn: 0.0,
            offset: [0.0, -400.0],
            scale: [1.0, 1.0],
        });
        far.poses[1].parts.get_mut("leg").unwrap().turn = 9000.0;
        far.seconds = 60.0;
        let found = problems(&[far]).join("\n");
        assert!(
            found.contains("move down must be between -100 and 10"),
            "{found}"
        );
        assert!(
            found.contains("turn must be between -360 and 360"),
            "{found}"
        );
        assert!(found.contains("seconds must be between"), "{found}");

        let mut nan = kick();
        nan.poses[0].parts.get_mut("leg").unwrap().scale = [f64::NAN, 1.0];
        assert!(problems(&[nan]).join("\n").contains("scale must be"));
    }

    #[test]
    fn names_parts_moods_and_order_are_checked() {
        let mut odd = kick();
        odd.name = "Spin".into();
        odd.moods = vec!["thinking".into()];
        odd.poses[0]
            .parts
            .insert("tail".into(), kick().poses[0].parts["leg"]);
        odd.poses[1].at = 0.2;
        let found = problems(&[odd]).join("\n");
        assert!(found.contains("lowercase letters"), "{found}");
        assert!(found.contains("mood \"thinking\""), "{found}");
        assert!(found.contains("no part called \"tail\""), "{found}");
        assert!(found.contains("time order"), "{found}");

        let mut taken = kick();
        taken.name = "dance".into();
        assert!(problems(&[taken])
            .join("\n")
            .contains("AlwaysBot's own tricks"));
        assert!(problems(&[kick(), kick()]).join("\n").contains("two moves"));
    }

    #[test]
    fn unknown_fields_are_refused() {
        let script = toml::from_str::<Move>(
            "name = \"kick\"\nseconds = 1\nscript = \"alert(1)\"\n[[poses]]\nat = 1\n",
        );
        assert!(script.is_err());
        let style = toml::from_str::<Move>(
            "name = \"kick\"\nseconds = 1\n[[poses]]\nat = 1\nparts.leg = { transform = \"x\" }\n",
        );
        assert!(style.is_err());
        let ease = toml::from_str::<Move>(
            "name = \"kick\"\nseconds = 1\n[[poses]]\nat = 1\nease = \"cubic-bezier(1)\"\n",
        );
        assert!(ease.is_err());
    }

    #[test]
    fn traits_are_checked() {
        let mut problems = Vec::new();
        check_traits(&Traits::default(), &mut problems);
        assert!(problems.is_empty());
        check_traits(
            &Traits {
                walk_speed: 0.0,
                show_off: 10.0,
            },
            &mut problems,
        );
        assert_eq!(problems.len(), 2, "{problems:?}");
    }

    #[test]
    fn the_repertoire_reads_moods() {
        let found = repertoire(&[kick()], None);
        assert_eq!(found.names(), ["kick"]);
        assert_eq!(found.get("kick").unwrap().moods, [Mood::Happy]);
        assert_eq!(found.traits, Traits::default());
    }
}
