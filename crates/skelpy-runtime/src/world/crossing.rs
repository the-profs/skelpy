//! The messages a world sends itself (docs/design/foundation.md, "Messages"): each `after` with a key waits in the
//! outbox until it is due and first of its intention, and is then taken by its effect, as the clock, in an event that
//! marks it done; one its effect refuses goes to its `else`, and one that could not run now is tried again later.

use super::{Outcome, Thrown, World};
use crate::outside::{Asked, Written};
use skelpy_core::log::event::{CROSS, Crossing, Event, conflict_mark, record};
use skelpy_core::syntax::ast::Source;
use skelpy_core::value::personal::subjects;
use skelpy_core::value::{Rec, Value};
use std::collections::HashSet;
use std::sync::Arc;

/// How many writes a database takes at once; the others wait in the outbox, in their order.
const WRITERS: usize = 8;

/// The longest a message that was not delivered waits before it is tried again.
const RETRY_MAX: i64 = 3_600_000;

/// What became of a message: taken, refused, or to be run later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ran {
    Done,
    Refused,
    Later,
}

impl World {
    /// The messages that are due delivered, round after round, until a round delivers none: order is kept within an
    /// intention, and a message that cannot be delivered now holds back the later ones of its own intention alone.
    pub(crate) fn deliver_crossings(&mut self) -> Result<usize, Thrown> {
        if self.delivery.running {
            return Ok(0);
        }
        self.delivery.running = true;
        let outer = self.carrying;
        self.carrying = true;
        let delivered = self.deliver_rounds();
        self.carrying = outer;
        self.delivery.running = false;
        delivered
    }

    fn deliver_rounds(&mut self) -> Result<usize, Thrown> {
        let mut count = 0;
        let mut skip: HashSet<i64> = HashSet::new();
        loop {
            let mut delivered = false;
            for job in self.ready(&skip) {
                if skip.contains(&job.intent) {
                    continue;
                }
                if self.receive(&job)? == "done" {
                    count += 1;
                    delivered = true;
                } else {
                    skip.insert(job.intent);
                }
            }
            if !delivered {
                return Ok(count);
            }
        }
    }

    // The messages that are due and first of their intention, earliest intention first: to effects, and to each
    // database as many writes as it takes at once, which it answers before the pass goes on.
    fn ready(&self, skip: &HashSet<i64>) -> Vec<Crossing> {
        let due = |job: &&Crossing| job.at <= self.st.time && !skip.contains(&job.intent);
        let mut ready: Vec<Crossing> = Vec::new();
        for group in self.st.outbox.head_groups() {
            let heads = self.st.outbox.heads_of(group).iter().filter_map(|id| self.st.outbox.get(*id));
            if group.is_empty() {
                ready.extend(heads.filter(|job| job.kind != "forget").filter(due).cloned());
            } else {
                ready.extend(heads.filter(due).take(WRITERS).cloned());
            }
        }
        ready.sort_by(|a, b| a.intent.cmp(&b.intent).then(a.ord.cmp(&b.ord)));
        ready
    }

    // Whether a message was sent before under its key with other arguments.
    pub(crate) fn mismatch(&mut self, job: &Crossing) -> bool {
        if job.kind == "forget" {
            return false;
        }
        let Some(known) = self.cross_hash.get(&job.key).cloned() else { return false };
        let hash = self.hash_of(job);
        !hash.is_empty() && known != hash
    }

    pub(crate) fn hash_of(&mut self, job: &Crossing) -> String {
        if job.hash.is_empty() { self.hash_args(&job.args) } else { job.hash.clone() }
    }

