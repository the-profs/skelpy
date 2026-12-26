//! A pattern looked for in a text, in a time that grows with the text and never faster.
//!
//! The text is read once from its end to its start, and at each place it is known which steps of the pattern take the
//! character there and then go on to the end of it: a set of steps, which with the class of the character before gives
//! the set of the place before. So where a match starts is known, and from there it is followed forward, always by the
//! first of its ways that goes on to be found, so none is gone back on, and what each group takes is found on the way.
//! Every match of a text is found in that one reading, so many matches take no longer than one.
//!
//! A set met once is kept with what comes before it for each class, so a character is a look in a table. The sets are
//! as many as the places at most; what is kept of them is let go when it grows past a bound, and a text that takes that,
//! or a very long one, is gone through a second time, a piece at a time, so what is known of each place is held for one
//! piece alone.

// A pattern is of so many parts that a step, a row, and a mark of it are each a number of 32 bits.
#![allow(clippy::cast_possible_truncation)]

use super::program::{Beside, Program, Step};
use crate::map::Map;

/// Set beside the row of a place where a match may start.
const STARTS: u32 = 1 << 31;
/// A cell not worked out yet.
const UNKNOWN: u64 = u32::MAX as u64;
/// How many characters are read before what they took is counted, and what is kept is looked at.
const FEW: usize = 1024;
/// How many characters what is known of each place is held for at most.
const PIECE: usize = 1024 * FEW;
/// How many bytes of rows are kept from a piece to the next, or from a text to the next.
const KEPT: usize = 1 << 19;
/// How many ways on are kept.
const WAYS: usize = 256;
/// Where a way on ends, with the pattern done.
const END: u32 = u32::MAX;

/// A place no mark was made at.
pub(super) const NOWHERE: usize = usize::MAX;

/// What is said of a text that would take more steps than are left.
#[derive(Debug, PartialEq, Eq)]
pub struct Spent;

/// The sets of steps met so far. Each is a row, by the number of its first cell: a cell for each class, and one for the
/// start of the text, which holds the row of the place before, and whether a match may start between the two; and in its
/// upper half the reading that last came to it.
#[derive(Debug, Default)]
pub(super) struct Rows {
    cells: Vec<u64>,
    // The steps of each row, a bit for each of those that take a character, and what is after its place: its key.
    keys: Vec<u64>,
    known: Map<Box<[u64]>, u32>,
    // The reading of a few characters this is, and how many cells it is the first to come to.
    reading: u32,
    fresh: u64,
    // The steps gone through, by the round they last were in.
    seen: Vec<u32>,
    round: u32,
    todo: Vec<u32>,
    key: Vec<u64>,
    // The ways on gone last, but those that make a mark.
    ways: Vec<Way>,
    back: Vec<Back>,
}

// The step that comes after the next character, from a step at a place of a row.
#[derive(Clone, Copy, Debug)]
struct Way {
    from: u64,
    then: u32,
}

const NO_WAY: Way = Way { from: u64::MAX, then: END };

// Where to go on if the way gone does not lead on, or a mark to put back as it was.
#[derive(Clone, Copy, Debug)]
enum Back {
    To(u32),
    Mark(u32, usize),
}

/// A pattern in a text.
pub(super) struct Walk<'a> {
    program: &'a Program,
    rows: &'a mut Rows,
    text: &'a str,
    // The row of each place of this piece, from its last to its first.
    piece: Vec<u32>,
    // The pieces still to come, the next one last: where each ends, and the key of the row there.
    pieces: Vec<(usize, Box<[u64]>)>,
    // Where the next match is looked for: its byte, and its place in the piece.
    at: usize,
    nth: usize,
    // Where the last one ended.
    last: Option<usize>,
    /// Where each mark was made in it.
    pub marks: Vec<usize>,
}

impl Program {
    // How many cells a row has.
    fn width(&self) -> usize {
        self.classes() + 1
    }

    // How many words the steps of a row are.
    fn words(&self) -> usize {
        self.takes.len().div_ceil(64)
    }

    // The class of the character that ends at a byte, and where it starts.
    #[inline(always)]
    #[allow(clippy::inline_always)]
    fn before(&self, text: &str, end: usize) -> (usize, usize) {
        let byte = text.as_bytes()[end - 1];
        if byte < 128 {
            return (self.of_ascii(byte), end - 1);
        }
        let c = text[..end].chars().next_back().unwrap_or_default();
        (self.of_other(c), end - c.len_utf8())
    }

