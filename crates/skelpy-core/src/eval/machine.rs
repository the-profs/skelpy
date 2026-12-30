//! The virtual machine: it runs a function of the code on a frame of values, each name of the function and each value
//! it works out a place in the frame, and asks the hooks and the names for what the code does not hold. It counts what
//! it does in steps, a turn of a loop, a call, or an item an operation walks, and stops when it has taken all it had, so
//! no program, and nothing a program is sent, holds a server for good.

use super::code::{Code, Func, Op, Src};
use super::data::{in_zone, moments};
use super::library::{Bin, amounts, bin, decimals, joined, step};
use super::once::{Kept, Reads};
use super::read::{Known, ask_for, field_ref, is, read};
use super::{Hooks, Names, Stop};
use crate::bounds::{CALLS_DEEP, VALUES_HELD};
use crate::value::number::{Fixed, Float};
use crate::value::tree::Cursor;
use crate::value::{Shape, Value};
use std::sync::Arc;

/// A machine, which keeps its frames between runs so a run does not make them.
#[derive(Default)]
pub struct Machine {
    pub(super) frames: Vec<Value>,
    pub(super) gathered: Vec<(Vec<Value>, Vec<Value>)>,
    // The walks of the lists the loops being run go over, the innermost last.
    pub(super) walks: Vec<Cursor<u64, Value>>,
    // Where each pure being run goes back to.
    calls: Vec<Back>,
    // The loops being run each of whose rows asks another system by itself, the innermost last.
    tries: Vec<Tried>,
    // Where a run that stopped was: the operation it was at, by its function, and that of each call it was run by, the
    // innermost first (`stopped`); and whether lines a frame ran apart stopped, which say where for the frame.
    stops: Vec<(usize, usize)>,
    joined: bool,
    // For each place in the code that reads a field, the shape of the record it was last read of there and its place in
    // it: a loop over rows of one kind finds each field where it found it the row before, without comparing names. They
    // are of the code it ran last, by its serial, as are the shapes of the records it makes.
    pub(super) places: Vec<Known>,
    pub(super) shapes: Vec<Option<(i64, Arc<Shape>)>>,
    pub(super) copies: Vec<Option<Copied>>,
    // The values worked out once, each as it is kept, and what was read since one of them began to be worked out.
    pub(super) kept: Vec<Option<Kept>>,
    pub(super) reads: Option<Reads>,
    serial: u64,
    // The steps the hooks gave last, and those left of them.
    pub(super) given: u64,
    pub(super) left: u64,
    /// The steps it took since it was made.
    pub taken: u64,
}

/// The most places of frames, and of calls, a machine keeps between runs: a run that went deeper gives them back.
const KEPT: usize = 1 << 14;

// What a record written from another was last written from: its shape, which is of the version the record has, and where
// the fields the record says are in it.
#[derive(Clone)]
pub(super) struct Copied {
    pub(super) version: i64,
    pub(super) shape: Arc<Shape>,
    pub(super) places: Box<[usize]>,
}

// What a pure goes back to when it ends: the function that called it, where that one is in its operations and in the
// frames, and the place its value goes to.
#[derive(Clone, Copy)]
struct Back {
    func: usize,
    pc: usize,
    base: usize,
    walk: usize,
    dst: u16,
}

// A loop each of whose rows asks another system by itself (`Op::Tried`): the function it is in, how many pures, walks,
// and maps were being run and gathered when it began, where it goes on to its next row, and whether a row was left.
#[derive(Clone, Copy)]
struct Tried {
    at: At,
    calls: usize,
    walks: usize,
    gathers: usize,
    to: usize,
    left: bool,
}

// What a run reads: the code, the hooks, and the names.
pub(super) struct Run<'r> {
    pub(super) code: &'r Code,
    pub(super) hooks: &'r mut dyn Hooks,
    pub(super) names: &'r dyn Names,
}

// Where a run is: the function, where its frame starts, and where its walks do.
#[derive(Clone, Copy)]
pub(super) struct At {
    pub(super) func: usize,
    pub(super) base: usize,
    pub(super) walk: usize,
}

impl Machine {
    /// A machine.
    #[must_use]
    pub fn new() -> Machine {
        Machine::default()
    }

    /// The value of a function of the code given its arguments, in the order of its names.
    ///
    /// # Errors
    /// When the expression stops: a number outside 64 bits, a name no one gives, a hook that refuses.
    ///
    /// # Panics
    /// When the code is not of a function the code compiled, which is a mistake of the caller.
    pub fn run(
        &mut self,
        code: &Code,
        func: usize,
        args: impl IntoIterator<Item = Value>,
        hooks: &mut dyn Hooks,
        names: &dyn Names,
    ) -> Result<Value, Stop> {
        self.frames.clear();
        self.gathered.clear();
        self.walks.clear();
        self.calls.clear();
        self.tries.clear();
        self.stops.clear();
        self.joined = false;
        self.frames.shrink_to(KEPT);
        self.calls.shrink_to(KEPT);
        if self.serial != code.serial {
            self.places.clear();
            self.shapes.clear();
            self.copies.clear();
            self.kept.clear();
            self.serial = code.serial;
        }
        // The code grows as expressions are asked of it.
        self.places.resize(code.fields.len(), None);
        self.shapes.resize(code.records.len(), None);
        self.copies.resize(code.copies.len(), None);
        self.kept.resize_with(code.once.len(), || None);
        self.reads = None;
        let f = &code.funcs[func];
        // A parameter not given is none.
        self.frames.extend(args.into_iter().take(f.params));
        self.frames.resize(f.params, Value::None);
        self.frames.resize(f.slots, unwritten());
        self.given = hooks.steps();
        self.left = self.given;
        let mut run = Run { code, hooks, names };
        let ran = step(&mut self.left, u64::from(f.enters))
            .and_then(|()| self.exec(&mut run, At { func, base: 0, walk: 0 }, 0));
        self.spend(run.hooks);
        ran.map_err(|stop| self.said_where(code, stop))
    }