    pub(crate) fn receive(&mut self, job: &Crossing) -> Result<&'static str, Thrown> {
        if job.kind == "forget" {
            return Ok("later");
        }
        if self.mismatch(job) {
            let hash = self.hash_of(job);
            let mark = conflict_mark(&job.key, &hash);
            if self.done_cross.contains(&mark) {
                return Ok("duplicate");
            }
            if job.at > self.st.time {
                return Ok("later");
            }
            let listed =
                self.st.outbox.with_key(&job.key).into_iter().find(|id| {
                    self.st.outbox.get(*id).is_some_and(|item| item.intent == job.intent && item.hash == hash)
                });
            let Some(listed) = listed else { return Ok("duplicate") };
            if self.st.outbox.head(job.intent) != Some(listed) {
                return Ok("held");
            }
            let listed = self.st.outbox.delete(listed).expect("the message just found");
            self.last_crossing = Some(listed.clone());
            let gate = format!("{CROSS}{mark}");
            return Ok(match self.run_follow(&listed, &listed.else_name, &listed.else_args, "else", Some(gate))? {
                Ran::Done => "done",
                Ran::Later => {
                    self.st.outbox.add(listed);
                    "held"
                }
                Ran::Refused => self.retry_later(listed),
            });
        }
        if self.done_cross.contains(&job.key) {
            return Ok("duplicate");
        }
        if job.at > self.st.time {
            return Ok("later");
        }
        let listed = self
            .st
            .outbox
            .with_key(&job.key)
            .into_iter()
            .find(|id| self.st.outbox.get(*id).is_some_and(|item| item.intent == job.intent));
        let Some(listed) = listed else { return Ok("duplicate") };
        if self.st.outbox.head(job.intent) != Some(listed) {
            return Ok("held");
        }
        let listed = self.st.outbox.delete(listed).expect("the message just found");
        self.last_crossing = Some(listed.clone());
        if let Some((db, sql)) = listed.exec.clone() {
            return self.receive_write(listed, &db, &sql);
        }
        let then = if listed.then_name.is_empty() { None } else { Some(&listed) };
        let ran = self.run_crossing(listed.tenant.as_ref(), &listed.name, &listed.args, None, then)?;
        match ran {
            Ran::Done => return Ok("done"),
            Ran::Later => {
                self.st.outbox.add(listed);
                return Ok("held");
            }
            Ran::Refused => {}
        }
        // A `then` follows a message that was taken. What took it is done, so one that refuses is not sent again.
        if listed.kind == "then" {
            self.server_log(format!("{} refused what followed {}, and is not sent again", listed.name, listed.source));
            return Ok(if self.acknowledge(&listed) { "done" } else { self.retry_later(listed) });
        }
        Ok(match self.run_follow(&listed, &listed.else_name, &listed.else_args, "else", None)? {
            Ran::Done => "done",
            Ran::Later => {
                self.st.outbox.add(listed);
                "held"
            }
            Ran::Refused => self.retry_later(listed),
        })
    }

    // A write is sent once it is first at the head of its intention, and the message waits for its answer. With it,
    // `then` records that it was done, or `else` that it was refused: each of them is the event that marks the message
    // done. A database that could not be reached is tried again, longer each time.
    fn receive_write(&mut self, job: Crossing, db: &str, sql: &str) -> Result<&'static str, Thrown> {
        let key = job.key.split_once('|').map_or(job.key.as_str(), |(_, rest)| rest).to_string();
        match self.send_write(&job, db, sql) {
            Err((why, true)) => {
                self.server_log(format!("{db}: {why}"));
                Ok(self.retry_later(job))
            }
            Ok(Written::Done) => {
                if job.then_name.is_empty() {
                    self.acknowledge(&job);
                    return Ok("done");
                }
                match self.run_follow(&job, &job.then_name, &job.then_args, "then", None)? {
                    Ran::Done => Ok("done"),
                    Ran::Later => {
                        self.st.outbox.add(job);
                        Ok("held")
                    }
                    // The write is in the database, so it is not sent again: the message is done, and the server log
                    // says that what records it refused.
                    Ran::Refused => {
                        self.server_log(format!(
                            "{db}: the write of {key} was done, and {} refused to record it",
                            job.then_name
                        ));
                        self.acknowledge(&job);
                        Ok("done")
                    }
                }
            }
            refused => {
                self.server_log(match refused {
                    Ok(_) => format!(
                        "{db}: the key {key} was written before with another statement or other values, so this one is not"
                    ),
                    Err((why, _)) => format!("{db}: {why}"),
                });
                Ok(match self.run_follow(&job, &job.else_name, &job.else_args, "else", None)? {
                    Ran::Done => "done",
                    Ran::Later => {
                        self.st.outbox.add(job);
                        "held"
                    }
                    Ran::Refused => self.retry_later(job),
                })
            }
        }
    }

    // The write goes to its database, or, for a delete a forget asked of a service, to the service: what it came to, or
    // why not, and whether the same write may be done later.
    fn send_write(&mut self, job: &Crossing, db: &str, sql: &str) -> Result<Written, (String, bool)> {
        let prog = self.prog.clone();
        let secret = prog.secret(db);
        if let Some(secret) =
            secret.filter(|secret| secret.source == Source::Http && job.name == format!("{db}.forget"))
        {
            if !secret.address.as_deref().unwrap_or("").starts_with("memory://") {
                return Err((
                    "a service is reached in the build in Rust only as its stand-in, memory://".to_string(),
                    true,
                ));
            }
            return self
                .outside
                .answer(db, false, &Asked::Delete(sql.to_string()))
                .map(|_| Written::Done)
                .map_err(|why| (why, true));
        }
        let Some(secret) = secret.filter(|secret| {
            matches!(secret.source, Source::Connect | Source::Sqlite | Source::Postgres | Source::Mysql)
        }) else {
            return Err((format!("{db} is not a connection of this program"), false));
        };
        let at = self.st.secrets.iter().position(|(held, _)| **held == *db);
        if at.and_then(|at| self.st.material.get(at)).is_some_and(|material| material == "down") {
            return Err((format!("connection {db} is down"), true));
        }
        // A person forgotten before the write was sent is not written to the database: the write is refused, and `else`
        // records that it was not done.
        if job.args.iter().any(|arg| arg.any(&|item| matches!(item, Value::Forgotten))) {
            return Err(("a value of the write was forgotten before it was sent, so it is not sent".into(), false));
        }
        let mut databases = self.outside.databases();
        if secret.source == Source::Connect && !databases.files.contains_key(db) {
            return databases.write(db, sql, &job.args, &job.key, &job.hash).map_err(|why| (why, false));
        }
        if !databases.files.contains_key(db) {
            if secret.source != Source::Sqlite {
                return Err(("a database of this kind is not in the build in Rust yet".into(), true));
            }
            let address = at.and_then(|at| self.st.material.get(at)).cloned().unwrap_or_default();
            // An address that is not set is a server that is not ready yet, which an operator mends.
            if address.is_empty() {
                return Err((format!("{} is not set, so the database is not reached", secret.env), true));
            }
            let path = self.outside.data_dir.join(address);
            databases.files.insert(db.to_string(), crate::outside::sqlite::Sqlite::new(&path));
        }
        let file = databases.files.get_mut(db).ok_or_else(|| ("the database is not open".to_string(), true))?;
        file.exec(sql, &job.args, &job.key, &job.hash)
    }

    // The `else` of a message its effect refused, or the `then` of a write that was done, run here.
    pub(crate) fn run_follow(
        &mut self,
        job: &Crossing,
        name: &str,
        args: &[Value],
        tag: &str,
        gate: Option<String>,
    ) -> Result<Ran, Thrown> {
        if name.is_empty() {
            return Ok(Ran::Refused);
        }
        // On a node of a cluster, an `else`, or the `then` of a write, whose domain is another node's is sent there as a
        // message of its own.
        let clock = self.st.clock_id.clone();
        if self.elsewhere(name, args, &clock, job.tenant.as_ref()).is_none() {
            return self.run_crossing(job.tenant.as_ref(), name, args, gate, None);
        }
        let mut people: Vec<Value> = Vec::new();
        for arg in args {
            for person in subjects(arg) {
                if !people.contains(&person) {
                    people.push(person);
                }
            }
        }
        let mut fields = vec![
            ("op", Value::text("after")),
            ("name", Value::text(name)),
            ("args", Value::List(args.to_vec().into())),
            ("at", Value::Int(self.st.time)),
            ("key", Value::text(format!("{tag}|{}", job.key))),
            ("hash", Value::text(self.hash_args(args))),
            ("from", Value::text(self.origin.as_str())),
            ("undo", Value::text("")),
            ("undoArgs", Value::List(Vec::new().into())),
        ];
        if let Some(tenant) = &job.tenant {
            fields.push(("tenant", tenant.clone()));
        }
        let gate = gate.unwrap_or_else(|| format!("{CROSS}{}", job.key));
        let before = self.st.seq;
        self.mark_event(tag, people, gate, vec![record(fields)]);
        Ok(if self.st.seq > before { Ran::Done } else { Ran::Later })
    }

    // Whether the effect of a message took it, refused it, or could not run now because what it needs is held. Only a
    // refusal sends it to its `else`: a message that could not run yet is not one that failed.
    pub(crate) fn run_crossing(
        &mut self,
        tenant: Option<&Value>,
        name: &str,
        args: &[Value],
        gate: Option<String>,
        then: Option<&Crossing>,
    ) -> Result<Ran, Thrown> {
        let before = self.st.seq;
        let key = self.last_crossing.as_ref().map_or_else(String::new, |last| last.key.clone());
        self.turn.forced_gate_key = gate.unwrap_or_else(|| format!("{CROSS}{key}"));
        self.turn.forced_then = then.map(|then| self.then_op(then));
        let clock = self.st.clock_id.clone();
        let outer = std::mem::replace(&mut self.given_tenant, super::tenant::Given::of(tenant));
        let outcome = self.call_in(name, "clock", args.to_vec(), Some(clock));
        self.given_tenant = outer;
        self.turn.forced_gate_key = String::new();
        self.turn.forced_then = None;
        let outcome = outcome?;
        if outcome.ok() && self.st.seq > before {
            return Ok(Ran::Done);
        }
        Ok(match outcome {
            Outcome::Failed(failure) if failure == "busy" || failure == "quota" => Ran::Later,
            Outcome::Waiting => Ran::Later,
            _ => Ran::Refused,
        })
    }

    // The `then` of a message, as the event that takes the message schedules it. Its key is the effect it calls and
    // the message's own key, so it is one for each message, and is sent again with that key, not twice.
    fn then_op(&mut self, job: &Crossing) -> Value {
        let hash = self.hash_args(&job.then_args);
        let mut fields = vec![
            ("op", Value::text("then")),
            ("name", Value::text(job.then_name.as_str())),
            ("args", Value::List(job.then_args.clone().into())),
            ("at", Value::Int(self.st.time)),
            ("key", Value::text(format!("{}|{}", job.then_name, job.key))),
            ("hash", Value::text(hash)),
            ("from", Value::text(self.origin.as_str())),
        ];
        if let Some(tenant) = &job.tenant {
            fields.push(("tenant", tenant.clone()));
        }
        record(fields)
    }

    // An event of the clock that marks a message done.
    pub(crate) fn acknowledge(&mut self, job: &Crossing) -> bool {
        if self.done_cross.contains(&job.key) {
            return true;
        }
        let mut people: Vec<Value> = Vec::new();
        if job.kind != "forget" {
            for arg in job.args.iter().chain(&job.else_args).chain(&job.then_args) {
                for person in subjects(arg) {
                    if !people.contains(&person) {
                        people.push(person);
                    }
                }
            }
        }
        self.mark_event("ack", people, format!("{CROSS}{}", job.key), Vec::new());
        true
    }

    // An event the clock commits that changes no value: it marks a message done by its key, and sends what it holds.
    pub(crate) fn mark_event(&mut self, name: &str, people: Vec<Value>, gate_key: String, schedule: Vec<Value>) {
        self.st.seq += 1;
        let event = Event {
            seq: self.st.seq,
            time: self.st.time,
            caller: self.st.clock_id.clone(),
            name: name.to_string(),
            args: Value::List(people.into()),
            result: Value::None,
            reads: Value::List(Vec::new().into()),
            writes: Value::Rec(Arc::new(Rec::default())),
            schema: self.schema(),
            schedule: Value::List(schedule.into()),
            gate_key,
            declassify: Value::None,
            next: i64::from(self.next_id),
            call: String::new(),
        };
        self.st.log.push(event);
        self.note_event(None);
    }

    // A message that was not delivered, tried again later, longer each time.
    fn retry_later(&mut self, mut job: Crossing) -> &'static str {
        let key = format!("{}\0{}", job.key, job.intent);
        let tries = self.retries.entry(key).or_insert(0);
        *tries += 1;
        let wait = (1000_i64 << (*tries).min(32)).min(RETRY_MAX);
        job.at = self.st.time + wait;
        #[allow(clippy::cast_precision_loss)]
        let seconds = wait as f64 / 1000.0;
        let name = job.name.clone();
        self.st.outbox.add(job);
        self.server_log(format!("{name} was not delivered, and is tried again in {seconds} s"));
        "retry"
    }
}
