//! A checkpoint (docs/spec/log.md, "A checkpoint"): what a world works out from the events of its log, at one event, so
//! that opening the log reads the last checkpoint and the events after it, and not every event. A world opened from
//! one keeps the events before it on its store, and reads them when something asks for the whole history.

use super::World;
use skelpy_core::check::program::Program;
use skelpy_core::log::checkpoint::CheckpointData;
use skelpy_core::log::event::{CROSS, Crossing, Event, PendingJob, call_key, text_of};
use skelpy_core::log::rename::{rename_answered, rename_cross_key, rename_gate_key, rename_value};
use skelpy_core::ordered::Ordered;
use skelpy_core::value::Value;
use std::collections::HashMap;

/// What a world opened from a checkpoint keeps of the events before it, which are on its store and not in memory: how
/// many they are and the last of them, where each person's values are in them, the call each answered, and when each
/// effect and job last ran.
#[derive(Clone, Debug, Default)]
pub(crate) struct Base {
    pub(crate) count: i64,
    pub(crate) seq: i64,
    pub(crate) marks: HashMap<String, Vec<String>>,
    pub(crate) answered: HashMap<String, i64>,
    pub(crate) every_last: HashMap<String, i64>,
}

/// A checkpoint's state under the names the program gives now: each job and message renamed with what it calls.
pub(crate) fn renamed(prog: &Program, start: &CheckpointData) -> CheckpointData {
    let renames = &prog.renames;
    let name = |name: &str| renames.get(name).cloned().unwrap_or_else(|| name.to_string());
    let values = |values: &[Value]| values.iter().map(|value| rename_value(renames, value)).collect::<Vec<_>>();
    let mut out = start.clone();
    out.shared = Ordered::default();
    for (key, value) in start.shared.iter() {
        out.shared.insert(name(key), rename_value(renames, value));
    }
    out.schema = Ordered::default();
    for (key, version) in start.schema.iter() {
        out.schema.insert(name(key), *version);
    }
    out.gate_ids = Ordered::default();
    for (key, id) in start.gate_ids.iter() {
        out.gate_ids.insert(name(key), id.clone());
    }
    out.pending = start
        .pending
        .iter()
        .map(|job| PendingJob { name: name(&job.name), args: values(&job.args), ..job.clone() })
        .collect();
    out.outbox = start
        .outbox
        .iter()
        .map(|job| Crossing {
            // A write keeps its key, which the database holds; its connection may have been renamed.
            name: match &job.exec {
                Some((db, _)) => format!("{}.exec", name(db)),
                None => name(&job.name),
            },
            key: rename_cross_key(renames, &job.key),
            else_name: name(&job.else_name),
            then_name: name(&job.then_name),
            args: values(&job.args),
            else_args: values(&job.else_args),
            then_args: values(&job.then_args),
            exec: job.exec.as_ref().map(|(db, sql)| (name(db), sql.clone())),
            ..job.clone()
        })
        .collect();
    out.cross_hash = Ordered::default();
    for (key, hash) in start.cross_hash.iter() {
        out.cross_hash.insert(rename_cross_key(renames, key), hash.clone());
    }
    out.gate_keys = start.gate_keys.iter().map(|key| rename_gate_key(renames, key)).collect();
    out.answered = Ordered::default();
    for (key, seq) in start.answered.iter() {
        out.answered.insert(rename_answered(renames, key), *seq);
    }
    // A name after its kind, `effect:place`, is the program's name now; a job's mark is its own.
    out.every_last = Ordered::default();
    for (key, at) in start.every_last.iter() {
        let key = match key.split_once(':') {
            Some((kind, held)) if kind != "job" => format!("{kind}:{}", name(held)),
            _ => key.to_string(),
        };
        out.every_last.insert(key, *at);
    }
    out
}

/// The place among the messages of each source that comes next, as the events that took them say.
fn crossing_orders(log: &[Event], start: &Ordered<i64>) -> Ordered<i64> {
    let mut next = start.clone();
    for event in log {
        let Some(carried) = event.gate_key.strip_prefix(CROSS) else { continue };
        let parts: Vec<&str> = carried.split('\0').collect();
        let (Some(intent), Some(ord)) = (parts.get(1), parts.get(2).and_then(|ord| ord.parse::<i64>().ok())) else {
            continue;
        };
        if parts.len() < 3 {
            continue;
        }
        if next.get(intent).is_none_or(|seen| ord + 1 > *seen) {
            next.insert(*intent, ord + 1);
        }
    }
    next
}

