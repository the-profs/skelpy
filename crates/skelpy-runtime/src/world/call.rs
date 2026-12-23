//! A call of an effect (docs/design/foundation.md, "A call"): who may make it, what it holds while it runs, its
//! statements run on the state as it is, and what it wrote committed as one event, sealed and written as the rows it
//! changed, or nothing at all.

use super::queue::{self, Began, Need, Taken};
use super::scope::Mode;
use super::surface::{Changes, merged, put};
use super::{AFTER_QUOTA, BYTE_QUOTA, CALL_QUOTA, Tell, Thrown, Touched, Turn, World};
use skelpy_core::check::value_kind::argument_error;
use skelpy_core::log::event::{Event, apply_schedule, call_key, foreign_deliveries, record, text_of};
use skelpy_core::log::outbox::fold_crossings;
use skelpy_core::log::rows::{row_patch, row_patch_at, rows_known};
use skelpy_core::syntax::ast::{ItemKind, Source};
use skelpy_core::value::list::List;
use skelpy_core::value::personal::{Mark, seal_value, sealed};
use skelpy_core::value::{Personal, Rec, Value, codec};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// What a call gave: its answer, or why it did not commit.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// It committed, or changed nothing, and gave this back.
    Done(Value),
    /// It did not run, or did not commit: `forbidden`, `busy`, `quota`, `unavailable`, `too_few`.
    Failed(String),
    /// It refused, `reject "text"`.
    Rejected(String),
    /// It waits behind another call.
    Waiting,
}

impl Outcome {
    /// Whether it committed.
    #[must_use]
    pub fn ok(&self) -> bool {
        matches!(self, Outcome::Done(_))
    }
}

/// A write of a call, planned: the name, what it was, and what it will be, sealed.
struct Planned {
    at: usize,
    before: Value,
    sealed: Value,
    touched: Option<Touched>,
}

/// A write a commit makes: the name, what it was, what it is, and the rows it changed when it is a collection's.
pub(crate) struct Rewritten {
    pub(crate) at: usize,
    pub(crate) before: Value,
    pub(crate) after: Value,
    pub(crate) rows: Option<Value>,
}

/// How a window makes a call: with the id it gave it, by which the call is answered again and never run twice, and
/// holding what its queue took until its answer is sent, `unlock`.
#[derive(Clone, Debug, Default)]
pub(crate) struct Asked {
    pub(crate) id: Option<String>,
    pub(crate) keep: bool,
    /// Whether the call waits off the world for a database over the network, a model, or a service, as a server's call
    /// does, and is run again with the answer.
    pub(crate) waits: bool,
    /// When the call began to wait behind another, when it waited and is run again: its wait goes on from then.
    pub(crate) began: Option<Began>,
    /// The numbers by which the server knows who waits for the answer besides a window: the operator, a gate's sender,
    /// or another node, and each of them when one call was sent more than once. They are of this process alone, and say
    /// nothing of the call: what a call is known by, so it runs once, is its `id`, which only its caller gives.
    pub(crate) replies: Vec<u64>,
}

impl Asked {
    // Whether anyone is answered when the call ends later.
    fn awaited(&self) -> bool {
        self.id.is_some() || !self.replies.is_empty()
    }
}

/// What a call a window made still holds of its queue, which the caller gives back to `unlock` once the call's answer
/// is sent.
#[derive(Debug, Default)]
pub struct Kept(Vec<Need>);

/// A call that waits behind another, run when the queue lets it.
#[derive(Clone, Debug)]
pub(crate) struct Waiter {
    effect: String,
    as_: Arc<str>,
    args: Vec<Value>,
    caller: Option<Value>,
    asked: Asked,
    tenant: super::tenant::Given,
    // When it began to wait behind another: the first time, however often it is run again and waits again.
    began: Began,
    // How long it waits at most, as its effect says.
    wait: i64,
    // Of a call run again with what other systems answered it, which then waited behind another: those answers, what
    // made it, and its gate's key, so it is run again with them and never asks or is charged twice.
    resumed: Option<Box<Resumed>>,
}

/// What a call run just now waits for, when it ends later: another system, by the ticket of what it asked, or another
/// call it waits behind with the answers it was run again with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Parked {
    Asked(u64),
    Queued,
}

/// What a call run again with the answers of other systems keeps while it waits behind another.
#[derive(Clone, Debug)]
pub(crate) struct Resumed {
    answers: std::collections::HashMap<String, Result<crate::outside::Answer, String>>,
    origin: Origin,
    gate_key: String,
}

/// A call that waits off the world for what it asked of another system: the call, as it is run again, what it waits
/// for, and what the systems answered it so far.
pub(crate) struct Suspended {
    key: String,
    // The key the call's answer is kept by, when its window gave it an id, and who made it.
    memo: Option<String>,
    by: Value,
    call: Waiter,
    answers: std::collections::HashMap<String, Result<crate::outside::Answer, String>>,
    origin: Origin,
    gate_key: String,
}

/// A read of a database that waits for the writes sent to it before it: the ticket of its call, the database, the last
/// commit there was, and the read.
pub(crate) struct AfterWrites {
    ticket: u64,
    db: String,
    seq: i64,
    ask: crate::outside::Ask,
}

/// What made a call that waits off the world, which says what is done when it ends: a window or the operator is
/// answered; a job of `after` leaves the jobs, and is written refused when it did not commit; a day's run of `every` is
/// written refused when it did not commit; a gate's message is taken by its key once it committed, and its sender is
/// answered.
#[derive(Clone, Debug, Default)]
pub(crate) enum Origin {
    #[default]
    Reply,
    Job(String),
    Daily {
        name: String,
        args: Vec<Value>,
        key: String,
    },
    Gate,
}

/// A call that waited behind another, or for another system, and has run since: the window that made it, the id it gave
/// the call, the others who wait for it, and how it ended, which they are told then.
#[derive(Clone, Debug)]
pub struct Woken {
    /// The window that made it.
    pub window: Arc<str>,
    /// The id it gave it; empty when it gave none.
    pub id: String,
    /// The numbers of those who wait for it besides a window, as the server gave them.
    pub replies: Vec<u64>,
    /// How it ended.
    pub outcome: Outcome,
}

/// The answers of the calls a window gave an id, by who made each and its id, with when each was kept, the oldest first
/// in `order`; the event of each that committed, so a call is never run twice; and the key and the id of the window's
/// call now running.
#[derive(Default)]
pub(crate) struct Answers {
    memo: HashMap<String, (u64, Outcome)>,
    order: BTreeMap<u64, String>,
    stamp: u64,
    pub(crate) answered: HashMap<String, i64>,
    // When each call was answered, the oldest first, so the ids of calls older than `CALL_IDS_KEPT_MS` are let go of.
    pub(crate) answered_at: std::collections::VecDeque<(i64, String, i64)>,
    key: Option<String>,
    id: Option<String>,
}

/// A call's id is a few characters a window makes up.
const CALL_ID_MAX: usize = 64;

/// The answers kept in memory for the ids of calls; the oldest go first.
const MEMO_MAX: usize = 10_000;

impl World {
    /// A call of an effect as a window, a test, or the clock makes it: `as_` is the window, and `caller` the person when
    /// it is not the window's.
    pub fn call(&mut self, effect: &str, as_: &str, args: Vec<Value>, caller: Option<Value>) -> Outcome {
        self.call_asked(effect, as_, args, caller, Asked::default()).0
    }