    // A mistake, with where the run was when it met it, when that was in a pure.
    #[cold]
    fn said_where(&self, code: &Code, stop: Stop) -> Stop {
        match stop {
            Stop::Said(why) => Stop::Said(why + &code.said_at(&self.stops)),
            Stop::Spent(_) => Stop::Spent(code.said_at(&self.stops)),
            stop => stop,
        }
    }

    // A run stops in a function, at the operation before `pc`: where it was is kept for the mistake to say, with the
    // call of each pure it was run by since `outer`, which nothing goes back to.
    #[cold]
    #[inline(never)]
    fn stopped(&mut self, stop: Stop, at: At, pc: usize, outer: usize) -> Stop {
        // Lines this frame ran apart that stopped said where, which is more than the operation that asked for them does.
        let said = std::mem::take(&mut self.joined);
        if matches!(stop, Stop::Said(_) | Stop::Spent(_)) {
            if !said {
                self.stops.push((at.func, pc.saturating_sub(1)));
            }
            let calls = self.calls.drain(outer..).rev();
            self.stops.extend(calls.map(|back| (back.func, back.pc.saturating_sub(1))));
        }
        stop
    }

    // A loop begins each of whose rows asks another system by itself, in the function being run.
    pub(super) fn tries_rows(&mut self, at: At, to: usize) {
        let (calls, walks, gathers) = (self.calls.len(), self.walks.len(), self.gathered.len());
        self.tries.push(Tried { at, calls, walks, gathers, to, left: false });
    }

    // That loop ended: a run that left a row of it waits for what the rows asked.
    pub(super) fn tried_all(&mut self) -> Result<(), Stop> {
        match self.tries.pop() {
            Some(Tried { left: true, .. }) => Err(Stop::Wait),
            _ => Ok(()),
        }
    }

    // An ask has no answer yet, in a row of a loop begun since `outer` whose rows each ask by themselves: the row is
    // left, with what was being run and gathered for it, and the run goes on with the next, at the place given. What
    // the rows after it ask is then asked with what this one did, and the loop waits at its end.
    #[cold]
    #[inline(never)]
    fn row_left(&mut self, stop: &Stop, outer: usize) -> Option<(At, usize)> {
        if !matches!(stop, Stop::Wait) || self.tries.len() <= outer {
            return None;
        }
        let tried = self.tries.last_mut()?;
        tried.left = true;
        let Tried { at, calls, walks, gathers, to, .. } = *tried;
        self.calls.truncate(calls);
        self.walks.truncate(walks);
        self.gathered.truncate(gathers);
        self.joined = false;
        Some((at, to))
    }

    // The lines of the function being run from one of its operations to their end, run apart for an operation that
    // asks for them: where they stop is where the function does.
    pub(super) fn run_from(&mut self, run: &mut Run, at: At, start: usize) -> Result<(), Stop> {
        let tries = self.tries.len();
        let ran = self.exec(run, at, start);
        // A loop whose rows ask that those lines began and left before its end is not gone on with after them.
        self.tries.truncate(tries);
        self.joined = ran.is_err();
        ran.map(drop)
    }

    // The hooks are told of the steps taken since they gave some.
    pub(super) fn spend(&mut self, hooks: &mut dyn Hooks) {
        let taken = self.given - self.left;
        self.given = self.left;
        self.taken += taken;
        hooks.spent(taken);
    }

    /// The value of a condition of the code given its arguments, and, when it holds, the values of the names it binds,
    /// in the order `Code::binds` names them.
    ///
    /// # Errors
    /// As `run`.
    ///
    /// # Panics
    /// As `run`.
    pub fn run_bound(
        &mut self,
        code: &Code,
        func: usize,
        args: impl IntoIterator<Item = Value>,
        hooks: &mut dyn Hooks,
        names: &dyn Names,
        binds: &mut Vec<Value>,
    ) -> Result<Value, Stop> {
        let value = self.run(code, func, args, hooks, names)?;
        binds.clear();
        if value.is_truthy() {
            // The frame of the function run is the first, and is there until the next run.
            binds.extend(code.funcs[func].binds.iter().map(|(_, slot)| self.frames[usize::from(*slot)].clone()));
        }
        Ok(value)
    }

    // The value of an operand to take away: moved from a place nothing reads after, and copied from any other.
    pub(super) fn own(&mut self, code: &Code, at: At, src: Src) -> Result<Value, Box<Stop>> {
        if let Src::Take(slot) = src {
            return Ok(std::mem::take(&mut self.frames[at.base + usize::from(slot)]));
        }
        Ok(read(&self.frames[at.base..], &self.walks, &mut self.places, code, at, src)?.clone())
    }

