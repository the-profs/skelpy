//! What a test is tried with. One for each of some values, `test "..." for each (n in [1, 4]) { ... }`, is run with every
//! one of them, as a bench is measured with each. One for all the values of its kinds, `test "..." for all (n: Int)
//! where n > 0 { ... }`, is run with values that a seed chooses (docs/spec/seed.md), and, when one of them breaks it,
//! with smaller and smaller ones, so that what is said is the smallest that was found to break it in the same way.

mod draws;
mod smallest;
mod values;

use super::compile::{Compiled, Ex, Scope as Locals, TestCode};
use super::scope::Mode;
use super::simulate::Random;
use super::test::{SHOWN, Stopped, Tests};
use super::{Ids, Thrown, World};
use draws::Draws;
use skelpy_core::check::program::Program;
use skelpy_core::errors::Span;
use skelpy_core::syntax::ast::{Among, Expr, ExprKind, TriedWith};
use skelpy_core::syntax::show::written_name;
use skelpy_core::value::Value;
use smallest::{Breaks, smallest};
use std::sync::{Arc, OnceLock};
pub(super) use values::Known;
use values::{Maker, size};

/// How many times the values are chosen, for a seed whose first are none that the test is for.
const CHOSEN: usize = 1000;

/// The most values that `for each` goes through, those that its where leaves out among them.
const EACH_MOST: usize = 100_000;

/// Why a run of a test broke, and the steps that led there.
pub(super) type Broke = (Stopped, Vec<String>);

/// What a test is tried with.
#[derive(Debug)]
pub(crate) struct WithCode {
    values: Vec<OneOf>,
    // Of `for each`, the frames of its runs, each with its values, worked out the first time they are asked for.
    each: Option<OnceLock<Result<Vec<Vec<Value>>, Stopped>>>,
    // What holds of them, and where it is written.
    where_: Option<(Ex, Span)>,
    known: Arc<Known>,
}

/// A value of a test: its name, its place, and where it is written.
#[derive(Debug)]
struct OneOf {
    name: String,
    slot: u16,
    span: Span,
    of: Of,
}

#[derive(Debug)]
enum Of {
    Kind(Maker),
    // From one number up to another, without a list of them all.
    Range(Ex, Ex),
    List(Ex),
}

impl WithCode {
    /// What a test is tried with, each value read by those after it: the names it is known by are of the test's frame.
    pub(super) fn new(prog: &Program, with: &TriedWith, code: &mut Compiled, scope: &mut Locals) -> WithCode {
        let values = with.values.iter().map(|one| {
            let of = match &one.of {
                Among::Kind(kind) => Of::Kind(Maker::new(prog, kind)),
                Among::List(Expr { kind: ExprKind::Range { from, to }, .. }) => {
                    Of::Range(code.ex(from, scope), code.ex(to, scope))
                }
                Among::List(list) => Of::List(code.ex(list, scope)),
            };
            OneOf { name: written_name(&one.name).into(), slot: scope.bind(&one.name), span: one.span.clone(), of }
        });
        let values = values.collect();
        let where_ = with.where_.as_ref().map(|where_| (code.ex(where_, scope), where_.span.clone()));
        WithCode { values, each: with.each.then(OnceLock::new), where_, known: code.known(prog) }
    }

    /// How many runs try it, `many` when they choose its values.
    pub(super) fn runs(&self, tests: &Tests, many: usize) -> usize {
        // One that stops as its values are worked out is a run that says so.
        self.each.as_ref().map_or(many, |_| self.rows(tests).map_or(1, <[_]>::len))
    }

    // The frames of the runs of `for each`, in the order its lists are, the last going round first.
    fn rows(&self, tests: &Tests) -> Result<&[Vec<Value>], Stopped> {
        let Some(each) = &self.each else { return Ok(&[]) };
        let made = each.get_or_init(|| {
            let mut world = tests.world(Ids::Seeded(1));
            // A name of the lines of the test is written before it is read.
            let mut frame = vec![Value::None; usize::from(self.values.last().map_or(0, |one| one.slot + 1))];
            let mut rows = Rows { left: EACH_MOST, kept: Vec::new() };
            if let Err((span, thrown)) = self.go_through(0, &mut world, &mut frame, &mut rows) {
                return Err(self.told(world.why_stopped(&span, thrown), &frame));
            }
            if rows.kept.is_empty() { Err(self.none()) } else { Ok(rows.kept) }
        });
        made.as_ref().map(Vec::as_slice).map_err(Clone::clone)
    }

