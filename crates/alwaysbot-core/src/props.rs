//! Props: pictures a character brings into the scene for a moment, and the
//! short scenes it plays with them. A locker it climbs into to sleep, a tent
//! it zips shut, a ball it bats about while nobody uses the computer.
//!
//! A pack lists its props and scenes in an optional `props.toml` beside
//! `character.toml`. A prop is placed in the pet's box like a part, may
//! reach a little way past it, and is drawn in front of the character or
//! behind it. It shows only while one of its scenes plays. A scene is a
//! list of poses in the format of `moves.toml`, where a pose may also turn,
//! shift and stretch the props, and says when it plays:
//!
//! - `idle`: now and then by itself, while nobody uses the computer and
//!   nothing plays, and whenever the user asks for it by name, like a move.
//!   The props come in, the character plays with them, and they go again.
//! - `sleep`: when the pet goes to sleep. The poses play once and the last
//!   one holds while it sleeps, with an optional loop for some of its
//!   parts and props (eyes blinking in the dark); when it wakes, the poses
//!   play backward and the props go.
//!
//! The file is separate so that versions of AlwaysBot from before props,
//! which never read it, load such a pack as before, just without its
//! scenes. Like moves, everything in it is plain numbers and names with
//! fixed limits, and its pictures are checked like the pack's own.

use serde::{Deserialize, Serialize};

use crate::character::picture_name_ok;
use crate::mood::Trick;
use crate::moves::{self, check_poses, check_shift, in_range, Pose, Signature, PART_TURN};

/// The file beside `character.toml` that holds a pack's props and scenes.
pub const PROPS: &str = "props.toml";

/// At most this many props and scenes in a pack.
pub const MAX_PROPS: usize = 8;
pub const MAX_SCENES: usize = 6;
/// How far past the pet's box a prop may reach, in pixels, at the sides and
/// above it. The pet's window has about this much room around the pet; a
/// prop stands on the same ground as the pet, so it reaches only a little
/// below.
const SIDE_ROOM: f64 = 100.0;
const ROOM_ABOVE: f64 = 120.0;
const ROOM_BELOW: f64 = 10.0;
/// The largest a prop may be.
const LARGEST_PROP: f64 = 240.0;
const SMALLEST_PROP: f64 = 2.0;
/// How far a prop may shift in a scene, either way: far enough to slide in
/// from the side of the pet's window.
const PROP_SHIFT: f64 = 160.0;
/// How long a scene may take, in seconds: an idle scene from start to end,
/// a sleep scene to settle in or come out.
const SHORTEST: f64 = 0.3;
const LONGEST: f64 = 10.0;
/// How long one round of a sleep scene's loop may take.
const SHORTEST_LOOP: f64 = 0.5;
const LONGEST_LOOP: f64 = 12.0;

/// A pack's `props.toml`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropsFile {
    /// The pictures it brings in, as `[[props]]`.
    #[serde(default)]
    pub props: Vec<Prop>,
    /// What it does with them, as `[[scenes]]`.
    #[serde(default)]
    pub scenes: Vec<Scene>,
}

/// One prop: a picture placed in the pet's box.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prop {
    /// What scenes call it: lowercase letters, digits and dashes, and not
    /// the name of one of the pack's parts.
    pub name: String,
    /// Its picture, in the pack's folder.
    pub image: String,
    /// Another prop it sits in and moves with, named before it.
    #[serde(default)]
    pub parent: Option<String>,
    /// Where it is when at rest, in the pet's box (in its parent's, for a
    /// prop with one). It may reach past the box a little.
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// What it turns and stretches about, in its own box; its middle
    /// unless given.
    #[serde(default)]
    pub pivot: Option<[f64; 2]>,
    /// In front of the character or behind it.
    #[serde(default)]
    pub layer: Layer,
    /// Mirrored left to right.
    #[serde(default)]
    pub flip: bool,
}

/// Which side of the character a prop is drawn on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Layer {
    #[default]
    Front,
    Back,
}

/// When a scene plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum When {
    /// Now and then while nobody uses the computer, or when asked.
    Idle,
    /// When the pet goes to sleep, held until it wakes.
    Sleep,
}

