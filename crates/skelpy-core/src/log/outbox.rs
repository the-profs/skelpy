//! The messages that wait to be delivered, found without reading the others: by their key, by their intention and
//! its first message, by who sent them, and by the earliest time one is due. Each delivery takes one message out and
//! may put others in, so a queue of n messages drains in a time that grows as n. It remembers what came in and went
//! out since it was last asked, so the marks of a person's values in the messages are changed for those alone.

use super::event::{
    CROSS, Crossing, Event, args_hash, carried_key, conflict_mark, crossing_from, list_of, same_args, text_of,
};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};
use std::hash::BuildHasher;

/// A message in a box: a number of its own, which it keeps while it is there.
pub type JobId = u64;

/// The messages that wait.
#[derive(Default)]
pub struct Outbox {
    // The messages by their numbers, which are given in the order they come, so the box is read in that order.
    jobs: BTreeMap<JobId, Crossing>,
    next: JobId,
    keys: HashMap<String, Vec<JobId>>,
    intents: HashMap<i64, Vec<JobId>>,
    callers: HashMap<String, Vec<JobId>>,
    // The first message of each intention, and those firsts by what delivers them, each in the order of their
    // intentions, the groups in the order they first came.
    firsts: HashMap<i64, JobId>,
    groups: Vec<(String, Vec<JobId>)>,
    due: BinaryHeap<Reverse<(i64, JobId)>>,
    added: Vec<JobId>,
    removed: Vec<Crossing>,
}

fn put<K: std::hash::Hash + Eq>(map: &mut HashMap<K, Vec<JobId>>, key: K, job: JobId) {
    map.entry(key).or_default().push(job);
}

fn take<K: std::hash::Hash + Eq>(map: &mut HashMap<K, Vec<JobId>>, key: &K, job: JobId) {
    if let Some(jobs) = map.get_mut(key) {
        jobs.retain(|held| *held != job);
        if jobs.is_empty() {
            map.remove(key);
        }
    }
}

// What delivers a message: its database, for a write, or `""`.
fn group_of(job: &Crossing) -> &str {
    job.exec.as_ref().map_or("", |(db, _)| db.as_str())
}

impl Outbox {
    /// A box of these messages, in their order, with nothing said to have come in.
    #[must_use]
    pub fn from(jobs: impl IntoIterator<Item = Crossing>) -> Outbox {
        let mut box_ = Outbox::default();
        for job in jobs {
            box_.add(job);
        }
        box_.added.clear();
        box_
    }

    /// How many messages wait.
    #[must_use]
    pub fn len(&self) -> usize {
        self.jobs.len()
    }

    /// Whether none waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }

    /// The messages, in the order they came.
    pub fn iter(&self) -> impl Iterator<Item = (JobId, &Crossing)> {
        self.jobs.iter().map(|(id, job)| (*id, job))
    }

    /// A message by its number.
    #[must_use]
    pub fn get(&self, id: JobId) -> Option<&Crossing> {
        self.jobs.get(&id)
    }

    /// A message put in: its number.
    pub fn add(&mut self, job: Crossing) -> JobId {
        let id = self.next;
        self.next += 1;
        put(&mut self.keys, job.key.clone(), id);
        put(&mut self.intents, job.intent, id);
        put(&mut self.callers, job.caller_key.clone(), id);
        self.due.push(Reverse((job.at, id)));
        let intent = job.intent;
        self.jobs.insert(id, job);
        self.settle_head(intent);
        self.added.push(id);
        self.shrink_due();
        id
    }

    /// A message taken out: it, when it was there.
    pub fn delete(&mut self, id: JobId) -> Option<Crossing> {
        let job = self.jobs.remove(&id)?;
        take(&mut self.keys, &job.key, id);
        take(&mut self.intents, &job.intent, id);
        take(&mut self.callers, &job.caller_key, id);
        self.settle_head(job.intent);
        if let Some(at) = self.added.iter().position(|added| *added == id) {
            self.added.remove(at);
        } else {
            self.removed.push(job.clone());
        }
        Some(job)
    }

    /// The messages of a key, in the order they came.
    #[must_use]
    pub fn with_key(&self, key: &str) -> Vec<JobId> {
        self.keys.get(key).cloned().unwrap_or_default()
    }

    /// The messages a caller sent, in the order they came.
    #[must_use]
    pub fn of_caller(&self, key: &str) -> Vec<JobId> {
        self.callers.get(key).cloned().unwrap_or_default()
    }

    /// The first message of an intention, which the ones after it wait for.
    #[must_use]
    pub fn head(&self, intent: i64) -> Option<JobId> {
        self.firsts.get(&intent).copied()
    }

    /// The firsts of the intentions a group delivers, in the order of the intentions: `""` for the messages to effects
    /// and the forgets, and a database's name for its writes.
    #[must_use]
    pub fn heads_of(&self, group: &str) -> &[JobId] {
        self.groups.iter().find(|(name, _)| name == group).map_or(&[], |(_, heads)| heads)
    }

    /// The groups that have a first message.
    #[must_use]
    pub fn head_groups(&self) -> Vec<&str> {
        self.groups.iter().map(|(name, _)| name.as_str()).collect()
    }

    // The place an intention has, or takes, among the firsts of a group, in the order of their intentions.
    fn place_of(&self, heads: &[JobId], intent: i64) -> usize {
        heads.partition_point(|id| self.jobs.get(id).map_or(i64::MIN, |job| job.intent) < intent)
    }

