//! The messages a world sends itself (docs/design/foundation.md, "Messages"): each `after` with a key waits in the
//! outbox until it is due and first of its intention, and is then taken by its effect, as the clock, in an event that
//! marks it done; one its effect refuses goes to its `else`, and one that could not run now is tried again later.

use super::call::{Heard, Origin};
use super::clock::wait_after;
use super::{Outcome, Thrown, World};
use crate::outside::{Again, Asked, Fault, Written};
use skelpy_core::log::event::{CROSS, Crossing, Event, conflict_mark, record};
use skelpy_core::log::outbox::JobId;
use skelpy_core::map::Set;
use skelpy_core::syntax::ast::Source;
use skelpy_core::value::personal::subjects;
use skelpy_core::value::{Rec, Value};

/// How many writes a database takes at once; the others wait in the outbox, in their order.
const WRITERS: usize = 8;

/// How many writes of a file of SQLite a round delivers, one after the other: as many as a server makes together
/// inside its turn, which holds every other call no longer than a moment.
const TOGETHER: usize = 32;

// Where a write of a server goes now.
enum Goes {
    // Nowhere off the world: it is answered here, at once or with what is wrong with it, or its answer has come or is
    // awaited.
    Here,
    // Off the world, by this ask.
    Off(Box<crate::outside::Ask>),
    // Into the file with the others the round delivers to it, once the round has gone through its messages.
    Together,
}

/// What became of a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ran {
    /// Its effect took it.
    Done,
    /// Its effect refused it.
    Refused,
    /// The same, and its effect is not run again for it: it would post twice what it posted.
    Over,
    /// It runs as soon as what it needs is free, or as its call is answered.
    Later,
    /// Another system did not answer it, and it runs again some time later.
    Unanswered,
}

// The people a message is of, whom the event that marks it done says.
pub(crate) fn people_in(job: &Crossing) -> Vec<Value> {
    let mut people: Vec<Value> = Vec::new();
    if !job.for_node() {
        for person in job.args.iter().chain(&job.else_args).chain(&job.then_args).flat_map(subjects) {
            if !people.contains(&person) {
                people.push(person);
            }
        }
    }
    people
}

// Whether a write lost a value since it was sent: one of a person who was forgotten, which no other system is given.
fn lost_a_value(job: &Crossing) -> bool {
    job.args.iter().any(|arg| arg.any(&|item| matches!(item, Value::Forgotten)))
}

// Whether a message is a job without a key, sent to the node that runs it by the key `send_job` made of its opening and
// its event: it runs once, and one its effect refuses is done, as it is where the job was sent.
pub(crate) fn of_a_job(key: &str) -> bool {
    let sent = key.strip_prefix("job|").and_then(|key| key.split_once('|')).and_then(|(sent, _)| sent.split_once(':'));
    sent.is_some_and(|(opened, seq)| {
        i64::from_str_radix(opened, 16).is_ok() && !seq.is_empty() && seq.bytes().all(|digit| digit.is_ascii_digit())
    })
}

// How many messages are delivered at most before what they committed is written.
const HELD_MOST: usize = 1024;