impl World {
    /// What a checkpoint keeps now: what the world works out from its events, at its last.
    pub(crate) fn checkpoint_data(&self, accounts: &Value) -> CheckpointData {
        let base = self.base.clone().unwrap_or_default();
        let mut answered: Vec<(String, i64)> = base.answered.iter().map(|(key, seq)| (key.clone(), *seq)).collect();
        answered.extend(
            self.st
                .log
                .iter()
                .filter(|event| !event.call.is_empty())
                .map(|event| (call_key(&event.caller, &event.call), event.seq)),
        );
        let mut answers = Ordered::default();
        for (key, seq) in answered {
            answers.insert(key, seq);
        }
        let mut shared = Ordered::default();
        for (at, name) in self.c.shared.iter().enumerate() {
            shared.insert(&**name, self.st.shared[at].clone());
        }
        let mut schema = Ordered::default();
        for (name, version) in &self.prog.version {
            schema.insert(name, *version);
        }
        let mut account_ids = Ordered::default();
        if let Value::Rec(held) = accounts {
            for (token, id) in &held.fields {
                account_ids.insert(&**token, id.clone());
            }
        }
        let mut gate_ids = Ordered::default();
        for (name, id) in &self.st.gates {
            gate_ids.insert(&**name, id.clone());
        }
        let mut forget_done: Vec<String> = self.st.forget_done.iter().cloned().collect();
        forget_done.sort_unstable();
        let mut cross_hash: Vec<(&String, &String)> = self.cross_hash.iter().collect();
        cross_hash.sort_unstable();
        let mut hashes = Ordered::default();
        for (key, hash) in cross_hash {
            hashes.insert(key.as_str(), hash.clone());
        }
        let mut gate_keys: Vec<String> = self.gate_keys.iter().cloned().collect();
        gate_keys.sort_unstable();
        CheckpointData {
            seq: self.st.seq,
            time: self.st.time,
            next_id: i64::from(self.next_id),
            events: base.count + i64::try_from(self.st.log.len()).unwrap_or(i64::MAX),
            schema,
            shared,
            accounts: account_ids,
            gate_ids,
            legacy_keys: Ordered::default(),
            forget_done,
            pending: self.st.pending.clone(),
            outbox: self.st.outbox.iter().map(|(_, job)| job.clone()).collect(),
            cross_hash: hashes,
            gate_keys,
            next_ord: crossing_orders(&self.st.log, &self.next_ord_base),
            released: self.released_rows(),
            deliveries: self.deliveries.clone(),
            marks: self.log_marks(),
            answered: answers,
            every_last: self.last_times(&base),
        }
    }

    // The places in the log that hold each person's values.
    fn log_marks(&self) -> Ordered<Vec<String>> {
        let mut marks = Ordered::default();
        let mut subjects: Vec<&String> = self.st.marks.keys().collect();
        subjects.sort_unstable();
        for subject in subjects {
            let mut in_log: Vec<String> =
                self.st.marks[subject].iter().filter(|place| place.starts_with("log:")).cloned().collect();
            in_log.sort_unstable();
            if !in_log.is_empty() {
                marks.insert(subject.as_str(), in_log);
            }
        }
        marks
    }

    // The rows each release let out.
    fn released_rows(&self) -> Ordered<Vec<Vec<String>>> {
        let mut released = Ordered::default();
        let mut keys: Vec<&String> = self.rel.past.keys().collect();
        keys.sort_unstable();
        for key in keys {
            let sets = self.rel.past[key]
                .iter()
                .map(|rows| {
                    let mut rows: Vec<String> = rows.iter().cloned().collect();
                    rows.sort_unstable();
                    rows
                })
                .collect();
            released.insert(key.as_str(), sets);
        }
        released
    }

    // The last time of each effect, of each effect the clock ran, and of each daily job by its mark.
    fn last_times(&self, base: &Base) -> Ordered<i64> {
        let mut every_last: Vec<(String, i64)> = base.every_last.iter().map(|(key, at)| (key.clone(), *at)).collect();
        every_last.sort_unstable();
        let mut last = Ordered::default();
        for (key, at) in every_last {
            last.insert(key, at);
        }
        for event in &self.st.log {
            last.insert(format!("effect:{}", event.name), event.time);
            if event.caller != self.st.clock_id {
                continue;
            }
            let jobs: Vec<&Value> =
                event.schedule.items().iter().filter(|op| text_of(op, "op") == "every").collect::<Vec<_>>();
            if jobs.is_empty() {
                last.insert(format!("clock:{}", event.name), event.time);
            }
            for op in jobs {
                last.insert(format!("job:{}", text_of(op, "job")), event.time);
            }
        }
        last
    }
}