    /// A call a window makes, with the id it gave it: answered again with what it gave when the window sends it again,
    /// and holding what its queue took until the answer is sent, when the caller gives it back to `unlock`.
    pub fn window_call(&mut self, effect: &str, as_: &str, args: Vec<Value>, id: Option<&str>) -> (Outcome, Kept) {
        self.call_asked(
            effect,
            as_,
            args,
            None,
            Asked { id: id.map(str::to_string), keep: true, waits: true, ..Asked::default() },
        )
    }

    /// A server does off the world what is asked of other systems over the network: a call's reads, as a call that waits
    /// says, and the writes sent through the outbox.
    pub fn ask_off_world(&mut self) {
        self.outside.off_world = true;
    }

    /// What the calls that wait asked of other systems since this was last asked, each by its ticket: to be done off the
    /// world, and its answer given back to `answered` with the ticket.
    pub fn take_asks(&mut self) -> Vec<(u64, crate::outside::Ask)> {
        // A read that waits for the writes sent before it goes once none of them is due.
        for read in std::mem::take(&mut self.after_writes) {
            let waits = self
                .st
                .outbox
                .heads_of(&read.db)
                .filter_map(|id| self.st.outbox.get(id))
                .any(|job| job.at <= self.st.time && job.intent <= read.seq);
            if waits {
                self.after_writes.push(read);
            } else {
                self.asks.push((read.ticket, read.ask));
            }
        }
        let asks = std::mem::take(&mut self.asks);
        if !self.outside.leaving {
            return asks;
        }
        let (go, stay) = asks
            .into_iter()
            .partition(|(ticket, _)| self.suspended.get(ticket).is_none_or(|call| !call.answers.is_empty()));
        self.asks = stay;
        go
    }

    /// Whether the world prepares to let go of its log, or no more. While it does, a call that asked no other system yet
    /// asks none, and is run by the world that takes the log, when it is sent again; one that was answered goes on and
    /// ends here, since what it asked, a service sent something, would be done twice if it ran again elsewhere.
    pub fn prepare_to_leave(&mut self, leaving: bool) {
        self.outside.leaving = leaving;
    }

    /// Whether a call holds the answer of another system and has not ended.
    #[must_use]
    pub fn between_answers(&self) -> bool {
        self.suspended.values().any(|call| !call.answers.is_empty())
            || self.waiters.iter().any(|call| call.resumed.is_some())
    }

    /// What another system answered a call that waits for it: the call is run again with every answer it has, and is
    /// answered once it ends, as a call that waited behind another is; or it asks again.
    pub fn answered(&mut self, ticket: u64, answer: Result<crate::outside::Answer, String>) {
        if let Some(meanwhile) = &mut self.answered_meanwhile {
            meanwhile.push((ticket, answer));
            return;
        }
        // A write is delivered with what it came to when the outbox is next delivered.
        if let Some(key) = self.outside.writing.answered(ticket) {
            let written = match answer {
                Ok(crate::outside::Answer::Written(written)) => written,
                Ok(_) => Err(("the database answered a write with something else".into(), true)),
                Err(why) => Err((why, true)),
            };
            self.written.insert(key, written);
            if self.delivery.auto
                && let Err(thrown) = self.deliver_crossings()
            {
                self.server_log(thrown.said().to_string());
            }
            return;
        }
        let Some(Suspended { key, call, mut answers, origin, gate_key, .. }) = self.suspended.remove(&ticket) else {
            return;
        };
        answers.insert(key, answer);
        self.resume_call(call, answers, origin, gate_key);
    }

    // A call run again with what other systems answered it: it asks again, waits behind another with its answers, or
    // ends as what made it says.
    fn resume_call(
        &mut self,
        call: Waiter,
        answers: std::collections::HashMap<String, Result<crate::outside::Answer, String>>,
        origin: Origin,
        gate_key: String,
    ) {
        let reply = call.asked.awaited().then(|| (call.as_.clone(), call.asked.clone()));
        let (effect, args) = (call.effect.clone(), call.args.clone());
        // It is run again as it was run: with the gate's key, or as the day's run of `every`, and in its organisation;
        // one that waits again keeps what made it.
        let outer = std::mem::replace(&mut self.given_tenant, call.tenant);
        let outer_gate = std::mem::replace(&mut self.turn.gate_key, gate_key);
        let every = match &origin {
            Origin::Daily { key, .. } => Some(key.clone()),
            _ => self.running_every.clone(),
        };
        let outer_every = std::mem::replace(&mut self.running_every, every);
        self.made_by = origin.clone();
        self.rerun = Some(answers);
        self.parked = None;
        let (outcome, _) =
            self.call_asked(&call.effect, &call.as_, call.args, call.caller, Asked { keep: false, ..call.asked });
        self.rerun = None;
        self.made_by = Origin::Reply;
        self.running_every = outer_every;
        self.turn.gate_key = outer_gate;
        self.given_tenant = outer;
        if self.parked.take().is_some() {
            return;
        }
        self.ended(origin, &effect, args, &outcome);
        if let Some((window, asked)) = reply
            && !matches!(outcome, Outcome::Waiting)
        {
            self.wake(window, asked, outcome);
        }
    }

    // A call that ended after it waited, to be answered.
    fn wake(&mut self, window: Arc<str>, asked: Asked, outcome: Outcome) {
        self.woken.push(Woken { window, id: asked.id.unwrap_or_default(), replies: asked.replies, outcome });
    }

    // What is done when a call that waited off the world ends, by what made it.
    fn ended(&mut self, origin: Origin, effect: &str, args: Vec<Value>, outcome: &Outcome) {
        match origin {
            // A window or the operator is answered by the caller; a gate's key was taken with its event.
            Origin::Reply | Origin::Gate => {}
            Origin::Job(key) => {
                self.in_flight.remove(&key);
                // A job that could not run for now is run again later, as the clock runs one.
                if let Outcome::Failed(failure) = outcome
                    && (failure == "busy" || failure == "quota")
                {
                    self.retry_job(&key, effect, failure);
                    return;
                }
                if let Some(place) = self.st.pending.iter().position(|job| super::clock::job_key(job) == key) {
                    self.st.pending.remove(place);
                    self.retries.remove(&key);
                    if !outcome.ok() {
                        self.refused(effect, args, outcome, Vec::new());
                    }
                }
            }
            Origin::Daily { name, args, key } => {
                if !outcome.ok() {
                    self.refused(&name, args, outcome, vec![super::clock::every_mark(&key)]);
                }
            }
        }
    }

    /// The calls of windows that waited behind another and have run since, each to be answered.
    pub fn take_woken(&mut self) -> Vec<Woken> {
        std::mem::take(&mut self.woken)
    }

    /// What a window's call held is given back once its answer is sent, and what it sent is delivered.
    pub fn unlock(&mut self, kept: Kept) {
        let Kept(needs) = kept;
        self.release(&needs);
        if self.delivery.auto
            && let Err(thrown) = self.deliver_crossings()
        {
            let said = thrown.said().to_string();
            self.server_log(said);
        }
    }

