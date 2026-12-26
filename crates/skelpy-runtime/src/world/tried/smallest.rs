//! The smallest row that breaks a test, looked for from one that does: with items left out, with a tree that is in
//! another in its place, and with smaller numbers, for as long as one of these still breaks it.

use super::draws::{Part, Row, is_smaller};
use std::collections::HashSet;

/// How many rows are tried at most, for one that is broken by most of them and costs much to run.
const TRIED: usize = 2000;

/// A row that breaks a test.
pub(super) struct Breaks<B> {
    /// Its numbers.
    pub(super) row: Vec<u128>,
    /// Its parts.
    pub(super) parts: Vec<Part>,
    /// What broke.
    pub(super) broke: B,
}

/// The smallest that is found from one, with `run` to say whether a row breaks the test in the same way.
pub(super) fn smallest<B>(first: Breaks<B>, run: impl FnMut(&Row) -> Option<Breaks<B>>) -> Breaks<B> {
    let mut search = Search { best: first, seen: HashSet::new(), run };
    search.is_taken(Vec::new());
    loop {
        let before = search.best.row.clone();
        search.leave_out();
        search.put_inside_out();
        search.simplify();
        search.lower();
        search.lower_alike();
        search.move_over();
        if search.best.row == before || search.seen.len() >= TRIED {
            return search.best;
        }
    }
}

struct Search<B, R> {
    best: Breaks<B>,
    seen: HashSet<Row>,
    run: R,
}

impl<B, R: FnMut(&Row) -> Option<Breaks<B>>> Search<B, R> {
    // Whether a row is smaller and breaks the test too, which is then the one to go on from.
    fn is_taken(&mut self, numbers: Vec<u128>) -> bool {
        self.takes(Row { numbers, simplest: None })
    }

    fn takes(&mut self, row: Row) -> bool {
        if self.seen.len() >= TRIED || !is_smaller(&row.numbers, &self.best.row) || self.seen.contains(&row) {
            return false;
        }
        let found = (self.run)(&row).filter(|found| is_smaller(&found.row, &self.best.row));
        self.seen.insert(row);
        let is_taken = found.is_some();
        if let Some(found) = found {
            self.best = found;
        }
        is_taken
    }

    // The parts, the widest first.
    fn parts(&self) -> Vec<Part> {
        let mut parts = self.best.parts.clone();
        parts.sort_by_key(|part| std::cmp::Reverse(part.to - part.from));
        parts
    }

    // The row with other numbers in the place of some of its own.
    fn with(&self, from: usize, to: usize, numbers: impl IntoIterator<Item = u128>) -> Vec<u128> {
        let row = &self.best.row;
        row[..from].iter().copied().chain(numbers).chain(row[to..].iter().copied()).collect()
    }

    // Each item of a list left out: half of those that are left at once, then fewer, then one.
    fn leave_out(&mut self) {
        let items =
            |search: &Self| -> Vec<Part> { search.parts().into_iter().filter(|part| part.of.is_none()).collect() };
        let mut many = items(self).len() / 2;
        while many > 1 {
            let mut at = 0;
            loop {
                let mut out = items(self);
                out.sort_by_key(|part| part.from);
                let Some(out) = out.get(at..at + many) else { break };
                let kept = |place: &usize| !out.iter().any(|part| (part.from..part.to).contains(place));
                let row = &self.best.row;
                let left = (0..row.len()).filter(kept).map(|place| row[place]).collect();
                if !self.is_taken(left) {
                    at += many;
                }
            }
            many /= 2;
        }
        let mut at = 0;
        while let Some(part) = items(self).get(at).copied() {
            if !self.is_taken(self.with(part.from, part.to, [])) {
                at += 1;
            }
        }
    }

    // A record or an enum that holds one of its own kind, with that in its place.
    fn put_inside_out(&mut self) {
        let mut at = 0;
        while let Some(part) = self.parts().get(at).copied() {
            let is_in = |one: &Part| one.of == part.of && one.from > part.from && one.to <= part.to;
            let inner: Vec<Part> = self.parts().into_iter().filter(|one| part.of.is_some() && is_in(one)).collect();
            let put = |search: &mut Self| {
                inner.iter().rev().any(|one| {
                    let numbers = search.best.row[one.from..one.to].to_vec();
                    search.is_taken(search.with(part.from, part.to, numbers))
                })
            };
            if !put(self) {
                at += 1;
            }
        }
    }

    // Each value that has forms as the simplest of its kind.
    fn simplify(&mut self) {
        let mut at = 0;
        while let Some(part) = self.parts().get(at).copied() {
            if let Some(of) = part.of {
                self.takes(Row { numbers: self.with(part.from, part.to, []), simplest: Some((part.from, of)) });
            }
            at += 1;
        }
    }

    // Whether a number can be another, with the numbers after it as they are or, where it says which form a value is of,
    // without those of the form it was.
    fn is_lowered(&mut self, at: usize, to: u128) -> bool {
        let forms = self.best.parts.iter().filter(|part| part.of.is_some() && part.from == at && part.to > at + 1);
        let end = forms.map(|part| part.to).min();
        self.is_taken(self.with(at, at + 1, [to])) || end.is_some_and(|end| self.is_taken(self.with(at, end, [to])))
    }

    // Each number as small as it goes.
    fn lower(&mut self) {
        for at in (0..self.best.row.len()).rev() {
            self.by_halves(at, |search, to| search.is_lowered(at, to));
        }
    }

    // Two numbers that are the same as small as they go together, for what breaks a test because it is there twice.
    fn lower_alike(&mut self) {
        for at in 0..self.best.row.len() {
            for other in at + 1..self.best.row.len() {
                let is_alike = |search: &Self| {
                    let number = search.best.row.get(at);
                    number.is_some_and(|n| *n > 0) && number == search.best.row.get(other)
                };
                if is_alike(self) {
                    self.by_halves(at, |search, to| {
                        let mut row = search.with(at, at + 1, [to]);
                        row[other] = to;
                        is_alike(search) && search.is_taken(row)
                    });
                }
            }
        }
    }

    // The least that a number can be, looked for by halves, with what tries it.
    fn by_halves(&mut self, at: usize, mut is_taken: impl FnMut(&mut Self, u128) -> bool) {
        let Some(n) = self.best.row.get(at).copied().filter(|n| *n > 0) else { return };
        if is_taken(self, 0) {
            return;
        }
        let (mut held, mut broke) = (0, n);
        while broke - held > 1 {
            let half = held + (broke - held) / 2;
            if is_taken(self, half) {
                // What it says of the rest may have made the row another.
                match self.best.row.get(at) {
                    Some(now) if *now <= half => broke = *now,
                    _ => return,
                }
            } else {
                held = half;
            }
            if broke <= held {
                return;
            }
        }
    }

    // As much of a number as can be moved to one after it, for two that break a test by what they come to together.
    fn move_over(&mut self) {
        for at in 0..self.best.row.len() {
            for other in at + 1..at + 4 {
                let mut most = self.best.row.get(at).copied().unwrap_or(0);
                // A number that is one of two, or says that an item follows, is moved nowhere.
                while most > 1 {
                    let (Some(from), Some(to)) = (self.best.row.get(at), self.best.row.get(other)) else { return };
                    let half = most.div_ceil(2);
                    let (Some(left), Some(sum)) = (from.checked_sub(half), to.checked_add(half)) else { break };
                    let mut row = self.with(at, at + 1, [left]);
                    row[other] = sum;
                    let is_moved = self.is_taken(row);
                    most = if is_moved { most - half } else { half - 1 };
                }
            }
        }
    }
}
