//! The tests of a program (docs/spec/semantics.md, "Tests"): each runs on a world of its own, line by line, and after
//! each line every invariant of the program holds.

use super::scope::Mode;
use super::{Ids, Thrown, World};
use skelpy_core::check::program::Program;
use skelpy_core::value::Value;
use std::sync::Arc;

impl World {
    /// The tests of a program, each run on a world of its own: what failed, each as `name: why`.
    #[must_use]
    pub fn run_tests(prog: &Arc<Program>, ids: Ids) -> Vec<String> {
        let mut failures = Vec::new();
        let tests = World::new(prog.clone(), ids).c.tests.len();
        for at in 0..tests {
            let mut world = World::new(prog.clone(), ids);
            if let Err(why) = world.run_test(at) {
                let name = &world.c.tests[at].name;
                failures.push(format!("{name}: {why}"));
            }
        }
        failures
    }

    // A test, line by line, with every invariant held after each.
    fn run_test(&mut self, at: usize) -> Result<(), String> {
        let c = self.c.clone();
        let test = &c.tests[at];
        let mut frame = vec![Value::None; test.slots];
        for stmt in &test.body {
            self.run_stmt(stmt, &mut frame, "test", &Value::None, Mode::Test).map_err(|thrown| thrown_text(&thrown))?;
            if let Some(broken) = self.broken_invariant() {
                return Err(format!("{broken}, after line {}", stmt.line));
            }
        }
        Ok(())
    }

    /// The first invariant that does not hold of the state now, said as it is written; none when they all hold.
    pub fn broken_invariant(&mut self) -> Option<String> {
        let c = self.c.clone();
        for (rule, text) in &c.invariants {
            match self.eval(rule, &[], Mode::Test, &Value::None) {
                Ok(held) if held.is_truthy() => {}
                Ok(_) => return Some(format!("invariant {text} does not hold")),
                Err(thrown) => return Some(format!("invariant {text} could not be read: {}", thrown_text(&thrown))),
            }
        }
        None
    }
}

pub(crate) fn thrown_text(thrown: &Thrown) -> String {
    thrown.said().to_string()
}