    // Runs the operations of a function from `pc` to where it gives its value, or to the end of a part of it. What programs
    // do most is done here, on the frame of the function as one slice, and the rest apart (`rest`), so the processor keeps
    // what each turn of this loop reads at hand. A place holds what was last put there: each is written before it is read.
    #[allow(clippy::too_many_lines)]
    pub(super) fn exec(&mut self, run: &mut Run, mut at: At, mut pc: usize) -> Result<Value, Stop> {
        let code = run.code;
        let mut f: &Func = &code.funcs[at.func];
        // How many pures were being run when this began, which are not this one's to go back to; and how many loops
        // whose rows ask, which are not this one's to go on with.
        let outer = self.calls.len();
        let tried = self.tries.len();
        let mut frame = &mut self.frames[at.base..at.base + f.slots];
        // What an operation gives, or the end of the run, which keeps where it stopped.
        macro_rules! tri {
            ($done:expr) => {
                match $done {
                    Ok(done) => done,
                    Err(stop) => return Err(self.stopped(stop.into(), at, pc, outer)),
                }
            };
        }
        macro_rules! get {
            ($src:expr) => {
                tri!(read(frame, &self.walks, &mut self.places, code, at, $src))
            };
        }
        // Apart: the frame is looked for again after, since the frames may be elsewhere.
        macro_rules! apart {
            ($done:expr) => {{
                let done = tri!($done);
                frame = &mut self.frames[at.base..at.base + f.slots];
                done
            }};
        }
        // The value of an operand to take away: moved from a place nothing reads after, and copied from any other.
        macro_rules! own {
            ($src:expr) => {
                match $src {
                    Src::Take(slot) => std::mem::take(&mut frame[usize::from(slot)]),
                    src => get!(src).clone(),
                }
            };
        }
        macro_rules! step {
            ($n:expr) => {
                tri!(step(&mut self.left, $n))
            };
        }
        // An operator of two whole numbers of 64 bits, or of two `Float`s, that gives a number of its kind or a truth: the
        // most of what programs work out, after which the loop goes on. Any other, and one that stops, is left.
        macro_rules! math {
            ($op:expr, $dst:expr, $a:expr, $b:expr) => {
                match ($a, $b) {
                    (Value::Int(x), Value::Int(y)) => {
                        let n = match $op {
                            Bin::Add => x.checked_add(*y),
                            Bin::Sub => x.checked_sub(*y),
                            Bin::Mul => x.checked_mul(*y),
                            Bin::Div => x.checked_div(*y),
                            Bin::Rem => x.checked_rem(*y),
                            Bin::Lt | Bin::Gt | Bin::Le | Bin::Ge | Bin::Eq | Bin::Ne => {
                                let held = holds($op, x, y);
                                put(&mut frame[usize::from($dst)], Value::Bool(held));
                                continue;
                            }
                            _ => None,
                        };
                        if let Some(n) = n {
                            put_int(&mut frame[usize::from($dst)], n);
                            continue;
                        }
                    }
                    (Value::Float(x), Value::Float(y)) => {
                        let (x, y) = (x.get(), y.get());
                        let n = match $op {
                            Bin::Add => Float::of(x + y),
                            Bin::Sub => Float::of(x - y),
                            Bin::Mul => Float::of(x * y),
                            Bin::Div => Float::of(x / y),
                            _ => None,
                        };
                        if let Some(n) = n {
                            put_float(&mut frame[usize::from($dst)], n);
                            continue;
                        }
                    }
                    // Whether a row is in a state, which most conditions ask.
                    (Value::Tag(x), Value::Tag(y)) if matches!($op, Bin::Eq | Bin::Ne) => {
                        let held = (x == y) == ($op == Bin::Eq);
                        put(&mut frame[usize::from($dst)], Value::Bool(held));
                        continue;
                    }
                    (a @ (Value::Money { .. } | Value::Time(_) | Value::Duration(_) | Value::Fixed(_)), b) => {
                        if let Some(value) = exact($op, a, b) {
                            put(&mut frame[usize::from($dst)], value);
                            continue;
                        }
                    }
                    (Value::Decimal(x), Value::Decimal(y)) => {
                        if let Some(value) = decimals($op, x, y) {
                            step!(1);
                            put(&mut frame[usize::from($dst)], value);
                            continue;
                        }
                    }
                    _ => {}
                }
            };
        }
        // Into a pure or a function, whose arguments, `n` of them, are the first places of its frame, where they were
        // worked out.
        macro_rules! enter {
            ($dst:expr, $func:expr, $first:expr, $n:expr) => {{
                let callee = &code.funcs[$func];
                step!(u64::from(callee.enters));
                if self.calls.len() >= CALLS_DEEP {
                    let deep = Stop::said(format!("calls went deeper than {CALLS_DEEP}, one inside another"));
                    return Err(self.stopped(deep, at, pc, outer));
                }
                self.calls.push(Back { func: at.func, pc, base: at.base, walk: at.walk, dst: $dst });
                at = At { func: $func, base: at.base + usize::from($first), walk: self.walks.len() };
                f = callee;
                pc = 0;
                let whole = at.base + f.slots;
                tri!(self.hold(whole));
                frame = &mut self.frames[at.base..whole];
                // A parameter not given is none.
                for missing in usize::from($n)..f.params {
                    frame[missing] = Value::None;
                }
                if cfg!(debug_assertions) {
                    frame[f.params..].fill(unwritten());
                }
            }};
        }
        loop {
            let op = &f.ops[pc];
            pc += 1;
            match *op {
                Op::MathOf { dst, op, a, b, taken } => {
                    math!(op, dst, &frame[usize::from(a)], &frame[usize::from(b)]);
                    let a = if taken { Src::Take(a) } else { Src::Slot(a) };
                    apart!(self.worked_out(code, at, dst, op, a, Src::Slot(b)));
                }
                Op::MathBy { dst, op, a, by, taken } => {
                    math!(op, dst, &frame[usize::from(a)], &code.consts[by as usize]);
                    let a = if taken { Src::Take(a) } else { Src::Slot(a) };
                    apart!(self.worked_out(code, at, dst, op, a, Src::Const(by)));
                }
                Op::Bin { dst, op, a, b } => {
                    math!(op, dst, get!(a), get!(b));
                    apart!(self.worked_out(code, at, dst, op, a, b));
                }
                Op::UnlessOf { op, a, b, to } => {
                    if !tri!(stands(op, &frame[usize::from(a)], &frame[usize::from(b)], &mut self.left)) {
                        pc = to as usize;
                    }
                }
                Op::UnlessBy { op, a, by, to } => {
                    if !tri!(stands(op, &frame[usize::from(a)], &code.consts[by as usize], &mut self.left)) {
                        pc = to as usize;
                    }
                }
                Op::UnlessBin { op, a, b, to } => {
                    if !tri!(stands(op, get!(a), get!(b), &mut self.left)) {
                        pc = to as usize;
                    }
                }
                Op::Move { dst, src } => {
                    match get!(src) {
                        Value::Int(n) => {
                            let n = *n;
                            put_int(&mut frame[usize::from(dst)], n);
                            continue;
                        }
                        Value::Float(n) => {
                            let n = *n;
                            put_float(&mut frame[usize::from(dst)], n);
                            continue;
                        }
                        _ => {}
                    }
                    let value = own!(src);
                    put(&mut frame[usize::from(dst)], value);
                }
                Op::FieldOf { dst, src, field } => {
                    let held = get!(src);
                    let value = tri!(field_ref(&mut self.places, held, code, field)).clone();
                    put(&mut frame[usize::from(dst)], value);
                }
                Op::Jump(to) => pc = to as usize,
                Op::Unless { src, to } => {
                    if !get!(src).is_truthy() {
                        pc = to as usize;
                    }
                }
                Op::When { src, to } => {
                    if get!(src).is_truthy() {
                        pc = to as usize;
                    }
                }
                Op::Truth { dst, src, not } => {
                    let held = get!(src).is_truthy() != not;
                    put(&mut frame[usize::from(dst)], Value::Bool(held));
                }
                Op::UnlessIs { src, shape, to } => {
                    if !is(code, get!(src), shape) {
                        pc = to as usize;
                    }
                }
                Op::AddTo { total, src } => {
                    let value = get!(src);
                    if let (Value::Int(x), Value::Int(y)) = (&frame[usize::from(total)], value)
                        && let Some(n) = x.checked_add(*y)
                    {
                        put_int(&mut frame[usize::from(total)], n);
                        continue;
                    }
                    let sum = match (&frame[usize::from(total)], value) {
                        // A forgotten value adds nothing.
                        (_, Value::Forgotten) => continue,
                        (held, value) => tri!(bin(Bin::Add, held, value, &mut self.left)),
                    };
                    frame[usize::from(total)] = sum;
                }
                Op::Tally { total, src } => {
                    if get!(src).is_truthy()
                        && let Value::Int(n) = &mut frame[usize::from(total)]
                    {
                        *n += 1;
                    }
                }
                Op::Next { top, steps } => {
                    if self.walks.last_mut().expect("a walk").advance(ask_for) {
                        step!(u64::from(steps));
                        pc = top as usize;
                    } else {
                        self.walks.pop();
                    }
                }
                Op::UpTo { item, to, top, steps } => {
                    let Value::Int(to) = *get!(to) else { unreachable!("a loop over whole numbers") };
                    if let Value::Int(n) = &mut frame[usize::from(item)] {
                        // One less than another whole number at most, so the one after it is one too.
                        *n += 1;
                        if *n < to {
                            step!(u64::from(steps));
                            pc = top as usize;
                        }
                    }
                }
                Op::Loop { top, steps } => {
                    step!(u64::from(steps));
                    pc = top as usize;
                }
                Op::Call { dst, func, first, n } => enter!(dst, func as usize, first, n),
                Op::Apply { dst, func, first, n } => {
                    let Value::Func(function) = get!(func) else {
                        return Err(self.stopped(Stop::said("what is called is no function"), at, pc, outer));
                    };
                    let (called, holds, from) = (function.at as usize, !function.held.is_empty(), at.base);
                    enter!(dst, called, first, n);
                    if holds {
                        // What it holds goes after what it is given. The function is before it, in the frame that calls it.
                        let (before, own) = self.frames.split_at_mut(at.base);
                        let function = match func {
                            Src::Slot(slot) | Src::Take(slot) => &before[from + usize::from(slot)],
                            Src::Const(at) => &code.consts[at as usize],
                            other => unreachable!("a function is in a place, and not in {other:?}"),
                        };
                        let Value::Func(function) = function else { unreachable!("a function") };
                        own[usize::from(n)..]
                            .iter_mut()
                            .zip(&function.held)
                            .for_each(|(place, held)| *place = held.clone());
                        frame = &mut self.frames[at.base..at.base + f.slots];
                    }
                }
                Op::Return(src) => {
                    let value = own!(src);
                    debug_assert_eq!(self.walks.len(), at.walk, "each walk begun was left");
                    if self.calls.len() == outer {
                        return Ok(value);
                    }
                    // What it was given and what it worked out is held here no more, so what its caller goes on changing is
                    // its own.
                    frame.iter_mut().for_each(let_go);
                    let back = self.calls.pop().expect("a pure that called this one");
                    at = At { func: back.func, base: back.base, walk: back.walk };
                    f = &code.funcs[at.func];
                    pc = back.pc;
                    frame = &mut self.frames[at.base..at.base + f.slots];
                    put(&mut frame[usize::from(back.dst)], value);
                }
                Op::End => return Ok(Value::None),
                Op::Gave(src) => return Err(Stop::Gave(get!(src).clone())),
                Op::Keep(src) => {
                    let value = own!(src);
                    let row = self.walks.last().and_then(Cursor::current).cloned().expect("a row");
                    let (rows, each) = self.gathered.last_mut().expect("a map gathers");
                    rows.push(row);
                    each.push(value);
                }
                Op::KeepValue(src) => {
                    let value = own!(src);
                    self.gathered.last_mut().expect("a map gathers").1.push(value);
                }
                Op::KeepBy { key, value } => {
                    let (key, value) = (own!(key), own!(value));
                    let (keys, each) = self.gathered.last_mut().expect("a loop gathers");
                    keys.push(key);
                    each.push(value);
                }
                Op::BindSome { dst, src, to } => {
                    if !apart!(self.bind_some(code, at, dst, src)) {
                        pc = to as usize;
                    }
                }
                Op::BindHeld { src, at: held, first, to } => {
                    if !apart!(self.bind_held(code, at, src, held, first)) {
                        pc = to as usize;
                    }
                }
                Op::BindAt { dst, held, key, to } => {
                    if !apart!(self.bind_at(code, at, dst, held, key)) {
                        pc = to as usize;
                    }
                }
                Op::Along { walk, to } => {
                    if !self.walks[at.walk + usize::from(walk)].advance(ask_for) {
                        pc = to as usize;
                    }
                }
                Op::Best { kept, value, key, last } => {
                    // Most values do not go before the one kept.
                    if let (Value::Int(key), Value::Int(before)) = (get!(key), &frame[usize::from(kept) + 1])
                        && if last { key < before } else { key >= before }
                    {
                        continue;
                    }
                    apart!(self.best(code, at, kept, (value, key), last));
                }
                Op::Library { dst, recv, lib, first, n, name } => {
                    apart!(self.library(code, at, dst, recv, (lib, name), (first, n)));
                }
                Op::InZone { dst, src, zone } => {
                    let value = tri!(in_zone(get!(src), zone).ok_or_else(|| Stop::said("in_zone is asked of a Time")));
                    put(&mut frame[usize::from(dst)], value);
                }
                Op::Append { dst, list, item } => apart!(self.append(code, at, dst, list, item)),
                Op::Record { dst, at: record, first } => apart!(self.record(run, at, dst, record, first)),
                Op::Copy { dst, of, at: copy, first } => apart!(self.copy(run, at, dst, of, copy, first)),
                Op::Interp { dst, onto, at: text } => apart!(self.interp(code, at, dst, onto, text)),
                _ => match self.rest(run, at, op, pc) {
                    Ok(next) => {
                        pc = next;
                        frame = &mut self.frames[at.base..at.base + f.slots];
                    }
                    Err(stop) => {
                        let Some(next) = self.row_left(&stop, tried) else {
                            return Err(self.stopped(*stop, at, pc, outer));
                        };
                        (at, pc) = next;
                        f = &code.funcs[at.func];
                        frame = &mut self.frames[at.base..at.base + f.slots];
                    }
                },
            }
        }
    }

