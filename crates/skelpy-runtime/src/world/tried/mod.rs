//! What a test is tried with. One for each of some values, `test "..." for each (n in [1, 4]) { ... }`, is run with every
//! one of them, as a bench is measured with each. One for all the values of its kinds, `test "..." for all (n: Int)
//! where n > 0 { ... }`, is run with values that a seed chooses (docs/spec/seed.md), and, when one of them breaks it,
//! with smaller and smaller ones, so that what is said is the smallest that was found to break it in the same way.

mod draws;
mod known;
mod range;
mod smallest;
mod values;

use super::compile::{Compiled, Ex, Scope as Locals, TestCode};
use super::scope::Mode;
use super::simulate::Random;
use super::test::{Stopped, Tests, written_in};
use super::{Ids, Thrown, World};
use draws::{Draws, Part, Put};
use known::{Known, Sort};
use skelpy_core::check::program::Program;
use skelpy_core::errors::Span;
use skelpy_core::syntax::ast::{Among, Expr, ExprKind, TriedWith};
use skelpy_core::syntax::show::written_name;
use skelpy_core::value::Value;
use smallest::{Breaks, smallest};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use values::Maker;

/// How many times the values are chosen, for a seed whose first are none that the test is for.
const CHOSEN: usize = 1000;

/// How many of these times something that the program writes is put in one of them.
const PUT: usize = 20;

/// How many runs a test for all the values of its kinds has when nothing says how many, and at most, when what its
/// lines write takes more to be tried in turn.
const RUNS: usize = 100;
const RUNS_MOST: usize = 1000;

/// The longest that a value which breaks a test is written, since it is one to run the test with again.
const WRITTEN: usize = 10_000;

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
    // What the program writes, looked for once it is run.
    known: OnceLock<Turns>,
}

/// What the program of a test writes, and each value of the test with each of what its lines write that it has a place
/// for: a seed after another, one of these is tried.
#[derive(Debug)]
struct Turns {
    known: Known,
    // The place of the value, and of what is written among those of the known.
    turns: Vec<(usize, usize)>,
}

/// How many times the values of a test were chosen in all of its runs, and how many of them were some that it is for.
#[derive(Debug, Default)]
pub(super) struct Chosen {
    made: AtomicU64,
    kept: AtomicU64,
}

