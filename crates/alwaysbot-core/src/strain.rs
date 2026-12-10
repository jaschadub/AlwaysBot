//! How hard the computer is working, as far as the pet shows it: it
//! sweats and fans itself while the processor, memory or swap stay busy,
//! and sits down panting when they are close to full.
//!
//! Only totals are read: the share of processor time spent busy (from
//! `/proc/stat`), and how much memory and swap are in use (from
//! `/proc/meminfo`). No process names, nothing about what runs, and nothing
//! is kept or sent anywhere, the brain included. The desktop app reads the
//! two files every few seconds while the pet is out; this module turns what
//! it read into a [`Strain`], slowly and with room either side, so the pet
//! does not flicker between sweating and not.

/// How the pet feels about the load.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Strain {
    #[default]
    Calm,
    /// Busy for a while: sweat drops, fanning, a slower walk.
    Hot,
    /// Close to full for a while: it sits down and pants.
    Extreme,
}

/// One look at the computer: each share from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LoadSample {
    /// Of the processor time since the last look, the share spent busy.
    pub cpu: f64,
    /// Of the memory, the share in use (all but what is available).
    pub memory: f64,
    /// Of the swap, the share in use; 0 without swap.
    pub swap: f64,
}

/// Busy from here on.
const HOT_CPU: f64 = 0.85;
const HOT_MEMORY: f64 = 0.90;
const HOT_SWAP: f64 = 0.50;
/// Close to full from here on.
const EXTREME_CPU: f64 = 0.97;
const EXTREME_MEMORY: f64 = 0.96;
const EXTREME_SWAP: f64 = 0.80;
/// Calm again only under all of these: between them and busy, it stays as
/// it was.
const COOL_CPU: f64 = 0.70;
const COOL_MEMORY: f64 = 0.85;
const COOL_SWAP: f64 = 0.40;
/// How long the load must stay up before the pet shows it, in seconds,
const SUSTAINED: f64 = 30.0;
/// and how long it must stay down before it gets over it.
const SETTLED: f64 = 15.0;

impl LoadSample {
    fn hot(&self) -> bool {
        self.cpu >= HOT_CPU || self.memory >= HOT_MEMORY || self.swap >= HOT_SWAP
    }

    fn extreme(&self) -> bool {
        self.cpu >= EXTREME_CPU || self.memory >= EXTREME_MEMORY || self.swap >= EXTREME_SWAP
    }

    fn cool(&self) -> bool {
        self.cpu < COOL_CPU && self.memory < COOL_MEMORY && self.swap < COOL_SWAP
    }
}

/// Turns looks at the load into how the pet feels, with a delay each way.
#[derive(Debug, Clone, Default)]
pub struct LoadWatch {
    strain: Strain,
    /// Seconds the load has been busy, close to full, calm, and less than
    /// close to full, without a break.
    hot_for: f64,
    extreme_for: f64,
    cool_for: f64,
    easing_for: f64,
}

impl LoadWatch {
    pub fn strain(&self) -> Strain {
        self.strain
    }

    /// Takes in a look at the load, `seconds` after the one before, and
    /// says how the pet feels now.
    pub fn feed(&mut self, sample: LoadSample, seconds: f64) -> Strain {
        let seconds = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };
        let since = |on: bool, so_far: f64| if on { so_far + seconds } else { 0.0 };
        self.hot_for = since(sample.hot(), self.hot_for);
        self.extreme_for = since(sample.extreme(), self.extreme_for);
        self.cool_for = since(sample.cool(), self.cool_for);
        self.easing_for = since(!sample.extreme(), self.easing_for);
        self.strain = match self.strain {
            Strain::Calm if self.extreme_for >= SUSTAINED => Strain::Extreme,
            Strain::Calm if self.hot_for >= SUSTAINED => Strain::Hot,
            Strain::Hot if self.extreme_for >= SUSTAINED => Strain::Extreme,
            Strain::Hot | Strain::Extreme if self.cool_for >= SETTLED => Strain::Calm,
            Strain::Extreme if self.easing_for >= SETTLED => Strain::Hot,
            same => same,
        };
        self.strain
    }

    /// Forgets the load seen so far, for example when the user turns the
    /// sweating off.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// The processor's busy and total time so far, from the first line of
/// `/proc/stat` ("cpu  user nice system idle iowait irq softirq steal ...").
/// Idle and waiting on the disk count as not busy.
pub fn parse_cpu(stat: &str) -> Option<(u64, u64)> {
    let line = stat.lines().find(|line| line.starts_with("cpu "))?;
    let numbers: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .take(8)
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    if numbers.len() < 4 {
        return None;
    }
    let total: u64 = numbers.iter().sum();
    let idle = numbers[3] + numbers.get(4).copied().unwrap_or(0);
    Some((total - idle, total))
}

