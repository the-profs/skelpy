//! Which reads of a place are its last: after it the machine may give the value away, so a list, a map, or a set that a
//! loop goes on changing is changed where it is, and not copied at each turn. It is found on the operations of a function
//! and not on what the program wrote: a place is live where some way on from there reads what it holds, and a read after
//! which it is not live on any of them takes it.

use super::code::{Code, Op, Piece, Src};
use super::texts::Matching;

// What an operation does with the places of the frame, and where it goes on.
struct Does<'o> {
    // The operands it reads where they are.
    reads: [Option<&'o mut Src>; 2],
    // The first of the places one after another it reads, and how many.
    all: (u16, u16),
    // A place it reads and writes.
    counts: Option<u16>,
    // The first of the places one after another it writes and how many, and on which of the ways on.
    writes: Option<((u16, u16), On)>,
    // Whether it goes on with the next operation, and with another.
    next: bool,
    to: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum On {
    Both,
    Next,
    Jump,
}

impl<'o> Does<'o> {
    fn of(reads: [Option<&'o mut Src>; 2]) -> Does<'o> {
        Does { reads, all: (0, 0), counts: None, writes: None, next: true, to: None }
    }

    fn all(self, first: u16, n: u16) -> Does<'o> {
        Does { all: (first, n), ..self }
    }

    fn to(self, dst: u16) -> Does<'o> {
        self.writing(dst, 1)
    }

    fn writing(self, first: u16, n: u16) -> Does<'o> {
        Does { writes: Some(((first, n), On::Both)), ..self }
    }

    // Elsewhere too, writing its place on one of the ways alone.
    fn or(self, to: u32, on: On) -> Does<'o> {
        Does { writes: self.writes.map(|(dst, _)| (dst, on)), to: Some(to), ..self }
    }

    fn ends(self) -> Does<'o> {
        Does { next: false, ..self }
    }
}