/// A test whose `where` leaves out most of the values that are chosen, so those that it is run with are few, or small.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Narrow {
    /// The test.
    pub test: String,
    /// Its `where`.
    pub span: Span,
    /// How many times its values were chosen.
    pub made: u64,
    /// How many of them were some that it is for.
    pub kept: u64,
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
    // From one value up to another, without a list of them all.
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
        WithCode { values, each: with.each.then(OnceLock::new), where_, known: OnceLock::new() }
    }

    /// How many runs try it, `asked` when they choose its values: when that is not said, as many as try each of what its
    /// lines write once.
    pub(super) fn runs(&self, tests: &Tests, test: usize, asked: Option<u32>) -> usize {
        if self.each.is_some() {
            // One that stops as its values are worked out is a run that says so.
            return self.rows(tests).map_or(1, <[_]>::len);
        }
        let turns = || (2 * self.known(tests, test).turns.len()).clamp(RUNS, RUNS_MOST);
        asked.map_or_else(turns, |asked| asked as usize)
    }

    fn known(&self, tests: &Tests, test: usize) -> &Turns {
        self.known.get_or_init(|| {
            let known = Known::of(&tests.prog, &tests.prog.items[tests.prog.tests[test]]);
            let ranges = self.sorts(tests, &known);
            let holds = |at: usize, sort: Sort| match &self.values[at].of {
                Of::Kind(maker) => maker.holds(sort),
                Of::Range(..) => ranges[at] == Some(sort),
                Of::List(_) => false,
            };
            let near = known.near.iter().enumerate();
            let all = near.flat_map(|(said, one)| (0..self.values.len()).map(move |at| (at, said, one.sort())));
            let turns = all.filter(|(at, _, sort)| holds(*at, *sort)).map(|(at, said, _)| (at, said)).collect();
            Turns { known, turns }
        })
    }

    // What the values of each range can stand for, as the first that a seed chooses of it does: what a range is of is
    // known once its ends are worked out.
    fn sorts(&self, tests: &Tests, known: &Known) -> Vec<Option<Sort>> {
        let mut sorts = vec![None; self.values.len()];
        let mut world = tests.world(Ids::Seeded(1));
        let mut random = Random::of_values(1);
        for _ in 0..PUT {
            let mut frame = vec![Value::None; usize::from(self.values.last().map_or(0, |one| one.slot + 1))];
            // One that cannot be worked out stops a run of the test, which says why.
            let _ = self.choose(&mut Draws::of_seed(&mut random, None), known, &mut world, &mut frame);
            for (sort, one) in sorts.iter_mut().zip(&self.values) {
                *sort = sort.or_else(|| range::sort_of(&frame[usize::from(one.slot)]));
            }
            if sorts.iter().zip(&self.values).all(|(sort, one)| sort.is_some() || !matches!(one.of, Of::Range(..))) {
                break;
            }
        }
        sorts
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
                return Err(self.told(&tests.prog, world.why_stopped(&span, thrown), &frame));
            }
            if rows.kept.is_empty() { Err(self.none(0)) } else { Ok(rows.kept) }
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
    fn choose<'d>(
        &'d self,
        draws: &mut Draws<'d>,
        known: &'d Known,
        world: &mut World,
        frame: &mut [Value],
    ) -> Result<bool, (Span, Thrown)> {
        for (at, one) in self.values.iter().enumerate() {
            draws.value = at;
            let value = match &one.of {
                Of::Kind(maker) => maker.value(draws, known),
                Of::Range(from, to) => {
                    let (from, to) = (read(world, from, &one.span, frame)?, read(world, to, &one.span, frame)?);
                    let Some(value) = range::between(&from, &to, draws, known) else { return Ok(false) };
                    value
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

    /// Each value in a frame, by its name, as the program writes it: of a frame that ends before some, those before them.
    pub(super) fn named(&self, prog: &Program, frame: &[Value]) -> Vec<(String, String)> {
        let named = |one: &OneOf| {
            let value = frame.get(usize::from(one.slot))?;
            Some((one.name.clone(), written_in(prog, value, WRITTEN)))
        };
        self.values.iter().map_while(named).collect()
    }

    /// Why a run broke, with what it was tried with before what was found: a line that says one of its values again is
    /// left out.
    pub(super) fn told(&self, prog: &Program, mut stopped: Stopped, frame: &[Value]) -> Stopped {
        let values = self.named(prog, frame).into_iter();
        let (with, again): (Vec<String>, Vec<String>) =
            values.map(|(name, value)| (format!("with {name} = {value}"), format!("{name} is {value}"))).unzip();
        stopped.found.retain(|line| !again.contains(line));
        stopped.found.splice(0..0, with);
        stopped
    }

    // That none of so many choices was one that the test is for, or that `for each` goes through nothing.
    fn none(&self, made: u64) -> Stopped {
        let first = self.values.first().map(|one| one.span.clone()).unwrap_or_default();
        if self.each.is_some() {
            let (span, why) = match &self.where_ {
                Some((_, span)) => (span.clone(), "this holds of none of the values, so nothing is tried"),
                None => (first, "a list or a range here is empty, so nothing is tried"),
            };
            return Stopped { span, why: why.into(), found: Vec::new(), at: None };
        }
        let (span, why) = match &self.where_ {
            Some((_, span)) => (span.clone(), format!("this holds of none of the values chosen in {made} tries")),
            None => (first, format!("a list or a range here was empty in each of {made} tries")),
        };
        let help = "help: choose the values where they hold, seats in 1..20, or make one that holds of another on the \
                    first line of the test, let sorted = rows.sort()";
        Stopped { span, why, found: vec![help.into()], at: None }
    }
}

impl Tests {
    /// What the choices of all the runs of a test came to: that it was never run, as none of its values are some that
    /// it is for, or that most of them are not.
    pub(super) fn chosen(&self, test: usize, chosen: &Chosen) -> Result<Option<Narrow>, Stopped> {
        let code = &self.c.tests[test];
        let Some(with) = code.with.as_ref().filter(|with| with.each.is_none()) else { return Ok(None) };
        let (made, kept) = (chosen.made.load(Ordering::Relaxed), chosen.kept.load(Ordering::Relaxed));
        if made > 0 && kept == 0 {
            return Err(with.none(made));
        }
        let where_ = with.where_.as_ref().filter(|_| kept * 10 < made);
        Ok(where_.map(|(_, span)| Narrow { test: code.name.clone(), span: span.clone(), made, kept }))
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

// Whether two runs broke in the same way: at the same line, of the test and of the call that was not done, for a reason
// of the same words, whatever values it names. So a smaller value that breaks the test in another way is not taken for
// the one that is looked for.
fn is_alike(one: &Stopped, other: &Stopped) -> bool {
    // Where the line of the program is known, what a text says is as that line makes it, of whatever values.
    let is_known = one.at.is_some();
    let words = |why: &str| -> String {
        let read = why.split('"').step_by(if is_known { 2 } else { 1 }).flat_map(str::chars);
        read.filter(|c| c.is_alphabetic() || c.is_whitespace()).collect()
    };
    one.span == other.span && one.at == other.at && words(&one.why) == words(&other.why)
}

impl Tests {
    /// What breaks a test with a seed: `run` goes through its lines, from the frame it is given. A test for all the
    /// values of its kinds is run with those the seed chooses, counted in `chosen`, and one that breaks is run again with
    /// smaller ones. One for each of some is run with those whose turn it is, the first with the seed 1.
    pub(super) fn with_values(
        &self,
        test: usize,
        seed: u32,
        chosen: &Chosen,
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
            return Some((all.told(&self.prog, stopped, &frame), trace));
        }
        // The values are worked out in a world that no line of the test runs in.
        let mut world = self.world(Ids::Seeded(seed));
        let known = all.known(self, test);
        let draws = match all.draw(seed, known, chosen, &mut world, &mut frame) {
            // A seed whose values are none that the test is for tries nothing, as others may.
            Ok(draws) => draws?,
            Err((stopped, before)) => return Some((all.told(&self.prog, stopped, &frame[..before]), Vec::new())),
        };
        let broke = (run(frame.clone())?, frame.clone());
        let first = broke.0.0.clone();
        let found = smallest(Breaks { row: draws.0, parts: draws.1, broke }, |row| {
            let mut draws = Draws::of_row(row);
            let is_for = all.choose(&mut draws, &known.known, &mut world, &mut frame).unwrap_or(false);
            let broke = if is_for { run(frame.clone()) } else { None }?;
            is_alike(&first, &broke.0).then(|| Breaks {
                row: draws.row,
                parts: draws.parts,
                broke: (broke, frame.clone()),
            })
        });
        let ((stopped, trace), frame) = found.broke;
        Some((all.told(&self.prog, stopped, &frame), trace))
    }
}

// The numbers that a seed chose, with their parts.
type Drawn = (Vec<u128>, Vec<Part>);

impl WithCode {
    // The values of a seed, in the frame: none when no choice of it was one that the test is for. When one cannot be
    // worked out, why, and how much of the frame is before it.
    fn draw(
        &self,
        seed: u32,
        known: &Turns,
        chosen: &Chosen,
        world: &mut World,
        frame: &mut [Value],
    ) -> Result<Option<Drawn>, (Stopped, usize)> {
        // Every other seed has one of its values hold something that the program writes, each in its turn.
        let turn = (seed as usize / 2).checked_sub(1).filter(|_| seed.is_multiple_of(2) && !known.turns.is_empty());
        let put = turn.map(|turn| {
            let (value, said) = known.turns[turn % known.turns.len()];
            Put { value, said: &known.known.near[said], at: None }
        });
        let mut random = Random::of_values(seed);
        for nth in 0..CHOSEN {
            let mut put = put.filter(|_| nth < PUT);
            let mut choose = |random: &mut Random, put: Option<Put<'_>>, frame: &mut [Value]| {
                let mut draws = Draws::of_seed(random, put);
                let is_for = self.choose(&mut draws, &known.known, world, frame);
                match is_for {
                    Ok(is_for) => Ok((is_for, draws.places, (draws.row, draws.parts))),
                    Err((span, thrown)) => {
                        let before = self.values.get(draws.value).map_or(frame.len(), |one| usize::from(one.slot));
                        Err((world.why_stopped(&span, thrown), before))
                    }
                }
            };
            // The places that can hold it are counted first, and the same numbers are then taken again up to one of them.
            if let Some(put) = &mut put {
                let mut again = random.clone();
                let places = choose(&mut again, Some(*put), frame)?.1;
                put.at = Some(random.clone().below(places));
            }
            let (is_for, _, drawn) = choose(&mut random, put, frame)?;
            chosen.made.fetch_add(1, Ordering::Relaxed);
            if is_for {
                chosen.kept.fetch_add(1, Ordering::Relaxed);
                return Ok(Some(drawn));
            }
        }
        Ok(None)
    }
}
