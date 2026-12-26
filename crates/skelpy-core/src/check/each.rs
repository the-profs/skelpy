//! What is asked of each value of a list, `orders.filter(|o| o.paid).sum(|o| o.total)`: the methods that go over a list,
//! as whatever reads a program reads them.

use crate::syntax::ast::{Expr, ExprKind, Lambda};

/// A method that goes over the values of a list, and what it is given for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Each {
    /// The values a function says yes of.
    Filter,
    /// What a function makes of each.
    Map,
    /// The first value a function says yes of.
    Find,
    /// Whether it says yes of one.
    Any,
    /// Whether it says yes of each.
    All,
    /// How many it says yes of.
    Count,
    /// The sum of what it gives of each, or of the values.
    Sum,
    /// Their mean.
    Mean,
    /// What is carried from one to the next.
    Fold,
    /// The value it gives the least of.
    MinBy,
    /// The value it gives the most of.
    MaxBy,
}

const EACH: [Each; 11] = [
    Each::Filter,
    Each::Map,
    Each::Find,
    Each::Any,
    Each::All,
    Each::Count,
    Each::Sum,
    Each::Mean,
    Each::Fold,
    Each::MinBy,
    Each::MaxBy,
];

impl Each {
    /// The one of a name.
    #[must_use]
    pub fn of(name: &str) -> Option<Each> {
        EACH.into_iter().find(|each| each.name() == name)
    }

    /// The name a program writes it by.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Each::Filter => "filter",
            Each::Map => "map",
            Each::Find => "find",
            Each::Any => "any",
            Each::All => "all",
            Each::Count => "count",
            Each::Sum => "sum",
            Each::Mean => "mean",
            Each::Fold => "fold",
            Each::MinBy => "min_by",
            Each::MaxBy => "max_by",
        }
    }

    /// Whether it says one thing of all the values, and nothing of any one: a sum, a count, or a mean.
    #[must_use]
    pub fn is_total(self) -> bool {
        matches!(self, Each::Count | Each::Sum | Each::Mean)
    }
}

/// One of these, as a program asks it.
#[derive(Clone, Copy, Debug)]
pub struct Asked<'e> {
    /// Which.
    pub what: Each,
    /// The list.
    pub list: &'e Expr,
    /// The function, unless it is asked of the values themselves, `prices.sum()`.
    pub by: Option<&'e Expr>,
    /// What a `fold` starts from, or a sum, as the checker found it.
    pub start: Option<&'e Expr>,
}

/// A function written where it is used.
#[must_use]
pub fn written(function: &Expr) -> Option<&Lambda> {
    if let ExprKind::Lambda(it) = &function.kind { Some(it) } else { None }
}

/// The name of what a function written where it is used is given, and what it gives of it, when that is one value.
#[must_use]
pub fn of_one(function: &Expr) -> Option<(&str, &Expr)> {
    let it = written(function)?;
    if let [param] = it.params.as_slice() { Some((&param.name, &it.body)) } else { None }
}

/// What an expression asks of each value of a list; none of one that asks something else.
#[must_use]
pub fn asked(e: &Expr) -> Option<Asked<'_>> {
    let ExprKind::Method { recv, name, args, .. } = &e.kind else { return None };
    let what = Each::of(name)?;
    let (by, start) = match (what, args.as_slice()) {
        (Each::Fold, [start, by]) => (Some(by), Some(start)),
        (Each::Count | Each::Sum | Each::Mean, []) => (None, None),
        (Each::Sum, [start]) if is_start(start, e) => (None, Some(start)),
        (Each::Sum, [by, start]) if is_start(start, e) => (Some(by), Some(start)),
        (Each::Fold, _) => return None,
        (_, [by]) => (Some(by), None),
        _ => return None,
    };
    Some(Asked { what, list: recv, by, start })
}

/// Whether this is the zero that a sum starts from, which the checker gives it, at its place: no program writes it.
#[must_use]
pub fn is_start(arg: &Expr, sum: &Expr) -> bool {
    matches!(arg.kind, ExprKind::Number(_)) && arg.span == sum.span
}

/// A sum, a count, or a mean, with all that it reads of the values of its list, `rows.filter(|r| r.paid).sum(|r| r.total)`.
#[derive(Clone, Debug)]
pub struct Totalled<'e> {
    /// Which.
    pub what: Each,
    /// The list it is of, before what is filtered and made of its values.
    pub rows: &'e Expr,
    /// What is done with each value of it, in order.
    pub parts: Vec<Part<'e>>,
}

/// What is done with a value of a list on its way to a total.
#[derive(Clone, Copy, Debug)]
pub struct Part<'e> {
    /// Which method does it.
    pub what: Each,
    /// The function; one a name holds is not written there.
    pub by: &'e Expr,
    /// Whether it is given the value of the list, and not what a `map` made of it.
    pub is_row: bool,
}

impl<'e> Part<'e> {
    /// The name of what it is given, and what it gives of it, of one written there.
    #[must_use]
    pub fn written(&self) -> Option<(&'e str, &'e Expr)> {
        of_one(self.by)
    }
}

/// The total an expression is; none of one that is none.
#[must_use]
pub fn total_of(e: &Expr) -> Option<Totalled<'_>> {
    let Asked { what, list, by, .. } = asked(e).filter(|asked| asked.what.is_total())?;
    let mut parts: Vec<Part> = by.into_iter().map(|by| Part { what, by, is_row: true }).collect();
    let mut rows = list;
    while let Some(Asked { what: before @ (Each::Filter | Each::Map), list, by: Some(by), .. }) = asked(rows) {
        if before == Each::Map {
            for part in &mut parts {
                part.is_row = false;
            }
        }
        parts.insert(0, Part { what: before, by, is_row: true });
        rows = list;
    }
    Some(Totalled { what, rows, parts })
}
