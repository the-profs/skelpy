//! A call of an effect (docs/design/foundation.md, "A call"): who may make it, what it holds while it runs, its
//! statements run on the state as it is, and what it wrote committed as one event, sealed and written as the rows it
//! changed, or nothing at all.

use super::queue::{self, Began, Need, Taken};
use super::scope::Mode;
use super::surface::{Changes, merged};
use super::{AFTER_QUOTA, BYTE_QUOTA, CALL_QUOTA, Steps, Tell, Thrown, Touched, Turn, World};
use crate::outside::Fault;
use skelpy_core::bounds::{GIVEN_BYTES_MOST, JOBS_ASKING_A_DATABASE, JOBS_ASKING_A_SERVICE, JOBS_ASKING_MOST};
use skelpy_core::check::value_kind::arguments;
use skelpy_core::log::earlier::other_forms;
use skelpy_core::log::entries::entry_patch;
use skelpy_core::log::event::{
    CROSS, Crossing, Event, call_key, foreign_deliveries, logged_write, record, set_field, text_of,
};
use skelpy_core::log::items::{is_item_patch, item_patch, item_patch_at, parts};
use skelpy_core::log::jobs::JobId;
use skelpy_core::log::outbox::fold_crossings;
use skelpy_core::log::rows::{row_patch, row_patch_at, rows_known};
use skelpy_core::syntax::ast::{ItemKind, Source};
use skelpy_core::value::list::{List, Slot};
use skelpy_core::value::personal::{Filed, is_of, redact, seal_value, sealed};
use skelpy_core::value::{Rec, Value, codec, hex};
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

    /// What it gave back: none when it did not commit.
    pub(crate) fn gave(self) -> Value {
        match self {
            Outcome::Done(gave) => gave,
            _ => Value::None,
        }
    }
}

/// A write of a call, planned: the name, what it was, what it will be, sealed, and, of a list written over a list, the
/// slots of the rows it changed, when they are known.
struct Planned {
    at: usize,
    before: Value,
    sealed: Value,
    slots: Option<Vec<Slot>>,
}

/// The slots of the rows a write of a list over a list changed: those the write says it touched, or those found through
/// what the two lists do not share, so a list written whole that was made from the one there, as `rows <- rows + [row]`
/// writes it, costs the rows it changed. None of anything else, and of a list that shares too little with the one
/// before, which is read whole.
pub(crate) fn rows_touched(before: &Value, after: &Value, said: Option<Vec<Slot>>) -> Option<Vec<Slot>> {
    match (before, after, said) {
        (Value::List(_), Value::List(_), Some(slots)) => Some(slots),
        (Value::List(was), Value::List(now), None) => now.apart_from(was),
        _ => None,
    }
}

/// A write a commit makes: the name, what it was, what it is, and the rows it changed when it is a collection's, or the
/// items when it is another list's.
pub(crate) struct Rewritten {
    pub(crate) at: usize,
    pub(crate) before: Value,
    pub(crate) after: Value,
    pub(crate) rows: Option<Value>,
    pub(crate) items: Option<Value>,
}

impl Rewritten {
    /// Whether each row of a collection is known by an `id` after the write, when that is known of it before: a write
    /// of rows says each by its id, and a write of items leaves them known when each item it put there is, so a
    /// collection whose rows a write moves is not read again to tell.
    pub(crate) fn rows_known(&self, before: Option<bool>) -> Option<bool> {
        let known = match &self.items {
            _ if self.rows.is_some() => true,
            Some(items) => before == Some(true) && parts(items).all(|(_, _, after)| rows_known(after)),
            None => false,
        };
        known.then_some(true)
    }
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

/// The call of a line of a test, as who made it sends it again: with the key of the gate it came through, if any.
pub(crate) struct SentByLine {
    call: Waiter,
    gate_key: String,
}

impl Waiter {
    // The call as a trace says it: that of a line as its window makes it, `buy as anna`.
    fn said(&self) -> String {
        if self.asked.id.is_some() { format!("{} as {}", self.effect, self.as_) } else { self.effect.clone() }
    }
}

impl SentByLine {
    /// The call, as a trace says it.
    pub(crate) fn said(&self) -> String {
        self.call.said()
    }
}

/// What is left of a call that ended to who made it: what it still holds of its queue, when a window made it, which is
/// given back to `unlock` once its answer is sent; and what it tells a window that is on another node.
#[derive(Debug, Default)]
pub struct Kept {
    needs: Vec<Need>,
    pub(crate) told: Vec<Tell>,
}

impl Kept {
    /// Whether it holds something of the queue.
    pub(crate) fn holds(&self) -> bool {
        !self.needs.is_empty()
    }
}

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
    // Of a call of the clock, and of one run again with what other systems answered it, which waits behind another: those
    // answers, what made it, and its gate's key, so it is run again with them and never asks or is charged twice.
    resumed: Option<Box<Resumed>>,
}

impl Waiter {
    // Whether it waits as long as what it waits for takes: a call of the clock, which nobody waits for.
    fn lasts(&self) -> bool {
        self.resumed.as_ref().is_some_and(|resumed| resumed.origin.of_clock())
    }

    // Whether it has waited as long as its effect lets it.
    fn expired(&self, time: i64) -> bool {
        self.began.expired(time, self.wait)
    }
}

/// What a call run just now waits for, when it ends later: another system, by the ticket of what it asked, or another
/// call it waits behind with the answers it was run again with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Parked {
    Asked(u64),
    Queued,
}

/// What a call of the clock, or one run again with the answers of other systems, keeps while it waits behind another.
#[derive(Clone, Debug)]
pub(crate) struct Resumed {
    answers: std::collections::HashMap<String, Result<crate::outside::Answer, Fault>>,
    origin: Origin,
    gate_key: String,
}

/// A call that waits off the world for what it asked of other systems: the call, as it is run again, what it waits
/// for, and what the systems answered it so far.
pub(crate) struct Suspended {
    // What it asked that is not answered yet: the key of each ask, by its ticket.
    flying: Flying,
    // The key the call's answer is kept by, when its window gave it an id, and who made it.
    memo: Option<String>,
    by: Value,
    // The system its effect first asks.
    on: Option<Arc<str>>,
    call: Waiter,
    answers: std::collections::HashMap<String, Result<crate::outside::Answer, Fault>>,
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
/// answered; a job of `after` leaves the jobs, and is written refused when it did not commit, unless it runs again
/// later, as a run of `every` does; a message is taken again, with what its call was answered; and a gate's message is
/// taken by its key once it committed, and its sender is answered.
#[derive(Clone, Debug, Default)]
pub(crate) enum Origin {
    #[default]
    Reply,
    Job(JobId),
    Every(super::clock::EveryRun),
    /// A message, and, when another node handed it here, the intention it keeps there.
    Message(Box<(Crossing, Option<String>)>),
    Gate,
}

impl Origin {
    // Whether it is the clock's own, whose calls are bounded together and not by who makes them.
    fn of_clock(&self) -> bool {
        matches!(self, Origin::Job(_) | Origin::Every(_) | Origin::Message(_))
    }

