//! What a program writes, which the values of its tests are of or beside: what it does differently at 500 it says with a
//! 500. What the lines that a test reaches write is tried in turn, each run with one, so that none of it is left to
//! chance; and of all that the program writes, some is chosen now and then.

use skelpy_core::check::program::Program;
use skelpy_core::check::walk::{each_stmt, walk_item};
use skelpy_core::syntax::ast::{self, Expr, ExprKind, Item, ItemKind, Stmt, StmtKind, Unop};
use skelpy_core::value::Value;
use skelpy_core::value::number::{Decimal, Float, Whole};
use skelpy_core::value::time::TimeOfDay;
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

/// How many of each kind of what the whole program writes are kept.
const KEPT: usize = 100;

/// The most values that are tried in turn.
const IN_TURN: usize = 500;

/// The longest that a list or a text is made for a number that the program writes.
const LONGEST: i128 = 1000;

/// The longest text of a program that is tried.
const TEXT_MOST: usize = 200;

/// What a value of a test holds that something the program writes can stand for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sort {
    /// A whole number of any width.
    Whole,
    /// A `Decimal`.
    Decimal,
    /// A `Float`.
    Float,
    /// An amount, in the smallest part of its currency.
    Amount,
    /// A `Duration`, or how far a `Time` is from the one a test starts at.
    Length,
    /// A `Date`.
    Day,
    /// A `TimeOfDay`.
    Clock,
    /// A text.
    Text,
    /// How many items a list has, or characters a text.
    Size,
}

/// Something that the program writes, or that is beside it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Said {
    Whole(Whole),
    Decimal(Decimal),
    Float(Float),
    Amount(i64),
    Length(i64),
    /// A day, by its place among all of them.
    Day(i64),
    Clock(TimeOfDay),
    Text(Arc<str>),
    /// A text with this one in it.
    Around(Arc<str>),
    Size(usize),
}

impl Said {
    /// What it can stand for.
    pub(super) fn sort(&self) -> Sort {
        match self {
            Said::Whole(_) => Sort::Whole,
            Said::Decimal(_) => Sort::Decimal,
            Said::Float(_) => Sort::Float,
            Said::Amount(_) => Sort::Amount,
            Said::Length(_) => Sort::Length,
            Said::Day(_) => Sort::Day,
            Said::Clock(_) => Sort::Clock,
            Said::Text(_) | Said::Around(_) => Sort::Text,
            Said::Size(_) => Sort::Size,
        }
    }
}

/// What the program of a test writes.
#[derive(Debug, Default)]
pub(crate) struct Known {
    /// Whole numbers written anywhere, without their signs.
    pub(super) wholes: Vec<u128>,
    /// Amounts.
    pub(super) amounts: Vec<u128>,
    /// Durations.
    pub(super) lengths: Vec<u128>,
    /// Texts.
    pub(super) texts: Vec<Arc<str>>,
    /// What the lines that the test reaches write, and what is beside each, the nearest first.
    pub(super) near: Vec<Said>,
}

impl Known {
    /// What is known to a test, by its place among the items of the program.
    pub(super) fn of(prog: &Program, test: &Item) -> Known {
        let mut known = Known::default();
        for item in &prog.items {
            walk_item(item, &mut |e| known.keep(e));
        }
        for item in reached(prog, test) {
            // Why a call is refused is told, and is no value that anything is compared with.
            let mut told = HashSet::new();
            if let ItemKind::Effect(ast::Effect { body, .. }) | ItemKind::Test(ast::Test { body, .. }) = &item.kind {
                each_stmt(body, &mut |stmt| told.extend(refusals(stmt)));
            }
            walk_item(item, &mut |e| {
                if !told.contains(&e.id) {
                    known.keep_near(e);
                }
            });
        }
        known
    }

    fn keep(&mut self, e: &Expr) {
        fn keep<T: PartialEq>(kept: &mut Vec<T>, one: T) {
            if kept.len() < KEPT && !kept.contains(&one) {
                kept.push(one);
            }
        }
        match written(e) {
            Some(Said::Whole(n)) => keep(&mut self.wholes, n.size),
            Some(Said::Amount(cents)) => keep(&mut self.amounts, u128::from(cents.unsigned_abs())),
            Some(Said::Length(ms)) => keep(&mut self.lengths, u128::from(ms.unsigned_abs())),
            Some(Said::Text(text)) => keep(&mut self.texts, text),
            _ => {}
        }
    }

