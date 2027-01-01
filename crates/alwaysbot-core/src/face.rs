//! The bot's face, drawn with text: two eyes, a mouth and a few extras that
//! change with its mood and move when it does a trick.
//!
//! The drawing is a plain grid of characters, so any front end that can show
//! monospaced text can use it, and every frame can be checked in a test.

use crate::mood::{Mood, Trick};

/// Width of every rendered line, in characters.
pub const WIDTH: usize = 25;
/// Number of rendered lines.
pub const HEIGHT: usize = 9;
/// How many ticks a trick lasts. Front ends tick about ten times a second.
pub const TRICK_TICKS: u32 = 24;

const EYE_WIDTH: usize = 5;
const EYE_HEIGHT: usize = 3;
const LEFT_EYE_X: i32 = 5;
const RIGHT_EYE_X: i32 = 15;
const BROW_Y: i32 = 1;
const EYE_Y: i32 = 2;
const MOUTH_Y: i32 = 6;
/// The bot blinks once per this many ticks.
const BLINK_EVERY: u64 = 43;
const BLINK_TICKS: u64 = 2;

type Eye = [&'static str; EYE_HEIGHT];

const OPEN: Eye = ["▄███▄", "█████", "▀███▀"];
const CLOSED: Eye = ["     ", "▄▄▄▄▄", "     "];
const ARC: Eye = ["     ", "▄▀▀▀▄", "▀   ▀"];
const HALF: Eye = ["     ", "▄▄▄▄▄", "▀███▀"];
const ROUND: Eye = ["▄▀▀▀▄", "█   █", "▀▄▄▄▀"];
const SMALL: Eye = ["     ", " ▄█▄ ", " ▀█▀ "];
const LOOK_LEFT: Eye = ["▄▀▀▀▄", "██  █", "▀▄▄▄▀"];
const LOOK_UP: Eye = ["▄███▄", "█▀▀▀█", "▀▄▄▄▀"];
const LOOK_RIGHT: Eye = ["▄▀▀▀▄", "█  ██", "▀▄▄▄▀"];

/// Everything that decides how the face looks at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pose {
    pub mood: Mood,
    /// A trick in progress, with the number of ticks since it began.
    pub trick: Option<(Trick, u32)>,
    /// Whether the bot is saying something right now.
    pub talking: bool,
    /// A counter the front end advances for blinking and other idle motion.
    pub tick: u64,
}

struct Canvas {
    cells: [[char; WIDTH]; HEIGHT],
}

impl Canvas {
    fn new() -> Self {
        Self {
            cells: [[' '; WIDTH]; HEIGHT],
        }
    }

    /// Writes `text` starting at `x`, `y`. Anything outside the grid is cut
    /// off, and spaces leave what is already there.
    fn stamp(&mut self, x: i32, y: i32, text: &str) {
        let Ok(row) = usize::try_from(y) else { return };
        if row >= HEIGHT {
            return;
        }
        for (i, ch) in text.chars().enumerate() {
            let Ok(col) = usize::try_from(x + i as i32) else {
                continue;
            };
            if col < WIDTH && ch != ' ' {
                self.cells[row][col] = ch;
            }
        }
    }

    /// Writes `text` with its middle on column `center`.
    fn stamp_centred(&mut self, center: i32, y: i32, text: &str) {
        let width = text.chars().count() as i32;
        self.stamp(center - width / 2, y, text);
    }

    fn lines(&self) -> Vec<String> {
        self.cells.iter().map(|row| row.iter().collect()).collect()
    }
}

/// The middle `width` characters of each row of an eye.
fn squeezed(eye: Eye, width: usize) -> [String; EYE_HEIGHT] {
    let skip = (EYE_WIDTH - width.min(EYE_WIDTH)) / 2;
    eye.map(|row| row.chars().skip(skip).take(width).collect())
}

fn eyes_for(mood: Mood, tick: u64) -> (Eye, Eye) {
    match mood {
        Mood::Neutral | Mood::Angry | Mood::Excited => (OPEN, OPEN),
        Mood::Listening | Mood::Surprised => (ROUND, ROUND),
        Mood::Thinking => {
            let eye = [LOOK_LEFT, LOOK_UP, LOOK_RIGHT, LOOK_UP][(tick / 6 % 4) as usize];
            (eye, eye)
        }
        Mood::Happy => (ARC, ARC),
        Mood::Sad | Mood::Sleepy => (HALF, HALF),
        Mood::Confused => (OPEN, SMALL),
        Mood::Asleep => (CLOSED, CLOSED),
    }
}

