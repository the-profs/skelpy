//! The jobs of `after` without a key that wait, found without reading the others: by the event that sent them, by their
//! effect and arguments, by who sent them, and, for each effect, by when they are due. A job comes in, runs, or is put
//! off at the cost of a path through each lookup, so a queue of n jobs drains in a time that grows as n.

use super::event::{Event, PendingJob, int_of, list_of, same_args, text_of};
use crate::map::Map;
use crate::value::Value;
use crate::value::list::{List, RowKey};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

/// A job among those that wait: a number of its own, which it keeps while it is there, and greater than that of each
/// job sent before it.
pub type JobId = u64;

// A job that waits, when it is to run, which is later than the job says once it could not, how many times it could not,
// and whether its call waits now.
#[derive(Clone)]
struct Held {
    job: PendingJob,
    due: i64,
    tries: u32,
    away: bool,
}

/// The jobs that wait. The lookups are kept ordered by the jobs' numbers.
#[derive(Clone, Default)]
pub struct Jobs {
    held: BTreeMap<JobId, Held>,
    next: JobId,
    sent: Map<(i64, i64), JobId>,
    calls: Map<u64, BTreeSet<JobId>>,
    owners: Map<String, usize>,
    // The jobs of each effect by when they are due, but those whose calls are away.
    due: BTreeMap<String, BTreeSet<(i64, JobId)>>,
    // How many were written before events said which job they ran.
    unsaid: usize,
}

/// What a call is found by among those that wait, its effect and the arguments that are keys: two of the same effect
/// and the same arguments have the same.
pub(super) fn call_hash(name: &str, args: &[Value]) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    name.hash(&mut hasher);
    for arg in args {
        RowKey::of(arg.reveal()).hash(&mut hasher);
    }
    hasher.finish()
}

impl Jobs {
    /// How many wait.
    #[must_use]
    pub fn len(&self) -> usize {
        self.held.len()
    }

    /// Whether none waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// The jobs, in the order they were sent.
    pub fn iter(&self) -> impl Iterator<Item = (JobId, &PendingJob)> {
        self.held.iter().map(|(id, held)| (*id, &held.job))
    }

    /// The jobs, each with when it is to run and how many times it could not, in the order they were sent.
    pub fn waits(&self) -> impl Iterator<Item = (&PendingJob, i64, u32)> {
        self.held.values().map(|held| (&held.job, held.due, held.tries))
    }

    /// A job by its number.
    #[must_use]
    pub fn get(&self, id: JobId) -> Option<&PendingJob> {
        self.held.get(&id).map(|held| &held.job)
    }

    /// The number the next job sent will have: each that waits now has a smaller one.
    #[must_use]
    pub fn next_id(&self) -> JobId {
        self.next
    }

    /// How many who has this identity, as its hex, sent.
    #[must_use]
    pub fn of_owner(&self, owner: &str) -> usize {
        self.owners.get(owner).copied().unwrap_or(0)
    }

    /// A job put in: its number.
    pub fn add(&mut self, job: PendingJob) -> JobId {
        let id = self.next;
        self.next += 1;
        match job.sent {
            Some(sent) => {
                self.sent.insert(sent, id);
            }
            None => self.unsaid += 1,
        }
        self.calls.entry(call_hash(&job.name, &job.args)).or_default().insert(id);
        if let Some(owner) = &job.owner {
            *self.owners.entry(owner.clone()).or_default() += 1;
        }
        self.held.insert(id, Held { due: job.at, job, tries: 0, away: false });
        self.set_due(id);
        id
    }

    /// A job taken out: it, when it was there.
    pub fn remove(&mut self, id: JobId) -> Option<PendingJob> {
        self.unset_due(id);
        let Held { job, .. } = self.held.remove(&id)?;
        match job.sent {
            Some(sent) if self.sent.get(&sent) == Some(&id) => {
                self.sent.remove(&sent);
            }
            Some(_) => {}
            None => self.unsaid -= 1,
        }
        self.unset_call(id, &job);
        if let Some(owner) = &job.owner
            && let Some(count) = self.owners.get_mut(owner)
        {
            *count -= 1;
            if *count == 0 {
                self.owners.remove(owner);
            }
        }
        Some(job)
    }

    fn unset_call(&mut self, id: JobId, job: &PendingJob) {
        let hash = call_hash(&job.name, &job.args);
        if let Some(ids) = self.calls.get_mut(&hash) {
            ids.remove(&id);
            if ids.is_empty() {
                self.calls.remove(&hash);
            }
        }
    }

