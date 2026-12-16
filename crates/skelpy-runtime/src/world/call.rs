//! A call of an effect (docs/design/foundation.md, "A call"): who may make it, what it holds while it runs, its
//! statements run on the state as it is, and what it wrote committed as one event, sealed and written as the rows it
//! changed, or nothing at all.

use super::queue::{self, Taken};
use super::scope::Mode;
use super::{AFTER_QUOTA, BYTE_QUOTA, CALL_QUOTA, PATCH_MAX, Tell, Thrown, Touched, Turn, World};
use skelpy_core::check::value_kind::argument_error;
use skelpy_core::log::event::{CROSS, Event, apply_schedule, foreign_deliveries, record, text_of};
use skelpy_core::log::outbox::fold_crossings;
use skelpy_core::log::rows::{row_patch, row_patch_at, rows_known};
use skelpy_core::value::list::List;
use skelpy_core::value::personal::{Mark, seal_value};
use skelpy_core::value::{Personal, Rec, Value, codec};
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

impl World {
    /// A call of an effect as a window, a test, or the clock makes it: `as_` is the window, and `caller` the person when
    /// it is not the window's.
    pub fn call(&mut self, effect: &str, as_: &str, args: Vec<Value>, caller: Option<Value>) -> Outcome {
        match self.call_in(effect, as_, args, caller) {
            Ok(outcome) => outcome,
            Err(thrown) => {
                let said = thrown.said().to_string();
                self.server_log(said);
                Outcome::Rejected("unavailable".into())
            }
        }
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
        if self.writes.is_some() {
            return self.nested_call(effect, as_, args, caller_id);
        }
        // The identities handed out from here on, the caller's own included, are kept by the event of this call.
        self.ids_from = self.next_id;
        let Some(&at) = self.c.effect_at.get(effect) else { return Ok(Outcome::Failed("unavailable".into())) };
        if let Some(id) = &caller_id {
            self.session(as_, Some(id.clone()));
        }
        let caller = match caller_id {
            Some(id) => id,
            None => self.session(as_, None),
        };
        // What a window sends is checked against what the effect asks for before anything reads it.
        let prog = self.prog.clone();
        let decl = prog.effect(effect).expect("an effect the code has");
        if let Some(wrong) = argument_error(&prog, effect, &decl.params, &args, !self.is_clock(&caller)) {
            self.server_log(wrong);
            return Ok(Outcome::Failed("unavailable".into()));
        }
        let args = self.with_secrets(at, args);
        let place = match self.place_among(decl, as_, &caller) {
            Ok(place) => place,
            Err(why) => {
                if !why.is_empty() {
                    self.server_log(why);
                }
                return Ok(Outcome::Failed("forbidden".into()));
            }
        };
        let outer = self.st.turn_time.is_none();
        if outer {
            self.st.turn_time = Some(self.next_stamp());
        }
        let guest = match &place {
            Some(super::tenant::Place::Inside(id)) => self.is_person(&caller) && !self.is_member(id, &caller),
            _ => false,
        };
        let before = self.st.set_place(place, guest);
        let outcome = self.run(at, as_, &args, &caller);
        self.st.set_place(before.0, before.1);
        if outer {
            self.st.turn_time = None;
        }
        outcome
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
    fn run(&mut self, at: usize, as_: &str, args: &[Value], caller: &Value) -> Result<Outcome, Thrown> {
        let tells_at = self.tells.len();
        let outcome = self.run_body(at, as_, args, caller)?;
        if self.depth > 0 {
            return Ok(outcome);
        }
        if outcome.ok() {
            self.told(tells_at)?;
        } else {
            self.tells.truncate(tells_at);
        }
        Ok(outcome)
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

    fn run_body(&mut self, at: usize, as_: &str, args: &[Value], caller: &Value) -> Result<Outcome, Thrown> {
        let c = self.c.clone();
        let code = &c.effects[at];
        let ids_from = self.ids_from;
        let frame = self.frame_of(at, args);
        if !self.allowed(at, &frame, caller)? {
            self.refused_call(&code.name, caller);
            return Ok(Outcome::Failed("forbidden".into()));
        }
        let params: Vec<&str> = code.params.iter().map(|param| &*param.name).collect();
        let needs = queue::resolve_needs(&code.needs, &params, args, caller);
        let sent: Vec<Value> =
            args.iter().zip(&code.params).filter(|(_, param)| !param.secret).map(|(arg, _)| arg.clone()).collect();
        let arg_bytes = codec::encode(&Value::List(sent.into())).map_or(usize::MAX, |bytes| bytes.len());
        self.depth += 1;
        let held = match queue::acquire(&mut self.slots, &needs, 64, self.depth, self.st.time, &self.forced_full) {
            Taken::Held(held) => held,
            Taken::Wait if self.is_clock(caller) || self.is_gate(caller) => {
                self.depth -= 1;
                return Ok(Outcome::Failed("busy".into()));
            }
            Taken::Wait => {
                self.depth -= 1;
                return Ok(Outcome::Waiting);
            }
            Taken::Busy => {
                self.depth -= 1;
                return Ok(Outcome::Failed("busy".into()));
            }
        };
        let outcome = self.held_body(at, as_, frame, args, caller, ids_from, arg_bytes);
        self.writes = None;
        self.st.draft = None;
        self.touched.iter_mut().for_each(|touched| *touched = None);
        self.depth -= 1;
        queue::release(&mut self.slots, &held);
        // What a call that committed sent is delivered once it is on disk.
        if matches!(outcome, Ok(Outcome::Done(_))) && self.delivery.auto && !self.delivery.running {
            self.deliver_crossings()?;
        }
        outcome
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
        if !self.charge(caller, arg_bytes) {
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
            return Ok(Outcome::Failed("forbidden".into()));
        }
        self.writes = Some(Vec::new());
        self.st.draft = Some(vec![None; c.shared.len()]);
        match self.run_stmts(&code.body, frame, as_, caller, Mode::Effect).and_then(|()| self.put_back()) {
            Ok(()) => {}
            Err(Thrown::Reject(text)) => return Ok(Outcome::Rejected(text)),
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
        let key = caller.key();
        let now = self.st.time;
        #[allow(clippy::cast_precision_loss)]
        let (calls, bytes, call_cap, byte_cap) = (1.0, bytes as f64, CALL_QUOTA as f64, BYTE_QUOTA as f64);
        let call_key = format!("c:{key}");
        let byte_key = format!("b:{key}");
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
            return Outcome::Done(result);
        }
        for place in duplicates.into_iter().rev() {
            schedule.remove(place);
        }
        let owner = caller.key();
        let added = schedule.iter().filter(|op| text_of(op, "op") == "after").count();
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
        // The cap is on what one commit writes: the changed rows of a collection, not the collection.
        let bytes = codec::encode(&Value::Rec(Arc::new(Rec::sorted(written)))).map_or(usize::MAX, |bytes| bytes.len());
        if bytes > PATCH_MAX {
            self.tells.truncate(tells_before);
            self.server_log(format!("patch is {bytes} bytes, above {PATCH_MAX}"));
            return Outcome::Rejected("unavailable".into());
        }
        for item in &planned {
            self.st.shared[item.at] = item.sealed.clone();
            // A collection written by its rows was known by its ids before, and its new rows are too.
            self.st.keyed[item.at] = patched.contains(&item.at).then_some(true);
        }
        // A call that changed nothing has no event: the log holds what changed. What still needs an event is anything
        // done once: a job of the clock, a call through a gate, and a call that handed out an identity.
        if rewritten.is_empty()
            && schedule.is_empty()
            && forgets.is_empty()
            && matches!(declassify, Value::None)
            && gate_key.is_empty()
            && self.next_id == ids_from
            && !self.is_clock(caller)
        {
            return Outcome::Done(result);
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
            writes: Value::Rec(Arc::new(Rec::sorted(logged))),
            schema: self.schema(),
            schedule: Value::List(schedule.clone().into()),
            gate_key,
            declassify,
            next: i64::from(self.next_id),
            call: String::new(),
        };
        self.st.log.push(event);
        if !forgets.is_empty() {
            // What this commit wrote is in the index before the marks of the people are looked up in it.
            self.reindex_live(&rewritten);
            self.apply_forgets(&forgets);
        }
        if forgets.is_empty() {
            let ops: List = schedule.into();
            let pending = std::mem::take(&mut self.st.pending);
            self.st.pending = apply_schedule(&ops, pending, Some(&owner));
        }
        // A commit that forgot has put its writes in the marks already, and cleared them since.
        self.note_event(Some(if forgets.is_empty() { &rewritten } else { &[] }));
        if let Some(state) = self.st.sessions.get_mut(as_) {
            state.cursor = self.st.seq;
        }
        Outcome::Done(result)
    }

    // A value sealed as the state keeps it: of a collection whose write says which rows it touched, those rows alone.
    fn seal_against(&self, before: &Value, value: Value, touched: Option<&Touched>, now: i64) -> Value {
        let prog = self.prog.clone();
        let mark = |record: &str, field: &str| -> Mark {
            let Some(decl) = prog.record(record) else { return Mark::NoRecord };
            match decl.fields.iter().find(|item| item.name == field) {
                Some(item) => match &item.personal {
                    #[allow(clippy::cast_possible_truncation)]
                    Some(subject) => {
                        Mark::Personal { subject: subject.clone(), keep: item.keep.map(|keep| keep as i64) }
                    }
                    None => Mark::Plain,
                },
                None => Mark::Plain,
            }
        };
        match (before, &value, touched) {
            (Value::List(_), Value::List(rows), Some(Touched::Rows(slots))) => {
                let mut rows = rows.clone();
                for slot in slots {
                    let Some(row) = rows.row(*slot) else { continue };
                    let sealed = seal_value(row.clone(), &mark, Some(now));
                    rows = rows.set(*slot, sealed);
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

    // The version of each record, in the order of their names, as an event says the schema it was written in.
    pub(crate) fn schema(&self) -> Vec<(String, i64)> {
        let mut schema: Vec<(String, i64)> =
            self.prog.version.iter().map(|(name, version)| (name.clone(), *version)).collect();
        schema.sort_by(|a, b| skelpy_core::text::order(&a.0, &b.0));
        schema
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
        let Some(event) = self.st.log.last().cloned() else { return };
        let found = foreign_deliveries(std::slice::from_ref(&event), &[]);
        self.deliveries.extend(found);
        if let Some(rewritten) = rewritten {
            self.note_closed(rewritten);
        }
        self.note_release(&event);
        let outbox = std::mem::take(&mut self.st.outbox);
        self.st.outbox =
            fold_crossings(std::slice::from_ref(&event), outbox, &mut self.done_cross, &mut self.cross_hash, true);
        if event.gate_key.starts_with(CROSS) {
            self.gate_keys.insert(event.gate_key.clone());
        }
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
        let caller = match caller_id {
            Some(id) => id,
            None => self.session(as_, None),
        };
        let mut frame = self.frame_of(at, &args);
        if !self.allowed(at, &frame, &caller)? {
            return Err(Thrown::halt("forbidden"));
        }
        let c = self.c.clone();
        let code = &c.effects[at];
        let params: Vec<&str> = code.params.iter().map(|param| &*param.name).collect();
        let needs = queue::resolve_needs(&code.needs, &params, &args, &caller);
        let sent: Vec<Value> =
            args.iter().zip(&code.params).filter(|(_, param)| !param.secret).map(|(arg, _)| arg.clone()).collect();
        let arg_bytes = codec::encode(&Value::List(sent.into())).map_or(usize::MAX, |bytes| bytes.len());
        self.depth += 1;
        let saved_result = std::mem::take(&mut self.turn.result);
        let held = match queue::acquire(&mut self.slots, &needs, 64, self.depth, self.st.time, &self.forced_full) {
            Taken::Held(held) => held,
            Taken::Wait | Taken::Busy => {
                self.turn.result = saved_result;
                self.depth -= 1;
                return Err(Thrown::halt("busy"));
            }
        };
        let ran = if self.charge(&caller, arg_bytes) {
            self.run_stmts(&code.body, &mut frame, as_, &caller, Mode::Effect)
                .map(|()| std::mem::take(&mut self.turn.result))
        } else {
            Err(Thrown::halt("quota"))
        };
        self.turn.result = saved_result;
        self.depth -= 1;
        queue::release(&mut self.slots, &held);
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
        if !self.clocked {
            return;
        }
        let now = queue::wall();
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
