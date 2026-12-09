//! How a character shows what the bot is doing: listening, speaking or
//! working on something, and whether it floats instead of standing.
//!
//! Every pack already shows these on its face. A pack may also give each of
//! the three a look of its own in `states.toml`, beside `character.toml`:
//! a loop of poses the body keeps playing while the bot is in that state,
//! colors that replace some of the pack's named colors, and an eye color.
//! The idea is that someone glancing at the pet knows which of the three it
//! is in without reading anything.
//!
//! The file is separate so that versions of AlwaysBot from before states,
//! which read only the manifest, its pictures and `moves.toml`, load such a
//! pack as before, just without the looks. Like moves, everything in it is
//! plain numbers and colors with fixed limits.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::character::color_ok;
use crate::moves::{check_poses, in_range, Pose};

/// The file beside `character.toml` that holds a pack's state looks.
pub const STATES: &str = "states.toml";

/// How long one round of a state's loop may last, in seconds.
const SHORTEST_LOOP: f64 = 0.3;
const LONGEST_LOOP: f64 = 6.0;
/// At most this many colors a state may replace.
const MAX_STATE_COLORS: usize = 8;
/// How far a floating character drifts up and down, in pixels, and how
/// long one drift takes.
const MOST_BOB: f64 = 12.0;
const SHORTEST_BOB: f64 = 1.0;
const LONGEST_BOB: f64 = 8.0;
/// At most this many parts stay on the ground while the rest floats.
const MAX_GROUND: usize = 4;

/// The states a pack can give a look of its own.
pub const NAMES: [&str; 3] = ["listening", "speaking", "working"];

/// A pack's `states.toml`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatesFile {
    /// It hovers instead of standing.
    #[serde(default)]
    pub float: Option<Float>,
    /// While the bot listens to the user.
    #[serde(default)]
    pub listening: Option<Look>,
    /// While the bot talks.
    #[serde(default)]
    pub speaking: Option<Look>,
    /// While the bot works on an answer: thinking, or running a tool.
    #[serde(default)]
    pub working: Option<Look>,
}

/// Hovering: the body drifts up and down instead of standing still. Draw
/// the body clear of the ground; parts named in `ground`, such as a shadow,
/// stay where they are and shrink a little as the body rises.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Float {
    /// How far it drifts up, in pixels.
    #[serde(default = "three")]
    pub bob: f64,
    /// How long one drift up and down takes.
    #[serde(default = "three")]
    pub seconds: f64,
    /// Parts that stay on the ground, such as a shadow.
    #[serde(default)]
    pub ground: Vec<String>,
}

fn three() -> f64 {
    3.0
}

/// One state's look.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    /// How long one round of the loop takes.
    #[serde(default = "one")]
    pub seconds: f64,
    /// The eyes' color while in this state, `#rrggbb`. It also colors parts
    /// filled with "eye" and the glow of glowing parts.
    #[serde(default)]
    pub eyes: Option<String>,
    /// Named colors from `[colors]` in `character.toml`, each replaced by
    /// another `#rrggbb` while in this state. Parts filled with that name
    /// change color, in both looks.
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
    /// The loop, played over and over: poses as in `moves.toml`. Unlike a
    /// move, give a pose at 0 and one at 1 that match, so the loop has no
    /// seam; a loop without them passes through rest each round.
    #[serde(default)]
    pub poses: Vec<Pose>,
}

fn one() -> f64 {
    1.0
}

/// What the page needs for one part's color in a state.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PartColor {
    pub part: String,
    pub fill: String,
}

/// What the page needs for one state.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LookSpec {
    pub seconds: f64,
    pub eyes: Option<String>,
    pub colors: Vec<PartColor>,
    pub poses: Vec<Pose>,
}

/// What the page needs for a pack's states.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct StatesSpec {
    pub float: Option<Float>,
    pub looks: BTreeMap<String, LookSpec>,
}

impl StatesFile {
    /// The states the file gives a look, by name.
    pub fn looks(&self) -> impl Iterator<Item = (&'static str, &Look)> {
        NAMES
            .into_iter()
            .zip([&self.listening, &self.speaking, &self.working])
            .filter_map(|(name, look)| look.as_ref().map(|look| (name, look)))
    }

    /// The states the file gives no look of its own. AlwaysBot's own signs
    /// still show for them; the store wants all three.
    pub fn missing(&self) -> Vec<&'static str> {
        NAMES
            .into_iter()
            .zip([&self.listening, &self.speaking, &self.working])
            .filter(|(_, look)| look.is_none())
            .map(|(name, _)| name)
            .collect()
    }

    /// What the page needs, given each part's name and the color name it
    /// is filled with, if any.
    pub fn spec(&self, fills: &[(&str, Option<&str>)]) -> StatesSpec {
        let looks = self
            .looks()
            .map(|(name, look)| {
                let colors = fills
                    .iter()
                    .filter_map(|(part, fill)| {
                        let fill = look.colors.get((*fill)?)?;
                        Some(PartColor {
                            part: part.to_string(),
                            fill: fill.clone(),
                        })
                    })
                    .collect();
                (
                    name.to_string(),
                    LookSpec {
                        seconds: look.seconds,
                        eyes: look.eyes.clone(),
                        colors,
                        poses: look.poses.clone(),
                    },
                )
            })
            .collect();
        StatesSpec {
            float: self.float.clone(),
            looks,
        }
    }
}

