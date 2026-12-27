//! `skelpy test --simulate` (docs/spec/seed.md): each test of a program run many times, each time with what a server
//! meets between the lines of a test, chosen by a seed: messages delayed and delivered in another order, a message
//! delivered twice, the clock moving on, and the server stopping and starting again from its log between two commits.
//! After each step every invariant of the program must hold; before each `expect`, the messages that can be delivered
//! are, so a test checks what the program ends in and not the order it got there. A seed that breaks a rule is said
//! with the steps that led there, and the same seed replays them.

use super::awaited::Awaited;
use super::compile::{By, End, Sk, St};
use super::network::SimNetwork;
use super::scope::Mode;
use super::test::{AtOnce, Posed, Ready, Stopped, Tests, first_of};
use super::tried::{Chosen, Narrow};
use super::{Ids, Thrown, World};
use crate::cluster::Placed;
use skelpy_core::errors::Span;
use skelpy_core::log::event::Crossing;
use skelpy_core::value::{Value, codec};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

/// So many deliveries at most before an expect, for a program whose messages never end.
const SETTLE: usize = 10_000;

/// A test a seed breaks: why, and the steps that led there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Broken {
    /// The seed.
    pub seed: u32,
    /// Why it broke, and where.
    pub stopped: Stopped,
    /// The steps, in order.
    pub trace: Vec<String>,
}

/// What the runs of a test found: how many ran, and the seed that broke it, when one did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Simulated {
    /// The test.
    pub test: String,
    /// How many runs.
    pub runs: u32,
    /// The run that broke it.
    pub broken: Option<Broken>,
    /// When it held with few of the values that were chosen for it, how few.
    pub narrow: Option<Narrow>,
}

/// A generator of numbers from a seed, the same on every machine and in every build: the steps of a seed are the steps
/// of its replay. Its arithmetic is of 32 bits.
#[derive(Clone, Debug)]
pub struct Random(u32);

impl Random {
    /// The generator of a seed.
    #[must_use]
    pub fn new(seed: u32) -> Random {
        let state = seed.wrapping_mul(2_654_435_761);
        Random(if state == 0 { 1 } else { state })
    }

    /// The generator of the values of a test with a seed, which are apart from what a server meets with it.
    pub(super) fn of_values(seed: u32) -> Random {
        Random::new(seed ^ 0x85eb_ca6b)
    }

    // The next state, a number of 32 bits.
    fn state(&mut self) -> u32 {
        let mut state = self.0;
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        self.0 = state;
        state
    }

    /// The next number, at least 0 and below 1.
    pub fn roll(&mut self) -> f64 {
        f64::from(self.state()) / 4_294_967_296.0
    }

    // A whole number from 0 to `most`: of one number of the seed, or of the four that 128 bits take.
    pub(super) fn up_to(&mut self, most: u128) -> u128 {
        if let Ok(most) = u32::try_from(most) {
            return (u128::from(self.state()) * (u128::from(most) + 1)) >> 32;
        }
        let all = (0..4).fold(0, |all, _| all << 32 | u128::from(self.state()));
        most.checked_add(1).map_or(all, |count| all % count)
    }

    // A whole number at least 0 and below `n`.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    pub(crate) fn below(&mut self, n: usize) -> usize {
        (self.roll() * n as f64).floor() as usize
    }

    /// These in another order, each as likely.
    pub(super) fn shuffle<T>(&mut self, all: &mut [T]) {
        for last in (1..all.len()).rev() {
            all.swap(last, self.below(last + 1));
        }
    }
}

/// What a simulation runs the lines of a test on: a server, or the nodes of a cluster.
trait Place {
    /// Where the window of a line's call is.
    type At: Clone;

    /// So many things are met between two lines, or fewer.
    const MEETS: usize;

    fn roll(&mut self) -> &mut Random;

    /// A line begins: after a call that was not done only when it says so.
    fn begin(&mut self, stmt: &St) -> Result<(), Thrown>;

    /// One thing is met, chosen by the seed.
    fn meet(&mut self) -> Result<(), Thrown>;

    /// Whether a call that ended holds its queue still, since its answer is not sent yet.
    fn holds_a_queue(&mut self) -> bool;

    /// Whether something that was asked of another system is on its way.
    fn awaits(&self) -> bool;

    /// The answers of the calls that ended are sent, and what each held of its queue is free.
    fn free(&mut self) -> Result<(), Thrown>;

    /// What can end before a check, ended, in an order the seed chooses.
    fn settle(&mut self, before: &str) -> Result<(), Thrown>;

    /// The clock moves on by what a line says.
    fn move_on(&mut self, line: u32, ms: i64) -> Result<(), Thrown>;