/// The share of processor time spent busy between two readings of
/// [`parse_cpu`].
pub fn cpu_share(before: (u64, u64), now: (u64, u64)) -> f64 {
    let busy = now.0.saturating_sub(before.0) as f64;
    let total = now.1.saturating_sub(before.1) as f64;
    if total <= 0.0 {
        0.0
    } else {
        (busy / total).clamp(0.0, 1.0)
    }
}

/// The shares of memory and swap in use, from `/proc/meminfo`.
pub fn parse_memory(meminfo: &str) -> Option<(f64, f64)> {
    let field = |name: &str| -> Option<f64> {
        meminfo
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
            .and_then(|rest| rest.split_whitespace().next()?.parse::<f64>().ok())
    };
    let total = field("MemTotal")?;
    let available = field("MemAvailable")?;
    if total <= 0.0 {
        return None;
    }
    let memory = (1.0 - available / total).clamp(0.0, 1.0);
    let swap = match (field("SwapTotal"), field("SwapFree")) {
        (Some(total), Some(free)) if total > 0.0 => (1.0 - free / total).clamp(0.0, 1.0),
        _ => 0.0,
    };
    Some((memory, swap))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(cpu: f64, memory: f64) -> LoadSample {
        LoadSample {
            cpu,
            memory,
            swap: 0.0,
        }
    }

    fn feed_for(watch: &mut LoadWatch, sample: LoadSample, seconds: u32) -> Strain {
        let mut strain = watch.strain();
        for _ in 0..seconds / 5 {
            strain = watch.feed(sample, 5.0);
        }
        strain
    }

    #[test]
    fn a_short_burst_does_not_make_it_sweat() {
        let mut watch = LoadWatch::default();
        assert_eq!(feed_for(&mut watch, load(1.0, 0.5), 25), Strain::Calm);
        assert_eq!(feed_for(&mut watch, load(0.2, 0.5), 5), Strain::Calm);
        assert_eq!(feed_for(&mut watch, load(1.0, 0.5), 25), Strain::Calm);
    }

    #[test]
    fn half_a_minute_busy_makes_it_sweat_and_it_cools_off_slowly() {
        let mut watch = LoadWatch::default();
        assert_eq!(feed_for(&mut watch, load(0.9, 0.5), 30), Strain::Hot);
        // Between busy and calm it stays as it is.
        assert_eq!(feed_for(&mut watch, load(0.75, 0.5), 60), Strain::Hot);
        assert_eq!(feed_for(&mut watch, load(0.3, 0.5), 10), Strain::Hot);
        assert_eq!(feed_for(&mut watch, load(0.3, 0.5), 5), Strain::Calm);
    }

    #[test]
    fn memory_or_swap_close_to_full_makes_it_pant() {
        let mut watch = LoadWatch::default();
        assert_eq!(feed_for(&mut watch, load(0.1, 0.97), 30), Strain::Extreme);
        assert_eq!(feed_for(&mut watch, load(0.1, 0.92), 15), Strain::Hot);
        let mut watch = LoadWatch::default();
        let swapping = LoadSample {
            cpu: 0.1,
            memory: 0.8,
            swap: 0.6,
        };
        assert_eq!(feed_for(&mut watch, swapping, 30), Strain::Hot);
    }

    #[test]
    fn the_proc_files_are_read_for_totals() {
        let stat = "cpu  100 0 100 700 100 0 0 0 0 0\ncpu0 1 2 3 4\n";
        assert_eq!(parse_cpu(stat), Some((200, 1000)));
        assert!((cpu_share((200, 1000), (290, 1100)) - 0.9).abs() < 1e-9);
        assert_eq!(cpu_share((5, 5), (5, 5)), 0.0);
        let meminfo = "MemTotal:       16000000 kB\nMemFree: 1 kB\nMemAvailable:    4000000 kB\n\
                       SwapTotal:       2000000 kB\nSwapFree:        1500000 kB\n";
        let (memory, swap) = parse_memory(meminfo).unwrap();
        assert!((memory - 0.75).abs() < 1e-9 && (swap - 0.25).abs() < 1e-9);
        let no_swap = "MemTotal: 100 kB\nMemAvailable: 50 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n";
        assert_eq!(parse_memory(no_swap), Some((0.5, 0.0)));
        assert_eq!(parse_memory("nothing"), None);
        assert_eq!(parse_cpu("nothing"), None);
    }

    #[test]
    fn this_computers_proc_files_read_where_there_are_any() {
        if let Ok(stat) = std::fs::read_to_string("/proc/stat") {
            let (busy, total) = parse_cpu(&stat).unwrap();
            assert!(busy <= total && total > 0);
        }
        if let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") {
            let (memory, swap) = parse_memory(&meminfo).unwrap();
            assert!((0.0..=1.0).contains(&memory) && (0.0..=1.0).contains(&swap));
        }
    }
}