// An operation that is a text's or an argument's of one is read with the code's tables, by the caller.
#[allow(clippy::too_many_lines)]
fn does<'o>(op: &'o mut Op, code: &Code) -> Does<'o> {
    let none = || Does::of([None, None]);
    match op {
        Op::Move { dst, src }
        | Op::Forgotten { dst, who: src }
        | Op::Some { dst, src }
        | Op::Ok { dst, src }
        | Op::Err { dst, src }
        | Op::Is { dst, src, .. }
        | Op::Truth { dst, src, .. }
        | Op::One { dst, src, .. }
        | Op::Interp { dst, onto: src, .. }
        | Op::Declassify { dst, src, .. }
        | Op::FieldOf { dst, src, .. }
        | Op::Currency { dst, src, .. }
        | Op::IdParse { dst, src }
        | Op::ReadJson { dst, src, .. }
        | Op::WriteJson { dst, src }
        | Op::OfKind { dst, src, .. }
        | Op::Place { dst, src, .. }
        | Op::Short { dst, src }
        | Op::InZone { dst, src, .. }
        | Op::Sum { dst, start: src }
        | Op::Valued { dst, map: src }
        | Op::Woven { dst, apart: src }
        | Op::FieldTotal { dst, list: src, .. }
        | Op::FieldsOf { dst, list: src, .. } => Does::of([Some(src), None]).to(*dst),
        Op::Bin { dst, a, b, .. }
        | Op::Index { dst, held: a, key: b }
        | Op::Least { dst, a, b, .. }
        | Op::Append { dst, list: a, item: b }
        | Op::Verify { dst, secret: a, text: b }
        | Op::Contains { dst, whole: a, part: b }
        | Op::Of { dst, names: a, name: b }
        | Op::Range { dst, from: a, to: b } => Does::of([Some(a), Some(b)]).to(*dst),
        Op::Name { dst, .. }
        | Op::Offline { dst }
        | Op::Once { dst, .. }
        | Op::Phrase { dst, .. }
        | Op::IdNew { dst }
        | Op::Gathered { dst }
        | Op::Settled { dst, .. }
        | Op::Count { dst }
        | Op::Mean { dst } => none().to(*dst),
        Op::Related { dst, first, .. } | Op::Signed { dst, first, .. } => none().all(*first, 3).to(*dst),
        Op::List { dst, first, n }
        | Op::Tuple { dst, first, n }
        | Op::Held { dst, first, n, .. }
        | Op::Entries { dst, first, n }
        | Op::Rows { dst, first, n, .. }
        | Op::Pending { dst, first, n, .. }
        | Op::Refusal { dst, first, n, .. }
        | Op::Asked { dst, first, n, .. }
        | Op::Message { dst, first, n, .. }
        | Op::Call { dst, first, n, .. }
        | Op::Closure { dst, first, n, .. } => none().all(*first, *n).to(*dst),
        Op::Make { dst, first, n, .. } => none().all(*first, u16::from(*n)).to(*dst),
        // What it is asked of, before what it is given.
        Op::Query { dst, first, n, .. } | Op::Outside { dst, first, n, .. } => none().all(*first, *n + 1).to(*dst),
        Op::Record { dst, at, first } => none().all(*first, code.records[*at as usize].given).to(*dst),
        Op::Copy { dst, of, at, first } => {
            Does::of([Some(of), None]).all(*first, code.copies[*at as usize].made.given).to(*dst)
        }
        Op::Match { dst, src, asks, with, .. } => {
            Does::of([Some(src), None]).all(*with, u16::from(*asks == Matching::Replace)).to(*dst)
        }
        Op::Library { dst, recv, first, n, .. } => Does::of([Some(recv), None]).all(*first, u16::from(*n)).to(*dst),
        Op::Apply { dst, func, first, n } => Does::of([Some(func), None]).all(*first, *n).to(*dst),
        Op::ListOf { src, .. }
        | Op::SecretOr { src, .. }
        | Op::Walk { src, .. }
        | Op::SkipRows { many: src }
        | Op::Keep(src)
        | Op::KeepValue(src) => Does::of([Some(src), None]),
        Op::KeepBy { key, value } => Does::of([Some(key), Some(value)]),
        Op::Server(_) | Op::Leave { .. } | Op::Gather | Op::Totalled(_) | Op::TriedAll => none(),
        // What it keeps, and what that goes by.
        Op::Best { kept, value, key, .. } => Does::of([Some(value), Some(key)]).all(*kept, 2).writing(*kept, 2),
        Op::Kept { dst, kept } => none().all(*kept, 2).to(*dst),
        Op::Tally { total, src } | Op::AddTo { total, src } => {
            Does { counts: Some(*total), ..Does::of([Some(src), None]) }
        }
        Op::Under { found, list, key, .. } => Does { counts: Some(*found), ..Does::of([Some(list), Some(key)]) },
        Op::UnlessIs { src, to, .. } | Op::Unless { src, to } | Op::When { src, to } => {
            Does::of([Some(src), None]).or(*to, On::Both)
        }
        Op::UnlessBin { a, b, to, .. } => Does::of([Some(a), Some(b)]).or(*to, On::Both),
        Op::BindSome { dst, src, to } | Op::BindErr { dst, src, to } => {
            Does::of([Some(src), None]).to(*dst).or(*to, On::Next)
        }
        Op::BindHeld { src, at, first, to } => {
            Does::of([Some(src), None]).writing(*first, code.helds[*at as usize].n).or(*to, On::Next)
        }
        Op::BindAt { dst, held, key, to } => Does::of([Some(held), Some(key)]).to(*dst).or(*to, On::Next),
        Op::FieldOr { dst, src, to, .. } => Does::of([Some(src), None]).to(*dst).or(*to, On::Jump),
        Op::IfMessage { other, .. } => none().or(*other, On::Both),
        Op::Along { to, .. } | Op::Tried { to } => none().or(*to, On::Both),
        Op::Next { top, .. } => none().or(*top, On::Both),
        Op::UpTo { item, to, top, .. } => Does { counts: Some(*item), ..Does::of([Some(to), None]) }.or(*top, On::Both),
        Op::Jump(to) | Op::Loop { top: to, .. } => none().or(*to, On::Both).ends(),
        Op::Return(src) | Op::Gave(src) => Does::of([Some(src), None]).ends(),
        Op::Fail(_) | Op::End => none().ends(),
        Op::MathOf { .. } | Op::MathBy { .. } | Op::UnlessOf { .. } | Op::UnlessBy { .. } => {
            unreachable!("written once the reads of the others are settled")
        }
    }
}

/// Whether an operation goes on with the next one, and the other it goes on with. A text goes on where its table says.
pub(super) fn ways(mut op: Op, code: &Code) -> (bool, Option<u32>) {
    let does = does(&mut op, code);
    (does.next, does.to)
}

// A set of the places of a frame.
#[derive(Clone, PartialEq, Eq)]
struct Places(Box<[u64]>);

impl Places {
    fn new(slots: u16) -> Places {
        Places(vec![0; usize::from(slots).div_ceil(64)].into())
    }

    fn put(&mut self, slot: u16) {
        self.0[usize::from(slot / 64)] |= 1 << (slot % 64);
    }

    // All of so many places one after another.
    fn take(&mut self, (first, n): (u16, u16)) {
        for slot in first..first + n {
            self.0[usize::from(slot / 64)] &= !(1 << (slot % 64));
        }
    }

    fn has(&self, slot: u16) -> bool {
        self.0[usize::from(slot / 64)] & (1 << (slot % 64)) != 0
    }

    fn join(&mut self, other: &Places) {
        self.0.iter_mut().zip(&other.0).for_each(|(held, more)| *held |= more);
    }
}

// The place of the frame an operand reads, itself or a field of what is there.
fn slot_of(src: Src) -> Option<u16> {
    match src {
        Src::Slot(slot) | Src::Take(slot) | Src::Of(slot, _) => Some(slot),
        Src::Const(_) | Src::Row(_) | Src::OfRow(..) => None,
    }
}