    /// The lines before say how each call ended that was not done.
    fn said(&mut self) -> Result<(), Thrown>;

    /// A line that reads the state begins, once what a server meets before it is met.
    fn come_to(&mut self, stmt: &St) -> Result<(), Thrown>;

    /// What the lines of the test read of the world here.
    fn read<R>(&mut self, read: impl FnOnce(&mut World) -> R) -> R;

    /// A block of the test begins, and says this of its lines: the ones that run, and what the blocks around it say.
    fn pose<'a>(&mut self, stmt: &'a St) -> (&'a [St], Posed);

    /// A block of the test ends, and what those around it say holds again.
    fn unpose(&mut self, outer: Posed);

    /// A line that holds no other lines, and makes no call, run.
    fn run(&mut self, stmt: &St, frame: &mut Vec<Value>) -> Result<(), Thrown>;

    /// The calls a line makes begin, `at_once` or one alone. The lines after them say nothing of the calls before them.
    fn begin_calls(&mut self, at_once: bool);

    /// Where the window is that makes the call of a line.
    fn place(&mut self, call: &St, frame: &[Value]) -> Self::At;

    /// The call of a line with what it is given, read there.
    fn ready(&mut self, at: &Self::At, call: &AtOnce<'_>, frame: &[Value]) -> Result<Ready, Thrown>;

    /// A call made there, which may wait.
    fn make(&mut self, at: Self::At, call: Ready, frame: &mut [Value]) -> Result<(), Thrown>;

    /// Whether the message of a gate just made found the queue held, and was not taken: its sender sends it again.
    fn not_taken(&mut self) -> bool;

    /// Whether a call that was made waits still; one that has ended gives its line what it names.
    fn waits(&mut self, frame: &mut [Value]) -> bool;

    /// The calls a line made have ended: how each did is there for the lines after it, in the order they are written.
    fn end_calls(&mut self);

    /// What is met between two lines: each a chance, chosen by the seed.
    fn between(&mut self) -> Result<(), Thrown> {
        let steps = self.roll().below(Self::MEETS + 1);
        // The answer something else waits for may come while the call before holds its queue.
        let sent = if self.awaits() && self.holds_a_queue() { self.roll().below(steps + 1) } else { 0 };
        for step in 0..steps {
            if step == sent {
                self.free()?;
            }
            self.meet()?;
        }
        self.free()
    }

    /// A line of the test: the lines a block holds are lines of the test too, with what is met between them.
    fn line(&mut self, stmt: &St, frame: &mut Vec<Value>) -> Result<(), Thrown> {
        self.begin(stmt)?;
        let lines = |place: &mut Self, lines: &[St], frame: &mut Vec<Value>| {
            lines.iter().try_for_each(|inner| place.line(inner, frame))
        };
        match &stmt.kind {
            Sk::At { body, .. } => {
                self.between()?;
                self.settle(&format!("line {}", stmt.span.line))?;
                let ms = self.read(|world| world.moved_by(stmt, frame))?;
                self.move_on(stmt.span.line, ms)?;
                lines(self, body, frame)
            }
            Sk::If { .. } => {
                self.come_to(stmt)?;
                let body = self.read(|world| world.branch_of(stmt, frame))?;
                lines(self, body, frame)
            }
            Sk::Each { item, name, body, .. } => {
                self.come_to(stmt)?;
                for value in self.read(|world| world.items_of(stmt, frame))?.iter() {
                    frame[usize::from(*item)] = value.clone();
                    let ran = lines(self, body, frame).and_then(|()| self.said());
                    ran.map_err(|thrown| self.read(|world| world.in_a_turn(thrown, name, value)))?;
                }
                Ok(())
            }
            Sk::QueueFull { .. } | Sk::GateCall { .. } => {
                self.between()?;
                let (body, outer) = self.pose(stmt);
                let ran = lines(self, body, frame);
                self.unpose(outer);
                ran
            }
            Sk::AtOnce(calls) => self.calls(calls, frame),
            Sk::Call(_) | Sk::LetCall { .. } => self.calls(std::slice::from_ref(stmt), frame),
            _ => self.run(stmt, frame),
        }
    }

    /// The call of a line, or those of `at once`, made and answered before the next line: each is given what is so
    /// before the first is made, the seed makes them in an order of its own, but for those of one window, which come as
    /// the window sent them, the next as those before it wait or once they have ended, and what a server meets
    /// meanwhile is met.
    fn calls(&mut self, lines: &[St], frame: &mut Vec<Value>) -> Result<(), Thrown> {
        self.between()?;
        let calls = self.read(|world| world.calls_at_once(lines, frame))?;
        self.begin_calls(calls.len() > 1);
        let mut ready = Vec::new();
        for call in calls {
            let at = self.place(call.line, call.frame.as_ref().unwrap_or(frame));
            let call = self.ready(&at, &call, frame)?;
            ready.push((ready.len(), at, call));
        }
        self.roll().shuffle(&mut ready);
        let of_one_window = |a: &Ready, b: &Ready| a.gate.is_none() && b.gate.is_none() && a.as_ == b.as_;
        for first in 0..ready.len() {
            for next in first + 1..ready.len() {
                if ready[next].0 < ready[first].0 && of_one_window(&ready[next].2, &ready[first].2) {
                    ready.swap(first, next);
                }
            }
        }
        let mut ready: VecDeque<_> = ready.into_iter().map(|(_, at, call)| (at, call)).collect();
        let mut next = ready.pop_front();
        for _ in 0..SETTLE {
            let waits = self.waits(frame);
            if let Some((at, call)) = next.take() {
                // A gate's message does not wait behind a call, and is sent again, as one that is not answered is.
                let sent = (call.gate.is_some() && self.holds_a_queue()).then(|| (at.clone(), call.clone()));
                self.make(at, call, frame)?;
                if let Some(sent) = sent
                    && self.not_taken()
                {
                    ready.push_back(sent);
                }
            } else if ready.is_empty() && !waits {
                self.end_calls();
                return Ok(());
            } else if self.holds_a_queue() {
                // What waits behind a call that ended waits for no more than its answer to be sent.
                self.free()?;
            } else {
                self.meet()?;
            }
            // A call begins right after another, or after some of what the others meet.
            if !ready.is_empty() && self.roll().roll() < 0.6 {
                next = ready.pop_front();
            }
        }
        Err(Thrown::Error(format!("a call did not end after {SETTLE} steps")))
    }
}

/// A test run with a seed on one server.
struct Run {
    world: World,
    roll: Random,
    trace: Vec<String>,
    // What the calls of the server wait for.
    awaited: Awaited,
    // The line that runs, or the last that ran, and how many calls the lines made.
    at: Span,
    lines: u64,
}

impl Run {
    // After a step: what it asked of other systems is on its way, and every invariant holds.
    fn holds(&mut self, after: &str) -> Result<(), Thrown> {
        self.awaited.take(&mut self.world, &mut self.roll);
        self.trace.append(&mut self.awaited.said());
        self.world.holds().map_err(|broken| broken.after(after))
    }

    // The state as bytes, to see that a message delivered again changed none of it.
    fn state(&self) -> Vec<Vec<u8>> {
        self.world.st.shared.iter().map(|value| codec::encode(value).unwrap_or_default()).collect()
    }

    // One message that can be delivered now, and sometimes the same one again, which must change nothing.
    fn deliver_one(&mut self, twice: bool) -> Result<bool, Thrown> {
        let heads = self.world.ready(&skelpy_core::map::Set::default());
        if heads.is_empty() {
            return Ok(false);
        }
        let job = heads[self.roll.below(heads.len())].clone();
        let done = self.world.step(&job)?;
        let said = if done == "done" { String::new() } else { format!(": {done}") };
        self.trace.push(format!("deliver {} ({}){said}", job.name, job.key));
        self.holds(&format!("delivering {}", job.name))?;
        if twice && done == "done" {
            let before = self.state();
            let seq = self.world.st.seq;
            let copy = self.world.st.outbox.add(job.clone());
            let again = self.world.step(&job)?;
            self.world.st.outbox.delete(copy);
            self.trace.push(format!("deliver {} ({}) again: {again}", job.name, job.key));
            if self.world.st.seq != seq || self.state() != before {
                return Err(Thrown::Error(format!(
                    "{}, delivered twice by its key {}, changed the state the second time",
                    job.name, job.key
                )));
            }
        }
        Ok(true)
    }

    // An answer that is on its way comes.
    fn answer(&mut self) -> Result<(), Thrown> {
        self.awaited.answer(&mut self.world, &mut self.roll)?;
        self.holds("another system answered")
    }
}

impl Place for Run {
    type At = ();

    const MEETS: usize = 3;

    fn roll(&mut self) -> &mut Random {
        &mut self.roll
    }

    fn begin(&mut self, stmt: &St) -> Result<(), Thrown> {
        self.at.clone_from(&stmt.span);
        self.world.may_run(stmt)
    }

    // An answer comes as often as anything else, when one is on its way.
    fn meet(&mut self) -> Result<(), Thrown> {
        if !self.awaited.is_empty() && self.roll.roll() < 0.5 {
            return self.answer();
        }
        let pick = self.roll.roll();
        if pick < 0.55 {
            let twice = self.roll.roll() < 0.15;
            self.deliver_one(twice)?;
            return Ok(());
        }
        if pick < 0.8 {
            // The clock moves on by up to a second; a test that holds a time says it with `at`.
            let ms = 1 + i64::try_from(self.roll.below(1000)).unwrap_or(0);
            self.trace.push(format!("the clock moves on {ms} ms"));
            self.awaited.move_on(&mut self.world, &mut self.roll, ms)?;
            return self.holds("the clock moved on");
        }
        self.trace.push("the server stops and starts again from its log".into());
        self.awaited.restart(&mut self.world, &mut self.roll)?;
        self.holds("the server started again")
    }

    fn holds_a_queue(&mut self) -> bool {
        !self.world.test.kept.is_empty()
    }

    fn awaits(&self) -> bool {
        !self.awaited.is_empty()
    }

    fn free(&mut self) -> Result<(), Thrown> {
        if self.world.test.kept.is_empty() {
            return Ok(());
        }
        self.awaited.free(&mut self.world);
        self.holds("the answer was sent")
    }

    fn settle(&mut self, _: &str) -> Result<(), Thrown> {
        self.free()?;
        for _ in 0..SETTLE {
            if !self.awaited.is_empty() && self.roll.roll() < 0.5 {
                self.answer()?;
                continue;
            }
            let twice = self.roll.roll() < 0.1;
            if self.deliver_one(twice)? {
                continue;
            }
            if self.awaited.is_empty() {
                return Ok(());
            }
            self.answer()?;
        }
        Err(Thrown::Error(format!("the messages did not end after {SETTLE} deliveries")))
    }

    fn move_on(&mut self, line: u32, ms: i64) -> Result<(), Thrown> {
        self.trace.push(format!("line {line}: the clock moves on {ms} ms"));
        self.awaited.move_on(&mut self.world, &mut self.roll, ms)?;
        self.holds(&format!("line {line}"))
    }

    fn said(&mut self) -> Result<(), Thrown> {
        self.world.all_said()
    }

    fn come_to(&mut self, stmt: &St) -> Result<(), Thrown> {
        self.between()?;
        self.trace.push(format!("line {}", stmt.span.line));
        Ok(())
    }

    fn read<R>(&mut self, read: impl FnOnce(&mut World) -> R) -> R {
        read(&mut self.world)
    }

    fn pose<'a>(&mut self, stmt: &'a St) -> (&'a [St], Posed) {
        self.trace.push(format!("line {}", stmt.span.line));
        let (body, posed) = self.world.posed_by(stmt);
        (body, std::mem::replace(&mut self.world.test.posed, posed))
    }

    fn unpose(&mut self, outer: Posed) {
        self.world.test.posed = outer;
    }

    fn run(&mut self, stmt: &St, frame: &mut Vec<Value>) -> Result<(), Thrown> {
        let line = stmt.span.line;
        match &stmt.kind {
            // A check reads the answer of the call before it, which a stop of the server does not take away.
            Sk::ExpectEnd(ends) if End::are_written(ends) => {}
            Sk::Expect { .. } | Sk::ExpectEnd(_) => self.settle("")?,
            _ => self.between()?,
        }
        self.trace.push(format!("line {line}"));
        self.world.run_stmt(stmt, frame, "test", &Value::None, Mode::Test)?;
        self.holds(&format!("line {line}"))
    }

    fn begin_calls(&mut self, at_once: bool) {
        self.world.begin_calls(at_once);
    }

    fn place(&mut self, _: &St, _: &[Value]) {}

    fn ready(&mut self, (): &(), call: &AtOnce<'_>, frame: &[Value]) -> Result<Ready, Thrown> {
        self.world.ready_at_once(call, frame)
    }

    fn make(&mut self, (): (), call: Ready, frame: &mut [Value]) -> Result<(), Thrown> {
        let line = call.span.line;
        self.at.clone_from(&call.span);
        self.trace.push(format!("line {line}: {}", self.world.said_call(&call)));
        self.lines += 1;
        self.world.test.line = Some(self.lines);
        self.world.make_line(call, frame)?;
        self.holds(&format!("line {line}"))
    }

    fn not_taken(&mut self) -> bool {
        let busy = self.world.not_taken();
        if busy {
            self.trace.push("the queue is held, and the message comes again".into());
        }
        busy
    }

    fn waits(&mut self, frame: &mut [Value]) -> bool {
        for ended in self.awaited.ended(&mut self.world) {
            self.world.line_ended(frame, &ended);
        }
        self.world.line_waits()
    }

    fn end_calls(&mut self) {
        self.world.end_calls();
    }
}