    pub(crate) fn call_asked(
        &mut self,
        effect: &str,
        as_: &str,
        args: Vec<Value>,
        caller: Option<Value>,
        asked: Asked,
    ) -> (Outcome, Kept) {
        let answer = match self.call_with(effect, as_, args, caller, asked) {
            Ok(answer) => answer,
            Err(thrown) => {
                let said = thrown.said().to_string();
                self.server_log(said);
                (Outcome::Rejected("unavailable".into()), Kept::default())
            }
        };
        if self.writes.is_none() {
            self.maybe_checkpoint();
        }
        answer
    }

    // A call, which a mistake met before its statements run stops; within a call, the call of another effect, which
    // runs inside it and commits with it.
    pub(crate) fn call_in(
        &mut self,
        effect: &str,
        as_: &str,
        args: Vec<Value>,
        caller_id: Option<Value>,
    ) -> Result<Outcome, Thrown> {
        self.call_with(effect, as_, args, caller_id, Asked::default()).map(|(outcome, _)| outcome)
    }

    fn call_with(
        &mut self,
        effect: &str,
        as_: &str,
        args: Vec<Value>,
        caller_id: Option<Value>,
        asked: Asked,
    ) -> Result<(Outcome, Kept), Thrown> {
        if self.writes.is_some() {
            return self.nested_call(effect, as_, args, caller_id).map(|outcome| (outcome, Kept::default()));
        }
        // An effect reads what its node holds, and a replica with the copy: not what a window of the node sees.
        let seeing = std::mem::replace(&mut self.st.seeing, false);
        // A call checks the rows of domains it writes from none of them; one the clock runs while another is held keeps
        // that one's count.
        let checked = self.domain_checked.iter().any(|count| *count > 0).then(|| {
            let held = self.domain_checked.clone();
            self.domain_checked.fill(0);
            held
        });
        let answer = self.call_held(effect, as_, args, caller_id, asked);
        match checked {
            Some(held) => self.domain_checked = held,
            None => self.domain_checked.fill(0),
        }
        self.st.seeing = seeing;
        self.st.unsee();
        answer
    }

    #[allow(clippy::too_many_lines)]
    fn call_held(
        &mut self,
        effect: &str,
        as_: &str,
        args: Vec<Value>,
        caller_id: Option<Value>,
        asked: Asked,
    ) -> Result<(Outcome, Kept), Thrown> {
        if self.disk_failed.is_some() {
            return Ok((Outcome::Rejected("unavailable".into()), Kept::default()));
        }
        // The identities handed out from here on, the caller's own included, are kept by the event of this call.
        self.ids_from = self.next_id;
        if asked.id.as_ref().is_some_and(|id| id.len() > CALL_ID_MAX) {
            return Ok((Outcome::Failed("unavailable".into()), Kept::default()));
        }
        let Some(&at) = self.c.effect_at.get(effect) else {
            return Ok((Outcome::Failed("unavailable".into()), Kept::default()));
        };
        if let Some(id) = &caller_id {
            self.session(as_, Some(id.clone()));
        }
        let caller = match caller_id.clone() {
            Some(id) => id,
            None => self.session(as_, None),
        };
        // A call that was answered is answered again with what it gave, and never run again. The answer is kept for the
        // person who made the call, so another person cannot ask for it with the same id.
        let memo_key = asked.id.as_deref().map(|id| call_key(&caller, id));
        if let Some(key) = &memo_key
            && let Some(saved) =
                self.answers.memo.get(key).map(|(_, outcome)| outcome.clone()).or_else(|| self.answered_before(key))
        {
            return Ok((saved, Kept::default()));
        }
        // A call sent again while it waits for another system is the same call: it is answered when that one ends, at
        // the window that sent it last and to each other who sent it, and the other system is not asked twice.
        if !self.again
            && let Some(key) = &memo_key
            && let Some(waiting) = self.suspended.values_mut().find(|held| held.memo.as_deref() == Some(key.as_str()))
        {
            waiting.call.as_ = as_.into();
            waiting.call.asked.replies.extend(asked.replies);
            return Ok((Outcome::Waiting, Kept::default()));
        }
        // What a window sends is checked against what the effect asks for before anything reads it.
        let prog = self.prog.clone();
        let ItemKind::Effect(decl) = &prog.item(self.c.effects[at].item).kind else {
            return Ok((Outcome::Failed("unavailable".into()), Kept::default()));
        };
        if let Some(wrong) = argument_error(&prog, effect, &decl.params, &args, !self.is_clock(&caller)) {
            self.server_log(wrong);
            return Ok((Outcome::Failed("unavailable".into()), Kept::default()));
        }
        let given = args.clone();
        let args = self.with_secrets(at, args);
        let place = match self.place_among(decl, as_, &caller) {
            Ok(place) => place,
            Err(why) => {
                if !why.is_empty() {
                    self.server_log(why);
                }
                return Ok((Outcome::Failed("forbidden".into()), Kept::default()));
            }
        };
        // On a node of a cluster, a call runs where its domain is; this node does not write another's rows.
        let inside = match &place {
            Some(super::tenant::Place::Inside(id)) => Some(id.clone()),
            _ => None,
        };
        if let Some(node) = self.elsewhere(effect, &given, &caller, inside.as_ref()) {
            self.server_log(format!("{effect} runs on node {node}, where its domain is"));
            return Ok((Outcome::Failed("elsewhere".into()), Kept::default()));
        }
        let outer = self.st.turn_time.is_none();
        if outer {
            self.st.turn_time = Some(self.next_stamp());
        }
        let guest = match &place {
            Some(super::tenant::Place::Inside(id)) => self.is_person(&caller) && !self.is_member(id, &caller),
            _ => false,
        };
        let before = self.st.set_place(place, guest);
        let kept_by = memo_key.clone();
        let memo = std::mem::replace(&mut self.answers.key, memo_key);
        let id = std::mem::replace(&mut self.answers.id, asked.id.clone());
        // What the systems answered the call so far, when it is run again, and whether what it asks waits off the world.
        // A call run again with an answer was charged when it was first run.
        let again_run = self.rerun.is_some();
        let again = std::mem::replace(&mut self.again, again_run);
        let answered = std::mem::replace(&mut self.outside.answers, self.rerun.take().unwrap_or_default());
        let waits = std::mem::replace(&mut self.outside.waits, asked.waits);
        let answer = self.run(at, as_, &args, &caller, &asked);
        let answers = std::mem::replace(&mut self.outside.answers, answered);
        self.again = again;
        self.outside.waits = waits;
        self.answers.key = memo;
        self.answers.id = id;
        self.st.set_place(before.0, before.1);
        if outer {
            self.st.turn_time = None;
        }
        let answer = answer?;
        if let Some((key, ask)) = self.outside.asked.take().filter(|_| matches!(answer.0, Outcome::Waiting)) {
            // A call that asked as often as it may, and asks again, is refused as busy; and so is one that would wait
            // beside as many of its caller's, or of all callers, as may wait at once.
            let mine = self.suspended.values().filter(|held| held.by == caller).count();
            if answers.len() >= skelpy_core::bounds::CALL_ASKS_MOST
                || mine >= skelpy_core::bounds::WAITING_CALLS_PER_CALLER
                || self.suspended.len() >= skelpy_core::bounds::WAITING_CALLS_MOST
            {
                return Ok((Outcome::Failed("busy".into()), Kept::default()));
            }
            self.tickets += 1;
            self.parked = Some(Parked::Asked(self.tickets));
            let origin = std::mem::take(&mut self.made_by);
            let gate_key = self.turn.gate_key.clone();
            // A call that waits behind another once it has its answer begins to wait then.
            let call = Waiter {
                effect: effect.to_string(),
                as_: as_.into(),
                args: given,
                caller: caller_id,
                asked: Asked { began: None, ..asked },
                tenant: self.given_tenant.clone(),
                began: Began::now(self.st.time),
                wait: self.wait_of(effect),
                resumed: None,
            };
            self.suspended
                .insert(self.tickets, Suspended { key, memo: kept_by, by: caller, call, answers, origin, gate_key });
            // A read of a file of SQLite made while a write of it is off the world reads what the calls answered before
            // it wrote, as it does when each is done at once.
            match &ask {
                crate::outside::Ask::Read { secret, .. }
                    if secret.source == Source::Sqlite && self.outside.writing.to(&secret.name) > 0 =>
                {
                    let (ticket, db, seq) = (self.tickets, secret.name.clone(), self.st.seq);
                    self.after_writes.push(AfterWrites { ticket, db, seq, ask });
                }
                _ => self.asks.push((self.tickets, ask)),
            }
            return Ok(answer);
        }
        if matches!(answer.0, Outcome::Waiting) {
            // A call run again with answers keeps them while it waits, with what made it.
            let resumed = again_run.then(|| {
                self.parked = Some(Parked::Queued);
                Box::new(Resumed {
                    answers,
                    origin: std::mem::take(&mut self.made_by),
                    gate_key: self.turn.gate_key.clone(),
                })
            });
            // It is called again later as the caller sent it, so without the secrets the server gives; and it waits from
            // when it first began to, when it waited before and waits again.
            let began = asked.began.unwrap_or_else(|| Began::now(self.st.time));
            self.waiters.push(Waiter {
                effect: effect.to_string(),
                as_: as_.into(),
                args: given,
                caller: caller_id,
                asked: Asked { began: Some(began), ..asked },
                tenant: self.given_tenant.clone(),
                began,
                wait: self.wait_of(effect),
                resumed,
            });
        }
        Ok(answer)
    }

