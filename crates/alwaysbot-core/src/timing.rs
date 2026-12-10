//! Per-stage timings of one turn, from the end of what the user said to the
//! first spoken word, for finding out where a slow answer loses its time.
//!
//! Off unless `ALWAYSBOT_TIMING=1` is set. Each stage prints one line to
//! the error output, with the time since the turn began:
//!
//! ```text
//! [timing]    0 ms  you stopped talking (silence wait 0.8 s)
//! [timing]  612 ms  speech recognized (612 ms, 41 characters)
//! ```
//!
//! A turn begins when the user stops talking, or when a typed message is
//! sent. Marks are global because there is one turn at a time.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

static START: Mutex<Option<Instant>> = Mutex::new(None);
/// Whether this turn's first sentence and first sound were marked already.
static FIRST_SENTENCE: AtomicBool = AtomicBool::new(false);
static FIRST_SOUND: AtomicBool = AtomicBool::new(false);
/// A turn was begun by its front end and has not reached the brain yet.
static WAITING: AtomicBool = AtomicBool::new(false);

/// Whether timings are printed: `ALWAYSBOT_TIMING` is set to anything but
/// empty or `0`.
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("ALWAYSBOT_TIMING").is_ok_and(|value| !value.is_empty() && value != "0")
    })
}

fn start_at() -> Option<Instant> {
    *START.lock().unwrap_or_else(|e| e.into_inner())
}

/// Begins a turn now and prints `what` as its first line.
pub fn begin(what: &str) {
    if !enabled() {
        return;
    }
    *START.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    FIRST_SENTENCE.store(false, Ordering::SeqCst);
    FIRST_SOUND.store(false, Ordering::SeqCst);
    WAITING.store(true, Ordering::SeqCst);
    print_line(Duration::ZERO, what);
}

/// Where a message reaches the brain side: continues the turn a front end
/// began (a spoken one begins when the user stops talking), or begins one,
/// as for a typed message.
pub fn begin_unless_running(what: &str) {
    if !enabled() {
        return;
    }
    if WAITING.swap(false, Ordering::SeqCst) {
        mark(what);
    } else {
        begin(what);
        WAITING.store(false, Ordering::SeqCst);
    }
}

/// Prints `what` with the time since the turn began.
pub fn mark(what: &str) {
    if !enabled() {
        return;
    }
    if let Some(start) = start_at() {
        print_line(start.elapsed(), what);
    }
}

/// Marks the first complete sentence of the reply, once per turn.
pub fn first_sentence() {
    if enabled() && !FIRST_SENTENCE.swap(true, Ordering::SeqCst) {
        mark("first sentence of the reply ready");
    }
}

/// Marks the moment the voice starts to play, once per turn, with how long
/// that sentence took to turn into sound.
pub fn first_sound(synthesis: Duration) {
    if enabled() && !FIRST_SOUND.swap(true, Ordering::SeqCst) {
        mark(&format!(
            "voice starts playing (speech took {} ms to make)",
            synthesis.as_millis()
        ));
    }
}

fn print_line(at: Duration, what: &str) {
    eprintln!("[timing] {:>6} ms  {what}", at.as_millis());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_by_default_and_marks_do_nothing() {
        // The test environment does not set ALWAYSBOT_TIMING.
        if enabled() {
            return;
        }
        begin("x");
        mark("y");
        first_sentence();
        first_sound(Duration::from_millis(5));
        begin_unless_running("z");
        assert!(start_at().is_none());
    }
}