impl World {
    /// A message delivered now, as the network of a server would deliver it: `duplicate` when it was taken already.
    pub(crate) fn step(&mut self, job: &Crossing) -> Result<&'static str, Thrown> {
        if self.st.outbox.with_key(&job.key).into_iter().all(|id| self.st.outbox.get(id) != Some(job)) {
            return Ok("duplicate");
        }
        let outer = self.delivery.running;
        self.delivery.running = true;
        let done = self.receive(job);
        self.delivery.running = outer;
        done.map(|done| if self.asks_for(&job.key) { "it waits for an answer" } else { done })
    }
}

impl Tests {
    // A test run with a seed: what broke it, or nothing.
    fn with_seed(&self, test: usize, seed: u32, chosen: &Chosen) -> Option<Broken> {
        let broke = self.with_values(test, seed, chosen, |mut frame| {
            // The identities of the seed, so a replay hands out the same ones.
            let mut world = self.world(Ids::Seeded(seed));
            world.delivery.auto = false;
            world.ask_off_world();
            let (roll, trace, awaited) = (Random::new(seed), Vec::new(), Awaited::default());
            let mut run = Run { world, roll, trace, awaited, at: Span::default(), lines: 0 };
            let ran = self.c.tests[test].body.iter().try_for_each(|stmt| run.line(stmt, &mut frame));
            let thrown = ran.and_then(|()| run.world.all_said()).and_then(|()| run.settle("")).err()?;
            Some((run.world.why_stopped(&run.at, thrown), run.trace))
        });
        broke.map(|(stopped, trace)| Broken { seed, stopped, trace })
    }