    // The answer a call was given, kept for its id; the outcomes that a call sent again would give the same.
    fn remember(&mut self, outcome: Outcome) -> Outcome {
        let kept = match &outcome {
            Outcome::Done(_) => true,
            Outcome::Rejected(text) => text != "unavailable",
            Outcome::Failed(failure) => failure == "forbidden",
            Outcome::Waiting => false,
        };
        if kept && let Some(key) = self.answers.key.clone() {
            self.answers.stamp += 1;
            if let Some((stamp, _)) = self.answers.memo.insert(key.clone(), (self.answers.stamp, outcome.clone())) {
                self.answers.order.remove(&stamp);
            }
            self.answers.order.insert(self.answers.stamp, key);
            // The most recent answers are kept, and the oldest go first, so the memory of a long run stays bounded.
            while self.answers.memo.len() > MEMO_MAX {
                let Some((_, oldest)) = self.answers.order.pop_first() else { break };
                self.answers.memo.remove(&oldest);
            }
        }
        outcome
    }

    /// The ids of the calls answered more than `CALL_IDS_KEPT_MS` ago let go of.
    pub(crate) fn let_go_of_old_answers(&mut self) {
        let old = self.st.time - skelpy_core::bounds::CALL_IDS_KEPT_MS;
        while let Some((at, _, _)) = self.answers.answered_at.front()
            && *at < old
        {
            let Some((_, key, seq)) = self.answers.answered_at.pop_front() else { break };
            if self.answers.answered.get(&key) == Some(&seq) {
                self.answers.answered.remove(&key);
            }
        }
    }

    // The answer of a call that committed, read from its event, in memory or, before the checkpoint the world stands
    // on, from its store: a call is never run a second time, and one whose event cannot be read is answered as
    // unavailable.
    fn answered_before(&self, key: &str) -> Option<Outcome> {
        let seq = *self.answers.answered.get(key)?;
        let at = self.st.log.binary_search_by_key(&seq, |event| event.seq).ok();
        let result = match at {
            Some(at) => Some(self.st.log[at].result.clone()),
            None => self.stored_result(seq),
        };
        Some(result.map_or_else(|| Outcome::Failed("unavailable".into()), Outcome::Done))
    }

    // The queue gives back what a call held, and the calls that waited for it are run.
    pub(crate) fn release(&mut self, needs: &[Need]) {
        queue::release(&mut self.slots, needs);
        if !self.waiters.is_empty() && self.writes.is_none() {
            self.pump();
        }
    }

    // Whether a test fills what an effect holds, so a call of it is refused as busy.
    fn forced(&self, needs: &[skelpy_core::check::program::QueueNeed]) -> bool {
        !self.forced_full.is_empty() && needs.iter().any(|need| self.forced_full.contains(&need.name))
    }

    // How long a call of an effect waits behind another, as it says.
    fn wait_of(&self, effect: &str) -> i64 {
        self.c.effect_at.get(effect).map_or(skelpy_core::bounds::WAIT_MS, |at| self.c.effects[*at].wait_ms)
    }

    /// The calls that waited as long as their effects let them and were not run, refused as busy, as a call that waits
    /// is even when nothing it waits for is given back; a server's clock wakes for them.
    pub(crate) fn expire_waits(&mut self) {
        let (expired, waiting): (Vec<Waiter>, Vec<Waiter>) =
            std::mem::take(&mut self.waiters).into_iter().partition(|job| job.began.expired(self.st.time, job.wait));
        self.waiters = waiting;
        for job in expired {
            let outcome = Outcome::Failed("busy".into());
            // A call run again with answers ends as what made it says.
            if let Some(resumed) = &job.resumed {
                self.ended(resumed.origin.clone(), &job.effect, job.args.clone(), &outcome);
            }
            if job.asked.awaited() {
                self.wake(job.as_.clone(), job.asked.clone(), outcome.clone());
            }
            self.last_outcome = outcome;
        }
    }

    /// When the first call that waits has waited as long as its effect lets it, on the wall's clock.
    pub(crate) fn first_wait_ends(&self) -> Option<i64> {
        self.waiters.iter().map(|job| job.began.ends(job.wait)).min()
    }

    // The calls that waited are run again, each as it was made, or refused as busy once it waited as long as its effect
    // lets it.
    fn pump(&mut self) {
        let queued = std::mem::take(&mut self.waiters);
        for mut job in queued {
            // A call that waited with the answers it was run again with is run again with them, and ends as what made it
            // says.
            if let Some(resumed) = job.resumed.take() {
                if job.began.expired(self.st.time, job.wait) {
                    self.waiters.push(Waiter { resumed: Some(resumed), ..job });
                    self.expire_waits();
                } else {
                    let Resumed { answers, origin, gate_key } = *resumed;
                    self.resume_call(job, answers, origin, gate_key);
                }
                continue;
            }
            let answer = job.asked.awaited().then(|| (job.as_.clone(), job.asked.clone()));
            let outcome = if job.began.expired(self.st.time, job.wait) {
                Outcome::Failed("busy".into())
            } else {
                let outer = std::mem::replace(&mut self.given_tenant, job.tenant);
                let (outcome, _) =
                    self.call_asked(&job.effect, &job.as_, job.args, job.caller, Asked { keep: false, ..job.asked });
                self.given_tenant = outer;
                outcome
            };
            // A call that waits again is answered when it runs; one that ran is answered now.
            if let Some((window, asked)) = answer
                && !matches!(outcome, Outcome::Waiting)
            {
                self.wake(window, asked, outcome.clone());
            }
            self.last_outcome = outcome;
        }
    }