    // The rows with each of the values from one on, those before it in the frame. When one cannot be worked out, the frame
    // ends before it.
    fn go_through(
        &self,
        at: usize,
        world: &mut World,
        frame: &mut Vec<Value>,
        rows: &mut Rows,
    ) -> Result<(), (Span, Thrown)> {
        let Some(one) = self.values.get(at) else {
            if self.is_for(world, frame)? {
                rows.kept.push(frame.clone());
            }
            return Ok(());
        };
        let slot = usize::from(one.slot);
        let mut with = |value: Value, frame: &mut Vec<Value>, world: &mut World| {
            let Some(left) = rows.left.checked_sub(1) else {
                frame.clear();
                let why = format!("for each goes through {EACH_MOST} values at most, and here are more");
                let help = "help: for all chooses some of the values instead of going through every one".to_string();
                return Err((one.span.clone(), Thrown::stopped(&one.span, why, vec![help])));
            };
            rows.left = left;
            frame[slot] = value;
            self.go_through(at + 1, world, frame, rows)
        };
        let read = |ex: &Ex, frame: &mut Vec<Value>, world: &mut World| {
            read(world, ex, &one.span, frame).inspect_err(|_| frame.truncate(slot))
        };
        match &one.of {
            Of::Kind(_) => unreachable!("the values of `for each` are of lists, as the parser reads them"),
            Of::Range(from, to) => {
                let (from, to) = (read(from, frame, world)?, read(to, frame, world)?);
                let (Value::Int(from), Value::Int(to)) = (from, to) else { return Ok(()) };
                (from..to).try_for_each(|value| with(Value::Int(value), frame, world))
            }
            Of::List(list) => {
                let Value::List(items) = read(list, frame, world)? else { return Ok(()) };
                items.iter().try_for_each(|value| with(value.clone(), frame, world))
            }
        }
    }

    // Whether the values in a frame are some that the test is for.
    fn is_for(&self, world: &mut World, frame: &[Value]) -> Result<bool, (Span, Thrown)> {
        match &self.where_ {
            Some((where_, span)) => Ok(read(world, where_, span, frame)?.is_truthy()),
            None => Ok(true),
        }
    }

    // The values that a row of numbers makes, in the frame of the test; whether they are some that the test is for.
    fn choose(&self, draws: &mut Draws<'_>, world: &mut World, frame: &mut [Value]) -> Result<bool, (Span, Thrown)> {
        for (at, one) in self.values.iter().enumerate() {
            draws.value = at;
            let value = match &one.of {
                Of::Kind(maker) => maker.value(draws, &self.known),
                Of::Range(from, to) => {
                    let (from, to) = (read(world, from, &one.span, frame)?, read(world, to, &one.span, frame)?);
                    let (Value::Int(from), Value::Int(to)) = (from, to) else { return Ok(false) };
                    if from >= to {
                        return Ok(false);
                    }
                    Value::Int(between(from, to - 1, draws, &self.known))
                }
                Of::List(list) => {
                    let Value::List(items) = read(world, list, &one.span, frame)? else { return Ok(false) };
                    let Some(most) = items.len().checked_sub(1) else { return Ok(false) };
                    let nth = draws.number(most as u128, |random| random.up_to(most as u128));
                    let Some(item) = items.iter().nth(usize::try_from(nth).unwrap_or(most)) else { return Ok(false) };
                    item.clone()
                }
            };
            frame[usize::from(one.slot)] = value;
        }
        draws.value = self.values.len();
        self.is_for(world, frame)
    }

    /// Each value in a frame, by its name, as a program writes it: of a frame that ends before some, those before them.
    pub(super) fn named(&self, frame: &[Value]) -> Vec<(String, String)> {
        let named = |one: &OneOf| {
            let value = frame.get(usize::from(one.slot))?;
            Some((one.name.clone(), value.reveal().written(SHOWN)))
        };
        self.values.iter().map_while(named).collect()
    }

    /// Why a run broke, with what it was tried with before what was found: a line that says one of its values again is
    /// left out.
    pub(super) fn told(&self, mut stopped: Stopped, frame: &[Value]) -> Stopped {
        let values = self.named(frame).into_iter();
        let (with, again): (Vec<String>, Vec<String>) =
            values.map(|(name, value)| (format!("with {name} = {value}"), format!("{name} is {value}"))).unzip();
        stopped.found.retain(|line| !again.contains(line));
        stopped.found.splice(0..0, with);
        stopped
    }

    // That no choice was one that the test is for, or that `for each` goes through nothing.
    fn none(&self) -> Stopped {
        let first = self.values.first().map(|one| one.span.clone()).unwrap_or_default();
        if self.each.is_some() {
            let (span, why) = match &self.where_ {
                Some((_, span)) => (span.clone(), "this holds of none of the values, so nothing is tried"),
                None => (first, "a list here is empty, so nothing is tried"),
            };
            return Stopped { span, why: why.into(), found: Vec::new() };
        }
        let (span, why) = match &self.where_ {
            Some((_, span)) => (span.clone(), format!("this holds of none of the values chosen in {CHOSEN} tries")),
            None => (first, format!("a list here was empty in each of {CHOSEN} tries")),
        };
        let help =
            "help: choose the values where they hold, seats in 1..20, and leave to the where what holds between them";
        Stopped { span, why, found: vec![help.into()] }
    }
}