/// One scene.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    /// What it is called; the user can ask for an idle scene by it, like a
    /// move.
    pub name: String,
    pub when: When,
    /// How long it takes: an idle scene all of it, a sleep scene to settle
    /// in.
    pub seconds: f64,
    /// The props that show while it plays.
    pub props: Vec<String>,
    /// The poses, as in `moves.toml`; `parts` may name props too. Before
    /// the first pose and after the last everything is at rest. A sleep
    /// scene must end with a pose at 1, which it holds while asleep.
    pub poses: Vec<Pose>,
    /// A sleep scene only: how long coming out takes, the poses played
    /// backward. As long as settling in unless given.
    #[serde(default)]
    pub wake_seconds: Option<f64>,
    /// A sleep scene only: a loop played while asleep, such as eyes
    /// blinking. It takes over the parts and props it names from the held
    /// pose, so give them their held shift where they should keep it.
    #[serde(default)]
    pub sleeping: Option<Sleeping>,
}

/// The loop a sleep scene plays while the pet sleeps.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sleeping {
    pub seconds: f64,
    pub poses: Vec<Pose>,
}

/// What the page needs for one prop.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PropSpec {
    pub name: String,
    /// The picture as a data: URL.
    pub image: String,
    pub parent: Option<String>,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub pivot: [f64; 2],
    pub layer: Layer,
    pub flip: bool,
}

/// What the page needs for one scene.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SceneSpec {
    pub name: String,
    pub when: When,
    pub seconds: f64,
    pub props: Vec<String>,
    pub poses: Vec<Pose>,
    pub wake_seconds: f64,
    pub sleeping: Option<SleepingSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SleepingSpec {
    pub seconds: f64,
    pub poses: Vec<Pose>,
}

/// What the page needs for a pack's props.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PropsSpec {
    pub props: Vec<PropSpec>,
    pub scenes: Vec<SceneSpec>,
}

impl Scene {
    /// How long coming out of a sleep scene takes.
    pub fn wake_seconds(&self) -> f64 {
        self.wake_seconds.unwrap_or(self.seconds)
    }
}

impl PropsFile {
    /// The pictures the props show, each once.
    pub fn pictures(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.props.iter().map(|p| p.image.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// The scene it plays as it goes to sleep, if it has one.
    pub fn sleep_scene(&self) -> Option<&Scene> {
        self.scenes.iter().find(|scene| scene.when == When::Sleep)
    }

    /// Its idle scenes, as roaming sees moves: they start by themselves
    /// only while the desktop is free, and the user can ask for them.
    pub fn signatures(&self) -> Vec<Signature> {
        self.scenes
            .iter()
            .filter(|scene| scene.when == When::Idle)
            .map(|scene| Signature {
                name: scene.name.clone(),
                seconds: scene.seconds,
                idle: true,
                moods: Vec::new(),
                props: true,
            })
            .collect()
    }

    /// What the page needs, given a picture's data: URL by file name.
    pub fn spec(&self, picture: impl Fn(&str) -> Option<String>) -> PropsSpec {
        PropsSpec {
            props: self
                .props
                .iter()
                .filter_map(|prop| {
                    Some(PropSpec {
                        name: prop.name.clone(),
                        image: picture(&prop.image)?,
                        parent: prop.parent.clone(),
                        x: prop.x,
                        y: prop.y,
                        width: prop.width,
                        height: prop.height,
                        pivot: prop.pivot.unwrap_or([prop.width / 2.0, prop.height / 2.0]),
                        layer: prop.layer,
                        flip: prop.flip,
                    })
                })
                .collect(),
            scenes: self
                .scenes
                .iter()
                .map(|scene| SceneSpec {
                    name: scene.name.clone(),
                    when: scene.when,
                    seconds: scene.seconds,
                    props: scene.props.clone(),
                    poses: scene.poses.clone(),
                    wake_seconds: scene.wake_seconds(),
                    sleeping: scene.sleeping.as_ref().map(|loop_| SleepingSpec {
                        seconds: loop_.seconds,
                        poses: loop_.poses.clone(),
                    }),
                })
                .collect(),
        }
    }
}

/// The pack a `props.toml` is checked against.
pub struct Fit<'a> {
    /// The pet's size.
    pub width: f64,
    pub height: f64,
    /// Its parts' names.
    pub parts: &'a [&'a str],
    /// The names of its own moves, which scenes must not take.
    pub moves: &'a [&'a str],
}

