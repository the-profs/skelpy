//! What is asked of each value of a list, `orders.filter(|o| o.paid).sum(|o| o.total)`: the methods that go over a list,
//! as whatever reads a program reads them.

use crate::syntax::ast::{Expr, ExprKind, Lambda};

/// A method that goes over the values of a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Each {
    /// The values a function says yes of.
    Filter,
    /// What a function makes of each.
    Map,
    /// What it makes of each, where it makes something: it gives an `Option`.
    FilterMap,
    /// What it makes of each, one list after the other.
    FlatMap,
    /// The values before the first that it says no of.
    TakeWhile,
    /// Those from the first that it says no of.
    SkipWhile,
    /// So many of the first.
    Take,
    /// Those after so many.
    Skip,
    /// Each with its place, from 0.
    Enumerate,
    /// Each with the one at its place in another list, as far as both go.
    Zip,
    /// The first value a function says yes of.
    Find,
    /// The place of that one.
    FindIndex,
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
    /// The least value, or the one a function gives the least of.
    Min,
    /// The same, of the most.
    Max,
    /// The values in their order, or in that of what a function gives of each.
    Sort,
    /// The first of those that are the same, or of which a function gives the same.
    Unique,
    /// The values by what a function gives of each.
    Group,
    /// Those a function says yes of, and the others.
    Partition,
    /// What a function makes of each, or the first mistake it gives.
    TryMap,
    /// What a function makes of each value of a map, under its key.
    MapValues,
}

impl Each {
    /// The one a program writes by a name.
    #[must_use]
    pub fn of(name: &str) -> Option<Each> {
        Some(match name {
            "filter" => Each::Filter,
            "map" => Each::Map,
            "filter_map" => Each::FilterMap,
            "flat_map" => Each::FlatMap,
            "take_while" => Each::TakeWhile,
            "skip_while" => Each::SkipWhile,
            "take" => Each::Take,
            "skip" => Each::Skip,
            "enumerate" => Each::Enumerate,
            "zip" => Each::Zip,
            "find" => Each::Find,
            "find_index" => Each::FindIndex,
            "any" => Each::Any,
            "all" => Each::All,
            "count" => Each::Count,
            "sum" => Each::Sum,
            "mean" => Each::Mean,
            "fold" => Each::Fold,
            "min" | "min_by" => Each::Min,
            "max" | "max_by" => Each::Max,
            "sort" | "sort_by" => Each::Sort,
            "unique" | "unique_by" => Each::Unique,
            "group_by" => Each::Group,
            "partition" => Each::Partition,
            "try_map" => Each::TryMap,
            "map_values" => Each::MapValues,
            _ => return None,
        })
    }

    /// Whether it says one thing of all the values, and nothing of any one: a sum, a count, or a mean.
    #[must_use]
    pub fn is_total(self) -> bool {
        matches!(self, Each::Count | Each::Sum | Each::Mean)
    }

    /// Whether what comes after it in a chain is given its values one at a time, each as it is come to, and no list is
    /// made of them.
    #[must_use]
    pub fn goes_on(self) -> bool {
        matches!(
            self,
            Each::Filter
                | Each::Map
                | Each::FilterMap
                | Each::FlatMap
                | Each::TakeWhile
                | Each::SkipWhile
                | Each::Take
                | Each::Skip
                | Each::Enumerate
                | Each::Zip
        )
    }

    /// Whether what it gives is a list of values of the one it is asked of: all or some of them, in an order of its own.
    #[must_use]
    pub fn keeps(self) -> bool {
        matches!(
            self,
            Each::Filter | Each::TakeWhile | Each::SkipWhile | Each::Take | Each::Skip | Each::Sort | Each::Unique
        )
    }
}

/// One of these, as a program asks it.
#[derive(Clone, Copy, Debug)]
pub struct Asked<'e> {
    /// Which, and the name a program writes it by.
    pub what: Each,
    /// See `what`.
    pub name: &'e str,
    /// The list.
    pub list: &'e Expr,
    /// The function, unless it is asked of the values themselves, `prices.sum()`, or takes none.
    pub by: Option<&'e Expr>,
    /// What it is given that is no function: what a `fold` starts from, or a sum, as the checker found it; how many a
    /// `take` takes; the other list of a `zip`.
    pub given: Option<&'e Expr>,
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
    let ExprKind::Method { recv, name, args, of_text: false, .. } = &e.kind else { return None };
    let what = Each::of(name)?;
    let (by, given) = match (what, args.as_slice()) {
        (Each::Fold, [start, by]) => (Some(by), Some(start)),
        (Each::Sum, [start]) if is_start(start, e) => (None, Some(start)),
        (Each::Sum, [by, start]) if is_start(start, e) => (Some(by), Some(start)),
        (Each::Take | Each::Skip | Each::Zip, [given]) => (None, Some(given)),
        // `text.find(r"\d+")` is of a text.
        (Each::Fold | Each::Take | Each::Skip | Each::Zip, _)
        | (Each::Enumerate, [_, ..])
        | (_, [Expr { kind: ExprKind::Pattern(_), .. }]) => return None,
        (
            Each::Enumerate | Each::Count | Each::Sum | Each::Mean | Each::Min | Each::Max | Each::Sort | Each::Unique,
            [],
        ) => (None, None),
        (_, [by]) => (Some(by), None),
        _ => return None,
    };
    Some(Asked { what, name, list: recv, by, given })
}

/// Whether this is the zero that a sum starts from, which the checker gives it, at its place: no program writes it.
#[must_use]
pub fn is_start(arg: &Expr, sum: &Expr) -> bool {
    matches!(arg.kind, ExprKind::Number(_)) && arg.span == sum.span
}

/// A sum, a count, or a mean, with all that it reads of the values of its list, `rows.filter(|r| r.paid).sum(|r| r.total)`.
#[derive(Clone, Debug)]
pub struct Totalled<'e> {
    /// Which, and its name.
    pub what: Each,
    /// See `what`.
    pub name: &'e str,
    /// The list it is of, before what is filtered and made of its values.
    pub rows: &'e Expr,
    /// What is done with each value of it, in order.
    pub parts: Vec<Part<'e>>,
}

/// What is done with a value of a list on its way to a total.
#[derive(Clone, Copy, Debug)]
pub struct Part<'e> {
    /// Which method does it, and its name.
    pub what: Each,
    /// See `what`.
    pub name: &'e str,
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
    let Asked { what, name, list, by, .. } = asked(e).filter(|asked| asked.what.is_total())?;
    let mut parts: Vec<Part> = by.into_iter().map(|by| Part { what, name, by, is_row: true }).collect();
    let mut rows = list;
    while let Some(Asked { what: before @ (Each::Filter | Each::Map), name, list, by: Some(by), .. }) = asked(rows) {
        if before == Each::Map {
            for part in &mut parts {
                part.is_row = false;
            }
        }
        parts.insert(0, Part { what: before, name, by, is_row: true });
        rows = list;
    }
    Some(Totalled { what, name, rows, parts })
}