    fn set_due(&mut self, id: JobId) {
        let Some(Held { job, due: at, away: false, .. }) = self.held.get(&id) else { return };
        if let Some(due) = self.due.get_mut(&job.name) {
            due.insert((*at, id));
        } else {
            self.due.insert(job.name.clone(), BTreeSet::from([(*at, id)]));
        }
    }

    fn unset_due(&mut self, id: JobId) {
        let Some(Held { job, due: at, .. }) = self.held.get(&id) else { return };
        if let Some(due) = self.due.get_mut(&job.name) {
            due.remove(&(*at, id));
            if due.is_empty() {
                self.due.remove(&job.name);
            }
        }
    }

    /// The call of a job waits, for another system or behind another call: the job is due again only once it is back.
    pub fn away(&mut self, id: JobId) {
        self.unset_due(id);
        if let Some(held) = self.held.get_mut(&id) {
            held.away = true;
        }
    }

    /// The call of a job that was away ended, and the job waits as it did.
    pub fn back(&mut self, id: JobId) {
        if let Some(held) = self.held.get_mut(&id) {
            held.away = false;
        }
        self.set_due(id);
    }

    /// A job that could not run now made due `wait` after `now`, as long as that says for the times it could not: how
    /// long; none of a job that does not wait.
    pub fn put_off(&mut self, id: JobId, now: i64, wait: impl FnOnce(u32) -> i64) -> Option<i64> {
        self.unset_due(id);
        let held = self.held.get_mut(&id)?;
        held.tries += 1;
        held.away = false;
        let wait = wait(held.tries);
        held.due = now + wait;
        self.set_due(id);
        Some(wait)
    }

    /// When the first job due of the effects that `open` takes is; none when none waits.
    #[must_use]
    pub fn first_due(&self, open: impl Fn(&str) -> bool) -> Option<i64> {
        let firsts = self.due.iter().filter_map(|(name, due)| Some((name, due.first()?.0)));
        firsts.filter(|(name, _)| open(name)).map(|(_, at)| at).min()
    }

    /// The first job due by `now` that was sent before the one of number `before`, of the effects that `open` takes: the
    /// one due first, and of those due together the one sent first.
    #[must_use]
    pub fn next_due(&self, now: i64, before: JobId, open: impl Fn(&str) -> bool) -> Option<JobId> {
        let due = self.due.iter().filter(|(name, _)| open(name));
        let firsts = due.filter_map(|(_, due)| due.range(..=(now, JobId::MAX)).find(|(_, id)| *id < before));
        firsts.min().map(|(_, id)| *id)
    }

    /// The job that is the same as one of another reading of the log.
    #[must_use]
    pub fn same(&self, job: &PendingJob) -> Option<JobId> {
        match job.sent {
            Some(sent) => self.sent_by(sent),
            None => self.called(&job.name, &job.args).into_iter().find(|id| self.get(*id) == Some(job)),
        }
    }

    /// The job that an event sent at a place.
    #[must_use]
    pub fn sent_by(&self, sent: (i64, i64)) -> Option<JobId> {
        self.sent.get(&sent).copied()
    }

    /// What the jobs carry changed where they wait, as a forget clears it.
    pub fn change_args(&mut self, change: &mut impl FnMut(&Value) -> Option<Value>) {
        let ids: Vec<JobId> = self.held.keys().copied().collect();
        for id in ids {
            let Some(held) = self.held.get(&id) else { continue };
            let changed: Vec<Option<Value>> = held.job.args.iter().map(&mut *change).collect();
            if changed.iter().all(Option::is_none) {
                continue;
            }
            let was = held.job.clone();
            self.unset_call(id, &was);
            if let Some(held) = self.held.get_mut(&id) {
                for (arg, now) in held.job.args.iter_mut().zip(changed) {
                    if let Some(now) = now {
                        *arg = now;
                    }
                }
                self.calls.entry(call_hash(&held.job.name, &held.job.args)).or_default().insert(id);
            }
        }
    }

    // The jobs of an effect with these arguments.
    fn called(&self, name: &str, args: &[Value]) -> Vec<JobId> {
        let ids = self.calls.get(&call_hash(name, args)).into_iter().flatten().copied();
        ids.filter(|id| self.get(*id).is_some_and(|job| job.name == name && same_args(&job.args, args))).collect()
    }