/// Checks a `props.toml` against the pack, adding a line to `problems` for
/// each thing wrong. Pictures are checked with the pack's own.
pub fn check_file(file: &PropsFile, fit: &Fit, problems: &mut Vec<String>) {
    let mut found = Vec::new();
    if file.props.len() > MAX_PROPS {
        found.push(format!("use at most {MAX_PROPS} props"));
    }
    if file.scenes.len() > MAX_SCENES {
        found.push(format!("use at most {MAX_SCENES} scenes"));
    }
    if !file.props.is_empty() && file.scenes.is_empty() {
        found.push("props show only in scenes; add a [[scenes]] that uses them".into());
    }
    let mut names: Vec<&str> = Vec::new();
    for prop in &file.props {
        check_prop(prop, fit, &names, &mut found);
        names.push(&prop.name);
    }
    let sleepers = file
        .scenes
        .iter()
        .filter(|scene| scene.when == When::Sleep)
        .count();
    if sleepers > 1 {
        found.push("give it at most one sleep scene".into());
    }
    let mut scenes: Vec<&str> = Vec::new();
    for scene in &file.scenes {
        check_scene(scene, fit, &names, &scenes, &mut found);
        scenes.push(&scene.name);
    }
    // A prop shows when a scene names it or a prop it sits in.
    let shown = |prop: &Prop| {
        let mut name = Some(prop.name.as_str());
        let mut hops = 0;
        while let Some(current) = name {
            if file
                .scenes
                .iter()
                .any(|scene| scene.props.iter().any(|p| p == current))
            {
                return true;
            }
            name = file
                .props
                .iter()
                .find(|p| p.name == current)
                .and_then(|p| p.parent.as_deref());
            hops += 1;
            if hops > MAX_PROPS {
                break;
            }
        }
        false
    };
    for prop in &file.props {
        if !shown(prop) {
            found.push(format!(
                "prop \"{}\": no scene shows it; name it in a scene's props",
                prop.name
            ));
        }
    }
    problems.extend(
        found
            .into_iter()
            .map(|problem| format!("{PROPS}: {problem}")),
    );
}

pub(crate) fn check_prop(prop: &Prop, fit: &Fit, earlier: &[&str], found: &mut Vec<String>) {
    let label = format!("prop \"{}\"", prop.name);
    if !moves::name_ok(&prop.name) {
        found.push(format!(
            "{label}: a name is 1 to 24 lowercase letters, digits or dashes, starting with a letter"
        ));
    }
    if fit.parts.contains(&prop.name.as_str()) {
        found.push(format!("{label}: a part of the character has this name"));
    }
    if earlier.contains(&prop.name.as_str()) {
        found.push(format!("{label}: two props have this name"));
    }
    if !picture_name_ok(&prop.image) {
        found.push(format!(
            "{label}: image must be a file name like locker.svg (lowercase, .svg, .png or .webp)"
        ));
    }
    for (value, what) in [(prop.width, "width"), (prop.height, "height")] {
        if !in_range(value, SMALLEST_PROP, LARGEST_PROP) {
            found.push(format!(
                "{label}: {what} must be between {SMALLEST_PROP} and {LARGEST_PROP}"
            ));
        }
    }
    match &prop.parent {
        Some(parent) if !earlier.contains(&parent.as_str()) => found.push(format!(
            "{label}: parent \"{parent}\" must be a prop named before it"
        )),
        Some(_) => {
            // Inside another prop: it may sit anywhere in or near it.
            for (value, what) in [(prop.x, "x"), (prop.y, "y")] {
                if !in_range(value, -LARGEST_PROP, LARGEST_PROP) {
                    found.push(format!(
                        "{label}: {what} must be between -{LARGEST_PROP} and {LARGEST_PROP}"
                    ));
                }
            }
        }
        None => {
            let fits_across = in_range(prop.x, -SIDE_ROOM, fit.width + SIDE_ROOM)
                && in_range(prop.x + prop.width, -SIDE_ROOM, fit.width + SIDE_ROOM);
            let fits_down = in_range(prop.y, -ROOM_ABOVE, fit.height + ROOM_BELOW)
                && in_range(prop.y + prop.height, -ROOM_ABOVE, fit.height + ROOM_BELOW);
            if !fits_across {
                found.push(format!(
                    "{label}: keep it within {SIDE_ROOM} pixels of the pet's sides (x from -{SIDE_ROOM} to {})",
                    fit.width + SIDE_ROOM
                ));
            }
            if !fits_down {
                found.push(format!(
                    "{label}: keep it between {ROOM_ABOVE} pixels above the pet and {ROOM_BELOW} below its feet (y from -{ROOM_ABOVE} to {})",
                    fit.height + ROOM_BELOW
                ));
            }
        }
    }
    if let Some([x, y]) = prop.pivot {
        if !in_range(x, 0.0, prop.width) || !in_range(y, 0.0, prop.height) {
            found.push(format!("{label}: the pivot must be inside the prop"));
        }
    }
}

