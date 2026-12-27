//! The tests of a program (docs/reference.md, "Tests"): each runs on a world of its own, line by line, and after
//! each line every invariant of the program holds. A test that stops says where, what the line read, and what the calls
//! before it came to.

use super::awaited::Ended;
use super::call::Kept;
use super::compile::{Compiled, End, Ex, Looked, Sk, St};
use super::scope::Mode;
use super::tenant::Given;
use super::tried::{Chosen, Narrow};
use super::{Ids, Outcome, Thrown, World};
use crate::THREAD_STACK;
use skelpy_core::check::program::Program;
use skelpy_core::errors::Span;
use skelpy_core::syntax::show::{around_any, quoted};
use skelpy_core::value::apart::apart;
use skelpy_core::value::{Held, Value};
use std::collections::HashSet;
use std::fmt;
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
    /// The line of an effect that a call stopped at, or that refused it, when the call is why.
    pub at: Option<Span>,
}

/// A test that did not hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    /// Its name.
    pub test: String,
    /// Why it stopped.
    pub stopped: Stopped,
}

/// What the tests of a program came to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ran {
    /// Those that did not hold, in their order.
    pub failed: Vec<Failed>,
    /// Those that held with few of the values that were chosen for them.
    pub narrow: Vec<Narrow>,
}

/// A call that a line of a test made: where, of which effect, how it ended, and what the server's log said of it.
#[derive(Clone, Debug)]
pub(crate) struct Called {
    pub(crate) span: Span,
    pub(crate) effect: String,
    // The number it is known by while it waits, in a simulation, and what its line names.
    pub(crate) line: Option<u64>,
    pub(crate) named: Option<Named>,
    pub(crate) items: Items,
    pub(crate) outcome: Outcome,
    pub(crate) detail: Vec<String>,
    // The line of its effect that stopped it, or refused it.
    pub(crate) at: Option<Span>,
    // Whether a line of the test said how it ended, as one must of a call that was not done.
    pub(crate) said: bool,
}

/// The name of a line that makes a call, `let id = open()`: its place in the frame, and how it is written.
#[derive(Clone, Debug)]
pub(crate) struct Named {
    pub(crate) slot: u16,
    pub(crate) name: Arc<str>,
}

/// A way in which a call before a line of a test ended, as the line says it, `done or reject "too low"`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    Done,
    Failed(String),
    // With these texts, one after another, and any other between two of them.
    Refused(Vec<String>),
}

/// A call of a line of a test, or of an effect, with all that it is given, which was read before it is made.
#[derive(Clone)]
pub(crate) struct Ready {
    pub(crate) span: Span,
    pub(crate) effect: Arc<str>,
    pub(crate) as_: Arc<str>,
    pub(crate) args: Vec<Value>,
    // Who makes it, when that is not the window; and the organisation the line names.
    pub(crate) caller: Option<Value>,
    pub(crate) given: Given,
    // The gate whose message makes it, with the key it came with.
    pub(crate) gate: Option<(Arc<str>, String)>,
    // What its line names.
    pub(crate) named: Option<Named>,
    pub(crate) items: Items,
}

/// The items that a call of `at once` is for, of each `for` around its line, by their names.
pub(crate) type Items = Vec<(Arc<str>, Value)>;

/// A call that a line of `at once` makes, with the frame of its turn when it is of a `for`.
pub(crate) struct AtOnce<'a> {
    pub(crate) line: &'a St,
    pub(crate) frame: Option<Vec<Value>>,
    pub(crate) items: Items,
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
    /// The calls the last line that made one made: one, or those of `at once`.
    pub(crate) called: Vec<Called>,
    /// What the blocks the line is in say of it.
    pub(crate) posed: Posed,
    /// The number of the call that is made, in a simulation, by which it is known once it ends: a call there waits off
    /// the world for what it asks, as a server's does. None where a call is answered at once.
    pub(crate) line: Option<u64>,
    /// What the calls that ended hold of their queues, until their answers are sent.
    pub(crate) kept: Vec<Kept>,
    /// The time the calls of `at once` that are made began at: the clock moves a second with the first of them, and not
    /// with the others, which are made at the same moment.
    pub(crate) at_once: Option<i64>,
    /// Whether its lines are measured, and nothing is held between them that a server does not hold.
    pub(crate) measured: bool,
    /// The line of an effect that the last call which was not done stopped at, or that refused it.
    pub(crate) stopped_at: Option<Span>,
    /// The messages that were not sent again since an `expect` last held, each as the next one that does not hold says
    /// it: what a program sends twice under one key goes once, and a test that waits for the second is told why.
    pub(crate) unsent: Vec<String>,
}