/// Marks each operand that is the last read of its place as the operation's to take, and no other. `binds` are the places
/// read once the function has given its value.
#[allow(clippy::too_many_lines)]
pub(super) fn settle(code: &Code, ops: &mut [Op], slots: u16, binds: &[u16]) {
    if slots == 0 {
        return;
    }
    // A run of operations begins where one goes on elsewhere to, and after one that does; the arguments of a text begin
    // one each, and end where the text goes on from.
    let mut begins = vec![false; ops.len() + 1];
    begins[0] = true;
    let mut texts: Vec<Option<usize>> = vec![None; ops.len()];
    for at in 0..ops.len() {
        if let Op::Phrase { at: phrase, .. } = ops[at] {
            let text = &code.phrases[phrase as usize];
            texts[at] = Some(phrase as usize);
            begins[at + 1] = true;
            for start in text.args.iter().copied().chain([text.after as usize]) {
                begins[start] = true;
                if start > at + 1 {
                    texts[start - 1] = Some(phrase as usize);
                }
            }
        }
        let does = does(&mut ops[at], code);
        if let Some(to) = does.to {
            begins[to as usize] = true;
        }
        if does.to.is_some() || !does.next {
            begins[at + 1] = true;
        }
    }
    let starts: Vec<usize> = (0..ops.len()).filter(|at| begins[*at]).collect();
    let mut run_at = vec![0; ops.len() + 1];
    for (run, start) in starts.iter().enumerate() {
        run_at[*start] = run;
    }
    let none = Places::new(slots);
    let mut entered: Vec<Places> = vec![none.clone(); starts.len()];
    // What is live after the last operation of a run on the way it takes a value away on, and on every way.
    let after = |at: usize, does: &Does, entered: &[Places]| -> (Places, Places) {
        let of = |to: usize| entered.get(run_at[to]).unwrap_or(&none);
        if let Some(text) = texts[at] {
            let text = &code.phrases[text];
            let mut on = of(text.after as usize).clone();
            if let Some((dst, _)) = does.writes {
                on.take(dst);
            }
            // An argument is worked out as often as its text shows it.
            text.args.iter().for_each(|start| on.join(of(*start)));
            if does.writes.is_none() {
                on.put(text.arg);
            }
            return (on.clone(), on);
        }
        let mut next = if does.next { of(at + 1).clone() } else { none.clone() };
        let mut jump = does.to.map_or_else(|| none.clone(), |to| of(to as usize).clone());
        if let Some((dst, on)) = does.writes {
            if on != On::Jump {
                next.take(dst);
            }
            if on != On::Next {
                jump.take(dst);
            }
        }
        let own = next.clone();
        next.join(&jump);
        // Only `BindSome` takes on one way: the value it does not find is where it was.
        let both = !matches!(does.writes, Some((_, On::Next)));
        (if both { next.clone() } else { own }, next)
    };
    let mut changed = true;
    let mut settled = false;
    while changed || !settled {
        // The last pass, once no run learns more, marks the reads.
        settled = !changed;
        changed = false;
        for (run, start) in starts.iter().enumerate().rev() {
            let end = starts.get(run + 1).copied().unwrap_or(ops.len());
            let mut live = none.clone();
            for at in (*start..end).rev() {
                let op = &mut ops[at];
                let holes: Vec<u16> = match op {
                    Op::Interp { at, .. } => code.interps[*at as usize]
                        .iter()
                        .filter_map(|piece| match piece {
                            Piece::Hole(src) => slot_of(*src),
                            Piece::Lit(_) => None,
                        })
                        .collect(),
                    Op::Return(_) => binds.to_vec(),
                    _ => Vec::new(),
                };
                let mut does = does(op, code);
                let mut kept = None;
                if at + 1 == end {
                    let (own, on) = after(at, &does, &entered);
                    kept = Some(own);
                    live = on;
                } else if let Some((dst, _)) = does.writes {
                    live.take(dst);
                }
                let read = does.reads.each_ref().map(|src| src.as_deref().and_then(|src| slot_of(*src)));
                let (first, n) = does.all;
                if settled {
                    for src in does.reads.iter_mut().flatten() {
                        if let Src::Slot(slot) | Src::Take(slot) = **src {
                            let once = read.iter().flatten().filter(|held| **held == slot).count() == 1
                                && !(first..first + n).contains(&slot)
                                && does.counts != Some(slot)
                                && !holes.contains(&slot);
                            let last = once && !kept.as_ref().unwrap_or(&live).has(slot);
                            **src = if last { Src::Take(slot) } else { Src::Slot(slot) };
                        }
                    }
                }
                read.into_iter().flatten().chain(first..first + n).chain(does.counts).chain(holes).for_each(|slot| {
                    live.put(slot);
                });
            }
            if live != entered[run] {
                entered[run] = live;
                changed = true;
            }
        }
    }
}
