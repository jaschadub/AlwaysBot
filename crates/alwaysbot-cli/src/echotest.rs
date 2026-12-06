//! `alwaysbot echo-test`: plays the bot's voice, listens, and says in
//! numbers how well talking over the bot can work in this room.

use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

use alwaysbot_audio::devices::{Microphone, SpeakerPlayer};
use alwaysbot_audio::talkover::TalkOverDetector;
use alwaysbot_audio::{
    echo_canceller, open_synth, rms, EchoCanceller, EchoStats, EchoTap, Player, SAMPLE_RATE,
};
use alwaysbot_core::Config;
use anyhow::{bail, Context, Result};

use crate::paths::Paths;

/// What the test says while it measures: long enough for the canceller to
/// settle and for the user to talk over it.
const TEST_WORDS: &str = "I am going to count slowly, so you can hear how I sound. \
    One, two, three, four, five, six, seven, eight, nine, ten. \
    That is all, thank you for listening.";

/// A tenth of a second: the step the levels are measured in.
const WINDOW: usize = SAMPLE_RATE as usize / 10;
/// Played sound below this counts as the bot being quiet.
const PLAYING: f32 = 0.003;

/// Everything heard during one round.
#[derive(Debug, Default, Clone)]
pub struct Round {
    pub recorded: Vec<f32>,
    pub played: Vec<f32>,
    pub cleaned: Vec<f32>,
    pub stats: EchoStats,
}

/// Keeps a copy of what goes into and comes out of the canceller.
struct Metered {
    inner: Box<dyn EchoCanceller>,
    round: Arc<Mutex<Round>>,
}

impl EchoCanceller for Metered {
    fn process(&mut self, recorded: &[f32], played: &[f32]) -> Vec<f32> {
        let cleaned = self.inner.process(recorded, played);
        let mut round = self.round.lock().unwrap_or_else(|e| e.into_inner());
        round.recorded.extend_from_slice(recorded);
        round.played.extend_from_slice(played);
        round.cleaned.extend_from_slice(&cleaned);
        round.stats = self.inner.stats();
        cleaned
    }
}

fn levels(samples: &[f32]) -> Vec<f32> {
    samples.chunks(WINDOW).map(rms).collect()
}

/// The value below which `share` of the levels lie.
fn percentile(mut levels: Vec<f32>, share: f32) -> f32 {
    if levels.is_empty() {
        return 0.0;
    }
    levels.sort_by(f32::total_cmp);
    let at = ((levels.len() - 1) as f32 * share).round() as usize;
    levels[at]
}

/// The levels of `of` in the windows where the bot's voice played.
fn while_playing(round: &Round, of: &[f32]) -> Vec<f32> {
    levels(&round.played)
        .into_iter()
        .zip(levels(of))
        .filter(|(played, _)| *played >= PLAYING)
        .map(|(_, level)| level)
        .collect()
}

/// Whether the talk-over detector, set to `level`, stops the bot.
fn stops(round: &Round, level: f32) -> bool {
    let mut detector = TalkOverDetector::new(level);
    round
        .cleaned
        .chunks(SAMPLE_RATE as usize / 100)
        .any(|frame| detector.push(frame).is_some())
}

/// What the two rounds show.
#[derive(Debug, Clone, PartialEq)]
pub struct Findings {
    /// The microphone delivered sound at all.
    pub mic_works: bool,
    /// The speakers' copy for the canceller had sound in it.
    pub tap_works: bool,
    /// The bot's voice at the microphone, before cancelling.
    pub echo: f32,
    /// What is left of it after cancelling (loud end).
    pub echo_left: f32,
    pub reduction_db: f32,
    /// The user's voice after cancelling, while the bot talked.
    pub voice: f32,
    /// What the detector, as configured, does in each round.
    pub stops_by_itself: bool,
    pub stops_for_you: bool,
    /// A `talk_over_level` that separates the two, if one does.
    pub suggested_level: Option<f32>,
}