impl Testing {
    /// What a server that started again keeps of it, which is what the test knows and not what the server held.
    pub(crate) fn again(&self) -> Testing {
        let Testing { called, posed, line, kept: _, at_once, measured, stopped_at, unsent } = self;
        Testing {
            called: called.clone(),
            posed: posed.clone(),
            line: *line,
            kept: Vec::new(),
            at_once: *at_once,
            measured: *measured,
            stopped_at: stopped_at.clone(),
            unsent: unsent.clone(),
        }
    }
}

impl fmt::Display for Way {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Way::Done => f.write_str("done"),
            Way::Failed(name) => write!(f, "failure {name}"),
            Way::Refused(texts) => write!(f, "reject {}", around_any(texts.iter().map(|text| quoted(text)))),
        }
    }
}

impl Way {
    fn is_of(&self, called: &Called) -> bool {
        match (self, &called.outcome) {
            (Way::Done, outcome) => outcome.ok() && !called.unread(),
            (Way::Failed(name), Outcome::Failed(failure)) => name == failure,
            (Way::Refused(texts), Outcome::Rejected(said)) => says(texts, said),
            _ => false,
        }
    }
}

// Whether a text is these, one after another, with any other between two of them.
fn says(texts: &[String], said: &str) -> bool {
    let [first, between @ .., last] = texts else { return texts.iter().any(|text| text == said) };
    let Some(mut rest) = said.strip_prefix(first.as_str()).and_then(|rest| rest.strip_suffix(last.as_str())) else {
        return false;
    };
    between.iter().all(|text| {
        let at = rest.find(text.as_str());
        rest = at.map_or("", |at| &rest[at + text.len()..]);
        at.is_some()
    })
}

// What a value that is a text says.
fn said_by(text: &Value) -> String {
    if let Value::Text(text) = text { text.to_string() } else { String::new() }
}

// The tag of what a name holds of a call that was not done, which no program can write.
const NOT_DONE: &str = "not done";

/// Whether a line of a test may read what a name holds.
///
/// # Errors
/// What the name is of was not done, so there is nothing to read, and it is no `none` of the program.
pub(crate) fn was_done(held: &Value) -> Result<(), Thrown> {
    match held {
        Value::Held(held) if &**held.tag() == NOT_DONE => Err(Thrown::Error(said_by(&held.values()[0]))),
        _ => Ok(()),
    }
}

impl Called {
    /// What the line's name holds, once the call ended: what it gave, or that it was not done.
    pub(crate) fn names(&self, frame: &mut [Value]) {
        let Some(Named { slot, name }) = &self.named else { return };
        frame[usize::from(*slot)] = match &self.outcome {
            Outcome::Done(gave) => gave.clone(),
            Outcome::Waiting => Value::None,
            Outcome::Rejected(_) | Outcome::Failed(_) => {
                let why = format!("{name} holds nothing, since {}", self.ended(|gave| gave.written(SHOWN)));
                Value::Held(Held::new(NOT_DONE.into(), std::iter::once(Value::text(why))))
            }
        };
    }

    // Whether it gave an `err` that its line lets go.
    fn unread(&self) -> bool {
        self.named.is_none() && matches!(self.outcome, Outcome::Done(Value::Err(_)))
    }

    // How it ended, what it gave said by `written`.
    fn ended(&self, written: impl Fn(&Value) -> String) -> String {
        let name = &self.effect;
        match &self.outcome {
            Outcome::Done(gave @ Value::Err(_)) => format!("{name} gave {}", written(gave)),
            Outcome::Done(_) => format!("{name} was done"),
            Outcome::Rejected(text) => format!("{name} was refused: reject {}", quoted(text)),
            Outcome::Failed(failure) => format!("{name} failed: {failure}"),
            Outcome::Waiting => format!("{name} waits"),
        }
    }