    // The frames are as many places long, for a pure that begins.
    #[inline(always)]
    #[allow(clippy::inline_always, reason = "it is asked at each call of a pure")]
    pub(super) fn hold(&mut self, whole: usize) -> Result<(), Stop> {
        if self.frames.len() < whole { self.deeper(whole) } else { Ok(()) }
    }

    #[cold]
    #[inline(never)]
    fn deeper(&mut self, whole: usize) -> Result<(), Stop> {
        if whole > VALUES_HELD {
            return Err(Stop::said(format!(
                "calls went so deep that the pures being run hold more than {VALUES_HELD} values"
            )));
        }
        self.frames.resize(whole, Value::None);
        Ok(())
    }

    // An operator of two values the loop leaves to this: of numbers of another kind, of a list or a text, and one that
    // stops. A list or a text put after another changes the first where it is when nothing else holds it: the other is of
    // another place, as only the last read of one takes it.
    #[inline(never)]
    fn worked_out(&mut self, code: &Code, at: At, dst: u16, op: Bin, a: Src, b: Src) -> Result<(), Box<Stop>> {
        macro_rules! get {
            ($src:expr) => {
                read(&self.frames[at.base..], &self.walks, &mut self.places, code, at, $src)?
            };
        }
        let value = match (get!(a), get!(b)) {
            (Value::List(x), Value::List(y)) if op == Bin::Add => {
                step(&mut self.left, x.joined(y) as u64)?;
                let Value::List(x) = self.own(code, at, a)? else { unreachable!("a list") };
                Some(Value::List(x.concat(get!(b).items())))
            }
            (Value::Text(_), Value::Text(_)) if op == Bin::Add => {
                let Value::Text(x) = self.own(code, at, a)? else { unreachable!("a text") };
                let Value::Text(y) = get!(b) else { unreachable!("a text") };
                Some(joined(x, y, &mut self.left)?)
            }
            _ => None,
        };
        let value = match value {
            Some(value) => value,
            None => bin(op, get!(a), get!(b), &mut self.left)?,
        };
        self.frames[at.base + usize::from(dst)] = value;
        Ok(())
    }
}