    // Takes the steps of a few characters read from those left. A character is a look in a table, eight of them a step.
    // A cell is worked out from as many steps as the pattern has, which is what a text made to come to a new one at each
    // character takes; those a few characters come to in any text are not counted, since most are kept from another.
    fn count(&self, characters: usize, fresh: u64, left: &mut u64) -> Result<(), Spent> {
        const NOT_COUNTED: u64 = 8 * 1024;
        let worked = (fresh * (8 + self.steps.len() as u64)).saturating_sub(NOT_COUNTED);
        spend(left, characters as u64 / 8 + worked / 4)
    }
}

fn spend(left: &mut u64, steps: u64) -> Result<(), Spent> {
    *left = left.checked_sub(steps).ok_or(Spent)?;
    Ok(())
}

impl Rows {
    // Ready for another text.
    fn renew(&mut self, program: &Program) {
        if self.is_large() || self.seen.is_empty() {
            self.reset(program);
        }
    }

    fn reset(&mut self, program: &Program) {
        self.cells.clear();
        self.keys.clear();
        self.known.clear();
        self.seen.resize(program.steps.len(), 0);
        self.ways.clear();
        self.ways.resize(WAYS, NO_WAY);
    }

    fn is_large(&self) -> bool {
        // A key is kept twice, with its row and as what the row is found by.
        (self.cells.len() + 2 * self.keys.len()) * size_of::<u64>() > KEPT
    }

    // The row of `self.key`.
    fn row(&mut self, program: &Program) -> u32 {
        if let Some(row) = self.known.get(&*self.key) {
            return *row;
        }
        let row = self.cells.len() as u32;
        self.cells.resize(self.cells.len() + program.width(), UNKNOWN);
        self.keys.extend_from_slice(&self.key);
        self.known.insert(self.key.as_slice().into(), row);
        row
    }

    fn row_of(&mut self, program: &Program, key: &[u64]) -> u32 {
        self.key.clear();
        self.key.extend_from_slice(key);
        self.row(program)
    }

    // The row of the end of a text: no step takes a character, and the pattern may be done.
    fn end(&mut self, program: &Program) -> u32 {
        self.key.clear();
        self.key.resize(program.words(), 0);
        self.key.push(tail(Beside::Nothing, true));
        self.row(program)
    }

    // Where the key of a row is.
    fn key_at(program: &Program, row: u32) -> std::ops::Range<usize> {
        let size = program.words() + 1;
        let at = row as usize / program.width() * size;
        at..at + size
    }

    // Lets go of every row but this one, which is another then.
    fn keep(&mut self, program: &Program, row: u32) -> u32 {
        let key: Box<[u64]> = self.keys[Rows::key_at(program, row)].into();
        self.reset(program);
        self.row_of(program, &key)
    }

    // Another few characters to read.
    fn read_on(&mut self) {
        self.fresh = 0;
        self.reading = self.reading.wrapping_add(1);
        if self.reading == 0 {
            for cell in &mut self.cells {
                *cell &= u64::from(u32::MAX);
            }
            self.reading = 1;
        }
    }

    // A round of steps, none of them gone through yet.
    fn new_round(&mut self) {
        self.round = self.round.wrapping_add(1);
        if self.round == 0 {
            self.seen.fill(0);
            self.round = 1;
        }
    }

    fn goes_new(&mut self, step: u32) -> bool {
        let seen = &mut self.seen[step as usize];
        let new = *seen != self.round;
        *seen = self.round;
        new
    }

    // The cell of a row for a class, or for the start of the text.
    #[inline(always)]
    #[allow(clippy::inline_always)]
    fn cell(&mut self, program: &Program, row: u32, class: usize) -> u32 {
        let cell = self.cells[row as usize + class];
        if (cell >> 32) as u32 == self.reading { cell as u32 } else { self.come_to(program, row, class) }
    }

    // The same, the first time in a few characters.
    #[cold]
    #[inline(never)]
    fn come_to(&mut self, program: &Program, row: u32, class: usize) -> u32 {
        self.fresh += 1;
        let at = row as usize + class;
        let was = self.cells[at] & u64::from(u32::MAX);
        let cell = if was == UNKNOWN { self.work_out(program, row, class) } else { was as u32 };
        self.cells[at] = u64::from(self.reading) << 32 | u64::from(cell);
        cell
    }