fn check_scene(
    scene: &Scene,
    fit: &Fit,
    props: &[&str],
    earlier: &[&str],
    found: &mut Vec<String>,
) {
    let label = format!("scene \"{}\"", scene.name);
    if !moves::name_ok(&scene.name) {
        found.push(format!(
            "{label}: a name is 1 to 24 lowercase letters, digits or dashes, starting with a letter"
        ));
    }
    if scene.name.parse::<Trick>().is_ok() || scene.name == "move" {
        found.push(format!(
            "{label}: that name belongs to one of AlwaysBot's own tricks; pick another"
        ));
    }
    if fit.moves.contains(&scene.name.as_str()) {
        found.push(format!("{label}: one of its moves has this name"));
    }
    if earlier.contains(&scene.name.as_str()) {
        found.push(format!("{label}: two scenes have this name"));
    }
    if !in_range(scene.seconds, SHORTEST, LONGEST) {
        found.push(format!(
            "{label}: seconds must be between {SHORTEST} and {LONGEST}"
        ));
    }
    if scene.props.is_empty() {
        found.push(format!("{label}: name the props it shows in props"));
    }
    for prop in &scene.props {
        if !props.contains(&prop.as_str()) {
            found.push(format!("{label}: there is no prop called \"{prop}\""));
        }
    }
    if scene.poses.is_empty() {
        found.push(format!("{label}: give it at least one [[scenes.poses]]"));
    }
    check_scene_poses(&label, &scene.poses, fit, props, found);
    match scene.when {
        When::Idle => {
            if scene.wake_seconds.is_some() || scene.sleeping.is_some() {
                found.push(format!(
                    "{label}: wake_seconds and sleeping are for sleep scenes only"
                ));
            }
        }
        When::Sleep => {
            if scene.poses.last().is_some_and(|pose| pose.at < 1.0) {
                found.push(format!(
                    "{label}: a sleep scene ends with a pose at 1, which it holds while asleep"
                ));
            }
            if let Some(wake) = scene.wake_seconds {
                if !in_range(wake, SHORTEST, LONGEST) {
                    found.push(format!(
                        "{label}: wake_seconds must be between {SHORTEST} and {LONGEST}"
                    ));
                }
            }
            if let Some(sleeping) = &scene.sleeping {
                let label = format!("{label}, sleeping");
                if !in_range(sleeping.seconds, SHORTEST_LOOP, LONGEST_LOOP) {
                    found.push(format!(
                        "{label}: seconds must be between {SHORTEST_LOOP} and {LONGEST_LOOP}"
                    ));
                }
                if sleeping.poses.is_empty() {
                    found.push(format!("{label}: give it at least one pose"));
                }
                check_scene_poses(&label, &sleeping.poses, fit, props, found);
            }
        }
    }
}