    /// Each test `runs` times, from the seed `from`; a test stops at the first seed that breaks it.
    #[must_use]
    pub fn simulate(&self, runs: u32, from: u32) -> Vec<Simulated> {
        self.each(runs, from, |test, seed, chosen| self.with_seed(test, seed, chosen))
    }

    // What the runs of each test found, one after another.
    fn each(&self, runs: u32, from: u32, run: impl Fn(usize, u32, &Chosen) -> Option<Broken> + Sync) -> Vec<Simulated> {
        let tests = self.c.tests.iter().enumerate().map(|(at, test)| {
            let seed = |i: usize| from.saturating_add(u32::try_from(i).unwrap_or(u32::MAX));
            let chosen = Chosen::default();
            let broken = first_of(runs as usize, |i| run(at, seed(i), &chosen)).map(|(_, broken)| broken);
            // A test that no seed has a value for was not run by any.
            let (broken, narrow) = match (broken, self.chosen(at, &chosen)) {
                (None, Err(stopped)) => (Some(Broken { seed: from, stopped, trace: Vec::new() }), None),
                (broken, narrow) => (broken, narrow.ok().flatten()),
            };
            let ran = broken.as_ref().map_or(runs, |broken| broken.seed - from + 1);
            Simulated { test: test.name.clone(), runs: ran, broken, narrow }
        });
        tests.collect()
    }
}

