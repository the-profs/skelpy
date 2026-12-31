//! The loop of a method that goes over a list. What is filtered of the values before it, and what is made of them, is done
//! in the same loop, each value after the other: `orders.filter(|o| o.paid).sum(|o| o.total)` goes over the orders once,
//! makes no list of those that are paid, and `find` stops at the one it finds.

use super::super::code::{NO_FIELD, Op, Src, place};
use super::super::data::Ask;
use super::super::library::{Bin, Lib};
use super::super::lists::Keyed;
use super::super::texts::Matching;
use super::super::{Site, Totalled};
use super::{Builder, Held, Over, Rows, asks, ends_early, name_of, places, row_field, stays};
use crate::check::each::{Asked, Each, asked, of_one, written};
use crate::check::walk::{bound_by, conjuncts, each_stmt, free_names, tuple_place};
use crate::pattern::Pattern;
use crate::syntax::ast::{Base, Expr, ExprKind, Lambda, Stmt, StmtKind};
use crate::syntax::show::show_expr;
use crate::value::Value;
use std::collections::BTreeSet;

/// A method that goes over a list, with the ones before it that say what it goes over.
pub(super) struct Chain<'e> {
    list: &'e Expr,
    // What is done with each value on its way, in order.
    stages: Vec<Asked<'e>>,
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
    /// The chain an expression ends; none of what the library makes of a list as it is, such as `rows.take(10)`, which is no
    /// walk of it.
    pub(super) fn of(e: &'e Expr) -> Option<Chain<'e>> {
        let ExprKind::Method { recv, name, args, .. } = &e.kind else { return None };
        if let Some(mut asked) = asked(e) {
            if asked.what.goes_on() {
                let chain = Chain::over(e, End::List);
                let is_walk = asked.by.is_some()
                    || chain.stages.len() > 1
                    // No list is made of its numbers.
                    || matches!(chain.list.kind, ExprKind::Range { .. });
                return is_walk.then_some(chain);
            }
            // The sum of what a `map` makes is the sum by its function.
            if asked.by.is_none()
                && asked.what.is_total()
                && asked.list.once.is_none()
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
        // A list that is worked out once is made, for whatever else reads it.
        while list.once.is_none()
            && let Some(stage) = asked(list).filter(|stage| stage.what.goes_on())
        {
            stages.push(stage);
            list = stage.list;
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
        if chain.stages.iter().filter_map(|stage| stage.by).any(reads) {
            return Chain { list, stages: Vec::new(), end: End::List };
        }
        chain
    }

    // Whether each value is asked of another system by itself: a function of the chain written there asks, and from the
    // first that does a value goes its whole way whatever becomes of the others, since none is left out by its place,
    // the chain ends at no value before its last, and nothing is carried from one to the next. What the values ask is
    // then asked together (docs/design/outside.md, "Asks that go together").
    fn asks_each(&self) -> bool {
        let end = if let End::Asked(end) = self.end { Some(end) } else { None };
        let asking = |stage: Asked| stage.by.and_then(written).is_some_and(|it| asks(&it.body));
        let Some(first) = self.stages.iter().copied().chain(end).position(asking) else { return false };
        let by_itself = self
            .stages
            .iter()
            .skip(first)
            .all(|stage| matches!(stage.what, Each::Filter | Each::Map | Each::FilterMap | Each::FlatMap));
        let whole = match self.end {
            End::List | End::Last | End::Length => true,
            End::First => false,
            End::Asked(end) => !matches!(
                end.what,
                Each::Find | Each::FindIndex | Each::Any | Each::All | Each::Fold | Each::TryMap | Each::MapValues
            ),
        };
        by_itself && whole
    }

    // What a field of a row holds in every row that comes to the end of the chain, each `field == value` among the
    // conditions joined by `and` of the `filter`s the chain begins with, and of a `count`, an `any`, or a `find` that ends
    // one of nothing else: the walk then goes over the rows the list keeps under one of them, each still tested, and not
    // over every row (`List::kept_under`). The value is one that is known before the first row, where reading it neither stops
    // nor asks: a constant, or a name that is neither the row nor one the function gives of each row with `is`, and a
    // field of one, as they are written. The functions are those written there, which ask no other system and end at
    // their end: one that asks is asked of every row.
    fn under(&self) -> Vec<(&'e str, &'e Expr)> {
        let tests = |stage: &Asked<'e>| {
            let (row, body) = stage.by.and_then(written).and_then(|it| match it.params.as_slice() {
                [row] if row.shape.is_none() => Some((row.name.as_str(), &it.body)),
                _ => None,
            })?;
            (!ends_early(body) && !asks(body)).then_some((row, body))
        };
        let mut filters = self.stages.iter().take_while(|stage| stage.what == Each::Filter).map(tests);
        let mut tested: Vec<(&str, &Expr)> = filters.by_ref().map_while(|test| test).collect();
        let every = tested.len() == self.stages.len();
        if let (true, End::Asked(end @ Asked { what: Each::Count | Each::Any | Each::Find, .. })) = (every, self.end) {
            tested.extend(tests(&end));
        }
        let mut found = Vec::new();
        for (row, body) in tested {
            let mut of_each = BTreeSet::from([row.to_string()]);
            bound_by(body, &mut of_each);
            for part in conjuncts(body) {
                let ExprKind::Binop { op, a, b } = &part.kind else { continue };
                let held = [(a, b), (b, a)].into_iter().find_map(|(field, value)| {
                    Some((row_field(row, field)?, &**value)).filter(|(_, value)| known_before(value, &of_each))
                });
                found.extend(held.filter(|_| op == "=="));
            }
        }
        found
    }

    // The lists its `zip`s go over with its own.
    fn beside(&self) -> Vec<&'e Expr> {
        self.stages.iter().filter(|stage| stage.what == Each::Zip).filter_map(|stage| stage.given).collect()
    }

    /// How many places of its frame it takes at one time, at most.
    pub(super) fn places(&self) -> usize {
        let end = if let End::Asked(end) = self.end { Some(end) } else { None };
        let mut parts = vec![self.list];
        // What the loop keeps, with what a stage does and what its function gives, which stay for those after it, and the
        // rows it goes over with the value they are found by.
        let mut stay = 14;
        for Asked { what, by, given, .. } in self.stages.iter().copied().chain(end) {
            parts.extend(by.into_iter().chain(given));
            let made = by.and_then(written).map(|it| &it.body);
            stay += 6 + match made.map(|made| &made.kind) {
                Some(ExprKind::Tuple(items)) => items.len(),
                // The loop over the list it gives is around what comes after it.
                Some(_) if what == Each::FlatMap => by.map_or(0, places),
                _ => 0,
            };
        }
        stay + parts.into_iter().map(places).max().unwrap_or(0)
    }
}

