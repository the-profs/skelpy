//! What a turn of a loop and a call take of the steps of an evaluation for what their lines do, worked out once, when
//! they are compiled: a step for the first operations, and one more for each as many after them, on the longest way from
//! the start of the turn, or of the function, to its end. So a run counts at its turns and its calls alone, at no cost
//! to what is between them, and a turn of many lines is not as one that adds two numbers. What an operation takes for the
//! values it finds, the items of a list or the bytes of a text, is counted as it runs (`library`).

use super::code::{Code, Op, Piece};
use super::library::{Asks, Lib};
use super::live;
use crate::value::number::Number;
use std::ops::RangeInclusive;

/// How many of the smallest operations are a step.
const SMALL: u64 = 16;

// How many of the smallest operations one is worth, by the time it takes: a value moved or asked about is one, what works
// out a number or finds a value two, what makes a small value to hold others four, and what makes a text or reads one,
// asks a calendar, or asks something of the server a whole step.
#[allow(clippy::too_many_lines)]
fn weight(op: &Op, code: &Code) -> u64 {
    match op {
        Op::Move { .. }
        | Op::Pending { .. }
        | Op::Offline { .. }
        | Op::Is { .. }
        | Op::UnlessIs { .. }
        | Op::BindErr { .. }
        | Op::Jump(_)
        | Op::Unless { .. }
        | Op::When { .. }
        | Op::Truth { .. }
        | Op::Server(_)
        | Op::IfMessage { .. }
        | Op::ListOf { .. }
        | Op::SecretOr { .. }
        | Op::End
        | Op::Return(_)
        | Op::Gave(_)
        | Op::Leave { .. }
        | Op::Tried { .. }
        | Op::TriedAll
        | Op::Fail(_)
        | Op::Next { .. }
        | Op::UpTo { .. }
        | Op::Loop { .. } => 1,
        Op::Name { .. }
        | Op::Once { .. }
        | Op::Refusal { .. }
        | Op::Forgotten { .. }
        | Op::BindSome { .. }
        | Op::BindHeld { .. }
        | Op::UnlessBin { .. }
        | Op::Bin { .. }
        | Op::MathOf { .. }
        | Op::MathBy { .. }
        | Op::UnlessOf { .. }
        | Op::UnlessBy { .. }
        | Op::One { .. }
        | Op::FieldOf { .. }
        | Op::FieldOr { .. }
        | Op::Currency { .. }
        | Op::Least { .. }
        | Op::Place { .. }
        | Op::Walk { .. }
        | Op::Under { .. }
        | Op::SkipRows { .. }
        | Op::Along { .. }
        | Op::Tally { .. }
        | Op::AddTo { .. } => 2,
        Op::Some { .. }
        | Op::Ok { .. }
        | Op::Err { .. }
        | Op::BindAt { .. }
        | Op::Index { .. }
        | Op::Append { .. }
        | Op::Call { .. }
        | Op::Apply { .. }
        | Op::Contains { .. }
        | Op::Of { .. }
        | Op::Related { .. }
        | Op::Range { .. }
        | Op::Gather
        | Op::Keep(_)
        | Op::KeepValue(_)
        | Op::KeepBy { .. }
        | Op::Gathered { .. }
        | Op::Settled { .. }
        | Op::Valued { .. }
        | Op::Match { .. }
        | Op::Woven { .. }
        | Op::Best { .. }
        | Op::Kept { .. }
        | Op::Totalled(_)
        | Op::Count { .. }
        | Op::Mean { .. }
        | Op::Sum { .. }
        | Op::FieldTotal { .. }
        | Op::FieldsOf { .. } => 4,
        Op::Closure { .. }
        | Op::List { .. }
        | Op::Record { .. }
        | Op::Copy { .. }
        | Op::Held { .. }
        | Op::Tuple { .. }
        | Op::OfKind { kind: Number::Int | Number::Fixed(_), asks: Asks::Of | Asks::Holds | Asks::Wrap, .. }
        | Op::Short { .. }
        | Op::InZone { .. } => 8,
        Op::Library { lib, .. } => of_method(*lib),
        // Each value it shows, besides the bytes of it.
        Op::Interp { at, .. } => {
            SMALL + 2 * code.interps[*at as usize].iter().filter(|piece| matches!(piece, Piece::Hole(_))).count() as u64
        }
        Op::Phrase { .. }
        | Op::Rows { .. }
        | Op::Entries { .. }
        | Op::Message { .. }
        | Op::Declassify { .. }
        | Op::Query { .. }
        | Op::Outside { .. }
        | Op::Asked { .. }
        | Op::Verify { .. }
        | Op::Signed { .. }
        | Op::IdNew { .. }
        | Op::IdParse { .. }
        | Op::ReadJson { .. }
        | Op::WriteJson { .. }
        | Op::OfKind { .. }
        | Op::Make { .. } => SMALL,
    }
}