// What a place holds before it is written, which nothing reads. A build made to be tested puts there what no program would
// give, so one that is read shows.
fn unwritten() -> Value {
    if cfg!(debug_assertions) { Value::Tag("a place not written".into()) } else { Value::None }
}

// Whether a value holds nothing that others may hold too, so there is nothing to let go of with it.
#[inline(always)]
#[allow(clippy::inline_always)]
fn plain(value: &Value) -> bool {
    matches!(
        value,
        Value::None
            | Value::Bool(_)
            | Value::Int(_)
            | Value::Float(_)
            | Value::Money { .. }
            | Value::Time(_)
            | Value::Duration(_)
            | Value::Id(_)
    )
}

// A value put in a place, and what was there let go of.
#[inline(always)]
#[allow(clippy::inline_always)]
fn put(place: &mut Value, value: Value) {
    let was = std::mem::replace(place, value);
    if plain(&was) { std::mem::forget(was) } else { drop(was) }
}

// A whole number put in a place, which most often held one before, and is written over.
#[inline(always)]
#[allow(clippy::inline_always)]
fn put_int(place: &mut Value, n: i64) {
    if let Value::Int(held) = place {
        *held = n;
    } else {
        put(place, Value::Int(n));
    }
}

// The same of a `Float`.
#[inline(always)]
#[allow(clippy::inline_always)]
fn put_float(place: &mut Value, n: Float) {
    if let Value::Float(held) = place {
        *held = n;
    } else {
        put(place, Value::Float(n));
    }
}

// What a place holds let go of, when it holds what others may hold too.
#[inline]
fn let_go(place: &mut Value) {
    if !plain(place) {
        *place = Value::None;
    }
}

// Whether two values stand as an operator that compares says.
#[inline(always)]
#[allow(clippy::inline_always)]
fn stands(op: Bin, a: &Value, b: &Value, left: &mut u64) -> Result<bool, Stop> {
    Ok(match (a, b) {
        (Value::Int(x), Value::Int(y)) => holds(op, x, y),
        (Value::Float(x), Value::Float(y)) => holds(op, x, y),
        // Whether a row is in a state, which most conditions ask.
        (Value::Tag(x), Value::Tag(y)) if matches!(op, Bin::Eq | Bin::Ne) => (x == y) == (op == Bin::Eq),
        (Value::Money { .. } | Value::Time(_) | Value::Duration(_) | Value::Fixed(_), _)
            if let Some(held) = exact(op, a, b) =>
        {
            held.is_truthy()
        }
        _ => bin(op, a, b, left)?.is_truthy(),
    })
}

// Whether two numbers stand as an operator that compares says.
#[inline]
fn holds<N: PartialOrd>(op: Bin, x: &N, y: &N) -> bool {
    match op {
        Bin::Lt => x < y,
        Bin::Gt => x > y,
        Bin::Le => x <= y,
        Bin::Ge => x >= y,
        Bin::Eq => x == y,
        Bin::Ne => x != y,
        other => unreachable!("{} compares nothing", other.text()),
    }
}

