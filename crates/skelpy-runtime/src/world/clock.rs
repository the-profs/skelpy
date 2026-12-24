//! The clock of a world (docs/design/foundation.md, "Time"): it moves by each commit and by `at` in a test, and what
//! falls due as it moves runs, each as one event of the clock: a job of `after`, a job of `every`, and the clearing of
//! a person's values the program keeps for a time.

use super::compile::Compiled;
use super::scope::Mode;
use super::{Outcome, Thrown, World};
use crate::world::call::Rewritten;
use skelpy_core::log::event::{Event, PendingJob, ran_mark, record};
use skelpy_core::log::rows::{row_patch, row_patch_at, rows_known};
use skelpy_core::value::personal::clear_ended;
use skelpy_core::value::{Rec, Value};
use skelpy_core::zones::{Zone, next_at};
use std::sync::Arc;

/// The longest a job that could not run waits before it is tried again.
const RETRY_MAX: i64 = 3_600_000;

/// A job of `every`: its place among the program's, what it is known by in the log, and when it is next due. A job is
/// known by its effect and its period, or its time of day and its zone, and by its place among the jobs that share them.
#[derive(Clone, Debug)]
pub(crate) struct EveryJob {
    at_job: usize,
    pub(crate) at: i64,
    pub(crate) key: String,
    daily: bool,
    // Whether the log says when it last ran, or when a server first had it: one it says neither of is placed when the
    // clock starts.
    pub(crate) placed: bool,
}

/// When a job of `every` is next due after a time: a period later, or the next time of day in its zone.
fn next_every(c: &Compiled, at_job: usize, after: i64) -> i64 {
    let job = &c.everies[at_job];
    match &job.daily {
        Some(daily) => next_at(after, i64::from(daily.minute), 1, Zone::of(&daily.zone).unwrap_or(Zone::UTC)),
        None => after + job.ms,
    }
}

/// The jobs of `every` of a program, each next due after `time`.
pub(crate) fn jobs(c: &Compiled, time: i64) -> Vec<EveryJob> {
    let mut keys: Vec<(String, usize)> = Vec::new();
    c.everies
        .iter()
        .enumerate()
        .map(|(at_job, job)| {
            let base = match &job.daily {
                Some(daily) => format!("{} at {} in {}", job.name, daily.minute, daily.zone),
                None => format!("{} every {}", job.name, job.ms),
            };
            let count = if let Some(seen) = keys.iter_mut().find(|(key, _)| *key == base) {
                seen.1 += 1;
                seen.1
            } else {
                keys.push((base.clone(), 1));
                1
            };
            let key = if count == 1 { base } else { format!("{base} #{count}") };
            EveryJob { at_job, at: next_every(c, at_job, time), key, daily: job.daily.is_some(), placed: false }
        })
        .collect()
}

/// The job the clock is running: of `every`, its key, and of `after`, what its event says of it.
#[derive(Default)]
pub(crate) struct Running {
    pub(crate) every: Option<String>,
    pub(crate) job: Option<Value>,
}

/// What the event that runs a job of `after` says of it: which it was, by the event that scheduled it and its place; and
/// of one written before events said it, that the jobs of its effect and its arguments are done.
pub(crate) fn ran(job: &PendingJob) -> Value {
    job.sent.map_or_else(
        || {
            record(vec![
                ("op", Value::text("stop")),
                ("name", Value::text(job.name.as_str())),
                ("args", Value::List(job.args.clone().into())),
            ])
        },
        ran_mark,
    )
}

/// What an event of the clock says when it is a run of a job of `every`: which job, by its key.
pub(crate) fn every_mark(key: &str) -> Value {
    record(vec![("op", Value::text("every")), ("job", Value::text(key))])
}

impl EveryJob {
    /// The job of the program it is, by its place among them.
    pub(crate) fn at_job(&self) -> usize {
        self.at_job
    }

