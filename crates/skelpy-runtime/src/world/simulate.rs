//! `skelpy test --simulate` (docs/spec/seed.md): each test of a program run many times, each time with what a server
//! meets between the lines of a test, chosen by a seed: messages delayed and delivered in another order, a message
//! delivered twice, the clock moving on, and the server stopping and starting again from its log between two commits.
//! After each step every invariant of the program must hold; before each `expect`, the messages that can be delivered
//! are, so a test checks what the program ends in and not the order it got there. A seed that breaks a rule is said
//! with the steps that led there, and the same seed replays them.

use super::compile::{Compiled, Sk, St};
use super::scope::Mode;
use super::{Ids, Thrown, World};
use skelpy_core::check::program::Program;
use skelpy_core::log::event::Crossing;
use skelpy_core::log::outbox::JobId;
use skelpy_core::value::{Value, codec};
use std::sync::Arc;

/// So many deliveries at most before an expect, for a program whose messages never end.
const SETTLE: usize = 10_000;

/// A test a seed breaks: why, and the steps that led there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Broken {
    /// The seed.
    pub seed: u32,
    /// Why it broke.
    pub reason: String,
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

    /// The next number, at least 0 and below 1.
    pub fn roll(&mut self) -> f64 {
        let mut state = self.0;
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        self.0 = state;
        f64::from(state) / 4_294_967_296.0
    }

    // A whole number at least 0 and below `n`.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    fn below(&mut self, n: usize) -> usize {
        (self.roll() * n as f64).floor() as usize
    }
}

/// A run that stopped: why.
struct Failure(String);

impl From<Thrown> for Failure {
    fn from(thrown: Thrown) -> Failure {
        Failure(thrown.said().to_string())
    }
}

/// A test run with a seed.
struct Run {
    world: World,
    roll: Random,
    trace: Vec<String>,
}

impl Run {
    fn holds(&mut self, after: &str) -> Result<(), Failure> {
        match self.world.broken_invariant() {
            Some(broken) => Err(Failure(format!("{broken}, after {after}"))),
            None => Ok(()),
        }
    }

    // The state as bytes, to see that a message delivered again changed none of it.
    fn state(&self) -> Vec<Vec<u8>> {
        self.world.st.shared.iter().map(|value| codec::encode(value).unwrap_or_default()).collect()
    }

    // One message that can be delivered now, and sometimes the same one again, which must change nothing.
    fn deliver_one(&mut self, twice: bool) -> Result<bool, Failure> {
        let heads = self.world.ready_heads();
        if heads.is_empty() {
            return Ok(false);
        }
        let (_, job) = heads[self.roll.below(heads.len())].clone();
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
                return Err(Failure(format!(
                    "{}, delivered twice by its key {}, changed the state the second time",
                    job.name, job.key
                )));
            }
        }
        Ok(true)
    }

    // What a server meets between two lines: each a chance, chosen by the seed.
    fn between(&mut self) -> Result<(), Failure> {
        let steps = self.roll.below(4);
        for _ in 0..steps {
            let pick = self.roll.roll();
            if pick < 0.55 {
                let twice = self.roll.roll() < 0.15;
                self.deliver_one(twice)?;
            } else if pick < 0.8 {
                // The clock moves on by up to a second; a test that holds a time says it with `at`.
                let ms = 1 + i64::try_from(self.roll.below(1000)).unwrap_or(0);
                self.world.advance(ms)?;
                self.trace.push(format!("the clock moves on {ms} ms"));
                self.holds("the clock moved on")?;
            } else {
                self.world = self.world.restarted();
                self.trace.push("the server stops and starts again from its log".into());
                self.holds("the server started again")?;
            }
        }
        Ok(())
    }

    // Before a check, every message that can be delivered is, in an order the seed chooses.
    fn settle(&mut self) -> Result<(), Failure> {
        for _ in 0..SETTLE {
            let twice = self.roll.roll() < 0.1;
            if !self.deliver_one(twice)? {
                return Ok(());
            }
        }
        Err(Failure(format!("the messages did not end after {SETTLE} deliveries")))
    }

    fn line(&mut self, stmt: &St, frame: &mut Vec<Value>) -> Result<(), Failure> {
        // `at 1.day { ... }` moves the clock, and its lines are lines of the test, with what happens between them.
        if let Sk::At { ms, body } = &stmt.kind {
            self.between()?;
            self.settle()?;
            self.world.advance(*ms)?;
            self.trace.push(format!("line {}: the clock moves on {ms} ms", stmt.line));
            self.holds(&format!("line {}", stmt.line))?;
            for inner in body {
                self.line(inner, frame)?;
            }
            return Ok(());
        }
        match &stmt.kind {
            // A check reads the answer of the call before it, which a stop of the server does not take away.
            Sk::Expect { .. } => self.settle()?,
            Sk::ExpectFailure(_) | Sk::ExpectReject(_) => {}
            _ => self.between()?,
        }
        self.trace.push(format!("line {}", stmt.line));
        self.world.run_stmt(stmt, frame, "test", &Value::None, Mode::Test)?;
        self.holds(&format!("line {}", stmt.line))
    }
}

