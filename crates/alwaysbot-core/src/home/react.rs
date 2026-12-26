//! What the pet notices about the house, from one look at a device to the
//! next: a cold room, the doorbell, the laundry being done. Only pure
//! rules; the desktop app does the looking.

use super::State;

/// A room has to warm up this much past the mark before the shivering
/// stops, so it does not flicker around it.
const WARMER: f64 = 0.5;

/// Whether the room is cold.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cold {
    shivering: bool,
}

impl Cold {
    /// Takes in a look; `None` when the thermometer could not be read, which
    /// ends the shivering.
    pub fn feed(&mut self, degrees: Option<f64>, below: f64) -> bool {
        self.shivering = match degrees {
            None => false,
            Some(t) if t < below => true,
            Some(t) => self.shivering && t < below + WARMER,
        };
        self.shivering
    }
}

/// The doorbell, seen by its state changing. An event entity's state is the
/// time of the last ring; a sensor or button goes on for a moment, which
/// may be over before the next look, so the time of the change counts too.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bell {
    last: Option<(String, String)>,
}

impl Bell {
    /// Whether it rang since the last look. A look that failed or a bell
    /// out of reach starts over, so coming back is never taken for a ring.
    pub fn feed(&mut self, look: Option<&State>) -> bool {
        let Some(now) = look.filter(|s| s.state != "unavailable" && !s.state.is_empty()) else {
            self.last = None;
            return false;
        };
        let before = self.last.replace((now.state.clone(), now.changed.clone()));
        let Some((state, changed)) = before else {
            return false;
        };
        let moved = changed != now.changed;
        match now.id.split('.').next().unwrap_or_default() {
            "event" => state != now.state && now.state != "unknown",
            _ if now.state == "on" => state != "on" || moved,
            // On and off again between two looks.
            _ => state == "off" && now.state == "off" && moved,
        }
    }
}

/// A plug's power above this means the machine runs.
const RUNNING_WATTS: f64 = 10.0;
/// And below this that it stands still.
const IDLE_WATTS: f64 = 5.0;
/// How long, in seconds, a machine on a power plug has to run before it
/// counts, and to stand still before it is done: a washer pauses to soak.
const RAN_FOR: f64 = 180.0;
const STILL_FOR: f64 = 180.0;

const RUNNING: &[&str] = &[
    "on", "run", "running", "washing", "wash", "drying", "rinse", "rinsing", "spin", "spinning",
    "in_use", "active", "cooling",
];
const DONE: &[&str] = &[
    "off",
    "end",
    "ended",
    "finish",
    "finished",
    "complete",
    "completed",
    "done",
    "idle",
    "ready",
    "standby",
    "power_off",
    "stop",
    "stopped",
    "not_running",
];

/// The washer or dryer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Laundry {
    running: bool,
    ran: f64,
    still: f64,
}

impl Laundry {
    /// Takes in a look, `seconds` after the one before, and says whether
    /// the laundry just got done. States it does not know, and looks that
    /// failed, change nothing.
    pub fn feed(&mut self, look: Option<&State>, seconds: f64) -> bool {
        let Some(state) = look.filter(|s| s.known()) else {
            return false;
        };
        if let Ok(watts) = state.state.parse::<f64>() {
            let watts = if state.unit.eq_ignore_ascii_case("kw") {
                watts * 1000.0
            } else {
                watts
            };
            return self.power(watts, seconds.clamp(0.0, 600.0));
        }
        let word = state.state.to_lowercase().replace([' ', '-'], "_");
        if RUNNING.contains(&word.as_str()) {
            self.running = true;
        } else if DONE.contains(&word.as_str()) {
            return std::mem::take(&mut self.running);
        }
        false
    }

    fn power(&mut self, watts: f64, seconds: f64) -> bool {
        if watts > RUNNING_WATTS {
            self.ran += seconds;
            self.still = 0.0;
            self.running |= self.ran >= RAN_FOR;
        } else if watts < IDLE_WATTS {
            self.still += seconds;
            if self.still >= STILL_FOR {
                self.ran = 0.0;
                return std::mem::take(&mut self.running);
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(id: &str, state: &str, changed: &str) -> State {
        State {
            id: id.into(),
            state: state.into(),
            changed: changed.into(),
            ..State::default()
        }
    }

    #[test]
    fn it_shivers_below_the_mark_and_stops_once_clearly_warmer() {
        let mut cold = Cold::default();
        assert!(!cold.feed(Some(63.0), 62.0));
        assert!(cold.feed(Some(61.9), 62.0));
        assert!(cold.feed(Some(62.3), 62.0));
        assert!(!cold.feed(Some(62.5), 62.0));
        assert!(!cold.feed(Some(62.3), 62.0));
        cold.feed(Some(50.0), 62.0);
        assert!(!cold.feed(None, 62.0), "an unread thermometer is not cold");
    }

    #[test]
    fn the_bell_rings_once_a_press_and_never_on_start() {
        let mut bell = Bell::default();
        let event = |t: &str| state("event.bell", t, t);
        assert!(!bell.feed(Some(&event("10:00"))), "an old ring");
        assert!(!bell.feed(Some(&event("10:00"))));
        assert!(bell.feed(Some(&event("10:05"))));
        assert!(!bell.feed(None));
        assert!(!bell.feed(Some(&event("10:09"))), "back after a gap");

        let mut bell = Bell::default();
        let sensor = |s: &str, t: &str| state("binary_sensor.bell", s, t);
        assert!(!bell.feed(Some(&sensor("off", "1"))));
        assert!(bell.feed(Some(&sensor("on", "2"))));
        assert!(!bell.feed(Some(&sensor("on", "2"))));
        assert!(!bell.feed(Some(&sensor("off", "3"))), "let go");
        assert!(bell.feed(Some(&sensor("off", "5"))), "pressed in between");
        assert!(!bell.feed(Some(&sensor("unavailable", "6"))));
        assert!(!bell.feed(Some(&sensor("off", "7"))));
    }

    #[test]
    fn a_washer_that_says_so_is_done_once() {
        let mut laundry = Laundry::default();
        let washer = |s: &str| state("sensor.washer", s, "");
        assert!(!laundry.feed(Some(&washer("idle")), 60.0), "never ran");
        assert!(!laundry.feed(Some(&washer("Running")), 60.0));
        assert!(!laundry.feed(Some(&washer("unavailable")), 60.0));
        assert!(!laundry.feed(Some(&washer("some_phase")), 60.0));
        assert!(laundry.feed(Some(&washer("complete")), 60.0));
        assert!(!laundry.feed(Some(&washer("off")), 60.0));
    }

    #[test]
    fn a_power_plug_waits_out_the_pauses() {
        let mut laundry = Laundry::default();
        let plug = |w: &str| state("sensor.washer_power", w, "");
        for _ in 0..5 {
            assert!(!laundry.feed(Some(&plug("350.2")), 60.0));
        }
        // Soaking.
        assert!(!laundry.feed(Some(&plug("2")), 60.0));
        assert!(!laundry.feed(Some(&plug("2")), 60.0));
        assert!(!laundry.feed(Some(&plug("400")), 60.0));
        assert!(!laundry.feed(Some(&plug("1")), 60.0));
        assert!(!laundry.feed(Some(&plug("1")), 60.0));
        assert!(laundry.feed(Some(&plug("1")), 60.0));
        assert!(!laundry.feed(Some(&plug("1")), 600.0));
        // A short blip is no wash.
        assert!(!laundry.feed(Some(&plug("100")), 60.0));
        assert!(!laundry.feed(Some(&plug("0")), 600.0));
    }
}
