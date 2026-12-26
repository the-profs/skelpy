//! The loop of a method that goes over a list. What is filtered of the values before it, and what is made of them, is done
//! in the same loop, each value after the other: `orders.filter(|o| o.paid).sum(|o| o.total)` goes over the orders once,
//! makes no list of those that are paid, and `find` stops at the one it finds.

use super::super::code::{NO_FIELD, Op, Src, place};
use super::super::{Site, Totalled};
use super::{Builder, Held, Over, ends_early, name_of, places, row_field};
use crate::check::each::{Asked, Each, asked, of_one};
use crate::check::walk::{each_stmt, free_names};
use crate::syntax::ast::{Expr, ExprKind, Lambda, Stmt, StmtKind};
use crate::syntax::show::show_expr;
use crate::value::Value;
use std::collections::BTreeSet;

/// A method that goes over a list, with the ones before it that say what it goes over.
pub(super) struct Chain<'e> {
    list: &'e Expr,
    // What is done with each value on its way, in order: a `filter`, or a `map`.
    stages: Vec<(Each, &'e Expr)>,
    end: End<'e>,
}

// What becomes of the values that come to the end.
#[derive(Clone, Copy)]
enum End<'e> {
    List,
    Asked(Asked<'e>),
    // What a list has without being gone over, and a chain when it was.
    First,
    Last,
    Length,
}

// A function that is given each value: one written there, which is a part of the loop, or one in a place.
enum By<'e> {
    Here(&'e Lambda),
    Held(u16),
}

impl<'e> Chain<'e> {
    /// The chain an expression ends.
    pub(super) fn of(e: &'e Expr) -> Option<Chain<'e>> {
        let ExprKind::Method { recv, name, args, .. } = &e.kind else { return None };
        if let Some(mut asked) = asked(e) {
            if matches!(asked.what, Each::Filter | Each::Map) {
                return Some(Chain::over(e, End::List));
            }
            // The sum of what a `map` makes is the sum by its function.
            if asked.by.is_none()
                && let Some(Asked { what: Each::Map, list, by, .. }) = crate::check::each::asked(asked.list)
            {
                (asked.list, asked.by) = (list, by);
            }
            return Some(Chain::over(asked.list, End::Asked(asked)));
        }
        let end = match name.as_str() {
            "first" => End::First,
            "last" => End::Last,
            "length" => End::Length,
            _ => return None,
        };
        Some(Chain::over(recv, end)).filter(|chain| args.is_empty() && !chain.stages.is_empty())
    }

    fn over(mut list: &'e Expr, end: End<'e>) -> Chain<'e> {
        let mut stages = Vec::new();
        while let Some(Asked { what: what @ (Each::Filter | Each::Map), list: before, by: Some(by), .. }) = asked(list)
        {
            stages.push((what, by));
            list = before;
        }
        stages.reverse();
        Chain { list, stages, end }
    }

    /// What a loop of lines goes over: a chain makes its values one at a time as the loop asks for them, unless one of its
    /// functions reads a `var` that the lines of the loop change.
    pub(super) fn walked(list: &'e Expr, body: &[Stmt]) -> Chain<'e> {
        let chain = Chain::over(list, End::List);
        let mut changed = BTreeSet::new();
        each_stmt(body, &mut |line| {
            if let StmtKind::Assign { name, .. } = &line.kind {
                changed.insert(name.as_str());
            }
        });
        let reads = |by: &Expr| free_names(by, &BTreeSet::new()).iter().any(|name| changed.contains(name.as_str()));
        if chain.stages.iter().any(|(_, by)| reads(by)) {
            return Chain { list, stages: Vec::new(), end: End::List };
        }
        chain
    }

    /// How many places of its frame it takes at one time, at most.
    pub(super) fn places(&self) -> usize {
        let mut parts: Vec<&Expr> = self.stages.iter().map(|(_, by)| *by).collect();
        parts.push(self.list);
        if let End::Asked(Asked { by, start, .. }) = self.end {
            parts.extend(by);
            parts.extend(start);
        }
        // What each function gives, or the function itself, and what the loop keeps.
        8 + 3 * parts.len() + parts.into_iter().map(places).max().unwrap_or(0)
    }
}

// A chain whose loop was begun: what it goes over, the row it is at, and the functions of its stages.
pub(super) struct Gone<'e> {
    over: Over,
    row: Src,
    stages: Vec<(Each, By<'e>)>,
}

impl Gone<'_> {
    // How many walks are left when it stops before its end.
    fn walks(&self) -> u16 {
        u16::from(matches!(self.over, Over::Walk))
    }
}