    // Whether its call waits behind another as long as that takes: a job and a run of `every`, which are run once. A
    // message is tried again at the end of each turn, and a window is told that what it asked is busy.
    fn waits_behind(&self) -> bool {
        matches!(self, Origin::Job(_) | Origin::Every(_))
    }
}

/// What a message is taken again with once its call does not wait any more: what other systems answered it; that they
/// did not, which the node that sent it is told when it sends it again; or that a forget ended it, since what it was
/// given would bring a person back.
#[derive(Debug)]
pub(crate) enum Heard {
    Answers(Answered),
    Nothing,
    Ended,
}

/// What other systems answered a call, by what it asked.
pub(crate) type Answered = std::collections::HashMap<String, Result<crate::outside::Answer, Fault>>;

/// What a call asked that is not answered yet: the key of each ask, by its ticket, in the order they were asked.
pub(crate) type Flying = std::collections::BTreeMap<u64, String>;

/// What a call is run again with: what other systems answered it so far, what it asked that is still on its way, and
/// the number it waits under while anything is.
#[derive(Default)]
pub(crate) struct Rerun {
    pub(crate) answers: Answered,
    flying: Flying,
    under: Option<u64>,
}

impl Rerun {
    /// A call run again with every answer it waited for.
    pub(crate) fn with(answers: Answered) -> Rerun {
        Rerun { answers, ..Rerun::default() }
    }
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
    /// What it tells the window, when that is on another node.
    pub told: Vec<Tell>,
}

/// A call that waited when a person it was made by, or was given, was forgotten: it ends, and brings nothing of them
/// back. What made it, and the window that made it, with who waits for its answer.
pub(crate) struct Ending {
    origin: Origin,
    window: Arc<str>,
    asked: Asked,
}

/// What a forget leaves to do once its commit is made: the calls it ended while they waited, to be answered, and the
/// tickets of what was asked of other systems when it was, since a service is asked to delete a person once each is
/// answered: one that was on its way may bring it something of them.
#[derive(Default)]
pub(crate) struct Ended {
    calls: Vec<Ending>,
    pub(crate) trailing: std::collections::HashSet<u64>,
}

/// The answers of the calls a window gave an id, by who made each and its id, with when each was kept, the oldest first
/// in `order`; the event of each that committed and whose window has not said it heard the answer, so a call is never
/// run twice; and the key and the id of the window's call now running.
#[derive(Default)]
pub(crate) struct Answers {
    memo: HashMap<String, (u64, Outcome)>,
    order: BTreeMap<u64, String>,
    stamp: u64,
    pub(crate) answered: HashMap<String, i64>,
    // Each of them by its event, with when it was answered, the oldest first, so the ids of calls older than
    // `CALL_IDS_KEPT_MS` are let go of: one for each of `answered`.
    pub(crate) answered_at: BTreeMap<i64, (i64, String)>,
    key: Option<String>,
    id: Option<String>,
}

impl Answers {
    /// The answers kept for the calls that made no event, which no event clears, each changed where it is as what is a
    /// person's in it is cleared.
    pub(crate) fn change(&mut self, change: &mut impl FnMut(&mut Value)) {
        for (_, outcome) in self.memo.values_mut() {
            if let Outcome::Done(value) = outcome {
                change(value);
            }
        }
    }
}

// An answer of another system as it came, and not as a program read it.
fn as_it_came(answer: &mut Result<crate::outside::Answer, Fault>) {
    if let Ok(crate::outside::Answer::Read { answer: came, .. }) = answer {
        let came = std::mem::replace(&mut **came, crate::outside::Answer::Text(String::new()));
        *answer = Ok(came);
    }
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
        let (go, stay) =
            asks.into_iter().partition(|(ticket, _)| self.asker(*ticket).is_none_or(|call| !call.answers.is_empty()));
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
            || self.waiters.iter().any(|call| call.resumed.as_ref().is_some_and(|resumed| !resumed.answers.is_empty()))
            || self.heard.values().any(|heard| !matches!(heard, Heard::Nothing))
    }

    /// The calls that wait in the world of the program before, in the same process, wait in this one, so what they
    /// asked of another system is not asked twice: each is run again by this program from its start, with the answers
    /// it has, as it is by the same one, and asks what it has no answer to. An answer of a system the program now says
    /// otherwise is not one of it; a job the log or the program no longer has ends; and the jobs of `every` go on from
    /// when they were next due. Those that wait for nothing on its way are run by `take_up`.
    pub(crate) fn carry_calls(&mut self, before: &mut World) {
        self.tickets = before.tickets;
        self.outside.writing = std::mem::take(&mut before.outside.writing);
        self.written = std::mem::take(&mut before.written);
        self.ended = std::mem::take(&mut before.ended);
        self.woken.append(&mut before.woken);
        for job in &mut self.every {
            if let Some(held) = before.every.iter().find(|held| held.key == job.key) {
                job.goes_on_from(held);
            }
        }
        let (was, now) = (before.prog.clone(), self.prog.clone());
        // Whether a system is the one the program before asked, by what an ask is known by, which begins with its name.
        let same = |key: &str| {
            let name = key.split('\0').next().unwrap_or("");
            was.secret(name).is_some_and(|held| now.secret(name) == Some(held))
        };
        let effect = |name: String| now.renames.name(&name).to_string();
        // What was not sent to another system yet: a write is, and a call asks again.
        let unsent: std::collections::HashSet<u64> = before
            .asks
            .iter()
            .map(|(ticket, _)| *ticket)
            .chain(before.after_writes.drain(..).map(|read| read.ticket))
            .collect();
        self.asks.extend(before.asks.drain(..).filter(|(ticket, _)| !before.asked_by.contains_key(ticket)));
        before.asked_by.clear();
        let mut waiting: Vec<(u64, Suspended)> = std::mem::take(&mut before.suspended).into_iter().collect();
        waiting.sort_unstable_by_key(|(under, _)| *under);
        for (under, mut held) in waiting {
            let Some(origin) = self.carried_origin(before, held.origin, &effect) else { continue };
            held.origin = origin;
            held.call.effect = effect(held.call.effect);
            held.answers.retain(|key, _| same(key));
            held.answers.values_mut().for_each(as_it_came);
            // What is on its way to a system the program still names is waited for; the rest it asks again.
            held.flying.retain(|ticket, key| same(key) && !unsent.contains(ticket));
            if !held.flying.is_empty() {
                self.asked_by.extend(held.flying.keys().map(|ticket| (*ticket, under)));
                self.suspended.insert(under, held);
                continue;
            }
            let Suspended { call, answers, origin, gate_key, .. } = held;
            let resumed = Some(Box::new(Resumed { answers, origin, gate_key }));
            self.waiters.push(Waiter { began: Began::now(self.st.time), resumed, ..call });
        }
        for mut call in std::mem::take(&mut before.waiters) {
            if let Some(resumed) = &mut call.resumed {
                let origin = std::mem::take(&mut resumed.origin);
                let Some(origin) = self.carried_origin(before, origin, &effect) else { continue };
                resumed.origin = origin;
                resumed.answers.retain(|key, _| same(key));
                resumed.answers.values_mut().for_each(as_it_came);
            }
            call.effect = effect(call.effect);
            self.waiters.push(call);
        }
        for (key, mut heard) in before.heard.drain() {
            if let Heard::Answers(answers) = &mut heard {
                answers.retain(|key, _| same(key));
                answers.values_mut().for_each(as_it_came);
            }
            self.heard.insert(key, heard);
        }
    }

    // What made a call of the world before, as it is known in this one, where its job or its message waits for it to
    // end: none when the log or the program no longer has it.
    fn carried_origin(&mut self, before: &World, origin: Origin, now: &impl Fn(String) -> String) -> Option<Origin> {
        match origin {
            Origin::Reply | Origin::Gate => Some(origin),
            Origin::Job(id) => {
                let id = self.st.pending.same(before.st.pending.get(id)?)?;
                self.st.pending.away(id);
                Some(Origin::Job(id))
            }
            Origin::Every(run) => self.every.iter().any(|job| job.key == run.key).then_some(Origin::Every(run)),
            Origin::Message(mut message) => {
                if message.1.is_none() && self.st.outbox.with_key(&message.0.key).is_empty() {
                    return None;
                }
                message.0.name = now(std::mem::take(&mut message.0.name));
                self.calling.insert(message.0.key.clone());
                Some(Origin::Message(message))
            }
        }
    }

    /// The calls taken from the world before that wait for nothing on its way are run, once the windows that made them
    /// are of this world.
    pub fn take_up(&mut self) {
        self.pump();
    }

    /// What another system answered a call that waits for it: the call is run again with every answer it has, and is
    /// answered once it ends, as a call that waited behind another is; or it asks again.
    pub fn answered(&mut self, ticket: u64, answer: Result<crate::outside::Answer, Fault>) {
        if let Some(meanwhile) = &mut self.answered_meanwhile {
            meanwhile.push((ticket, answer));
            return;
        }
        // What was on its way when a person was forgotten has arrived: the services may be asked to delete them.
        let last = self.ended.trailing.remove(&ticket) && self.ended.trailing.is_empty();
        self.answer_given(ticket, answer);
        if last
            && self.delivery.auto
            && let Err(thrown) = self.deliver_crossings()
        {
            self.server_log(thrown.said().to_string());
        }
    }

    fn answer_given(&mut self, ticket: u64, answer: Result<crate::outside::Answer, Fault>) {
        // A write is delivered with what it came to when the outbox is next delivered.
        if let Some(key) = self.outside.writing.answered(ticket) {
            let written = match answer {
                Ok(crate::outside::Answer::Written(written)) => written,
                Ok(_) => Err(Fault::for_now("the database answered a write with something else")),
                Err(why) => Err(why),
            };
            self.written.insert(key, written);
            if self.delivery.auto
                && let Err(thrown) = self.deliver_crossings()
            {
                self.server_log(thrown.said().to_string());
            }
            return;
        }
        let Some(under) = self.asked_by.remove(&ticket) else { return };
        let Some(held) = self.suspended.get_mut(&under) else { return };
        let Some(key) = held.flying.remove(&ticket) else { return };
        held.answers.insert(key, answer);
        // A message is taken again once everything its call asked is answered, and keeps its answers here until then.
        if !held.flying.is_empty() && matches!(held.origin, Origin::Message(_)) {
            return;
        }
        let Some(Suspended { flying, call, answers, origin, gate_key, .. }) = self.suspended.remove(&under) else {
            return;
        };
        self.resume_call(call, Rerun { answers, flying, under: Some(under) }, origin, gate_key);
    }