fn mouth_for(mood: Mood, tick: u64) -> &'static str {
    match mood {
        Mood::Neutral | Mood::Sleepy => "───",
        Mood::Listening => "·",
        Mood::Thinking => ["·  ", "·· ", "···", " ··", "  ·"][(tick / 3 % 5) as usize],
        Mood::Happy => "╰───╯",
        Mood::Excited => "╰▀▀▀╯",
        Mood::Sad => "╭───╮",
        Mood::Angry => "▄▄▄",
        Mood::Surprised => "█",
        Mood::Confused => "─╮_",
        Mood::Asleep => "‿",
    }
}

/// Whether the eyes are shut for a blink on this tick. Moods whose eyes are
/// already closed or squinting do not blink.
fn blinking(mood: Mood, tick: u64) -> bool {
    let blinks = !matches!(mood, Mood::Asleep | Mood::Happy | Mood::Thinking);
    blinks && tick % BLINK_EVERY < BLINK_TICKS
}

/// Where the face sits and how wide its eyes are during a trick.
struct Motion {
    dx: i32,
    dy: i32,
    eye_width: usize,
    wink: bool,
}

fn motion(trick: Option<(Trick, u32)>, mood: Mood, tick: u64) -> Motion {
    let mut motion = Motion {
        dx: 0,
        dy: 0,
        eye_width: EYE_WIDTH,
        wink: false,
    };
    let Some((trick, at)) = trick.filter(|(_, at)| *at < TRICK_TICKS) else {
        // Excitement shows as a little hop even without a trick.
        if mood == Mood::Excited && (tick / 2).is_multiple_of(2) {
            motion.dy = -1;
        }
        return motion;
    };
    match trick {
        Trick::Spin => {
            motion.eye_width = [5, 3, 1, 3][(at / 2 % 4) as usize];
        }
        // Where there is no pet: the face sways and its eyes go round.
        Trick::Dizzy => {
            motion.dx = [-1, 0, 1, 0][(at / 2 % 4) as usize];
            motion.eye_width = [5, 3, 1, 3][(at / 3 % 4) as usize];
        }
        // Up close to the glass: a nod for each bonk.
        Trick::Knock => {
            motion.dy = if at % 6 < 2 { 1 } else { 0 };
        }
        Trick::Wiggle => {
            motion.dx = [0, 2, 0, -2][(at / 2 % 4) as usize];
        }
        Trick::Wink => {
            motion.wink = (4..TRICK_TICKS - 4).contains(&at);
        }
        Trick::Dance => {
            motion.dx = [-2, 0, 2, 0][(at / 3 % 4) as usize];
            motion.dy = [0, -1, 0, -1][(at / 3 % 4) as usize];
        }
        // Where there is no pet to swing, a bounce.
        Trick::Bounce
        | Trick::Swing
        | Trick::Sweat
        | Trick::Stairs
        | Trick::Cannon
        | Trick::Zipline
        | Trick::Balloon
        | Trick::Shower
        | Trick::Copter
        | Trick::Grapple
        | Trick::Visit => {
            motion.dy = [0, -1, 0, 1][(at / 2 % 4) as usize];
        }
    }
    motion
}

