//! The compiler of an expression to the operations of a function (`code`).

use super::code::{
    Code, FieldCode, Func, NO_FIELD, Op, OutsideCode, PhraseCode, Piece, QueryCode, RecordCode, RelationCode, Shape,
    Src, place,
};
use super::data::Make;
use super::library::{Asks, Bin, Lib};
use super::uses::{Last, read_in_place};
use super::{Read, Site, TEXT_MAX, Totalled};
use crate::check::walk::children;
use crate::syntax::ast::{Aggregate, Expr, ExprKind, Part, Pattern, SType, Unop};
use crate::syntax::show::show_expr;
use crate::value::number::{Number, OneOp};
use crate::value::{Currency, Value};
use std::collections::HashSet;
use std::sync::Arc;

/// The most parts the body of a pure has to be written where it is called, and how many pures deep, and how long a
/// function may be before no more is: a small pure costs no call, and a function stays of a size.
const SMALL: usize = 48;
const INSIDE: usize = 4;
const LONG: usize = 4096;

/// The most values written after a list that are put there one at a time.
const FEW: usize = 8;

/// The most items of a list, or entries of a map, a program writes that are put in places of the frame at once.
const PART: usize = 256;

pub(super) struct Builder<'c> {
    code: &'c mut Code,
    ops: Vec<Op>,
    // The names the body makes, each with where its value is: a place of the frame, or the row of a loop.
    scope: Vec<(String, Held)>,
    // Where the names of the pure whose body is being written begin among them: it reads no others.
    own: usize,
    // How many pures are being written inside one another.
    inside: usize,
    // The first place of the frame that holds nothing now, and how many places the frame has.
    next: u16,
    slots: u16,
    // How many loops are around what is compiled.
    loops: u16,
    last: Last,
    // The expressions a `declassify` releases, whose aggregates keep the rows they read.
    released: HashSet<u32>,
    // How many maps are being gathered around what is compiled.
    gathers: u16,
    // Where a `?` of what is compiled goes when it finds nothing.
    exit: Exit,
    // The ends of the pures written here, each once it is known.
    ends: Vec<u32>,
    // What each `?` does when it finds nothing, written after the rest, so the way most often gone is a straight one.
    leaves: Vec<Leave>,
}

/// What an expression is compiled as.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Whole {
    /// The body of a pure.
    Pure,
    /// An expression of anything else.
    Value,
    /// A condition of anything else, whose names what it guards reads.
    Bound,
}

// Where a name's value is.
#[derive(Clone, Copy)]
enum Held {
    At(Src),
    // What a `match` reads that may be missing: whether it is there, and what it is. No `Option` is made for it.
    Maybe { there: u16, value: u16 },
    // The parts of a tuple a `match` reads, in places one after another. No tuple is made for them.
    Parts { first: u16, n: u16 },
}

// What a `?` ends: a pure written here, whose value goes to `dst` and whose code goes on at its end, or the function;
// and how many loops and maps are around that.
#[derive(Clone, Copy)]
struct Exit {
    inside: Option<(u16, usize)>,
    pure: bool,
    loops: u16,
    gathers: u16,
}

// A `?` that finds nothing: the operations that find it, what it gives back, and what it leaves.
struct Leave {
    from: Vec<usize>,
    gives: Src,
    spare: u16,
    walks: u16,
    gathers: u16,
    exit: Exit,
}

/// Whether the body of a pure is small enough to be written where the pure is called.
pub(super) fn small(body: &Expr) -> bool {
    fn within(e: &Expr, left: &mut usize) -> bool {
        *left > 0 && {
            *left -= 1;
            children(e).into_iter().all(|e| within(e, left))
        }
    }
    within(body, &mut SMALL.clone())
}

// The place of a tuple a field names, `1` of `pair.1`; none for the field of a record, whose name starts with no digit.
fn tuple_place(name: &str) -> Option<u32> {
    name.parse().ok()
}

// The field a body reads of the row it is given and nothing else, `l.price` of `l`: one that is no person's, whose
// forgotten value the code says nothing of.
fn row_field<'e>(item: &str, body: &'e Expr) -> Option<&'e str> {
    match &body.kind {
        ExprKind::Field { name, .. } if read_in_place(body) == Some(item) => Some(name),
        _ => None,
    }
}

// The collection an aggregate walks, when the list is a name, for the hooks to say.
fn name_of(list: &Expr) -> String {
    match &list.kind {
        ExprKind::Name(name) => name.clone(),
        _ => String::new(),
    }
}

// Whether a name may be a tag: a name in capitals, `Paid`, or a module's, `orders.Paid`.
fn tag_like(name: &str) -> bool {
    let last = name.rsplit('.').next().unwrap_or(name);
    last.starts_with(|c: char| c.is_ascii_uppercase()) && last.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

// Whether an expression reads what may be missing, of which `found` makes no `Option`.
fn missing(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::Index { .. } | ExprKind::Field { maybe: true, .. })
}

// Whether an operator says whether, and nothing else.
fn compares(op: Bin) -> bool {
    matches!(op, Bin::Eq | Bin::Ne | Bin::Lt | Bin::Gt | Bin::Le | Bin::Ge)
}