// An operator of amounts, of times and lengths of time, or of two whole numbers of one width of 32 bits or fewer, as `bin`
// works it out: none for what is left to it, as any other is, and one that stops.
#[inline(never)]
fn exact(op: Bin, a: &Value, b: &Value) -> Option<Value> {
    let (Value::Fixed(first), Value::Fixed(second)) = (a, b) else {
        let of_amounts = matches!((a, b), (Value::Money { .. }, _) | (_, Value::Money { .. }));
        return if of_amounts { amounts(op, a, b) } else { moments(op, a, b) }?.ok();
    };
    if first.width() != second.width() {
        return None;
    }
    let (left, right) = (first.small()?, second.small()?);
    let result = match op {
        Bin::Add => left.checked_add(right),
        Bin::Sub => left.checked_sub(right),
        Bin::Mul => left.checked_mul(right),
        Bin::Div => left.checked_div(right),
        Bin::Rem => left.checked_rem(right),
        Bin::BitAnd => Some(left & right),
        Bin::BitOr => Some(left | right),
        Bin::BitXor => Some(left ^ right),
        Bin::ShiftLeft | Bin::ShiftRight | Bin::And | Bin::Or => None,
        _ => return Some(Value::Bool(holds(op, &left, &right))),
    };
    Fixed::of_small(first.width(), result?).map(Value::Fixed)
}

#[cfg(test)]
mod tests {
    use crate::bounds::TEXT_BYTES_MOST;
    use crate::check::compile::compile;
    use crate::errors::Span;
    use crate::eval::code::Code;
    use crate::eval::library::{self, Bin};
    use crate::eval::machine::Machine;
    use crate::eval::{Hooks, NoHooks, NoNames, Stop};
    use crate::syntax::ast::{Base, Expr, ExprKind, ItemKind};
    use crate::syntax::parser::parse;
    use crate::value::number::{Fixed, Float, Width};
    use crate::value::{Currency, Rec, Value};
    use std::collections::HashMap;
    use std::sync::Arc;

    // The value of an expression, read as the body of a pure, as the first build's tests read it.
    fn value(text: &str) -> String {
        let items = parse(&format!("pure p() -> Int {{ {text} }}"), None).expect("it parses");
        let ItemKind::Pure(pure) = &items[0].kind else { panic!("a pure") };
        let mut code = nothing();
        let func = code.add(&pure.body, &[]);
        Machine::new().run(&code, func, Vec::new(), &mut NoHooks, &NoNames).expect("it runs").show()
    }

