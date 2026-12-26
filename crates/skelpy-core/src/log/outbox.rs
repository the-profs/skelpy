//! The messages that wait to be delivered, found without reading the others: by their key, by what they call, by their
//! intention and its first message, by who sent them, and by the earliest time one is due. Each delivery takes one message out and
//! may put others in, so a queue of n messages drains in a time that grows as n. It remembers what came in and went
//! out since it was last asked, so the marks of a person's values in the messages are changed for those alone.

use super::event::{
    CROSS, Crossing, Event, args_hash, carried_hash, carried_key, conflict_mark, crossing_from, is_for_node, list_of,
    same_args, text_of,
};
use super::jobs::call_hash;
use super::sent::Sent;
use crate::map::Map;
use crate::value::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Excluded, Unbounded};

/// A message in a box: a number of its own, which it keeps while it is there.
pub type JobId = u64;

// What messages are delivered one after another by: their intention; and for one that a node of a cluster does, the node
// too, since what one node does waits for no other.
type Line = (i64, Option<String>);

fn line_of(job: &Crossing) -> Line {
    (job.intent, job.node.clone().filter(|_| job.for_node()))
}

/// The messages that wait. Each lookup is kept ordered by the messages' numbers, which are given in the order they
/// come, so a message comes in or goes out at the cost of a path through each, and not of a walk through the box.
#[derive(Clone, Default)]
pub struct Outbox {
    // The messages by their numbers, which are given in the order they come, so the box is read in that order.
    jobs: BTreeMap<JobId, Crossing>,
    next: JobId,
    keys: Map<String, BTreeSet<JobId>>,
    calls: Map<u64, BTreeSet<JobId>>,
    lines: Map<Line, BTreeSet<JobId>>,
    callers: Map<String, BTreeSet<JobId>>,
    // The first message of each line, and the group that delivers it; and those firsts by what delivers them, in the
    // order of their intentions, the groups in the order they first came.
    firsts: Map<Line, (JobId, String)>,
    groups: Vec<(String, BTreeMap<Line, JobId>)>,
    // Each message by when it is due.
    due: BTreeSet<(i64, JobId)>,
    added: BTreeSet<JobId>,
    removed: Vec<Crossing>,
}

fn put<K: std::hash::Hash + Eq>(map: &mut Map<K, BTreeSet<JobId>>, key: K, job: JobId) {
    map.entry(key).or_default().insert(job);
}