    /// The same job, next due after a time nothing in the log says of it.
    pub(crate) fn after(self, c: &Compiled, time: i64) -> EveryJob {
        EveryJob { at: next_every(c, self.at_job, time), placed: false, ..self }
    }

    /// When it is next due after a time the log says it ran at, or was first had by a server at: a period later, or the
    /// next time of day in its zone.
    pub(crate) fn due_after(&mut self, c: &Compiled, last: i64) {
        self.at = next_every(c, self.at_job, last);
        self.placed = true;
    }
}

impl World {
    /// Each job whose time came twice or more by `now` made due once: one at a time of day now, and one with a period at
    /// the last time it came, so its periods go on from where they were.
    pub(crate) fn catch_up(&mut self, now: i64) {
        let c = &self.c;
        for job in &mut self.every {
            if job.at > now || next_every(c, job.at_job, job.at) > now {
                continue;
            }
            let ms = c.everies[job.at_job].ms;
            job.at = if job.daily || ms <= 0 { now } else { now - (now - job.at) % ms };
        }
    }

    /// The jobs the log says nothing of placed from `now`, when a server first has them, which the root says from then
    /// on: a job of a week in a server started again each day is due a week after the first of them. Whether any was.
    pub(crate) fn place_jobs(&mut self, now: i64) -> bool {
        let c = self.c.clone();
        let mut placed = false;
        for job in self.every.iter_mut().filter(|job| !job.placed) {
            job.due_after(&c, now);
            self.placed.insert(job.key.clone(), now);
            placed = true;
        }
        // What the root says of the jobs is of those the program has.
        self.placed.retain(|key, _| self.every.iter().any(|job| job.key == *key));
        placed
    }

    /// The clock moves on by `ms`, and what falls due runs.
    ///
    /// # Errors
    /// When a call that falls due stops with a mistake the program cannot answer.
    pub fn advance(&mut self, ms: i64) -> Result<(), Thrown> {
        // What falls due runs as calls of its own, outside the call that moved the clock.
        let writes = self.writes.take();
        let draft = self.st.draft.take();
        // What falls due runs in the order it falls due, each event at the time it was due, so a job of `every` runs
        // once for each of its periods, however short, and what a job schedules runs at its time too.
        let until = self.st.time + ms;
        let mut ran = Ok(());
        while let Some(due) = self.job_due().filter(|due| *due <= until) {
            self.due_now = Some(due);
            let outer = self.carrying;
            self.carrying = true;
            ran = self.fire_jobs();
            self.carrying = outer;
            self.due_now = None;
            if ran.is_err() {
                break;
            }
            self.st.time = self.st.time.max(due);
        }
        self.st.time = self.st.time.max(until);
        let ran = ran.and_then(|()| {
            self.clear_kept();
            self.clear_closed()?;
            if self.delivery.auto {
                self.deliver_crossings()?;
            }
            Ok(())
        });
        self.writes = writes;
        self.st.draft = draft;
        if self.writes.is_none() {
            self.maybe_checkpoint();
        }
        ran
    }

    // The earliest time a job of `after` or of `every` is due.
    pub(crate) fn job_due(&self) -> Option<i64> {
        let c = &self.c;
        // A job whose call waits off the world is not due again meanwhile.
        let after = if self.in_flight.is_empty() {
            self.st.pending.first_due()
        } else {
            let waits = |job: &&PendingJob| !self.in_flight.contains(&job_key(job));
            self.st.pending.iter().filter(waits).map(|job| job.at).min()
        };
        let every = self.every.iter().filter(|job| c.everies[job.at_job].ms > 0).map(|job| job.at);
        after.into_iter().chain(every).min()
    }