    // The arguments a caller sent, with each secret parameter given the secret it names, in its place.
    fn with_secrets(&self, at: usize, args: Vec<Value>) -> Vec<Value> {
        let params = &self.c.effects[at].params;
        if !params.iter().any(|param| param.secret) {
            return args;
        }
        let mut given = args.into_iter();
        params
            .iter()
            .map(|param| {
                if param.secret {
                    self.st.secrets.iter().find(|(name, _)| *name == param.name).map_or(Value::None, |(_, s)| s.clone())
                } else {
                    given.next().unwrap_or(Value::None)
                }
            })
            .collect()
    }

    // A call run, and what it tells the windows when it commits.
    fn run(
        &mut self,
        at: usize,
        as_: &str,
        args: &[Value],
        caller: &Value,
        asked: &Asked,
    ) -> Result<(Outcome, Kept), Thrown> {
        let tells_at = self.tells.len();
        let answer = self.run_body(at, as_, args, caller, asked)?;
        if self.depth > 0 {
            return Ok(answer);
        }
        if answer.0.ok() {
            self.told(tells_at)?;
        } else {
            self.tells.truncate(tells_at);
        }
        Ok(answer)
    }

    // The frame of a call: its parameters, and a place for each name its statements bind.
    fn frame_of(&self, at: usize, args: &[Value]) -> Vec<Value> {
        let code = &self.c.effects[at];
        let mut frame = vec![Value::None; code.slots.max(code.params.len())];
        for (slot, arg) in frame.iter_mut().zip(args) {
            *slot = arg.clone();
        }
        frame
    }

    fn allowed(&mut self, at: usize, frame: &[Value], caller: &Value) -> Result<bool, Thrown> {
        let c = self.c.clone();
        match &c.effects[at].allow {
            Some(allow) => Ok(self.eval(allow, frame, Mode::Effect, caller)?.is_truthy()),
            None => Ok(false),
        }
    }

    fn run_body(
        &mut self,
        at: usize,
        as_: &str,
        args: &[Value],
        caller: &Value,
        asked: &Asked,
    ) -> Result<(Outcome, Kept), Thrown> {
        let outer = self.enter_domain(at, args);
        let ran = self.run_in_domain(at, as_, args, caller, asked);
        self.st.set_domain(outer);
        ran
    }

    // The domain a call of an effect works in, from the argument that names its root, entered: and the one before.
    // A call inside a domain keeps it: what it calls is of the same domain, which the compiler holds.
    pub(crate) fn enter_domain(&mut self, at: usize, args: &[Value]) -> Option<(usize, Value)> {
        let c = self.c.clone();
        let domain = match (c.effects[at].domain, &self.st.domain) {
            (Some((roots, param)), None) => Some((roots, args.get(param).cloned().unwrap_or_default())),
            _ => self.st.domain.clone(),
        };
        self.st.set_domain(domain)
    }

    fn run_in_domain(
        &mut self,
        at: usize,
        as_: &str,
        args: &[Value],
        caller: &Value,
        asked: &Asked,
    ) -> Result<(Outcome, Kept), Thrown> {
        let c = self.c.clone();
        let code = &c.effects[at];
        let ids_from = self.ids_from;
        let frame = self.frame_of(at, args);
        if !self.allowed(at, &frame, caller)? {
            self.refused_call(&code.name, caller);
            return Ok((self.remember(Outcome::Failed("forbidden".into())), Kept::default()));
        }
        let params: Vec<&str> = code.params.iter().map(|param| &*param.name).collect();
        let needs = queue::resolve_needs(&code.needs, &params, args, caller);
        let sent: Vec<Value> =
            args.iter().zip(&code.params).filter(|(_, param)| !param.secret).map(|(arg, _)| arg.clone()).collect();
        let arg_bytes = codec::size(&Value::List(sent.into())).unwrap_or(usize::MAX);
        self.depth += 1;
        let taken = if self.forced(&code.needs) {
            Taken::Busy
        } else {
            queue::acquire(&mut self.slots, &needs, 64, self.depth, self.st.time, code.wait_ms, asked.began)
        };
        match taken {
            Taken::Held => {}
            // The clock and a gate do not wait behind a window, but a call of theirs run again with the answers of other
            // systems does, so it does not ask them again.
            Taken::Wait if (self.is_clock(caller) || self.is_gate(caller)) && !self.again => {
                self.depth -= 1;
                return Ok((Outcome::Failed("busy".into()), Kept::default()));
            }
            Taken::Wait => {
                self.depth -= 1;
                return Ok((Outcome::Waiting, Kept::default()));
            }
            Taken::Busy => {
                self.depth -= 1;
                return Ok((Outcome::Failed("busy".into()), Kept::default()));
            }
        }
        let outcome = self.held_body(at, as_, frame, args, caller, ids_from, arg_bytes);
        self.writes = None;
        self.st.draft = None;
        self.touched.iter_mut().for_each(|touched| *touched = None);
        self.depth -= 1;
        // A window's call that committed holds what it took until its answer is sent.
        if asked.keep && matches!(outcome, Ok(Outcome::Done(_))) {
            return outcome.map(|outcome| (outcome, Kept(needs)));
        }
        self.release(&needs);
        // What a call that committed sent is delivered once it is on disk.
        if matches!(outcome, Ok(Outcome::Done(_))) && self.delivery.auto && !self.delivery.running {
            self.deliver_crossings()?;
        }
        outcome.map(|outcome| (outcome, Kept::default()))
    }

    #[allow(clippy::too_many_arguments)]
    fn held_body(
        &mut self,
        at: usize,
        as_: &str,
        mut frame: Vec<Value>,
        args: &[Value],
        caller: &Value,
        ids_from: u32,
        arg_bytes: usize,
    ) -> Result<Outcome, Thrown> {
        if !self.again && !self.charge(caller, arg_bytes) {
            return Ok(Outcome::Failed("quota".into()));
        }
        let (saved, gate_key, then) = self.push_turn();
        let outcome = self.turn_body(at, as_, &mut frame, args, caller, ids_from, gate_key, then);
        self.turn = saved;
        outcome
    }

    // What a call keeps of its own, begun, and what the call around it kept, given back to be put back after: with the
    // key of the gate it came through, or of the message it takes, and the `then` that message sends.
    fn push_turn(&mut self) -> (Turn, String, Option<Value>) {
        let saved = std::mem::take(&mut self.turn);
        let gate_key = if saved.gate_key.is_empty() { saved.forced_gate_key.clone() } else { saved.gate_key.clone() };
        let then = saved.forced_then.clone();
        self.turn.reads_on = true;
        (saved, gate_key, then)
    }