/// A run of a test on a cluster: why it broke, or nothing, and the steps it took.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClusterRun {
    /// Why it broke, or none.
    pub stopped: Option<Stopped>,
    /// The steps, in order.
    pub trace: Vec<String>,
}

// A test run on the nodes of a cluster.
struct OnNodes {
    net: SimNetwork,
    // Where the last line that called ran, and where what it called ran; and the node of each person's window.
    at: String,
    ran: String,
    windows: HashMap<String, String>,
    // The people whose windows are open, in the order they opened.
    opened: Vec<String>,
    // The line that runs, or the last that ran, and how many calls the lines made.
    line: Span,
    lines: u64,
}

impl OnNodes {
    // Why the test stopped, with what the log of each node said.
    fn why_stopped(&self, thrown: Thrown) -> Stopped {
        let mut logged = Vec::new();
        for name in self.net.names() {
            logged.append(&mut self.net.node(name).logs.lines);
        }
        let mut node = self.net.node(&self.at);
        node.logs.lines = logged;
        node.why_stopped(&self.line, thrown)
    }

    // The person a line is a window of: the session it opens or closes, or the one its call is made as, who is the one
    // whose window opened last when it says none, as on one server.
    fn person_of(&self, line: &St, frame: &[Value]) -> Option<String> {
        let call = match &line.kind {
            Sk::Session { name, .. } | Sk::Close(name) => return Some(name.to_string()),
            Sk::Call(call) | Sk::LetCall { call, .. } => call,
            _ => return None,
        };
        let here = self.net.node(&self.at);
        match &call.as_ {
            Some(By::Window(name)) => Some(name.to_string()),
            Some(By::Person(slot)) => Some(here.window_named(&frame[usize::from(*slot)])),
            None if here.test.posed.gate.is_some() => None,
            None => Some(self.opened.last().map_or_else(|| "test".to_string(), Clone::clone)),
        }
    }
}