/// Checks a `states.toml` against the pack: its parts as (name, has a
/// parent), and its named colors.
pub fn check_file(
    file: &StatesFile,
    parts: &[(&str, bool)],
    colors: &[&str],
    problems: &mut Vec<String>,
) {
    let mut found = Vec::new();
    let names: Vec<&str> = parts.iter().map(|(name, _)| *name).collect();
    if let Some(float) = &file.float {
        if !in_range(float.bob, 0.0, MOST_BOB) {
            found.push(format!("float: bob must be between 0 and {MOST_BOB}"));
        }
        if !in_range(float.seconds, SHORTEST_BOB, LONGEST_BOB) {
            found.push(format!(
                "float: seconds must be between {SHORTEST_BOB} and {LONGEST_BOB}"
            ));
        }
        if float.ground.len() > MAX_GROUND {
            found.push(format!("float: name at most {MAX_GROUND} ground parts"));
        }
        for name in &float.ground {
            match parts.iter().find(|(part, _)| part == name) {
                None => found.push(format!("float: there is no part called \"{name}\"")),
                Some((_, true)) => found.push(format!(
                    "float: \"{name}\" is inside another part; only a part of its own can stay on the ground"
                )),
                Some(_) => {}
            }
        }
    }
    for (name, look) in file.looks() {
        if !in_range(look.seconds, SHORTEST_LOOP, LONGEST_LOOP) {
            found.push(format!(
                "{name}: seconds must be between {SHORTEST_LOOP} and {LONGEST_LOOP}"
            ));
        }
        if let Some(eyes) = &look.eyes {
            if !color_ok(eyes) {
                found.push(format!("{name}: eyes must be a color like #3ee6a8"));
            }
        }
        if look.colors.len() > MAX_STATE_COLORS {
            found.push(format!("{name}: replace at most {MAX_STATE_COLORS} colors"));
        }
        for (color, value) in &look.colors {
            if !colors.contains(&color.as_str()) {
                found.push(format!(
                    "{name}: there is no color called \"{color}\" in [colors] of character.toml"
                ));
            }
            if !color_ok(value) {
                found.push(format!(
                    "{name}: the color for \"{color}\" must look like #3ee6a8"
                ));
            }
        }
        check_poses(name, &look.poses, &names, &mut found);
    }
    problems.extend(
        found
            .into_iter()
            .map(|problem| format!("{STATES}: {problem}")),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORB: &str = r##"
[float]
bob = 3
seconds = 2.8
ground = ["shadow"]

[listening]
seconds = 1.6
eyes = "#3ee6a8"
colors = { core = "#3ee6a8" }

[[listening.poses]]
at = 0
parts.ring = { scale = [1.2, 0.7] }

[[listening.poses]]
at = 1
parts.ring = { scale = [1.2, 0.7] }

[working]
seconds = 1.2
"##;

    fn problems(file: &StatesFile) -> Vec<String> {
        let mut problems = Vec::new();
        check_file(
            file,
            &[("shadow", false), ("ring", false), ("visor", true)],
            &["core"],
            &mut problems,
        );
        problems
    }

    #[test]
    fn an_orb_passes() {
        let file: StatesFile = toml::from_str(ORB).unwrap();
        assert!(problems(&file).is_empty(), "{:?}", problems(&file));
        let names: Vec<_> = file.looks().map(|(name, _)| name).collect();
        assert_eq!(names, ["listening", "working"]);
        let spec = file.spec(&[("core", Some("core")), ("ring", None)]);
        let listening = &spec.looks["listening"];
        assert_eq!(listening.colors.len(), 1);
        assert_eq!(listening.colors[0].part, "core");
        assert_eq!(listening.colors[0].fill, "#3ee6a8");
        assert_eq!(spec.float.unwrap().ground, ["shadow"]);
    }

    #[test]
    fn limits_and_names_are_checked() {
        let mut file: StatesFile = toml::from_str(ORB).unwrap();
        let float = file.float.as_mut().unwrap();
        float.bob = 40.0;
        float.ground = vec!["visor".into(), "moon".into()];
        let listening = file.listening.as_mut().unwrap();
        listening.seconds = 0.0;
        listening.eyes = Some("red".into());
        listening.colors.insert("hull".into(), "#123".into());
        listening.poses[1].at = 0.0;
        let found = problems(&file).join("\n");
        for wanted in [
            "bob must be between",
            "\"visor\" is inside another part",
            "no part called \"moon\"",
            "listening: seconds must be",
            "listening: eyes must be",
            "no color called \"hull\"",
            "time order",
        ] {
            assert!(found.contains(wanted), "{wanted}: {found}");
        }
        assert!(found.starts_with("states.toml: "), "{found}");
    }

    #[test]
    fn unknown_states_and_fields_are_refused() {
        assert!(toml::from_str::<StatesFile>("[thinking]\nseconds = 1\n").is_err());
        assert!(toml::from_str::<StatesFile>("[float]\nstyle = \"x\"\n").is_err());
        assert!(toml::from_str::<StatesFile>("[speaking]\ncss = \"x\"\n").is_err());
    }
}