/// Checks poses that may name the pack's parts and its props: the parts
/// and the body within the limits of moves, the props within their own.
pub(crate) fn check_scene_poses(
    label: &str,
    poses: &[Pose],
    fit: &Fit,
    props: &[&str],
    found: &mut Vec<String>,
) {
    let own: Vec<Pose> = poses
        .iter()
        .map(|pose| {
            let mut pose = pose.clone();
            pose.parts.retain(|name, _| !props.contains(&name.as_str()));
            pose
        })
        .collect();
    check_poses(label, &own, fit.parts, found);
    for (number, pose) in poses.iter().enumerate() {
        for (name, shift) in &pose.parts {
            if props.contains(&name.as_str()) {
                check_shift(
                    &format!("{label}, pose {}, {name}", number + 1),
                    shift,
                    PART_TURN,
                    [(-PROP_SHIFT, PROP_SHIFT), (-PROP_SHIFT, PROP_SHIFT)],
                    found,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCKER: &str = r#"
[[props]]
name = "locker"
image = "locker.svg"
x = -10
y = -30
width = 100
height = 120

[[props]]
name = "door"
parent = "locker"
image = "door.svg"
x = 6
y = 8
width = 88
height = 104
pivot = [0, 52]

[[props]]
name = "ball"
image = "ball.png"
layer = "back"
x = 90
y = 70
width = 20
height = 20

[[scenes]]
name = "locker-nap"
when = "sleep"
seconds = 2.5
wake_seconds = 1.5
props = ["locker", "door"]

[[scenes.poses]]
at = 0
parts.locker = { move = [-140, 0] }
parts.door = { scale = [0.1, 1] }

[[scenes.poses]]
at = 1
body = { scale = [0.6, 0.6] }
parts.head = { turn = 5 }

[scenes.sleeping]
seconds = 4

[[scenes.sleeping.poses]]
at = 0.5
parts.door = { scale = [1, 0.98] }

[[scenes]]
name = "fetch"
when = "idle"
seconds = 3
props = ["ball"]

[[scenes.poses]]
at = 0.5
parts.ball = { move = [-60, -40] }
"#;

    fn fit<'a>(parts: &'a [&'a str], moves: &'a [&'a str]) -> Fit<'a> {
        Fit {
            width: 80.0,
            height: 90.0,
            parts,
            moves,
        }
    }

    fn problems(file: &PropsFile) -> String {
        let mut problems = Vec::new();
        check_file(file, &fit(&["head", "body"], &["wave"]), &mut problems);
        problems.join("\n")
    }

    #[test]
    fn a_locker_and_a_ball_pass() {
        let file: PropsFile = toml::from_str(LOCKER).unwrap();
        assert_eq!(problems(&file), "");
        assert_eq!(file.pictures(), ["ball.png", "door.svg", "locker.svg"]);
        let sleep = file.sleep_scene().unwrap();
        assert_eq!(sleep.name, "locker-nap");
        assert_eq!(sleep.wake_seconds(), 1.5);
        let idle = file.signatures();
        assert_eq!(idle.len(), 1);
        assert_eq!(idle[0].name, "fetch");
        assert!(idle[0].props && idle[0].idle);
        let spec = file.spec(|name| (name != "ball.png").then(|| format!("data:{name}")));
        // A prop whose picture is missing is left out, not drawn empty.
        assert_eq!(spec.props.len(), 2);
        assert_eq!(spec.props[1].pivot, [0.0, 52.0]);
        assert_eq!(spec.props[0].pivot, [50.0, 60.0]);
        assert_eq!(spec.scenes[0].wake_seconds, 1.5);
        assert_eq!(spec.scenes[1].wake_seconds, 3.0);
    }

    #[test]
    fn places_names_and_limits_are_checked() {
        let mut file: PropsFile = toml::from_str(LOCKER).unwrap();
        file.props[0].x = -300.0;
        file.props[1].parent = Some("ball".into());
        file.props[2].name = "head".into();
        file.props[2].image = "../ball.png".into();
        file.scenes[0].poses[1].at = 0.8;
        file.scenes[0].poses[0]
            .parts
            .get_mut("locker")
            .unwrap()
            .offset = [-400.0, 0.0];
        file.scenes[1].name = "wave".into();
        file.scenes[1].props.push("moon".into());
        file.scenes[1].wake_seconds = Some(2.0);
        let found = problems(&file);
        for wanted in [
            "props.toml: prop \"locker\": keep it within 100 pixels",
            "prop \"door\": parent \"ball\" must be a prop named before it",
            "prop \"head\": a part of the character has this name",
            "image must be a file name",
            "ends with a pose at 1",
            "locker: move across must be between -160 and 160",
            "scene \"wave\": one of its moves has this name",
            "no prop called \"moon\"",
            "for sleep scenes only",
        ] {
            assert!(found.contains(wanted), "{wanted}: {found}");
        }
    }

    #[test]
    fn pack_parts_keep_the_limits_of_moves() {
        let mut file: PropsFile = toml::from_str(LOCKER).unwrap();
        let far = file.scenes[0].poses[0].parts["locker"];
        let squeezed = file.scenes[0].poses[0].parts["door"];
        let parts = &mut file.scenes[1].poses[0].parts;
        parts.insert("head".into(), far);
        parts.insert("tail".into(), squeezed);
        let found = problems(&file);
        assert!(
            found.contains("head: move across must be between -60 and 60"),
            "{found}"
        );
        assert!(found.contains("no part called \"tail\""), "{found}");
    }

    #[test]
    fn one_sleep_scene_and_every_prop_shown() {
        let mut file: PropsFile = toml::from_str(LOCKER).unwrap();
        file.scenes[1].when = When::Sleep;
        file.scenes[1].poses[0].at = 1.0;
        file.scenes[1].props = vec!["locker".into()];
        let found = problems(&file);
        assert!(found.contains("at most one sleep scene"), "{found}");
        assert!(
            found.contains("prop \"ball\": no scene shows it"),
            "{found}"
        );
    }

    #[test]
    fn unknown_fields_and_values_are_refused() {
        assert!(toml::from_str::<PropsFile>("[[props]]\nname = \"a\"\nimage = \"a.svg\"\nx = 0\ny = 0\nwidth = 9\nheight = 9\nstyle = \"x\"\n").is_err());
        assert!(toml::from_str::<PropsFile>(
            "[[scenes]]\nname = \"a\"\nwhen = \"always\"\nseconds = 1\nprops = []\nposes = []\n"
        )
        .is_err());
        assert!(toml::from_str::<PropsFile>("[[props]]\nname = \"a\"\nimage = \"a.svg\"\nx = 0\ny = 0\nwidth = 9\nheight = 9\nlayer = \"top\"\n").is_err());
    }
}
