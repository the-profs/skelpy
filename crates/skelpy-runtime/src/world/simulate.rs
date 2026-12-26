//! `skelpy test --simulate` (docs/spec/seed.md): each test of a program run many times, each time with what a server
//! meets between the lines of a test, chosen by a seed: messages delayed and delivered in another order, a message
//! delivered twice, the clock moving on, and the server stopping and starting again from its log between two commits.
//! After each step every invariant of the program must hold; before each `expect`, the messages that can be delivered
//! are, so a test checks what the program ends in and not the order it got there. A seed that breaks a rule is said
//! with the steps that led there, and the same seed replays them.

use super::awaited::Awaited;
use super::compile::{Sk, St};
use super::network::SimNetwork;
use super::scope::Mode;
use super::test::{Posed, Stopped, Tests, first_of};
use super::{Ids, Thrown, World};
use crate::cluster::Placed;
use skelpy_core::errors::Span;
use skelpy_core::log::event::Crossing;
use skelpy_core::value::{Value, codec};
use std::cell::RefCell;
use std::collections::HashMap;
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
}

/// A generator of numbers from a seed, the same on every machine and in every build: the steps of a seed are the steps
/// of its replay. Its arithmetic is of 32 bits.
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
}

/// What a simulation runs the lines of a test on: a server, or the nodes of a cluster.
trait Place {
    /// So many things are met between two lines, or fewer.
    const MEETS: usize;

    fn roll(&mut self) -> &mut Random;

    /// A line begins: after a call that was not done only when it says so.
    fn begin(&mut self, stmt: &St) -> Result<(), Thrown>;

    /// One thing is met, chosen by the seed.
    fn meet(&mut self) -> Result<(), Thrown>;

    /// Whether the call before holds its queue, since its answer is not sent yet, while another waits for its own.
    fn holds_a_queue(&mut self) -> bool;

    /// The answer of the call before is sent, and what it held of its queue is free.
    fn free(&mut self) -> Result<(), Thrown>;

    /// What can end before a check, ended, in an order the seed chooses.
    fn settle(&mut self, before: &str) -> Result<(), Thrown>;

    /// The clock moves on by what a line says.
    fn move_on(&mut self, line: u32, ms: i64) -> Result<(), Thrown>;

    /// The lines of an `if` that run, by the state as a line of the test reads it here.
    fn branch<'a>(&mut self, stmt: &'a St, frame: &mut [Value]) -> Result<&'a [St], Thrown>;

    /// A block of the test begins, and says this of its lines: the ones that run, and what the blocks around it say.
    fn pose<'a>(&mut self, stmt: &'a St) -> (&'a [St], Posed);

    /// A block of the test ends, and what those around it say holds again.
    fn unpose(&mut self, outer: Posed);

    /// A line that holds no other lines, run: its call may wait.
    fn run(&mut self, stmt: &St, frame: &mut Vec<Value>) -> Result<(), Thrown>;

    /// Whether the call of the line waits still; one that ended does what its line says.
    fn waits(&mut self, stmt: &St, frame: &mut Vec<Value>) -> bool;

    /// What is met between two lines: each a chance, chosen by the seed.
    fn between(&mut self) -> Result<(), Thrown> {
        let steps = self.roll().below(Self::MEETS + 1);
        // The answer another call waits for may come while the call before holds its queue.
        let sent = if self.holds_a_queue() { self.roll().below(steps + 1) } else { 0 };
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
            Sk::At { ms, body } => {
                self.between()?;
                self.settle(&format!("line {}", stmt.span.line))?;
                self.move_on(stmt.span.line, *ms)?;
                lines(self, body, frame)
            }
            Sk::If { .. } => {
                let body = self.branch(stmt, frame)?;
                lines(self, body, frame)
            }
            Sk::QueueFull { .. } | Sk::GateCall { .. } => {
                self.between()?;
                let (body, outer) = self.pose(stmt);
                let ran = lines(self, body, frame);
                self.unpose(outer);
                ran
            }
            _ => {
                self.run(stmt, frame)?;
                // A call that waits is answered before the next line, and what a server meets meanwhile is met.
                for _ in 0..SETTLE {
                    if !self.waits(stmt, frame) {
                        return Ok(());
                    }
                    self.meet()?;
                }
                Err(Thrown::Error(format!("the call did not end after {SETTLE} steps")))
            }
        }
    }
}