impl Place for OnNodes {
    type At = String;

    const MEETS: usize = 5;

    fn roll(&mut self) -> &mut Random {
        &mut self.net.roll
    }

    fn meet(&mut self) -> Result<(), Thrown> {
        if self.net.roll.roll() < 0.15 {
            let ms = 1 + i64::try_from(self.net.roll.below(1000)).unwrap_or(0);
            self.net.say(format!("the clocks move on {ms} ms"));
            self.net.move_on(ms)
        } else {
            self.net.step(SimNetwork::all()).map(|_| ())
        }
    }

    // A call another node sent holds no queue there once it ended: only one made at the node of its domain does.
    fn holds_a_queue(&mut self) -> bool {
        self.net.names().iter().any(|name| !self.net.node(name).test.kept.is_empty())
    }

    fn awaits(&self) -> bool {
        self.net.awaits()
    }

    fn free(&mut self) -> Result<(), Thrown> {
        self.net.free();
        Ok(())
    }

    // The call before this line was made at its own node, which knows how it ended.
    fn begin(&mut self, stmt: &St) -> Result<(), Thrown> {
        self.line.clone_from(&stmt.span);
        self.net.node(&self.at).may_run(stmt)
    }

    fn settle(&mut self, after: &str) -> Result<(), Thrown> {
        self.free()?;
        self.net.settle(SETTLE)?;
        for name in self.net.names() {
            let held = self.net.node(name).seeing(World::holds);
            held.map_err(|broken| broken.after(&format!("{after}, at node {name}")))?;
        }
        Ok(())
    }

    fn move_on(&mut self, line: u32, ms: i64) -> Result<(), Thrown> {
        self.net.say(format!("line {line}: the clocks move on {ms} ms"));
        self.net.move_on(ms)
    }

    fn said(&mut self) -> Result<(), Thrown> {
        self.net.node(&self.at).all_said()
    }

    fn come_to(&mut self, stmt: &St) -> Result<(), Thrown> {
        self.settle(&format!("the lines before line {}", stmt.span.line))?;
        self.net.say(format!("line {} at node {}", stmt.span.line, self.ran));
        Ok(())
    }

    // The state is read where the last call ran.
    fn read<R>(&mut self, read: impl FnOnce(&mut World) -> R) -> R {
        self.net.node(&self.ran).seeing(read)
    }