impl Builder<'_> {
    /// The function of an expression, given the names of its parameters.
    pub(super) fn compile(code: &mut Code, params: &[&str], expr: &Expr, whole: Whole) -> Func {
        let mut builder = Builder {
            code,
            ops: Vec::new(),
            scope: Vec::new(),
            own: 0,
            inside: 0,
            next: 0,
            slots: 0,
            loops: 0,
            last: Last::default(),
            released: HashSet::new(),
            gathers: 0,
            exit: Exit { inside: None, pure: whole == Whole::Pure, loops: 0, gathers: 0 },
            ends: Vec::new(),
            leaves: Vec::new(),
        };
        for param in params {
            let slot = builder.slot();
            builder.scope.push(((*param).to_string(), Held::At(Src::Slot(slot))));
        }
        let mut binds = Vec::new();
        if whole == Whole::Bound && binding(expr) {
            let before = builder.scope.len();
            let held = builder.held(expr);
            builder.op(Op::Return(held));
            for (name, src) in builder.scope.split_off(before) {
                if let Held::At(Src::Slot(slot)) = src {
                    binds.push((name, slot));
                }
            }
        } else {
            for param in params {
                builder.last.find(expr, param, false);
            }
            let value = builder.src(expr);
            builder.op(Op::Return(value));
        }
        builder.leave_all();
        Func { ops: builder.ops, params: params.len(), slots: usize::from(builder.slots), binds }
    }

    fn op(&mut self, op: Op) -> usize {
        self.ops.push(op);
        self.ops.len() - 1
    }

    fn here(&self) -> u32 {
        place(self.ops.len())
    }

    // The place an operation that goes on elsewhere goes on at: here.
    fn patch(&mut self, at: usize) {
        let here = self.here();
        match &mut self.ops[at] {
            Op::Jump(to)
            | Op::Unless { to, .. }
            | Op::When { to, .. }
            | Op::UnlessBin { to, .. }
            | Op::UnlessIs { to, .. }
            | Op::BindSome { to, .. }
            | Op::BindErr { to, .. }
            | Op::BindAt { to, .. }
            | Op::FieldOr { to, .. }
            | Op::IfMessage { other: to, .. } => *to = here,
            other => unreachable!("{other:?} does not go on elsewhere"),
        }
    }

    fn patch_all(&mut self, all: Vec<usize>) {
        for at in all {
            self.patch(at);
        }
    }

    // A place of the frame, until what it is made for ends and `next` is put back.
    fn slot(&mut self) -> u16 {
        let slot = self.next;
        self.next = slot.checked_add(1).expect("a function has fewer places than a frame counts");
        self.slots = self.slots.max(self.next);
        slot
    }

    fn local(&self, name: &str) -> Option<Src> {
        match self.named(name) {
            Some(Held::At(src)) => Some(src),
            _ => None,
        }
    }

    fn named(&self, name: &str) -> Option<Held> {
        self.scope[self.own..].iter().rev().find(|(known, _)| known == name).map(|(_, src)| *src)
    }

    fn fail(&mut self, text: impl Into<String>) {
        let text = self.code.str(text);
        self.op(Op::Fail(text));
    }

    fn constant(&mut self, value: Value) -> Src {
        Src::Const(self.code.constant(value))
    }

    fn site(&mut self, e: &Expr) -> u32 {
        self.code.sites.push(Site { id: e.id, span: e.span.clone() });
        place(self.code.sites.len() - 1)
    }

    fn field(&mut self, of: Src, name: &str) -> u32 {
        let name = self.code.str(name);
        self.code.fields.push(FieldCode { of, name });
        place(self.code.fields.len() - 1)
    }

    // The values of expressions, worked out one after another, in places one after another: the first of them.
    fn all<'e>(&mut self, exprs: impl IntoIterator<Item = &'e Expr>) -> (u16, u16) {
        let exprs: Vec<&Expr> = exprs.into_iter().collect();
        let first = self.next;
        for _ in &exprs {
            self.slot();
        }
        let mut at = first;
        for e in exprs {
            self.into(e, at);
            at += 1;
        }
        (first, at - first)
    }

    // The value of a constant expression, which is read where the code keeps it.
    fn fixed(&mut self, e: &Expr) -> Option<Src> {
        let value = match &e.kind {
            ExprKind::Int(n) => Value::Int(i64::try_from(*n).ok()?),
            ExprKind::Number(value) => value.clone(),
            ExprKind::Text(text) if text.len() <= TEXT_MAX => Value::text(text.as_str()),
            ExprKind::Bool(b) => Value::Bool(*b),
            ExprKind::Money { cents, cur } => Value::Money { amount: *cents, currency: Currency::of(cur)? },
            ExprKind::None => Value::None,
            ExprKind::Name(name) if self.code.tags.contains(name) && self.named(name).is_none() => {
                Value::Tag(self.code.shared(name.as_str()))
            }
            _ => return None,
        };
        Some(self.constant(value))
    }

    // Where an expression's value is: where it is kept, for a constant, a name the body makes, and a field of one, or
    // else a place it is worked out to, which the operation that reads it may take.
    fn src(&mut self, e: &Expr) -> Src {
        if let Some(src) = self.fixed(e) {
            return src;
        }
        if let Some(held) = read_in_place(e).and_then(|name| self.local(name)) {
            return match (&e.kind, held) {
                (ExprKind::Field { name, .. }, held) => Src::Field(self.field(held, name)),
                (_, Src::Slot(slot)) if self.last.has(e) => Src::Take(slot),
                (_, held) => held,
            };
        }
        // A part of a tuple that is in a place of its own.
        if let ExprKind::Field { a, name, maybe: false, .. } = &e.kind
            && let ExprKind::Name(held) = &a.kind
            && let Some(Held::Parts { first, n }) = self.named(held)
            && let Some(at) = tuple_place(name).and_then(|at| u16::try_from(at).ok()).filter(|at| *at < n)
        {
            return Src::Slot(first + at);
        }
        let slot = self.slot();
        self.into(e, slot);
        Src::Take(slot)
    }

    // A walk of a list begun, once it is found to be one.
    fn walk(&mut self, list: &Expr, word: &str) {
        let before = self.next;
        let src = self.src(list);
        self.next = before;
        let text = self.code.str(format!("{word} expects a list"));
        self.op(Op::Walk { src, text });
    }

    // Whether a condition holds, as a value, its names left in the scope for what it guards.
    fn held(&mut self, e: &Expr) -> Src {
        let mut unless = Vec::new();
        self.when(e, &mut unless);
        let slot = self.slot();
        self.truth(slot, unless);
        Src::Take(slot)
    }

    // `true` to a place when the code comes here, and `false` when it goes on from one of those that do not hold.
    fn truth(&mut self, dst: u16, unless: Vec<usize>) {
        let (yes, no) = (self.constant(Value::Bool(true)), self.constant(Value::Bool(false)));
        self.op(Op::Move { dst, src: yes });
        let to_end = self.op(Op::Jump(0));
        self.patch_all(unless);
        self.op(Op::Move { dst, src: no });
        self.patch(to_end);
    }

    // The code goes on when a condition holds, and elsewhere, at a place the caller patches, when it does not. Its
    // `is some(found)` names what it finds for the rest of an `and` and for what the condition guards: the names stay
    // in the scope, and their places are held, until the caller takes both back.
    fn when(&mut self, e: &Expr, unless: &mut Vec<usize>) {
        match &e.kind {
            // Whether what a `match` reads is there was found when it was worked out.
            ExprKind::Is { a, pattern: pattern @ (Pattern::None | Pattern::Some(_)) }
                if let Some((there, value)) = self.maybe(a) =>
            {
                let src = Src::Slot(there);
                if let Pattern::Some(name) = pattern {
                    unless.push(self.op(Op::Unless { src, to: 0 }));
                    if !name.is_empty() {
                        self.scope.push((name.clone(), Held::At(Src::Slot(value))));
                    }
                } else {
                    unless.push(self.op(Op::When { src, to: 0 }));
                }
            }
            ExprKind::Is { a, pattern: Pattern::Some(name) | Pattern::Ok(name) } if !name.is_empty() => {
                let dst = self.slot();
                self.found(a, dst, unless);
                self.scope.push((name.clone(), Held::At(Src::Slot(dst))));
            }
            ExprKind::Is { a, pattern: Pattern::Err(name) } if !name.is_empty() => {
                let dst = self.slot();
                let before = self.next;
                let src = self.src(a);
                self.next = before;
                unless.push(self.op(Op::BindErr { dst, src, to: 0 }));
                self.scope.push((name.clone(), Held::At(Src::Slot(dst))));
            }
            // Every value is of the shape of a name, which names it: where it is, when nothing reads it there after.
            ExprKind::Is { a, pattern: Pattern::Held(name) } => {
                let held = match self.src(a) {
                    Src::Take(slot) => Src::Slot(slot),
                    row @ Src::Row(_) => row,
                    src => {
                        let dst = self.slot();
                        self.op(Op::Move { dst, src });
                        Src::Slot(dst)
                    }
                };
                self.scope.push((name.clone(), Held::At(held)));
            }
            ExprKind::Is { a, pattern: Pattern::Tag(tag) } if missing(a) || self.maybe(a).is_some() => {
                let held = self.slot();
                self.found(a, held, unless);
                self.next = held;
                let shape = Shape::Tag(self.code.str(tag.clone()));
                unless.push(self.op(Op::UnlessIs { src: Src::Slot(held), shape, to: 0 }));
            }
            ExprKind::Is { a, pattern } => {
                let before = self.next;
                let src = self.src(a);
                self.next = before;
                let shape = self.shape(pattern);
                unless.push(self.op(Op::UnlessIs { src, shape, to: 0 }));
            }
            // The right side is not read when the left does not hold.
            ExprKind::Binop { op, a, b } if op == "and" => {
                self.when(a, unless);
                self.when(b, unless);
            }
            // `or` stops at the first side that holds, so the other side is not read.
            ExprKind::Binop { op, a, b } if op == "or" => {
                let (before, names) = (self.next, self.scope.len());
                let src = self.src(a);
                let holds = self.op(Op::When { src, to: 0 });
                self.next = before;
                self.when(b, unless);
                self.scope.truncate(names);
                self.next = before;
                self.patch(holds);
            }
            ExprKind::Binop { op, a, b } if Bin::of(op).is_some_and(compares) => {
                let op = Bin::of(op).expect("an operator");
                let before = self.next;
                let (a, b) = (self.src(a), self.src(b));
                self.next = before;
                unless.push(self.op(Op::UnlessBin { op, a, b, to: 0 }));
            }
            ExprKind::Unop { op: Unop::Not, a } => {
                let before = self.next;
                let src = self.src(a);
                self.next = before;
                unless.push(self.op(Op::When { src, to: 0 }));
            }
            _ => {
                let before = self.next;
                let src = self.src(e);
                self.next = before;
                unless.push(self.op(Op::Unless { src, to: 0 }));
            }
        }
    }

    // What an expression that is an Option holds, to a place, and elsewhere, at a place the caller patches, when it
    // holds nothing: `rows[id]` and `rows[id].total`, the most of them, which make no `Option` for it.
    fn found(&mut self, e: &Expr, dst: u16, unless: &mut Vec<usize>) {
        let before = self.next;
        match &e.kind {
            ExprKind::Index { a: held, i } => {
                let (held, key) = (self.src(held), self.src(i));
                unless.push(self.op(Op::BindAt { dst, held, key, to: 0 }));
            }
            ExprKind::Some(value) => self.into(value, dst),
            ExprKind::Name(_) if let Some((there, value)) = self.maybe(e) => {
                unless.push(self.op(Op::Unless { src: Src::Slot(there), to: 0 }));
                self.op(Op::Move { dst, src: Src::Slot(value) });
            }
            ExprKind::Field { a, name, blank, maybe: true, .. } => {
                let row = self.slot();
                self.found(a, row, unless);
                if let Some(at) = tuple_place(name) {
                    self.op(Op::Place { dst, src: Src::Slot(row), at });
                } else {
                    self.read_field(Src::Slot(row), name, blank.as_deref(), dst);
                }
            }
            _ => {
                let src = self.src(e);
                unless.push(self.op(Op::BindSome { dst, src, to: 0 }));
            }
        }
        self.next = before;
    }

    // A field of a value to a place, and what it reads as when it is forgotten.
    fn read_field(&mut self, src: Src, name: &str, blank: Option<&Expr>, dst: u16) {
        let field = self.field(src, name);
        if let Some(blank) = blank {
            let at = self.op(Op::FieldOr { dst, src, field, to: 0 });
            self.into(blank, dst);
            self.patch(at);
        } else {
            self.op(Op::FieldOf { dst, src, field });
        }
    }

    fn shape(&mut self, pattern: &Pattern) -> Shape {
        match pattern {
            Pattern::None => Shape::None,
            Pattern::Some(_) => Shape::Some,
            Pattern::Tag(name) => Shape::Tag(self.code.str(name.clone())),
            Pattern::Ok(_) => Shape::Ok,
            Pattern::Err(_) => Shape::Err,
            Pattern::Held(_) => unreachable!("every value is of the shape of a name"),
        }
    }

    // The places of a name a `match` reads that may be missing.
    fn maybe(&self, e: &Expr) -> Option<(u16, u16)> {
        let ExprKind::Name(name) = &e.kind else { return None };
        match self.named(name)? {
            Held::Maybe { there, value } => Some((there, value)),
            _ => None,
        }
    }

    // What a `match` reads, worked out once under its name: what may be missing, and a tuple the program writes there,
    // as their parts, which most cases read and nothing else.
    fn matched(&mut self, of: &Expr, name: &str, body: &Expr) {
        let held = match &of.kind {
            ExprKind::Tuple(items) => {
                let (first, n) = self.all(items);
                Held::Parts { first, n }
            }
            _ if missing(of) => {
                let (there, value) = (self.slot(), self.slot());
                let mut unless = Vec::new();
                self.found(of, value, &mut unless);
                self.truth(there, unless);
                Held::Maybe { there, value }
            }
            _ => {
                let slot = self.slot();
                self.into(of, slot);
                self.last.find(body, name, false);
                Held::At(Src::Slot(slot))
            }
        };
        self.scope.push((name.to_string(), held));
    }

    // What is found of a value to a place, and, when there is nothing, the end of what the `?` is in.
    fn tried(&mut self, e: &Expr, dst: u16) {
        let mut from = Vec::new();
        let gives = if missing(e) || self.maybe(e).is_some() {
            self.found(e, dst, &mut from);
            self.constant(Value::None)
        } else {
            let src = self.src(e);
            from.push(self.op(Op::BindSome { dst, src, to: 0 }));
            src
        };
        let spare = self.slot();
        self.leaves.push(Leave {
            from,
            gives,
            spare,
            walks: self.loops - self.exit.loops,
            gathers: self.gathers - self.exit.gathers,
            exit: self.exit,
        });
    }

    // The ways out of each `?`, at the end of the function.
    fn leave_all(&mut self) {
        for leave in std::mem::take(&mut self.leaves) {
            let Leave { from, mut gives, spare, walks, gathers, exit } = leave;
            self.patch_all(from);
            if walks > 0 || gathers > 0 {
                // What is read of a row is read before its loop is left.
                if matches!(gives, Src::Row(_) | Src::Field(_)) {
                    self.op(Op::Move { dst: spare, src: gives });
                    gives = Src::Take(spare);
                }
                self.op(Op::Leave { walks, gathers });
            }
            match exit.inside {
                Some((dst, end)) => {
                    self.op(Op::Move { dst, src: gives });
                    self.op(Op::Jump(self.ends[end]));
                }
                None if exit.pure => {
                    self.op(Op::Return(gives));
                }
                None => {
                    self.op(Op::Gave(gives));
                }
            }
        }
    }

    // What is found of a value, and what `or` gives when there is nothing, which is worked out only then.
    fn otherwise(&mut self, e: &Expr, or: &Expr, dst: u16) {
        let mut unless = Vec::new();
        self.found(e, dst, &mut unless);
        let to_end = self.op(Op::Jump(0));
        self.patch_all(unless);
        self.into(or, dst);
        self.patch(to_end);
    }

    // The value of an expression to a place of the frame. The place is written last, by the last operation on each way
    // through the expression, so what it held before may be read until then, as a fold reads what it carries.
    fn into(&mut self, e: &Expr, dst: u16) {
        let (before, names) = (self.next, self.scope.len());
        self.value(e, dst);
        self.next = before;
        self.scope.truncate(names);
    }

    #[allow(clippy::too_many_lines)]
    fn value(&mut self, e: &Expr, dst: u16) {
        if let Some(src) = self.fixed(e) {
            self.op(Op::Move { dst, src });
            return;
        }
        match &e.kind {
            ExprKind::Int(n) => self.fail(format!("{n} gives a number outside 64 bits")),
            // A number the checker did not read is one of a program it refused.
            ExprKind::Literal(literal) => self.fail(format!("{} is of no kind", literal.text)),
            ExprKind::Text(_) => self.fail("text is over the byte ceiling"),
            ExprKind::Money { cur, .. } => self.fail(format!("{cur} is not a currency")),
            ExprKind::Number(_) | ExprKind::Bool(_) | ExprKind::None => unreachable!("a constant"),
            ExprKind::Interp(parts) => {
                let mut pieces = Vec::new();
                for part in parts {
                    pieces.push(match part {
                        Part::Lit(text) => Piece::Lit(self.code.str(text.clone())),
                        Part::Expr(hole) => Piece::Hole(self.src(hole)),
                    });
                }
                self.code.interps.push(pieces);
                self.op(Op::Interp { dst, at: place(self.code.interps.len() - 1) });
            }
            ExprKind::Name(name) => {
                match self.named(name) {
                    // Read whole after all.
                    Some(Held::Maybe { there, value }) => {
                        let missing = self.op(Op::Unless { src: Src::Slot(there), to: 0 });
                        self.op(Op::Some { dst, src: Src::Slot(value) });
                        let to_end = self.op(Op::Jump(0));
                        self.patch(missing);
                        let none = self.constant(Value::None);
                        self.op(Op::Move { dst, src: none });
                        self.patch(to_end);
                        return;
                    }
                    Some(Held::Parts { first, n }) => {
                        let copy = self.next;
                        for at in first..first + n {
                            let dst = self.slot();
                            self.op(Op::Move { dst, src: Src::Slot(at) });
                        }
                        self.op(Op::Tuple { dst, first: copy, n });
                        return;
                    }
                    _ => {}
                }
                if self.local(name).is_some() {
                    let src = self.src(e);
                    // What is there already stays there.
                    if !matches!(src, Src::Slot(slot) | Src::Take(slot) if slot == dst) {
                        self.op(Op::Move { dst, src });
                    }
                } else {
                    let tag = tag_like(name);
                    let global = self.code.global(name);
                    self.op(Op::Name { dst, global, tag });
                }
            }
            ExprKind::Pending(name) => {
                let name = self.code.str(name.clone());
                self.op(Op::Pending { dst, name });
            }
            ExprKind::Refusal(name) => {
                let name = self.code.global(&format!("refusal:{name}"));
                self.op(Op::Refusal { dst, name });
            }
            ExprKind::Offline => {
                self.op(Op::Offline { dst });
            }
            ExprKind::Phrase { set, key, args } => self.phrase(set, key, args, dst),
            ExprKind::Forgotten(who) => {
                let who = self.src(who);
                self.op(Op::Forgotten { dst, who });
            }
            ExprKind::Related { who, row, relation, roles, rows, by } => {
                let (Some(rows), Some(by)) = (rows, by) else {
                    self.fail(format!("relation {relation} is not settled"));
                    return;
                };
                let (first, _) = self.all([&**rows, &**who, &**row]);
                self.code.relations.push(RelationCode { by: by.clone(), roles: roles.clone() });
                self.op(Op::Related { dst, at: place(self.code.relations.len() - 1), first });
            }
            ExprKind::Some(inner) => {
                let src = self.src(inner);
                self.op(Op::Some { dst, src });
            }
            ExprKind::Ok(inner) => {
                let src = self.src(inner);
                self.op(Op::Ok { dst, src });
            }
            ExprKind::Err(inner) => {
                let src = self.src(inner);
                self.op(Op::Err { dst, src });
            }
            ExprKind::Try(inner) => self.tried(inner, dst),
            ExprKind::Match(it) => {
                if let Some(held) = &it.held {
                    self.matched(&it.of, held, &it.body);
                }
                self.into(&it.body, dst);
            }
            // Only what a `forget` cleared is of none of the shapes of its kind.
            ExprKind::Unmatched => {
                let src = self.constant(Value::Forgotten);
                self.op(Op::Move { dst, src });
            }
            ExprKind::Is { pattern: Pattern::Held(_), .. } => {
                let mut unless = Vec::new();
                self.when(e, &mut unless);
                self.truth(dst, unless);
            }
            ExprKind::Is { a, pattern } => {
                let src = self.src(a);
                let shape = self.shape(pattern);
                self.op(Op::Is { dst, src, shape });
            }
            ExprKind::If { cond, then, els } => {
                let (before, names) = (self.next, self.scope.len());
                let mut unless = Vec::new();
                self.when(cond, &mut unless);
                // What the condition found is there for this side alone, which may take it.
                for at in names..self.scope.len() {
                    if let Held::At(Src::Slot(_)) = self.scope[at].1 {
                        self.last.find(then, &self.scope[at].0, false);
                    }
                }
                self.into(then, dst);
                self.scope.truncate(names);
                self.next = before;
                let to_end = self.op(Op::Jump(0));
                self.patch_all(unless);
                self.into(els, dst);
                self.patch(to_end);
            }
            ExprKind::Declassify { expr: inner, rows } => {
                let text = self.code.str("declassify is only available inside an effect");
                self.op(Op::Server(text));
                self.released.insert(inner.id);
                let src = self.src(inner);
                let site = self.site(inner);
                let rows = u32::try_from(rows.unwrap_or(crate::bounds::DECLASSIFY_ROWS)).unwrap_or(u32::MAX);
                self.op(Op::Declassify { dst, src, site, rows });
            }
            ExprKind::Fold { list, init, acc, item, body } => self.fold(list, init, acc, item, body, dst),
            ExprKind::Map { list, item, body, agg, init, by, where_ } => {
                self.map(e, list, item, body, *agg, init.as_deref(), by.as_deref(), where_.as_deref(), dst);
            }
            ExprKind::Unop { op, a } => {
                let src = self.src(a);
                self.op(match op {
                    Unop::Not => Op::Truth { dst, src, not: true },
                    Unop::Neg => Op::One { dst, op: OneOp::Neg, src },
                    Unop::Bits => Op::One { dst, op: OneOp::Not, src },
                });
            }
            ExprKind::Binop { op, a, b } => {
                if op == "and" || op == "or" {
                    let mut unless = Vec::new();
                    self.when(e, &mut unless);
                    self.truth(dst, unless);
                    return;
                }
                // `rows + [row]`: each value put after the list, which makes no list of them first.
                if let ("+", ExprKind::List(items)) = (op.as_str(), &b.kind)
                    && (1..=FEW).contains(&items.len())
                {
                    let mut list = self.src(a);
                    let values: Vec<Src> = items.iter().map(|item| self.src(item)).collect();
                    for item in values {
                        self.op(Op::Append { dst, list, item });
                        list = Src::Take(dst);
                    }
                    return;
                }
                let (a, b) = (self.src(a), self.src(b));
                if let Some(op) = Bin::of(op) {
                    self.op(Op::Bin { dst, op, a, b });
                } else {
                    self.fail(format!("cannot {op} these"));
                }
            }
            // The field of what may be missing: an Option of it.
            ExprKind::Field { maybe: true, .. } => {
                let mut unless = Vec::new();
                let held = self.slot();
                self.found(e, held, &mut unless);
                self.op(Op::Some { dst, src: Src::Take(held) });
                let to_end = self.op(Op::Jump(0));
                self.patch_all(unless);
                let none = self.constant(Value::None);
                self.op(Op::Move { dst, src: none });
                self.patch(to_end);
            }
            ExprKind::Field { a, name, blank, .. } => {
                if let Some(at) = tuple_place(name) {
                    if matches!(&a.kind, ExprKind::Name(held) if matches!(self.named(held), Some(Held::Parts { .. }))) {
                        let src = self.src(e);
                        self.op(Op::Move { dst, src });
                        return;
                    }
                    let src = self.src(a);
                    self.op(Op::Place { dst, src, at });
                    return;
                }
                let src = self.src(a);
                self.read_field(src, name, blank.as_deref(), dst);
            }
            ExprKind::Index { a, i } => {
                let (held, key) = (self.src(a), self.src(i));
                self.op(Op::Index { dst, held, key });
            }
            ExprKind::List(items) => self.parts(items.chunks(PART), dst, |builder, items, dst| {
                let (first, n) = builder.all(items);
                builder.op(Op::List { dst, first, n });
            }),
            ExprKind::Tuple(items) => {
                let (first, n) = self.all(items);
                self.op(Op::Tuple { dst, first, n });
            }
            ExprKind::Entries(entries) => self.parts(entries.chunks(PART), dst, |builder, entries, dst| {
                let (first, n) = builder.all(entries.iter().flat_map(|(key, value)| [key, value]));
                builder.op(Op::Entries { dst, first, n });
            }),
            ExprKind::Currency { a, cur } => {
                let src = self.src(a);
                if let Some(currency) = Currency::of(cur) {
                    self.op(Op::Currency { dst, src, currency });
                } else {
                    self.fail(format!("{cur} is not a currency"));
                }
            }
            ExprKind::Record { name, fields } => {
                let (first, given) = self.all(fields.iter().map(|field| &field.value));
                let mut order: Vec<(Arc<str>, usize)> = Vec::new();
                for (given, field) in fields.iter().enumerate() {
                    // A field written twice holds what it was given last.
                    let field = self.code.shared(field.name.clone());
                    match order.iter_mut().find(|(known, _)| *known == field) {
                        Some(held) => held.1 = given,
                        None => order.push((field, given)),
                    }
                }
                order.sort_by(|a, b| crate::text::order(&a.0, &b.0));
                let name = self.code.shared(name.clone());
                self.code.records.push(RecordCode { name, fields: order, given });
                self.op(Op::Record { dst, at: place(self.code.records.len() - 1), first });
            }
            ExprKind::Call { name, args, .. } => self.call(name, args, dst),
            ExprKind::Preview { name, args } => {
                if !self.pure(name, args, dst) {
                    self.fail(format!("unknown pure {name}"));
                }
            }
            ExprKind::Method { recv, name, args, kind, purpose, .. } => {
                self.method(recv, name, args, kind.as_deref(), purpose.is_some(), dst);
            }
        }
    }

    // A list or a map a program writes, made a part at a time and put together, so a long one takes few places of the
    // frame.
    fn parts<'e, T: 'e>(
        &mut self,
        parts: impl Iterator<Item = &'e [T]>,
        dst: u16,
        mut make: impl FnMut(&mut Self, &'e [T], u16),
    ) {
        let whole = self.slot();
        let mut any = false;
        for part in parts {
            let before = self.next;
            if any {
                let more = self.slot();
                make(self, part, more);
                self.op(Op::Bin { dst: whole, op: Bin::Add, a: Src::Take(whole), b: Src::Take(more) });
            } else {
                make(self, part, whole);
            }
            any = true;
            self.next = before;
        }
        if !any {
            make(self, &[], whole);
        }
        self.op(Op::Move { dst, src: Src::Take(whole) });
    }

    fn phrase(&mut self, set: &str, key: &str, args: &[Expr], dst: u16) {
        let key = self.code.global(&format!("t:{set}:{key}"));
        let at = place(self.code.phrases.len());
        let arg = self.slot();
        self.code.phrases.push(PhraseCode { key, args: Vec::new(), arg, after: 0 });
        self.op(Op::Phrase { dst, at });
        // Each argument is worked out where its text puts it, and the code goes on past them.
        let mut starts = Vec::new();
        for value in args {
            starts.push(self.ops.len());
            self.into(value, arg);
            self.op(Op::End);
        }
        let after = self.here();
        let phrase = &mut self.code.phrases[at as usize];
        phrase.args = starts;
        phrase.after = after;
    }

    // A loop over the list whose walk was begun: `each` for each row, `where_` holds of, with the row named.
    fn each(&mut self, item: &str, where_: Option<&Expr>, body: impl FnOnce(&mut Self)) {
        let (before, names) = (self.next, self.scope.len());
        self.scope.push((item.to_string(), Held::At(Src::Row(self.loops))));
        self.loops += 1;
        // The walk goes on to its next row at the end of the loop, so a row costs no step of the machine to go back.
        let first = self.op(Op::Jump(0));
        let top = self.here();
        let mut unless = Vec::new();
        if let Some(where_) = where_ {
            self.when(where_, &mut unless);
            // A name a `where` finds is the `where`'s own.
            self.scope.truncate(names + 1);
        }
        body(self);
        self.patch_all(unless);
        self.patch(first);
        self.op(Op::Next(top));
        self.loops -= 1;
        self.scope.truncate(names);
        self.next = before;
    }

    fn fold(&mut self, list: &Expr, init: &Expr, acc: &str, item: &str, body: &Expr, dst: u16) {
        self.walk(list, "fold");
        // The walk begun is of a loop its start is not in, though it is around it.
        self.loops += 1;
        let carried = self.slot();
        self.into(init, carried);
        self.loops -= 1;
        self.last.find(body, acc, false);
        self.scope.push((acc.to_string(), Held::At(Src::Slot(carried))));
        self.each(item, None, |builder| builder.into(body, carried));
        self.scope.pop();
        self.op(Op::Move { dst, src: Src::Take(carried) });
    }

    #[allow(clippy::too_many_arguments)]
    fn map(
        &mut self,
        e: &Expr,
        list: &Expr,
        item: &str,
        body: &Expr,
        agg: Option<Aggregate>,
        init: Option<&Expr>,
        by: Option<&str>,
        where_: Option<&Expr>,
        dst: u16,
    ) {
        // A count, or a sum from a start the program writes, that no `declassify` releases keeps no rows: it is worked
        // out as the rows go by, in their order, with the start first as the first build adds it.
        let start = match init {
            None => Some(self.constant(Value::Int(0))),
            Some(init) => self.fixed(init),
        };
        let streamed = match agg {
            _ if self.released.contains(&e.id) => None,
            Some(Aggregate::Count) => Some((self.constant(Value::Int(0)), false)),
            Some(Aggregate::Sum) => start.map(|start| (start, true)),
            _ => None,
        };
        if let Some((start, sum)) = streamed {
            self.streamed(list, item, body, where_, start, sum, dst);
            return;
        }
        if agg.is_none()
            && where_.is_none()
            && let Some(name) = row_field(item, body)
        {
            let list = self.src(list);
            let text = self.code.str("map expects a list");
            self.op(Op::ListOf { src: list, text });
            let field = self.field(Src::Row(0), name);
            self.op(Op::FieldsOf { dst, list, field });
            return;
        }
        self.walk(list, "map");
        self.op(Op::Gather);
        self.gathers += 1;
        self.each(item, where_, |builder| {
            let value = builder.src(body);
            // A map of values keeps no rows: only `first` and `last`, and an aggregate a `declassify` reads, need them.
            builder.op(if agg.is_none() { Op::KeepValue(value) } else { Op::Keep(value) });
        });
        let totalled = |builder: &mut Self, mean: bool| {
            let collection = name_of(list);
            let site = Site { id: e.id, span: e.span.clone() };
            builder.code.totals.push(Totalled { site, collection, shown: show_expr(e), mean });
            builder.op(Op::Totalled(place(builder.code.totals.len() - 1)));
        };
        match agg {
            None => {
                self.op(Op::Gathered { dst });
            }
            Some(agg @ (Aggregate::First | Aggregate::Last)) => {
                let by = by.map_or(NO_FIELD, |by| self.code.str(by.to_string()));
                self.op(Op::Choose { dst, last: agg == Aggregate::Last, by });
            }
            Some(Aggregate::Count) => {
                totalled(self, false);
                self.op(Op::Count { dst });
            }
            Some(Aggregate::Mean) => {
                totalled(self, true);
                self.op(Op::Mean { dst });
            }
            Some(Aggregate::Sum) => {
                totalled(self, false);
                let start = match init {
                    Some(init) => self.src(init),
                    None => self.constant(Value::Int(0)),
                };
                self.op(Op::Sum { dst, start });
            }
        }
        self.gathers -= 1;
    }

    // A count or a sum worked out as the rows go by: the total kept in a place of the frame, from its start.
    #[allow(clippy::too_many_arguments)]
    fn streamed(
        &mut self,
        list: &Expr,
        item: &str,
        body: &Expr,
        where_: Option<&Expr>,
        start: Src,
        sum: bool,
        dst: u16,
    ) {
        if where_.is_none()
            && let Some(name) = row_field(item, body)
            && let Src::Const(start) = start
        {
            let list = self.src(list);
            let text = self.code.str("map expects a list");
            self.op(Op::ListOf { src: list, text });
            let field = self.field(Src::Row(0), name);
            self.op(Op::FieldTotal { dst, list, start, field, sum });
            return;
        }
        self.walk(list, "map");
        let total = self.slot();
        self.op(Op::Move { dst: total, src: start });
        self.each(item, where_, |builder| {
            let src = builder.src(body);
            builder.op(if sum { Op::AddTo { total, src } } else { Op::Tally { total, src } });
        });
        self.op(Op::Move { dst, src: Src::Take(total) });
    }

    fn call(&mut self, name: &str, args: &[Expr], dst: u16) {
        // A message is the program's to say, and is asked first.
        let mut to_end = None;
        if self.code.messages.contains(name) {
            let before = self.next;
            let text = self.code.str(name.to_string());
            let check = self.op(Op::IfMessage { name: text, other: 0 });
            let (first, n) = self.all(args);
            self.op(Op::Message { dst, name: text, first, n });
            to_end = Some(self.op(Op::Jump(0)));
            self.patch(check);
            self.next = before;
        }
        match (name, args) {
            ("min" | "max", [a, b]) => {
                let (a, b) = (self.src(a), self.src(b));
                self.op(Op::Least { dst, a, b, min: name == "min" });
            }
            ("append", [list, item]) => {
                let list = self.src(list);
                let text = self.code.str("append expects a list");
                self.op(Op::ListOf { src: list, text });
                let item = self.src(item);
                self.op(Op::Append { dst, list, item });
            }
            _ => {
                if !self.pure(name, args, dst) {
                    self.fail(format!("{name} is not a value expression"));
                }
            }
        }
        if let Some(to_end) = to_end {
            self.patch(to_end);
        }
    }

    // What a pure gives of what it is given, to a place: a small one written here, and any other called. Whether there is
    // a pure of the name.
    fn pure(&mut self, name: &str, args: &[Expr], dst: u16) -> bool {
        let Some(func) = self.code.pure(name) else { return false };
        let small = self.code.small(func).filter(|small| {
            small.params.len() == args.len()
                && self.inside < INSIDE
                && self.ops.len() < LONG
                && self.next < u16::MAX / 2
        });
        let Some(small) = small else {
            let (first, n) = self.all(args);
            self.op(Op::Call { dst, func: place(func), first, n });
            return true;
        };
        // Each parameter names what it is given, worked out once: a constant and a row where they are kept, and anything
        // else in a place of its own, which the last read of it may take.
        let mut given = Vec::with_capacity(args.len());
        for (param, arg) in small.params.iter().zip(args) {
            let held = self.fixed(arg).or_else(|| match (&arg.kind, read_in_place(arg)) {
                (ExprKind::Name(name), Some(_)) => self.local(name).filter(|src| matches!(src, Src::Row(_))),
                _ => None,
            });
            let src = held.unwrap_or_else(|| {
                let slot = self.slot();
                self.into(arg, slot);
                Src::Slot(slot)
            });
            given.push((param.clone(), Held::At(src)));
        }
        for param in &small.params {
            self.last.find(&small.body, param, false);
        }
        let (own, names) = (self.own, self.scope.len());
        self.scope.extend(given);
        self.own = names;
        self.inside += 1;
        let end = self.ends.len();
        self.ends.push(0);
        let exit = Exit { inside: Some((dst, end)), pure: true, loops: self.loops, gathers: self.gathers };
        let around = std::mem::replace(&mut self.exit, exit);
        self.into(&small.body, dst);
        self.exit = around;
        self.ends[end] = self.here();
        self.inside -= 1;
        self.own = own;
        self.scope.truncate(names);
        true
    }

    fn few(n: u16) -> u8 {
        u8::try_from(n).expect("a method has few arguments")
    }

    #[allow(clippy::too_many_lines)]
    fn method(&mut self, recv: &Expr, name: &str, args: &[Expr], kind: Option<&SType>, personal: bool, dst: u16) {
        let unknown = format!("{name} is not a value expression");
        let recv_name = match &recv.kind {
            ExprKind::Name(n) => Some(n.as_str()),
            _ => None,
        };
        if name == "query" || name == "one" {
            let Some(Expr { kind: ExprKind::Text(sql), .. }) = args.first() else {
                self.fail("a query is a literal and its parameters stay separate");
                return;
            };
            let Some(kind) = kind else {
                self.fail("a query names the kind of its rows");
                return;
            };
            let (first, n) = self.all(std::iter::once(recv).chain(&args[1..]));
            let sql = self.code.str(sql.clone());
            let read = Read { kind: kind.name.clone(), one: name == "one", personal };
            self.code.queries.push(QueryCode { sql, read });
            self.op(Op::Query { dst, at: place(self.code.queries.len() - 1), first, n: n - 1 });
            return;
        }
        if matches!(name, "ask" | "get" | "post") && recv_name.is_some() {
            let system = self.slot();
            self.into(recv, system);
            let text = self.code.str(unknown);
            self.op(Op::SecretOr { src: Src::Slot(system), text });
            let text = self.code.str(format!("{name} is only available on the server"));
            self.op(Op::Server(text));
            let (_, n) = self.all(args);
            let method = self.code.str(name.to_string());
            self.code.outside.push(OutsideCode { method, kind: kind.cloned(), personal });
            self.op(Op::Outside { dst, at: place(self.code.outside.len() - 1), first: system, n });
            return;
        }
        // A kind of number asked of one value, unless a name of the body is called as the kind is.
        let of_kind = recv_name.filter(|name| self.named(name).is_none());
        if let [value] = args
            && let Some(kind) = of_kind.and_then(Number::of)
            && let Some(asks) = Asks::of(name)
        {
            let src = self.src(value);
            self.op(Op::OfKind { dst, kind, asks, src });
            return;
        }
        if let Some(make) = of_kind.and_then(|kind| Make::of(kind, name)) {
            let (first, n) = self.all(args);
            let name = self.code.str(unknown);
            self.op(Op::Make { dst, make, first, n: Self::few(n), name });
            return;
        }
        match (name, args, recv_name) {
            ("default", [or], _) => self.otherwise(recv, or, dst),
            ("or_err", [mistake], _) => {
                let held = self.slot();
                let mut unless = Vec::new();
                self.found(recv, held, &mut unless);
                self.op(Op::Ok { dst, src: Src::Take(held) });
                let to_end = self.op(Op::Jump(0));
                self.patch_all(unless);
                let src = self.src(mistake);
                self.op(Op::Err { dst, src });
                self.patch(to_end);
            }
            ("verify", [text], _) => {
                let (secret, text) = (self.src(recv), self.src(text));
                self.op(Op::Verify { dst, secret, text });
            }
            ("new", [], Some("Id")) => {
                self.op(Op::IdNew { dst });
            }
            ("parse", [text], Some("Id")) => {
                let src = self.src(text);
                self.op(Op::IdParse { dst, src });
            }
            ("short", [], _) => {
                let src = self.src(recv);
                self.op(Op::Short { dst, src });
            }
            _ => {
                if let Some(lib) = Lib::of(name) {
                    let recv = self.src(recv);
                    let (first, n) = self.all(args);
                    let name = self.code.str(unknown);
                    self.op(Op::Library { dst, recv, lib, first, n: Self::few(n), name });
                } else if name == "contains" && args.len() == 1 {
                    let (whole, part) = (self.src(recv), self.src(&args[0]));
                    self.op(Op::Contains { dst, whole, part });
                } else if name == "of" && args.len() == 1 {
                    let (names, name) = (self.src(recv), self.src(&args[0]));
                    self.op(Op::Of { dst, names, name });
                } else {
                    self.fail(unknown);
                }
            }
        }
    }
}

// Whether a condition names what it finds, for the block it guards.
fn binding(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Is { pattern, .. } => pattern.named().is_some_and(|name| !name.is_empty()),
        ExprKind::Binop { op, .. } => op == "and",
        _ => false,
    }
}