/// A test run with a seed on one server.
struct Run {
    world: World,
    roll: Random,
    trace: Vec<String>,
    // What the calls of the server wait for.
    awaited: Awaited,
    // The line that runs, or the last that ran, and how many did.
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
        !self.awaited.is_empty() && self.world.test.kept.holds()
    }

    fn free(&mut self) -> Result<(), Thrown> {
        let kept = std::mem::take(&mut self.world.test.kept);
        if !kept.holds() {
            return Ok(());
        }
        self.world.unlock(kept);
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

    fn branch<'a>(&mut self, stmt: &'a St, frame: &mut [Value]) -> Result<&'a [St], Thrown> {
        self.between()?;
        self.trace.push(format!("line {}", stmt.span.line));
        self.world.branch_of(stmt, frame)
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
            Sk::Expect { .. } => self.settle("")?,
            Sk::ExpectFailure(_) | Sk::ExpectReject(_) => {}
            _ => self.between()?,
        }
        self.trace.push(format!("line {line}"));
        self.lines += 1;
        self.world.test.line = Some(self.lines);
        self.world.run_stmt(stmt, frame, "test", &Value::None, Mode::Test)?;
        self.holds(&format!("line {line}"))
    }

    fn waits(&mut self, stmt: &St, frame: &mut Vec<Value>) -> bool {
        if let Some((outcome, logged)) = self.awaited.ended(&mut self.world, self.lines) {
            self.world.line_ended(stmt, frame, outcome, logged);
        }
        self.world.line_waits()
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
    fn with_seed(&self, test: usize, seed: u32) -> Option<Broken> {
        let broke = self.with_values(test, seed, |mut frame| {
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
        self.each(runs, from, |test, seed| self.with_seed(test, seed))
    }

    // What the runs of each test found, one after another.
    fn each(&self, runs: u32, from: u32, run: impl Fn(usize, u32) -> Option<Broken> + Sync) -> Vec<Simulated> {
        let tests = self.c.tests.iter().enumerate().map(|(at, test)| {
            let seed = |i: usize| from + u32::try_from(i).unwrap_or(u32::MAX);
            let broken = first_of(runs as usize, |i| run(at, seed(i))).map(|(_, broken)| broken);
            let ran = broken.as_ref().map_or(runs, |broken| broken.seed - from + 1);
            Simulated { test: test.name.clone(), runs: ran, broken }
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
    // The line that runs, or the last that ran, and how many did.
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
}

impl Place for OnNodes {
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
        self.net.awaits() && self.net.node(&self.at).test.kept.holds()
    }

    fn free(&mut self) -> Result<(), Thrown> {
        let mut node = self.net.node(&self.at);
        let kept = std::mem::take(&mut node.test.kept);
        node.unlock(kept);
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
            let held = self.net.node(name).holds_seen();
            held.map_err(|broken| broken.after(&format!("{after}, at node {name}")))?;
        }
        Ok(())
    }

    fn move_on(&mut self, line: u32, ms: i64) -> Result<(), Thrown> {
        self.net.say(format!("line {line}: the clocks move on {ms} ms"));
        self.net.move_on(ms)
    }

    // The state is read where the last call ran.
    fn branch<'a>(&mut self, stmt: &'a St, frame: &mut [Value]) -> Result<&'a [St], Thrown> {
        self.settle(&format!("the lines before line {}", stmt.span.line))?;
        self.net.say(format!("line {} at node {}", stmt.span.line, self.ran));
        self.net.node(&self.ran).branch_seen(stmt, frame)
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
        // `let`, where the call ran, whose log `history` reads. A person's window stays on the node it opened
        // at, chosen by the seed, and a line of no person runs at a node of the seed.
        let person = person_of(stmt);
        let checks = matches!(stmt.kind, Sk::ExpectFailure(_) | Sk::ExpectReject(_));
        let reads = matches!(stmt.kind, Sk::Expect { .. } | Sk::Let { .. });
        let place = if reads {
            self.ran.clone()
        } else if checks {
            self.at.clone()
        } else if let Some(known) = person.as_ref().and_then(|person| self.windows.get(person)) {
            known.clone()
        } else {
            let names = self.net.names().to_vec();
            names[self.net.roll.below(names.len())].clone()
        };
        if let Some(person) = person.filter(|person| person != "operator") {
            self.windows.insert(person, place.clone());
        }
        if reads {
            self.settle(&format!("the lines before line {line}"))?;
        } else if !checks {
            self.between()?;
        }
        let calls = !checks && !matches!(stmt.kind, Sk::Expect { .. } | Sk::Let { .. });
        if calls {
            self.at.clone_from(&place);
        }
        self.net.say(format!("line {line} at node {place}"));
        self.net.take_ran_on();
        self.lines += 1;
        self.net.node(&place).test.line = Some(self.lines);
        self.net.node(&place).test_line_seen(stmt, frame)?;
        if calls {
            self.ran = match self.net.take_ran_on() {
                Some(ran) => {
                    self.net.node(&place).ran_elsewhere(ran.logged);
                    ran.node
                }
                None => place.clone(),
            };
        }
        Ok(())
    }

    fn waits(&mut self, stmt: &St, frame: &mut Vec<Value>) -> bool {
        let ended = self.net.ended(self.lines);
        let mut node = self.net.node(&self.at);
        if let Some((outcome, logged)) = ended {
            node.line_ended(stmt, frame, outcome, logged);
        }
        node.line_waits()
    }
}

// The person a test's line is a window of: the session it opens or closes, or the one a call of it is made as.
fn person_of(stmt: &St) -> Option<String> {
    match &stmt.kind {
        Sk::Session { name, .. } | Sk::Close(name) => Some(name.to_string()),
        Sk::Call(call) | Sk::LetCall { call, .. } => call.as_.as_ref().map(ToString::to_string),
        _ => None,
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
        // The identities of each node are the seed's, by the node.
        let ids = |node: &str| Ids::Seeded(seed.wrapping_mul(31).wrapping_add(u32::from(node.as_bytes()[0])));
        // The steps of a run that held.
        let held = RefCell::new(Vec::new());
        let broke = self.with_values(test, seed, |mut frame| {
            let net = SimNetwork::new(&self.prog, &self.c, nodes, Random::new(seed), ids);
            let first = nodes[0].own.clone();
            let (at, ran, windows) = (first.clone(), first, HashMap::new());
            let mut run = OnNodes { net, at, ran, windows, line: Span::default(), lines: 0 };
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
        Ok(self.each(runs, from, |test, seed| {
            let ClusterRun { stopped, trace } = self.on_nodes(test, seed, &nodes);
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
