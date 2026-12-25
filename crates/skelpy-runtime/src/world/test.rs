//! The tests of a program (docs/reference.md, "Tests"): each runs on a world of its own, line by line, and after
//! each line every invariant of the program holds. A test that stops says where, what the line read, and what the calls
//! before it came to.

use super::compile::{Looked, Sk, St};
use super::scope::Mode;
use super::{Ids, Outcome, Thrown, World};
use skelpy_core::check::program::Program;
use skelpy_core::errors::Span;
use skelpy_core::syntax::show::quoted;
use skelpy_core::value::Value;
use std::sync::Arc;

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
    // Whether a line of the test said how it ended, as one must of a call that was not done.
    pub(crate) said: bool,
}

impl Called {
    fn ended(&self) -> String {
        let name = &self.effect;
        match &self.outcome {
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

/// The longest a value is shown.
const SHOWN: usize = 200;

/// The most lines of the server's log said of a test that stopped.
const LOGGED: usize = 5;

impl World {
    /// The tests of a program, each run on a world of its own: those that did not hold.
    #[must_use]
    pub fn run_tests(prog: &Arc<Program>, ids: Ids) -> Vec<Failed> {
        let mut failures = Vec::new();
        let tests = World::new(prog.clone(), ids).c.tests.len();
        for at in 0..tests {
            let mut world = World::of_a_test(prog, ids);
            if let Err(stopped) = world.run_test(at) {
                failures.push(Failed { test: world.c.tests[at].name.clone(), stopped });
            }
        }
        failures
    }

    /// A world for a test: it reaches no system of the program, and says nothing on standard error.
    pub(crate) fn of_a_test(prog: &Arc<Program>, ids: Ids) -> World {
        let mut world = World::new(prog.clone(), ids);
        world.outside.of_a_test();
        world.logs.echo = false;
        world
    }

    // A test, line by line, with every invariant held after each.
    fn run_test(&mut self, at: usize) -> Result<(), Stopped> {
        let c = self.c.clone();
        let test = &c.tests[at];
        let mut frame = vec![Value::None; test.slots];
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

    /// What the log of the node that ran the last call said of it, when that was another node.
    pub(crate) fn ran_elsewhere(&mut self, logged: Vec<String>) {
        if let Some(called) = &mut self.called {
            called.detail.extend(logged);
        }
    }

    /// Before a line of a test that does not say how the call before it ended: that call was done.
    ///
    /// # Errors
    /// A call that was refused or failed, which the test did not say, at its own line.
    pub(crate) fn all_said(&mut self) -> Result<(), Thrown> {
        let Some(called) = self.called.as_mut().filter(|called| !called.said && !called.outcome.ok()) else {
            return Ok(());
        };
        called.said = true;
        let expect = match &called.outcome {
            Outcome::Rejected(text) => format!("reject {}", quoted(text)),
            Outcome::Failed(failure) => format!("failure {failure}"),
            _ => return Ok(()),
        };
        let mut found = called.detail.clone();
        found.push(format!("help: if it should, say so on the next line: expect {expect}"));
        Err(Thrown::stopped(&called.span, called.ended(), found))
    }

    /// A line that says how the call before it ended, `expect reject "text"` or `expect failure name`.
    ///
    /// # Errors
    /// When it did not end so, with how it did.
    pub(crate) fn ended_so(&mut self, span: &Span, want: &str, so: impl Fn(&Outcome) -> bool) -> Result<(), Thrown> {
        let mut found = Vec::new();
        match self.called.as_mut().filter(|called| !called.said) {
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