    // The jobs of `after` that are due, and then the jobs of `every`, each as often as its period came. What is due by
    // the time the pass is at runs in it: what the pass schedules, or makes due by moving the time with its own
    // events, runs in the next.
    fn fire_jobs(&mut self) -> Result<(), Thrown> {
        let now = self.due_now.unwrap_or(self.st.time);
        let due: Vec<PendingJob> = self
            .st
            .pending
            .iter()
            .filter(|job| job.at <= now && !self.in_flight.contains(&job_key(job)))
            .cloned()
            .collect();
        for job in due {
            let clock = self.st.clock_id.clone();
            // On a node of a cluster, a job whose domain is another node's is sent there as a message.
            if self.elsewhere(&job.name, &job.args, &clock, job.tenant.as_ref()).is_some() {
                self.send_job(&job);
                continue;
            }
            let before = self.st.seq;
            let outer = std::mem::replace(&mut self.given_tenant, super::tenant::Given::of(job.tenant.as_ref()));
            // On a server, a job whose call asks another system waits for it off the world, and stays a job until its
            // call ends.
            self.running.job = Some(ran(&job));
            let outcome = self.clock_call(&job.name, job.args.clone(), super::call::Origin::Job(job_key(&job)));
            self.running.job = None;
            self.given_tenant = outer;
            let Some(outcome) = outcome? else {
                self.in_flight.insert(job_key(&job));
                continue;
            };
            let place = self.st.pending.iter().position(|held| *held == job);
            if self.st.seq > before {
                if let Some(place) = place {
                    self.st.pending.remove(place);
                }
                self.retries.remove(&job_key(&job));
                continue;
            }
            if let Outcome::Failed(failure) = &outcome
                && (failure == "busy" || failure == "quota")
            {
                self.retry_job(&job_key(&job), &job.name, failure);
                continue;
            }
            if let Some(place) = place {
                self.st.pending.remove(place);
            }
            self.retries.remove(&job_key(&job));
            self.refused(&job.name, job.args.clone(), &outcome, vec![ran(&job)]);
        }
        let c = self.c.clone();
        for place in 0..self.every.len() {
            let job = &c.everies[self.every[place].at_job];
            if job.ms <= 0 {
                continue;
            }
            // Each time that came while the clock moved runs once.
            while self.every[place].at <= now {
                // Its next time is set before it runs, so one that stops with a mistake is not run again at once, for ever.
                let at = self.every[place].at;
                self.every[place].at = next_every(&c, self.every[place].at_job, at);
                if let Err(thrown) = self.run_every(place) {
                    // A test stops at the mistake; a server says it, and goes on with what else is due.
                    if self.devices.clock.is_none() {
                        return Err(thrown);
                    }
                    self.server_log(format!("every {}: {}", self.every[place].key, thrown.said()));
                }
            }
        }
        Ok(())
    }

    // One run of a job of `every`, whose event says which job it was, so a restart knows when it last ran, whatever else
    // calls its effect. A run at a time of day is written to the log whether it commits or not, so the day's run is not
    // done again; and so is one whose arguments could not be worked out.
    fn run_every(&mut self, place: usize) -> Result<(), Thrown> {
        let c = self.c.clone();
        let job = &c.everies[self.every[place].at_job];
        let EveryJob { key, daily, .. } = self.every[place].clone();
        let clock = self.st.clock_id.clone();
        let mut args = Vec::new();
        for arg in &job.args {
            match self.eval(arg, &[], Mode::Effect, &clock) {
                Ok(arg) => args.push(arg),
                Err(thrown) => {
                    if daily {
                        let outcome = Outcome::Failed("unavailable".into());
                        self.refused(&job.name, Vec::new(), &outcome, vec![every_mark(&key)]);
                    }
                    return Err(thrown);
                }
            }
        }
        // On a node of a cluster, a job of `every` runs on one node: its domain's, or for one that touches none, the node
        // its name falls on.
        if !self.every_here(&job.name, if daily { &key } else { &job.name }, &args) {
            return Ok(());
        }
        let before = self.st.seq;
        // A call that waits off the world ends on its own, and the next period is not held for it.
        let origin = if daily {
            super::call::Origin::Daily { name: job.name.to_string(), args: args.clone(), key: key.clone() }
        } else {
            super::call::Origin::Every(key.clone())
        };
        self.running.every = Some(key.clone());
        let outcome = self.clock_call(&job.name, args.clone(), origin);
        self.running.every = None;
        if let Some(outcome) = outcome?
            && daily
            && self.st.seq == before
        {
            self.refused(&job.name, args, &outcome, vec![every_mark(&key)]);
        }
        Ok(())
    }