// What a place holds, which is read there as often as it is asked for.
fn stays(src: Src) -> Src {
    if let Src::Take(slot) = src { Src::Slot(slot) } else { src }
}

impl Builder<'_> {
    /// What a chain gives, to a place.
    pub(super) fn chain(&mut self, e: &Expr, chain: &Chain, dst: u16) {
        let released = self.released.contains(&e.id);
        if !released && self.in_one_step(chain, dst) {
            return;
        }
        let word = if let ExprKind::Method { name, .. } = &e.kind { name } else { "a chain" };
        let gone = if released {
            // The rows of a total that a `declassify` releases are kept, which those of a walk are.
            self.walk(chain.list, word);
            self.gone(Over::Walk, chain)
        } else {
            self.goes_over(chain, word)
        };
        match chain.end {
            End::List => {
                self.gathering(|builder| {
                    builder.turns(&gone, |builder, value| builder.op(Op::KeepValue(value)));
                });
                self.op(Op::Gathered { dst });
            }
            End::First => self.until(&gone, Each::Find, None, dst),
            End::Last => {
                let last = self.slot();
                let none = self.constant(Value::None);
                self.op(Op::Move { dst: last, src: none });
                self.turns(&gone, |builder, value| builder.op(Op::Some { dst: last, src: value }));
                self.op(Op::Move { dst, src: Src::Take(last) });
            }
            End::Length => self.streamed(&gone, (Each::Count, None), None, dst),
            End::Asked(Asked { what, by, start, .. }) => {
                let by = by.map(|by| self.before_rows(gone.over, |builder| builder.by(by)));
                match (what, by, start) {
                    (Each::Find | Each::Any | Each::All, by, _) => self.until(&gone, what, by.as_ref(), dst),
                    (Each::Fold, Some(by), Some(start)) => self.fold(&gone, &by, start, dst),
                    (Each::MinBy | Each::MaxBy, Some(by), _) => self.best(&gone, &by, what == Each::MaxBy, dst),
                    (Each::Count | Each::Sum, by, start) if !released => {
                        self.streamed(&gone, (what, by.as_ref()), start, dst);
                    }
                    (_, by, start) => {
                        self.kept(&gone, (what, by.as_ref()), start, released.then_some((e, chain.list)), dst);
                    }
                }
            }
        }
    }

    // A total or a list of what a function reads of each row, and nothing more, worked out over the rows as the list keeps
    // them: whether it is one.
    fn in_one_step(&mut self, chain: &Chain, dst: u16) -> bool {
        let field = |by: &Expr| of_one(by).and_then(|(item, body)| row_field(item, body)).map(str::to_string);
        let (field, total) = match (chain.end, chain.stages.as_slice()) {
            (End::List, [(Each::Map, by)]) => (field(by), None),
            (End::Asked(Asked { what: what @ (Each::Count | Each::Sum), by, start, .. }), []) => {
                let Src::Const(start) = self.zero(start) else { return false };
                // The values themselves, when no function is given.
                (by.map_or_else(|| Some(String::new()), field), Some((start, what == Each::Sum)))
            }
            _ => return false,
        };
        let Some(field) = field else { return false };
        let list = self.src(chain.list);
        let text = self.code.str("this goes over a list");
        self.op(Op::ListOf { src: list, text });
        let field = if field.is_empty() { NO_FIELD } else { self.field(&field) };
        self.op(match total {
            Some((start, sum)) => Op::FieldTotal { dst, list, start, field, sum },
            None => Op::FieldsOf { dst, list, field },
        });
        true
    }

    /// The loop of a chain, begun.
    pub(super) fn goes_over<'e>(&mut self, chain: &Chain<'e>, word: &str) -> Gone<'e> {
        let over = self.over(chain.list, word);
        self.gone(over, chain)
    }

    fn gone<'e>(&mut self, over: Over, chain: &Chain<'e>) -> Gone<'e> {
        let stages = self.before_rows(over, |builder| {
            chain.stages.iter().map(|(what, function)| (*what, builder.by(function))).collect()
        });
        Gone { over, row: self.row(over), stages }
    }

    // One that a name holds, or that is worked out, is so once, before the first row.
    fn by<'e>(&mut self, function: &'e Expr) -> By<'e> {
        if let ExprKind::Lambda(it) = &function.kind {
            return By::Here(it);
        }
        let func = self.slot();
        self.into(function, func);
        By::Held(func)
    }

    /// What is done for each row of a chain, with the value it comes to; of one that a `filter` leaves out, nothing.
    pub(super) fn turns<T>(&mut self, gone: &Gone, body: impl FnOnce(&mut Self, Src) -> T) -> T {
        self.each(gone.over, |builder| {
            let mut unless = Vec::new();
            let mut value = gone.row;
            for (what, by) in &gone.stages {
                if *what == Each::Filter {
                    builder.holds(by, value, &mut unless);
                } else {
                    value = stays(builder.made(by, value));
                }
            }
            let made = body(builder, value);
            builder.patch_all(unless);
            made
        })
    }

    // What a function gives of a value.
    fn made(&mut self, by: &By, value: Src) -> Src {
        match by {
            By::Here(it) => {
                let names = self.scope.len();
                let param = it.params.first().map_or("", |param| &param.name);
                self.scope.push((param.to_string(), Held::At(value)));
                let made = if ends_early(&it.body) {
                    let made = self.slot();
                    self.written(&it.body, made);
                    Src::Take(made)
                } else {
                    self.src(&it.body)
                };
                self.scope.truncate(names);
                made
            }
            By::Held(func) => {
                let made = self.slot();
                self.op(Op::Move { dst: made, src: value });
                self.op(Op::Apply { dst: made, func: Src::Slot(*func), first: made, n: 1 });
                Src::Take(made)
            }
        }
    }

    // Whether a function says yes of a value: the code goes on when it does, and elsewhere when it does not.
    fn holds(&mut self, by: &By, value: Src, unless: &mut Vec<usize>) {
        let (before, names) = (self.next, self.scope.len());
        match by {
            By::Here(it) if !ends_early(&it.body) => {
                let param = it.params.first().map_or("", |param| &param.name);
                self.scope.push((param.to_string(), Held::At(value)));
                self.when(&it.body, unless);
            }
            by => {
                let src = self.made(by, value);
                unless.push(self.op(Op::Unless { src, to: 0 }));
            }
        }
        self.scope.truncate(names);
        self.next = before;
    }

    // `find`, `any`, and `all`, and the first of all when nothing is asked, which end as soon as what they give is known.
    fn until(&mut self, gone: &Gone, what: Each, by: Option<&By>, dst: u16) {
        let (yes, no) = (self.constant(Value::Bool(true)), self.constant(Value::Bool(false)));
        let found = self.turns(gone, |builder, value| {
            let mut unless = Vec::new();
            if let Some(by) = by {
                builder.holds(by, value, &mut unless);
            }
            // The first that does not hold ends an `all`, and the first that does the others.
            let on = (what == Each::All).then(|| builder.op(Op::Jump(0)));
            if what == Each::All {
                builder.patch_all(std::mem::take(&mut unless));
            }
            builder.op(match what {
                Each::Any => Op::Move { dst, src: yes },
                Each::All => Op::Move { dst, src: no },
                _ => Op::Some { dst, src: value },
            });
            builder.leave(gone.walks(), 0);
            let found = builder.op(Op::Jump(0));
            on.into_iter().chain(unless).for_each(|at| builder.patch(at));
            found
        });
        let src = match what {
            Each::Any => no,
            Each::All => yes,
            _ => self.constant(Value::None),
        };
        self.op(Op::Move { dst, src });
        self.patch(found);
    }

    // What is carried from one value to the next, in a place of the frame.
    fn fold(&mut self, gone: &Gone, by: &By, start: &Expr, dst: u16) {
        let carried = self.slot();
        self.before_rows(gone.over, |builder| builder.into(start, carried));
        self.turns(gone, |builder, value| match by {
            By::Here(it) => {
                let names = builder.scope.len();
                for (param, at) in it.params.iter().zip([Src::Slot(carried), value]) {
                    builder.scope.push((param.name.clone(), Held::At(at)));
                }
                if ends_early(&it.body) {
                    builder.written(&it.body, carried);
                } else {
                    builder.into(&it.body, carried);
                }
                builder.scope.truncate(names);
            }
            By::Held(func) => {
                let (first, second) = (builder.slot(), builder.slot());
                builder.op(Op::Move { dst: first, src: Src::Take(carried) });
                builder.op(Op::Move { dst: second, src: value });
                builder.op(Op::Apply { dst: carried, func: Src::Slot(*func), first, n: 2 });
            }
        });
        self.op(Op::Move { dst, src: Src::Take(carried) });
    }

    // The value a function gives the least or the most of, kept in a place of the frame beside what it gives.
    fn best(&mut self, gone: &Gone, by: &By, last: bool, dst: u16) {
        let (kept, key) = (self.slot(), self.slot());
        let none = self.constant(Value::None);
        self.op(Op::Move { dst: kept, src: none });
        self.op(Op::Move { dst: key, src: none });
        self.turns(gone, |builder, value| {
            let key = builder.made(by, value);
            builder.op(Op::Best { kept, value, key, last });
        });
        self.op(Op::Move { dst, src: Src::Take(kept) });
    }

    // A count or a sum, worked out as the values go by: the total is in a place of the frame, from its start, and no value
    // is kept.
    fn streamed(&mut self, gone: &Gone, (what, by): (Each, Option<&By>), start: Option<&Expr>, dst: u16) {
        let total = self.slot();
        let start = self.zero(start);
        self.op(Op::Move { dst: total, src: start });
        let yes = self.constant(Value::Bool(true));
        self.turns(gone, |builder, value| {
            if what == Each::Sum {
                let src = by.map_or(value, |by| builder.made(by, value));
                builder.op(Op::AddTo { total, src });
                return;
            }
            match by {
                // A value that says whether is one more or none, and a condition makes no such value first.
                Some(By::Here(it)) if matches!(it.body.kind, ExprKind::Name(_) | ExprKind::Field { .. }) => {
                    let src = builder.made(&By::Here(it), value);
                    builder.op(Op::Tally { total, src });
                }
                _ => {
                    let mut unless = Vec::new();
                    if let Some(by) = by {
                        builder.holds(by, value, &mut unless);
                    }
                    builder.op(Op::Tally { total, src: yes });
                    builder.patch_all(unless);
                }
            }
        });
        self.op(Op::Move { dst, src: Src::Take(total) });
    }

    // A total of values that are kept until its end: a mean, and one that a `declassify` releases, with the rows they are of
    // and the total and its list as the hooks are told of them.
    fn kept(
        &mut self,
        gone: &Gone,
        (what, by): (Each, Option<&By>),
        start: Option<&Expr>,
        released: Option<(&Expr, &Expr)>,
        dst: u16,
    ) {
        let start = self.zero(start);
        let yes = self.constant(Value::Bool(true));
        self.gathering(|builder| {
            builder.turns(gone, |builder, value| {
                let value = match by {
                    Some(by) => builder.made(by, value),
                    None if what == Each::Count => yes,
                    None => value,
                };
                builder.op(if released.is_some() { Op::Keep(value) } else { Op::KeepValue(value) });
            });
        });
        if let Some((e, list)) = released {
            let site = Site { id: e.id, span: e.span.clone() };
            let mean = what == Each::Mean;
            self.code.totals.push(Totalled { site, collection: name_of(list), shown: show_expr(e), mean });
            self.op(Op::Totalled(place(self.code.totals.len() - 1)));
        }
        self.op(match what {
            Each::Count => Op::Count { dst },
            Each::Mean => Op::Mean { dst },
            _ => Op::Sum { dst, start },
        });
    }

    // What a total starts from: the zero that the checker gave a sum, or that of an Int.
    fn zero(&mut self, start: Option<&Expr>) -> Src {
        start.and_then(|start| self.fixed(start)).unwrap_or_else(|| self.constant(Value::Int(0)))
    }

    // A loop that keeps values, which the operation after it takes.
    fn gathering(&mut self, work_out: impl FnOnce(&mut Self)) {
        self.op(Op::Gather);
        self.gathers += 1;
        work_out(self);
        self.gathers -= 1;
    }
}