    // From the steps of the row, back through those that take no character, and then those before that take one of the
    // class.
    fn work_out(&mut self, program: &Program, row: u32, class: usize) -> u32 {
        self.new_round();
        self.todo.clear();
        let before = program.beside.get(class).copied().unwrap_or(Beside::Nothing);
        let key = Rows::key_at(program, row);
        let words = key.len() - 1;
        let (after, done) = read_tail(self.keys[key.end - 1]);
        for (word, bits) in self.keys[key].iter().take(words).enumerate() {
            let mut bits = *bits;
            while bits != 0 {
                let step = program.takes[word * 64 + bits.trailing_zeros() as usize];
                bits &= bits - 1;
                self.seen[step as usize] = self.round;
                self.todo.push(step);
            }
        }
        if done {
            self.seen[program.done as usize] = self.round;
            self.todo.push(program.done);
        }
        while let Some(step) = self.todo.pop() {
            for from in program.right_before(step) {
                let open = match program.steps[*from as usize] {
                    Step::At { place, .. } => place.is(before, after),
                    _ => true,
                };
                if open && self.goes_new(*from) {
                    self.todo.push(*from);
                }
            }
        }
        let starts = if self.seen[program.start as usize] == self.round { STARTS } else { 0 };
        self.key.clear();
        self.key.resize(words, 0);
        for (nth, then) in program.taking.get(class).into_iter().flatten() {
            if self.seen[*then as usize] == self.round {
                self.key[*nth as usize / 64] |= 1 << (nth % 64);
            }
        }
        self.key.push(tail(before, !program.whole));
        self.row(program) | starts
    }

    // The step after the next character, from this one, at a place, by the first way that goes on to be found; `END`
    // where the pattern is done. The marks on the way are made at this byte.
    #[inline(always)]
    #[allow(clippy::inline_always)]
    fn go(&mut self, program: &Program, step: u32, row: u32, before: Beside, marks: &mut [usize], byte: usize) -> u32 {
        // What is before a place is another number of the step.
        let from = u64::from(row) << 32 | u64::from(step) << 2 | before as u64;
        let nth = (row as usize).wrapping_mul(31).wrapping_add(step as usize) % WAYS;
        let way = self.ways[nth];
        if way.from == from {
            return way.then;
        }
        let then = self.go_first(program, step, row, before, marks, byte);
        if !self.back.iter().any(|back| matches!(back, Back::Mark(..))) {
            self.ways[nth] = Way { from, then };
        }
        then
    }

    // The same, looked for. What is left in `back` is what the way would go back to.
    #[inline(never)]
    fn go_first(
        &mut self,
        program: &Program,
        step: u32,
        row: u32,
        before: Beside,
        marks: &mut [usize],
        byte: usize,
    ) -> u32 {
        let key = Rows::key_at(program, row);
        let (after, done) = read_tail(self.keys[key.end - 1]);
        self.new_round();
        self.back.clear();
        self.back.push(Back::To(step));
        while let Some(back) = self.back.pop() {
            let mut step = match back {
                Back::To(step) => step,
                Back::Mark(mark, was) => {
                    marks[mark as usize] = was;
                    continue;
                }
            };
            while self.goes_new(step) {
                step = match program.steps[step as usize] {
                    Step::Take { nth, then } => {
                        if self.keys[key.start + nth as usize / 64] >> (nth % 64) & 1 == 1 {
                            return then;
                        }
                        break;
                    }
                    Step::Either { first, second } => {
                        self.back.push(Back::To(second));
                        first
                    }
                    Step::At { place, then } if place.is(before, after) => then,
                    Step::Mark { mark, then } => {
                        self.back.push(Back::Mark(mark, marks[mark as usize]));
                        marks[mark as usize] = byte;
                        then
                    }
                    Step::Done if done => return END,
                    Step::At { .. } | Step::Done => break,
                };
            }
        }
        END
    }
}

// What is after the place of a row, and whether the pattern may be done there, as the last word of its key.
fn tail(after: Beside, done: bool) -> u64 {
    after as u64 | u64::from(done) << 2
}

fn read_tail(tail: u64) -> (Beside, bool) {
    let after = match tail & 3 {
        0 => Beside::Nothing,
        1 => Beside::Line,
        2 => Beside::Word,
        _ => Beside::Other,
    };
    (after, tail & 4 != 0)
}

/// Whether a pattern is found in a text, or is all of it when it is of a whole text.
pub(super) fn is_in(program: &Program, rows: &mut Rows, text: &str, left: &mut u64) -> Result<bool, Spent> {
    let text = program.looked_at(text);
    rows.renew(program);
    let mut row = rows.end(program);
    let mut end = text.len();
    while end > 0 {
        rows.read_on();
        let mut n = 0;
        while end > 0 && n < FEW {
            let (class, start) = program.before(text, end);
            let cell = rows.cell(program, row, class);
            if cell & STARTS != 0 && !program.whole {
                program.count(n, rows.fresh, left)?;
                return Ok(true);
            }
            row = cell & !STARTS;
            end = start;
            n += 1;
        }
        program.count(n, rows.fresh, left)?;
        // Of all of a text, nothing goes on from here.
        let key = Rows::key_at(program, row);
        if !read_tail(rows.keys[key.end - 1]).1 && rows.keys[key.start..key.end - 1].iter().all(|steps| *steps == 0) {
            return Ok(false);
        }
        if rows.is_large() {
            row = rows.keep(program, row);
        }
    }
    rows.read_on();
    Ok(rows.cell(program, row, program.classes()) & STARTS != 0)
}