impl World {
    /// The first message of each intention that is due, earliest intention first.
    pub(crate) fn ready_heads(&self) -> Vec<(JobId, Crossing)> {
        let outbox = &self.st.outbox;
        let mut heads: Vec<(JobId, Crossing)> = outbox
            .head_groups()
            .into_iter()
            .flat_map(|group| outbox.heads_of(group).iter().copied())
            .filter_map(|id| outbox.get(id).map(|job| (id, job.clone())))
            .filter(|(_, job)| job.kind != "forget" && job.at <= self.st.time)
            .collect();
        heads.sort_by(|a, b| a.1.intent.cmp(&b.1.intent).then(a.1.ord.cmp(&b.1.ord)));
        heads
    }

    /// A message delivered now, as the network of a server would deliver it: `duplicate` when it was taken already.
    pub(crate) fn step(&mut self, job: &Crossing) -> Result<&'static str, Thrown> {
        if self.st.outbox.with_key(&job.key).into_iter().all(|id| self.st.outbox.get(id) != Some(job)) {
            return Ok("duplicate");
        }
        let outer = self.delivery.running;
        self.delivery.running = true;
        let done = self.receive(job);
        self.delivery.running = outer;
        done
    }

    /// A test of a program run with a seed: what broke it, or nothing.
    #[must_use]
    pub fn simulate_test(prog: &Arc<Program>, test: usize, seed: u32) -> Option<Broken> {
        // The identities of the seed, so a replay hands out the same ones.
        let mut world = World::new(prog.clone(), Ids::Seeded(seed));
        world.delivery.auto = false;
        let c = world.c.clone();
        let code = &c.tests[test];
        let mut frame = vec![Value::None; code.slots];
        let mut run = Run { world, roll: Random::new(seed), trace: Vec::new() };
        let ran = code.body.iter().try_for_each(|stmt| run.line(stmt, &mut frame)).and_then(|()| run.settle());
        ran.err().map(|Failure(reason)| Broken { seed, reason, trace: run.trace })
    }

    /// Each test of a program `runs` times, from the seed `from`; a test stops at the first seed that breaks it.
    #[must_use]
    pub fn simulate(prog: &Arc<Program>, runs: u32, from: u32) -> Vec<Simulated> {
        let tests: Vec<String> = Compiled::names_of_tests(prog);
        tests
            .into_iter()
            .enumerate()
            .map(|(at, test)| {
                for i in 0..runs {
                    if let Some(broken) = World::simulate_test(prog, at, from + i) {
                        return Simulated { test, runs: i + 1, broken: Some(broken) };
                    }
                }
                Simulated { test, runs, broken: None }
            })
            .collect()
    }
}

impl Compiled {
    /// The names of a program's tests, in their order.
    pub(crate) fn names_of_tests(prog: &Program) -> Vec<String> {
        prog.tests
            .iter()
            .filter_map(|at| match &prog.item(*at).kind {
                skelpy_core::syntax::ast::ItemKind::Test(test) => Some(test.name.clone()),
                _ => None,
            })
            .collect()
    }
}
