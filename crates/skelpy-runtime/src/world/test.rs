//! The tests of a program (docs/reference.md, "Tests"): each runs on a world of its own, line by line, and after
//! each line every invariant of the program holds. A test that stops says where, what the line read, and what the calls
//! before it came to.

use super::call::Kept;
use super::compile::{Compiled, Ex, Looked, Sk, St};
use super::scope::Mode;
use super::{Ids, Outcome, Thrown, World};
use crate::THREAD_STACK;
use skelpy_core::check::program::Program;
use skelpy_core::errors::Span;
use skelpy_core::syntax::show::quoted;
use skelpy_core::value::Value;
use skelpy_core::value::apart::apart;
use std::collections::HashSet;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Why a test stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stopped {
    /// The line that does not hold.
    pub span: Span,
    /// What it asks that is not so.
    pub why: String,
    /// What was found: the values the line read, how the call before it ended, and what the server's log said.
    pub found: Vec<String>,
}

/// A test that did not hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    /// Its name.
    pub test: String,
    /// Why it stopped.
    pub stopped: Stopped,
}

/// The last call a line of a test made: where, of which effect, how it ended, and what the server's log said of it.
#[derive(Clone, Debug)]
pub(crate) struct Called {
    pub(crate) span: Span,
    pub(crate) effect: String,
    pub(crate) outcome: Outcome,
    pub(crate) detail: Vec<String>,
    // Whether it gave an `err` that its line lets go.
    pub(crate) unread: bool,
    // Whether a line of the test said how it ended, as one must of a call that was not done.
    pub(crate) said: bool,
}

/// What a block of a test says of the lines in it: the queues that are full, `queue stock full { ... }`, and the gate
/// whose message makes their calls, with the key it came with, `gate stripe key "evt_1" { ... }`.
#[derive(Clone, Debug, Default)]
pub(crate) struct Posed {
    pub(crate) full: HashSet<String>,
    pub(crate) gate: Option<(Arc<str>, String)>,
}

/// What the lines of a test keep of its world between them.
#[derive(Debug, Default)]
pub(crate) struct Testing {
    /// The last call a line made.
    pub(crate) called: Option<Called>,
    /// What the blocks the line is in say of it.
    pub(crate) posed: Posed,
    /// The number of the line that runs, in a simulation, by which its call is known once it ends: a call there waits off
    /// the world for what it asks, as a server's does. None where a call is answered at once.
    pub(crate) line: Option<u64>,
    /// What the call of the last line holds of its queue, until its answer is sent.
    pub(crate) kept: Kept,
}

impl Testing {
    /// What a server that started again keeps of it, which is what the test knows and not what the server held.
    pub(crate) fn again(&self) -> Testing {
        let Testing { called, posed, line, kept: _ } = self;
        Testing { called: called.clone(), posed: posed.clone(), line: *line, kept: Kept::default() }
    }
}

impl Called {
    fn ended(&self) -> String {
        let name = &self.effect;
        match &self.outcome {
            Outcome::Done(gave @ Value::Err(_)) => format!("{name} gave {}", gave.written(SHOWN)),
            Outcome::Done(_) => format!("{name} was done"),
            Outcome::Rejected(text) => format!("{name} was refused: reject {}", quoted(text)),
            Outcome::Failed(failure) => format!("{name} failed: {failure}"),
            Outcome::Waiting => format!("{name} waits"),
        }
    }

    fn on_line(&self) -> String {
        format!("line {}: {}", self.span.line, self.ended())
    }
}

/// How many values a test for all of them is run with when nothing says how many: those of the seeds from 1.
const VALUES: u32 = 100;

/// The longest a value is shown.
pub(super) const SHOWN: usize = 200;

/// The longest that two values are told apart by eye.
const BY_EYE: usize = 80;

/// The most lines of the server's log said of a test that stopped.
const LOGGED: usize = 5;

/// The tests of a program, whose code is made once for all of their runs. Each run is of a world of its own, so the runs
/// take every processor, and what they find is the same as of one after another.
pub struct Tests {
    pub(super) prog: Arc<Program>,
    pub(super) c: Arc<Compiled>,
}

impl Tests {
    /// The tests of a program.
    #[must_use]
    pub fn of(prog: &Arc<Program>) -> Tests {
        Tests { prog: prog.clone(), c: Arc::new(Compiled::new(prog)) }
    }

    /// Each test run: those that did not hold, in their order. One for all the values of its kinds is run with those of
    /// the first seeds, so it finds the same each time.
    #[must_use]
    pub fn run(&self, ids: Ids) -> Vec<Failed> {
        let tests = &self.c.tests;
        let once = |at: usize| -> Option<Stopped> {
            let frame = tests[at].all.is_none().then(|| vec![Value::None; tests[at].slots])?;
            self.world(ids).run_test(at, frame).err()
        };
        let many = |at: usize| -> Option<Stopped> {
            tests[at].all.as_ref()?;
            let (_, (stopped, _)) = first_of(VALUES as usize, |nth| {
                let seed = 1 + u32::try_from(nth).unwrap_or(u32::MAX - 1);
                let run = |frame| Some((self.world(Ids::Seeded(seed)).run_test(at, frame).err()?, Vec::new()));
                self.with_values(at, seed, run)
            })?;
            Some(stopped)
        };
        // Each test of one run on its own, and each of many on every processor.
        let ran = side_by_side(tests.len(), once).into_iter().enumerate();
        let ran = ran.map(|(at, stopped)| stopped.or_else(|| many(at))).zip(tests);
        ran.filter_map(|(stopped, test)| Some(Failed { test: test.name.clone(), stopped: stopped? })).collect()
    }

