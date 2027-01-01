//! The statements of an effect and the lines of a test, run in order on a frame of their names (docs/reference.md,
//! "What a line may do"): what they write goes to the call's draft, what they send to its schedule, and a line of a test that
//! does not hold stops the test with what it expected.

use super::compile::{After, By, Cond, Invoke, Looked, Replied, Shape, Sk, St, Wait, Write};
use super::node::Routed;
use super::scope::{Mode, text_sent};
use super::tenant::Given;
use super::test::{AtOnce, Called, Items, Named, Posed, Ready, was_done};
use super::{Tell, Thrown, Touched, World};
use crate::outside::stand_in::Reply;
use skelpy_core::bounds::GIVEN_BYTES_MOST;
use skelpy_core::log::event::{crossing_text, record};
use skelpy_core::value::list::{List, same_row};
use skelpy_core::value::personal::{Mark, day_after, note_filed, seal_value};
use skelpy_core::value::time::Zoned;
use skelpy_core::value::{Personal, Rec, Value, codec};
use std::sync::Arc;

// A value a call gives back, or gives an effect, a message, or a window, when it is one any of them could read.
fn given(value: Value) -> Result<Value, Thrown> {
    match codec::size_within(&value, GIVEN_BYTES_MOST) {
        Some(_) => Ok(value),
        None => Err(too_large()),
    }
}

fn too_large() -> Thrown {
    Thrown::Halt {
        failure: "unavailable".into(),
        detail: Some(format!("a value it gives is above {GIVEN_BYTES_MOST} bytes")),
    }
}

impl World {
    /// The statements of a body, each after the one before. `session` is the window the call was made as, `test` for
    /// a test's own lines.
    pub(crate) fn run_stmts(
        &mut self,
        body: &[St],
        frame: &mut Vec<Value>,
        session: &str,
        caller: &Value,
        mode: Mode,
    ) -> Result<(), Thrown> {
        for stmt in body {
            self.run_stmt(stmt, frame, session, caller, mode)?;
            if mode == Mode::Test {
                self.holds_after(stmt)?;
            }
        }
        Ok(())
    }

    /// The statements of an effect, to their end or to a `?` or a `return` that ends them with what the effect gives
    /// back.
    pub(crate) fn run_effect(
        &mut self,
        body: &[St],
        frame: &mut Vec<Value>,
        session: &str,
        caller: &Value,
    ) -> Result<(), Thrown> {
        match self.run_stmts(body, frame, session, caller, Mode::Effect) {
            Err(Thrown::Gave(value)) => {
                self.turn.result = given(value)?;
                Ok(())
            }
            ran => ran,
        }
    }

    /// A statement. One of a test runs after a call that was not done only when it says so, and one that stops says
    /// where.
    pub(crate) fn run_stmt(
        &mut self,
        stmt: &St,
        frame: &mut Vec<Value>,
        session: &str,
        caller: &Value,
        mode: Mode,
    ) -> Result<(), Thrown> {
        if mode == Mode::Test {
            self.may_run(stmt)?;
        }
        if mode == Mode::Effect {
            self.begins_line(stmt)?;
        }
        self.do_stmt(stmt, frame, session, caller, mode).map_err(|thrown| {
            if mode == Mode::Test {
                return self.stops_test(stmt, frame, caller, thrown);
            }
            // A run that passed over an ask with no answer yet gives nothing of its own: wherever it stops, the call
            // is run again with the answers.
            if mode == Mode::Effect && self.outside.asking.awaited > 0 {
                return Thrown::Wait;
            }
            if matches!(thrown, Thrown::Halt { .. } | Thrown::Error(_)) {
                // The place the server's log says is the innermost statement's, which ends first.
                self.turn.stopped_at.get_or_insert_with(|| stmt.span.clone());
            }
            if !matches!(thrown, Thrown::Gave(_) | Thrown::Wait) {
                self.test.stopped_at.get_or_insert_with(|| stmt.span.clone());
            }
            thrown
        })
    }

    // A line of an effect begins. While an ask the run met has no answer, a line that names or chooses goes on, for
    // what else the call asks; one that writes, sends, calls, or tells its window waits for the answers.
    fn begins_line(&mut self, stmt: &St) -> Result<(), Thrown> {
        let asking = &mut self.outside.asking;
        asking.before_line = asking.awaited;
        let goes_on =
            matches!(stmt.kind, Sk::Let { .. } | Sk::If { .. } | Sk::For { .. } | Sk::Result(_) | Sk::Return(_));
        if asking.awaited > 0 && !goes_on {
            return Err(Thrown::Wait);
        }
        Ok(())
    }

    // What stops a line of a test, with where.
    fn stops_test(&mut self, stmt: &St, frame: &[Value], caller: &Value, thrown: Thrown) -> Thrown {
        match thrown {
            Thrown::Gave(_) => self.held_nothing(stmt, frame, caller),
            Thrown::Halt { .. } | Thrown::Error(_) => {
                Thrown::stopped(&stmt.span, thrown.said().to_string(), Vec::new())
            }
            thrown => thrown,
        }
    }