// Whether a value is the same for every row of a walk, and read before the first with nothing that stops or asks: a
// constant, a name that is not `of_each`, the row and what the function gives of it, or a field of one that is there.
fn known_before(value: &Expr, of_each: &BTreeSet<String>) -> bool {
    match &value.kind {
        ExprKind::Int(_) | ExprKind::Number(_) | ExprKind::Text(_) | ExprKind::Bool(_) | ExprKind::Money { .. } => true,
        ExprKind::Name(name) => !of_each.contains(name),
        ExprKind::Field { a, name, blank: None, base: Base::There, .. } => {
            tuple_place(name).is_none() && known_before(a, of_each)
        }
        _ => false,
    }
}

// What is done with each value of a chain whose loop was begun, with the place it keeps something in from one value to the
// next, or, of a `zip`, which of the walks is that of the other list.
struct Stage<'e> {
    what: Each,
    by: Option<By<'e>>,
    kept: u16,
}

// A chain whose loop was begun: what it goes over, the row it is at, its stages, and whether each value is asked of
// another system by itself (`Chain::asks_each`).
pub(super) struct Gone<'e> {
    over: Over,
    row: Src,
    stages: Vec<Stage<'e>>,
    tried: bool,
}

// Where a loop is left for good before its end: how many walks are around it, and the operations that leave it.
struct Out {
    walks: u16,
    from: Vec<usize>,
}

// What is done with a value at the end of its way.
type Body<'b, 'c> = &'b mut dyn FnMut(&mut Builder<'c>, Held);