    /// What the schedule of the event `seq` does to the jobs: each `after` without a key is put in, each `stop` takes
    /// away those of its effect and arguments, and each `ran` the one it names. Whether any was stopped.
    pub fn apply(&mut self, ops: &List, owner: Option<&str>, seq: i64) -> bool {
        let mut stopped = false;
        for op in ops {
            match text_of(op, "op") {
                "after" if text_of(op, "key").is_empty() => {
                    self.add(PendingJob {
                        name: text_of(op, "name").to_string(),
                        args: list_of(op.field("args")),
                        at: int_of(op, "at"),
                        owner: owner.filter(|owner| !owner.is_empty()).map(str::to_string),
                        tenant: op.field("tenant").cloned(),
                        sent: match op.field("job") {
                            Some(Value::Int(ord)) => Some((seq, *ord)),
                            _ => None,
                        },
                    });
                }
                "ran" => {
                    if let Some(id) = self.sent_by((int_of(op, "seq"), int_of(op, "ord"))) {
                        self.remove(id);
                    }
                }
                "stop" => {
                    for id in self.called(text_of(op, "name"), &list_of(op.field("args"))) {
                        self.remove(id);
                        stopped = true;
                    }
                }
                _ => {}
            }
        }
        stopped
    }

    /// What an event does to the jobs: its schedule, which says the job it ran. An event of the clock written before
    /// events said it ran the jobs of its effect and its arguments that were due, which are given back.
    pub fn replay(&mut self, event: &Event) -> Vec<(JobId, PendingJob)> {
        let ops = event.schedule.items();
        if !ops.is_empty() {
            self.apply(ops, Some(&event.caller.key()), event.seq);
        }
        if self.unsaid == 0 || event.caller != Value::Id([0; 16]) {
            return Vec::new();
        }
        let mut ran = self.called(&event.name, &event.args.items().to_vec());
        ran.retain(|id| self.get(*id).is_some_and(|job| job.sent.is_none() && job.at <= event.time));
        ran.into_iter().filter_map(|id| Some((id, self.remove(id)?))).collect()
    }
}

impl From<Vec<PendingJob>> for Jobs {
    fn from(jobs: Vec<PendingJob>) -> Jobs {
        let mut held = Jobs::default();
        for job in jobs {
            held.add(job);
        }
        held
    }
}

#[cfg(test)]
mod tests {
    use super::Jobs;
    use crate::log::event::PendingJob;
    use crate::value::Value;

    fn job(name: &str, at: i64) -> PendingJob {
        let args = vec![Value::Int(at)];
        PendingJob { name: name.into(), args, at, owner: Some("0a".into()), tenant: None, sent: Some((at, 0)) }
    }

    // How long a job tried again waits: a minute more each time.
    fn wait(tries: u32) -> i64 {
        i64::from(tries) * 60
    }

    #[test]
    fn the_first_job_due_is_found_again_after_each_change() {
        let any = |_: &str| true;
        let mut jobs = Jobs::default();
        assert_eq!(jobs.first_due(any), None);
        let ids: Vec<_> = [30, 10, 20].into_iter().map(|at| jobs.add(job("work", at))).collect();
        assert_eq!(jobs.first_due(any), Some(10));
        assert_eq!(jobs.put_off(ids[1], 10, wait), Some(60));
        assert_eq!(jobs.first_due(any), Some(20));
        jobs.away(ids[2]);
        assert_eq!((jobs.first_due(any), jobs.next_due(1000, jobs.next_id(), any)), (Some(30), Some(ids[0])));
        assert!(jobs.remove(ids[0]).is_some() && jobs.remove(ids[0]).is_none());
        assert_eq!((jobs.first_due(any), jobs.len()), (Some(70), 2));
        // Its next wait is longer, and one that came back is due when it was.
        assert_eq!(jobs.put_off(ids[1], 70, wait), Some(120));
        jobs.back(ids[2]);
        assert_eq!(jobs.first_due(any), Some(20));
        assert_eq!(jobs.of_owner("0a"), 2);
        assert_eq!(Jobs::from(Vec::new()).first_due(any), None);
    }

    #[test]
    fn the_jobs_of_an_effect_that_may_not_run_hold_no_other() {
        let mut jobs = Jobs::default();
        let busy = jobs.add(job("busy", 1));
        let free = jobs.add(job("free", 2));
        let before = jobs.next_id();
        let late = jobs.add(job("free", 1));
        let open = |name: &str| name == "free";
        assert_eq!((jobs.first_due(open), jobs.next_due(5, before, open)), (Some(1), Some(free)));
        jobs.remove(free);
        // What was sent since a pass began runs in the next.
        assert_eq!(jobs.next_due(5, before, open), None);
        assert_eq!(jobs.next_due(5, jobs.next_id(), open), Some(late));
        assert_eq!(jobs.next_due(5, before, |_| true), Some(busy));
    }
}