    // Why a test stops at a `?`: what it asks that holds nothing to go on with.
    fn held_nothing(&mut self, stmt: &St, frame: &[Value], caller: &Value) -> Thrown {
        let found = stmt.asked.iter().find_map(|Looked { ex, shown }| {
            let value = self.eval(ex, frame, Mode::Test, caller).ok()?;
            matches!(value, Value::None | Value::Err(_)).then(|| format!("{shown} is {}", self.shown(&value)))
        });
        let found = found.unwrap_or_else(|| "a value is missing".into());
        Thrown::stopped(&stmt.span, format!("{found}, and a ? goes on with what it holds"), Vec::new())
    }

    #[allow(clippy::too_many_lines)]
    fn do_stmt(
        &mut self,
        stmt: &St,
        frame: &mut Vec<Value>,
        session: &str,
        caller: &Value,
        mode: Mode,
    ) -> Result<(), Thrown> {
        match &stmt.kind {
            Sk::Session { name, slot } => {
                let id = self.session(name, None);
                frame[usize::from(*slot)] = id;
            }
            Sk::Database { name, sql } => {
                // The connection reaches it from now, and it is removed with the world that made it.
                let file = crate::outside::sqlite::Sqlite::for_test(sql).map_err(Thrown::Error)?;
                self.outside.databases().links.insert(name.clone(), crate::outside::Link::Sqlite(file));
            }
            Sk::Hold { secret, value } => {
                if let Value::Text(text) = self.eval(value, frame, mode, caller)? {
                    self.outside.stand_ins().hold(secret, &text);
                }
            }
            Sk::Answers { system, method, args, reply } => {
                let said = |world: &mut World, ex, itself: bool| {
                    let value = world.eval(ex, frame, mode, caller)?;
                    text_sent(system, &value, itself).map_err(Thrown::Error)
                };
                let mut with = Vec::new();
                for (at, arg) in args.iter().enumerate() {
                    let Some(arg) = arg else {
                        with.push(None);
                        continue;
                    };
                    with.push(Some(said(self, arg, at == 0)?));
                }
                let reply = match reply {
                    Replied::Value(value) => Reply::Text(said(self, value, true)?),
                    Replied::Status(status) => Reply::Status(*status),
                    Replied::Nothing => Reply::Nothing,
                };
                self.outside.stand_ins().say(system, method, with, reply);
            }
            Sk::Close(name) => self.close(name),
            Sk::Let { slot, value } => {
                // What is made from an answer still to come is still to come itself, and is not worked out; but a `?`
                // of it may end the effect there, so what comes after waits.
                let held = if self.reads_awaited(value, mode) {
                    if self.c.code.ends_early(value.func) {
                        return Err(Thrown::Wait);
                    }
                    Err(Thrown::Wait)
                } else {
                    self.eval(value, frame, mode, caller)
                };
                let asking = &mut self.outside.asking;
                asking.names.retain(|name| name != slot);
                match held {
                    // What it asks is on its way: the lines after it that do not read it run, for what else they ask
                    // (docs/design/outside.md, "Asks that go together").
                    Err(Thrown::Wait) if mode == Mode::Effect => asking.names.push(*slot),
                    held => frame[usize::from(*slot)] = held?,
                }
            }
            Sk::LetCall { .. } | Sk::Call(_) => {
                let call = self.given_call(stmt, frame, session, caller, mode)?;
                self.test.called.clear();
                self.make_call(call, frame, mode)?;
            }
            // Each is given what is so before the first is made, which a simulation makes in any order.
            Sk::AtOnce(lines) => {
                let calls = self.calls_at_once(lines, frame)?;
                let ready = calls.iter().map(|call| Ok((call.line, self.ready_at_once(call, frame)?)));
                let ready = ready.collect::<Result<Vec<(&St, Ready)>, Thrown>>()?;
                self.begin_calls(true);
                for (line, call) in ready {
                    self.make_line(call, frame)?;
                    self.holds_after(line)?;
                }
                self.end_calls();
            }
            Sk::QueueFull { .. } | Sk::GateCall { .. } => {
                let (body, posed) = self.posed_by(stmt);
                let outer = std::mem::replace(&mut self.test.posed, posed);
                let ran = self.run_stmts(body, frame, session, caller, mode);
                self.test.posed = outer;
                ran?;
            }
            Sk::Assign { name, slot, value, shared } => {
                let value = self.eval(value, frame, mode, caller)?;
                // `=` changes what the window of the caller keeps. In a test, it sets what the state starts from.
                if session != "test" {
                    let args = vec![value.clone()];
                    self.tell(Tell {
                        op: "set".into(),
                        arg: name.to_string(),
                        args,
                        who: session.into(),
                        tenant: None,
                    });
                } else if let Some(at) = shared {
                    // In a test, `stock = 5` before its first call: the state the test starts from, on a cluster
                    // on the node that holds it.
                    self.place_start(*at, value.clone());
                }
                if let Some(slot) = slot {
                    frame[usize::from(*slot)] = value;
                }
            }
            Sk::Forget(subject) => {
                let subject = self.eval(subject, frame, mode, caller)?;
                self.turn.forgets.push(subject);
            }
            Sk::Write(write) => self.write(write, frame, caller, mode)?,
            Sk::Reject(text) => {
                let said = self.eval(text, frame, mode, caller)?;
                let text = match said {
                    Value::Text(text) => text.to_string(),
                    _ => String::new(),
                };
                return Err(Thrown::Reject(text));
            }
            Sk::Return(value) => {
                let value = value.as_ref().map(|value| self.eval(value, frame, mode, caller)).transpose()?;
                return Err(Thrown::Gave(value.unwrap_or(Value::None)));
            }
            Sk::Measure(lines) => self.run_stmts(lines, frame, session, caller, mode)?,
            // The last line of what a bench measures: worked out, and let go.
            Sk::Result(value) if mode == Mode::Test => {
                self.eval(value, frame, mode, caller)?;
            }
            Sk::Result(value) => {
                let value = self.eval(value, frame, mode, caller)?;
                self.turn.result = given(value)?;
            }
            Sk::After(after) => self.after(after, frame, caller, mode)?,
            Sk::Stop { name, args } => {
                let args = self.eval_all(args, frame, mode, caller)?;
                let args = self.filed(name, args, self.st.now());
                self.turn.schedule.push(record(vec![
                    ("op", Value::text("stop")),
                    ("name", Value::text(&**name)),
                    ("args", Value::List(args.into())),
                ]));
            }
            Sk::Drop { root, key } => {
                let Some(key) = key else { return Ok(()) };
                let key = self.eval(key, frame, mode, caller)?;
                let mut next = self.st.whole(*root).items().clone();
                let mut slots = Vec::new();
                // Every row that answers to the key goes, as two rows of one key are one row to a key; in a domain, of
                // its own rows only.
                while let Some(slot) = next.find_to_write(&key) {
                    if !self.of_domain(*root, next.row(slot)) {
                        break;
                    }
                    slots.push(slot);
                    next = next.remove(slot);
                }
                self.written(*root, Value::List(next), Touched::Rows(slots));
            }
            Sk::At { wait, body } => {
                let ms = self.moves_by(wait, frame)?;
                self.advance(ms)?;
                self.run_stmts(body, frame, session, caller, mode)?;
            }
            Sk::Expect { value, shown, looked, sides } => {
                let why = match self.eval(value, frame, Mode::Expect, caller) {
                    Ok(held) if held.is_truthy() => {
                        self.test.unsent.clear();
                        return Ok(());
                    }
                    Ok(_) => format!("expected {shown}"),
                    // One that stopped says what it met: a row that is not there, a division by zero.
                    Err(Thrown::Error(met)) => format!("expected {shown}: {met}"),
                    Err(err) => return Err(err),
                };
                let mut found = self.look(looked, frame, Mode::Expect, caller);
                if let Some((a, b)) = sides.as_deref() {
                    found.extend(self.come_apart(a, b, frame, caller));
                }
                found.append(&mut self.test.unsent);
                return Err(Thrown::stopped(&stmt.span, why, found));
            }
            Sk::ExpectEnd(ends) => {
                let ways = self.ways_of(ends, frame)?;
                self.ended_so(&stmt.span, &ways)?;
            }
            Sk::Tell { op, arg, args, in_ } => {
                let told = self.eval_all(args, frame, mode, caller)?;
                let tenant = match in_ {
                    Some(place) => Some(self.eval(place, frame, mode, caller)?),
                    None => None,
                };
                // Whether the person may open the screen of a `go` is asked once the call commits, of what it wrote.
                self.tell(Tell { op: op.clone(), arg: arg.clone(), args: told, who: session.into(), tenant });
            }
            Sk::For { item, name, list, limit, shown, body } => {
                let list = self.eval(list, frame, mode, caller)?;
                let items = list.reveal().items().clone();
                if i64::try_from(items.len()).unwrap_or(i64::MAX) > *limit {
                    return Err(Thrown::Halt {
                        failure: "unavailable".into(),
                        detail: Some(format!(
                            "for {name} in {shown} has {} items, above its limit {limit}",
                            items.len()
                        )),
                    });
                }
                for value in items.iter() {
                    frame[usize::from(*item)] = value.clone();
                    self.run_stmts(body, frame, session, caller, mode)?;
                }
            }
            Sk::Each { item, name, list, body } => {
                for value in self.items(list, frame)?.iter() {
                    frame[usize::from(*item)] = value.clone();
                    let ran = self.run_stmts(body, frame, session, caller, mode).and_then(|()| self.all_said());
                    ran.map_err(|thrown| self.in_a_turn(thrown, name, value))?;
                }
            }
            Sk::If { cond, then, els } => {
                let body = self.branch(cond, then, els, frame, caller, mode)?;
                self.run_stmts(body, frame, session, caller, mode)?;
            }
        }
        Ok(())
    }

