//! The keys of the messages each gate took, so that one sent again is not run again: kept for the time its gate keeps
//! them, thirty days unless it says, `keep 90.days`, and then let go of, so what a server holds of them is bounded by
//! what came in that time. A key let go of and sent again runs again; another system sends a message again for hours or
//! days, never months. The keys of crossings, `cross\0...`, are not a gate's, and are kept with them as they were.

use std::collections::{HashMap, HashSet, VecDeque};

/// How long a gate keeps the keys it took when it does not say, as long as the ids of calls are kept.
pub(crate) const GATE_KEPT_MS: i64 = super::call::ANSWERED_MS;

/// The keys taken, and when each gate took its own, the oldest first.
#[derive(Default)]
pub(crate) struct GateKeys {
    taken: HashSet<String>,
    // By gate: how long it keeps them, and each key with when it was taken, the oldest first.
    kept: HashMap<String, (i64, VecDeque<(i64, String)>)>,
}

// The gate a key is of, `stripe` of `stripe\0evt_1`; none for a crossing's.
fn gate_of(key: &str) -> Option<&str> {
    if key.starts_with(skelpy_core::log::event::CROSS) {
        return None;
    }
    key.split_once('\0').map(|(gate, _)| gate)
}

impl GateKeys {
    /// The keys of a program's gates, each kept as long as its gate says.
    pub(crate) fn new(prog: &skelpy_core::check::program::Program) -> GateKeys {
        let mut kept = HashMap::new();
        for (_, gate) in prog.gates() {
            #[allow(clippy::cast_possible_truncation)]
            let keep = gate.keep.map_or(GATE_KEPT_MS, |keep| keep as i64);
            kept.insert(gate.name.clone(), (keep, VecDeque::new()));
        }
        GateKeys { taken: HashSet::new(), kept }
    }

    /// Whether a key was taken.
    pub(crate) fn contains(&self, key: &str) -> bool {
        self.taken.contains(key)
    }

    /// A key taken at a time; one of a gate the program no longer has is kept as long as a gate keeps them.
    pub(crate) fn take(&mut self, key: String, at: i64) {
        if !self.taken.insert(key.clone()) {
            return;
        }
        if let Some(gate) = gate_of(&key) {
            let (_, order) = self.kept.entry(gate.to_string()).or_insert_with(|| (GATE_KEPT_MS, VecDeque::new()));
            order.push_back((at, key));
        }
    }

    /// The keys of the gates taken before the time each keeps them, counted back from now, let go of.
    pub(crate) fn let_go(&mut self, now: i64) {
        for (keep, order) in self.kept.values_mut() {
            let old = now.saturating_sub(*keep);
            while let Some((at, _)) = order.front()
                && *at < old
            {
                let Some((_, key)) = order.pop_front() else { break };
                self.taken.remove(&key);
            }
        }
    }

    /// Every key taken, in no order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &String> {
        self.taken.iter()
    }
}