impl<'c> Builder<'c> {
    /// What a chain gives, to a place.
    pub(super) fn chain(&mut self, e: &Expr, chain: &Chain, dst: u16) {
        let released = self.released.contains(&e.id);
        if !released && self.in_one_step(chain, dst) {
            return;
        }
        let word = if let ExprKind::Method { name, .. } = &e.kind { name } else { "a chain" };
        if let End::Asked(Asked { what: Each::MapValues, by: Some(by), .. }) = chain.end {
            self.map_values(chain.list, by, dst);
            return;
        }
        let mut gone = if released {
            // The rows of a total that a `declassify` releases are kept, which those of a walk are.
            let over = self.walk(chain.list, word, &chain.beside(), &[]);
            self.gone(over, chain)
        } else {
            self.goes_over(chain, word)
        };
        gone.tried = chain.asks_each();
        match chain.end {
            End::List => self.listed(&gone, None, dst),
            End::First => self.until(&gone, Each::Find, None, dst),
            End::Last => {
                let last = self.slot();
                let none = self.constant(Value::None);
                self.op(Op::Move { dst: last, src: none });
                self.turns(&gone, &mut |builder, value| {
                    let src = builder.whole(value);
                    builder.op(Op::Some { dst: last, src });
                });
                self.op(Op::Move { dst, src: Src::Take(last) });
            }
            End::Length => self.streamed(&gone, (Each::Count, None), None, dst),
            End::Asked(Asked { what, by, given, .. }) => {
                let by = by.map(|by| self.before_rows(gone.over, |builder| builder.by(by)));
                let by = by.as_ref();
                match (what, by, given) {
                    (Each::Find | Each::FindIndex | Each::Any | Each::All, ..) => self.until(&gone, what, by, dst),
                    (Each::Fold, Some(by), Some(start)) => self.fold(&gone, by, start, dst),
                    (Each::Min | Each::Max, ..) => self.best(&gone, by, what == Each::Max, dst),
                    (Each::Sort, ..) => self.settled(&gone, by, Keyed::Sorted, dst),
                    (Each::Unique, ..) => self.settled(&gone, by, Keyed::Unique, dst),
                    (Each::Group, ..) => self.settled(&gone, by, Keyed::Grouped, dst),
                    (Each::Partition, ..) => self.settled(&gone, by, Keyed::Parted, dst),
                    (Each::TryMap, ..) => self.listed(&gone, by, dst),
                    (Each::Count | Each::Sum, ..) if !released => self.streamed(&gone, (what, by), given, dst),
                    _ => self.kept(&gone, (what, by), given, released.then_some((e, chain.list)), dst),
                }
            }
        }
    }

    // A total or a list of what a function reads of each row, and nothing more, worked out over the rows as the list keeps
    // them: whether it is one.
    fn in_one_step(&mut self, chain: &Chain, dst: u16) -> bool {
        let field = |by: &Expr| of_one(by).and_then(|(item, body)| row_field(item, body)).map(str::to_string);
        let (field, total) = match (chain.end, chain.stages.as_slice()) {
            (End::List, [Asked { what: Each::Map, by: Some(by), .. }]) => (field(by), None),
            (End::Asked(Asked { what: what @ (Each::Count | Each::Sum), by, given, .. }), []) => {
                let Src::Const(start) = self.zero(given) else { return false };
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
        let over = self.over(chain.list, word, &chain.beside(), &chain.under());
        self.gone(over, chain)
    }

    fn gone<'e>(&mut self, over: Over, chain: &Chain<'e>) -> Gone<'e> {
        let mut stages = chain.stages.as_slice();
        // Rows left out before any other thing is done are not gone over.
        if let (Rows::Walk, [Asked { what: Each::Skip, given: Some(many), .. }, rest @ ..]) = (over.rows, stages) {
            let before = self.next;
            let many = self.before_rows(over, |builder| builder.src(many));
            self.next = before;
            self.op(Op::SkipRows { many });
            stages = rest;
        }
        let mut beside = self.loops;
        let stages =
            self.before_rows(over, |builder| stages.iter().map(|stage| builder.stage(stage, &mut beside)).collect());
        Gone { over, row: self.row(over), stages, tried: false }
    }