    // The first message of an intention found again after one of its messages came or went.
    fn settle_head(&mut self, intent: i64) {
        let first =
            self.intents.get(&intent).and_then(|ids| ids.iter().copied().min_by_key(|id| (self.jobs[id].ord, *id)));
        let was = self.firsts.get(&intent).copied();
        if was == first {
            return;
        }
        if let Some(was) = was {
            // The message that was first may be gone already: its group is found among the groups.
            if let Some(at) = self.groups.iter().position(|(_, heads)| heads.contains(&was)) {
                self.groups[at].1.retain(|id| *id != was);
                if self.groups[at].1.is_empty() {
                    self.groups.remove(at);
                }
            }
        }
        let Some(first) = first else {
            self.firsts.remove(&intent);
            return;
        };
        self.firsts.insert(intent, first);
        let group = group_of(&self.jobs[&first]).to_string();
        if !self.groups.iter().any(|(name, _)| *name == group) {
            self.groups.push((group.clone(), Vec::new()));
        }
        let at = self.groups.iter().position(|(name, _)| *name == group).expect("its group");
        let heads = std::mem::take(&mut self.groups[at].1);
        let place = self.place_of(&heads, intent);
        let mut heads = heads;
        heads.insert(place, first);
        self.groups[at].1 = heads;
    }

    /// When the earliest message is due; none when none waits.
    pub fn earliest(&mut self) -> Option<i64> {
        while let Some(Reverse((at, id))) = self.due.peek().copied() {
            if self.jobs.get(&id).is_some_and(|job| job.at == at) {
                return Some(at);
            }
            self.due.pop();
        }
        None
    }

    // The times of messages taken out are passed over at the top; when they come to outnumber the messages, the heap
    // is made again of the messages there are.
    fn shrink_due(&mut self) {
        if self.due.len() > 2 * self.jobs.len() + 64 {
            self.due = self.jobs.iter().map(|(id, job)| Reverse((job.at, *id))).collect();
        }
    }

    /// What came in and went out since the last time this was asked.
    pub fn take_changes(&mut self) -> (Vec<Crossing>, Vec<Crossing>) {
        let added = self.added.drain(..).filter_map(|id| self.jobs.get(&id).cloned()).collect();
        (added, std::mem::take(&mut self.removed))
    }
}

// The key a mark of what was done is of: the key itself, or the key of a conflict, whose hash is hex.
fn key_of_done(mark: &str) -> &str {
    match mark.strip_prefix('~') {
        Some(rest) => rest.find(':').map_or(mark, |at| &rest[at + 1..]),
        None => mark,
    }
}

fn settled<S: BuildHasher, T: BuildHasher>(
    job: &Crossing,
    done: &HashSet<String, S>,
    hashes: &HashMap<String, String, T>,
) -> bool {
    if job.kind == "forget" {
        return done.contains(&job.key);
    }
    match hashes.get(&job.key) {
        Some(known) if !job.hash.is_empty() && *known != job.hash => done.contains(&conflict_mark(&job.key, &job.hash)),
        _ => done.contains(&job.key),
    }
}

/// The messages waiting after these events, from those that waited before them: what an event took is settled, and
/// what it sent is put in, unless it was taken already. `live` is the server's own box after the event it just
/// committed, which holds nothing settled and is changed in place.
pub fn fold_crossings<S: BuildHasher, T: BuildHasher>(
    events: &[Event],
    open: Outbox,
    done: &mut HashSet<String, S>,
    hashes: &mut HashMap<String, String, T>,
    live: bool,
) -> Outbox {
    let mut box_ = if live {
        open
    } else {
        let jobs: Vec<Crossing> = open.jobs.into_values().collect();
        for job in &jobs {
            if !job.hash.is_empty() && !hashes.contains_key(&job.key) {
                hashes.insert(job.key.clone(), job.hash.clone());
            }
        }
        Outbox::from(jobs.into_iter().filter(|job| !settled(job, done, hashes)))
    };
    for event in events {
        if event.gate_key.starts_with(CROSS) {
            let carried = carried_key(&event.gate_key).to_string();
            done.insert(carried.clone());
            // What the event took is settled: the messages of its key, or of the key a conflict marks.
            for id in box_.with_key(key_of_done(&carried)) {
                if box_.get(id).is_some_and(|job| settled(job, done, hashes)) {
                    box_.delete(id);
                }
            }
        }
        let mut ord = 0;
        for op in event.schedule.items() {
            let kind = text_of(op, "op");
            if kind == "stop" {
                let name = text_of(op, "name");
                let args = list_of(op.field("args"));
                let stopped: Vec<JobId> = box_
                    .iter()
                    .filter(|(_, job)| job.name == name && same_args(&job.args, &args))
                    .map(|(id, _)| id)
                    .collect();
                for id in stopped {
                    box_.delete(id);
                }
            }
            let key = text_of(op, "key");
            if !matches!(kind, "after" | "forget" | "then") || key.is_empty() {
                continue;
            }
            let args = list_of(op.field("args"));
            let hash = match text_of(op, "hash") {
                "" => args_hash(&args, None),
                hash => hash.to_string(),
            };
            let known = hashes.get(key).cloned();
            if known.is_none() {
                hashes.insert(key.to_string(), hash.clone());
            }
            let job = crossing_from(event, op, if kind == "forget" { 0 } else { ord });
            let waiting = |box_: &Outbox, test: &dyn Fn(&Crossing) -> bool| {
                box_.with_key(key).iter().any(|id| box_.get(*id).is_some_and(test))
            };
            if kind == "forget" {
                if !done.contains(key) && box_.with_key(key).is_empty() {
                    box_.add(job);
                }
                continue;
            }
            if known.as_ref().is_some_and(|known| *known != hash) {
                if !done.contains(&conflict_mark(key, &hash)) && !waiting(&box_, &|item| item.hash == hash) {
                    box_.add(job);
                }
            } else if !done.contains(key) && (live || !waiting(&box_, &|item| item.intent == event.seq)) {
                box_.add(job);
            }
            ord += 1;
        }
    }
    box_
}