impl<'a> Walk<'a> {
    /// The matches of a pattern in a text, from the first.
    pub fn of(
        program: &'a Program,
        rows: &'a mut Rows,
        text: &'a str,
        marks: usize,
        left: &mut u64,
    ) -> Result<Walk<'a>, Spent> {
        let text = program.looked_at(text);
        rows.renew(program);
        let row = rows.end(program);
        let mut walk = Walk {
            program,
            rows,
            text,
            piece: Vec::with_capacity(PIECE.min(text.len()) + 1),
            pieces: Vec::new(),
            at: 0,
            nth: 0,
            last: None,
            marks: vec![NOWHERE; marks],
        };
        walk.pieces.push((text.len(), walk.rows.keys[Rows::key_at(program, row)].into()));
        walk.read(row, text.len(), 0, Some(left))?;
        // The last of them is the first of the text, which was read just now.
        walk.pieces.pop();
        Ok(walk)
    }

    // The rows of the places from one byte back to another. The first time through a text, its steps are counted, and
    // each piece but the first of the text is only marked where it ends.
    fn read(&mut self, mut row: u32, mut end: usize, first: usize, mut left: Option<&mut u64>) -> Result<(), Spent> {
        self.piece.clear();
        while end > first {
            self.rows.read_on();
            let from = self.piece.len();
            self.piece.resize(from + FEW.min(end - first), 0);
            let mut n = 0;
            for place in &mut self.piece[from..] {
                if end == first {
                    break;
                }
                let (class, start) = self.program.before(self.text, end);
                let cell = self.rows.cell(self.program, row, class);
                *place = row | cell & STARTS;
                row = cell & !STARTS;
                end = start;
                n += 1;
            }
            self.piece.truncate(from + n);
            let Some(left) = left.as_deref_mut() else { continue };
            self.program.count(n, self.rows.fresh, left)?;
            let large = self.rows.is_large();
            if end > first && (large || self.piece.len() >= PIECE) {
                if large {
                    row = self.rows.keep(self.program, row);
                }
                self.pieces.push((end, self.rows.keys[Rows::key_at(self.program, row)].into()));
                self.piece.clear();
            }
        }
        // The place the piece starts at, which is after a character of the one before it.
        let class = if end == 0 { self.program.classes() } else { self.program.before(self.text, end).0 };
        self.rows.read_on();
        let cell = self.rows.cell(self.program, row, class);
        self.piece.push(row | cell & STARTS);
        self.nth = self.piece.len() - 1;
        Ok(())
    }

    // One character on.
    #[inline(always)]
    #[allow(clippy::inline_always)]
    fn step(&mut self) {
        self.at += match self.text.as_bytes()[self.at] {
            0..0x80 => 1,
            0x80..0xe0 => 2,
            0xe0..0xf0 => 3,
            _ => 4,
        };
        self.nth -= 1;
        if self.nth == 0 {
            self.next_piece();
        }
    }

    #[cold]
    #[inline(never)]
    fn next_piece(&mut self) {
        let Some((end, key)) = self.pieces.pop() else { return };
        self.rows.renew(self.program);
        let row = self.rows.row_of(self.program, &key);
        // Its steps are not counted again, so there are always enough.
        let _ = self.read(row, end, self.at, None);
    }

    /// The next match, from its first byte to past its last, with its marks made; none when there is no other.
    pub fn find(&mut self, left: &mut u64) -> Result<Option<(usize, usize)>, Spent> {
        loop {
            while self.piece[self.nth] & STARTS == 0 {
                if self.at == self.text.len() {
                    return Ok(None);
                }
                self.step();
            }
            let start = self.at;
            self.follow();
            // A character gone through is as many looks as the pattern has ways on from a step, some of all its steps.
            let gone = (self.at - start) as u64;
            spend(left, 1 + gone * (16 + self.program.steps.len() as u64) / 64)?;
            // One with no character is not right after another match.
            if start < self.at || self.last != Some(start) {
                self.last = Some(self.at);
                return Ok(Some((start, self.at)));
            }
            if self.at == self.text.len() {
                return Ok(None);
            }
            self.step();
        }
    }

    // Goes to the end of the match that starts here.
    fn follow(&mut self) {
        for mark in &mut self.marks {
            *mark = NOWHERE;
        }
        let mut step = self.program.start;
        loop {
            let before = match self.at {
                _ if !self.program.places => Beside::Other,
                0 => Beside::Nothing,
                at => self.program.beside[self.program.before(self.text, at).0],
            };
            let row = self.piece[self.nth] & !STARTS;
            step = self.rows.go(self.program, step, row, before, &mut self.marks, self.at);
            if step == END {
                return;
            }
            self.step();
        }
    }
}
