//! The keys of the messages each gate took, so that one sent again is not run again: kept for the time its gate keeps
//! them, thirty days unless it says, `keep 90.days`, and then let go of, so what a server holds of them is bounded by
//! what came in that time. A key let go of and sent again runs again; another system sends a message again for hours or
//! days, never months.
//!
//! Each gate keeps its keys by the hour they were taken in (`GATE_HOUR_MS`), each key as the 16 bytes of its hash
//! (`gate_key_hash`), and a checkpoint keeps them so, each hour with its start, so the time a key was taken survives a
//! restart and a key is let go of when its time is past, whenever the server last started. Whether a key was taken is
//! one look in its gate's table; an hour whose keys are all older than the gate keeps them is let go of whole, when the
//! first hour of any gate is due, and nothing is looked at before then. A key is let go of at most an hour after its
//! time, never before.
//!
//! The keys of crossings, `cross\0...`, are not a gate's: the log keeps them by their texts, and they are kept as they
//! were, as long as the log is.

use skelpy_core::log::checkpoint::{GATE_HOUR_MS, GateHour, gate_key_hash};
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{BuildHasherDefault, Hasher};

// A key's hash is the start of a SHA-256 already, as even as a hash of a table can be, so a table places it by its low
// 64 bits and does not hash it again.
#[derive(Default)]
struct Placed(u64);

impl Hasher for Placed {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = self.0.rotate_left(8) ^ u64::from(byte);
        }
    }

    #[allow(clippy::cast_possible_truncation)]
    fn write_u128(&mut self, n: u128) {
        // The low 64 bits, on purpose.
        self.0 = n as u64;
    }
}

type Hashes = HashSet<u128, BuildHasherDefault<Placed>>;

// The keys of one hour, and when it starts.
struct Hour {
    start: i64,
    keys: Vec<u128>,
}

// One gate's keys: how long it keeps them, each key taken, and the same by the hour, the oldest first.
struct Gate {
    keep: i64,
    taken: Hashes,
    hours: VecDeque<Hour>,
}

impl Gate {
    fn new(keep: i64) -> Gate {
        Gate { keep, taken: Hashes::default(), hours: VecDeque::new() }
    }

    // When the first hour is let go of: once the whole hour is older than the gate keeps its keys.
    fn due(&self) -> i64 {
        self.hours.front().map_or(i64::MAX, |hour| hour.start.saturating_add(GATE_HOUR_MS).saturating_add(self.keep))
    }

    // The hour that starts at `start`, made in its place in time when there is none.
    fn hour(&mut self, start: i64) -> &mut Vec<u128> {
        let at = match self.hours.back() {
            Some(last) if last.start == start => self.hours.len() - 1,
            Some(last) if last.start > start => {
                let at = self.hours.partition_point(|hour| hour.start < start);
                if self.hours.get(at).is_none_or(|hour| hour.start != start) {
                    self.hours.insert(at, Hour { start, keys: Vec::new() });
                }
                at
            }
            _ => {
                self.hours.push_back(Hour { start, keys: Vec::new() });
                self.hours.len() - 1
            }
        };
        &mut self.hours[at].keys
    }

    fn take(&mut self, hash: u128, start: i64) {
        if self.taken.insert(hash) {
            self.hour(start).push(hash);
        }
    }

    // Each hour all of whose keys are older than the gate keeps them, let go of whole.
    fn let_go(&mut self, now: i64) {
        while self.due() <= now {
            let Some(hour) = self.hours.pop_front() else { break };
            for hash in &hour.keys {
                self.taken.remove(hash);
            }
        }
        // A table emptied of most of what a burst put in it gives the room back.
        if self.taken.capacity() > 1024 && self.taken.len() < self.taken.capacity() / 4 {
            self.taken.shrink_to(self.taken.len() * 2);
        }
    }
}

// The gate a key is of and what its sender keyed it with, `stripe` and `evt_1` of `stripe\0evt_1`; none for a
// crossing's, or for a key of no gate.
fn gate_of(key: &str) -> Option<(&str, &str)> {
    if key.starts_with(skelpy_core::log::event::CROSS) {
        return None;
    }
    key.split_once('\0').filter(|(gate, _)| !gate.is_empty())
}

// The hour a time is in.
fn hour_of(at: i64) -> i64 {
    at.div_euclid(GATE_HOUR_MS) * GATE_HOUR_MS
}

/// The keys taken: by gate and by the hour, and the keys of crossings by their texts.
pub(crate) struct GateKeys {
    gates: HashMap<String, Gate>,
    texts: HashSet<String>,
    // When the first hour of any gate is due: before it, letting go looks at nothing.
    due: i64,
}

impl Default for GateKeys {
    fn default() -> GateKeys {
        GateKeys { gates: HashMap::new(), texts: HashSet::new(), due: i64::MAX }
    }
}

impl GateKeys {
    /// The keys of a program's gates, each kept as long as its gate says.
    pub(crate) fn new(prog: &skelpy_core::check::program::Program) -> GateKeys {
        let mut gates = HashMap::new();
        for (_, gate) in prog.gates() {
            let keep = gate.keep.map_or(skelpy_core::bounds::GATE_KEEP_MS, skelpy_core::bounds::whole_ms);
            gates.insert(gate.name.clone(), Gate::new(keep));
        }
        GateKeys { gates, ..GateKeys::default() }
    }

