//! The row of whole numbers that the values of a test are made from, each at most as large as its place asks: a seed
//! chooses them, and a smaller value is one made from a smaller row, whatever its kind is. So what makes a value never
//! says how it is made smaller, and what holds of the values a test is for holds of every smaller one that is tried.

use super::super::simulate::Random;
use super::known::{Said, Sort};
use skelpy_core::value::json::Kind;

/// A value that has forms, each of numbers of its own: which of the values of the test it is in, and which of the kinds
/// of that it is of.
pub(super) type Forms = (usize, usize);

/// What a part of a row makes, which says how it is made smaller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Makes {
    /// A value that has forms, which one inside it of the same kind, or the simplest of them, can stand for.
    Forms(Forms),
    /// An item of a list, or a character of a text, which can be left out.
    Item,
    /// All the items of a list, or the characters of a text.
    Items,
    /// A number with a point, made of three: how many places it is moved by, its sign, and its digits.
    Places,
}

/// A part of a row, which another can stand for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Part {
    /// Its first number.
    pub(super) from: usize,
    /// The number after its last.
    pub(super) to: usize,
    /// What it makes.
    pub(super) makes: Makes,
}

/// Something that the program writes, to be in a value of the test: which of them, and what. Its place is one of those
/// in the value that can hold it, by how many are before it, and none while they are counted.
#[derive(Clone, Copy, Debug)]
pub(super) struct Put<'d> {
    pub(super) value: usize,
    pub(super) said: &'d Said,
    pub(super) at: Option<usize>,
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
    Seed(Seeded<'d>),
    // How many of them are read.
    Row(&'d Row, usize),
}

// What a seed chooses with, and what it has chosen, which it may choose again.
struct Seeded<'d> {
    random: &'d mut Random,
    put: Option<Put<'d>>,
    // Each value of more than one number that was made, by its kind, with where its numbers are.
    made: Vec<(&'d Kind, usize, usize)>,
    texts: Vec<Vec<u128>>,
    // The numbers that are taken again, from one of the row to the one after the last.
    again: Option<(usize, usize)>,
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
    /// How many places there were for what is put in one.
    pub(super) places: usize,
}

impl<'d> Draws<'d> {
    fn new(from: From<'d>) -> Draws<'d> {
        Draws { from, is_simplest: false, row: Vec::new(), parts: Vec::new(), value: 0, places: 0 }
    }

    /// Those a seed chooses, with what is put in one of its values.
    pub(super) fn of_seed(random: &'d mut Random, put: Option<Put<'d>>) -> Draws<'d> {
        Draws::new(From::Seed(Seeded { random, put, made: Vec::new(), texts: Vec::new(), again: None }))
    }

    /// Those of a row.
    pub(super) fn of_row(row: &'d Row) -> Draws<'d> {
        Draws::new(From::Row(row, 0))
    }

    /// What the seed chooses, for the numbers that say it; none where a row says them.
    pub(super) fn chosen<T>(&mut self, choose: impl FnOnce(&mut Random) -> T) -> Option<T> {
        if let From::Seed(seed) = &mut self.from { Some(choose(seed.random)) } else { None }
    }

    /// What the program writes that is to be here, in a place that can hold it.
    pub(super) fn put(&mut self, sort: Sort) -> Option<&'d Said> {
        let From::Seed(Seeded { put: Some(put), again: None, .. }) = &self.from else { return None };
        if put.value != self.value || put.said.sort() != sort {
            return None;
        }
        self.places += 1;
        (put.at == Some(self.places - 1)).then_some(put.said)
    }

    /// A value of more than one number, now and then the same as one of its kind that was made before.
    pub(super) fn with_again<T>(&mut self, kind: &'d Kind, make: impl FnOnce(&mut Self) -> T) -> T {
        let mut is_again = false;
        if let From::Seed(seed) = &mut self.from
            && seed.again.is_none()
            && seed.random.below(AGAIN) == 0
        {
            let alike: Vec<_> = seed.made.iter().filter(|(made, from, to)| *made == kind && from < to).collect();
            if !alike.is_empty() {
                let (_, from, to) = alike[seed.random.below(alike.len())];
                seed.again = Some((*from, *to));
                is_again = true;
            }
        }
        let from = self.row.len();
        let value = make(self);
        if let From::Seed(seed) = &mut self.from {
            seed.made.push((kind, from, self.row.len()));
            if is_again {
                seed.again = None;
            }
        }
        value
    }

    /// The characters of a text that was made before, now and then.
    pub(super) fn text_again(&mut self) -> Option<Vec<u128>> {
        let From::Seed(seed) = &mut self.from else { return None };
        if seed.texts.is_empty() || seed.random.below(TEXT_AGAIN) > 0 {
            return None;
        }
        Some(seed.texts[seed.random.below(seed.texts.len())].clone())
    }

    /// Keeps the characters of a text, for another that is the same or begins alike.
    pub(super) fn keep_text(&mut self, text: &[u128]) {
        if let From::Seed(seed) = &mut self.from
            && !text.is_empty()
        {
            seed.texts.push(text.to_vec());
        }
    }

    /// The next number, at most `most`: what the seed chose, or what the row says.
    pub(super) fn next(&mut self, most: u128, chosen: Option<u128>) -> u128 {
        let said = match &mut self.from {
            _ if self.is_simplest => 0,
            From::Seed(Seeded { again: Some((at, end)), .. }) if *at < *end => {
                *at += 1;
                self.row[*at - 1]
            }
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
    /// it is one of the row already, for what a program does with two that are the same, and it is `said` when something
    /// is.
    pub(super) fn whole(
        &mut self,
        least: i128,
        most: i128,
        said: Option<i128>,
        choose: impl FnOnce(&mut Random) -> i128,
    ) -> i128 {
        let chosen = if let From::Seed(seed) = &mut self.from {
            // What 0 and 1 say is most often another thing than a number.
            let before = || self.row.iter().rev().take(LAST).copied().filter(|n| *n > 1);
            let again =
                if seed.random.below(AGAIN) == 0 { before().nth(seed.random.below(before().count())) } else { None };
            let made = again.and_then(|n| i128::try_from(n).ok()).unwrap_or_else(|| choose(seed.random));
            Some(said.unwrap_or(made).clamp(least, most))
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
        let (first, many) = (self.row.len(), self.chosen(many));
        let mut items = Vec::new();
        loop {
            let from = self.row.len();
            if self.next(1, many.map(|many| u128::from(items.len() < many))) == 0 {
                self.part(first, Makes::Items);
                return items;
            }
            items.push(item(self, items.len()));
            self.part(from, Makes::Item);
        }
    }

    /// A number with a point, whose digits and the places it is moved by are the numbers from one on: these say it with
    /// the fewest digits, so that one value is made of one row.
    pub(super) fn places(&mut self, from: usize, moved: u128, digits: i128) {
        self.row.truncate(from);
        self.row.extend([moved, u128::from(digits < 0), digits.unsigned_abs()]);
        self.part(from, Makes::Places);
    }

    /// What the numbers from one on made.
    pub(super) fn part(&mut self, from: usize, makes: Makes) {
        self.parts.push(Part { from, to: self.row.len(), makes });
    }

    /// What makes a value that has forms, of a kind by its place.
    pub(super) fn forms<T>(&mut self, kind: usize, make: impl FnOnce(&mut Self) -> T) -> T {
        let (from, of, was_simplest) = (self.row.len(), (self.value, kind), self.is_simplest);
        if let From::Row(row, read) = &self.from {
            self.is_simplest |= row.simplest == Some((*read, of));
        }
        let value = make(self);
        self.is_simplest = was_simplest;
        self.part(from, Makes::Forms(of));
        value
    }
}

// How many of the numbers before one it may be the same as.
const LAST: usize = 16;

// One value in how many is chosen to be the same as one before.
const AGAIN: usize = 8;

// One text in how many is made of one before, the same or nearly.
const TEXT_AGAIN: usize = 4;

/// Whether a row is smaller than another: a shorter one, and of two as long the one with the smaller number where they
/// first differ.
pub(super) fn is_smaller(row: &[u128], than: &[u128]) -> bool {
    (row.len(), row) < (than.len(), than)
}