pub fn analyse(quiet: &Round, talking: &Round, level: f32) -> Findings {
    let loudest = |samples: &[f32]| samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let echo = while_playing(quiet, &quiet.recorded);
    let left = while_playing(quiet, &quiet.cleaned);
    let energy = |levels: &[f32]| levels.iter().map(|l| l * l).sum::<f32>().max(1e-12);
    let reduction_db = 10.0 * (energy(&echo) / energy(&left)).log10();
    let echo_left = percentile(left, 0.95);
    let voice = percentile(while_playing(talking, &talking.cleaned), 0.7);
    let suggested_level = (voice > echo_left * 2.0)
        .then(|| ((voice * echo_left.max(0.002)).sqrt() * 1000.0).round() / 1000.0);
    Findings {
        mic_works: loudest(&quiet.recorded).max(loudest(&talking.recorded)) > 1e-4,
        tap_works: loudest(&quiet.played) > PLAYING,
        echo: percentile(echo, 0.5),
        echo_left,
        reduction_db,
        voice,
        stops_by_itself: stops(quiet, level),
        stops_for_you: stops(talking, level),
        suggested_level,
    }
}

/// The findings in words, with what to do.
pub fn explain(findings: &Findings, level: f32, stats: EchoStats) -> String {
    let mut out = String::new();
    let mut line = |text: String| {
        out.push_str(&text);
        out.push('\n');
    };
    if !findings.mic_works {
        line(
            "The microphone delivered only silence. Check that the right microphone is the \
              default in your sound settings and that it is not muted."
                .to_string(),
        );
        return out;
    }
    if !findings.tap_works {
        line(
            "The bot's voice did not reach the echo canceller, so it cannot take it out. \
              Please report this."
                .to_string(),
        );
        return out;
    }
    line(format!(
        "Bot's voice at the microphone: {:.3}. Left after cancelling: {:.3} ({:.0} dB quieter).",
        findings.echo, findings.echo_left, findings.reduction_db
    ));
    if let Some(delay) = stats.delay_ms {
        line(format!("The echo arrives {delay} ms after it is played."));
    }
    line(format!(
        "Your voice while the bot talked, after cancelling: {:.3}.",
        findings.voice
    ));
    line(format!(
        "With talk_over_level = {level}: {} while you were quiet, {} when you talked.",
        if findings.stops_by_itself {
            "it stopped by itself"
        } else {
            "it kept talking"
        },
        if findings.stops_for_you {
            "it stopped for you"
        } else {
            "it did not stop"
        },
    ));
    match findings.suggested_level {
        _ if findings.stops_for_you && !findings.stops_by_itself => {
            line("That works. Nothing to change.".to_string())
        }
        Some(suggested) => line(format!(
            "Try talk_over_level = {suggested} under [voice] in the configuration."
        )),
        None => line(
            "Your voice and what is left of the echo are too close to tell apart. Turn the \
             speakers down, move the microphone further from them or closer to you, or use a \
             headset."
                .to_string(),
        ),
    }
    out
}

fn play(player: &mut SpeakerPlayer, audio: &alwaysbot_audio::Pcm) -> Result<()> {
    player
        .play(audio, &AtomicBool::new(false))
        .context("could not play the test")
}

fn wait_for_enter(prompt: &str) -> Result<()> {
    use std::io::Write;
    print!("{prompt}");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(())
}