    #[allow(clippy::too_many_arguments)]
    fn turn_body(
        &mut self,
        at: usize,
        as_: &str,
        frame: &mut Vec<Value>,
        args: &[Value],
        caller: &Value,
        ids_from: u32,
        gate_key: String,
        then: Option<Value>,
    ) -> Result<Outcome, Thrown> {
        let c = self.c.clone();
        let code = &c.effects[at];
        let tells_before = self.tells.len();
        if !self.allowed(at, frame, caller)? {
            self.refused_call(&code.name, caller);
            return Ok(self.remember(Outcome::Failed("forbidden".into())));
        }
        self.writes = Some(Vec::new());
        self.st.draft = Some(vec![None; c.shared.len()]);
        match self.run_stmts(&code.body, frame, as_, caller, Mode::Effect).and_then(|()| self.put_back()) {
            Ok(()) => {}
            Err(Thrown::Reject(text)) => return Ok(self.remember(Outcome::Rejected(text))),
            Err(Thrown::Halt { failure, detail }) => {
                if let Some(detail) = detail {
                    self.server_log(detail);
                }
                return Ok(Outcome::Failed(failure));
            }
            Err(Thrown::Error(text)) => {
                self.server_log(text);
                return Ok(Outcome::Rejected("unavailable".into()));
            }
            // What it asked is done off the world, and the call is run again with the answer.
            Err(Thrown::Wait) => return Ok(Outcome::Waiting),
        }
        let result = std::mem::take(&mut self.turn.result);
        let written = self.writes.clone().unwrap_or_default();
        let sent = std::mem::take(&mut self.turn.schedule);
        let mut schedule = self.stamped(sent, &written);
        // The `then` of the message this call takes goes first in its intention.
        if let Some(then) = then {
            let then = self.stamped(vec![then], &written);
            schedule.splice(0..0, then);
        }
        if let Some(job) = self.running_every.clone()
            && self.is_clock(caller)
        {
            schedule.push(super::clock::every_mark(&job));
        }
        let forgets = std::mem::take(&mut self.turn.forgets);
        let reads: Vec<Value> = self
            .turn
            .reads
            .iter()
            .map(|(name, seq)| record(vec![("name", Value::text(&**name)), ("seq", Value::Int(*seq))]))
            .collect();
        let declassify = std::mem::take(&mut self.turn.declassify);
        let commit = Commit { at, as_, args, caller, ids_from, result, schedule, forgets, reads, gate_key, declassify };
        let outcome = self.commit(commit, tells_before);
        Ok(outcome)
    }

    // What the clock and the gates do is bounded by the program's own schedule, so they are not charged.
    fn charge(&mut self, caller: &Value, bytes: usize) -> bool {
        if self.is_clock(caller) || self.is_gate(caller) {
            return true;
        }
        let now = self.st.time;
        #[allow(clippy::cast_precision_loss)]
        let (calls, bytes, call_cap, byte_cap) = (1.0, bytes as f64, CALL_QUOTA as f64, BYTE_QUOTA as f64);
        let (call_key, byte_key) = queue::Quota::of(caller);
        if !queue::has_room(&self.usage, &call_key, calls, call_cap, now)
            || !queue::has_room(&self.usage, &byte_key, bytes, byte_cap, now)
        {
            return false;
        }
        queue::take(&mut self.usage, &call_key, calls, call_cap, now);
        queue::take(&mut self.usage, &byte_key, bytes, byte_cap, now);
        true
    }

