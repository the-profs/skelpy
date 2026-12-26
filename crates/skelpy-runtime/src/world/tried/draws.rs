//! The row of whole numbers that the values of a test are made from, each at most as large as its place asks: a seed
//! chooses them, and a smaller value is one made from a smaller row, whatever its kind is. So what makes a value never
//! says how it is made smaller, and what holds of the values a test is for holds of every smaller one that is tried.

use super::super::simulate::Random;

/// A value that has forms, each of numbers of its own: which of the values of the test it is in, and which of the kinds
/// of that it is of.
pub(super) type Forms = (usize, usize);

/// A part of a row, which another can stand for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Part {
    /// Its first number.
    pub(super) from: usize,
    /// The number after its last.
    pub(super) to: usize,
    /// The value that it makes; none for an item of a list, which can be left out.
    pub(super) of: Option<Forms>,
}

/// The numbers that values are made from again.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Row {
    /// The numbers.
    pub(super) numbers: Vec<u128>,
    /// A value that is the simplest of its kind, and the place where it would start, as none of the numbers are its.
    pub(super) simplest: Option<(usize, Forms)>,
}

// Where the numbers come from: a seed, which chooses each, or a row, and 0 for each past its end.
enum From<'d> {
    Seed(&'d mut Random),
    // How many of them are read.
    Row(&'d Row, usize),
}

/// The numbers taken so far, and where the next comes from.
pub(super) struct Draws<'d> {
    from: From<'d>,
    // Whether each is 0, in a value that is the simplest of its kind.
    is_simplest: bool,
    /// The numbers.
    pub(super) row: Vec<u128>,
    /// Its parts, each after those in it.
    pub(super) parts: Vec<Part>,
    /// Which of the values of the test is made.
    pub(super) value: usize,
}

impl<'d> Draws<'d> {
    /// Those a seed chooses.
    pub(super) fn of_seed(random: &'d mut Random) -> Draws<'d> {
        Draws { from: From::Seed(random), is_simplest: false, row: Vec::new(), parts: Vec::new(), value: 0 }
    }

    /// Those of a row.
    pub(super) fn of_row(row: &'d Row) -> Draws<'d> {
        Draws { from: From::Row(row, 0), is_simplest: false, row: Vec::new(), parts: Vec::new(), value: 0 }
    }

    /// What the seed chooses, for the numbers that say it; none where a row says them.
    pub(super) fn chosen<T>(&mut self, choose: impl FnOnce(&mut Random) -> T) -> Option<T> {
        if let From::Seed(random) = &mut self.from { Some(choose(random)) } else { None }
    }

    /// The next number, at most `most`: what the seed chose, or what the row says.
    pub(super) fn next(&mut self, most: u128, chosen: Option<u128>) -> u128 {
        let said = match &mut self.from {
            _ if self.is_simplest => 0,
            From::Seed(_) => chosen.unwrap_or(0),
            From::Row(row, read) => {
                *read += 1;
                row.numbers.get(*read - 1).copied().unwrap_or(0)
            }
        };
        let next = said.min(most);
        self.row.push(next);
        next
    }

    /// The next number, at most `most`, which the seed chooses with `choose`.
    pub(super) fn number(&mut self, most: u128, choose: impl FnOnce(&mut Random) -> u128) -> u128 {
        let chosen = self.chosen(choose);
        self.next(most, chosen)
    }

    /// One of two, the first the simpler, the second so many times in a hundred.
    pub(super) fn second(&mut self, times: usize) -> bool {
        self.number(1, |random| u128::from(random.below(100) < times)) == 1
    }

    /// A whole number from `least` to `most`, the simpler the nearer to 0, and one above it before one below. Now and then
    /// it is one of the row already, for what a program does with two that are the same.
    pub(super) fn whole(&mut self, least: i128, most: i128, choose: impl FnOnce(&mut Random) -> i128) -> i128 {
        let chosen = if let From::Seed(random) = &mut self.from {
            // What 0 and 1 say is most often another thing than a number.
            let before = || self.row.iter().rev().take(LAST).copied().filter(|n| *n > 1);
            let again = if random.below(8) == 0 { before().nth(random.below(before().count())) } else { None };
            Some(again.and_then(|n| i128::try_from(n).ok()).unwrap_or_else(|| choose(random)).clamp(least, most))
        } else {
            None
        };
        if least >= 0 {
            return least.saturating_add_unsigned(self.next(most.abs_diff(least), chosen.map(|n| n.abs_diff(least))));
        }
        if most <= 0 {
            return most.saturating_sub_unsigned(self.next(most.abs_diff(least), chosen.map(|n| n.abs_diff(most))));
        }
        let is_below = self.next(1, chosen.map(|n| u128::from(n < 0))) == 1;
        let size = self.next(if is_below { least } else { most }.unsigned_abs(), chosen.map(i128::unsigned_abs));
        if is_below { 0i128.saturating_sub_unsigned(size) } else { 0i128.saturating_add_unsigned(size) }
    }

    /// The items of a list, as many as the seed chooses, each of which can be left out.
    pub(super) fn items<T>(
        &mut self,
        many: impl FnOnce(&mut Random) -> usize,
        mut item: impl FnMut(&mut Self, usize) -> T,
    ) -> Vec<T> {
        let many = self.chosen(many);
        let mut items = Vec::new();
        loop {
            let from = self.row.len();
            if self.next(1, many.map(|many| u128::from(items.len() < many))) == 0 {
                return items;
            }
            items.push(item(self, items.len()));
            self.parts.push(Part { from, to: self.row.len(), of: None });
        }
    }

    /// What makes a value that has forms, of a kind by its place.
    pub(super) fn forms<T>(&mut self, kind: usize, make: impl FnOnce(&mut Self) -> T) -> T {
        let (from, of, was_simplest) = (self.row.len(), (self.value, kind), self.is_simplest);
        if let From::Row(row, read) = &self.from {
            self.is_simplest |= row.simplest == Some((*read, of));
        }
        let value = make(self);
        self.is_simplest = was_simplest;
        self.parts.push(Part { from, to: self.row.len(), of: Some(of) });
        value
    }
}

// How many of the numbers before one it may be the same as.
const LAST: usize = 16;

/// Whether a row is smaller than another: a shorter one, and of two as long the one with the smaller number where they
/// first differ.
pub(super) fn is_smaller(row: &[u128], than: &[u128]) -> bool {
    (row.len(), row) < (than.len(), than)
}