    // What a stage keeps is worked out before the first row. The walks of the lists beside are in the order of the stages.
    fn stage<'e>(&mut self, Asked { what, by, given, .. }: &Asked<'e>, beside: &mut u16) -> Stage<'e> {
        let by = by.map(|by| self.by(by));
        let kept = match (what, given) {
            (Each::Take | Each::Skip, Some(many)) => {
                let left = self.slot();
                self.into(many, left);
                left
            }
            (Each::SkipWhile, _) => self.starts(Value::Bool(false)),
            // The place it is at.
            (Each::Enumerate, _) => self.starts(Value::Int(-1)),
            (Each::Zip, _) => {
                *beside += 1;
                *beside - 1
            }
            _ => 0,
        };
        Stage { what: *what, by, kept }
    }

    // A place that begins as a constant.
    fn starts(&mut self, value: Value) -> u16 {
        let (dst, src) = (self.slot(), self.constant(value));
        self.op(Op::Move { dst, src });
        dst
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

    /// What is done for each row of a chain, with the value it comes to; of one that a stage leaves out, nothing.
    pub(super) fn turns(&mut self, gone: &Gone, body: Body<'_, 'c>) {
        let mut out = Out { walks: self.loops, from: Vec::new() };
        // A value whose ask has no answer yet is left for the next, and the loop waits at its end.
        let tried = gone.tried.then(|| self.op(Op::Tried { to: 0 }));
        let around = std::mem::replace(&mut self.trying, gone.tried);
        self.each(gone.over, |builder| builder.on(&gone.stages, Held::At(gone.row), &mut out, body));
        self.trying = around;
        self.patch_all(out.from);
        if let Some(tried) = tried {
            self.ops[tried] = Op::Tried { to: self.turned };
            self.op(Op::TriedAll);
        }
    }

    // The rest of the way of one value.
    fn on(&mut self, stages: &[Stage], value: Held, out: &mut Out, body: Body<'_, 'c>) {
        let Some((Stage { what, by, kept }, rest)) = stages.split_first() else { return body(self, value) };
        let (kept, zero) = (*kept, self.constant(Value::Int(0)));
        let (one, less) = (self.constant(Value::Int(1)), self.constant(Value::Int(-1)));
        // Where the code goes on to the next value from, and where it leaves the loop.
        let (mut past, mut ends) = (Vec::new(), Vec::new());
        match (what, by) {
            (Each::Filter, Some(by)) => {
                self.holds(by, value, &mut past);
                self.on(rest, value, out, body);
            }
            (Each::Map, Some(by)) => {
                let made = self.made(by, value);
                self.on(rest, made, out, body);
            }
            (Each::FilterMap, Some(by)) => {
                let made = self.something(by, value, &mut past);
                self.on(rest, made, out, body);
            }
            (Each::FlatMap, Some(by)) => {
                self.inner(by, value, &mut |builder, value| builder.on(rest, value, out, body));
            }
            (Each::TakeWhile, Some(by)) => {
                self.holds(by, value, &mut ends);
                self.on(rest, value, out, body);
            }
            (Each::SkipWhile, Some(by)) => {
                let begun = self.op(Op::When { src: Src::Slot(kept), to: 0 });
                let mut unless = Vec::new();
                self.holds(by, value, &mut unless);
                past.push(self.op(Op::Jump(0)));
                self.patch_all(unless);
                let yes = self.constant(Value::Bool(true));
                self.op(Op::Move { dst: kept, src: yes });
                self.patch(begun);
                self.on(rest, value, out, body);
            }
            (Each::Skip, _) => {
                let left = Src::Slot(kept);
                let none = self.op(Op::UnlessBin { op: Bin::Gt, a: left, b: zero, to: 0 });
                self.op(Op::AddTo { total: kept, src: less });
                past.push(self.op(Op::Jump(0)));
                self.patch(none);
                self.on(rest, value, out, body);
            }
            (Each::Take, _) => {
                let left = Src::Slot(kept);
                ends.push(self.op(Op::UnlessBin { op: Bin::Gt, a: left, b: zero, to: 0 }));
                self.op(Op::AddTo { total: kept, src: less });
                self.on(rest, value, out, body);
                // The last of them ends the loop, and the value after it is not looked for.
                ends.push(self.op(Op::UnlessBin { op: Bin::Gt, a: left, b: zero, to: 0 }));
            }
            (Each::Enumerate, _) => {
                self.op(Op::AddTo { total: kept, src: one });
                let value = stays(self.whole(value));
                self.on(rest, Held::Pair([Src::Slot(kept), value]), out, body);
            }
            (Each::Zip, _) => {
                ends.push(self.op(Op::Along { walk: kept, to: 0 }));
                let value = stays(self.whole(value));
                self.on(rest, Held::Pair([value, Src::Row(kept)]), out, body);
            }
            _ => unreachable!("{what:?} is the end of a chain"),
        }
        if !ends.is_empty() {
            past.push(self.op(Op::Jump(0)));
            self.patch_all(ends);
            self.leave(self.loops - out.walks, 0);
            out.from.push(self.op(Op::Jump(0)));
        }
        self.patch_all(past);
    }

    // What a function gives of a value.
    fn made(&mut self, by: &By, value: Held) -> Held {
        match by {
            By::Here(it) => {
                let names = self.scope.len();
                let param = it.params.first().map_or("", |param| &param.name);
                self.scope.push((param.to_string(), value));
                let made = if ends_early(&it.body) {
                    let made = self.slot();
                    self.written(&it.body, made);
                    Held::At(Src::Slot(made))
                } else if let ExprKind::Tuple(items) = &it.body.kind {
                    // Its parts are most often all that is read of it.
                    let (first, n) = self.all(items);
                    Held::Parts { first, n }
                } else {
                    Held::At(stays(self.src(&it.body)))
                };
                self.scope.truncate(names);
                made
            }
            By::Held(func) => {
                let made = self.slot();
                self.whole_to(value, made);
                self.op(Op::Apply { dst: made, func: Src::Slot(*func), first: made, n: 1 });
                Held::At(Src::Slot(made))
            }
        }
    }

    // What is in the `Option` that a function gives of a value: the code goes on when there is something.
    fn something(&mut self, by: &By, value: Held, unless: &mut Vec<usize>) -> Held {
        let dst = self.slot();
        match by {
            By::Here(it) if !ends_early(&it.body) => {
                let names = self.scope.len();
                self.scope.push((it.params.first().map_or(String::new(), |param| param.name.clone()), value));
                self.found(&it.body, dst, unless);
                self.scope.truncate(names);
            }
            by => {
                let made = self.made(by, value);
                let src = self.whole(made);
                unless.push(self.op(Op::BindSome { dst, src, to: 0 }));
            }
        }
        Held::At(Src::Slot(dst))
    }

    // The values of the list that a function gives of a value, one after the other. A chain written there is a loop of this
    // one, and its list is not made either.
    fn inner(&mut self, by: &By, value: Held, body: Body<'_, 'c>) {
        match by {
            By::Here(it) if !ends_early(&it.body) => {
                let names = self.scope.len();
                self.scope.push((it.params.first().map_or(String::new(), |param| param.name.clone()), value));
                let mut gone = self.goes_over(&Chain::over(&it.body, End::List), "flat_map");
                gone.tried = self.trying;
                self.turns(&gone, body);
                self.scope.truncate(names);
            }
            by => {
                let made = self.made(by, value);
                let src = self.whole(made);
                let text = self.code.str("flat_map expects a list");
                self.op(Op::Walk { src, text });
                let tried = self.trying;
                let gone = Gone { over: Over::WALK, row: self.row(Over::WALK), stages: Vec::new(), tried };
                self.turns(&gone, body);
            }
        }
    }

    // Whether a function says yes of a value: the code goes on when it does, and elsewhere when it does not.
    fn holds(&mut self, by: &By, value: Held, unless: &mut Vec<usize>) {
        let (before, names) = (self.next, self.scope.len());
        match by {
            By::Here(it) if !ends_early(&it.body) => {
                let param = it.params.first().map_or("", |param| &param.name);
                self.scope.push((param.to_string(), value));
                self.when(&it.body, unless);
            }
            by => {
                let made = self.made(by, value);
                let src = self.whole(made);
                unless.push(self.op(Op::Unless { src, to: 0 }));
            }
        }
        self.scope.truncate(names);
        self.next = before;
    }

    // A value as an operation reads it: a tuple is made of one that is in parts.
    fn whole(&mut self, value: Held) -> Src {
        if let Held::At(src) = value {
            return src;
        }
        let dst = self.slot();
        self.whole_to(value, dst);
        Src::Slot(dst)
    }

    /// The same, to a place.
    pub(super) fn whole_to(&mut self, value: Held, dst: u16) {
        let parts = match value {
            Held::At(src) => {
                self.op(Op::Move { dst, src });
                return;
            }
            Held::Parts { first, n } => (first..first + n).map(Src::Slot).collect(),
            Held::Pair(both) => Vec::from(both),
            Held::Maybe { .. } => unreachable!("what may be missing is no tuple"),
        };
        let before = self.next;
        for src in &parts {
            let dst = self.slot();
            self.op(Op::Move { dst, src: *src });
        }
        self.next = before;
        let n = u16::try_from(parts.len()).expect("a tuple of few");
        self.op(Op::Tuple { dst, first: before, n });
    }

    // The values that come to the end, or what a `try_map` makes of them, which its first mistake is given instead of.
    fn listed(&mut self, gone: &Gone, tried: Option<&By>, dst: u16) {
        let (around, mut wrong) = (self.loops, Vec::new());
        self.gathering(|builder| {
            builder.turns(gone, &mut |builder, value| {
                let Some(by) = tried else {
                    let src = builder.whole(value);
                    builder.op(Op::KeepValue(src));
                    return;
                };
                let made = builder.made(by, value);
                let (made, held) = (builder.whole(made), builder.slot());
                let mistake = builder.op(Op::BindSome { dst: held, src: made, to: 0 });
                builder.op(Op::KeepValue(Src::Slot(held)));
                let on = builder.op(Op::Jump(0));
                builder.patch(mistake);
                builder.op(Op::Move { dst, src: made });
                builder.leave(builder.loops - around, 1);
                wrong.push(builder.op(Op::Jump(0)));
                builder.patch(on);
            });
        });
        self.op(Op::Gathered { dst });
        if tried.is_some() {
            self.op(Op::Ok { dst, src: Src::Slot(dst) });
        }
        self.patch_all(wrong);
    }

    // The values with what a function gives of each, or by themselves, put in order, in groups, or apart at their end.
    fn settled(&mut self, gone: &Gone, by: Option<&By>, how: Keyed, dst: u16) {
        self.gathering(|builder| {
            builder.turns(gone, &mut |builder, value| {
                let key = by.map(|by| {
                    let key = builder.made(by, value);
                    builder.whole(key)
                });
                let value = builder.whole(value);
                builder.op(match key {
                    Some(key) => Op::KeepBy { key, value },
                    None => Op::KeepValue(value),
                });
            });
        });
        self.op(Op::Settled { dst, how });
    }

    /// What a pattern is asked of a text, with what a `replace` puts in place of each match, or the function by which a
    /// `replace_by` says it, which is given each in a loop.
    pub(super) fn patterned(&mut self, text: &Expr, (pattern, asks): (&str, Matching), with: Option<&Expr>, dst: u16) {
        let pattern = match Pattern::read(pattern, asks == Matching::Matches) {
            Ok(pattern) => pattern,
            Err(wrong) => return self.fail(wrong.reason),
        };
        self.code.patterns.push(pattern);
        let at = place(self.code.patterns.len() - 1);
        let src = self.src(text);
        let Some(with) = with else {
            self.op(Op::Match { dst, src, at, asks, with: 0 });
            return;
        };
        let held = self.slot();
        if asks == Matching::Replace {
            self.into(with, held);
            self.op(Op::Match { dst, src, at, asks, with: held });
            return;
        }
        self.op(Op::Match { dst: held, src, at, asks, with: 0 });
        let matches = self.slot();
        self.op(Op::Place { dst: matches, src: Src::Slot(held), at: 1 });
        self.made_of_each(matches, with);
        self.op(Op::Woven { dst, apart: Src::Slot(held) });
    }

    // What a function makes of each value of a map, under the keys it has.
    fn map_values(&mut self, map: &Expr, by: &Expr, dst: u16) {
        let held = self.slot();
        self.into(map, held);
        let values = self.slot();
        let name = self.code.str("map_values expects a map");
        let lib = Lib::Data(Ask::Values);
        self.op(Op::Library { dst: values, recv: Src::Slot(held), lib, first: values, n: 0, name });
        self.made_of_each(values, by);
        self.op(Op::Valued { dst, map: Src::Slot(held) });
    }

    // What a function makes of each value of a list in a place, kept.
    fn made_of_each(&mut self, values: u16, by: &Expr) {
        let text = self.code.str("this goes over a list");
        self.op(Op::Walk { src: Src::Slot(values), text });
        let gone = Gone { over: Over::WALK, row: self.row(Over::WALK), stages: Vec::new(), tried: false };
        let by = self.before_rows(gone.over, |builder| builder.by(by));
        self.gathering(|builder| {
            builder.turns(&gone, &mut |builder, value| {
                let made = builder.made(&by, value);
                let src = builder.whole(made);
                builder.op(Op::KeepValue(src));
            });
        });
    }

    // `find`, `find_index`, `any`, and `all`, and the first of all when nothing is asked, which end as soon as what they
    // give is known.
    fn until(&mut self, gone: &Gone, what: Each, by: Option<&By>, dst: u16) {
        let (yes, no) = (self.constant(Value::Bool(true)), self.constant(Value::Bool(false)));
        let one = self.constant(Value::Int(1));
        let (around, mut found) = (self.loops, Vec::new());
        let at = (what == Each::FindIndex).then(|| self.starts(Value::Int(-1)));
        self.turns(gone, &mut |builder, value| {
            if let Some(at) = at {
                builder.op(Op::AddTo { total: at, src: one });
            }
            let mut unless = Vec::new();
            if let Some(by) = by {
                builder.holds(by, value, &mut unless);
            }
            // The first that does not hold ends an `all`, and the first that does the others.
            let on = (what == Each::All).then(|| builder.op(Op::Jump(0)));
            if what == Each::All {
                builder.patch_all(std::mem::take(&mut unless));
            }
            let src = match (what, at) {
                (Each::Any, _) => yes,
                (Each::All, _) => no,
                (_, Some(at)) => Src::Slot(at),
                _ => builder.whole(value),
            };
            let says = matches!(what, Each::Any | Each::All);
            builder.op(if says { Op::Move { dst, src } } else { Op::Some { dst, src } });
            builder.leave(builder.loops - around, 0);
            found.push(builder.op(Op::Jump(0)));
            on.into_iter().chain(unless).for_each(|at| builder.patch(at));
        });
        let src = match what {
            Each::Any => no,
            Each::All => yes,
            _ => self.constant(Value::None),
        };
        self.op(Op::Move { dst, src });
        self.patch_all(found);
    }

    // What is carried from one value to the next, in a place of the frame.
    fn fold(&mut self, gone: &Gone, by: &By, start: &Expr, dst: u16) {
        let carried = self.slot();
        self.before_rows(gone.over, |builder| builder.into(start, carried));
        self.turns(gone, &mut |builder, value| match by {
            By::Here(it) => {
                let names = builder.scope.len();
                for (param, held) in it.params.iter().zip([Held::At(Src::Slot(carried)), value]) {
                    builder.scope.push((param.name.clone(), held));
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
                builder.whole_to(value, second);
                builder.op(Op::Apply { dst: carried, func: Src::Slot(*func), first, n: 2 });
            }
        });
        self.op(Op::Move { dst, src: Src::Take(carried) });
    }

    // The least or the most of the values, or the one a function gives the least or the most of, kept in a place of the
    // frame beside what it goes by.
    fn best(&mut self, gone: &Gone, by: Option<&By>, last: bool, dst: u16) {
        let kept = self.starts(Value::None);
        self.starts(Value::None);
        self.turns(gone, &mut |builder, value| {
            let key = by.map(|by| builder.made(by, value));
            let value = stays(builder.whole(value));
            let key = key.map_or(value, |key| builder.whole(key));
            builder.op(Op::Best { kept, value, key, last });
        });
        self.op(Op::Kept { dst, kept });
    }

    // A count or a sum, worked out as the values go by: the total is in a place of the frame, from its start, and no value
    // is kept.
    fn streamed(&mut self, gone: &Gone, (what, by): (Each, Option<&By>), start: Option<&Expr>, dst: u16) {
        let total = self.slot();
        let start = self.zero(start);
        self.op(Op::Move { dst: total, src: start });
        let yes = self.constant(Value::Bool(true));
        self.turns(gone, &mut |builder, value| {
            if what == Each::Sum {
                let added = by.map_or(value, |by| builder.made(by, value));
                let src = builder.whole(added);
                builder.op(Op::AddTo { total, src });
                return;
            }
            match by {
                // A value that says whether is one more or none, and a condition makes no such value first.
                Some(By::Here(it)) if matches!(it.body.kind, ExprKind::Name(_) | ExprKind::Field { .. }) => {
                    let held = builder.made(&By::Here(it), value);
                    let src = builder.whole(held);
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
            builder.turns(gone, &mut |builder, value| {
                let src = match by {
                    None if what == Each::Count => yes,
                    by => {
                        let made = by.map_or(value, |by| builder.made(by, value));
                        builder.whole(made)
                    }
                };
                builder.op(if released.is_some() { Op::Keep(src) } else { Op::KeepValue(src) });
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