    #[allow(clippy::too_many_lines)]
    fn commit(&mut self, commit: Commit<'_>, tells_before: usize) -> Outcome {
        let Commit { at, as_, args, caller, ids_from, result, mut schedule, forgets, reads, gate_key, declassify } =
            commit;
        let c = self.c.clone();
        let code = &c.effects[at];
        // A message with a key that was sent before with the same arguments is not sent again; a call whose every
        // message was is answered as it was.
        let mut keyed = 0;
        let mut duplicates: Vec<usize> = Vec::new();
        for (place, op) in schedule.iter().enumerate() {
            if text_of(op, "op") != "after" {
                continue;
            }
            let key = text_of(op, "key");
            if key.is_empty() {
                continue;
            }
            keyed += 1;
            let hash = match text_of(op, "hash") {
                "" => self.hash_args(&op.field("args").map(|args| args.items().to_vec()).unwrap_or_default()),
                hash => hash.to_string(),
            };
            if self.cross_hash.get(key).is_some_and(|known| *known == hash) {
                duplicates.push(place);
            }
        }
        if keyed > 0 && duplicates.len() == keyed {
            self.tells.truncate(tells_before);
            return self.remember(Outcome::Done(result));
        }
        for place in duplicates.into_iter().rev() {
            schedule.remove(place);
        }
        let added = schedule.iter().filter(|op| text_of(op, "op") == "after").count();
        // Who sent what waits, by their hex, worked out only when anything waits or is sent.
        let owner = if added > 0 || !self.st.pending.is_empty() { caller.key() } else { String::new() };
        let waiting = self.st.pending.iter().filter(|job| job.owner.as_deref() == Some(owner.as_str())).count();
        if waiting + added > AFTER_QUOTA {
            return Outcome::Failed("quota".into());
        }
        for id in &forgets {
            for op in self.forget_ops(id) {
                schedule.push(op);
            }
        }
        // The last value written of each name, in the order the names were first written.
        let writes = self.writes.take().unwrap_or_default();
        let mut last: Vec<(usize, Value)> = Vec::new();
        for (name, value) in writes {
            match last.iter_mut().find(|(held, _)| *held == name) {
                Some(slot) => slot.1 = value,
                None => last.push((name, value)),
            }
        }
        let now = self.st.turn_time.unwrap_or(self.st.time);
        let planned: Vec<Planned> = last
            .into_iter()
            .map(|(name, value)| {
                let before = self.st.shared[name].clone();
                let touched = self.touched[name].take();
                let sealed = self.seal_against(&before, value, touched.as_ref(), now);
                Planned { at: name, before, sealed, touched }
            })
            .collect();
        let mut logged: Vec<(Arc<str>, Value)> = Vec::new();
        let mut written: Vec<(Arc<str>, Value)> = Vec::new();
        let mut rewritten: Vec<Rewritten> = Vec::new();
        let mut patched: Vec<usize> = Vec::new();
        for item in &planned {
            let name = c.shared[item.at].clone();
            let patch = if c.collection[item.at] { self.patch(item) } else { None };
            if patch.is_some() {
                patched.push(item.at);
            }
            if let Some(patch) = &patch
                && patch.field("rows").is_some_and(|rows| rows.items().is_empty())
            {
                continue;
            }
            // A value written as it was is no change, and the log holds changes.
            if patch.is_none() && item.before == item.sealed {
                continue;
            }
            let logged_value = patch
                .clone()
                .unwrap_or_else(|| record(vec![("before", item.before.clone()), ("after", item.sealed.clone())]));
            logged.push((name.clone(), logged_value));
            written.push((name, patch.clone().unwrap_or_else(|| item.sealed.clone())));
            rewritten.push(Rewritten {
                at: item.at,
                before: item.before.clone(),
                after: item.sealed.clone(),
                rows: patch,
            });
        }
        // A value of the state is no deeper than a log, a window, and a checkpoint read, with what carries it: a value
        // written whole, or each row a collection's patch writes, three deeper than the patch, under its rows and its
        // change. Only what the commit writes is walked.
        // What is written and what is rewritten go together, one of each for each name.
        let too_deep = written.iter().zip(&rewritten).any(|((_, value), change)| {
            value.deeper_than(if change.rows.is_some() { codec::VALUE_DEPTH + 3 } else { codec::VALUE_DEPTH })
        });
        let written = Value::Rec(Rec::sorted(written));
        if too_deep {
            self.tells.truncate(tells_before);
            self.server_log(format!("a value written nests deeper than {}", codec::VALUE_DEPTH));
            return Outcome::Rejected("unavailable".into());
        }
        // The cap is on what one commit writes: the changed rows of a collection, not the collection, as its effect says.
        let most = code.commit_bytes;
        let bytes = codec::size(&written).unwrap_or(usize::MAX);
        if bytes > most {
            self.tells.truncate(tells_before);
            self.server_log(format!("patch is {bytes} bytes, above {most}, as {} commits", code.name));
            return Outcome::Rejected("unavailable".into());
        }
        // What came back from the systems the call asked is kept in its event, which is bounded as what it writes is.
        let answers = std::mem::take(&mut self.turn.answers);
        let answers = if answers.is_empty() { Value::None } else { Value::List(answers.into()) };
        // A call that changed nothing has no event: the log holds what changed. What still needs an event is anything
        // done once: a job of the clock, a call through a gate, and a call that handed out an identity.
        let no_event = rewritten.is_empty()
            && schedule.is_empty()
            && forgets.is_empty()
            && matches!(declassify, Value::None)
            && gate_key.is_empty()
            && self.next_id == ids_from
            && !self.is_clock(caller);
        // An event keeps what the call writes and what came back to it, within what its effect commits.
        let kept = codec::size(&answers).unwrap_or(usize::MAX);
        if !no_event && kept > most.saturating_sub(bytes) {
            self.tells.truncate(tells_before);
            self.server_log(format!(
                "what came back to {} is {kept} bytes, and with the {bytes} it writes above {most}, which an event keeps: ask for less",
                code.name
            ));
            return Outcome::Rejected("unavailable".into());
        }
        for item in &planned {
            self.st.shared[item.at] = item.sealed.clone();
            // A collection written by its rows was known by its ids before, and its new rows are too.
            self.st.keyed[item.at] = patched.contains(&item.at).then_some(true);
        }
        if no_event {
            if !self.carrying {
                self.surf.last_changed = Vec::new();
                self.surf.cause_caller = Some(caller.clone());
                self.surf.cause_before = Vec::new();
            }
            self.surf.last_patch_bytes = 0;
            self.note_session(&code.name, None);
            return self.remember(Outcome::Done(result));
        }
        self.st.seq += 1;
        let turn_time = self.st.turn_time.unwrap_or(0);
        self.st.time = if turn_time > self.st.time { turn_time } else { self.next_stamp() };
        let event = Event {
            seq: self.st.seq,
            time: self.st.time,
            caller: caller.clone(),
            name: code.name.to_string(),
            args: Value::List(self.mark_args(at, args, caller).into()),
            result: result.clone(),
            reads: Value::List(reads.into()),
            writes: Value::Rec(Rec::sorted(logged)),
            schema: self.schema(),
            schedule: Value::List(schedule.clone().into()),
            gate_key,
            declassify,
            next: i64::from(self.next_id),
            call: self.answers.id.clone().unwrap_or_default(),
            answers,
        };
        self.st.log.push(event);
        if let Some(key) = self.answers.key.clone() {
            self.answers.answered.insert(key.clone(), self.st.seq);
            self.answers.answered_at.push_back((self.st.time, key, self.st.seq));
            self.let_go_of_old_answers();
        }
        // What the windows are sent of it: each name it wrote, and each a forget cleared.
        let mut changed: Changes =
            planned.iter().map(|item| (c.shared[item.at].clone(), item.sealed.clone())).collect();
        if !forgets.is_empty() {
            // What this commit wrote is in the index before the marks of the people are looked up in it.
            self.reindex_live(&rewritten);
            for name in self.apply_forgets(&forgets) {
                let value = c.shared_at.get(name.as_str()).map_or(Value::None, |at| self.st.shared[*at].clone());
                put(&mut changed, &name, value);
            }
        }
        if forgets.is_empty() {
            let ops: List = schedule.into();
            let pending = std::mem::take(&mut self.st.pending);
            self.st.pending = apply_schedule(&ops, pending, Some(&owner));
        }
        // A commit that forgot has put its writes in the marks already, and cleared them since.
        self.note_event(Some(if forgets.is_empty() { &rewritten } else { &[] }));
        // The commits that a call sends on to other effects are one change to the people watching.
        let prior: Changes = rewritten
            .iter()
            .filter(|item| item.rows.is_none())
            .map(|item| (c.shared[item.at].clone(), item.before.clone()))
            .collect();
        if self.carrying {
            self.surf.last_changed = merged(std::mem::take(&mut self.surf.last_changed), changed);
            self.surf.cause_before = merged(prior, std::mem::take(&mut self.surf.cause_before));
        } else {
            self.surf.last_changed = changed;
            self.surf.cause_before = prior;
        }
        self.surf.cause_caller = Some(caller.clone());
        self.surf.last_patch_bytes = bytes;
        // The rows of a root of a domain this commit took away go with it, in events that follow it at once.
        self.clear_dropped_now();
        self.note_session(&code.name, None);
        if let Some(state) = self.st.sessions.get_mut(as_) {
            state.cursor = self.st.seq;
        }
        self.remember(Outcome::Done(result))
    }

    // A value sealed as the state keeps it: of a collection whose write says which rows it touched, those rows alone.
    fn seal_against(&self, before: &Value, value: Value, touched: Option<&Touched>, now: i64) -> Value {
        let c = &self.c;
        let mark = |record: &str, field: &str| -> Mark { c.mark(record, field) };
        match (before, &value, touched) {
            (Value::List(_), Value::List(rows), Some(Touched::Rows(slots))) => {
                let mut rows = rows.clone();
                for slot in slots {
                    // A row sealed already, as a row of a record without a person's field is, stays where it is.
                    if let Some(next) = rows.row(*slot).and_then(|row| sealed(row, &mark, Some(now))) {
                        rows = rows.set(*slot, next);
                    }
                }
                Value::List(rows)
            }
            _ => seal_value(value, &mark, Some(now)),
        }
    }

    // The rows a write of a collection changed: from the rows it touched when it says them and the rows were all known
    // by their ids, and from the whole of both lists when not.
    fn patch(&mut self, item: &Planned) -> Option<Value> {
        if let (Value::List(before), Value::List(after), Some(Touched::Rows(slots))) =
            (&item.before, &item.sealed, &item.touched)
        {
            let known = *self.st.keyed[item.at].get_or_insert_with(|| rows_known(before));
            if !known {
                return None;
            }
            return row_patch_at(before, after, slots);
        }
        row_patch(&item.before, &item.sealed)
    }

    /// The version of each record, in the order of their names, as an event says the schema it was written in: one
    /// list, shared by every event this world writes.
    pub(crate) fn schema(&self) -> Arc<Vec<(String, i64)>> {
        self.c.schema.clone()
    }