    // A world for a test: it reaches no system of the program, and says nothing on standard error.
    pub(super) fn world(&self, ids: Ids) -> World {
        let mut world = World::made(self.prog.clone(), self.c.clone(), ids, ids.origin(), None);
        world.outside.of_a_test();
        world.logs.echo = false;
        world
    }
}

// What `run` gives for each number below `count`, in their order, worked out by as many threads as run at once.
fn side_by_side<T: Send>(count: usize, run: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let taken = || {
        let mut out = Vec::new();
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            if at >= count {
                return out;
            }
            out.push((at, run(at)));
        }
    };
    let mut all = on_each_processor(count, &taken).into_iter().flatten().collect::<Vec<_>>();
    all.sort_unstable_by_key(|(at, _)| *at);
    all.into_iter().map(|(_, out)| out).collect()
}

/// The first number below `count` for which `run` gives something, and that: what those before it gave is known, and
/// those after it are left, as if they ran one after another.
pub(super) fn first_of<T: Send>(count: usize, run: impl Fn(usize) -> Option<T> + Sync) -> Option<(usize, T)> {
    let (next, end) = (AtomicUsize::new(0), AtomicUsize::new(count));
    let look = || {
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            if at >= end.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(found) = run(at) {
                end.fetch_min(at, Ordering::Relaxed);
                return Some((at, found));
            }
        }
    };
    on_each_processor(count, &look).into_iter().flatten().min_by_key(|(at, _)| *at)
}

// What a piece of work gives on each thread that may run at once, on this one alone when there is one thing to do.
fn on_each_processor<T: Send>(count: usize, work: &(impl Fn() -> T + Sync)) -> Vec<T> {
    let threads = std::thread::available_parallelism().map_or(1, NonZeroUsize::get).min(count);
    if threads <= 1 {
        return vec![work()];
    }
    std::thread::scope(|scope| {
        let made: Vec<_> = (0..threads)
            .filter_map(|_| std::thread::Builder::new().stack_size(THREAD_STACK).spawn_scoped(scope, work).ok())
            .collect();
        // A machine that gives no thread more runs them here.
        if made.is_empty() {
            return vec![work()];
        }
        let ended = made.into_iter().map(std::thread::ScopedJoinHandle::join);
        ended.map(|out| out.unwrap_or_else(|panic| std::panic::resume_unwind(panic))).collect()
    })
}

impl World {
    // A test, line by line, with every invariant held after each, from a frame that holds what it is tried with.
    fn run_test(&mut self, at: usize, mut frame: Vec<Value>) -> Result<(), Stopped> {
        let c = self.c.clone();
        let test = &c.tests[at];
        for stmt in &test.body {
            self.run_stmt(stmt, &mut frame, "test", &Value::None, Mode::Test)
                .map_err(|thrown| self.why_stopped(&stmt.span, thrown))?;
            let held = self.holds().map_err(|broken| broken.after(&format!("line {}", stmt.span.line)));
            held.map_err(|broken| self.why_stopped(&stmt.span, broken))?;
        }
        let end = test.body.last().map_or_else(Span::default, |stmt| stmt.span.clone());
        self.all_said().map_err(|unsaid| self.why_stopped(&end, unsaid))
    }

    /// Why a test stopped at a line, with what the server's log said since it began.
    pub(crate) fn why_stopped(&mut self, line: &Span, thrown: Thrown) -> Stopped {
        let mut stopped = match thrown {
            Thrown::Stopped(stopped) => *stopped,
            other => Stopped { span: line.clone(), why: other.said().to_string(), found: Vec::new() },
        };
        let logged = std::mem::take(&mut self.logs.lines);
        let from = logged.len().saturating_sub(LOGGED);
        stopped.found.extend(logged.into_iter().skip(from).map(|line| format!("the log says: {line}")));
        stopped
    }

    /// Whether every invariant holds of the state now.
    ///
    /// # Errors
    /// The first that does not, with what it reads.
    pub(crate) fn holds(&mut self) -> Result<(), Thrown> {
        let c = self.c.clone();
        for rule in &c.invariants {
            match self.eval(&rule.ex, &[], Mode::Test, &Value::None) {
                Ok(held) if held.is_truthy() => {}
                Ok(_) => {
                    let found = self.look(&rule.looked, &[], Mode::Test, &Value::None);
                    return Err(Thrown::stopped(&rule.span, format!("invariant {} does not hold", rule.text), found));
                }
                Err(thrown) => {
                    let why = format!("invariant {} could not be read: {}", rule.text, thrown.said());
                    return Err(Thrown::stopped(&rule.span, why, Vec::new()));
                }
            }
        }
        Ok(())
    }