    // The queue is full, and the gate's message comes, wherever a call of the block runs.
    fn pose<'a>(&mut self, stmt: &'a St) -> (&'a [St], Posed) {
        self.net.say(format!("line {}", stmt.span.line));
        let (body, posed) = self.net.node(&self.at).posed_by(stmt);
        let outer = self.net.node(&self.at).test.posed.clone();
        self.unpose(posed);
        (body, outer)
    }

    fn unpose(&mut self, outer: Posed) {
        for name in self.net.names() {
            self.net.node(name).test.posed.clone_from(&outer);
        }
    }

    fn run(&mut self, stmt: &St, frame: &mut Vec<Value>) -> Result<(), Thrown> {
        let line = stmt.span.line;
        // A check of an answer reads it where the call before it was made, and a line that reads the state, `expect` or
        // `let`, where the call ran, whose log `history` reads.
        let place = match &stmt.kind {
            Sk::ExpectEnd(ends) if End::are_written(ends) => self.at.clone(),
            // What the refusal says is worked out where the call ran, and held to its answer where it was made.
            Sk::ExpectEnd(ends) => {
                self.come_to(stmt)?;
                let ways = self.read(|world| world.ways_of(ends, frame))?;
                return self.net.node(&self.at).ended_so(&stmt.span, &ways);
            }
            Sk::Expect { .. } | Sk::Let { .. } => {
                self.settle(&format!("the lines before line {line}"))?;
                self.ran.clone()
            }
            _ => {
                let place = self.place(stmt, frame);
                self.between()?;
                self.at.clone_from(&place);
                self.ran.clone_from(&place);
                place
            }
        };
        self.net.say(format!("line {line} at node {place}"));
        self.net.node(&place).seeing(|world| world.run_stmt(stmt, frame, "test", &Value::None, Mode::Test))
    }

    // A person's window stays on the node it opened at, chosen by the seed, and a line of no person, as a gate's message,
    // is at a node of the seed.
    fn place(&mut self, line: &St, frame: &[Value]) -> String {
        let person = self.person_of(line, frame).filter(|person| person != "operator");
        if let Some(person) = &person {
            if matches!(line.kind, Sk::Close(_)) {
                self.opened.retain(|one| one != person);
            } else if !self.opened.contains(person) {
                self.opened.push(person.clone());
            }
        }
        if let Some(known) = person.as_ref().and_then(|person| self.windows.get(person)) {
            return known.clone();
        }
        let at = self.net.roll.below(self.net.names().len());
        let place = self.net.names()[at].clone();
        if let Some(person) = person {
            self.windows.insert(person, place.clone());
        }
        place
    }

    fn begin_calls(&mut self, at_once: bool) {
        self.net.names().iter().for_each(|name| self.net.node(name).begin_calls(at_once));
    }

    fn ready(&mut self, at: &String, call: &AtOnce<'_>, frame: &[Value]) -> Result<Ready, Thrown> {
        self.net.node(at).seeing(|world| world.ready_at_once(call, frame))
    }

    fn make(&mut self, at: String, call: Ready, frame: &mut [Value]) -> Result<(), Thrown> {
        self.line.clone_from(&call.span);
        let said = self.net.node(&at).said_call(&call);
        self.net.say(format!("line {} at node {at}: {said}", call.span.line));
        self.net.take_ran_on();
        self.lines += 1;
        self.net.node(&at).test.line = Some(self.lines);
        self.net.node(&at).seeing(|world| world.make_line(call, frame))?;
        self.ran = match self.net.take_ran_on() {
            Some(ran) => {
                self.net.node(&at).ran_elsewhere(ran.logged);
                ran.node
            }
            None => at.clone(),
        };
        self.at = at;
        Ok(())
    }

    fn not_taken(&mut self) -> bool {
        self.net.node(&self.at).not_taken()
    }

    fn waits(&mut self, frame: &mut [Value]) -> bool {
        for ended in self.net.ended() {
            self.net.names().iter().for_each(|name| self.net.node(name).line_ended(frame, &ended));
        }
        self.net.names().iter().any(|name| self.net.node(name).line_waits())
    }

    // The lines after them read how they ended at the node where the last was made.
    fn end_calls(&mut self) {
        let mut called = Vec::new();
        for name in self.net.names() {
            called.append(&mut self.net.node(name).test.called);
        }
        self.net.node(&self.at).test.called = called;
        self.net.names().iter().for_each(|name| self.net.node(name).end_calls());
    }
}

impl Tests {
    /// The program as each of `count` nodes of a cluster holds it.
    ///
    /// # Errors
    /// A program that cannot be placed on many nodes, with why.
    pub fn nodes(&self, count: usize) -> Result<Vec<Arc<Placed>>, String> {
        let names: Vec<String> =
            (0..count).map(|i| char::from(b'a' + u8::try_from(i).unwrap_or(0)).to_string()).collect();
        names.iter().map(|name| Placed::new(&self.prog, name, &names).map(Arc::new)).collect()
    }

    /// A test run on the nodes of a cluster with a seed (docs/design/domains.md): each line runs at a node the seed
    /// chooses, as a window of that node makes the call, which reaches the node of its domain; between two lines, the
    /// network carries messages and copies, loses them, delivers them twice, stops a node and starts it again, and
    /// leaves a node without answer for a while. Before each `expect` every message and copy arrives, and every
    /// invariant holds of what each node's windows see.
    #[must_use]
    pub fn on_nodes(&self, test: usize, seed: u32, nodes: &[Arc<Placed>]) -> ClusterRun {
        self.on_nodes_with(test, seed, nodes, &Chosen::default())
    }

    fn on_nodes_with(&self, test: usize, seed: u32, nodes: &[Arc<Placed>], chosen: &Chosen) -> ClusterRun {
        // The identities of each node are the seed's, by the node.
        let ids = |node: &str| Ids::Seeded(seed.wrapping_mul(31).wrapping_add(u32::from(node.as_bytes()[0])));
        // The steps of a run that held.
        let held = RefCell::new(Vec::new());
        let broke = self.with_values(test, seed, chosen, |mut frame| {
            let net = SimNetwork::new(&self.prog, &self.c, nodes, Random::new(seed), ids);
            let first = nodes[0].own.clone();
            let (at, ran, windows) = (first.clone(), first, HashMap::new());
            let mut run = OnNodes { net, at, ran, windows, opened: Vec::new(), line: Span::default(), lines: 0 };
            let ran = self.c.tests[test].body.iter().try_for_each(|stmt| run.line(stmt, &mut frame));
            let ran = ran.and_then(|()| run.net.node(&run.at).all_said()).and_then(|()| run.settle("the last line"));
            let stopped = ran.err().map(|thrown| run.why_stopped(thrown));
            let trace = run.net.trace();
            if stopped.is_none() {
                held.replace(trace);
                return None;
            }
            stopped.map(|stopped| (stopped, trace))
        });
        match broke {
            Some((stopped, trace)) => ClusterRun { stopped: Some(stopped), trace },
            None => ClusterRun { stopped: None, trace: held.into_inner() },
        }
    }

