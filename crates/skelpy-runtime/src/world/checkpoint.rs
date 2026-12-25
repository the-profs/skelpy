//! A checkpoint (docs/spec/log.md, "A checkpoint"): what a world works out from the events of its log, at one event, so
//! that opening the log reads the last checkpoint and the events after it, and not every event. A world opened from
//! one keeps the events before it on its store, and reads them when something asks for the whole history.

use super::World;
use skelpy_core::check::program::Program;
use skelpy_core::log::checkpoint::{CheckpointData, GATE_HOUR_MS};
use skelpy_core::log::earlier::Earlier;
use skelpy_core::log::event::{Crossing, Event, LOG_FORMAT, PendingJob, text_of};
use skelpy_core::log::rename::{
    rename_answered, rename_cross_key, rename_gate_key, rename_job_key, rename_sent, rename_value,
};
use skelpy_core::ordered::Ordered;
use skelpy_core::value::Value;
use std::collections::HashMap;

/// What a world opened from a checkpoint keeps of the events before it, which are on its store and not in memory: how
/// many they are and the last of them, where each person's values are in them, and when each effect and job last ran;
/// the calls they answered are the world's, with the others.
#[derive(Clone, Debug, Default)]
pub(crate) struct Base {
    pub(crate) count: i64,
    pub(crate) seq: i64,
    pub(crate) marks: HashMap<String, Vec<String>>,
    pub(crate) every_last: HashMap<String, i64>,
}

/// The event a place of a person's value in the log is in, `log:<seq>` and the rows under it; none for a place that is
/// not in the log.
pub(crate) fn log_seq(place: &str) -> Option<i64> {
    place.strip_prefix("log:")?.split(':').next()?.parse().ok()
}

/// A checkpoint's state under the names the program gives now, each job and message renamed with what it calls, with the
/// times of before they were a kind read as times.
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
                Some((db, _)) => rename_sent(renames, db, &job.key),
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
    for hour in &mut out.gate_hours {
        hour.gate = name(&hour.gate);
    }
    out.answered = Ordered::default();
    for (key, seq) in start.answered.iter() {
        out.answered.insert(rename_answered(renames, key), *seq);
    }
    // A name after its kind, `clock:place`, is the program's name now, and so is the effect a job's key begins with.
    out.every_last = Ordered::default();
    for (key, at) in start.every_last.iter() {
        let key = match key.split_once(':') {
            Some(("job", held)) => format!("job:{}", rename_job_key(renames, held)),
            Some((kind, held)) => format!("{kind}:{}", name(held)),
            None => key.to_string(),
        };
        out.every_last.insert(key, *at);
    }
    Earlier::of(prog).checkpoint(out)
}

/// What an event of the clock is a run of, as `every_last` keeps it: `job:` and the key of each job of `every` it says it
/// ran, or, when it says none, `clock:` and its effect.
pub(crate) fn note_runs(event: &Event, note: &mut impl FnMut(String)) {
    let mut said = false;
    for op in event.schedule.items().iter().filter(|op| text_of(op, "op") == "every") {
        note(format!("job:{}", text_of(op, "job")));
        said = true;
    }
    if !said {
        note(format!("clock:{}", event.name));
    }
}

impl World {
    /// What a checkpoint keeps now: what the world works out from its events, at its last.
    pub(crate) fn checkpoint_data(&self) -> CheckpointData {
        let base = self.base.clone().unwrap_or_default();
        // The calls answered in the last `CALL_IDS_KEPT_MS`, which the world keeps, those before the checkpoint it stands on
        // and those of its events alike.
        let mut answered: Vec<(String, i64)> =
            self.answers.answered.iter().map(|(key, seq)| (key.clone(), *seq)).collect();
        answered.sort_unstable_by_key(|(_, seq)| *seq);
        let mut answers = Ordered::default();
        for (key, seq) in answered {
            answers.insert(key, seq);
        }
        let mut shared = Ordered::default();
        for (at, name) in self.c.shared.iter().enumerate().filter(|(at, _)| self.st.written[*at]) {
            shared.insert(&**name, self.st.shared[at].clone());
        }
        // The hours the calls were answered in, each with its first event: the calls are in the order of both.
        let mut answered_hours: Vec<(i64, i64)> = Vec::new();
        for (at, _, seq) in &self.answers.answered_at {
            let start = at.div_euclid(GATE_HOUR_MS) * GATE_HOUR_MS;
            if answered_hours.last().is_none_or(|(held, _)| *held < start) {
                answered_hours.push((start, *seq));
            }
        }
        let mut schema = Ordered::default();
        for (name, version) in &self.prog.version {
            schema.insert(name, *version);
        }
        let mut account_ids = Ordered::default();
        let mut keys: Vec<&String> = self.devices.accounts.keys().collect();
        keys.sort_unstable();
        for key in keys {
            account_ids.insert(key, self.devices.accounts[key].clone());
        }
        let mut gate_ids = Ordered::default();
        for (name, id) in &self.st.gates {
            gate_ids.insert(&**name, id.clone());
        }
        let mut forget_done: Vec<String> = self.st.forget_done.iter().cloned().collect();
        forget_done.sort_unstable();
        let mut sent = Ordered::default();
        for (name, keys) in self.sent.entries() {
            sent.insert(name, keys);
        }
        CheckpointData {
            format: LOG_FORMAT,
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
            pending: self.st.pending.iter().map(|(_, job)| job.clone()).collect(),
            outbox: self.st.outbox.iter().map(|(_, job)| job.clone()).collect(),
            sent,
            cross_hash: Ordered::default(),
            gate_hours: self.gate_keys.hours(),
            gate_keys: Vec::new(),
            released: self.released_rows(),
            deliveries: self.deliveries.clone(),
            marks: self.log_marks(),
            answered: answers,
            answered_hours,
            every_last: self.last_times(&base),
        }
    }

    // The places in the log that hold each person's values, of the events the archive does not hold: a forget clears
    // those it holds by deleting the people's keys, so the checkpoint does not grow with the history.
    fn log_marks(&self) -> Ordered<Vec<String>> {
        let archived = self.archived_until();
        let mut marks = Ordered::default();
        let mut subjects: Vec<&String> = self.st.marks.keys().collect();
        subjects.sort_unstable();
        for subject in subjects {
            let mut in_log: Vec<String> = self.st.marks[subject]
                .iter()
                .filter(|place| log_seq(place).is_some_and(|seq| seq > archived))
                .cloned()
                .collect();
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

    // The last time of each effect the clock ran with no job of `every` said, and of each job by its mark.
    fn last_times(&self, base: &Base) -> Ordered<i64> {
        let mut every_last: Vec<(String, i64)> = base.every_last.iter().map(|(key, at)| (key.clone(), *at)).collect();
        every_last.sort_unstable();
        let mut last = Ordered::default();
        for (key, at) in every_last {
            last.insert(key, at);
        }
        for event in &self.st.log {
            if event.caller == self.st.clock_id {
                note_runs(event, &mut |key| {
                    last.insert(key, event.time);
                });
            }
        }
        last
    }
}