    // The arguments as the log keeps them: a person's parameter as theirs, and a secret not at all.
    fn mark_args(&self, at: usize, args: &[Value], caller: &Value) -> Vec<Value> {
        let params = &self.c.effects[at].params;
        let mut logged = Vec::new();
        for (param, arg) in params.iter().zip(args) {
            if param.secret {
                continue;
            }
            let subject = match &param.personal {
                None => {
                    // A parameter a write put in someone's personal field is kept as theirs.
                    let Some(subject) = self.turn_filed(&param.name) else {
                        logged.push(arg.clone());
                        continue;
                    };
                    subject
                }
                Some(whose) if whose == "caller" => caller.clone(),
                Some(whose) => params
                    .iter()
                    .position(|other| *other.name == **whose)
                    .and_then(|place| args.get(place))
                    .cloned()
                    .unwrap_or(Value::None),
            };
            logged.push(Value::Personal(Arc::new(Personal {
                subject,
                value: arg.reveal().clone(),
                until: None,
                readers: Vec::new(),
            })));
        }
        logged
    }

    fn turn_filed(&self, name: &str) -> Option<Value> {
        self.turn.filed.iter().find(|(held, _)| held == name).map(|(_, subject)| subject.clone())
    }

    // After an event: the deliveries of other logs it took, the messages it sent and took, and the marks of the people
    // it wrote.
    pub(crate) fn note_event(&mut self, rewritten: Option<&[Rewritten]>) {
        self.st.unsee();
        let Some(event) = self.st.log.last().cloned() else { return };
        // The key of a gate's message or of a crossing is taken with the event that holds it, before any checkpoint
        // can follow, so a restart finds it in one or the other and the message never runs twice.
        if !event.gate_key.is_empty() {
            self.gate_keys.take(event.gate_key.clone(), event.time);
        }
        self.persist();
        let found = foreign_deliveries(std::slice::from_ref(&event), &[]);
        self.deliveries.extend(found);
        if let Some(rewritten) = rewritten {
            self.note_closed(rewritten);
        }
        // A release is spaced from the one before it once it committed, and not when it was only tried.
        self.note_release(&event);
        let outbox = std::mem::take(&mut self.st.outbox);
        self.st.outbox =
            fold_crossings(std::slice::from_ref(&event), outbox, &mut self.done_cross, &mut self.cross_hash, true);
        self.reindex_event(rewritten);
    }

    // A call another effect makes inside its own: it runs in the same commit.
    fn nested_call(
        &mut self,
        effect: &str,
        as_: &str,
        args: Vec<Value>,
        caller_id: Option<Value>,
    ) -> Result<Outcome, Thrown> {
        let Some(&at) = self.c.effect_at.get(effect) else { return Err(Thrown::halt("unavailable")) };
        let args = self.with_secrets(at, args);
        let outer = self.enter_domain(at, &args);
        // A call of no domain that calls one in a domain: inside, the domain's rows are read alone and written in their
        // place among the others', so what the call around it writes is always the whole.
        let entered = if outer.is_none() { self.enter_rows() } else { Ok(None) };
        let ran = entered.and_then(|entered| {
            let ran = self.nested_in_domain(at, as_, &args, caller_id);
            match entered {
                Some(entered) if ran.is_ok() => self.leave_rows(entered).and(ran),
                _ => ran,
            }
        });
        self.st.set_domain(outer);
        ran
    }

    fn nested_in_domain(
        &mut self,
        at: usize,
        as_: &str,
        args: &[Value],
        caller_id: Option<Value>,
    ) -> Result<Outcome, Thrown> {
        let caller = match caller_id {
            Some(id) => id,
            None => self.session(as_, None),
        };
        let mut frame = self.frame_of(at, args);
        if !self.allowed(at, &frame, &caller)? {
            return Err(Thrown::halt("forbidden"));
        }
        let c = self.c.clone();
        let code = &c.effects[at];
        let params: Vec<&str> = code.params.iter().map(|param| &*param.name).collect();
        let needs = queue::resolve_needs(&code.needs, &params, args, &caller);
        let sent: Vec<Value> =
            args.iter().zip(&code.params).filter(|(_, param)| !param.secret).map(|(arg, _)| arg.clone()).collect();
        let arg_bytes = codec::size(&Value::List(sent.into())).unwrap_or(usize::MAX);
        self.depth += 1;
        let saved_result = std::mem::take(&mut self.turn.result);
        let taken = if self.forced(&code.needs) {
            Taken::Busy
        } else {
            queue::acquire(&mut self.slots, &needs, 64, self.depth, self.st.time, code.wait_ms, None)
        };
        match taken {
            Taken::Held => {}
            Taken::Wait | Taken::Busy => {
                self.turn.result = saved_result;
                self.depth -= 1;
                return Err(Thrown::halt("busy"));
            }
        }
        let ran = if self.charge(&caller, arg_bytes) {
            self.run_stmts(&code.body, &mut frame, as_, &caller, Mode::Effect)
                .map(|()| std::mem::take(&mut self.turn.result))
        } else {
            Err(Thrown::halt("quota"))
        };
        self.turn.result = saved_result;
        self.depth -= 1;
        queue::release(&mut self.slots, &needs);
        ran.map(Outcome::Done)
    }

    /// A window is told to go somewhere or go back when the call that tells it commits.
    pub(crate) fn tell(&mut self, told: Tell) {
        self.tells.push(told);
    }
}

/// What a call hands its commit.
struct Commit<'a> {
    at: usize,
    as_: &'a str,
    args: &'a [Value],
    caller: &'a Value,
    ids_from: u32,
    result: Value,
    schedule: Vec<Value>,
    forgets: Vec<Value>,
    reads: Vec<Value>,
    gate_key: String,
    declassify: Value,
}

/// The refusals of an effect in the minute since the server's log said the first of them.
#[derive(Default)]
pub(crate) struct Refusals {
    since: i64,
    count: u32,
    callers: std::collections::HashSet<String>,
}

impl World {
    // A call its `allow` refused: a server whose clock runs says so in its log, once a minute for each effect, with how
    // many more there were; a test does not.
    fn refused_call(&mut self, effect: &str, caller: &Value) {
        if self.devices.clock.is_none() {
            return;
        }
        let now = super::serve::wall_clock();
        if let Some(kept) = self.refusals.get_mut(effect)
            && now - kept.since < 60_000
        {
            kept.count += 1;
            kept.callers.insert(caller.key());
            return;
        }
        if let Some(kept) = self.refusals.get(effect)
            && kept.count > 0
        {
            let (count, callers) = (kept.count, kept.callers.len());
            self.server_log(format!(
                "refused {effect} {count} more time{} in the minute after, by {callers} caller{}",
                if count == 1 { "" } else { "s" },
                if callers == 1 { "" } else { "s" }
            ));
        }
        self.refusals.insert(effect.to_string(), Refusals { since: now, count: 0, ..Refusals::default() });
        // A caller the program names, the operator, the clock, or a gate, is said by its name, and a person by the short
        // form of their Id.
        let named = if self.is_clock(caller) {
            Some("clock".to_string())
        } else if *caller == self.st.operator_id {
            Some("operator".to_string())
        } else {
            self.st.gates.iter().find(|(_, id)| id == caller).map(|(name, _)| name.to_string())
        };
        let who = match (named, caller.short()) {
            (Some(name), _) => format!("the {name}"),
            (None, Some(short)) => short,
            (None, None) => "the caller".into(),
        };
        self.server_log(format!("refused {effect}: its allow does not hold for {who}"));
    }
}