    // The call that waits for what a ticket asked.
    fn asker(&self, ticket: u64) -> Option<&Suspended> {
        self.suspended.get(self.asked_by.get(&ticket)?)
    }

    // A call run again with what other systems answered it so far, as each answer comes: it asks what else it reads,
    // waits for what is still on its way, waits behind another with its answers, or ends as what made it says.
    fn resume_call(&mut self, call: Waiter, rerun: Rerun, origin: Origin, gate_key: String) {
        // A message is taken again as it was the first time, and its call is run with its answers then.
        if let Origin::Message(message) = origin {
            self.hear(&message.0, message.1.as_deref(), Heard::Answers(rerun.answers));
            return;
        }
        let reply = call.asked.awaited().then(|| (call.as_.clone(), call.asked.clone()));
        // It is run again as it was run: with the gate's key, or as the day's run of `every`, and in its organisation;
        // one that waits again keeps what made it.
        let outer = std::mem::replace(&mut self.given_tenant, call.tenant);
        let outer_gate = std::mem::replace(&mut self.turn.gate_key, gate_key);
        let every = match &origin {
            Origin::Every(run) => Some(run.key.clone()),
            _ => self.running.every.clone(),
        };
        let job = match &origin {
            Origin::Job(id) => self.st.pending.get(*id).map(super::clock::ran),
            _ => None,
        };
        let outer_running = std::mem::replace(&mut self.running, super::clock::Running { every, job });
        self.made_by = origin.clone();
        self.rerun = Some(rerun);
        self.parked = None;
        let (outcome, kept) =
            self.call_asked(&call.effect, &call.as_, call.args, call.caller, Asked { keep: false, ..call.asked });
        self.rerun = None;
        self.made_by = Origin::Reply;
        self.running = outer_running;
        self.turn.gate_key = outer_gate;
        self.given_tenant = outer;
        if self.parked.take().is_some() {
            return;
        }
        self.ended(origin, &outcome);
        if let Some((window, asked)) = reply
            && !matches!(outcome, Outcome::Waiting)
        {
            self.wake(window, asked, outcome, kept.told);
        }
    }

    // A call that ended after it waited, to be answered.
    fn wake(&mut self, window: Arc<str>, asked: Asked, outcome: Outcome, told: Vec<Tell>) {
        self.woken.push(Woken { window, id: asked.id.unwrap_or_default(), replies: asked.replies, outcome, told });
    }

    // What is done when a call that waited ends, by what made it.
    fn ended(&mut self, origin: Origin, outcome: &Outcome) {
        match origin {
            // A window or the operator is answered by the caller; a gate's key was taken with its event.
            Origin::Reply | Origin::Gate => {}
            Origin::Job(id) => {
                self.st.pending.back(id);
                self.settle_job(id, outcome);
            }
            Origin::Every(run) => self.settle_every(run, outcome),
            // A forget ended it: what refuses a message sends it to its `else`.
            Origin::Message(message) => self.hear(&message.0, message.1.as_deref(), Heard::Ended),
        }
    }

    // A message whose call waits no more is taken again, with what was answered it.
    fn hear(&mut self, job: &Crossing, group: Option<&str>, heard: Heard) {
        self.calling.remove(&job.key);
        self.heard.insert(job.key.clone(), heard);
        if let Some(group) = group {
            // Its sender is told what it came to when it sends it again.
            if self.accept(job, group) == "retry" {
                self.heard.insert(job.key.clone(), Heard::Nothing);
            }
        } else if self.delivery.auto
            && let Err(thrown) = self.deliver_crossings()
        {
            self.server_log(thrown.said().to_string());
        }
        // Answers that no message took are of one that is not there any more.
        if matches!(self.heard.get(&job.key), Some(Heard::Answers(_))) && self.st.outbox.with_key(&job.key).is_empty() {
            self.heard.remove(&job.key);
        }
    }

    // Whether the clock may run an effect now: one that asks another system waits its turn, behind as many of the
    // clock's calls as that system is asked at once, and starts as soon as one of them ends; and none that asks begins
    // while the world prepares to let go of its log.
    pub(crate) fn has_room(&self, effect: &str) -> bool {
        let Some(on) = self.c.effect_at.get(effect).and_then(|at| self.c.effects[*at].asks.as_ref()) else {
            return true;
        };
        if !self.outside.off_world {
            return true;
        }
        let database = self.prog.secret(on).is_some_and(|secret| skelpy_core::check::expr::is_database(secret.source));
        let most = if database { JOBS_ASKING_A_DATABASE } else { JOBS_ASKING_A_SERVICE };
        let of_clock = || self.suspended.values().filter(|held| held.origin.of_clock());
        !self.outside.leaving
            && of_clock().count() < JOBS_ASKING_MOST
            && of_clock().filter(|held| held.on.as_ref() == Some(on)).count() < most
    }

    /// How many calls wait now for each system they ask, by its name.
    pub(crate) fn asking(&self) -> Vec<(String, usize)> {
        let mut asked: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for on in self.suspended.values().filter_map(|held| held.on.as_ref()) {
            *asked.entry(on.to_string()).or_default() += 1;
        }
        asked.into_iter().collect()
    }

    /// The call of a line of a test, or, with its key, of a gate's message, which is taken once: answered at once, or, in
    /// a simulation, made as a window or the message's sender makes it, which waits for what it asks of other systems,
    /// and a window's holds its queue until it is answered.
    pub(crate) fn call_of_line(
        &mut self,
        effect: &str,
        as_: &str,
        args: Vec<Value>,
        caller: Option<Value>,
        gate_key: Option<&str>,
    ) -> Result<Outcome, Thrown> {
        let of_gate = gate_key.is_some();
        let asked = self.test.line.map_or_else(Asked::default, |line| Asked {
            id: (!of_gate).then(|| line.to_string()),
            keep: !of_gate,
            waits: true,
            replies: vec![line],
            ..Asked::default()
        });
        let call = |world: &mut World| world.call_with(effect, as_, args, caller, asked);
        let ended = match gate_key {
            Some(key) => {
                self.once_for_key(key, call).unwrap_or_else(|| Ok((Outcome::Done(Value::None), Kept::default())))
            }
            None => call(self),
        };
        let (outcome, kept) = ended?;
        if kept.holds() {
            self.test.kept.push(kept);
        }
        Ok(outcome)
    }

    /// The calls of the lines of a test that wait here, as who made them sends them again, in the order they were made:
    /// only those are answered by a number.
    pub(crate) fn sent_by_lines(&self) -> Vec<SentByLine> {
        let suspended = self.suspended.values().map(|held| (&held.call, held.gate_key.as_str()));
        let queued = self
            .waiters
            .iter()
            .map(|call| (call, call.resumed.as_ref().map_or("", |resumed| resumed.gate_key.as_str())));
        let of_lines = suspended.chain(queued).filter(|(call, _)| !call.asked.replies.is_empty());
        let mut sent: Vec<SentByLine> =
            of_lines.map(|(call, key)| SentByLine { call: call.clone(), gate_key: key.to_string() }).collect();
        sent.sort_unstable_by_key(|sent| sent.call.asked.replies[0]);
        sent
    }

    /// A call of a line sent again to a server that stopped before it answered it: it waits again, or has ended.
    pub(crate) fn send_again(&mut self, sent: SentByLine) {
        let SentByLine { call, gate_key } = sent;
        let outer = std::mem::replace(&mut self.given_tenant, call.tenant);
        self.made_by = if gate_key.is_empty() { Origin::Reply } else { Origin::Gate };
        let outer_key = std::mem::replace(&mut self.turn.gate_key, gate_key);
        let asked = Asked { keep: false, began: None, ..call.asked };
        let (outcome, kept) = self.call_asked(&call.effect, &call.as_, call.args, call.caller, asked.clone());
        self.turn.gate_key = outer_key;
        self.made_by = Origin::Reply;
        self.given_tenant = outer;
        if !matches!(outcome, Outcome::Waiting) {
            self.wake(call.as_, asked, outcome, kept.told);
        }
    }