    // What a line writes, then what is on each side of it.
    fn keep_near(&mut self, e: &Expr) {
        let mut near = |said: Option<Said>| {
            if let Some(said) = said
                && self.near.len() < IN_TURN
                && !self.near.contains(&said)
            {
                self.near.push(said);
            }
        };
        let Some(said) = written(e) else { return };
        match said {
            Said::Whole(n) => {
                let Some(n) = n.signed() else {
                    return near(Some(said));
                };
                let beside = [Some(n), n.checked_add(1), n.checked_sub(1)];
                beside.into_iter().flatten().for_each(|n| near(Some(Said::Whole(Whole::of(n)))));
                // One that a length is compared with.
                let sizes = beside.into_iter().flatten().filter(|n| (1..=LONGEST).contains(n));
                sizes.for_each(|n| near(usize::try_from(n).ok().map(Said::Size)));
            }
            Said::Decimal(n) => {
                near(Some(Said::Decimal(n)));
                let one = Decimal::of_parts(1, n.parts().1);
                near(one.as_ref().and_then(|one| n.add(one)).map(Said::Decimal));
                near(one.and_then(|one| n.add(&one.neg())).map(Said::Decimal));
            }
            Said::Float(n) => {
                near(Some(Said::Float(n)));
                near(Float::of(n.get().next_up()).map(Said::Float));
                near(Float::of(n.get().next_down()).map(Said::Float));
            }
            Said::Amount(n) => beside(n).for_each(|n| near(Some(Said::Amount(n)))),
            Said::Length(n) => beside(n).for_each(|n| near(Some(Said::Length(n)))),
            Said::Day(n) => beside(n).for_each(|n| near(Some(Said::Day(n)))),
            Said::Clock(n) => beside(n.ms()).for_each(|ms| near(TimeOfDay::of_ms(ms).map(Said::Clock))),
            Said::Text(text) => {
                near(Some(Said::Text(text.clone())));
                near((!text.is_empty()).then_some(Said::Around(text)));
            }
            Said::Around(_) | Said::Size(_) => {}
        }
    }
}

// The texts of a line that say why a call is refused.
fn refusals(stmt: &Stmt) -> Vec<u32> {
    match &stmt.kind {
        StmtKind::Reject(text) => vec![text.id],
        StmtKind::ExpectEnd(ends) => ends.iter().flat_map(ast::End::texts).map(|text| text.id).collect(),
        _ => Vec::new(),
    }
}

// A number, and the one on each side of it.
fn beside(n: i64) -> impl Iterator<Item = i64> {
    [Some(n), n.checked_add(1), n.checked_sub(1)].into_iter().flatten()
}

// What an expression writes itself, when it is one of what a value holds.
fn written(e: &Expr) -> Option<Said> {
    let amount = |cents: i128| i64::try_from(cents).ok().map(Said::Amount);
    match &e.kind {
        ExprKind::Int(n) => Some(Said::Whole(Whole::of(*n))),
        ExprKind::Unop { op: Unop::Neg, a } => match written(a)? {
            Said::Whole(n) => Some(Said::Whole(Whole { minus: !n.minus && n.size > 0, size: n.size })),
            Said::Decimal(n) => Some(Said::Decimal(n.neg())),
            Said::Float(n) => Float::of(-n.get()).map(Said::Float),
            Said::Amount(n) => n.checked_neg().map(Said::Amount),
            Said::Length(n) => n.checked_neg().map(Said::Length),
            _ => None,
        },
        ExprKind::Number(value) => match value {
            Value::Duration(ms) => Some(Said::Length(*ms)),
            Value::Date(day) => Some(Said::Day(day.days())),
            Value::TimeOfDay(time) => Some(Said::Clock(*time)),
            Value::Decimal(n) => Some(Said::Decimal(*n)),
            Value::Float(n) => Some(Said::Float(*n)),
            value => Whole::of_value(value).map(Said::Whole),
        },
        ExprKind::Money { cents, .. } => amount(i128::from(*cents)),
        // An amount before a brace, `if price > 500 eur {`, is read as a number and its currency.
        ExprKind::Currency { a, .. } => {
            if let ExprKind::Int(n) = &a.kind {
                amount(*n)
            } else {
                None
            }
        }
        ExprKind::Text(text) if text.len() <= TEXT_MOST => Some(Said::Text(text.as_str().into())),
        _ => None,
    }
}

// The items whose lines a test runs, itself first, then those it names, then those they name; and the rules of the
// state, which hold after each of its lines, and what runs by the clock, when a line moves it.
fn reached<'p>(prog: &'p Program, test: &'p Item) -> Vec<&'p Item> {
    let mut met: BTreeSet<usize> = BTreeSet::new();
    let mut found = vec![test];
    let mut at = 0;
    while at < found.len() {
        let item = found[at];
        let mut more: Vec<usize> = Vec::new();
        let mut name = |name: &str| {
            let declared = [&prog.pures, &prog.effects, &prog.shared, &prog.messages, &prog.flows];
            more.extend(declared.iter().find_map(|all| all.get(name)));
        };
        walk_item(item, &mut |e| {
            if let ExprKind::Name(one) | ExprKind::Call { name: one, .. } | ExprKind::Preview { name: one, .. } =
                &e.kind
            {
                name(one);
            }
        });
        let mut by_clock = false;
        if let ItemKind::Effect(ast::Effect { body, .. }) | ItemKind::Test(ast::Test { body, .. }) = &item.kind {
            each_stmt(body, &mut |stmt: &Stmt| match &stmt.kind {
                StmtKind::Call { name: one, .. } | StmtKind::Stop { name: one, .. } => name(one),
                StmtKind::After(after) => {
                    name(&after.name);
                    after.follows().for_each(|call| name(&call.name));
                }
                StmtKind::At { .. } => by_clock = true,
                _ => {}
            });
        }
        if at == 0 {
            more.extend(&prog.invariants);
        }
        if by_clock {
            more.extend(&prog.everies);
        }
        if let ItemKind::Every(every) = &item.kind {
            more.extend(prog.effects.get(&every.name));
        }
        found.extend(more.into_iter().filter(|at| met.insert(*at)).map(|at| &prog.items[at]));
        at += 1;
    }
    found
}