    // What a `for` of a test goes over, all of it.
    fn items(&mut self, list: &super::compile::Ex, frame: &[Value]) -> Result<List, Thrown> {
        Ok(self.eval(list, frame, Mode::Test, &Value::None)?.reveal().items().clone())
    }

    /// What the `for` of a line of a test goes over.
    pub(crate) fn items_of(&mut self, stmt: &St, frame: &[Value]) -> Result<List, Thrown> {
        let Sk::Each { list, .. } = &stmt.kind else { return Ok(List::new()) };
        let items = self.items(list, frame);
        items.map_err(|thrown| self.stops_test(stmt, frame, &Value::None, thrown))
    }

    /// How far a line of a test, `at 5.min { ... }` or `at (visit.start) { ... }`, moves the clock on.
    pub(crate) fn moved_by(&mut self, stmt: &St, frame: &[Value]) -> Result<i64, Thrown> {
        let Sk::At { wait, .. } = &stmt.kind else { return Ok(0) };
        let ms = self.moves_by(wait, frame);
        ms.map_err(|thrown| self.stops_test(stmt, frame, &Value::None, thrown))
    }

    fn moves_by(&mut self, wait: &Wait, frame: &[Value]) -> Result<i64, Thrown> {
        let now = self.st.now();
        let wait = match wait {
            Wait::Ms(ms) => return Ok(*ms),
            Wait::Worked(wait) => self.eval(wait, frame, Mode::Test, &Value::None)?,
        };
        let (ms, back) = match &wait {
            Value::Time(at) | Value::Zoned(Zoned { at, .. }) => {
                (at.checked_sub(now), format!("is before {}", self.shown(&Value::Time(now))))
            }
            Value::Duration(ms) => (Some(*ms), "goes back".to_string()),
            _ => (None, "is no time".to_string()),
        };
        match ms.filter(|ms| *ms >= 0 && now.checked_add(*ms).is_some()) {
            Some(ms) => Ok(ms),
            None => Err(Thrown::Error(format!("the clock of a test only goes on, and {} {back}", self.shown(&wait)))),
        }
    }

