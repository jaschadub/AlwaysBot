//! Prints every mood of the face, for a quick look in a terminal.

use alwaysbot_core::face::{render, Pose};
use alwaysbot_core::Mood;

fn main() {
    let moods =
        Mood::REPLY_MOODS
            .into_iter()
            .chain([Mood::Listening, Mood::Thinking, Mood::Asleep]);
    for mood in moods {
        println!("{mood}");
        let pose = Pose {
            mood,
            tick: 10,
            ..Pose::default()
        };
        for line in render(&pose) {
            println!("  {line}");
        }
    }
}