/// Draws the face as [`HEIGHT`] lines of exactly [`WIDTH`] characters.
pub fn render(pose: &Pose) -> Vec<String> {
    let Pose {
        mood,
        trick,
        talking,
        tick,
    } = *pose;
    let mut canvas = Canvas::new();
    let motion = motion(trick, mood, tick);
    let (dx, dy) = (motion.dx, motion.dy);
    let center = WIDTH as i32 / 2 + dx;

    let (mut left, mut right) = eyes_for(mood, tick);
    if blinking(mood, tick) {
        (left, right) = (CLOSED, CLOSED);
    }
    if motion.wink {
        right = CLOSED;
    }
    let inset = ((EYE_WIDTH - motion.eye_width) / 2) as i32;
    for (eye, x) in [(left, LEFT_EYE_X), (right, RIGHT_EYE_X)] {
        for (row, text) in squeezed(eye, motion.eye_width).iter().enumerate() {
            canvas.stamp(x + dx + inset, EYE_Y + dy + row as i32, text);
        }
    }

    match mood {
        Mood::Angry => {
            canvas.stamp(LEFT_EYE_X + dx, BROW_Y + dy, "▀▄▄");
            canvas.stamp(RIGHT_EYE_X + dx + 2, BROW_Y + dy, "▄▄▀");
        }
        Mood::Sad => {
            canvas.stamp(LEFT_EYE_X + dx, BROW_Y + dy + 1, "▄▄▀");
            canvas.stamp(RIGHT_EYE_X + dx + 2, BROW_Y + dy + 1, "▀▄▄");
        }
        Mood::Confused => {
            canvas.stamp(RIGHT_EYE_X + dx + 5, BROW_Y + dy, "?");
        }
        Mood::Surprised => {
            canvas.stamp_centred(center, 0, "!");
        }
        Mood::Listening => {
            // Sound waves at both sides, pulsing outwards.
            let (near, far) = if tick / 4 % 2 == 0 {
                (")", " ")
            } else {
                (")", ")")
            };
            canvas.stamp(RIGHT_EYE_X + 6, EYE_Y + 1, near);
            canvas.stamp(RIGHT_EYE_X + 8, EYE_Y + 1, far);
            canvas.stamp(LEFT_EYE_X - 2, EYE_Y + 1, &near.replace(')', "("));
            canvas.stamp(LEFT_EYE_X - 4, EYE_Y + 1, &far.replace(')', "("));
        }
        Mood::Asleep => {
            let snore = ["z", "z Z", "z Z Z", "  Z Z"][(tick / 8 % 4) as usize];
            canvas.stamp(RIGHT_EYE_X + 3, 0, snore);
        }
        _ => {}
    }

    let mouth = if talking && tick / 2 % 2 == 0 {
        "▄▄▄"
    } else if talking {
        "▀▀▀"
    } else {
        mouth_for(mood, tick)
    };
    canvas.stamp_centred(center, MOUTH_Y + dy, mouth);

    canvas.lines()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_MOODS: [Mood; 11] = [
        Mood::Neutral,
        Mood::Listening,
        Mood::Thinking,
        Mood::Happy,
        Mood::Excited,
        Mood::Sad,
        Mood::Angry,
        Mood::Surprised,
        Mood::Confused,
        Mood::Sleepy,
        Mood::Asleep,
    ];

    fn pose(mood: Mood, tick: u64) -> Pose {
        Pose {
            mood,
            tick,
            ..Pose::default()
        }
    }

    #[test]
    fn every_frame_has_the_same_size() {
        for mood in ALL_MOODS {
            for trick in Trick::ALL.map(Some).into_iter().chain([None]) {
                for tick in 0..100 {
                    let lines = render(&Pose {
                        mood,
                        trick: trick.map(|t| (t, tick as u32 % TRICK_TICKS)),
                        talking: tick % 3 == 0,
                        tick,
                    });
                    assert_eq!(lines.len(), HEIGHT);
                    for line in &lines {
                        assert_eq!(line.chars().count(), WIDTH, "{mood} {trick:?} {tick}");
                    }
                }
            }
        }
    }

    #[test]
    fn every_mood_looks_different() {
        // Tick 10 is between blinks, so the eyes are open where they can be.
        let frames: Vec<_> = ALL_MOODS.iter().map(|m| render(&pose(*m, 10))).collect();
        for (i, a) in frames.iter().enumerate() {
            for (j, b) in frames.iter().enumerate().skip(i + 1) {
                assert_ne!(a, b, "{} and {}", ALL_MOODS[i], ALL_MOODS[j]);
            }
        }
    }

    #[test]
    fn blinks_now_and_then() {
        let open = render(&pose(Mood::Neutral, 10));
        let shut = render(&pose(Mood::Neutral, 0));
        assert_ne!(open, shut);
        assert_eq!(shut, render(&pose(Mood::Neutral, BLINK_EVERY)));
    }

    #[test]
    fn every_trick_moves_the_face() {
        let still = render(&pose(Mood::Neutral, 10));
        for trick in Trick::ALL {
            let moved = (0..TRICK_TICKS).any(|at| {
                render(&Pose {
                    trick: Some((trick, at)),
                    ..pose(Mood::Neutral, 10)
                }) != still
            });
            assert!(moved, "{trick} never changes the face");
        }
    }

    #[test]
    fn a_finished_trick_leaves_the_face_alone() {
        let still = render(&pose(Mood::Happy, 10));
        let after = render(&Pose {
            trick: Some((Trick::Spin, TRICK_TICKS)),
            ..pose(Mood::Happy, 10)
        });
        assert_eq!(still, after);
    }

    #[test]
    fn talking_moves_the_mouth() {
        let quiet = render(&pose(Mood::Neutral, 10));
        let talking = render(&Pose {
            talking: true,
            ..pose(Mood::Neutral, 10)
        });
        assert_ne!(quiet, talking);
    }
}