/// Plays the test twice, once with the user quiet and once with the user
/// talking over it, and prints what that shows.
pub fn run(paths: &Paths, config: &Config) -> Result<()> {
    let voice = &config.voice;
    let Some(canceller) = echo_canceller() else {
        bail!("this build has no echo canceller");
    };
    let mut synth = open_synth(paths, config)?;
    let audio = synth
        .synthesise(TEST_WORDS)
        .context("could not make the test sentence")?;

    let tap = EchoTap::new();
    let mut player = SpeakerPlayer::new(voice.output_device.clone())?.with_echo_tap(tap.clone());
    let round = Arc::new(Mutex::new(Round::default()));
    let metered = Metered {
        inner: canceller,
        round: Arc::clone(&round),
    };
    let (frames_tx, frames_rx) = channel();
    let microphone = Microphone::open(
        voice.input_device.as_deref(),
        frames_tx,
        Some((tap, Box::new(metered))),
    )
    .context("could not open the microphone")?;
    std::thread::spawn(move || for _ in frames_rx {});
    for note in microphone.note.iter().chain(player.note.iter()) {
        eprintln!("{note}");
    }

    let take = |round: &Arc<Mutex<Round>>| {
        std::mem::take(&mut *round.lock().unwrap_or_else(|e| e.into_inner()))
    };
    wait_for_enter("First, stay quiet while the bot talks. Press Enter to start... ")?;
    take(&round);
    play(&mut player, &audio)?;
    std::thread::sleep(std::time::Duration::from_millis(300));
    let quiet = take(&round);

    wait_for_enter(
        "Now talk over the bot the whole time, at your normal volume. Press Enter to start... ",
    )?;
    take(&round);
    play(&mut player, &audio)?;
    std::thread::sleep(std::time::Duration::from_millis(300));
    let talking = take(&round);
    drop(microphone);

    let findings = analyse(&quiet, &talking, voice.talk_over_level);
    println!();
    print!(
        "{}",
        explain(&findings, voice.talk_over_level, talking.stats)
    );
    if !voice.echo_cancel {
        println!(
            "Note: echo cancelling is off in your configuration (voice.echo_cancel); this test \
             used it anyway."
        );
    }
    if !voice.talk_over {
        println!("Note: talking over the bot is off in your configuration (voice.talk_over).");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A round of `seconds` where the bot plays at 0.2 and the microphone
    /// hears `heard` before and `left` after cancelling.
    fn round(seconds: usize, heard: f32, left: f32) -> Round {
        let n = seconds * SAMPLE_RATE as usize;
        let wave = |level: f32| -> Vec<f32> {
            (0..n)
                .map(|i| if i % 2 == 0 { level } else { -level })
                .collect()
        };
        Round {
            recorded: wave(heard),
            played: wave(0.2),
            cleaned: wave(left),
            stats: EchoStats::default(),
        }
    }

    #[test]
    fn a_room_where_it_works() {
        let findings = analyse(&round(4, 0.1, 0.004), &round(4, 0.15, 0.05), 0.02);
        assert!(findings.mic_works && findings.tap_works);
        assert!((findings.reduction_db - 28.0).abs() < 0.5);
        assert!(!findings.stops_by_itself);
        assert!(findings.stops_for_you);
        assert!(explain(&findings, 0.02, EchoStats::default()).contains("Nothing to change"));
    }

    #[test]
    fn a_quiet_voice_gets_a_lower_level_suggested() {
        let findings = analyse(&round(4, 0.1, 0.002), &round(4, 0.12, 0.012), 0.04);
        assert!(!findings.stops_for_you);
        let suggested = findings.suggested_level.unwrap();
        assert!((0.004..0.012).contains(&suggested), "{suggested}");
        assert!(explain(&findings, 0.04, EchoStats::default()).contains("talk_over_level = 0.0"));
    }

    #[test]
    fn too_much_echo_left_says_so() {
        let findings = analyse(&round(4, 0.2, 0.05), &round(4, 0.2, 0.06), 0.02);
        assert_eq!(findings.suggested_level, None);
        assert!(explain(&findings, 0.02, EchoStats::default()).contains("headset"));
    }

    #[test]
    fn a_silent_microphone_is_named() {
        let findings = analyse(&round(2, 0.0, 0.0), &round(2, 0.0, 0.0), 0.02);
        assert!(!findings.mic_works);
        assert!(explain(&findings, 0.02, EchoStats::default()).contains("silence"));
    }
}
