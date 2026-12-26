//! The clock of a world (docs/design/foundation.md, "Time"): it moves by each commit and by `at` in a test, and what
//! falls due as it moves runs, each as one event of the clock: a job of `after`, a job of `every`, and the clearing of
//! a person's values the program keeps for a time.

use super::call::{Asked, Origin, Rewritten};
use super::compile::Compiled;
use super::scope::Mode;
use super::{Outcome, Thrown, World};
use skelpy_core::log::event::{Event, PendingJob, logged_write, ran_mark, record};
use skelpy_core::log::jobs::JobId;
use skelpy_core::log::rows::{row_patch, row_patch_at, rows_known};
use skelpy_core::value::personal::{clear_ended, redact};
use skelpy_core::value::time::write_duration;
use skelpy_core::value::{Rec, Value};
use skelpy_core::zones::{Zone, next_at};
use std::sync::Arc;

/// The longest what could not run waits before it is tried again.
const RETRY_MAX: i64 = 3_600_000;

/// How long what could not run this many times waits before it is tried again: each time twice as long.
pub(crate) fn wait_after(tries: u32) -> i64 {
    (1000_i64 << tries.min(32)).min(RETRY_MAX)
}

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
    // The run that could not be made when it was due, tried again before the next: when, none while its call waits, for
    // which time it was due, and how many times it was tried.
    again: Option<Again>,
}

#[derive(Clone, Copy, Debug)]
struct Again {
    at: Option<i64>,
    due: i64,
    tries: u32,
}

/// One run of a job of `every`: the job, by its key, the time it was due, and what its effect is given.
#[derive(Clone, Debug)]
pub(crate) struct EveryRun {
    pub(crate) key: String,
    pub(crate) due: i64,
    args: Vec<Value>,
}

impl EveryRun {
    /// What it was given with nothing of these people in it.
    pub(crate) fn redact(&mut self, people: &[Value]) {
        for person in people {
            for arg in &mut self.args {
                *arg = redact(std::mem::take(arg), person);
            }
        }
    }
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
            EveryJob {
                at_job,
                at: next_every(c, at_job, time),
                key,
                daily: job.daily.is_some(),
                placed: false,
                again: None,
            }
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

    /// Due when the same job of the program before was.
    pub(crate) fn goes_on_from(&mut self, before: &EveryJob) {
        (self.at, self.again) = (before.at, before.again);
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
        self.advance_to(self.st.time + ms, false)
    }