    /// Each test `runs` times, from the seed `from`, on `nodes` nodes of a cluster; a test stops at the first seed that
    /// breaks it.
    ///
    /// # Errors
    /// A program that cannot be placed on many nodes, with why.
    pub fn simulate_cluster(&self, runs: u32, from: u32, nodes: usize) -> Result<Vec<Simulated>, String> {
        let nodes = self.nodes(nodes)?;
        Ok(self.each(runs, from, |test, seed, chosen| {
            let ClusterRun { stopped, trace } = self.on_nodes_with(test, seed, &nodes, chosen);
            stopped.map(|stopped| Broken { seed, stopped, trace })
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::call::Outcome;
    use super::{Ids, World};
    use crate::disk::DiskTree;
    use skelpy_core::package::read::resolve_program;
    use skelpy_core::value::Value;
    use skelpy_core::value::json::{Json, parse_json};
    use std::path::Path;
    use std::sync::Arc;

    // The booking of `projects/booking`, its messages delivered one by one, as this test says.
    fn booking() -> World {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../projects/booking");
        let source = std::fs::read_to_string(dir.join("booking.sky")).expect("the booking");
        let (prog, _) = resolve_program(&source, &DiskTree::new(&dir), "booking.sky", false);
        let mut world = World::new(Arc::new(prog.expect("the booking compiles")), Ids::Seeded(1));
        world.delivery.auto = false;
        world
    }

    // The first message that waits, delivered.
    fn deliver(world: &mut World) -> &'static str {
        let job = world.ready(&skelpy_core::map::Set::default()).into_iter().next().expect("a message waits");
        world.step(&job).expect("the message is taken")
    }

    // The numbers of a seed, as `conformance/spec/seeds.json` says them (docs/spec/seed.md).
    #[test]
    fn a_seed_gives_its_numbers() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../conformance/spec/seeds.json");
        let text = std::fs::read_to_string(path).expect("the examples are there");
        let Ok(Json::Object(spec)) = parse_json(&text) else {
            panic!("they are JSON");
        };
        let numbers = spec.into_iter().find(|(name, _)| name == "numbers").map(|(_, numbers)| numbers);
        let Some(Json::List(examples)) = numbers else { panic!("the numbers") };
        assert!(!examples.is_empty());
        for example in examples {
            let Json::Object(fields) = example else { panic!("an example") };
            let get = |name: &str| fields.iter().find(|(key, _)| key == name).map(|(_, value)| value.clone());
            let Some(Json::Int(seed)) = get("seed") else { panic!("a seed") };
            let Some(Json::List(states)) = get("states") else { panic!("its states") };
            let mut random = super::Random::new(u32::try_from(seed).expect("32 bits"));
            for state in states {
                random.roll();
                assert_eq!(Json::Int(i64::from(random.0)), state, "seed {seed}");
            }
        }
    }

    // What the booking's own tests cannot say, since a test of the language delivers each message at once: the order
    // in which the server delivers them. A confirm that finds the booking no longer pending gives the seats back.
    #[test]
    fn a_confirm_that_finds_the_booking_no_longer_pending_gives_the_seats_back() {
        let mut world = booking();
        let operator = world.operator_id().clone();
        let Outcome::Done(slot) =
            world.call("open_slot", "host", vec![Value::text("19:00"), Value::Int(4)], Some(operator))
        else {
            panic!("the host opens a slot");
        };
        let anna = world.session("anna", None);
        let request = vec![slot, Value::Int(2), Value::text("Anna"), Value::text("555")];
        assert!(world.call("request", "anna", request, None).ok());
        assert_eq!(deliver(&mut world), "done");
        let seats = |world: &World| match world.read("slots") {
            Some(Value::List(rows)) => rows.iter().next().and_then(|row| row.field("seats_left")).cloned(),
            _ => None,
        };
        assert_eq!(seats(&world), Some(Value::Int(2)));
        let clock = world.named().into_iter().find(|(name, _)| name == "clock").map(|(_, id)| id).expect("the clock");
        assert!(world.call("decline", "clock", vec![anna], Some(clock)).ok());
        assert_eq!(deliver(&mut world), "done");
        assert_eq!(seats(&world), Some(Value::Int(4)));
    }
}