    /// A job of `after` that could not run for now, busy or over its quota, run again later, each time twice as late.
    pub(crate) fn retry_job(&mut self, key: &str, name: &str, failure: &str) {
        let tries = self.retries.entry(key.to_string()).or_insert(0);
        *tries += 1;
        let wait = (1000_i64 << (*tries).min(32)).min(RETRY_MAX);
        let at = self.st.time + wait;
        if let Some(job) = self.st.pending.iter_mut().find(|job| job_key(job) == key) {
            job.at = at;
        }
        #[allow(clippy::cast_precision_loss)]
        let seconds = wait as f64 / 1000.0;
        self.server_log(format!("{name} could not run ({failure}), and runs again in {seconds} s"));
    }

    // A call of the clock: none when, on a server, it waits off the world for another system, and ends later as what
    // made it says.
    fn clock_call(
        &mut self,
        name: &str,
        args: Vec<Value>,
        origin: super::call::Origin,
    ) -> Result<Option<Outcome>, Thrown> {
        let clock = self.st.clock_id.clone();
        if !self.outside.off_world {
            return self.call_in(name, "clock", args, Some(clock)).map(Some);
        }
        self.made_by = origin;
        self.parked = None;
        let asked = super::call::Asked { waits: true, ..super::call::Asked::default() };
        let (outcome, _) = self.call_asked(name, "clock", args, Some(clock), asked);
        self.made_by = super::call::Origin::Reply;
        Ok(if self.parked.take().is_some() { None } else { Some(outcome) })
    }

    // The event of a job the clock ran that was refused: it writes nothing and says why, and a replay of the log reads
    // it as the job being done.
    pub(crate) fn refused(&mut self, name: &str, args: Vec<Value>, outcome: &Outcome, schedule: Vec<Value>) {
        let why = match outcome {
            Outcome::Rejected(text) | Outcome::Failed(text) => text.clone(),
            Outcome::Done(_) | Outcome::Waiting => "refused".into(),
        };
        self.st.seq += 1;
        self.st.time = self.next_stamp();
        let event = Event {
            seq: self.st.seq,
            time: self.st.time,
            caller: self.st.clock_id.clone(),
            name: name.to_string(),
            args: Value::List(args.into()),
            result: record(vec![("refused", Value::text(why))]),
            reads: Value::List(Vec::new().into()),
            writes: Value::Rec(Rec::empty()),
            schema: self.schema(),
            schedule: Value::List(schedule.into()),
            gate_key: String::new(),
            declassify: Value::None,
            next: i64::from(self.next_id),
            call: String::new(),
            answers: Value::None,
        };
        self.st.log.push(event);
        self.persist();
    }

    // The values the program keeps for a time whose day has ended: forgotten, as one event of the clock, `keep`, and
    // then the keys of those days deleted, so every copy of the log loses them at once.
    fn clear_kept(&mut self) {
        let keeps = self
            .prog
            .records
            .keys()
            .filter_map(|name| self.prog.record(name))
            .any(|record| record.fields.iter().any(|field| field.keep.is_some()));
        if !keeps {
            // The keys of days a program that keeps nothing for a time no longer reads go at the end of their day too,
            // so the clock does not wake for them again.
            self.expire_keys();
            return;
        }
        let now = self.st.time;
        let mut after: Vec<(usize, Value)> = Vec::new();
        for (at, before) in self.st.shared.iter().enumerate() {
            let ended = before
                .any(&|item| matches!(item, Value::Personal(personal) if personal.until.is_some_and(|day| day <= now)));
            if ended {
                after.push((at, clear_ended(before.clone(), now)));
            }
        }
        if !after.is_empty() {
            let after = after.into_iter().map(|(at, value)| (at, value, None)).collect();
            self.clock_event("keep", vec![Value::Int(now)], after);
        }
        self.expire_keys();
    }