    /// The clock moves on to `until`, and what falls due runs, up to the first that asks another system when it
    /// `stops_to_ask`: the clock then stands where that was due.
    ///
    /// # Errors
    /// When a call that falls due stops with a mistake the program cannot answer.
    pub(crate) fn advance_to(&mut self, mut until: i64, stops_to_ask: bool) -> Result<(), Thrown> {
        // What falls due runs as calls of its own, outside the call that moved the clock.
        let writes = self.writes.take();
        let draft = self.st.draft.take();
        // What falls due runs in the order it falls due, each event at the time it was due, so a job of `every` runs
        // once for each of its periods, however short, and what a job schedules runs at its time too.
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
            if stops_to_ask && !self.asks.is_empty() {
                until = due;
                break;
            }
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

    /// What is due by now and did not run yet, run: what a server that started again finds, and what waited for as many
    /// as ask a system at once.
    ///
    /// # Errors
    /// When a call that falls due stops with a mistake the program cannot answer.
    pub(crate) fn run_due(&mut self) -> Result<(), Thrown> {
        if self.job_due().is_some_and(|due| due <= self.st.time) { self.advance(0) } else { Ok(()) }
    }

    // The earliest time a job of `after` or of `every` is due that may run now: one whose effect asks a system that is
    // asked as much as it is at once is due as one of the calls that ask it ends.
    pub(crate) fn job_due(&self) -> Option<i64> {
        let c = &self.c;
        let after = self.st.pending.first_due(|effect| self.has_room(effect));
        let every = self.every.iter().filter(|job| c.everies[job.at_job].ms > 0);
        let every = every.flat_map(|job| [Some(job.at), job.again.and_then(|again| again.at)]).flatten();
        after.into_iter().chain(every).min()
    }

    // The jobs of `after` that are due, and then the jobs of `every`, each as often as its period came. What is due by
    // the time the pass is at runs in it: what the pass schedules, or makes due by moving the time with its own
    // events, runs in the next.
    fn fire_jobs(&mut self) -> Result<(), Thrown> {
        let now = self.due_now.unwrap_or(self.st.time);
        let before = self.st.pending.next_id();
        while let Some(id) = self.st.pending.next_due(now, before, |effect| self.has_room(effect)) {
            self.run_job(id)?;
        }
        let c = self.c.clone();
        for place in 0..self.every.len() {
            if c.everies[self.every[place].at_job].ms <= 0 {
                continue;
            }
            // Each time that came while the clock moved runs once.
            while self.every[place].at <= now {
                // Its next time is set before it runs, so one that stops with a mistake is not run again at once, for ever.
                let due = self.every[place].at;
                self.every[place].at = next_every(&c, self.every[place].at_job, due);
                self.every[place].again = None;
                self.run_every(place, due)?;
            }
            if let Some(again) = self.every[place].again.filter(|again| again.at.is_some_and(|at| at <= now)) {
                self.run_every(place, again.due)?;
            }
        }
        Ok(())
    }

    // A job of `after` that is due, run: its call ends, or waits, and the job with it until it ends.
    fn run_job(&mut self, id: JobId) -> Result<(), Thrown> {
        let Some(job) = self.st.pending.get(id).cloned() else { return Ok(()) };
        let clock = self.st.clock_id.clone();
        // On a node of a cluster, a job whose domain is another node's is sent there as a message.
        if self.elsewhere(&job.name, &job.args, &clock, job.tenant.as_ref()).is_some() {
            self.send_job(&job);
            // One the log did not take is sent later.
            self.st.pending.put_off(id, self.st.time, wait_after);
            return Ok(());
        }
        let outer = std::mem::replace(&mut self.given_tenant, super::tenant::Given::of(job.tenant.as_ref()));
        self.running.job = Some(ran(&job));
        let outcome = self.clock_call(&job.name, job.args, Origin::Job(id));
        self.running.job = None;
        self.given_tenant = outer;
        match outcome? {
            Some(outcome) => self.settle_job(id, &outcome),
            None => self.st.pending.away(id),
        }
        Ok(())
    }

    /// What becomes of a job of `after` whose call ended: the event of one that committed says it ran; one that could
    /// not run now runs again later; and one that was refused, or that would do twice what it did, is done, by an event
    /// of the clock that says why.
    pub(crate) fn settle_job(&mut self, id: JobId, outcome: &Outcome) {
        let Some(job) = self.st.pending.get(id) else { return };
        // The event of a job written before events said which they ran is the job's own.
        if job.sent.is_none() && outcome.ok() {
            self.st.pending.remove(id);
            return;
        }
        let name = job.name.clone();
        if let Some(failure) = self.may_run_again(outcome) {
            if let Some(wait) = self.st.pending.put_off(id, self.st.time, wait_after) {
                self.said_again(&name, &failure, wait);
            }
            return;
        }
        self.said_given_up(&name, outcome);
        if let Some(job) = self.st.pending.remove(id) {
            let mark = ran(&job);
            self.refused(&job.name, job.args, outcome, vec![mark]);
        }
    }

    /// Whether what the clock ran, and ended so, may run again later, and the failure it ended with: it was busy, or
    /// over a quota, or another system did not answer it for now; and it posted nothing that would then be posted twice.
    pub(crate) fn may_run_again(&self, outcome: &Outcome) -> Option<String> {
        let Outcome::Failed(failure) = outcome else { return None };
        let asking = &self.outside.asking;
        let again = matches!(failure.as_str(), "busy" | "quota") || asking.unanswered;
        (again && !asking.posted).then(|| failure.clone())
    }

    /// What the server's log says of what could not run now, and is run again.
    pub(crate) fn said_again(&mut self, name: &str, failure: &str, wait: i64) {
        #[allow(clippy::cast_precision_loss)]
        let seconds = wait as f64 / 1000.0;
        let line = format!("{name} could not run ({failure}), and runs again in {seconds} s");
        // One that did not run for a system that did not answer has said so already.
        if self.outside.asking.unanswered {
            self.server_log(line);
        } else {
            self.say_why(name, name, line);
        }
    }

    /// The same of what is not run again. A `reject` is the program's own answer, and nothing is said of it.
    pub(crate) fn said_given_up(&mut self, name: &str, outcome: &Outcome) {
        if let Outcome::Failed(failure) = outcome {
            let posted = if self.outside.asking.posted { ", since what it posted may be posted twice" } else { "" };
            self.server_log(format!("{name} could not run ({failure}), and is not run again{posted}"));
        }
    }

    // One run of a job of `every`, whose event says which job it was, so a restart knows when it last ran, whatever else
    // calls its effect.
    fn run_every(&mut self, place: usize, due: i64) -> Result<(), Thrown> {
        let c = self.c.clone();
        let job = &c.everies[self.every[place].at_job];
        let EveryJob { key, daily, .. } = self.every[place].clone();
        let clock = self.st.clock_id.clone();
        let mut args = Vec::new();
        for arg in &job.args {
            match self.eval(arg, &[], Mode::Effect, &clock) {
                Ok(arg) => args.push(arg),
                Err(thrown) => {
                    // The next time it is due comes, and the day's run is not made again.
                    self.every[place].again = None;
                    if daily {
                        let outcome = Outcome::Failed("unavailable".into());
                        self.refused(&job.name, Vec::new(), &outcome, vec![every_mark(&key)]);
                    }
                    // A test stops at the mistake; a server says it, and goes on with what else is due.
                    if self.devices.clock.is_none() {
                        return Err(thrown);
                    }
                    let said = self.every_said(&self.every[place]);
                    self.say_why(&job.name, &said, thrown.said().to_string());
                    return Ok(());
                }
            }
        }
        // On a node of a cluster, a job of `every` runs on one node: its domain's, or for one that touches none, the node
        // its name falls on.
        if !self.every_here(&job.name, if daily { &key } else { &job.name }, &args) {
            return Ok(());
        }
        // A call that waits ends on its own, and the next period is not held for it.
        let run = EveryRun { key: key.clone(), due, args: args.clone() };
        if !self.has_room(&job.name) {
            self.settle_every(run, &Outcome::Failed("busy".into()));
            return Ok(());
        }
        self.running.every = Some(key);
        let outcome = self.clock_call(&job.name, args, Origin::Every(run.clone()));
        self.running.every = None;
        match outcome {
            Ok(Some(outcome)) => self.settle_every(run, &outcome),
            Ok(None) => self.every[place].again = self.every[place].again.map(|again| Again { at: None, ..again }),
            Err(thrown) if self.devices.clock.is_none() => return Err(thrown),
            Err(thrown) => {
                self.every[place].again = None;
                let said = self.every_said(&self.every[place]);
                self.say_why(&job.name, &said, thrown.said().to_string());
            }
        }
        Ok(())
    }

    /// The jobs of `every`, each by its effect and as it is said, with when it runs next, and how many times the run it is
    /// to make did not run.
    pub(crate) fn every_next(&self) -> impl Iterator<Item = (&str, String, i64, u32)> {
        self.every.iter().map(|job| {
            let next = job.again.and_then(|again| again.at).unwrap_or(job.at);
            let tries = job.again.map_or(0, |again| again.tries);
            (self.c.everies[job.at_job].name.as_ref(), self.every_said(job), next, tries)
        })
    }

    // A job of `every` as it is said: `tick every 1.s`, or `close at 09:00 in Europe/Rome`.
    fn every_said(&self, job: &EveryJob) -> String {
        let job = &self.c.everies[job.at_job];
        match &job.daily {
            Some(daily) => {
                format!("{} at {:02}:{:02} in {}", job.name, daily.minute / 60, daily.minute % 60, daily.zone)
            }
            None => format!("{} every {}", job.name, write_duration(job.ms)),
        }
    }

    /// What becomes of a run of a job of `every` that ended: one that could not be made now is made again later, when
    /// that is before the next; and one at a time of day that was refused is written to the log, so the day's run is not
    /// made again.
    pub(crate) fn settle_every(&mut self, run: EveryRun, outcome: &Outcome) {
        let c = self.c.clone();
        let Some(place) = self.every.iter().position(|job| job.key == run.key) else { return };
        let EveryJob { at_job, at, again, daily, .. } = self.every[place];
        // The job ran again since, at its next time.
        let latest = again.is_none_or(|again| again.due == run.due);
        let name = &c.everies[at_job].name;
        if let Some(failure) = self.may_run_again(outcome) {
            let tries = again.filter(|_| latest).map_or(0, |again| again.tries) + 1;
            let wait = wait_after(tries);
            if latest && self.st.time + wait < at {
                self.every[place].again = Some(Again { at: Some(self.st.time + wait), due: run.due, tries });
                self.said_again(name, &failure, wait);
                return;
            }
        }
        if latest {
            self.every[place].again = None;
        }
        if !outcome.ok() {
            self.said_given_up(name, outcome);
            if daily {
                self.refused(name, run.args, outcome, vec![every_mark(&run.key)]);
            }
        }
    }

    // A call of the clock: none when, on a server, it waits, for another system or behind another call, and ends later as
    // what made it says.
    pub(crate) fn clock_call(
        &mut self,
        name: &str,
        args: Vec<Value>,
        origin: Origin,
    ) -> Result<Option<Outcome>, Thrown> {
        let clock = self.st.clock_id.clone();
        if !self.outside.off_world {
            return self.call_in(name, "clock", args, Some(clock)).map(Some);
        }
        self.made_by = origin;
        self.parked = None;
        let asked = Asked { waits: true, ..Asked::default() };
        // A test stops at a mistake the program cannot answer, which a server says and goes on.
        let ended = if self.outside.is_of_a_test() {
            self.call_with(name, "clock", args, Some(clock), asked)
        } else {
            Ok(self.call_asked(name, "clock", args, Some(clock), asked))
        };
        self.made_by = Origin::Reply;
        let (outcome, _) = ended?;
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
            schema: Arc::default(),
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
        self.let_go_of_ended();
        if self.holding || self.disk_failed.is_some() {
            return;
        }
        if let Err(why) = self.delete_gone_keys() {
            self.disk_refused(why);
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
            let entry = logged_write(rows.as_ref(), &before, &value, !self.st.written[at]);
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
            schema: Arc::default(),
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
        self.note_session(name);
    }
}