// The same of a method of the library.
fn of_method(lib: Lib) -> u64 {
    match lib {
        Lib::Length
        | Lib::First
        | Lib::Last
        | Lib::StartsWith
        | Lib::EndsWith
        | Lib::Abs
        | Lib::Modulo
        | Lib::Clamp
        | Lib::One(_)
        | Lib::Wrapping(_)
        | Lib::Rotate(_) => 4,
        Lib::Float(_) => 8,
        Lib::Trim
        | Lib::Lower
        | Lib::Upper
        | Lib::Percent
        | Lib::Split
        | Lib::Times
        | Lib::Divide
        | Lib::Round
        | Lib::Fixed
        | Lib::Grouped
        | Lib::InBase
        | Lib::ReadIn(_)
        | Lib::Data(_) => SMALL,
    }
}

// The steps so many of the smallest operations are: one, and one more for each as many as a step holds after the first.
fn steps(small: u64) -> u32 {
    u32::try_from(1 + small.saturating_sub(1) / SMALL).unwrap_or(u32::MAX)
}

// How many of the smallest operations the longest way through these is worth, from the first of them to where it leaves
// them, a loop inside them gone through once: its other turns are counted as they are taken.
fn longest(code: &Code, ops: &[Op], within: RangeInclusive<usize>, ways: &mut [u64]) -> u64 {
    let (first, last) = (*within.start(), *within.end());
    for at in within.rev() {
        let on = |to: usize, ways: &[u64]| if to > at && to <= last { ways[to] } else { 0 };
        let after = if let Op::Phrase { at: phrase, .. } = ops[at] {
            // Each argument, which is worked out where the text shows it, and what follows them.
            let phrase = &code.phrases[phrase as usize];
            phrase.args.iter().map(|start| on(*start, ways)).sum::<u64>() + on(phrase.after as usize, ways)
        } else {
            let (next, to) = live::ways(ops[at], code);
            let next = if next { on(at + 1, ways) } else { 0 };
            next.max(to.map_or(0, |to| on(to as usize, ways)))
        };
        ways[at] = weight(&ops[at], code) + after;
    }
    ways[first]
}

/// Says in each loop of these operations how many steps a turn of it takes, and gives how many a call of them does.
pub(super) fn settle(code: &Code, ops: &mut [Op]) -> u32 {
    let mut ways = vec![0; ops.len()];
    for at in 0..ops.len() {
        let (Op::Next { top, .. } | Op::UpTo { top, .. } | Op::Loop { top, .. }) = ops[at] else { continue };
        let taken = steps(longest(code, ops, top as usize..=at, &mut ways));
        if let Op::Next { steps, .. } | Op::UpTo { steps, .. } | Op::Loop { steps, .. } = &mut ops[at] {
            *steps = taken;
        }
    }
    let Some(last) = ops.len().checked_sub(1) else { return 1 };
    steps(longest(code, ops, 0..=last, &mut ways))
}