    #[test]
    fn an_operator_gives_the_same_wherever_its_values_are() {
        let eur = |amount: i64| Value::Money { amount, currency: Currency::of("EUR").expect("a currency") };
        let float = |n: f64| Value::Float(Float::of(n).expect("a Float"));
        let of_width = |width: Width, n: i128| Value::Fixed(Fixed::keep(width, n));
        let values = [
            Value::Int(0),
            Value::Int(7),
            Value::Int(-1),
            Value::Int(i64::MAX),
            float(0.0),
            float(1.5),
            float(1.7e308),
            eur(250),
            eur(i64::MAX),
            Value::Money { amount: 250, currency: Currency::of("USD").expect("a currency") },
            of_width(Width::U8, 200),
            of_width(Width::U8, 7),
            of_width(Width::I32, -7),
            of_width(Width::U64, 7),
            Value::Time(1_000),
            Value::Time(i64::MAX),
            Value::Duration(0),
            Value::Duration(-7),
            Value::Duration(i64::MAX),
            Value::text("a"),
            Value::Bool(true),
            Value::List(vec![Value::Int(1)].into()),
            Value::Tag("Paid".into()),
            Value::Tag("Sent".into()),
            Value::Forgotten,
        ];
        let row = |n: &Value| Value::Rec(Rec::sorted(vec![("n".into(), n.clone())]));
        let field = |of: &str| {
            let a = Box::new(name(of));
            expr(ExprKind::Field { a, name: "n".into(), at: None, rec: None, blank: None, base: Base::There })
        };
        let fixed = |value: &Value| expr(ExprKind::Number(value.clone()));
        let truth = |held: bool| Box::new(expr(ExprKind::Bool(held)));
        let (mut machine, mut code) = (Machine::new(), nothing());
        for op in ["+", "-", "*", "/", "%", "<", ">", "<=", ">=", "==", "!="] {
            let bin = Bin::of(op).expect("an operator");
            for (x, y) in values.iter().flat_map(|x| values.iter().map(move |y| (x, y))) {
                // The kinds of two values no program puts together are said in either order.
                let said = |gave: Result<Value, Stop>| match gave {
                    Err(Stop::Said(said)) if said.starts_with("cannot") => Err(Stop::said("cannot")),
                    gave => gave,
                };
                let given = said(library::bin(bin, x, y, &mut { u64::MAX }));
                // Each in a place, in a field of one, and in the code.
                let left = [(name("a"), x.clone()), (field("a"), row(x)), (fixed(x), Value::None)];
                let right = [(name("b"), y.clone()), (field("b"), row(y)), (fixed(y), Value::None)];
                for ((a, first), (b, second)) in left.iter().flat_map(|a| right.iter().map(move |b| (a, b))) {
                    let asked = ExprKind::Binop { op: op.into(), a: Box::new(a.clone()), b: Box::new(b.clone()) };
                    let args = [first.clone(), second.clone()];
                    let func = code.add(&expr(asked.clone()), &["a", "b"]);
                    let gave = machine.run(&code, func, args.clone(), &mut NoHooks, &NoNames);
                    assert_eq!(said(gave), given, "{x:?} {op} {y:?}");
                    // And where it says which way to go on.
                    let cond = Box::new(expr(asked));
                    let func =
                        code.add(&expr(ExprKind::If { cond, then: truth(true), els: truth(false) }), &["a", "b"]);
                    let gave = machine.run(&code, func, args, &mut NoHooks, &NoNames);
                    assert_eq!(
                        said(gave),
                        given.clone().map(|held| Value::Bool(held.is_truthy())),
                        "if {x:?} {op} {y:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_mean_is_to_the_nearest_unit_a_half_up() {
        assert_eq!(value("[1, 2].mean()"), "some(2)");
        assert_eq!(value("[1, 2, 2].mean()"), "some(2)");
        assert_eq!(value("[-1, -2].mean()"), "some(-1)");
        assert_eq!(value("[-1, -2, -2].mean()"), "some(-2)");
        assert_eq!(value("[100 eur, 200 eur].mean()"), value("some(150 eur)"));
        assert_eq!(value("[1 eur, 2 eur].mean()"), value("some(2 eur)"));
        assert_eq!(value("[1, 2, 3].filter(|x| x > 5).mean()"), "none");
    }

    #[test]
    fn a_small_pure_written_where_it_is_called_gives_what_a_call_of_it_gives() {
        // A pure of many parts is called, and one of few is written in its place: `pad` makes any of these the first.
        let program = |pad: &str| {
            format!(
                "pure swap(a: Int, b: Int) -> Int {{ b * 10 + a{pad} }}
pure both(b: Int, a: Int) -> Int {{ swap(a, b) - swap(b, a){pad} }}
pure put(xs: List[Int], x: Int) -> List[Int] {{ if xs.length(){pad} > 2 {{ xs }} else {{ xs + [x, xs.length()] }} }}
pure at(xs: List[Int], n: Int) -> Int {{ if xs[n{pad}] is some(x) and x > n {{ x }} else {{ n }} }}
pure total(xs: List[Int], x: Int) -> Int {{ xs.sum(|y| at(xs, y) * x){pad} }}
pure all(xs: List[Int]) -> Text {{
  \"{{both(1, 2)}} {{put(put(put(xs, 7), 8), 9).length()}} {{xs.fold(0, |x, y| x + total(xs, swap(y, x)))}} {{xs.fold([], |a, x| put(a, at(xs, x))).length()}}\"
}}
"
            )
        };
        let gives = |pad: &str| {
            let prog = compile(parse(&program(pad), None).expect("it parses")).expect("it compiles");
            let code = Code::new(&prog);
            let xs = Value::List([3, 1, 4, 1, 5].map(Value::Int).to_vec().into());
            let func = code.pure("all").expect("the pure");
            Machine::new().run(&code, func, [xs], &mut NoHooks, &NoNames).expect("it runs").show()
        };
        let small = gives("");
        let large = gives(&" + 0".repeat(60));
        assert_eq!(small, large);
        assert!(small.starts_with("-9 5 "), "{small}");
    }

    fn expr(kind: ExprKind) -> Expr {
        Expr { span: Span::default(), kind, level: 0, id: 0, said: None, once: None }
    }

    fn name(name: &str) -> Expr {
        expr(ExprKind::Name(name.into()))
    }

    fn nothing() -> Code {
        Code::new(&compile(Vec::new()).expect("a program of nothing"))
    }

    // A window's hooks: a call of `place` is on its way.
    struct Window;

    impl Hooks for Window {
        fn pending(&self, name: &str, first: &[Value]) -> bool {
            name == "place" && first == [Value::Int(3)]
        }

        fn refusal(&self, name: &str, first: &[Value]) -> Value {
            assert!(name == "place" && first.is_empty());
            Value::Some(Arc::new(Value::text("sold out")))
        }
    }

    #[test]
    fn a_condition_names_what_it_finds_when_it_holds() {
        let items =
            parse("pure p(xs: List[Int]) -> Bool { xs[0] is some(first) and first > 1 }", None).expect("it parses");
        let ItemKind::Pure(pure) = &items[0].kind else { panic!("a pure") };
        let mut code = nothing();
        let func = code.add_bound(&pure.body, &["xs"]);
        let list = |n| Value::List(vec![Value::Int(n)].into());
        let mut machine = Machine::new();
        let mut binds = Vec::new();
        assert_eq!(code.binds(func), ["first"]);
        let held = machine.run_bound(&code, func, vec![list(5)], &mut NoHooks, &NoNames, &mut binds).expect("it runs");
        assert_eq!((held, binds.clone()), (Value::Bool(true), vec![Value::Int(5)]));
        let not = machine.run_bound(&code, func, vec![list(1)], &mut NoHooks, &NoNames, &mut binds).expect("it runs");
        assert_eq!((not, binds), (Value::Bool(false), Vec::new()));
    }

    #[test]
    fn a_window_reads_its_texts_its_refusals_and_its_calls_on_their_way() {
        // `t.left(n, n / zero)` of the text "{0} left of {0}", which shows the first argument twice and not the second.
        let divided = ExprKind::Binop { op: "/".into(), a: Box::new(name("n")), b: Box::new(name("zero")) };
        let phrase =
            expr(ExprKind::Phrase { set: "t".into(), key: "left".into(), args: vec![name("n"), expr(divided)] });
        let mut names: HashMap<String, Value> = HashMap::new();
        names.insert(
            "t:t:left".into(),
            Value::List(vec![Value::Int(0), Value::text(" left of "), Value::Int(0)].into()),
        );
        names.insert("n".into(), Value::Int(3));
        names.insert("zero".into(), Value::Int(0));
        let mut code = nothing();
        let mut machine = Machine::new();
        // The second argument, which would divide by zero, is not worked out: the text does not show it.
        let func = code.add(&phrase, &[]);
        assert_eq!(machine.run(&code, func, Vec::new(), &mut Window, &names), Ok(Value::text("3 left of 3")));
        let func = code.add(&expr(ExprKind::Refusal { name: "place".into(), args: Vec::new(), err: false }), &[]);
        let refusal = machine.run(&code, func, Vec::new(), &mut Window, &names).map(|value| value.show());
        assert_eq!(refusal, Ok("some(sold out)".into()));
        let func = code.add(&expr(ExprKind::Pending { name: "place".into(), args: vec![name("n")] }), &[]);
        assert_eq!(machine.run(&code, func, Vec::new(), &mut Window, &names), Ok(Value::Bool(true)));
        let func = code.add(&expr(ExprKind::Offline), &[]);
        assert_eq!(machine.run(&code, func, Vec::new(), &mut Window, &names), Ok(Value::Bool(false)));
    }

    #[test]
    fn a_person_is_related_to_a_row_by_a_row_of_the_relation() {
        let member = |project: u8, person: u8, role: &str| {
            Value::Rec(Rec::sorted(vec![
                ("project".into(), Value::Id([project; 16])),
                ("person".into(), Value::Id([person; 16])),
                ("role".into(), Value::Tag(role.into())),
            ]))
        };
        let related = |roles: Option<Vec<String>>| {
            expr(ExprKind::Related {
                who: Box::new(name("who")),
                row: Box::new(name("row")),
                relation: "members".into(),
                roles,
                rows: Some(Box::new(name("members"))),
                by: Some("project".into()),
            })
        };
        let mut code = nothing();
        let any = code.add(&related(None), &["who", "row"]);
        let owners = code.add(&related(Some(vec!["Owner".into()])), &["who", "row"]);
        let mut names: HashMap<String, Value> = HashMap::new();
        names.insert("members".into(), Value::List(vec![member(1, 7, "Editor"), member(2, 8, "Owner")].into()));
        let project = |id: u8| Value::Rec(Rec::sorted(vec![("id".into(), Value::Id([id; 16]))]));
        let mut machine = Machine::new();
        let mut ask = |func, who: u8, row: Value| {
            machine.run(&code, func, vec![Value::Id([who; 16]), row], &mut NoHooks, &names).expect("it runs")
        };
        assert_eq!(ask(any, 7, project(1)), Value::Bool(true));
        assert_eq!(ask(any, 7, Value::Id([1; 16])), Value::Bool(true));
        assert_eq!(ask(owners, 7, project(1)), Value::Bool(false));
        assert_eq!(ask(owners, 8, project(2)), Value::Bool(true));
        assert_eq!(ask(any, 8, project(1)), Value::Bool(false));
    }

    #[test]
    fn a_preview_gives_the_pure_its_arguments() {
        let prog = compile(
            parse("pure with_coffee(total: Money[eur]) -> Money[eur] { total + 120 eur }", None).expect("it parses"),
        )
        .expect("it compiles");
        let mut code = Code::new(&prog);
        let preview = expr(ExprKind::Preview {
            name: "with_coffee".into(),
            args: vec![expr(ExprKind::Money { cents: 500, cur: "EUR".into() })],
        });
        let func = code.add(&preview, &[]);
        let shown = Machine::new().run(&code, func, Vec::new(), &mut NoHooks, &NoNames);
        assert_eq!(shown, Ok(Value::Money { amount: 620, currency: Currency::of("EUR").expect("a currency") }));
    }

    #[test]
    fn a_text_over_the_ceiling_stops() {
        let items = parse("pure p(t: Text) -> Text { \"{t}{t}\" }", None).expect("it parses");
        let ItemKind::Pure(pure) = &items[0].kind else { panic!("a pure") };
        let mut code = nothing();
        let func = code.add(&pure.body, &["t"]);
        let long = |bytes: usize| {
            let given = vec![Value::text("a".repeat(bytes))];
            Machine::new().run(&code, func, given, &mut NoHooks, &NoNames).map(|text| text.show().len())
        };
        assert_eq!(long(TEXT_BYTES_MOST / 2), Ok(TEXT_BYTES_MOST));
        assert_eq!(long(TEXT_BYTES_MOST / 2 + 1), Err(Stop::said("a Text or a Bytes is at most 16.mib")));
    }

    // What a body gives of each row, run in one step when it reads a field of the row and nothing else, and step by
    // step when it reads more: `x.n` and `(x).n`, which the compiler does not take for a field of the row.
    fn both(rows: &Value, what: &str) -> (Result<Value, Stop>, Result<Value, Stop>) {
        let run = |body: &str| {
            let items = parse(&format!("pure p(xs: List[Int]) -> Int {{ {} }}", what.replace("BODY", body)), None)
                .expect("it parses");
            let ItemKind::Pure(pure) = &items[0].kind else { panic!("a pure") };
            let mut code = nothing();
            let func = code.add(&pure.body, &["xs"]);
            Machine::new().run(&code, func, vec![rows.clone()], &mut NoHooks, &NoNames)
        };
        (run("x.n"), run("if true { x.n } else { x.n }"))
    }

    #[test]
    fn a_sum_a_count_and_a_map_of_a_field_of_each_row_give_what_the_rows_read_one_by_one_give() {
        let row = |n: Value| Value::Rec(Rec::sorted(vec![("id".into(), Value::Int(1)), ("n".into(), n)]));
        let eur = |amount: i64| Value::Money { amount, currency: Currency::of("EUR").expect("a currency") };
        let lists = [
            vec![row(Value::Int(1)), row(Value::Int(2)), row(Value::Int(-7))],
            vec![row(eur(150)), row(eur(250))],
            vec![row(Value::Int(1)), row(eur(250))],
            vec![row(Value::Bool(true)), row(Value::Bool(false)), Value::Some(Arc::new(row(Value::Bool(true))))],
            vec![row(Value::Int(i64::MAX)), row(Value::Int(1))],
            vec![row(Value::Int(1)), Value::Rec(Rec::sorted(vec![("m".into(), Value::Int(2))]))],
            vec![row(Value::Int(3)), Value::None],
            Vec::new(),
        ];
        for list in lists {
            let rows = Value::List(list.into());
            for what in ["xs.sum(|x| BODY)", "(5 eur + xs.sum(|x| BODY))", "xs.count(|x| BODY)"] {
                let (one, steps) = both(&rows, what);
                assert_eq!(one, steps, "{what} of {}", rows.show());
            }
            let (one, steps) = both(&rows, "xs.map(|x| BODY)");
            assert_eq!(one, steps, "map of {}", rows.show());
        }
    }

    #[test]
    fn a_map_keeps_the_rows_its_where_keeps_as_a_sum_does() {
        assert_eq!(value("[1, 2, 3, 4].filter(|x| x > 2).map(|x| x * 10)"), "[30, 40]");
        assert_eq!(value("[1, 2].filter(|x| x > 5)"), "[]");
    }
}