    /// The calls that the lines of `at once` make, one for each item of a `for` among them.
    pub(crate) fn calls_at_once<'a>(
        &mut self,
        lines: &'a [St],
        frame: &mut Vec<Value>,
    ) -> Result<Vec<AtOnce<'a>>, Thrown> {
        let mut calls = Vec::new();
        self.calls_for(lines, frame, &Vec::new(), &mut calls)?;
        Ok(calls)
    }

    // Those of some of the lines, in a turn of each `for` around them, whose lines may work out a value before a call.
    fn calls_for<'a>(
        &mut self,
        lines: &'a [St],
        frame: &mut Vec<Value>,
        items: &Items,
        calls: &mut Vec<AtOnce<'a>>,
    ) -> Result<(), Thrown> {
        for line in lines {
            match &line.kind {
                Sk::Each { item, name, body, .. } => {
                    for value in self.items_of(line, frame)?.iter() {
                        let (mut frame, mut items) = (frame.clone(), items.clone());
                        frame[usize::from(*item)] = value.clone();
                        items.push((name.clone(), value.clone()));
                        let made = self.calls_for(body, &mut frame, &items, calls);
                        made.map_err(|thrown| self.in_a_turn(thrown, name, value))?;
                    }
                }
                Sk::Let { .. } => self.run_stmt(line, frame, "test", &Value::None, Mode::Test)?,
                _ => {
                    let frame = (!items.is_empty()).then(|| frame.clone());
                    calls.push(AtOnce { line, frame, items: items.clone() });
                }
            }
        }
        Ok(())
    }

    /// One of the calls of `at once`, with what it is given, in the frame of the test when it is of no `for`.
    pub(crate) fn ready_at_once(&mut self, call: &AtOnce<'_>, frame: &[Value]) -> Result<Ready, Thrown> {
        match self.ready_line(call.line, call.frame.as_deref().unwrap_or(frame)) {
            Ok(ready) => Ok(Ready { items: call.items.clone(), ..ready }),
            Err(thrown) => {
                Err(call.items.iter().rev().fold(thrown, |thrown, (name, item)| self.in_a_turn(thrown, name, item)))
            }
        }
    }

    /// The lines of an `if` of a test that run.
    pub(crate) fn branch_of<'a>(&mut self, stmt: &'a St, frame: &mut [Value]) -> Result<&'a [St], Thrown> {
        let Sk::If { cond, then, els } = &stmt.kind else { return Ok(&[]) };
        let ran = self.branch(cond, then, els, frame, &Value::None, Mode::Test);
        ran.map_err(|thrown| self.stops_test(stmt, frame, &Value::None, thrown))
    }

    // The lines of an `if` that run, with what its condition binds.
    fn branch<'a>(
        &mut self,
        cond: &Cond,
        then: &'a [St],
        els: &'a [St],
        frame: &mut [Value],
        caller: &Value,
        mode: Mode,
    ) -> Result<&'a [St], Thrown> {
        let mut binds = Vec::new();
        if !self.eval_bound(&cond.ex, frame, mode, caller, &mut binds)?.is_truthy() {
            return Ok(els);
        }
        for (slot, value) in cond.binds.iter().zip(binds) {
            frame[usize::from(*slot)] = value;
        }
        Ok(then)
    }

    /// The lines of a block of a test, `queue stock full { ... }` or `gate stripe key "evt_1" { ... }`, and what it says
    /// of them beside what the blocks around it do.
    pub(crate) fn posed_by<'a>(&self, stmt: &'a St) -> (&'a [St], Posed) {
        let mut posed = self.test.posed.clone();
        let body: &[St] = match &stmt.kind {
            Sk::QueueFull { name, body } => {
                posed.full.insert(name.clone());
                body
            }
            Sk::GateCall { name, key, body } => {
                posed.gate = Some((name.clone(), format!("{name}\0{key}")));
                body
            }
            _ => &[],
        };
        (body, posed)
    }

    fn eval_all(
        &mut self,
        exs: &[super::compile::Ex],
        frame: &[Value],
        mode: Mode,
        caller: &Value,
    ) -> Result<Vec<Value>, Thrown> {
        exs.iter().map(|ex| self.eval(ex, frame, mode, caller).and_then(given)).collect()
    }

    /// The call of a line, as the window the line names, or the one before, or, in a test, of a gate's message, with what
    /// it is given.
    pub(crate) fn given_call(
        &mut self,
        stmt: &St,
        frame: &[Value],
        session: &str,
        caller: &Value,
        mode: Mode,
    ) -> Result<Ready, Thrown> {
        let (call, named): (&Invoke, Option<Named>) = match &stmt.kind {
            Sk::LetCall { slot, name, call } => (call, Some(Named { slot: *slot, name: name.clone() })),
            Sk::Call(call) => (call, None),
            // The block of a gate's message holds its call and nothing else.
            Sk::GateCall { body, .. } => {
                let posed = self.posed_by(stmt).1;
                let outer = std::mem::replace(&mut self.test.posed, posed);
                let ready = self.given_call(&body[0], frame, session, caller, mode);
                self.test.posed = outer;
                return ready;
            }
            _ => unreachable!("a line that makes no call, which the checker keeps out of `at once`"),
        };
        let gate = if mode == Mode::Test { self.test.posed.gate.clone() } else { None };
        let as_: Arc<str> = match (&call.as_, &gate) {
            (Some(By::Window(as_)), _) => {
                self.session(as_, None);
                as_.clone()
            }
            (Some(By::Person(slot)), _) => {
                let who = &frame[usize::from(*slot)];
                was_done(who)?;
                let as_ = self.window_named(who);
                self.session(&as_, Some(who.clone()));
                as_.into()
            }
            (None, Some((name, _))) => {
                self.session(name, Some(self.gate_caller(name)));
                name.clone()
            }
            (None, None) => self.window_opened_last().unwrap_or_else(|| session.into()),
        };
        let args = self.eval_all(&call.args, frame, mode, caller)?;
        let given = match &call.in_ {
            Some(place) => Given::In(self.eval(place, frame, mode, caller)?),
            None => Given::Not,
        };
        // In a test `as operator` is the operator, the same name the program reads in `allow`.
        let caller = match &call.as_ {
            Some(By::Window(as_)) if &**as_ == "operator" => Some(self.st.operator_id.clone()),
            Some(_) => None,
            None => gate.as_ref().map(|(name, _)| self.gate_caller(name)),
        };
        let (span, items) = (stmt.span.clone(), Items::new());
        Ok(Ready { span, effect: call.name.clone(), as_, args, caller, given, gate, named, items })
    }

    /// The call of a line of a test, or of the block of a gate's message, with what it is given.
    pub(crate) fn ready_line(&mut self, line: &St, frame: &[Value]) -> Result<Ready, Thrown> {
        let ready = self.given_call(line, frame, "test", &Value::None, Mode::Test);
        ready.map_err(|thrown| self.stops_test(line, frame, &Value::None, thrown))
    }

    /// The call of a line of a test, made.
    pub(crate) fn make_line(&mut self, call: Ready, frame: &mut [Value]) -> Result<(), Thrown> {
        let line = call.span.clone();
        self.make_call(call, frame, Mode::Test).map_err(|thrown| match thrown {
            Thrown::Halt { .. } | Thrown::Error(_) => Thrown::stopped(&line, thrown.said().to_string(), Vec::new()),
            thrown => thrown,
        })
    }

    /// The call of a line made, and what it gave, or none for one that failed, named by its line. In a test, how it ended
    /// is kept for the lines after it, and one that waits is answered later.
    pub(crate) fn make_call(&mut self, call: Ready, frame: &mut [Value], mode: Mode) -> Result<(), Thrown> {
        let Ready { span, effect, as_, args, caller, given, gate, named, items } = call;
        let outer = std::mem::replace(&mut self.given_tenant, given);
        let logged = self.logs.lines.len();
        self.test.stopped_at = None;
        // On a node of a cluster, a call of a domain another node holds is routed there.
        let outcome = match self.route_of(&effect, &as_, &args, caller.clone()) {
            Some(away) => {
                let gate = gate.map(|(gate, key)| (gate.to_string(), key));
                let line = self.test.line;
                let (effect, caller, tenant) = (effect.to_string(), away.caller, away.tenant);
                Ok(self.route(&away.node, Routed { effect, caller, args, tenant, gate, line }))
            }
            None if mode == Mode::Test => {
                let key = gate.map(|(_, key)| key);
                self.call_of_line(&effect, &as_, args, caller, key.as_deref())
            }
            None => self.call_in(&effect, &as_, args, caller),
        };
        self.given_tenant = outer;
        let outcome = outcome?;
        if mode != Mode::Test {
            if let Some(Named { slot, .. }) = named {
                frame[usize::from(slot)] = outcome.gave();
            }
            return Ok(());
        }
        let detail = self.logs.lines.split_off(logged.min(self.logs.lines.len()));
        let (effect, line) = (effect.to_string(), self.test.line);
        let at = self.test.stopped_at.take();
        let called = Called { span, effect, line, named, items, outcome, detail, at, said: false };
        called.names(frame);
        self.test.called.push(called);
        Ok(())
    }

    // A value written to a shared name: in the call's draft, with what it touched, or, outside a call, in the state.
    fn written(&mut self, at: usize, value: Value, touched: Touched) {
        let Some(writes) = &mut self.writes else {
            self.st.shared[at] = value;
            self.st.keyed[at] = None;
            return;
        };
        writes.push((at, value.clone()));
        let next = match (self.touched[at].take(), touched) {
            (Some(Touched::Rows(mut rows)), Touched::Rows(more)) => {
                rows.extend(more);
                Touched::Rows(rows)
            }
            (None, touched) => touched,
            _ => Touched::Whole,
        };
        self.touched[at] = Some(next);
        if let Some(draft) = &mut self.st.draft {
            draft[at] = Some(value);
        }
        // What a call in a domain reads of its rows is found again from what it wrote.
        self.st.in_domain[at] = std::cell::OnceCell::new();
    }

    // A value written whole over the one there, when what it gives it is one a call may give: of a list, a map, or a
    // set, the rows or the entries that are not those of the one there, which is then of any size, and is not read.
    fn given_over(&self, at: usize, value: Value) -> Result<Value, Thrown> {
        match codec::size_apart(&value, self.st.read(at), GIVEN_BYTES_MOST) {
            Some(_) => Ok(value),
            None => Err(too_large()),
        }
    }

    fn write(&mut self, write: &Write, frame: &[Value], caller: &Value, mode: Mode) -> Result<(), Thrown> {
        let value = self.eval(&write.value, frame, mode, caller)?.reveal().clone();
        let root = write.root;
        let name = self.c.shared[root].clone();
        // Its size is asked before anything reads it whole.
        let value = if matches!(write.shape, Shape::Whole) { self.given_over(root, value)? } else { given(value)? };
        match &write.shape {
            Shape::RowField { key, field } => {
                let key = self.eval(key, frame, mode, caller)?;
                let rows = self.st.whole(root).items().clone();
                // A field is written on a row that is there, in a domain one of its own. A row is made whole, with
                // `rows[id] <- Record { ... }`.
                let Some(slot) = rows.find_to_write(&key).filter(|slot| self.of_domain(root, rows.row(*slot))) else {
                    return Err(Thrown::Halt {
                        failure: "unavailable".into(),
                        detail: Some(format!("{name} has no row at that key, so its {field} is not written")),
                    });
                };
                let row = rows.row(slot).cloned().unwrap_or_default();
                self.note_filed_field(&row, field, &value);
                let next_row = keep_type(&row, set_field(&row, field, value));
                self.own_row(root, &next_row)?;
                self.written(root, Value::List(rows.set(slot, next_row)), Touched::Rows(vec![slot]));
            }
            Shape::Row { key } => {
                let key = self.eval(key, frame, mode, caller)?;
                self.note_filed(&value);
                // A row is found by its id, so the row written at a key has that key.
                if matches!(value, Value::Rec(_)) && value.field("id").is_some() && !same_row(&value, &key) {
                    return Err(Thrown::halt("unavailable"));
                }
                // In a domain, the row is its own, and over a row of that key only when that one is too.
                self.own_row(root, &value)?;
                let rows = self.st.whole(root).items().clone();
                let (next, slot) = if let Some(slot) = rows.find_to_write(&key) {
                    if !self.of_domain(root, rows.row(slot)) {
                        return Err(self.not_own(root, "has a row of that Id in another domain"));
                    }
                    (rows.set(slot, value), slot)
                } else {
                    let next = rows.push(value);
                    let slot = next.slot_at(next.len() - 1).expect("the row just put in");
                    (next, slot)
                };
                self.written(root, Value::List(next), Touched::Rows(vec![slot]));
            }
            Shape::Whole => {
                if !value.is_table() {
                    self.note_filed(&value);
                }
                // In a domain, its rows are written whole, and put back among the others'.
                if let Some((merged, slots)) = self.whole_in_domain(root, &value)? {
                    self.written(root, merged, Touched::Rows(slots));
                    return Ok(());
                }
                self.written(root, value, Touched::Whole);
            }
            Shape::Field { field } => {
                let current = self.st.read(root).clone();
                if !matches!(current, Value::Rec(_)) {
                    return Err(Thrown::halt("unavailable"));
                }
                self.note_filed_field(&current, field, &value);
                let next = keep_type(&current, set_field(&current, field, value));
                self.written(root, next, Touched::Whole);
            }
            Shape::Other(path) => return Err(Thrown::Error(format!("cannot write {path}"))),
        }
        Ok(())
    }

    // Whose values a write or a message puts in a field of a person's, for what the log keeps of the call.
    pub(crate) fn note_filed(&mut self, value: &Value) {
        if self.c.personal {
            let World { c, turn, st, .. } = self;
            note_filed(value, &|record| c.marks(record), st.now(), &mut turn.filed);
        }
    }

    // The same, of a value written into one field of a row.
    fn note_filed_field(&mut self, row: &Value, field: &str, value: &Value) {
        if !self.c.personal {
            return;
        }
        if let Value::Rec(rec) = row
            && let Some((record, _)) = rec.ty()
            && let Some((_, Mark { subject, keep })) =
                self.c.marks(record).and_then(|theirs| theirs.iter().find(|(name, _)| name == field))
        {
            let whose = rec.get(subject).map_or(Value::None, |whose| whose.reveal().clone());
            let now = self.st.now();
            self.turn.filed.add(&whose, keep.map(|keep| day_after(now, keep)));
        }
        self.note_filed(value);
    }

    // When a message is due. One due before now, as the day before an appointment made for today, is due now.
    fn due(&mut self, wait: &Wait, frame: &[Value], mode: Mode, caller: &Value) -> Result<i64, Thrown> {
        let now = self.st.now();
        let wait = match wait {
            Wait::Ms(ms) => return Ok(now + ms),
            Wait::Worked(wait) => self.eval(wait, frame, mode, caller)?,
        };
        match wait {
            Value::Time(at) | Value::Zoned(Zoned { at, .. }) => Ok(at.max(now)),
            Value::Duration(ms) => now.checked_add(ms.max(0)).ok_or_else(|| Thrown::Halt {
                failure: "unavailable".into(),
                detail: Some("a message is due at a time a Time does not hold".into()),
            }),
            _ => Err(Thrown::Halt {
                failure: "unavailable".into(),
                detail: Some("a message waits a Duration, or until a Time, and was given neither".into()),
            }),
        }
    }

    fn after(&mut self, after: &After, frame: &[Value], caller: &Value, mode: Mode) -> Result<(), Thrown> {
        let at = self.due(&after.wait, frame, mode, caller)?;
        let given = self.eval_all(&after.args, frame, mode, caller)?;
        let mut args = self.filed(&after.name, given, at);
        let mut name = after.name.to_string();
        let mut hashed = args.clone();
        let mut target: Option<(String, Value)> = None;
        if let Some((conn, slot)) = &after.exec {
            // A write to a database goes by the connection's own name, and its statement is part of what the key holds.
            let held = match slot {
                Some(slot) => frame[usize::from(*slot)].clone(),
                None => self
                    .st
                    .secrets
                    .iter()
                    .find(|(secret, _)| **secret == **conn)
                    .map_or(Value::None, |(_, s)| s.clone()),
            };
            let db = match &held {
                Value::Tag(tag) if tag.starts_with("secret:") => tag["secret:".len()..].to_string(),
                _ => {
                    return Err(Thrown::Halt {
                        failure: "unavailable".into(),
                        detail: Some(format!("{conn} is not a connection")),
                    });
                }
            };
            let sql = match args.first() {
                Some(sql @ Value::Text(_)) => sql.clone(),
                _ => {
                    return Err(Thrown::Halt {
                        failure: "unavailable".into(),
                        detail: Some("a write names its statement".into()),
                    });
                }
            };
            name = format!("{db}.exec");
            args.remove(0);
            hashed = std::iter::once(sql.clone()).chain(args.iter().cloned()).collect();
            target = Some((db, sql));
        }
        let mut op: Vec<(&str, Value)> = vec![
            ("op", Value::text("after")),
            ("name", Value::text(name.as_str())),
            ("args", Value::List(args.into())),
            ("at", Value::Int(at)),
        ];
        // The organisation the message runs in, when the effect that sends it says it.
        if let Some(place) = &after.in_ {
            op.push(("tenant", self.eval(place, frame, mode, caller)?));
        }
        if let Some((db, sql)) = target {
            op.push(("db", Value::text(db)));
            op.push(("sql", sql));
        }
        if let Some(key) = &after.key {
            let key = self.eval(key, frame, mode, caller)?;
            let Some(key) = crossing_text(&key) else { return Err(Thrown::halt("unavailable")) };
            // The key is scoped to the effect it calls, so one value may name two intentions.
            op.push(("key", Value::text(format!("{name}|{key}"))));
            op.push(("hash", Value::text(self.hash_args(&hashed))));
            if let Some(then) = &after.then {
                let given = self.eval_all(&then.args, frame, mode, caller)?;
                let args = self.filed(&then.name, given, at);
                op.push(("then", Value::text(&*then.name)));
                op.push(("thenArgs", Value::List(args.into())));
            }
            op.push(("from", Value::text(self.origin.as_str())));
            if let Some(undo) = &after.undo {
                let given = self.eval_all(&undo.args, frame, mode, caller)?;
                let args = self.filed(&undo.name, given, at);
                op.push(("undo", Value::text(&*undo.name)));
                op.push(("undoArgs", Value::List(args.into())));
            } else {
                op.push(("settles", Value::Bool(true)));
            }
        }
        self.turn.schedule.push(record(op));
        Ok(())
    }

    // A message holds its arguments until it runs, in the log and in the outbox. One that the effect it calls files as
    // personal is marked with its person there, and so is what a record it carries holds of a person's, so `forget` finds
    // it before it is delivered. What the effect keeps for a time the log keeps no longer than if it were written when
    // the message is `due`.
    pub(crate) fn filed(&mut self, name: &str, args: Vec<Value>, due: i64) -> Vec<Value> {
        if !self.c.personal {
            return args;
        }
        let args: Vec<Value> = args
            .into_iter()
            .map(|arg| {
                self.note_filed(&arg);
                let c = &self.c;
                seal_value(arg, &|record| c.marks(record), Some(self.st.now()))
            })
            .collect();
        let c = self.c.clone();
        let Some(&at) = c.effect_at.get(name) else { return args };
        let params: Vec<&super::compile::ParamOf> = c.effects[at].params.iter().filter(|p| !p.secret).collect();
        if !params.iter().any(|param| param.personal.as_deref().is_some_and(|whose| whose != "caller")) {
            return args;
        }
        let until = c.effects[at].keep.map(|keep| day_after(due, keep));
        args.iter()
            .enumerate()
            .map(|(place, arg)| {
                let Some(whose) =
                    params.get(place).and_then(|param| param.personal.as_deref()).filter(|w| *w != "caller")
                else {
                    return arg.clone();
                };
                let subject = params
                    .iter()
                    .position(|other| *other.name == *whose)
                    .and_then(|at| args.get(at))
                    .map_or(Value::None, |subject| subject.reveal().clone());
                self.turn.filed.add(&subject, until);
                Value::Personal(Arc::new(Personal { subject, value: arg.reveal().clone(), until, readers: Vec::new() }))
            })
            .collect()
    }
}

/// A record with a field set: its fields by their names, the field put in or replaced.
fn set_field(value: &Value, name: &str, next: Value) -> Value {
    let mut fields: Vec<(Arc<str>, Value)> = Vec::new();
    if let Value::Rec(rec) = value {
        for (key, held) in rec.iter() {
            match fields.iter_mut().find(|(seen, _)| seen == key) {
                Some(slot) => slot.1 = held.clone(),
                None => fields.push((key.clone(), held.clone())),
            }
        }
    }
    match fields.iter_mut().find(|(seen, _)| **seen == *name) {
        Some(slot) => slot.1 = next,
        None => fields.push((name.into(), next)),
    }
    Value::Rec(Rec::sorted(fields))
}

/// A row changed keeps the record it was, and its version.
fn keep_type(row: &Value, next: Value) -> Value {
    match (row, next) {
        (Value::Rec(row), Value::Rec(next)) => Value::Rec(next.with_type(row.ty())),
        (_, next) => next,
    }
}