    // A gate's keys; one of a gate the program no longer has is kept as long as a gate keeps them.
    fn gate(&mut self, name: &str) -> &mut Gate {
        if !self.gates.contains_key(name) {
            self.gates.insert(name.to_string(), Gate::new(skelpy_core::bounds::GATE_KEEP_MS));
        }
        self.gates.get_mut(name).expect("the gate")
    }

    /// Whether a key was taken: one look in its gate's table.
    pub(crate) fn contains(&self, key: &str) -> bool {
        match gate_of(key) {
            Some((gate, token)) => self.gates.get(gate).is_some_and(|gate| gate.taken.contains(&gate_key_hash(token))),
            None => self.texts.contains(key),
        }
    }

    /// A key taken at a time.
    pub(crate) fn take(&mut self, key: String, at: i64) {
        let Some((gate, token)) = gate_of(&key) else {
            self.texts.insert(key);
            return;
        };
        let hash = gate_key_hash(token);
        let gate = self.gate(gate);
        gate.take(hash, hour_of(at));
        let due = gate.due();
        self.due = self.due.min(due);
    }

    /// The keys of an hour a checkpoint kept, as taken in it.
    pub(crate) fn restore(&mut self, hour: &GateHour) {
        let start = hour_of(hour.start);
        let gate = self.gate(&hour.gate);
        for &hash in &hour.keys {
            gate.take(hash, start);
        }
        let due = gate.due();
        self.due = self.due.min(due);
    }

    /// The keys of the gates taken before the time each keeps them, counted back from now, let go of by the hour: nothing
    /// is looked at before the first hour of a gate is due.
    pub(crate) fn let_go(&mut self, now: i64) {
        if now < self.due {
            return;
        }
        let mut due = i64::MAX;
        for gate in self.gates.values_mut() {
            if gate.due() <= now {
                gate.let_go(now);
            }
            due = due.min(gate.due());
        }
        self.due = due;
    }

    /// The keys of the gates by gate and by the hour, as a checkpoint keeps them: in the order of the gates' names and
    /// of the hours, the keys of each hour in order.
    pub(crate) fn hours(&self) -> Vec<GateHour> {
        let mut names: Vec<&String> = self.gates.keys().collect();
        names.sort_unstable();
        let mut out = Vec::new();
        for name in names {
            for hour in &self.gates[name].hours {
                let mut keys = hour.keys.clone();
                keys.sort_unstable();
                out.push(GateHour { gate: name.clone(), start: hour.start, keys });
            }
        }
        out
    }

    /// The keys kept by their texts, those of crossings, in no order.
    pub(crate) fn texts(&self) -> impl Iterator<Item = &String> {
        self.texts.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::{GATE_HOUR_MS, GateKeys};

    const DAY: i64 = 86_400_000;

    fn keys() -> GateKeys {
        let mut keys = GateKeys::default();
        keys.gates.insert("stripe".into(), super::Gate::new(30 * DAY));
        keys.gates.insert("bank".into(), super::Gate::new(90 * DAY));
        keys
    }

    #[test]
    fn a_key_is_kept_for_the_time_its_gate_keeps_it_and_let_go_of_within_the_hour_after() {
        let mut keys = keys();
        keys.take("stripe\0evt_1".into(), 10 * GATE_HOUR_MS + 5);
        keys.take("bank\0t_1".into(), 10 * GATE_HOUR_MS + 5);
        assert!(keys.contains("stripe\0evt_1") && keys.contains("bank\0t_1"));
        assert!(!keys.contains("stripe\0evt_2") && !keys.contains("bank\0evt_1"));
        keys.let_go(10 * GATE_HOUR_MS + 30 * DAY + 6);
        assert!(keys.contains("stripe\0evt_1"), "never let go of before its time");
        keys.let_go(11 * GATE_HOUR_MS + 30 * DAY);
        assert!(!keys.contains("stripe\0evt_1"), "let go of with its hour");
        assert!(keys.contains("bank\0t_1"), "each gate by its own keep");
        keys.let_go(11 * GATE_HOUR_MS + 90 * DAY);
        assert!(!keys.contains("bank\0t_1"));
        assert!(keys.gates.values().all(|gate| gate.taken.is_empty() && gate.hours.is_empty()));
    }

    #[test]
    fn the_hours_a_checkpoint_keeps_give_back_the_same_keys_at_the_same_times() {
        let mut keys = keys();
        keys.take("stripe\0late".into(), 30 * GATE_HOUR_MS);
        keys.take("stripe\0early".into(), 2 * GATE_HOUR_MS + 7);
        keys.take("gone\0k".into(), 3 * GATE_HOUR_MS);
        keys.take("cross\0place|n\0k".into(), GATE_HOUR_MS);
        let hours = keys.hours();
        assert_eq!(
            hours.iter().map(|hour| (hour.gate.as_str(), hour.start)).collect::<Vec<_>>(),
            vec![("gone", 3 * GATE_HOUR_MS), ("stripe", 2 * GATE_HOUR_MS), ("stripe", 30 * GATE_HOUR_MS)]
        );
        let mut again = self::keys();
        for hour in &hours {
            again.restore(hour);
        }
        assert!(again.contains("stripe\0late") && again.contains("stripe\0early") && again.contains("gone\0k"));
        assert!(!again.contains("cross\0place|n\0k"), "a crossing's key is kept by its text, apart");
        again.let_go(3 * GATE_HOUR_MS + 30 * DAY);
        assert!(!again.contains("stripe\0early") && again.contains("stripe\0late"));
    }
}
