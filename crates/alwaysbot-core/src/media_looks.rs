//! How a character enjoys music and films: its own way of moving to a
//! song, what it brings to a film, and whether it can sit through one.
//!
//! Every pack does something already: it sways and taps along between
//! dances, and has a bag of popcorn beside it while a video plays. A pack
//! may say more in an optional `media.toml` beside `character.toml`:
//!
//! - `[music]`: a loop it plays in bouts between dances, with extra parts
//!   (`props`) that show only then.
//! - `[video]`: extra parts that show while it sits and watches, and a loop
//!   it plays now and then, such as reaching for the popcorn.
//! - `restless = true`: the type to wander off during a film.
//! - `popcorn = false`: no popcorn, for one that brings its own snack.
//!
//! The extra parts are `[[props]]` in the format of `props.toml`, but
//! listed here: an AlwaysBot from before this file refuses a prop that no
//! scene shows. Such a version never reads this file and loads the pack as
//! before. Like moves, everything in it is plain numbers and names with
//! fixed limits.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::moves::{in_range, Ease, Pose, Shift};
use crate::props::{self, Fit, Prop, PropSpec, PropsFile};

/// The file beside `character.toml` that holds a pack's music and film looks.
pub const MEDIA: &str = "media.toml";

/// How long one round of a loop may last, in seconds.
const SHORTEST_LOOP: f64 = 0.4;
const LONGEST_LOOP: f64 = 8.0;

/// What [`crate::roam::PetView::media`] and the page call the two.
pub const MUSIC: &str = "music";
pub const VIDEO: &str = "video";

/// A pack's `media.toml`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaFile {
    /// Gets up and wanders about during a film instead of sitting through
    /// most of it.
    #[serde(default)]
    pub restless: bool,
    /// Whether AlwaysBot puts its bag of popcorn beside it for a film. Off
    /// for a pack that brings a snack of its own.
    #[serde(default = "yes")]
    pub popcorn: bool,
    /// Extra parts that show only during music or a film, as `[[props]]`.
    #[serde(default)]
    pub props: Vec<Prop>,
    #[serde(default)]
    pub music: Option<MediaLook>,
    #[serde(default)]
    pub video: Option<MediaLook>,
}

impl Default for MediaFile {
    fn default() -> Self {
        Self {
            restless: false,
            popcorn: true,
            props: Vec::new(),
            music: None,
            video: None,
        }
    }
}

fn yes() -> bool {
    true
}

/// What it does during one of the two.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaLook {
    /// How long one round of the loop takes.
    #[serde(default = "two")]
    pub seconds: f64,
    /// The extra parts that show.
    #[serde(default)]
    pub props: Vec<String>,
    /// The loop: poses as in `moves.toml`, where `parts` may name props
    /// too. Start and end at rest, or give matching poses at 0 and 1.
    #[serde(default)]
    pub poses: Vec<Pose>,
}

fn two() -> f64 {
    2.0
}

/// What the page needs for one of the two.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MediaLookSpec {
    pub seconds: f64,
    pub props: Vec<String>,
    pub poses: Vec<Pose>,
}

/// What the page needs for both.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MediaSpec {
    pub popcorn: bool,
    /// By "music" and "video".
    pub looks: BTreeMap<String, MediaLookSpec>,
}

impl MediaFile {
    fn looks(&self) -> impl Iterator<Item = (&'static str, &MediaLook)> {
        [(MUSIC, &self.music), (VIDEO, &self.video)]
            .into_iter()
            .filter_map(|(name, look)| look.as_ref().map(|look| (name, look)))
    }

    /// The pictures its extra parts show.
    pub fn pictures(&self) -> Vec<&str> {
        self.props.iter().map(|prop| prop.image.as_str()).collect()
    }

    /// Its extra parts, for the page to build with the pack's props.
    pub fn prop_specs(&self, picture: impl Fn(&str) -> Option<String>) -> Vec<PropSpec> {
        PropsFile {
            props: self.props.clone(),
            scenes: Vec::new(),
        }
        .spec(picture)
        .props
    }

    /// What the page needs, given each part's name and role. A pack that
    /// says nothing about music gets a plain sway.
    pub fn spec(&self, parts: &[(&str, &str)]) -> MediaSpec {
        let mut specs: BTreeMap<String, MediaLookSpec> = self
            .looks()
            .map(|(name, look)| {
                (
                    name.to_string(),
                    MediaLookSpec {
                        seconds: look.seconds,
                        props: look.props.clone(),
                        poses: look.poses.clone(),
                    },
                )
            })
            .collect();
        specs
            .entry(MUSIC.to_string())
            .or_insert_with(|| plain_sway(parts));
        MediaSpec {
            popcorn: self.popcorn,
            looks: specs,
        }
    }
}