    // The item of each `for` that it was made for, `with bid = 10`.
    fn with(&self, written: impl Fn(&Value) -> String) -> Vec<String> {
        self.items.iter().map(|(name, item)| format!("with {name} = {}", written(item))).collect()
    }

    fn on_line(&self, written: impl Fn(&Value) -> String) -> String {
        let mut place = vec![format!("line {}", self.span.line)];
        place.extend(self.with(&written));
        format!("{}: {}", place.join(", "), self.ended(written))
    }
}

/// The longest a value is shown.
const SHOWN: usize = 200;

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

    /// Each test run. One for all the values of its kinds is run with those of the first seeds, so it finds the same each
    /// time, `runs` of them when that is said, and one for each of some with every one of them.
    #[must_use]
    pub fn run(&self, ids: Ids, runs: Option<u32>) -> Ran {
        let tests = &self.c.tests;
        let once = |at: usize| -> Option<Stopped> {
            let frame = tests[at].with.is_none().then(|| vec![Value::None; tests[at].slots])?;
            self.world(ids).run_test(at, frame).err()
        };
        let mut narrow = Vec::new();
        let mut many = |at: usize| -> Option<Stopped> {
            let runs = tests[at].with.as_ref()?.runs(self, at, runs);
            let chosen = Chosen::default();
            let broke = first_of(runs, |nth| {
                let seed = 1 + u32::try_from(nth).unwrap_or(u32::MAX - 1);
                let run = |frame| Some((self.world(Ids::Seeded(seed)).run_test(at, frame).err()?, Vec::new()));
                self.with_values(at, seed, &chosen, run)
            });
            if let Some((_, (stopped, _))) = broke {
                return Some(stopped);
            }
            self.chosen(at, &chosen).map(|one| narrow.extend(one)).err()
        };
        // Each test of one run on its own, and each of many on every processor.
        let ran = side_by_side(tests.len(), once).into_iter().enumerate();
        let ran = ran.map(|(at, stopped)| stopped.or_else(|| many(at))).zip(tests);
        let failed = ran.filter_map(|(stopped, test)| Some(Failed { test: test.name.clone(), stopped: stopped? }));
        Ran { failed: failed.collect(), narrow }
    }

    // A world for a test: it reaches no system of the program, and says nothing on standard error.
    pub(super) fn world(&self, ids: Ids) -> World {
        let mut world = World::made(self.prog.clone(), self.c.clone(), ids, ids.origin(), None);
        world.outside.of_a_test();
        world.logs.echo = false;
        world
    }
}

