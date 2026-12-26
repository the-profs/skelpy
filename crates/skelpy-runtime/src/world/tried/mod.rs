//! A test for all the values of its kinds, `test "..." for all (n: Int) where n > 0 { ... }`: run with values that a
//! seed chooses (docs/spec/seed.md), and, when one of them breaks it, with smaller and smaller ones, so that what is said
//! is the smallest that was found to break it in the same way.

mod draws;
mod smallest;
mod values;

use super::compile::{Compiled, Ex, Scope as Locals};
use super::scope::Mode;
use super::simulate::Random;
use super::test::{SHOWN, Stopped, Tests};
use super::{Ids, Thrown, World};
use draws::Draws;
use skelpy_core::check::program::Program;
use skelpy_core::errors::Span;
use skelpy_core::syntax::ast::{Among, Expr, ExprKind, ForAll};
use skelpy_core::syntax::show::written_name;
use skelpy_core::value::Value;
use smallest::{Breaks, smallest};
use std::sync::Arc;
pub(super) use values::Known;
use values::{Maker, size};

/// How many times the values are chosen, for a seed whose first are none that the test is for.
const CHOSEN: usize = 1000;

/// Why a run of a test broke, and the steps that led there.
pub(super) type Broke = (Stopped, Vec<String>);

/// What a test is tried with.
#[derive(Debug)]
pub(crate) struct AllCode {
    values: Vec<OneOf>,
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

impl AllCode {
    /// What a test is tried with, each value read by those after it: the names it is known by are of the test's frame.
    pub(super) fn new(prog: &Program, all: &ForAll, code: &mut Compiled, scope: &mut Locals) -> AllCode {
        let values = all.values.iter().map(|one| {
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
        let where_ = all.where_.as_ref().map(|where_| (code.ex(where_, scope), where_.span.clone()));
        AllCode { values, where_, known: code.known(prog) }
    }

    // The values that a row of numbers makes, in the frame of the test; whether they are some that the test is for.
    fn choose(&self, draws: &mut Draws<'_>, world: &mut World, frame: &mut [Value]) -> Result<bool, (Span, Thrown)> {
        let mut read = |ex: &Ex, span: &Span, frame: &[Value]| {
            world.eval(ex, frame, Mode::Plain, &Value::None).map_err(|thrown| (span.clone(), thrown))
        };
        for (at, one) in self.values.iter().enumerate() {
            draws.value = at;
            let value = match &one.of {
                Of::Kind(maker) => maker.value(draws, &self.known),
                Of::Range(from, to) => {
                    let (from, to) = (read(from, &one.span, frame)?, read(to, &one.span, frame)?);
                    let (Value::Int(from), Value::Int(to)) = (from, to) else { return Ok(false) };
                    if from >= to {
                        return Ok(false);
                    }
                    Value::Int(between(from, to - 1, draws, &self.known))
                }
                Of::List(list) => {
                    let Value::List(items) = read(list, &one.span, frame)? else { return Ok(false) };
                    let Some(most) = items.len().checked_sub(1) else { return Ok(false) };
                    let nth = draws.number(most as u128, |random| random.up_to(most as u128));
                    let Some(item) = items.iter().nth(usize::try_from(nth).unwrap_or(most)) else { return Ok(false) };
                    item.clone()
                }
            };
            frame[usize::from(one.slot)] = value;
        }
        match &self.where_ {
            Some((where_, span)) => Ok(read(where_, span, frame)?.is_truthy()),
            None => Ok(true),
        }
    }

    // Why a run broke, with what the test was tried with before what was found: a line that says one of its values
    // again is left out.
    fn told(&self, (mut stopped, trace): Broke, frame: &[Value]) -> Broke {
        let values = self.values.iter().map(|one| (&one.name, frame[usize::from(one.slot)].reveal().written(SHOWN)));
        let (with, again): (Vec<String>, Vec<String>) =
            values.map(|(name, value)| (format!("with {name} = {value}"), format!("{name} is {value}"))).unzip();
        stopped.found.retain(|line| !again.contains(line));
        stopped.found.splice(0..0, with);
        (stopped, trace)
    }

    // That no choice was one that the test is for.
    fn none(&self) -> Broke {
        let first = self.values.first().map(|one| one.span.clone()).unwrap_or_default();
        let (span, why) = match &self.where_ {
            Some((_, span)) => (span.clone(), format!("this holds of none of the values chosen in {CHOSEN} tries")),
            None => (first, format!("a list here was empty in each of {CHOSEN} tries")),
        };
        let help =
            "help: choose the values where they hold, seats in 1..20, and leave to the where what holds between them";
        (Stopped { span, why, found: vec![help.into()] }, Vec::new())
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
    /// values of its kinds is run with those the seed chooses, and one that breaks is run again with smaller ones.
    pub(super) fn with_values(
        &self,
        test: usize,
        seed: u32,
        run: impl Fn(Vec<Value>) -> Option<Broke>,
    ) -> Option<Broke> {
        let code = &self.c.tests[test];
        let mut frame = vec![Value::None; code.slots];
        let Some(all) = &code.all else { return run(frame) };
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
                    let broke = (world.why_stopped(&span, thrown), Vec::new());
                    return Some(all.told(broke, &frame));
                }
            }
        }
        let Some((row, parts)) = chosen else { return Some(all.none()) };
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
        let (broke, frame) = found.broke;
        Some(all.told(broke, &frame))
    }
}