    // The keys of the days that ended deleted, in the world and then on the disk, once the log holds the event of the
    // clock that cleared their values: every copy of the log loses them at once.
    fn expire_keys(&mut self) {
        if self.keys.next_day().is_none_or(|day| day > self.st.time) {
            return;
        }
        self.keys.expire(self.st.time);
        if self.holding || self.disk_failed.is_some() {
            return;
        }
        if let Err(why) = self.delete_gone_keys() {
            self.server_log(format!("the log could not be written: {why}"));
            self.disk_failed = Some(why);
        }
    }

    // One event of the clock that writes `after`, as `keep` is: each value, with the slots of the rows it changed when
    // it says them, whose patch then costs those rows and not the rows the collection holds.
    pub(crate) fn clock_event(&mut self, name: &str, args: Vec<Value>, after: Vec<super::tenant::Cleared>) {
        let mut logged: Vec<(Arc<str>, Value)> = Vec::new();
        let mut rewritten = Vec::new();
        for (at, value, slots) in after {
            let before = self.st.shared[at].clone();
            let rows = match (&before, &value, slots) {
                (Value::List(was), Value::List(now), Some(slots)) => {
                    let known = *self.st.keyed[at].get_or_insert_with(|| rows_known(was));
                    if known { row_patch_at(was, now, &slots) } else { None }
                }
                _ => row_patch(&before, &value),
            };
            let entry =
                rows.clone().unwrap_or_else(|| record(vec![("before", before.clone()), ("after", value.clone())]));
            logged.push((self.c.shared[at].clone(), entry));
            rewritten.push(Rewritten { at, before, after: value, rows });
        }
        self.st.seq += 1;
        let event = Event {
            seq: self.st.seq,
            time: self.st.time,
            caller: self.st.clock_id.clone(),
            name: name.to_string(),
            args: Value::List(args.into()),
            result: Value::None,
            reads: Value::List(Vec::new().into()),
            writes: Value::Rec(Rec::sorted(logged)),
            schema: self.schema(),
            schedule: Value::List(Vec::new().into()),
            gate_key: String::new(),
            declassify: Value::None,
            next: i64::from(self.next_id),
            call: String::new(),
            answers: Value::None,
        };
        for item in &rewritten {
            self.st.shared[item.at] = item.after.clone();
            self.st.written[item.at] = true;
            // The rows of a collection patched are each known by an id still, as a commit's are.
            self.st.keyed[item.at] = item.rows.is_some().then_some(true);
        }
        self.st.log.push(event);
        self.note_event(Some(&rewritten));
        let changed: Vec<(Arc<str>, Value)> =
            rewritten.iter().map(|item| (self.c.shared[item.at].clone(), item.after.clone())).collect();
        self.surf.last_changed = if self.carrying {
            super::surface::merged(std::mem::take(&mut self.surf.last_changed), changed)
        } else {
            changed
        };
        self.surf.cause_caller = None;
        self.surf.cause_before = Vec::new();
        self.note_session(name, None);
    }
}

// What a job of `after` is known by while it waits: the event that scheduled it and its place there; and one written
// before events said it, its effect, its arguments, and who sent it.
pub(crate) fn job_key(job: &PendingJob) -> String {
    if let Some((seq, ord)) = job.sent {
        return format!("{seq}:{ord}");
    }
    let args: Vec<String> = job.args.iter().map(Value::key).collect();
    format!("{}\0{}\0{}", job.name, job.owner.as_deref().unwrap_or(""), args.join("\0"))
}
