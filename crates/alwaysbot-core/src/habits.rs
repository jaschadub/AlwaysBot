//! A character's habits: small things about it that hold whatever it does.
//!
//! A pack may say more in an optional `habits.toml` beside
//! `character.toml`:
//!
//! - `open_eyes = true`: its eyes stay open while it is happy or drowsy,
//!   for a face whose narrow eyes look shut. It still blinks, and sleeps
//!   with them closed.
//! - `[stunts]`: what it puts on before a big stunt (the helicopter
//!   backpack, the cannon, the zip line, the balloon, the rope), such as a
//!   helmet. Each thing it wears sits on one of its parts and moves with
//!   it. It wears it until the stunt is over and it is on its feet again.
//!
//! Versions of AlwaysBot from before this file never read it and load the
//! pack as before. Like moves, everything in it is plain numbers and names
//! with fixed limits.

use serde::{Deserialize, Serialize};

use crate::moves::{in_range, Pose};
use crate::props::{self, Fit, Layer, Prop, PropSpec, PropsFile};

/// The file beside `character.toml` that holds a pack's habits.
pub const HABITS: &str = "habits.toml";

/// How long putting things on may take, in seconds: the stunt waits.
const SHORTEST: f64 = 0.3;
const LONGEST: f64 = 3.0;
/// At most this many things to wear.
const MAX_WORN: usize = 4;

/// A pack's `habits.toml`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HabitsFile {
    #[serde(default)]
    pub open_eyes: bool,
    #[serde(default)]
    pub stunts: Option<StuntKit>,
}

/// What it wears through big stunts.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StuntKit {
    /// How long putting it on takes; the stunt starts after that.
    pub seconds: f64,
    /// Parts that are out of sight meanwhile, such as the same helmet
    /// carried in a hand.
    #[serde(default)]
    pub hide: Vec<String>,
    /// The things it wears, as `[[stunts.wear]]`.
    pub wear: Vec<Worn>,
    /// Putting it on: poses as in `moves.toml`, where `parts` may name the
    /// things it wears too. They end at rest, with everything in place.
    /// Taking it off plays them backward.
    #[serde(default)]
    pub poses: Vec<Pose>,
}

/// One thing it wears.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Worn {
    pub name: String,
    pub image: String,
    /// The part it sits on, in front of that part's picture and face.
    pub part: String,
    /// Where it is when worn, in that part's box.
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// What it turns and stretches about, in its own box; its middle
    /// unless given.
    #[serde(default)]
    pub pivot: Option<[f64; 2]>,
}