    /// What the values a condition reads are, each `stock is 2`.
    pub(crate) fn look(&mut self, looked: &[Looked], frame: &[Value], mode: Mode, caller: &Value) -> Vec<String> {
        let mut found = Vec::new();
        for Looked { ex, shown } in looked {
            // One that stops, as a row that is not there, is what the line itself says.
            let Ok(value) = self.eval(ex, frame, mode, caller) else { continue };
            // A tag, `Open`, is written as what it is.
            let written = value.reveal().written(SHOWN);
            if written != **shown {
                found.push(format!("{shown} is {written}"));
            }
        }
        found
    }

    /// Where the two sides of an `==` that does not hold come apart, when they are longer than an eye compares.
    pub(crate) fn come_apart(&mut self, a: &Ex, b: &Ex, frame: &[Value], caller: &Value) -> Option<String> {
        let a = self.eval(a, frame, Mode::Expect, caller).ok()?;
        let b = self.eval(b, frame, Mode::Expect, caller).ok()?;
        let long = |value: &Value| value.reveal().written(BY_EYE).len() > BY_EYE;
        if long(&a) || long(&b) { Some(format!("they differ: {}", apart(&a, &b, SHOWN)?)) } else { None }
    }

    /// What the log of the node that ran the last call said of it, when that was another node.
    pub(crate) fn ran_elsewhere(&mut self, logged: Vec<String>) {
        if let Some(called) = &mut self.test.called {
            called.detail.extend(logged);
        }
    }

    /// Whether the call the last line made waits for its answer.
    pub(crate) fn line_waits(&self) -> bool {
        self.test.called.as_ref().is_some_and(|called| matches!(called.outcome, Outcome::Waiting))
    }

    /// The call of a line that waited has ended, and the line does what it does with the answer of one that ends at once;
    /// with what the server's log said of it.
    pub(crate) fn line_ended(&mut self, stmt: &St, frame: &mut [Value], outcome: Outcome, logged: Vec<String>) {
        if let Some(called) = &mut self.test.called {
            called.outcome = outcome.clone();
            called.detail.extend(logged);
        }
        self.keep_gave(stmt, frame, outcome.gave(), Mode::Test);
    }

    /// Before a line of a test that does not say how the call before it ended: that call was done, and gave no `err`.
    ///
    /// # Errors
    /// A call that was refused or failed, or gave an `err`, which the test did not say, at its own line.
    pub(crate) fn all_said(&mut self) -> Result<(), Thrown> {
        let Some(called) = self.test.called.as_mut().filter(|called| !called.said) else { return Ok(()) };
        let help = match &called.outcome {
            Outcome::Rejected(text) => format!("say so on the next line: expect reject {}", quoted(text)),
            Outcome::Failed(failure) => format!("say so on the next line: expect failure {failure}"),
            Outcome::Done(gave) if called.unread => {
                format!(
                    "name what it gives, let gave = {}(...), and say so: expect gave == {}",
                    called.effect,
                    gave.written(SHOWN)
                )
            }
            _ => return Ok(()),
        };
        called.said = true;
        let mut found = called.detail.clone();
        found.push(format!("help: if it should, {help}"));
        Err(Thrown::stopped(&called.span, called.ended(), found))
    }

    /// A line that says how the call before it ended, `expect reject "text"` or `expect failure name`.
    ///
    /// # Errors
    /// When it did not end so, with how it did.
    pub(crate) fn ended_so(&mut self, span: &Span, want: &str, so: impl Fn(&Outcome) -> bool) -> Result<(), Thrown> {
        let mut found = Vec::new();
        match self.test.called.as_mut().filter(|called| !called.said) {
            Some(called) => {
                called.said = true;
                if so(&called.outcome) {
                    return Ok(());
                }
                found.push(called.on_line());
                found.extend(called.detail.clone());
            }
            None => found.push("no call before it".to_string()),
        }
        Err(Thrown::stopped(span, format!("expected {want}"), found))
    }

    /// Whether this line may run: a line of a test after a call that was not done says how it ended.
    pub(crate) fn may_run(&mut self, stmt: &St) -> Result<(), Thrown> {
        if matches!(stmt.kind, Sk::ExpectFailure(_) | Sk::ExpectReject(_)) { Ok(()) } else { self.all_said() }
    }
}

impl Thrown {
    pub(crate) fn stopped(span: &Span, why: String, found: Vec<String>) -> Thrown {
        Thrown::Stopped(Box::new(Stopped { span: span.clone(), why, found }))
    }

    /// The same, with what ran last when an invariant was found not to hold.
    pub(crate) fn after(mut self, what: &str) -> Thrown {
        if let Thrown::Stopped(stopped) = &mut self {
            stopped.found.push(format!("after {what}"));
        }
        self
    }
}