// The values that `for each` goes through, and how many more it may.
struct Rows {
    left: usize,
    kept: Vec<Vec<Value>>,
}

// What chooses a value, worked out from those before it.
fn read(world: &mut World, ex: &Ex, span: &Span, frame: &[Value]) -> Result<Value, (Span, Thrown)> {
    world.eval(ex, frame, Mode::Plain, &Value::None).map_err(|thrown| (span.clone(), thrown))
}

impl TestCode {
    /// The frame of each run with one of the values of `for each`, or of the one run when nothing is said.
    pub(super) fn frames(&self, tests: &Tests) -> Result<Vec<Vec<Value>>, Stopped> {
        let frame = |mut row: Vec<Value>| {
            row.resize(self.slots, Value::None);
            row
        };
        let Some(with) = &self.with else { return Ok(vec![frame(Vec::new())]) };
        Ok(with.rows(tests)?.iter().cloned().map(frame).collect())
    }
}

// A number of a range: any of it most of the time, and else one that is near 0, at an end, or named by the program.
fn between(least: i64, most: i64, draws: &mut Draws<'_>, known: &Known) -> i64 {
    let (least, most) = (i128::from(least), i128::from(most));
    let value = draws.whole(least, most, |random| match random.below(4) {
        0 => {
            let size = i128::try_from(size(random, least.unsigned_abs().max(most.unsigned_abs()), known.wholes()));
            let size = size.unwrap_or(i128::MAX);
            if least < 0 && random.below(2) == 0 { -size } else { size }
        }
        _ => least.saturating_add_unsigned(random.up_to(most.abs_diff(least))),
    });
    i64::try_from(value).unwrap_or_default()
}

// Whether two runs broke in the same way: at the same line, for a reason of the same words, whatever values it names.
// So a smaller value that breaks the test in another way is not taken for the one that is looked for.
fn is_alike(one: &Stopped, other: &Stopped) -> bool {
    let words = |why: &str| -> String {
        let unquoted = why.split('"').step_by(2).flat_map(str::chars);
        unquoted.filter(|c| c.is_alphabetic() || c.is_whitespace()).collect()
    };
    one.span == other.span && words(&one.why) == words(&other.why)
}

impl Tests {
    /// What breaks a test with a seed: `run` goes through its lines, from the frame it is given. A test for all the
    /// values of its kinds is run with those the seed chooses, and one that breaks is run again with smaller ones. One
    /// for each of some is run with those whose turn it is, the first with the seed 1.
    pub(super) fn with_values(
        &self,
        test: usize,
        seed: u32,
        run: impl Fn(Vec<Value>) -> Option<Broke>,
    ) -> Option<Broke> {
        let code = &self.c.tests[test];
        let mut frame = vec![Value::None; code.slots];
        let Some(all) = &code.with else { return run(frame) };
        if all.each.is_some() {
            let rows = match all.rows(self) {
                Ok(rows) => rows,
                Err(stopped) => return Some((stopped, Vec::new())),
            };
            let row = &rows[(seed as usize + rows.len() - 1) % rows.len()];
            frame[..row.len()].clone_from_slice(row);
            let (stopped, trace) = run(frame.clone())?;
            return Some((all.told(stopped, &frame), trace));
        }
        // The values are worked out in a world that no line of the test runs in.
        let mut world = self.world(Ids::Seeded(seed));
        let mut random = Random::of_values(seed);
        let mut chosen = None;
        for _ in 0..CHOSEN {
            let mut draws = Draws::of_seed(&mut random);
            match all.choose(&mut draws, &mut world, &mut frame) {
                Ok(false) => {}
                Ok(true) => {
                    chosen = Some((draws.row, draws.parts));
                    break;
                }
                Err((span, thrown)) => {
                    let chosen = all.values.get(draws.value).map_or(frame.len(), |one| usize::from(one.slot));
                    return Some((all.told(world.why_stopped(&span, thrown), &frame[..chosen]), Vec::new()));
                }
            }
        }
        let Some((row, parts)) = chosen else { return Some((all.none(), Vec::new())) };
        let broke = (run(frame.clone())?, frame.clone());
        let first = broke.0.0.clone();
        let found = smallest(Breaks { row, parts, broke }, |row| {
            let mut draws = Draws::of_row(row);
            let is_for = all.choose(&mut draws, &mut world, &mut frame).unwrap_or(false);
            let broke = if is_for { run(frame.clone()) } else { None }?;
            is_alike(&first, &broke.0).then(|| Breaks {
                row: draws.row,
                parts: draws.parts,
                broke: (broke, frame.clone()),
            })
        });
        let ((stopped, trace), frame) = found.broke;
        Some((all.told(stopped, &frame), trace))
    }
}