    /// The system a ticket was asked of, and what asked it: the effect of a call, or the message that writes.
    pub(crate) fn asked_of(&self, ticket: u64) -> Option<(String, String)> {
        if let Some((db, key)) = self.outside.writing.of(ticket) {
            return Some((db.to_string(), format!("the write {key}")));
        }
        let held = self.asker(ticket)?;
        // What a call asked is known by the system first.
        let system = held.flying.get(&ticket)?.split('\0').next().unwrap_or_default();
        Some((system.to_string(), held.call.said()))
    }

    /// Whether the effect of a message, or its write, waits for the answer of another system.
    pub(crate) fn asks_for(&self, key: &str) -> bool {
        self.calling.contains(key) || self.outside.writing.holds(key)
    }

    /// The calls of windows that waited behind another and have run since, each to be answered.
    pub fn take_woken(&mut self) -> Vec<Woken> {
        std::mem::take(&mut self.woken)
    }

    /// What a window's call held is given back once its answer is sent, and what it sent is delivered.
    pub fn unlock(&mut self, kept: Kept) {
        let Kept { needs, .. } = kept;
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
                self.said_of(effect, thrown.said());
                (Outcome::Failed("unavailable".into()), Kept::default())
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

    pub(crate) fn call_with(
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
        self.outside.asking = crate::outside::Asking::default();
        if self.disk_failed.is_some() {
            return Ok((Outcome::Failed("unavailable".into()), Kept::default()));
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
            return Ok((given_back(saved), Kept::default()));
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
        // And it is made the program's own: a record a window sends is named, and at the version the program says.
        let args = match arguments(&prog, effect, &decl.params, args, !self.is_clock(&caller)) {
            Ok(args) => args,
            Err(wrong) => {
                self.server_log(wrong);
                return Ok((Outcome::Failed("unavailable".into()), Kept::default()));
            }
        };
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
        let Rerun { answers, flying, under } = self.rerun.take().unwrap_or_default();
        let answered = std::mem::replace(&mut self.outside.answers, answers);
        if self.c.effects[at].asks.is_some() {
            self.outside.asking.run = self.run_name(self.answers.key.as_deref());
            self.outside.asking.flying = flying.values().cloned().collect();
            // As many as there is room for among those of all the calls, and one when there is none.
            let room = skelpy_core::bounds::ASKS_AT_ONCE_MOST.saturating_sub(self.asked_by.len());
            self.outside.asking.at_once = skelpy_core::bounds::ASKS_AT_ONCE.min(room).max(1);
        }
        let waits = std::mem::replace(&mut self.outside.waits, asked.waits);
        let answer = self.run_body(at, as_, &args, &caller, &asked);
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
        let asks = std::mem::take(&mut self.outside.asking.asked);
        let waiting = matches!(answer.0, Outcome::Waiting);
        if waiting && self.outside.asking.awaited > 0 && asks.is_empty() && flying.is_empty() {
            // The first ask without an answer is always sent, so this is a mistake of the runtime: it ends the call
            // and says so, where it would wait for good.
            self.server_log(format!("{effect} waits for an answer that nothing asked for"));
            return Ok((Outcome::Failed("unavailable".into()), Kept::default()));
        }
        // It waits off the world for what it asked now, and for what it asked before that is still on its way: also
        // when it was run again and waits behind another call, which it does once its answers are all there.
        if waiting && !(asks.is_empty() && flying.is_empty()) {
            // A call that would wait beside as many of its caller's, or of all callers, as may wait at once is refused
            // as busy. The clock begins no more of its own than there is room for.
            let mine = self.suspended.values().filter(|held| held.by == caller).count();
            if !self.made_by.of_clock() && mine >= skelpy_core::bounds::WAITING_CALLS_PER_CALLER
                || self.suspended.len() >= skelpy_core::bounds::WAITING_CALLS_MOST
            {
                return Ok((Outcome::Failed("busy".into()), Kept::default()));
            }
            let under = under.unwrap_or_else(|| {
                self.tickets += 1;
                self.tickets
            });
            self.parked = Some(Parked::Asked(under));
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
            let on = self.c.effects[at].asks.clone();
            let mut flying = flying;
            for (key, ask) in asks {
                self.tickets += 1;
                let ticket = self.tickets;
                flying.insert(ticket, key);
                self.asked_by.insert(ticket, under);
                // A read of a file of SQLite made while a write of it is off the world reads what the calls answered
                // before it wrote, as it does when each is done at once.
                match &ask {
                    crate::outside::Ask::Read { secret, .. }
                        if secret.source == Source::Sqlite && self.outside.writing.to(&secret.name) > 0 =>
                    {
                        let (db, seq) = (secret.name.clone(), self.st.seq);
                        self.after_writes.push(AfterWrites { ticket, db, seq, ask });
                    }
                    _ => self.asks.push((ticket, ask)),
                }
            }
            let held = Suspended { flying, memo: kept_by, by: caller, on, call, answers, origin, gate_key };
            self.suspended.insert(under, held);
            return Ok(answer);
        }
        if waiting {
            // A call run again with answers keeps them while it waits, with what made it; and so does one of the clock,
            // which waits as long as what it waits for takes.
            let lasts = self.made_by.of_clock();
            let resumed = (again_run || lasts).then(|| {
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
                asked: Asked { began: (!lasts).then_some(began), ..asked },
                tenant: self.given_tenant.clone(),
                began,
                wait: self.wait_of(effect),
                resumed,
            });
        }
        Ok(answer)
    }

    // A test is told of a message that was not sent again, at its next `expect` that does not hold (`Testing::unsent`):
    // of a call that sent it before with what it was given, which is the call it was and writes nothing, or of one that
    // writes what it writes beside it. A server says nothing, since a call made again is what a key is for.
    fn tell_unsent(&mut self, effect: &str, message: &Value, whole: bool) {
        if self.wall().is_some() {
            return;
        }
        let (to, key) = text_of(message, "key").split_once('|').unwrap_or_default();
        let key = match key.split_once(':') {
            Some(("t", text)) => format!("{text:?}"),
            Some(("i", number)) => number.to_string(),
            _ => "of an Id".to_string(),
        };
        let told = if whole {
            format!(
                "{effect} was called again with what it was given before, and what it sends {to} with the key {key} \
                 was sent then: the call is answered as it was, and writes nothing"
            )
        } else {
            format!(
                "what {effect} sends {to} with the key {key} was sent before with the same values: a message goes \
                 once for its key, and is not sent again"
            )
        };
        if !self.test.unsent.contains(&told) {
            self.test.unsent.push(told);
        }
    }

    // What the server's log says of a call that stopped: why, and at which line of the program.
    pub(crate) fn said_of(&mut self, effect: &str, why: &str) {
        let place = match self.turn.stopped_at.take() {
            Some(span) => match span.file() {
                Some(file) => format!(" ({file}:{})", span.line),
                None => format!(" (line {})", span.line),
            },
            None => String::new(),
        };
        self.say_why(effect, effect, format!("{why}{place}"));
    }

    // The answer a call was given, kept for its id as its event keeps it, `filed`; the outcomes that a call sent again
    // would give the same.
    fn remember_filed(&mut self, outcome: Outcome, filed: &Filed) -> Outcome {
        if !filed.is_empty()
            && let Outcome::Done(result) = &outcome
        {
            self.remember(Outcome::Done(filed.keep(result)));
            return outcome;
        }
        self.remember(outcome)
    }

    // The answer a call was given, kept for its id; the outcomes that a call sent again would give the same.
    fn remember(&mut self, outcome: Outcome) -> Outcome {
        let kept = match &outcome {
            Outcome::Done(_) | Outcome::Rejected(_) => true,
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
        while let Some(oldest) = self.answers.answered_at.first_entry()
            && oldest.get().0 < old
        {
            let (_, key) = oldest.remove();
            self.answers.answered.remove(&key);
        }
    }

    /// A window says it heard the answers of calls it made, by their ids: it does not send those again, so their ids
    /// are let go of, and a server holds the ids of the calls whose answers are still on their way, and not of every
    /// call of thirty days.
    pub fn heard<'i>(&mut self, as_: &str, ids: impl IntoIterator<Item = &'i str>) {
        let Some(caller) = self.st.sessions.get(as_).map(|window| window.id.clone()) else { return };
        self.heard_by(&caller, ids);
    }

    /// The same of the calls of a person, as another node says it of a window of its own.
    pub fn heard_by<'i>(&mut self, caller: &Value, ids: impl IntoIterator<Item = &'i str>) {
        for id in ids {
            let key = call_key(caller, id);
            if let Some(seq) = self.answers.answered.remove(&key) {
                self.answers.answered_at.remove(&seq);
            }
            if let Some((stamp, _)) = self.answers.memo.remove(&key) {
                self.answers.order.remove(&stamp);
            }
        }
    }

    // The answer of a call that committed, read from its event, in memory or, before the checkpoint the world stands
    // on, from its store: a call is never run a second time, and one whose event cannot be read is answered as
    // unavailable.
    fn answered_before(&self, key: &str) -> Option<Outcome> {
        let seq = *self.answers.answered.get(key)?;
        let result = match self.st.event_at(seq) {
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
        let full = &self.test.posed.full;
        !full.is_empty() && needs.iter().any(|need| full.contains(&need.name))
    }

    // How long a call of an effect waits behind another, as it says.
    fn wait_of(&self, effect: &str) -> i64 {
        self.c.effect_at.get(effect).map_or(skelpy_core::bounds::WAIT_MS, |at| self.c.effects[*at].wait_ms)
    }

    /// The calls that waited as long as their effects let them and were not run, refused as busy, as a call that waits
    /// is even when nothing it waits for is given back; a server's clock wakes for them.
    pub(crate) fn expire_waits(&mut self) {
        let time = self.st.time;
        let (expired, waiting): (Vec<Waiter>, Vec<Waiter>) =
            std::mem::take(&mut self.waiters).into_iter().partition(|job| !job.lasts() && job.expired(time));
        self.waiters = waiting;
        for job in expired {
            let outcome = Outcome::Failed("busy".into());
            // A call run again with answers ends as what made it says.
            if let Some(resumed) = &job.resumed {
                self.ended(resumed.origin.clone(), &outcome);
            }
            if job.asked.awaited() {
                self.wake(job.as_.clone(), job.asked.clone(), outcome, Vec::new());
            }
        }
    }

    /// When the first call that waits has waited as long as its effect lets it, on the wall's clock.
    pub(crate) fn first_wait_ends(&self) -> Option<i64> {
        self.waiters.iter().filter(|job| !job.lasts()).map(|job| job.began.ends(job.wait)).min()
    }

    // What makes the call about to run, by a name that is the same when it is run again, in this process or in another
    // on the same log, and of no other call; none of one that is not run again, which its window gave no id.
    fn run_name(&self, call: Option<&str>) -> Option<String> {
        let what = match &self.made_by {
            Origin::Reply | Origin::Gate => format!("call\0{}", call?),
            Origin::Job(id) => {
                let job = self.st.pending.get(*id)?;
                let which = job.sent.map_or_else(
                    || {
                        let args = codec::encode(&Value::List(job.args.clone().into()));
                        format!("{}\0{}", job.name, hex(&args.unwrap_or_default()))
                    },
                    |(seq, ord)| format!("{seq}\0{ord}"),
                );
                format!("job\0{which}\0{}", job.at)
            }
            Origin::Every(run) => format!("every\0{}\0{}", run.key, run.due),
            Origin::Message(message) => {
                let (job, _) = &**message;
                format!("message\0{}\0{}\0{}", job.from, job.key, job.hash)
            }
        };
        Some(format!("{}\0{what}", self.log_name()))
    }

    // The calls that waited are run again, apart from the call that let them: what it asked, and what made it, is not
    // theirs.
    fn pump(&mut self) {
        let asking = std::mem::take(&mut self.outside.asking);
        let (made_by, parked) = (std::mem::take(&mut self.made_by), self.parked.take());
        self.run_waiting();
        self.outside.asking = asking;
        (self.made_by, self.parked) = (made_by, parked);
    }

    // The calls that waited, each run as it was made, or refused as busy once it waited as long as its effect lets it.
    fn run_waiting(&mut self) {
        let queued = std::mem::take(&mut self.waiters);
        for mut job in queued {
            // What other systems answered a call is not spent on a commit the disk refuses.
            if self.disk_failed.is_some() && job.resumed.is_some() {
                self.waiters.push(job);
                continue;
            }
            // A call that waited with the answers it was run again with is run again with them, and ends as what made it
            // says.
            let ends = !job.lasts() && job.expired(self.st.time);
            if let Some(resumed) = job.resumed.take() {
                if ends {
                    self.waiters.push(Waiter { resumed: Some(resumed), ..job });
                    self.expire_waits();
                } else {
                    let Resumed { answers, origin, gate_key } = *resumed;
                    self.resume_call(job, Rerun::with(answers), origin, gate_key);
                }
                continue;
            }
            let answer = job.asked.awaited().then(|| (job.as_.clone(), job.asked.clone()));
            let (outcome, kept) = if ends {
                (Outcome::Failed("busy".into()), Kept::default())
            } else {
                let outer = std::mem::replace(&mut self.given_tenant, job.tenant);
                let ended =
                    self.call_asked(&job.effect, &job.as_, job.args, job.caller, Asked { keep: false, ..job.asked });
                self.given_tenant = outer;
                ended
            };
            // A call that waits again is answered when it runs; one that ran is answered now.
            if let Some((window, asked)) = answer
                && !matches!(outcome, Outcome::Waiting)
            {
                self.wake(window, asked, outcome, kept.told);
            }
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
        let code = &c.effects[at];
        let Some(allow) = &code.allow else { return Ok(false) };
        // Asked before the call begins, as whether it may wait for what it holds is, it has the steps the call will have.
        let begun = self.turn.steps.is_some();
        self.turn.steps.get_or_insert_with(|| Steps::new(code));
        let held = self.eval(allow, frame, Mode::Effect, caller);
        if !begun {
            self.turn.steps = None;
        }
        Ok(held?.is_truthy())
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
        let arg_bytes = codec::size_within(&Value::List(sent.into()), GIVEN_BYTES_MOST).unwrap_or(usize::MAX);
        self.depth += 1;
        let taken = if self.forced(&code.needs) {
            Taken::Busy
        } else {
            queue::acquire(&mut self.slots, &needs, 64, self.depth, self.st.time, code.wait_ms, asked.began)
        };
        match taken {
            Taken::Held => {}
            // A gate and a message do not wait behind another call, but one run again with the answers of other systems
            // does, so it does not ask them again.
            Taken::Wait
                if (self.is_clock(caller) || self.is_gate(caller)) && !self.again && !self.made_by.waits_behind() =>
            {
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
        let ran = self.held_body(at, as_, frame, args, caller, ids_from, arg_bytes);
        self.writes = None;
        self.st.draft = None;
        self.touched.iter_mut().for_each(|touched| *touched = None);
        self.depth -= 1;
        // The window is told before the calls that wait for this one run, and tell it more.
        let ran = ran.map(|(outcome, tells)| {
            // The window of a call another node sent is there, and the clock, the operator, and a gate have none.
            if self.caller_only(as_) {
                return (outcome, tells);
            }
            self.told(tells);
            (outcome, Vec::new())
        });
        let committed = matches!(ran, Ok((Outcome::Done(_), _)));
        // A window's call that committed holds what it took until its answer is sent.
        if asked.keep && committed {
            return ran.map(|(outcome, told)| (outcome, Kept { needs, told }));
        }
        self.release(&needs);
        // What a call that committed sent is delivered once it is on disk.
        if committed && self.delivery.auto && !self.delivery.running {
            self.deliver_crossings()?;
        }
        ran.map(|(outcome, told)| (outcome, Kept { told, ..Kept::default() }))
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
    ) -> Result<(Outcome, Vec<Tell>), Thrown> {
        if !self.again && !self.charge(caller, arg_bytes) {
            return Ok((Outcome::Failed("quota".into()), Vec::new()));
        }
        let (saved, gate_key, next) = self.push_turn(at);
        let outcome = self.turn_body(at, as_, &mut frame, args, caller, ids_from, gate_key, next);
        let turn = std::mem::replace(&mut self.turn, saved);
        // A call that did not commit tells its window nothing, as it writes nothing.
        outcome.map(|outcome| if outcome.ok() { (outcome, turn.tells) } else { (outcome, Vec::new()) })
    }

    // What a call keeps of its own, begun, and what the call around it kept, given back to be put back after: with the
    // key of the gate it came through, or of the message it takes, and that message, when an effect follows it.
    fn push_turn(&mut self, at: usize) -> (Turn, String, Option<Box<Crossing>>) {
        let saved = std::mem::take(&mut self.turn);
        let gate_key = if saved.gate_key.is_empty() { saved.forced_gate_key.clone() } else { saved.gate_key.clone() };
        let next = saved.forced_next.clone();
        self.turn.reads_on = true;
        self.turn.steps = Some(Steps::new(&self.c.effects[at]));
        (saved, gate_key, next)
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
        next: Option<Box<Crossing>>,
    ) -> Result<Outcome, Thrown> {
        let c = self.c.clone();
        let code = &c.effects[at];
        if !self.allowed(at, frame, caller)? {
            self.refused_call(&code.name, caller);
            return Ok(self.remember(Outcome::Failed("forbidden".into())));
        }
        self.file_params(at, args, caller);
        self.writes = Some(Vec::new());
        self.st.draft = Some(vec![None; c.shared.len()]);
        let ran = self.run_effect(&code.body, frame, as_, caller);
        // A run that passed over an ask with no answer yet went on only to find what else the call asks: it wrote
        // nothing, and whatever it came to, the call is run again with the answers.
        if self.outside.asking.awaited > 0 {
            return Ok(Outcome::Waiting);
        }
        match ran.and_then(|()| self.put_back()) {
            Ok(()) => {}
            Err(Thrown::Reject(text)) => return Ok(self.remember(Outcome::Rejected(text))),
            Err(Thrown::Halt { failure, detail }) => {
                if let Some(detail) = detail {
                    self.said_of(&code.name, &detail);
                }
                return Ok(Outcome::Failed(failure));
            }
            Err(Thrown::Error(text)) => {
                self.said_of(&code.name, &text);
                return Ok(Outcome::Failed("unavailable".into()));
            }
            // What it asked is done off the world, and the call is run again with the answer.
            Err(Thrown::Wait) => return Ok(Outcome::Waiting),
            Err(Thrown::Gave(_) | Thrown::Stopped(_)) => {
                unreachable!(
                    "`run_effect` ends an effect with what a `?` or a `return` gives, and a line of a test is of none"
                )
            }
        }
        // The windows its commit is told to are worked out with steps of their own.
        self.turn.steps = None;
        let result = self.sealed_result();
        let written = self.writes.clone().unwrap_or_default();
        let sent = std::mem::take(&mut self.turn.schedule);
        let mut schedule = self.stamped(sent, &written);
        // What follows the message this call takes goes first in its intention.
        if let Some(next) = next.and_then(|job| self.next_op(&job, &result)) {
            let next = self.stamped(vec![next], &written);
            schedule.splice(0..0, next);
        }
        if let Some(job) = self.running.every.clone()
            && self.is_clock(caller)
        {
            schedule.push(super::clock::every_mark(&job));
        }
        if self.is_clock(caller)
            && let Some(ran) = self.running.job.take()
        {
            schedule.push(ran);
        }
        let forgets = std::mem::take(&mut self.turn.forgets);
        let reads: Vec<Value> = self
            .turn
            .reads
            .iter()
            .map(|(name, seq)| record(vec![("name", Value::text(&**name)), ("seq", Value::Int(*seq))]))
            .collect();
        let declassify = std::mem::take(&mut self.turn.declassify);
        let commit = Commit { at, args, caller, ids_from, result, schedule, forgets, reads, gate_key, declassify };
        let outcome = self.commit(commit);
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
    fn commit(&mut self, commit: Commit<'_>) -> Outcome {
        let Commit { at, args, caller, ids_from, result, mut schedule, forgets, reads, gate_key, declassify } = commit;
        let c = self.c.clone();
        let code = &c.effects[at];
        self.sent.pass(self.st.now());
        let filed = std::mem::take(&mut self.turn.filed);
        // A message with a key that was sent before with the same arguments is not sent again. The call that sent it made
        // again, with what it was given, is the one it was, and is answered so: it writes nothing twice. Another call,
        // which was given something else and names the same message, writes what it writes beside it.
        let mut by = String::new();
        let mut again = true;
        let mut duplicates: Vec<usize> = Vec::new();
        for (place, op) in schedule.iter().enumerate() {
            if text_of(op, "op") != "after" {
                continue;
            }
            let key = text_of(op, "key");
            if key.is_empty() {
                continue;
            }
            let given = op.field("args").map(|args| args.items().to_vec()).unwrap_or_default();
            let hash = match text_of(op, "hash") {
                "" => self.hash_args(&given),
                hash => hash.to_string(),
            };
            if by.is_empty() {
                let given = Value::List(self.kept_args(at, args, &filed).into());
                by = self.hash_args(&[Value::text(&*code.name), given])[..16].to_string();
            }
            let same = match self.sent.same(key, &hash) {
                Some(false) => other_forms(&given).iter().any(|form| {
                    let hash = self.hash_args(form);
                    self.sent.same(key, &hash) == Some(true)
                }),
                same => same == Some(true),
            };
            if same {
                duplicates.push(place);
                again &= self.sent.called_by(key, &by) != Some(false);
            } else {
                again = false;
            }
        }
        again &= !duplicates.is_empty();
        for place in &duplicates {
            self.tell_unsent(&code.name, &schedule[*place], again);
        }
        if again {
            self.turn.tells.clear();
            return self.remember_filed(Outcome::Done(result), &filed);
        }
        for (place, op) in schedule.iter_mut().enumerate() {
            if text_of(op, "op") != "after" || text_of(op, "key").is_empty() {
                continue;
            }
            *op = if duplicates.contains(&place) {
                record(vec![
                    ("op", Value::text("again")),
                    ("key", Value::text(text_of(op, "key"))),
                    ("by", Value::text(by.as_str())),
                ])
            } else {
                set_field(op, "by", Value::text(by.as_str()))
            };
        }
        let added = schedule.iter().filter(|op| text_of(op, "op") == "after").count();
        // Who sent what waits, by their hex, worked out only when anything is sent. What the clock and the gates send is
        // bounded by the program's own schedule, as their calls are, and waits beside it.
        let owner = if added > 0 { caller.key() } else { String::new() };
        if added > 0 && !self.is_clock(caller) && !self.is_gate(caller) {
            let waiting = self.st.pending.of_owner(&owner);
            if waiting + added > AFTER_QUOTA {
                return Outcome::Failed("quota".into());
            }
        }
        for id in &forgets {
            for op in self.forget_ops(id) {
                schedule.push(op);
            }
        }
        // The event says whom it forgot, so a stop between it and the checkpoint after it leaves them forgotten.
        if !forgets.is_empty() {
            schedule.push(skelpy_core::log::event::forgot_op(&forgets));
        }
        // A job without a key is known by its place among what this event sends.
        for (place, op) in schedule.iter_mut().enumerate() {
            if text_of(op, "op") == "after" && text_of(op, "key").is_empty() {
                *op = set_field(op, "job", Value::Int(i64::try_from(place).unwrap_or(i64::MAX)));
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
        let mut planned: Vec<Planned> = last
            .into_iter()
            .map(|(name, value)| {
                let before = self.st.shared[name].clone();
                let said = match self.touched[name].take() {
                    Some(Touched::Rows(slots)) => Some(slots),
                    _ => None,
                };
                let slots = rows_touched(&before, &value, said);
                let sealed = self.seal_against(&before, value, slots.as_deref(), now);
                Planned { at: name, before, sealed, slots }
            })
            .collect();
        let mut logged: Vec<(Arc<str>, Value)> = Vec::new();
        let mut written: Vec<(Arc<str>, Value)> = Vec::new();
        let mut rewritten: Vec<Rewritten> = Vec::new();
        // How deep each value written may nest.
        let mut deep: Vec<usize> = Vec::new();
        for item in &mut planned {
            let name = c.shared[item.at].clone();
            // A collection is written by its rows, any other list by its items, and a map and a set by their entries.
            let (rows, patch) = self.patches(item.at, &item.before, &mut item.sealed, item.slots.as_deref());
            // A value written as it was is no change, and the log holds changes.
            let changes = match &patch {
                Some(patch) => ["rows", "at", "keys"]
                    .iter()
                    .any(|part| patch.field(part).is_some_and(|changed| !changed.items().is_empty())),
                None => item.before != item.sealed,
            };
            if !changes {
                continue;
            }
            let first = !self.st.written[item.at];
            logged.push((name.clone(), logged_write(patch.as_ref(), &item.before, &item.sealed, first)));
            deep.push(if patch.is_some() { codec::VALUE_DEPTH + 3 } else { codec::VALUE_DEPTH });
            let items = patch.clone().filter(is_item_patch);
            written.push((name, patch.unwrap_or_else(|| item.sealed.clone())));
            let (before, after) = (item.before.clone(), item.sealed.clone());
            rewritten.push(Rewritten { at: item.at, before, after, rows, items });
        }
        // A value of the state is no deeper than a log, a window, and a checkpoint read, with what carries it: a value
        // written whole, or each row or entry a patch writes, three deeper than the patch, under its rows and its change.
        // Only what the commit writes is walked.
        let too_deep = written.iter().zip(deep).any(|((_, value), deep)| value.depth() > deep);
        let written = Value::Rec(Rec::sorted(written));
        if too_deep {
            self.server_log(format!("{}: a value written {}", code.name, codec::too_deep()));
            return Outcome::Failed("unavailable".into());
        }
        // The cap is on what one commit writes: the changed rows of a collection, not the collection, as its effect says.
        let most = code.commit_bytes;
        let Some(bytes) = codec::size_within(&written, most) else {
            self.server_log(match codec::size_within(&written, GIVEN_BYTES_MOST) {
                Some(bytes) => format!("patch is {bytes} bytes, above {most}, as {} commits", code.name),
                None => format!("patch is above {GIVEN_BYTES_MOST} bytes, and {} commits {most}", code.name),
            });
            return Outcome::Failed("unavailable".into());
        };
        // What came back from the systems the call asked is kept in its event, which is bounded as what it writes is; and
        // it may be what the call wrote as a person's, so it is kept as theirs then.
        let mut answers = std::mem::take(&mut self.turn.answers);
        if !filed.is_empty() {
            for answer in &mut answers {
                let kept = filed.keep(answer.field("answer").unwrap_or(&Value::None));
                *answer = set_field(answer, "answer", kept);
            }
        }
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
            self.server_log(format!(
                "what came back to {} is {kept} bytes, and with the {bytes} it writes above {most}, which an event keeps: ask for less",
                code.name
            ));
            return Outcome::Failed("unavailable".into());
        }
        for item in &planned {
            self.st.shared[item.at] = item.sealed.clone();
        }
        for write in &rewritten {
            self.st.written[write.at] = true;
            self.st.keyed[write.at] = write.rows_known(self.st.keyed[write.at]);
        }
        if no_event {
            if !self.carrying {
                self.surf.changed([], false);
                self.surf.cause_caller = Some(caller.clone());
                self.surf.cause_before = Vec::new();
            }
            self.surf.last_patch_bytes = 0;
            self.note_session(&code.name);
            return self.remember_filed(Outcome::Done(result), &filed);
        }
        self.st.seq += 1;
        // The event is of the time its call read as `now`, unless an event since is of a later one. A server's events
        // of one millisecond share it; without a clock each event is later than the one before.
        let read = self.st.turn_time.unwrap_or(0);
        let shared = read == self.st.time && self.devices.clock.is_some();
        self.st.time = if read > self.st.time || shared { read } else { self.next_stamp() };
        let event = Event {
            seq: self.st.seq,
            time: self.st.time,
            caller: caller.clone(),
            name: code.name.to_string(),
            args: Value::List(self.kept_args(at, args, &filed).into()),
            result: filed.keep(&result),
            reads: Value::List(reads.into()),
            writes: Value::Rec(Rec::sorted(logged)),
            schema: Arc::default(),
            schedule: Value::List(schedule.clone().into()),
            gate_key,
            declassify,
            next: i64::from(self.next_id),
            call: self.answers.id.clone().unwrap_or_default(),
            answers,
        };
        self.st.log.push(event);
        if let Some(super::tenant::Place::Inside(organisation)) = &self.st.place {
            self.surf.inside.note(self.st.seq, organisation);
        }
        if let Some(key) = self.answers.key.clone() {
            if let Some(before) = self.answers.answered.insert(key.clone(), self.st.seq) {
                self.answers.answered_at.remove(&before);
            }
            self.answers.answered_at.insert(self.st.seq, (self.st.time, key));
            self.let_go_of_old_answers();
        }
        // What each value it wrote whole was before it, which only `skelpy dev` says, and so is kept under it alone. The
        // commits that a call sends on to other effects are one change to the people watching. It is kept before the
        // people of the commit are forgotten, who are cleared from it as from all the world holds.
        let wrote_whole = rewritten.iter().filter(|item| self.dev.causes && item.rows.is_none());
        let prior: Changes = wrote_whole.map(|item| (c.shared[item.at].clone(), item.before.clone())).collect();
        let carried = if self.carrying { std::mem::take(&mut self.surf.cause_before) } else { Vec::new() };
        self.surf.cause_before = merged(prior, carried);
        // What the windows are told changed: each name it wrote, and each a forget cleared.
        let mut changed: Vec<Arc<str>> = planned.iter().map(|item| c.shared[item.at].clone()).collect();
        if !forgets.is_empty() {
            // What this commit wrote is in the index before the marks of the people are looked up in it.
            self.reindex_live(&rewritten);
            let cleared = self.apply_forgets(&forgets, self.st.seq);
            self.note_cleared(self.st.seq, &cleared);
            changed.extend(cleared.iter().map(|name| name.as_str().into()));
        }
        // Of a commit that forgot, what it sends is what its event holds, cleared of the people.
        let ops: List = match self.st.log.last() {
            Some(event) if !forgets.is_empty() => event.schedule.items().clone(),
            _ => schedule.into(),
        };
        if self.st.pending.apply(&ops, Some(&owner), self.st.seq) || ops.iter().any(|op| text_of(op, "op") == "stop") {
            self.let_go_of_stopped();
        }
        // A commit that forgot has put its writes in the marks already, and cleared them since.
        self.note_event(Some(if forgets.is_empty() { &rewritten } else { &[] }));
        // A commit the disk refused is not one: its caller is not told it was done, and the log takes no more.
        if self.disk_failed.is_some() {
            if let Some(key) = &self.answers.key
                && let Some(seq) = self.answers.answered.remove(key)
            {
                self.answers.answered_at.remove(&seq);
            }
            return Outcome::Failed("unavailable".into());
        }
        self.surf.changed(changed, self.carrying);
        self.surf.cause_caller = Some(caller.clone());
        self.surf.last_patch_bytes = bytes;
        // The rows of a root of a domain this commit took away go with it, in events that follow it at once.
        self.clear_dropped_now();
        self.end_waiting();
        self.note_session(&code.name);
        self.remember_filed(Outcome::Done(result), &filed)
    }

    // What a call gives back, each person's value in it theirs, as a write of it would be.
    fn sealed_result(&mut self) -> Value {
        let result = std::mem::take(&mut self.turn.result);
        if !self.c.personal {
            return result;
        }
        self.note_filed(&result);
        let c = &self.c;
        seal_value(result, &|record| c.marks(record), Some(self.st.now()))
    }

    // The people whose values an effect says it is given.
    fn file_params(&mut self, at: usize, args: &[Value], caller: &Value) {
        let c = self.c.clone();
        let params = &c.effects[at].params;
        for (param, arg) in params.iter().zip(args) {
            let Some(whose) = &param.personal else { continue };
            // One a message brought says until when it is kept.
            let until = if let Value::Personal(personal) = arg { personal.until } else { None };
            if whose == "caller" {
                self.turn.filed.add(caller, until);
            } else if let Some(place) = params.iter().position(|other| *other.name == **whose)
                && let Some(subject) = args.get(place)
            {
                self.turn.filed.add(subject.reveal(), until);
            }
        }
    }

    // A job or a message that `stop` stopped while its call waited does not go on when the answer comes.
    fn let_go_of_stopped(&mut self) {
        let stopped = |origin: &Origin| match origin {
            Origin::Job(id) => self.st.pending.get(*id).is_none(),
            Origin::Message(message) => message.1.is_none() && self.st.outbox.with_key(&message.0.key).is_empty(),
            _ => false,
        };
        let mut gone: Vec<String> = Vec::new();
        let mut goes_on = |origin: &Origin| {
            let stopped = stopped(origin);
            if let (true, Origin::Message(message)) = (stopped, origin) {
                gone.push(message.0.key.clone());
            }
            !stopped
        };
        self.suspended.retain(|_, held| goes_on(&held.origin));
        self.asked_by.retain(|_, under| self.suspended.contains_key(under));
        self.waiters.retain(|held| held.resumed.as_ref().is_none_or(|resumed| goes_on(&resumed.origin)));
        for key in gone {
            self.calling.remove(&key);
        }
    }

    /// The calls that wait, for another system or behind another call, that these people made or that were given
    /// something of theirs: each ends, since what it was given would bring them back.
    pub(crate) fn end_calls_of(&mut self, people: &[Value]) {
        let theirs = |call: &Waiter, by: Option<&Value>| {
            let by = by.or(call.caller.as_ref());
            by.is_some_and(|by| people.contains(by))
                || call.args.iter().any(|arg| {
                    arg.any(&|held| match held {
                        Value::Personal(personal) => people.iter().any(|one| is_of(&personal.subject, one)),
                        held => people.contains(held),
                    })
                })
        };
        // What was not sent to another system yet is not on its way: of a call that ends, it is not sent.
        let unsent: std::collections::HashSet<u64> = self
            .asks
            .iter()
            .map(|(ticket, _)| *ticket)
            .chain(self.after_writes.iter().map(|read| read.ticket))
            .collect();
        self.ended.trailing.extend(self.asked_by.keys().filter(|ticket| !unsent.contains(*ticket)));
        let mut ended: Vec<(u64, Waiter, Origin)> = Vec::new();
        let waits: Vec<u64> =
            self.suspended.iter().filter(|(_, held)| theirs(&held.call, Some(&held.by))).map(|(at, _)| *at).collect();
        let mut gone: std::collections::HashSet<u64> = std::collections::HashSet::new();
        for under in waits {
            if let Some(held) = self.suspended.remove(&under) {
                gone.extend(held.flying.keys());
                ended.push((under, held.call, held.origin));
            }
        }
        self.asked_by.retain(|ticket, _| !gone.contains(ticket));
        self.asks.retain(|(ticket, _)| !gone.contains(ticket));
        self.after_writes.retain(|read| !gone.contains(&read.ticket));
        ended.sort_unstable_by_key(|(under, _, _)| *under);
        let (mut waiting, mut behind) = (Vec::new(), Vec::new());
        for call in std::mem::take(&mut self.waiters) {
            if theirs(&call, self.st.sessions.get(&call.as_).map(|window| &window.id)) {
                behind.push(call);
            } else {
                waiting.push(call);
            }
        }
        self.waiters = waiting;
        let behind = behind.into_iter().map(|mut call| {
            let origin = call.resumed.take().map_or(Origin::Reply, |resumed| resumed.origin);
            (0, call, origin)
        });
        for (_, call, mut origin) in ended.into_iter().chain(behind) {
            if let Origin::Every(run) = &mut origin {
                run.redact(people);
            }
            self.ended.calls.push(Ending { origin, window: call.as_, asked: call.asked });
        }
        for person in people {
            self.answers.change(&mut |value| redact(value, person));
        }
    }

    // The calls a forget ended are answered, and written refused when they are jobs, once its commit is made.
    fn end_waiting(&mut self) {
        for Ending { origin, window, asked } in std::mem::take(&mut self.ended.calls) {
            let outcome = Outcome::Failed("unavailable".into());
            self.ended(origin, &outcome);
            if asked.awaited() {
                self.wake(window, asked, outcome, Vec::new());
            }
        }
    }

    // A value sealed as the state keeps it: of a list whose write changed rows that are known, those rows alone, since
    // the others are the state's own, sealed when they were written.
    fn seal_against(&self, before: &Value, value: Value, slots: Option<&[Slot]>, now: i64) -> Value {
        let c = &self.c;
        let mark = |record: &str| c.marks(record);
        match (before, &value, slots) {
            (_, table, _) if table.is_table() => value,
            (Value::List(_), Value::List(rows), Some(slots)) => {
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

    /// What an event holds of a write of a name, which is one rule for a call and for the clock: of a collection whose
    /// rows are each known by an id, the rows it changed, from the slots of the rows changed when they are known, and
    /// from the whole of both lists when not; of any other list, the items it changed, found in the same way; and of a
    /// map or a set, its entries. The first is the patch of rows, when the write is one, and the second what the
    /// event holds, none of a value written whole. A list whose rows changed are known is left as one made from the
    /// list there by those rows, with the indexes of that one, the index a patch of rows finds its rows through among
    /// them: however the program made the list, the next write to it costs its own rows.
    pub(crate) fn patches(
        &mut self,
        at: usize,
        before: &Value,
        after: &mut Value,
        slots: Option<&[Slot]>,
    ) -> (Option<Value>, Option<Value>) {
        let lists = match (before, &*after, slots) {
            (Value::List(was), Value::List(now), Some(slots)) => Some((was, now, slots)),
            _ => None,
        };
        let rows = match lists {
            _ if !self.c.collection[at] => None,
            Some((was, now, slots)) => {
                let known = *self.st.keyed[at].get_or_insert_with(|| rows_known(was));
                if known { row_patch_at(was, now, slots) } else { None }
            }
            None => row_patch(before, after),
        };
        let patch = match lists {
            _ if rows.is_some() => rows.clone(),
            Some((was, now, slots)) => Some(item_patch_at(was, now, slots)),
            None => item_patch(before, after).or_else(|| entry_patch(before, after)),
        };
        if let Some((was, now, slots)) = lists {
            *after = Value::List(now.clone().following(was, slots));
        }
        (rows, patch)
    }

    // The arguments as the log keeps them: a secret not at all, and, of a call that wrote, sent, or gave back anything as a
    // person's, each as every such person's, since any of them may have become it. The state is made again from what the
    // call wrote, so nothing needs them open but the person's own copy of what they sent.
    fn kept_args(&self, at: usize, args: &[Value], filed: &Filed) -> Vec<Value> {
        let params = &self.c.effects[at].params;
        params.iter().zip(args).filter(|(param, _)| !param.secret).map(|(_, arg)| filed.keep(arg)).collect()
    }

    // After an event: the deliveries of other logs it took, the messages it sent and took, and the marks of the people
    // it wrote.
    pub(crate) fn note_event(&mut self, rewritten: Option<&[Rewritten]>) {
        self.st.unsee();
        // The event is read where the log holds it, each part of the world that notes it taking what it needs of it.
        let Some(event) = self.st.log.last() else { return };
        // The key of a gate's message is taken with the event that holds it, as a crossing's is below, before any
        // checkpoint can follow, so a restart finds it in one or the other and the message never runs twice.
        if !event.gate_key.is_empty() && !event.gate_key.starts_with(CROSS) {
            self.gate_keys.take(&event.gate_key, event.time);
        }
        let found = foreign_deliveries(std::slice::from_ref(event), &[]);
        self.deliveries.extend(found);
        if let Some(rewritten) = rewritten {
            self.note_closed(rewritten);
        }
        let Some(event) = self.st.log.last() else { return };
        // A release is spaced from the one before it once it committed, and not when it was only tried.
        self.rel.note(event);
        let outbox = std::mem::take(&mut self.st.outbox);
        self.st.outbox = fold_crossings(std::slice::from_ref(event), outbox, &mut self.sent, true);
        self.reindex_event(rewritten);
        // The event is written once the world is what it is after it, since a forget writes a checkpoint of that.
        self.persist();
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
        self.file_params(at, args, &caller);
        let c = self.c.clone();
        let code = &c.effects[at];
        let params: Vec<&str> = code.params.iter().map(|param| &*param.name).collect();
        let needs = queue::resolve_needs(&code.needs, &params, args, &caller);
        let sent: Vec<Value> =
            args.iter().zip(&code.params).filter(|(_, param)| !param.secret).map(|(arg, _)| arg.clone()).collect();
        let arg_bytes = codec::size_within(&Value::List(sent.into()), GIVEN_BYTES_MOST).unwrap_or(usize::MAX);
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
            self.run_effect(&code.body, &mut frame, as_, &caller).map(|()| std::mem::take(&mut self.turn.result))
        } else {
            Err(Thrown::halt("quota"))
        };
        self.turn.result = saved_result;
        self.depth -= 1;
        queue::release(&mut self.slots, &needs);
        ran.map(Outcome::Done)
    }

    /// The window of the call that runs is told something, once the call commits.
    pub(crate) fn tell(&mut self, told: Tell) {
        self.turn.tells.push(told);
    }
}

// The answer of a call as its caller is told it: the log keeps it as the values of the people the call wrote of.
fn given_back(outcome: Outcome) -> Outcome {
    match outcome {
        Outcome::Done(Value::Personal(personal)) => Outcome::Done(personal.value.clone()),
        other => other,
    }
}

/// What a call hands its commit.
struct Commit<'a> {
    at: usize,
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

impl World {
    // A call its `allow` refused, said in the server's log. A caller the program names, the operator, the clock, or a
    // gate, is said by its name, and a person by the short form of their Id.
    fn refused_call(&mut self, effect: &str, caller: &Value) {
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
        self.say_refused(effect, &caller.key(), &who);
    }
}