/// The way of moving to music every pack has: the body sways, the head
/// nods the other way and a foot taps.
fn plain_sway(parts: &[(&str, &str)]) -> MediaLookSpec {
    let with_role = |role: &str| {
        parts
            .iter()
            .find(|(_, r)| *r == role)
            .map(|(name, _)| name.to_string())
    };
    let turn = |turn: f64| Shift {
        turn,
        offset: [0.0, 0.0],
        scale: [1.0, 1.0],
    };
    let (head, leg) = (with_role("head"), with_role("leg"));
    let poses = [(0.25, 2.5, -4.0, 9.0), (0.75, -2.5, 4.0, 0.0)]
        .into_iter()
        .map(|(at, body, nod, tap)| Pose {
            at,
            ease: Ease::default(),
            body: Some(turn(body)),
            parts: [(&head, nod), (&leg, tap)]
                .into_iter()
                .filter_map(|(name, by)| Some((name.clone()?, turn(by))))
                .collect(),
        })
        .collect();
    MediaLookSpec {
        seconds: 1.4,
        props: Vec::new(),
        poses,
    }
}

/// Checks a `media.toml` against the pack; `scene_props` are the names
/// `props.toml` already uses.
pub fn check_file(file: &MediaFile, fit: &Fit, scene_props: &[&str], problems: &mut Vec<String>) {
    let mut found = Vec::new();
    if file.props.len() > props::MAX_PROPS {
        found.push(format!("use at most {} props", props::MAX_PROPS));
    }
    let mut names: Vec<&str> = Vec::new();
    for prop in &file.props {
        props::check_prop(prop, fit, &names, &mut found);
        if scene_props.contains(&prop.name.as_str()) {
            found.push(format!(
                "prop \"{}\": {} has a prop with this name",
                prop.name,
                props::PROPS
            ));
        }
        names.push(&prop.name);
    }
    for (label, look) in file.looks() {
        if !in_range(look.seconds, SHORTEST_LOOP, LONGEST_LOOP) {
            found.push(format!(
                "{label}: seconds must be between {SHORTEST_LOOP} and {LONGEST_LOOP}"
            ));
        }
        for prop in &look.props {
            if !names.contains(&prop.as_str()) {
                found.push(format!(
                    "{label}: there is no prop called \"{prop}\" in this file"
                ));
            }
        }
        if look.poses.is_empty() && look.props.is_empty() {
            found.push(format!("{label}: give it poses, props or both"));
        }
        props::check_scene_poses(label, &look.poses, fit, &names, &mut found);
    }
    for prop in &file.props {
        // A prop comes along with the one it sits in.
        let shown = |name: &str| file.looks().any(|(_, l)| l.props.iter().any(|p| p == name));
        let mut name = Some(prop.name.as_str());
        let mut hops = 0;
        while let Some(current) = name.filter(|n| !shown(n) && hops <= props::MAX_PROPS) {
            name = file
                .props
                .iter()
                .find(|p| p.name == current)
                .and_then(|p| p.parent.as_deref());
            hops += 1;
        }
        if name.is_none() || hops > props::MAX_PROPS {
            found.push(format!(
                "prop \"{}\": neither [music] nor [video] shows it; name it in their props",
                prop.name
            ));
        }
    }
    problems.extend(
        found
            .into_iter()
            .map(|problem| format!("{MEDIA}: {problem}")),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const KITTEN: &str = r#"
restless = true

[[props]]
name = "bowl"
image = "bowl.svg"
x = 60
y = 80
width = 24
height = 20

[music]
seconds = 1.2

[[music.poses]]
at = 0.5
parts.head = { turn = 6 }

[video]
props = ["bowl"]

[[video.poses]]
at = 0.5
parts.bowl = { move = [0, -2] }
"#;

    fn problems(file: &MediaFile) -> String {
        let mut problems = Vec::new();
        let fit = Fit {
            width: 90.0,
            height: 100.0,
            parts: &["head"],
            moves: &[],
        };
        check_file(file, &fit, &["locker"], &mut problems);
        problems.join("\n")
    }

    #[test]
    fn a_good_file_passes() {
        let file: MediaFile = toml::from_str(KITTEN).unwrap();
        assert_eq!(problems(&file), "");
        assert!(file.restless);
        assert!(file.popcorn);
        let spec = file.spec(&[("head", "head")]).looks;
        assert_eq!(spec[VIDEO].props, ["bowl"]);
        assert_eq!(spec[MUSIC].seconds, 1.2);
    }

    #[test]
    fn limits_and_names_are_checked() {
        let mut file: MediaFile = toml::from_str(KITTEN).unwrap();
        file.props[0].name = "locker".into();
        file.music.as_mut().unwrap().seconds = 60.0;
        let found = problems(&file);
        for wanted in [
            "props.toml has a prop with this name",
            "music: seconds must be",
            "video: there is no prop called \"bowl\"",
            "neither [music] nor [video] shows it",
        ] {
            assert!(found.contains(wanted), "{wanted}: {found}");
        }
        assert!(found.starts_with("media.toml: "), "{found}");
        assert!(toml::from_str::<MediaFile>("[game]\nseconds = 1\n").is_err());
    }

    #[test]
    fn a_pack_that_says_nothing_still_sways_to_music() {
        let spec = MediaFile::default()
            .spec(&[("shell", "head"), ("foot", "leg")])
            .looks;
        assert!(spec[MUSIC].poses[0].parts.contains_key("shell"));
        assert!(spec[MUSIC].poses[0].parts.contains_key("foot"));
        assert!(!spec.contains_key(VIDEO), "AlwaysBot brings the popcorn");
    }
}