impl World {
    /// The messages that are due delivered, round after round, until a round delivers none: order is kept within an
    /// intention, and a message that cannot be delivered now holds back the later ones of its own intention alone.
    pub(crate) fn deliver_crossings(&mut self) -> Result<usize, Thrown> {
        // What a commit held for the server's turn sent goes out when the turn is written.
        if self.delivery.running || self.holding {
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

    // What leaves the log goes out once the commit that sent it is on the disk, so nothing is done outside that the
    // log may not come to hold. A message to an effect of this log that asks nothing outside does not wait for that:
    // its commit comes after the one that sent it, in a log that never holds the later of two events without the
    // earlier. So the messages are delivered round after round with nothing written, for as long as a round delivers
    // one, and what they committed is made durable together, with the turn that sent them when a server's turn did:
    // one wait for the disk, however many they are and however far from the turn. Then what waited for the disk goes
    // out, the same way.
    fn deliver_rounds(&mut self) -> Result<usize, Thrown> {
        let mut count = 0;
        let mut skip: Set<i64> = Set::default();
        loop {
            let on_disk = self.disk.as_ref().map_or(i64::MAX, super::disk::Disk::last_seq);
            self.holding = true;
            let mut delivered = 0;
            let mut waits = false;
            let ended = loop {
                match self.deliver_round(&mut skip, on_disk, &mut waits) {
                    Ok(0) => break Ok(()),
                    Ok(round) => delivered += round,
                    Err(thrown) => break Err(thrown),
                }
                // A program whose messages send each other without end is written as it goes.
                if delivered >= HELD_MOST {
                    waits = true;
                    break Ok(());
                }
            };
            self.holding = false;
            self.persist();
            ended?;
            count += delivered;
            if !waits || self.disk_failed.is_some() {
                return Ok(count);
            }
        }
    }

    // Whether what a message does stays in this log: it runs an effect, and one that asks no other system. A write to a
    // database, a person a service is asked to delete, and an effect that asks a model, a service, or a database do
    // not.
    fn stays(&self, job: &Crossing) -> bool {
        job.exec.is_none()
            && self.c.effect_at.get(job.name.as_str()).is_some_and(|at| self.c.effects[*at].asks.is_none())
    }

    // The messages that are due now, each delivered, but for those that leave the log and were sent by a commit the
    // disk does not hold yet, which `waits` says there were: how many were delivered.
    //
    // The writes a server makes to a file of SQLite inside its turn are not made one by one, each waiting for the disk:
    // the round goes through its messages first, and those writes are then made together, each file's in one
    // transaction, before anything is recorded of what they came to. Their messages are taken again after, with it.
    fn deliver_round(&mut self, skip: &mut Set<i64>, on_disk: i64, waits: &mut bool) -> Result<usize, Thrown> {
        let mut delivered = 0;
        self.together = Some(Vec::new());
        let ended = self.deliver_each(self.ready(skip), skip, on_disk, waits, &mut delivered);
        let together = self.together.take().unwrap_or_default();
        ended?;
        if !together.is_empty() {
            let written = self.write_together(&together);
            self.deliver_each(written, skip, on_disk, waits, &mut delivered)?;
        }
        Ok(delivered)
    }

    fn deliver_each(
        &mut self,
        jobs: Vec<Crossing>,
        skip: &mut Set<i64>,
        on_disk: i64,
        waits: &mut bool,
        delivered: &mut usize,
    ) -> Result<(), Thrown> {
        for job in jobs {
            if skip.contains(&job.intent) {
                continue;
            }
            if job.intent > on_disk && job.intent <= self.seq() && !self.stays(&job) {
                *waits = true;
                continue;
            }
            // Once the disk refused the log, nothing can record that a message was delivered.
            if self.disk_failed.is_some() {
                break;
            }
            match self.receive(&job)? {
                "done" => {
                    self.retries.remove(&(job.key, job.intent));
                    *delivered += 1;
                }
                // It is taken again once its write is made, with the others of the round.
                "together" => {}
                _ => {
                    skip.insert(job.intent);
                }
            }
        }
        Ok(())
    }

    // The writes a round gathered, made together: those of each file in one transaction, in the order they were sent,
    // and each as the outbox holds it now, so without what a message of the round forgot. What each came to is kept
    // for its message, which is taken again after: these are the messages. One that was not made, because it lost a
    // value, or does not end in a moment, or another writer holds the file, is left to its message, which answers it
    // or sends it off the world.
    fn write_together(&mut self, gathered: &[JobId]) -> Vec<Crossing> {
        let jobs: Vec<Crossing> = gathered.iter().filter_map(|id| self.st.outbox.get(*id)).cloned().collect();
        let mut files: Vec<(&str, Vec<&Crossing>)> = Vec::new();
        for job in jobs.iter().filter(|job| !lost_a_value(job)) {
            let Some((db, _)) = &job.exec else { continue };
            match files.iter_mut().find(|(file, _)| file == db) {
                Some((_, writes)) => writes.push(job),
                None => files.push((db, vec![job])),
            }
        }
        for (db, writes) in files {
            let made = self.write_at_once(db, &writes);
            for (job, written) in writes.iter().zip(made) {
                self.written.insert(job.key.clone(), written);
            }
        }
        jobs
    }

    /// The messages that are due, first of their intention, and delivered here, earliest intention first: to effects,
    /// and to each database as many writes as it takes at once, which it answers before the pass goes on. On a node of
    /// a cluster, one whose effect's domain another node holds is not among them: it is handed to that node
    /// (`remote_heads`). A server delivers these, in this order, and so does a simulation, in an order of its own.
    ///
    /// A write in flight is one of those a database takes at once, and is left where it is until it is answered. A file
    /// of SQLite takes one write at a time, so while one is in flight no other goes, and they are made in the order they
    /// were sent, whether off the world or not.
    pub(crate) fn ready(&self, skip: &Set<i64>) -> Vec<Crossing> {
        let due = |(_, job): &(JobId, &Crossing)| job.at <= self.st.time && !skip.contains(&job.intent);
        let mut ready: Vec<Crossing> = Vec::new();
        for group in self.st.outbox.head_groups() {
            let heads = self.st.outbox.heads_of(group).filter_map(|id| Some((id, self.st.outbox.get(id)?)));
            if group.is_empty() {
                let here = |(id, job): &(JobId, &Crossing)| {
                    !job.for_node()
                        && self.handed_to(*id, job).is_none()
                        && !self.calling.contains(&job.key)
                        && (self.heard.contains_key(&job.key) || self.has_room(&job.name))
                };
                ready.extend(heads.filter(due).filter(here).map(|(_, job)| job.clone()));
            } else {
                let flying = self.outside.writing.to(group);
                let room = match (self.one_at_a_time(group), flying) {
                    (true, 0) => TOGETHER,
                    (true, _) => 0,
                    (false, _) => WRITERS.saturating_sub(flying),
                };
                let writes = heads.filter(due).map(|(_, job)| job);
                ready.extend(writes.filter(|job| !self.outside.writing.holds(&job.key)).take(room).cloned());
            }
        }
        ready.sort_by(|a, b| a.intent.cmp(&b.intent).then(a.ord.cmp(&b.ord)));
        ready
    }

    // Whether a database takes one write at a time, in the order they were sent.
    fn one_at_a_time(&self, db: &str) -> bool {
        self.prog.secret(db).is_some_and(|secret| secret.source == Source::Sqlite)
    }

    // Whether a message was sent before under its key with other arguments.
    pub(crate) fn mismatch(&mut self, job: &Crossing) -> bool {
        if job.for_node() {
            return false;
        }
        self.sent.pass(self.st.time);
        let hash = self.hash_of(job);
        !hash.is_empty() && self.sent.same(&job.key, &hash) == Some(false)
    }

    pub(crate) fn hash_of(&mut self, job: &Crossing) -> String {
        if job.hash.is_empty() { self.hash_args(&job.args) } else { job.hash.clone() }
    }

    // What a write that is not made here comes to, and none of one that is. One that goes off the world leaves its
    // message where it is, first of its intention, until it is answered, and so does one that waits for the write
    // before it; one that a round makes with the others of its file is taken again when they are made.
    fn sent_elsewhere(&mut self, listed: JobId, db: &str, sql: &str) -> Option<&'static str> {
        if self.one_at_a_time(db) && self.outside.writing.to(db) > 0 {
            return Some("held");
        }
        // What is sent is the message as the outbox holds it now, and not as the pass took it: a person forgotten
        // since is not in it.
        let now = self.st.outbox.get(listed).cloned().expect("the message just found");
        match self.off_world_ask(&now, db, sql) {
            Goes::Off(ask) => {
                self.write_off(&now, db, *ask);
                Some("held")
            }
            Goes::Together => {
                self.together.get_or_insert_default().push(listed);
                Some("together")
            }
            Goes::Here => None,
        }
    }

    pub(crate) fn receive(&mut self, job: &Crossing) -> Result<&'static str, Thrown> {
        if job.for_node() {
            return Ok("later");
        }
        if self.mismatch(job) {
            let hash = self.hash_of(job);
            let mark = conflict_mark(&job.key, &hash);
            if self.sent.done(&mark) {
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
            return Ok(match self.run_undo(&listed, Some(gate))? {
                Ran::Done => "done",
                Ran::Later => {
                    self.st.outbox.add(listed);
                    "held"
                }
                Ran::Refused | Ran::Over | Ran::Unanswered => self.retry_later(listed),
            });
        }
        if self.sent.done(&job.key) {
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
        // A service is asked to delete a person after what was on its way to it when they were forgotten.
        if !self.ended.trailing.is_empty() && job.erases().is_some() {
            return Ok("held");
        }
        if let Some((db, sql)) = &job.exec
            && let Some(told) = self.sent_elsewhere(listed, db, sql)
        {
            return Ok(told);
        }
        let listed = self.st.outbox.delete(listed).expect("the message just found");
        self.last_crossing = Some(listed.clone());
        if let Some((db, sql)) = listed.exec.clone() {
            return self.receive_write(listed, &db, &sql);
        }
        let over = match self.take_message(&listed, None, None)? {
            Ran::Done => return Ok("done"),
            Ran::Later => {
                self.st.outbox.add(listed);
                return Ok("held");
            }
            Ran::Unanswered => return Ok(self.retry_later(listed)),
            // It was not refused: the disk refused to write that it was taken.
            _ if self.disk_failed.is_some() => {
                self.st.outbox.add(listed);
                return Ok("held");
            }
            Ran::Refused => false,
            Ran::Over => true,
        };
        // A `then` follows a message that was taken. What took it is done, so one that refuses is not sent again.
        if listed.kind == "then" {
            self.server_log(format!("{} refused what followed {}, and is not sent again", listed.name, listed.source));
            return Ok(if self.acknowledge(&listed) { "done" } else { self.retry_later(listed) });
        }
        Ok(match self.run_undo(&listed, None)? {
            Ran::Done => "done",
            Ran::Later => {
                if over {
                    // Taken again, its effect is not run, and its `else` is.
                    self.heard.insert(listed.key.clone(), Heard::Ended);
                }
                self.st.outbox.add(listed);
                "held"
            }
            _ if over => {
                self.acknowledge(&listed);
                "done"
            }
            Ran::Refused | Ran::Over | Ran::Unanswered => self.retry_later(listed),
        })
    }

    // A write is sent once it is first at the head of its intention, and the message waits for its answer. With it,
    // `then` records that it was done, or `else` that it was refused: each of them is the event that marks the message
    // done. A database that could not be reached is tried again, longer each time.
    fn receive_write(&mut self, job: Crossing, db: &str, sql: &str) -> Result<&'static str, Thrown> {
        let key = job.key.split_once('|').map_or(job.key.as_str(), |(_, rest)| rest).to_string();
        // A write a server sends off the world waits there for its answer, and holds back the later messages of its
        // intention.
        let Some(sent) = self.send_write(&job, db, sql) else {
            self.st.outbox.add(job);
            return Ok("held");
        };
        match sent {
            Err(Fault { why, again: Again::Helps }) => {
                self.say_why(&job.name, db, why);
                Ok(self.retry_later(job))
            }
            Ok(Written::Done) => {
                if job.then_name.is_empty() {
                    self.acknowledge(&job);
                    if let (Some(service), Some(who)) = (job.erases(), job.args.first()) {
                        let all = if self.forgotten(who) { ", who is forgotten" } else { "" };
                        self.server_log(format!("{service} deleted {}{all}", who.short().unwrap_or_default()));
                    }
                    return Ok("done");
                }
                match self.run_follow(&job, &job.then_name, &job.then_args, "then", None)? {
                    Ran::Done => Ok("done"),
                    Ran::Later => {
                        // The write is done: taken again, the message is not sent to the database again.
                        if self.outside.off_world {
                            self.written.insert(job.key.clone(), Ok(Written::Done));
                        }
                        self.st.outbox.add(job);
                        Ok("held")
                    }
                    // The write is in the database, so it is not sent again: the message is done, and the server log
                    // says that what records it refused.
                    Ran::Refused | Ran::Over | Ran::Unanswered => {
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
                self.server_log(match &refused {
                    Ok(_) => format!(
                        "{db}: the key {key} was written before with another statement or other values, so this one is not"
                    ),
                    Err(Fault { why, .. }) => format!("{db}: {why}"),
                });
                Ok(match self.run_undo(&job, None)? {
                    Ran::Done => "done",
                    Ran::Later => {
                        // The database refused it: taken again, the message is not sent to it again.
                        if self.outside.off_world {
                            self.written.insert(job.key.clone(), refused);
                        }
                        self.st.outbox.add(job);
                        "held"
                    }
                    Ran::Refused | Ran::Over | Ran::Unanswered => self.retry_later(job),
                })
            }
        }
    }

    // The write goes to its database, or, for a delete a forget asked of a service, to the service: what it came to, or
    // why not, and whether the same write may be done later.
    // None while a server's write is off the world, until its answer comes.
    fn send_write(&mut self, job: &Crossing, db: &str, sql: &str) -> Option<Result<Written, Fault>> {
        if self.outside.off_world {
            if let Some(answer) = self.written.remove(&job.key) {
                return Some(answer);
            }
            if self.outside.writing.holds(&job.key) {
                return None;
            }
            // Its message found where it goes before it came here: off the world it has gone, and what is made here
            // has its answer above.
            if let Goes::Off(ask) = self.off_world_ask(job, db, sql) {
                self.write_off(job, db, *ask);
                return None;
            }
        }
        let prog = self.prog.clone();
        let secret = prog.secret(db);
        if let Some(secret) = secret.filter(|secret| secret.source == Source::Http && job.erases().is_some()) {
            let at = self.st.secrets.iter().position(|(held, _)| **held == *db);
            let key = at.and_then(|at| self.st.material.get(at)).cloned().unwrap_or_default();
            let by = self.outside.answers(secret, &key);
            return Some(by.and_then(|by| by.answer(&Asked::Delete(sql.to_string()))).map(|_| Written::Done));
        }
        Some(self.send_to_database(job, db, sql))
    }

    // Where a write of a server goes now: off the world, to a database, or to a service for the delete a forget asks of
    // it; here for one answered here, with what is wrong with it, and for one whose answer has come or is awaited. A
    // write of a file of SQLite is made here first, with the others of its round, and most are done so; one the round
    // did not make goes off the world.
    fn off_world_ask(&mut self, job: &Crossing, db: &str, sql: &str) -> Goes {
        if !self.outside.off_world || self.written.contains_key(&job.key) || self.outside.writing.holds(&job.key) {
            return Goes::Here;
        }
        let prog = self.prog.clone();
        let Some(secret) = prog.secret(db) else { return Goes::Here };
        let material = self.address_of(db);
        if secret.source == Source::Http && job.erases().is_some() {
            if !crate::outside::Outside::reached(secret) {
                return Goes::Here;
            }
            let Ok(by) = self.outside.answers(secret, &material) else { return Goes::Here };
            return Goes::Off(Box::new(crate::outside::Ask::Delete { by, path: sql.to_string() }));
        }
        // A database that is down, and a write of a person forgotten before it was sent, are answered here.
        let over = matches!(secret.source, Source::Postgres | Source::Mysql | Source::Sqlite);
        if !over || material == "down" || lost_a_value(job) {
            return Goes::Here;
        }
        // None is made here when the last one of the file did not end in a moment; and none in a test, where what
        // happens before it ends is a simulation's to choose.
        let quick = secret.source == Source::Sqlite && self.outside.pools.quick(db) && !self.outside.is_of_a_test();
        if quick && self.together.is_some() {
            return Goes::Together;
        }
        Goes::Off(Box::new(crate::outside::Ask::Write {
            way: self.outside.way(material),
            secret: secret.clone(),
            sql: sql.to_string(),
            params: job.args.clone(),
            key: job.key.clone(),
            hash: job.hash.clone(),
        }))
    }

    // The address a connection was given.
    fn address_of(&self, db: &str) -> String {
        let at = self.st.secrets.iter().position(|(held, _)| **held == *db);
        at.and_then(|at| self.st.material.get(at)).cloned().unwrap_or_default()
    }

    // What the writes of a file of SQLite came to, made here together and in their order, for as many as were made
    // (`Sqlite::exec_at_once`): none when another writer holds the file, and none after the first that does not end in
    // a moment.
    fn write_at_once(&mut self, db: &str, jobs: &[&Crossing]) -> Vec<Result<Written, Fault>> {
        let prog = self.prog.clone();
        let Some(secret) = prog.secret(db) else { return Vec::new() };
        let address = self.address_of(db);
        let mut databases = self.outside.databases();
        let file = match databases.link(db, secret, &address, &self.outside.data_dir) {
            Ok(crate::outside::Link::Sqlite(file)) => file,
            Ok(_) => return Vec::new(),
            Err(why) => return jobs.iter().map(|_| Err(Fault::for_now(why.clone()))).collect(),
        };
        let writes: Vec<crate::outside::sqlite::Write<'_>> = jobs
            .iter()
            .filter_map(|job| {
                let (_, sql) = job.exec.as_ref()?;
                Some(crate::outside::sqlite::Write { sql, values: &job.args, key: &job.key, hash: &job.hash })
            })
            .collect();
        let (made, alone) = file.exec_at_once(&writes);
        // How long the file holds a turn for one write, whatever it writes: one it holds long is written off the world
        // next.
        if !made.is_empty() {
            self.outside.pools.wrote(db, alone);
        }
        made
    }

    // A write's ask, done off the world by the server; its answer is delivered when it comes.
    fn write_off(&mut self, job: &Crossing, db: &str, ask: crate::outside::Ask) {
        self.tickets += 1;
        self.outside.writing.send(self.tickets, db, &job.key);
        self.asks.push((self.tickets, ask));
    }

    // A write to a database, done here: what it came to, or why not, and whether it may be done later.
    fn send_to_database(&mut self, job: &Crossing, db: &str, sql: &str) -> Result<Written, Fault> {
        let prog = self.prog.clone();
        let secret = prog.secret(db);
        let Some(secret) = secret.filter(|secret| {
            matches!(secret.source, Source::Connect | Source::Sqlite | Source::Postgres | Source::Mysql)
        }) else {
            return Err(Fault::for_good(format!("{db} is not a connection of this program")));
        };
        let at = self.st.secrets.iter().position(|(held, _)| **held == *db);
        if at.and_then(|at| self.st.material.get(at)).is_some_and(|material| material == "down") {
            return Err(Fault::for_now(format!("connection {db} is down")));
        }
        // A person forgotten before the write was sent is not written to the database: the write is refused, and `else`
        // records that it was not done.
        if lost_a_value(job) {
            return Err(Fault::for_good("a value of the write was forgotten before it was sent, so it is not sent"));
        }
        let address = at.and_then(|at| self.st.material.get(at)).cloned().unwrap_or_default();
        let data_dir = self.outside.data_dir.clone();
        let mut databases = self.outside.databases();
        if secret.source == Source::Connect && !databases.links.contains_key(db) {
            return databases.write(db, sql, &job.args, &job.key, &job.hash).map_err(Fault::for_good);
        }
        // An address that is not set is a server that is not ready yet, which an operator mends.
        let link = match databases.link(db, secret, &address, &data_dir) {
            Ok(link) => link,
            Err(why) => return Err(Fault::for_now(why)),
        };
        link.exec(sql, &job.args, &job.key, &job.hash)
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
            return self.run_crossing(job.tenant.as_ref(), name, gate, |world, clock| {
                world.call_in(name, "clock", args.to_vec(), Some(clock)).map(Some)
            });
        }
        let mut people: Vec<Value> = Vec::new();
        for arg in args {
            for person in subjects(arg) {
                if !people.contains(&person) {
                    people.push(person);
                }
            }
        }
        // Of a message sent again under its key with other arguments, the key says which, as its mark does.
        let key = match gate.as_deref().map(skelpy_core::log::event::carried_key) {
            Some(mark) if mark.starts_with('~') => format!("{tag}|{mark}"),
            _ => format!("{tag}|{}", job.key),
        };
        let op = self.follow_op("after", job, name, args, key);
        let gate = gate.unwrap_or_else(|| format!("{CROSS}{}", job.key));
        let before = self.st.seq;
        self.mark_event(tag, people, gate, vec![op]);
        Ok(if self.st.seq > before { Ran::Done } else { Ran::Later })
    }

    /// What a message says of its refusal: the event of its `else`, or, of one that says `else nothing`, one of the clock
    /// that marks it done.
    pub(crate) fn run_undo(&mut self, job: &Crossing, gate: Option<String>) -> Result<Ran, Thrown> {
        if !job.settles {
            return self.run_follow(job, &job.else_name, &job.else_args, "else", gate);
        }
        let before = self.st.seq;
        self.mark_event("ack", people_in(job), gate.unwrap_or_else(|| format!("{CROSS}{}", job.key)), Vec::new());
        Ok(if self.st.seq > before { Ran::Done } else { Ran::Later })
    }

    /// The effect of a message run, which on a server waits for the systems it asks as a call of a window does: the
    /// message is taken again once they answered. One another node handed here says the intention it keeps there.
    pub(crate) fn take_message(
        &mut self,
        job: &Crossing,
        group: Option<&str>,
        gate: Option<String>,
    ) -> Result<Ran, Thrown> {
        let asks = self.c.effect_at.get(job.name.as_str()).is_some_and(|at| self.c.effects[*at].asks.is_some());
        let heard = self.heard.remove(&job.key);
        match heard {
            Some(Heard::Ended) => return Ok(Ran::Over),
            Some(Heard::Nothing) => return Ok(Ran::Unanswered),
            Some(Heard::Answers(_)) | None => {}
        }
        if self.calling.contains(&job.key) || heard.is_none() && !self.has_room(&job.name) {
            return Ok(Ran::Later);
        }
        let followed = !job.then_name.is_empty() || !job.else_name.is_empty();
        self.turn.forced_next = followed.then(|| Box::new(job.clone()));
        let ran = self.run_crossing(job.tenant.as_ref(), &job.name, gate, |world, clock| {
            if !(asks && world.outside.off_world) {
                return world.call_in(&job.name, "clock", job.args.clone(), Some(clock)).map(Some);
            }
            world.rerun = heard.and_then(|heard| match heard {
                Heard::Answers(answers) => Some(super::call::Rerun::with(answers)),
                Heard::Nothing | Heard::Ended => None,
            });
            let origin = Origin::Message(Box::new((job.clone(), group.map(str::to_string))));
            let outcome = world.clock_call(&job.name, job.args.clone(), origin);
            world.rerun = None;
            if matches!(outcome, Ok(None)) {
                world.calling.insert(job.key.clone());
            }
            outcome
        })?;
        Ok(if ran == Ran::Refused && of_a_job(&job.key) { Ran::Over } else { ran })
    }

    // Whether the effect of a message took it, refused it, or could not run now because what it needs is held, or its
    // call waits. Only a refusal sends it to its `else`: a message that could not run yet is not one that failed.
    fn run_crossing(
        &mut self,
        tenant: Option<&Value>,
        name: &str,
        gate: Option<String>,
        call: impl FnOnce(&mut World, Value) -> Result<Option<Outcome>, Thrown>,
    ) -> Result<Ran, Thrown> {
        let before = self.st.seq;
        let key = self.last_crossing.as_ref().map_or_else(String::new, |last| last.key.clone());
        self.turn.forced_gate_key = gate.unwrap_or_else(|| format!("{CROSS}{key}"));
        let clock = self.st.clock_id.clone();
        let outer = std::mem::replace(&mut self.given_tenant, super::tenant::Given::of(tenant));
        let outcome = call(self, clock);
        self.given_tenant = outer;
        self.turn.forced_gate_key = String::new();
        self.turn.forced_next = None;
        // An effect whose `allow` stops with a mistake refused the message, as one that stops in its body did: it goes to
        // its `else`, or is tried again later, and is never lost. A test stops at the mistake.
        let outcome = match outcome {
            Ok(Some(outcome)) => outcome,
            Ok(None) => return Ok(Ran::Later),
            Err(thrown) if self.devices.clock.is_none() => return Err(thrown),
            Err(thrown) => {
                self.said_of(name, thrown.said());
                Outcome::Failed("unavailable".into())
            }
        };
        if outcome.ok() && self.st.seq > before {
            return Ok(Ran::Done);
        }
        Ok(match &outcome {
            Outcome::Waiting => Ran::Later,
            _ if self.outside.asking.posted => {
                self.said_given_up(name, &outcome);
                Ran::Over
            }
            // An effect of another node's domain did not refuse the message: it is not one this node may run.
            Outcome::Failed(failure) if matches!(failure.as_str(), "busy" | "quota" | "elsewhere") => Ran::Later,
            Outcome::Failed(_) if self.outside.asking.unanswered => Ran::Unanswered,
            _ => Ran::Refused,
        })
    }

    /// What follows a message, as the event that takes it schedules it: its `else` when what its effect gave is an `err`,
    /// and its `then` otherwise. Its key is made of the message's own, so it is one for each message, and is sent again
    /// with that key, not twice.
    pub(crate) fn next_op(&mut self, job: &Crossing, gave: &Value) -> Option<Value> {
        let (op, name, args, tag) = if matches!(gave, Value::Err(_)) {
            ("after", &job.else_name, &job.else_args, "else")
        } else {
            ("then", &job.then_name, &job.then_args, job.then_name.as_str())
        };
        (!name.is_empty()).then(|| self.follow_op(op, job, name, args, format!("{tag}|{}", job.key)))
    }

    // An effect that follows a message, sent as a message of its own.
    fn follow_op(&mut self, op: &str, job: &Crossing, name: &str, args: &[Value], key: String) -> Value {
        let mut fields = vec![
            ("op", Value::text(op)),
            ("name", Value::text(name)),
            ("args", Value::List(args.to_vec().into())),
            ("at", Value::Int(self.st.time)),
            ("key", Value::text(key)),
            ("hash", Value::text(self.hash_args(args))),
            ("from", Value::text(self.origin.as_str())),
        ];
        // What follows a message that was not taken is sent again until it is, and nothing follows it.
        if op == "after" {
            fields.push(("undo", Value::text("")));
            fields.push(("undoArgs", Value::List(Vec::new().into())));
        }
        if let Some(tenant) = &job.tenant {
            fields.push(("tenant", tenant.clone()));
        }
        record(fields)
    }

    // An event of the clock that marks a message done; one marked before, which waits still, waits no more.
    pub(crate) fn acknowledge(&mut self, job: &Crossing) -> bool {
        if self.sent.done(&job.key) {
            for id in self.st.outbox.with_key(&job.key) {
                if self.st.outbox.get(id) == Some(job) {
                    self.st.outbox.delete(id);
                }
            }
            return true;
        }
        self.mark_event("ack", people_in(job), format!("{CROSS}{}", job.key), Vec::new());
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
            writes: Value::Rec(Rec::empty()),
            schema: std::sync::Arc::default(),
            schedule: Value::List(schedule.into()),
            gate_key,
            declassify: Value::None,
            next: i64::from(self.next_id),
            call: String::new(),
            answers: Value::None,
        };
        self.st.log.push(event);
        // It wrote nothing, so the marks of the state are those there: only the people it names are marked.
        self.note_event(Some(&[]));
    }

    // A message that was not delivered, tried again later, longer each time.
    pub(crate) fn retry_later(&mut self, mut job: Crossing) -> &'static str {
        let tries = self.retries.entry((job.key.clone(), job.intent)).or_insert(0);
        *tries += 1;
        let wait = wait_after(*tries);
        job.at = self.st.time + wait;
        #[allow(clippy::cast_precision_loss)]
        let seconds = wait as f64 / 1000.0;
        let name = job.name.clone();
        self.st.outbox.add(job);
        self.server_log(format!("{name} was not delivered, and is tried again in {seconds} s"));
        "retry"
    }
}