/// A value as the program writes it, a record with its fields in the order it declares them, cut past `most` bytes.
pub(super) fn written_in(prog: &Program, value: &Value, most: usize) -> String {
    let declared = |name: &str| {
        let fields = prog.record(name).map(|record| record.fields.iter().map(|field| field.name.clone()).collect());
        fields.unwrap_or_default()
    };
    value.reveal().written_by(most, &declared)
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
        let ran = self.run_stmts(&test.body, &mut frame, "test", &Value::None, Mode::Test);
        let end = test.body.last().map_or_else(Span::default, |stmt| stmt.span.clone());
        ran.and_then(|()| self.all_said()).map_err(|thrown| self.why_stopped(&end, thrown))
    }

    /// Whether every invariant holds after a line of a test.
    ///
    /// # Errors
    /// The first that does not, with what it reads.
    pub(crate) fn holds_after(&mut self, line: &St) -> Result<(), Thrown> {
        if self.test.measured {
            return Ok(());
        }
        self.holds().map_err(|broken| broken.after(&format!("line {}", line.span.line)))
    }

    /// Why a test stopped at a line, with what the server's log said since it began.
    pub(crate) fn why_stopped(&mut self, line: &Span, thrown: Thrown) -> Stopped {
        let mut stopped = match thrown {
            Thrown::Stopped(stopped) => *stopped,
            other => Stopped { span: line.clone(), why: other.said().to_string(), found: Vec::new(), at: None },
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
            let written = self.shown(&value);
            if written != **shown {
                found.push(format!("{shown} is {written}"));
            }
        }
        found
    }

    /// A value that a line of a test read, as the program writes it, cut when it is long.
    pub(crate) fn shown(&self, value: &Value) -> String {
        written_in(&self.prog, value, SHOWN)
    }

    /// Where the two sides of an `==` that does not hold come apart, when they are longer than an eye compares.
    pub(crate) fn come_apart(&mut self, a: &Ex, b: &Ex, frame: &[Value], caller: &Value) -> Option<String> {
        let a = self.eval(a, frame, Mode::Expect, caller).ok()?;
        let b = self.eval(b, frame, Mode::Expect, caller).ok()?;
        let long = |value: &Value| value.reveal().written(BY_EYE).len() > BY_EYE;
        if long(&a) || long(&b) {
            Some(format!("they differ: {}", apart(&a, &b, |part| self.shown(part))?))
        } else {
            None
        }
    }

    /// What the log of the node that ran the last call said of it, when that was another node.
    pub(crate) fn ran_elsewhere(&mut self, logged: Vec<String>) {
        if let Some(called) = self.test.called.last_mut() {
            called.detail.extend(logged);
        }
    }

    /// The calls of a line of a test begin, those of `at_once` or one alone, after which no line says how those before
    /// them ended.
    pub(crate) fn begin_calls(&mut self, at_once: bool) {
        self.test.called.clear();
        self.test.at_once = at_once.then_some(self.st.time);
    }

    /// The calls of a line of a test have ended, whichever was made first.
    pub(crate) fn end_calls(&mut self) {
        self.test.called.sort_by_key(|called| (called.span.line, called.span.col));
        self.test.at_once = None;
    }

    /// Whether the last call was refused as busy, which its line does not hear of then: it is made again.
    pub(crate) fn not_taken(&mut self) -> bool {
        let last = self.test.called.pop_if(|called| matches!(&called.outcome, Outcome::Failed(why) if why == "busy"));
        last.is_some()
    }

    /// Whether a call of a line waits for its answer.
    pub(crate) fn line_waits(&self) -> bool {
        self.test.called.iter().any(|called| matches!(called.outcome, Outcome::Waiting))
    }

    /// The call of a line, by its number, which waited, has ended here, with what the server's log said of it, and what it
    /// gave is what its line names. Not when another node made it.
    pub(crate) fn line_ended(&mut self, frame: &mut [Value], ended: &Ended) {
        let Some(called) = self.test.called.iter_mut().find(|called| called.line == Some(ended.line)) else { return };
        called.outcome = ended.outcome.clone();
        called.detail.extend(ended.logged.iter().cloned());
        called.at.clone_from(&ended.at);
        called.names(frame);
    }

    /// Before a line of a test that does not say how a call before it ended: each was done, and gave no `err`.
    ///
    /// # Errors
    /// A call that was refused or failed, or gave an `err`, which the test did not say, at its own line.
    pub(crate) fn all_said(&mut self) -> Result<(), Thrown> {
        let of_a_block = self.test.called.len() > 1;
        let at = if of_a_block { "after the block" } else { "on the next line" };
        // Which call of a block is refused may depend on which came first.
        let or = |way: &Way| if of_a_block { format!(", or expect done or {way} of them all") } else { String::new() };
        let prog = self.prog.clone();
        let written = |value: &Value| written_in(&prog, value, SHOWN);
        let not_done = |called: &&mut Called| !called.said && (!called.outcome.ok() || called.unread());
        let Some(called) = self.test.called.iter_mut().find(not_done) else { return Ok(()) };
        let help = match &called.outcome {
            Outcome::Rejected(text) => {
                let way = Way::Refused(vec![text.clone()]);
                format!("say so {at}: expect {way}{}", or(&way))
            }
            Outcome::Failed(failure) => {
                let way = Way::Failed(failure.clone());
                format!("say so {at}: expect {way}{}", or(&way))
            }
            Outcome::Waiting => return Ok(()),
            Outcome::Done(gave) => {
                format!(
                    "name what it gives, let gave = {}(...), and say so: expect gave == {}",
                    called.effect,
                    written(gave)
                )
            }
        };
        called.said = true;
        let mut found = called.with(written);
        found.extend(called.detail.iter().cloned());
        found.push(format!("help: if it should, {help}"));
        Err(Thrown::stopped(&called.span, called.ended(written), found).by(called.at.as_ref()))
    }

    /// The ways in which a line, `expect done or reject "too low"`, says that a call before it ended.
    pub(crate) fn ways_of(&mut self, ends: &[End], frame: &[Value]) -> Result<Vec<Way>, Thrown> {
        let way = |end: &End| {
            Ok(match end {
                End::Done => Way::Done,
                End::Failure(name) => Way::Failed(name.clone()),
                End::Refused(texts) => Way::Refused(texts.clone()),
                End::RefusedWith(texts) => {
                    let said = |text| Ok(said_by(&self.eval(text, frame, Mode::Expect, &Value::None)?));
                    Way::Refused(texts.iter().map(said).collect::<Result<_, Thrown>>()?)
                }
            })
        };
        ends.iter().map(way).collect()
    }

    /// A line that says how the call before it ended, or one of those that were made at once. One that says `done` too
    /// is of every call that no line before said so of, since which of them was done may depend on which came first.
    ///
    /// # Errors
    /// When that is not so, with how each ended.
    pub(crate) fn ended_so(&mut self, span: &Span, ways: &[Way]) -> Result<(), Thrown> {
        let prog = self.prog.clone();
        let of_every = ways.contains(&Way::Done);
        let is_so = |called: &Called| ways.iter().any(|way| way.is_of(called));
        let mut unsaid: Vec<&mut Called> = self.test.called.iter_mut().filter(|called| !called.said).collect();
        if of_every && !unsaid.is_empty() && unsaid.iter().all(|called| is_so(called)) {
            for called in unsaid {
                called.said = true;
            }
            return Ok(());
        }
        if !of_every && let Some(called) = unsaid.iter_mut().find(|called| is_so(called)) {
            called.said = true;
            return Ok(());
        }
        unsaid.retain(|called| !(of_every && is_so(called)));
        let (mut found, at) = (Vec::new(), unsaid.first().and_then(|called| called.at.clone()));
        for called in unsaid {
            called.said = true;
            found.push(called.on_line(|value| written_in(&prog, value, SHOWN)));
            found.append(&mut called.detail);
        }
        if found.is_empty() {
            found.push("no call before it".to_string());
        }
        let ways: Vec<String> = ways.iter().map(ToString::to_string).collect();
        Err(Thrown::stopped(span, format!("expected {}", ways.join(" or ")), found).by(at.as_ref()))
    }

    /// Whether this line may run: a line of a test after a call that was not done says how it ended.
    pub(crate) fn may_run(&mut self, stmt: &St) -> Result<(), Thrown> {
        if matches!(stmt.kind, Sk::ExpectEnd(_)) { Ok(()) } else { self.all_said() }
    }

    /// A call that a line of a test makes, with what it is given, `bid(10) as anna`.
    pub(crate) fn said_call(&self, call: &Ready) -> String {
        let args = call.args.iter().map(|arg| written_in(&self.prog, arg, BY_EYE)).collect::<Vec<_>>().join(", ");
        let by = match &call.gate {
            Some((gate, _)) => format!(" from {gate}"),
            None if &*call.as_ == "test" => String::new(),
            None => format!(" as {}", call.as_),
        };
        format!("{}({args}){by}", call.effect)
    }

    /// What stopped a turn of a `for` of a test, with the item it was of.
    pub(crate) fn in_a_turn(&self, mut thrown: Thrown, name: &str, item: &Value) -> Thrown {
        if let Thrown::Stopped(stopped) = &mut thrown {
            stopped.found.insert(0, format!("with {name} = {}", self.shown(item)));
        }
        thrown
    }
}

impl Thrown {
    pub(crate) fn stopped(span: &Span, why: String, found: Vec<String>) -> Thrown {
        Thrown::Stopped(Box::new(Stopped { span: span.clone(), why, found, at: None }))
    }

    /// The same, with the line of an effect that is why.
    fn by(mut self, at: Option<&Span>) -> Thrown {
        if let Thrown::Stopped(stopped) = &mut self {
            stopped.at = at.cloned();
        }
        self
    }

    /// The same, with what ran last when an invariant was found not to hold.
    pub(crate) fn after(mut self, what: &str) -> Thrown {
        if let Thrown::Stopped(stopped) = &mut self {
            stopped.found.push(format!("after {what}"));
        }
        self
    }
}