/// What the page needs.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct HabitsSpec {
    pub open_eyes: bool,
    pub stunts: Option<StuntKitSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StuntKitSpec {
    pub seconds: f64,
    pub hide: Vec<String>,
    pub wear: Vec<WornSpec>,
    pub poses: Vec<Pose>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WornSpec {
    pub part: String,
    #[serde(flatten)]
    pub prop: PropSpec,
}

impl Worn {
    fn prop(&self) -> Prop {
        Prop {
            name: self.name.clone(),
            image: self.image.clone(),
            parent: None,
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
            pivot: self.pivot,
            layer: Layer::Front,
            flip: false,
        }
    }
}

impl HabitsFile {
    fn worn(&self) -> &[Worn] {
        self.stunts.as_ref().map_or(&[], |kit| &kit.wear)
    }

    /// The pictures of what it wears.
    pub fn pictures(&self) -> Vec<&str> {
        self.worn().iter().map(|worn| worn.image.as_str()).collect()
    }

    /// How long a big stunt waits while it puts its things on.
    pub fn kit_seconds(&self) -> f64 {
        self.stunts.as_ref().map_or(0.0, |kit| kit.seconds)
    }

    /// What the page needs; `picture` gives a picture as a data: URL.
    pub fn spec(&self, picture: impl Fn(&str) -> Option<String>) -> HabitsSpec {
        HabitsSpec {
            open_eyes: self.open_eyes,
            stunts: self.stunts.as_ref().map(|kit| {
                let props = PropsFile {
                    props: kit.wear.iter().map(Worn::prop).collect(),
                    scenes: Vec::new(),
                }
                .spec(picture)
                .props;
                let part_of = |name: &str| {
                    let worn = kit.wear.iter().find(|worn| worn.name == name);
                    worn.map(|worn| worn.part.clone()).unwrap_or_default()
                };
                StuntKitSpec {
                    seconds: kit.seconds,
                    hide: kit.hide.clone(),
                    wear: props
                        .into_iter()
                        .map(|prop| WornSpec {
                            part: part_of(&prop.name),
                            prop,
                        })
                        .collect(),
                    poses: kit.poses.clone(),
                }
            }),
        }
    }
}

/// Checks a `habits.toml` against the pack; `taken` are the names of its
/// props elsewhere.
pub fn check_file(file: &HabitsFile, fit: &Fit, taken: &[&str], problems: &mut Vec<String>) {
    let Some(kit) = &file.stunts else { return };
    let mut found = Vec::new();
    if !in_range(kit.seconds, SHORTEST, LONGEST) {
        found.push(format!(
            "stunts: seconds must be between {SHORTEST} and {LONGEST}"
        ));
    }
    if kit.wear.is_empty() || kit.wear.len() > MAX_WORN {
        found.push(format!("stunts: wear 1 to {MAX_WORN} things"));
    }
    let mut names: Vec<&str> = Vec::new();
    for worn in &kit.wear {
        props::check_prop(&worn.prop(), fit, &names, &mut found);
        if taken.contains(&worn.name.as_str()) {
            found.push(format!(
                "\"{}\": a prop of the character has this name",
                worn.name
            ));
        }
        names.push(&worn.name);
    }
    let parts = kit.wear.iter().map(|worn| &worn.part).chain(&kit.hide);
    for part in parts {
        if !fit.parts.contains(&part.as_str()) {
            found.push(format!("stunts: there is no part called \"{part}\""));
        }
    }
    props::check_scene_poses("stunts", &kit.poses, fit, &names, &mut found);
    problems.extend(
        found
            .into_iter()
            .map(|problem| format!("{HABITS}: {problem}")),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRIVER: &str = r#"
open_eyes = true

[stunts]
seconds = 1
hide = ["can"]

[[stunts.wear]]
name = "helmet"
image = "helmet.svg"
part = "head"
x = -2
y = -5
width = 68
height = 64

[[stunts.poses]]
at = 0
parts.helmet = { move = [0, -40] }
"#;

    fn problems(file: &HabitsFile) -> String {
        let mut problems = Vec::new();
        let fit = Fit {
            width: 90.0,
            height: 100.0,
            parts: &["head", "can"],
            moves: &[],
        };
        check_file(file, &fit, &["car"], &mut problems);
        problems.join("\n")
    }

    #[test]
    fn a_good_file_passes_and_reaches_the_page() {
        let file: HabitsFile = toml::from_str(DRIVER).unwrap();
        assert_eq!(problems(&file), "");
        assert_eq!(file.kit_seconds(), 1.0);
        assert_eq!(file.pictures(), ["helmet.svg"]);
        let spec = file.spec(|name| Some(name.to_string()));
        assert!(spec.open_eyes);
        let worn = &spec.stunts.unwrap().wear[0];
        assert_eq!((worn.part.as_str(), worn.prop.x), ("head", -2.0));
    }

    #[test]
    fn limits_and_names_are_checked() {
        let mut file: HabitsFile = toml::from_str(DRIVER).unwrap();
        let kit = file.stunts.as_mut().unwrap();
        kit.seconds = 9.0;
        kit.hide = vec!["hat".into()];
        kit.wear[0].name = "car".into();
        let found = problems(&file);
        for wanted in [
            "habits.toml: stunts: seconds must be",
            "no part called \"hat\"",
            "a prop of the character has this name",
            "helmet",
        ] {
            assert!(found.contains(wanted), "{wanted}: {found}");
        }
    }
}
