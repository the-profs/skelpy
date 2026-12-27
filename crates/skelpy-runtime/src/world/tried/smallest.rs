//! The smallest row that breaks a test, looked for from one that does: with items left out, with a tree that is in
//! another in its place, and with smaller numbers, for as long as one of these still breaks it.

use super::draws::{Makes, Part, Row, is_smaller};
use std::collections::{HashMap, HashSet};

/// How many rows are tried at most, for one that is broken by most of them and costs much to run.
const TRIED: usize = 2000;

/// How many of the least numbers are tried one by one.
const FEW: u128 = 5;

/// The longest step by which a number is made smaller, when halves of it do not break the test.
const STEPS: u128 = 12;

/// The most parts that say the same of which each two are made smaller together.
const PAIRED: usize = 6;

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
        search.shorten();
        search.lower_alike();
        search.lower_twins();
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
        let items = |search: &Self| -> Vec<Part> {
            search.parts().into_iter().filter(|part| part.makes == Makes::Item).collect()
        };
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
            let is_form = matches!(part.makes, Makes::Forms(_));
            let is_in = |one: &Part| one.makes == part.makes && one.from > part.from && one.to <= part.to;
            let inner: Vec<Part> = self.parts().into_iter().filter(|one| is_form && is_in(one)).collect();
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

    // Each value that has forms as the simplest of its kind, and each list with none of its items.
    fn simplify(&mut self) {
        let mut at = 0;
        while let Some(part) = self.parts().get(at).copied() {
            match part.makes {
                Makes::Forms(of) => {
                    self.takes(Row { numbers: self.with(part.from, part.to, []), simplest: Some((part.from, of)) });
                }
                Makes::Items => {
                    self.is_taken(self.with(part.from, part.to, [0]));
                }
                Makes::Item | Makes::Places => {}
            }
            at += 1;
        }
    }

    // Each number with a point without its last digits, down or up to one that has fewer, as few as break the test.
    fn shorten(&mut self) {
        let mut at = 0;
        while let Some(part) = self.parts().get(at).copied() {
            let is_shorter = part.makes == Makes::Places
                && match self.best.row[part.from..part.to] {
                    [places, sign, digits] if places > 0 => (0..2)
                        .any(|up| self.is_taken(self.with(part.from, part.to, [places - 1, sign, digits / 10 + up]))),
                    _ => false,
                };
            if !is_shorter {
                at += 1;
            }
        }
    }

    // Whether a number can be another, with the numbers after it as they are or, where it says which form a value is of,
    // without those of the form it was.
    fn is_lowered(&mut self, at: usize, to: u128) -> bool {
        let is_form = |part: &&Part| matches!(part.makes, Makes::Forms(_)) && part.from == at && part.to > at + 1;
        let forms = self.best.parts.iter().filter(is_form);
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

    // Parts that say the same, made smaller together, for what breaks a test because one is there twice: without an item
    // in each of them, or with one of their numbers lower in each.
    fn lower_twins(&mut self) {
        let mut nth = 0;
        while let Some(twins) = self.twins().get(nth) {
            let (many, starts) = (twins[0].to - twins[0].from, twins.iter().map(|part| part.from).collect::<Vec<_>>());
            let inner = |search: &Self| -> Vec<(usize, usize)> {
                let first = twins[0];
                let is_in = |part: &&Part| part.makes == Makes::Item && part.from >= first.from && part.to <= first.to;
                search
                    .best
                    .parts
                    .iter()
                    .filter(is_in)
                    .map(|part| (part.from - first.from, part.to - first.from))
                    .collect()
            };
            let mut is_less = false;
            for (from, to) in inner(self).into_iter().rev() {
                let out = |place: usize| starts.iter().any(|start| (start + from..start + to).contains(&place));
                let row = &self.best.row;
                let left = (0..row.len()).filter(|place| !out(*place)).map(|place| row[place]).collect();
                if self.is_taken(left) {
                    is_less = true;
                    break;
                }
            }
            // One that is shorter in each of them is looked at anew.
            if is_less {
                continue;
            }
            for at in 0..many {
                let first = starts[0] + at;
                let was = self.best.row.len();
                self.by_halves(first, |search, to| {
                    let mut row = search.best.row.clone();
                    if row.len() != was {
                        return false;
                    }
                    for start in &starts {
                        row[start + at] = to;
                    }
                    search.is_taken(row)
                });
                if self.best.row.len() != was {
                    break;
                }
            }
            nth += 1;
        }
    }

    // The parts of the row that say the same, the longest first, those of each group beside one another and none in
    // another: all of a group, then each two of one that has more.
    fn twins(&self) -> Vec<Vec<Part>> {
        let mut alike: HashMap<&[u128], Vec<Part>> = HashMap::new();
        for part in &self.best.parts {
            let numbers = &self.best.row[part.from..part.to];
            if part.makes != Makes::Item && numbers.iter().any(|n| *n > 0) {
                let group = alike.entry(numbers).or_default();
                if group.iter().all(|one| one.to <= part.from || part.to <= one.from) {
                    group.push(*part);
                }
            }
        }
        let mut groups: Vec<Vec<Part>> = alike.into_values().filter(|group| group.len() > 1).collect();
        for group in &mut groups {
            group.sort_by_key(|part| part.from);
        }
        groups.sort_by_key(|group| (std::cmp::Reverse(group[0].to - group[0].from), group[0].from));
        let pairs: Vec<Vec<Part>> = groups
            .iter()
            .filter(|group| (3..=PAIRED).contains(&group.len()))
            .flat_map(|group| {
                let pair = |at: usize| group[at + 1..].iter().map(move |other| vec![group[at], *other]);
                (0..group.len()).flat_map(pair).collect::<Vec<_>>()
            })
            .collect();
        groups.extend(pairs);
        groups
    }

    // The least that a number can be, with what tries it: the few least of all one by one, as what breaks a test there
    // breaks it at few others; then by halves; then, for one that breaks it where a smaller one does not, by small steps, and
    // without its highest bits.
    fn by_halves(&mut self, at: usize, mut is_taken: impl FnMut(&mut Self, u128) -> bool) {
        let now = |search: &Self| search.best.row.get(at).copied().unwrap_or(0);
        let n = now(self);
        if (0..n.min(FEW)).any(|least| is_taken(self, least)) {
            return;
        }
        while now(self) > FEW {
            let (mut held, mut broke) = (FEW - 1, now(self));
            while broke - held > 1 {
                let half = held + (broke - held) / 2;
                if is_taken(self, half) {
                    broke = now(self);
                    // What it says of the rest may have made the row another.
                    if broke > half || broke <= held {
                        return;
                    }
                } else {
                    held = half;
                }
            }
            let low_bits = (3..u128::BITS).rev().map(|bit| broke & ((1 << bit) - 1));
            let mut low_bits = low_bits.filter(|less| (FEW..broke).contains(less));
            let is_less = (2..=STEPS).any(|step| self.by_steps(at, step, &mut is_taken))
                || low_bits.any(|less| is_taken(self, less) && now(self) == less);
            if !is_less {
                return;
            }
        }
    }

    // As many steps down from a number as still break the test, each of so many: for one that breaks it at every seventh.
    fn by_steps(&mut self, at: usize, step: u128, is_taken: &mut impl FnMut(&mut Self, u128) -> bool) -> bool {
        let from = self.best.row.get(at).copied().unwrap_or(0);
        let mut takes = |search: &mut Self, many: u128| {
            let to = many.checked_mul(step).and_then(|less| from.checked_sub(less));
            to.is_some_and(|to| is_taken(search, to) && search.best.row.get(at) == Some(&to))
        };
        if !takes(self, 1) {
            return false;
        }
        let (mut held, mut broke) = (2, 1);
        while takes(self, held) {
            (held, broke) = (held * 2, held);
        }
        while held - broke > 1 {
            let half = broke + (held - broke) / 2;
            if takes(self, half) { broke = half } else { held = half }
        }
        true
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