fn take<K: std::hash::Hash + Eq>(map: &mut Map<K, BTreeSet<JobId>>, key: &K, job: JobId) {
    if let Some(jobs) = map.get_mut(key) {
        jobs.remove(&job);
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
        put(&mut self.calls, call_hash(&job.name, &job.args), id);
        let line = line_of(&job);
        put(&mut self.lines, line.clone(), id);
        put(&mut self.callers, job.caller_key.clone(), id);
        self.due.insert((job.at, id));
        self.jobs.insert(id, job);
        self.settle_head(line);
        self.added.insert(id);
        id
    }

    /// A message taken out: it, when it was there.
    pub fn delete(&mut self, id: JobId) -> Option<Crossing> {
        let job = self.jobs.remove(&id)?;
        take(&mut self.keys, &job.key, id);
        take(&mut self.calls, &call_hash(&job.name, &job.args), id);
        let line = line_of(&job);
        take(&mut self.lines, &line, id);
        take(&mut self.callers, &job.caller_key, id);
        self.due.remove(&(job.at, id));
        self.settle_head(line);
        if !self.added.remove(&id) {
            self.removed.push(job.clone());
        }
        Some(job)
    }

    /// What a message carries changed where it waits, as a forget clears it: its key, its times, and who sent it stay.
    pub fn change_args(&mut self, id: JobId, change: &mut impl FnMut(&Value) -> Value) {
        let Some(job) = self.jobs.get_mut(&id) else { return };
        take(&mut self.calls, &call_hash(&job.name, &job.args), id);
        for arg in job.args.iter_mut().chain(&mut job.else_args).chain(&mut job.then_args) {
            *arg = change(arg);
        }
        put(&mut self.calls, call_hash(&job.name, &job.args), id);
    }

    /// The messages of a key, in the order they came.
    #[must_use]
    pub fn with_key(&self, key: &str) -> Vec<JobId> {
        self.keys.get(key).map(|jobs| jobs.iter().copied().collect()).unwrap_or_default()
    }

    /// The messages that call an effect with these arguments, in the order they came.
    #[must_use]
    pub fn calling(&self, name: &str, args: &[Value]) -> Vec<JobId> {
        let ids = self.calls.get(&call_hash(name, args)).into_iter().flatten().copied();
        ids.filter(|id| self.jobs.get(id).is_some_and(|job| job.name == name && same_args(&job.args, args))).collect()
    }

    /// The messages a caller sent, in the order they came.
    #[must_use]
    pub fn of_caller(&self, key: &str) -> Vec<JobId> {
        self.callers.get(key).map(|jobs| jobs.iter().copied().collect()).unwrap_or_default()
    }

    /// The first message of an intention, which the ones after it wait for.
    #[must_use]
    pub fn head(&self, intent: i64) -> Option<JobId> {
        self.firsts.get(&(intent, None)).map(|(id, _)| *id)
    }

    /// The firsts of the intentions a group delivers, in the order of the intentions: `""` for the messages to effects,
    /// and what each other node of a cluster does, and a database's name for its writes.
    pub fn heads_of(&self, group: &str) -> impl Iterator<Item = JobId> + '_ {
        let heads = self.groups.iter().find(|(name, _)| name == group).map(|(_, heads)| heads);
        heads.into_iter().flat_map(|heads| heads.values().copied())
    }

    /// The groups that have a first message.
    #[must_use]
    pub fn head_groups(&self) -> Vec<&str> {
        self.groups.iter().map(|(name, _)| name.as_str()).collect()
    }

    // The first message of a line found again after one of its messages came or went.
    fn settle_head(&mut self, line: Line) {
        let first = self.lines.get(&line).and_then(|ids| ids.iter().copied().min_by_key(|id| (self.jobs[id].ord, *id)));
        let was = self.firsts.get(&line).map(|(id, _)| *id);
        if was == first {
            return;
        }
        // The message that was first may be gone already: its group is the one it was put in.
        if let Some((_, group)) = self.firsts.remove(&line)
            && let Some(at) = self.groups.iter().position(|(name, _)| *name == group)
        {
            self.groups[at].1.remove(&line);
            if self.groups[at].1.is_empty() {
                self.groups.remove(at);
            }
        }
        let Some(first) = first else { return };
        let group = group_of(&self.jobs[&first]).to_string();
        let at = if let Some(at) = self.groups.iter().position(|(name, _)| *name == group) {
            at
        } else {
            self.groups.push((group.clone(), BTreeMap::new()));
            self.groups.len() - 1
        };
        self.groups[at].1.insert(line.clone(), first);
        self.firsts.insert(line, (first, group));
    }

    /// When the earliest message due after a time is; none when none is.
    #[must_use]
    pub fn earliest_after(&self, time: i64) -> Option<i64> {
        self.due.range((Excluded((time, JobId::MAX)), Unbounded)).next().map(|(at, _)| *at)
    }

    /// What came in and went out since the last time this was asked.
    pub fn take_changes(&mut self) -> (Vec<Crossing>, Vec<Crossing>) {
        let added = std::mem::take(&mut self.added).into_iter().filter_map(|id| self.jobs.get(&id).cloned()).collect();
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

fn settled(job: &Crossing, sent: &Sent) -> bool {
    let conflict = !job.for_node() && !job.hash.is_empty() && sent.same(&job.key, &job.hash) == Some(false);
    if conflict { sent.done(&conflict_mark(&job.key, &job.hash)) } else { sent.done(&job.key) }
}

/// The messages waiting after these events, from those that waited before them: what an event took is settled, and
/// what it sent is put in, unless it was taken already. `live` is the server's own box after the event it just
/// committed, which holds nothing settled and is changed in place.
pub fn fold_crossings(events: &[Event], open: Outbox, sent: &mut Sent, live: bool) -> Outbox {
    let mut box_ = if live {
        open
    } else {
        let jobs: Vec<Crossing> = open.jobs.into_values().collect();
        for job in jobs.iter().filter(|job| !job.hash.is_empty()) {
            sent.send(&job.key, &job.hash);
        }
        Outbox::from(jobs.into_iter().filter(|job| !settled(job, sent)))
    };
    for event in events {
        sent.pass(event.time);
        if event.gate_key.starts_with(CROSS) {
            let carried = carried_key(&event.gate_key).to_string();
            sent.take(&carried);
            // What another log sent under this key is known by its arguments too, so one sent under it again with
            // others is told apart, as one of this log's own is.
            if let Some(hash) = carried_hash(&event.gate_key) {
                sent.send(&carried, hash);
            }
            // What the event took is settled: the messages of its key, or of the key a conflict marks.
            for id in box_.with_key(key_of_done(&carried)) {
                if box_.get(id).is_some_and(|job| settled(job, sent)) {
                    box_.delete(id);
                }
            }
        }
        let mut ord = 0;
        for op in event.schedule.items() {
            let kind = text_of(op, "op");
            if kind == "stop" {
                for id in box_.calling(text_of(op, "name"), &list_of(op.field("args"))) {
                    box_.delete(id);
                }
            }
            let key = text_of(op, "key");
            if matches!(kind, "after" | "again") && !text_of(op, "by").is_empty() {
                sent.call(key, text_of(op, "by"));
            }
            let for_node = is_for_node(kind);
            if !(for_node || matches!(kind, "after" | "then")) || key.is_empty() {
                continue;
            }
            let args = list_of(op.field("args"));
            let hash = match text_of(op, "hash") {
                "" => args_hash(&args, None),
                hash => hash.to_string(),
            };
            let same = sent.same(key, &hash);
            sent.send(key, &hash);
            let job = crossing_from(event, op, if for_node { 0 } else { ord });
            let waiting = |box_: &Outbox, test: &dyn Fn(&Crossing) -> bool| {
                box_.with_key(key).iter().any(|id| box_.get(*id).is_some_and(test))
            };
            if for_node {
                if !sent.done(key) && box_.with_key(key).is_empty() {
                    box_.add(job);
                }
                continue;
            }
            if same == Some(false) {
                if !sent.done(&conflict_mark(key, &hash)) && !waiting(&box_, &|item| item.hash == hash) {
                    box_.add(job);
                }
            } else if !sent.done(key) && (live || !waiting(&box_, &|item| item.intent == event.seq)) {
                box_.add(job);
            }
            ord += 1;
        }
    }
    box_
}
