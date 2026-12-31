//! What a load measures of itself and of the servers it loads: how long each step took, and what the processes of a
//! stack cost while it ran, read from `/proc`: the time of the processor they were given, and the memory they hold.

use std::time::Duration;

/// Numbers drawn from a seed, the same on every run: what a guest asks for is the same against every stack.
pub struct Draws(u64);

impl Draws {
    /// The draws of a seed.
    pub fn of(seed: u64) -> Draws {
        Draws(seed)
    }

    /// The next number (`SplitMix64`).
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number under a bound, which is not zero.
    pub fn under(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
}

/// How long the steps of one kind took.
#[derive(Default)]
pub struct Took(Vec<Duration>);

impl Took {
    /// One more.
    pub fn add(&mut self, took: Duration) {
        self.0.push(took);
    }

    /// Those of another, with these.
    pub fn take(&mut self, other: Took) {
        self.0.extend(other.0);
    }

    /// How many there are.
    pub fn count(&self) -> usize {
        self.0.len()
    }

    /// The time that this many in a hundred took no longer than, in milliseconds: the least of them that as many are
    /// no longer than. None of no step.
    pub fn at(&mut self, of_a_hundred: usize) -> Option<f64> {
        self.0.sort_unstable();
        let last = self.0.len().checked_sub(1)?;
        let rank = (self.0.len() * of_a_hundred).div_ceil(100).max(1);
        Some(self.0[(rank - 1).min(last)].as_secs_f64() * 1000.0)
    }
}

/// What the processes of a stack cost up to a moment.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cost {
    /// The seconds of a processor they were given, and the children they waited for.
    pub cpu: f64,
    /// The memory they hold, in bytes, each page shared among those that hold it.
    pub memory: u64,
}

// The ticks of the clock in a second, as Linux counts the time of a process.
const TICKS: f64 = 100.0;

// The fields of `/proc/<pid>/stat` after the name, which may hold spaces and is between brackets.
fn stat(pid: u32) -> Option<Vec<String>> {
    let line = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after = line.rsplit_once(") ")?.1;
    Some(after.split(' ').map(str::to_string).collect())
}

// A number of a file of `/proc` whose lines are `name: number`.
fn named(path: &str, name: &str) -> u64 {
    let Ok(text) = std::fs::read_to_string(path) else { return 0 };
    text.lines().find_map(|line| line.strip_prefix(name)?.split_whitespace().next()?.parse().ok()).unwrap_or(0)
}

/// The processes that descend from these, and these.
pub fn family(roots: &[u32]) -> Vec<u32> {
    let mut parents: Vec<(u32, u32)> = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else { continue };
            // The parent is the second field after the name: the state, then it.
            if let Some(parent) = stat(pid).and_then(|fields| fields.get(1)?.parse().ok()) {
                parents.push((pid, parent));
            }
        }
    }
    let mut all: Vec<u32> = roots.to_vec();
    let mut at = 0;
    while at < all.len() {
        let parent = all[at];
        // A process has one parent, so none comes twice.
        all.extend(parents.iter().filter(|(_, of)| *of == parent).map(|(pid, _)| *pid));
        at += 1;
    }
    all
}

/// What the processes that descend from these cost up to now: nothing where there is no `/proc`.
pub fn cost(roots: &[u32]) -> Cost {
    let mut cost = Cost::default();
    for pid in family(roots) {
        let Some(fields) = stat(pid) else { continue };
        // Of the fields after the name, the times of the process in user and in the system are the 12th and the 13th,
        // and those of the children it waited for the two after.
        let ticks: f64 = (11..15).filter_map(|at| fields.get(at)?.parse::<f64>().ok()).sum();
        cost.cpu += ticks / TICKS;
        cost.memory += named(&format!("/proc/{pid}/smaps_rollup"), "Pss:") * 1024;
    }
    cost
}
