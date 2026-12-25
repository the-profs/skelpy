//! The compiler of an expression to the operations of a function (`code`).

use super::code::{
    Code, CopyCode, Func, HeldCode, NO_FIELD, Op, OutsideCode, PhraseCode, Piece, QueryCode, RecordCode, RelationCode,
    Shape, Src, place,
};
use super::data::Make;
use super::library::{Asks, Bin, Lib};
use super::{Read, Site, Stop, Totalled};
use super::{cost, direct, live};
use crate::bounds::TEXT_BYTES_MOST;
use crate::check::walk::{children, free_names, inner_blocks, stmt_exprs, walk_own};
use crate::syntax::ast::{
    Aggregate, Base, Expr, ExprKind, FieldValue, Lambda, Part, Pattern, SType, Stmt, StmtKind, Unop, copied_from,
};
use crate::syntax::show::{show_expr, show_written};
use crate::text::own_name;
use crate::value::func;
use crate::value::number::{Number, OneOp};
use crate::value::{Currency, Value};
use std::collections::{BTreeSet, HashSet};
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
    // How many pures are being written inside one another, those around the function too: a pure that calls itself in a
    // function it makes would be written in it without end.
    inside: usize,
    // The first place of the frame that holds nothing now, and how many places the frame has.
    next: u16,
    slots: u16,
    // How many walks are around what is compiled.
    loops: u16,
    // The loops of lines around what is compiled, the innermost last.
    turns: Vec<Turn>,
    // The expressions a `declassify` releases, whose aggregates keep the rows they read.
    released: HashSet<u32>,
    // How many maps are being gathered around what is compiled.
    gathers: u16,
    // Where a `?` of what is compiled goes when it finds nothing.
    exit: Exit,
    // The ends of the pures written here, each once it is known, and the operations that go on there, each with its end.
    ends: Vec<u32>,
    outs: Vec<(usize, usize)>,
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

// A loop of lines: how many walks and maps are around its body, and around itself, and the operations of a `break` and of
// a `continue`, which go on where they end once it is known.
struct Turn {
    inside: (u16, u16),
    outside: (u16, u16),
    breaks: Vec<usize>,
    nexts: Vec<usize>,
}

// What a loop goes over: the list whose walk was begun, or the numbers from the one in a place to the one before another,
// which make no list.
#[derive(Clone, Copy)]
enum Over {
    Walk,
    Numbers { at: u16, to: Src },
}

// What is asked of each row of a list: a function written there, which is a part of the loop, or one in a place.
enum Test<'e> {
    Here(&'e Lambda),
    Held(u16),
}

// What a `?` or a `return` ends: a pure written here, whose value goes to `dst` and whose code goes on at its end, or
// the function; and how many loops and maps are around that.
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

/// How many places of its frame an expression takes at one time, at most: those of what is written where it is called
/// aside, which are few.
pub(crate) fn places(e: &Expr) -> usize {
    let inner = || children(e).into_iter().map(places).max().unwrap_or(0);
    match &e.kind {
        // What a condition names is there for what it guards.
        ExprKind::If { cond, then, els } => (places(cond) + places(then)).max(places(els)),
        ExprKind::Binop { op, a, b } if op == "and" => places(a) + places(b),
        ExprKind::Match(one) => 2 + places(&one.of) + places(&one.body),
        ExprKind::Block(lines) => places_of(lines),
        ExprKind::Lambda(it) => it.params.len() + places(&it.body),
        ExprKind::List(items) => 2 + items.len().min(PART) + inner(),
        ExprKind::Entries(entries) => 2 + 2 * entries.len().min(PART) + inner(),
        // Each value a tag holds has a place, one that is given no name too.
        ExprKind::Is { pattern: Pattern::Tag(_, names), .. } => 5 + names.len() + inner(),
        _ => 4 + children(e).len() + inner(),
    }
}

/// How many places lines take at one time, at most, with the names they make.
pub(crate) fn places_of(lines: &[Stmt]) -> usize {
    let (mut named, mut most) = (0, 2);
    for line in lines {
        named += match &line.kind {
            // What may be missing is named with whether it is there.
            StmtKind::Let { expr, .. } => 1 + usize::from(missing(expr)),
            StmtKind::Var { .. } => 1,
            _ => 0,
        };
        let exprs: usize = stmt_exprs(line).into_iter().map(places).sum();
        let blocks = inner_blocks(line).into_iter().map(|lines| places_of(lines)).max().unwrap_or(0);
        most = most.max(named + 2 + exprs + blocks);
    }
    most
}

// The place of a tuple a field names, `1` of `pair.1`; none for the field of a record, whose name starts with no digit.
fn tuple_place(name: &str) -> Option<u32> {
    name.parse().ok()
}

// The name an operation reads this operand of where it is kept, as it runs, and not from a place of its own: a name, or a
// field of one.
fn read_in_place(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Name(name) => Some(name),
        ExprKind::Field { a, name, blank: None, base: Base::There, .. } if tuple_place(name).is_none() => match &a.kind
        {
            ExprKind::Name(held) => Some(held),
            _ => None,
        },
        _ => None,
    }
}

// Whether something in the body of a function ends it before its end, or has lines that may.
fn ends_early(body: &Expr) -> bool {
    let mut found = false;
    walk_own(body, &mut |e| found |= matches!(e.kind, ExprKind::Block(_) | ExprKind::Try(_)));
    found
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
    let last = own_name(name);
    last.starts_with(|c: char| c.is_ascii_uppercase()) && last.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

// Whether an expression reads what may be missing, of which `found` makes no `Option`.
fn missing(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::Index { .. } | ExprKind::Field { base: Base::Maybe, .. })
}

// Whether an operator says whether, and nothing else.
fn compares(op: Bin) -> bool {
    matches!(op, Bin::Eq | Bin::Ne | Bin::Lt | Bin::Gt | Bin::Le | Bin::Ge)
}

impl Builder<'_> {
    /// The function of an expression, given the names of its parameters, and those that are constants of the code; one
    /// written inside pures that are themselves written where they are called is `inside` as many.
    pub(super) fn compile(
        code: &mut Code,
        params: &[&str],
        known: Vec<(String, Src)>,
        expr: &Expr,
        whole: Whole,
        inside: usize,
    ) -> Func {
        let mut builder = Builder {
            code,
            ops: Vec::new(),
            scope: known.into_iter().map(|(name, src)| (name, Held::At(src))).collect(),
            own: 0,
            inside,
            next: 0,
            slots: 0,
            loops: 0,
            turns: Vec::new(),
            released: HashSet::new(),
            gathers: 0,
            exit: Exit { inside: None, pure: whole == Whole::Pure, loops: 0, gathers: 0 },
            ends: Vec::new(),
            outs: Vec::new(),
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
            let value = builder.src(expr);
            builder.op(Op::Return(value));
        }
        builder.leave_all();
        let Builder { mut ops, slots, .. } = builder;
        let read: Vec<u16> = binds.iter().map(|(_, slot)| *slot).collect();
        live::settle(code, &mut ops, slots, &read);
        let enters = cost::settle(code, &mut ops);
        direct::settle(code, &mut ops);
        Func { ops, params: params.len(), slots: usize::from(slots), enters, binds }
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
            | Op::BindHeld { to, .. }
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
        self.next = slot.checked_add(1).expect("the checker held it to fewer (`bounds::HELD_AT_ONCE`)");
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

    fn field(&mut self, name: &str) -> u32 {
        let name = self.code.str(name);
        self.code.fields.push(name);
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
            ExprKind::Text(text) if text.len() <= TEXT_BYTES_MOST => Value::text(text.as_str()),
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
            match (&e.kind, held) {
                (ExprKind::Field { name, .. }, Src::Slot(slot)) => return Src::Of(slot, self.field(name)),
                (ExprKind::Field { name, .. }, Src::Row(depth)) => return Src::OfRow(depth, self.field(name)),
                (ExprKind::Field { .. }, _) => {}
                _ => return held,
            }
        }
        // A part of a tuple that is in a place of its own.
        if let ExprKind::Field { a, name, base: Base::There, .. } = &e.kind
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
            ExprKind::Bool(true) => {}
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
            // Every value is of the shape of a name, which names it: where it was worked out to, or a copy of what a name
            // holds, which a line may change after. What the conditions after this one read by its own name is there.
            ExprKind::Is { a, pattern: pattern @ (Pattern::Held(_) | Pattern::Shape(_)) } => {
                let Some(name) = pattern.named().next() else { return };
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
            ExprKind::Is { a, pattern: pattern @ Pattern::Tag(..) } if missing(a) || self.maybe(a).is_some() => {
                let held = self.slot();
                self.found(a, held, unless);
                self.next = held;
                self.tagged(Src::Slot(held), pattern, unless);
            }
            ExprKind::Is { a, pattern: pattern @ Pattern::Tag(..) } => {
                let before = self.next;
                let src = self.src(a);
                self.next = before;
                self.tagged(src, pattern, unless);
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

    // On when a value is of a tag, whose values the names of the pattern are given.
    fn tagged(&mut self, src: Src, pattern: &Pattern, unless: &mut Vec<usize>) {
        let Pattern::Tag(tag, names) = pattern else { unreachable!("a tag") };
        if pattern.named().next().is_none() {
            let shape = self.shape(pattern);
            unless.push(self.op(Op::UnlessIs { src, shape, to: 0 }));
            return;
        }
        let (first, n) = (self.next, u16::try_from(names.len()).expect("as many as a tag holds"));
        for name in names {
            let slot = self.slot();
            if !name.is_empty() {
                self.scope.push((name.clone(), Held::At(Src::Slot(slot))));
            }
        }
        let tag = self.code.str(tag.clone());
        self.code.helds.push(HeldCode { tag, n });
        unless.push(self.op(Op::BindHeld { src, at: place(self.code.helds.len() - 1), first, to: 0 }));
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
            ExprKind::Field { a, name, blank, base: Base::Maybe, .. } => {
                self.found_field(a, name, blank.as_deref(), dst, unless);
            }
            _ => {
                let src = self.src(e);
                unless.push(self.op(Op::BindSome { dst, src, to: 0 }));
            }
        }
        self.next = before;
    }

    // A field of what may be missing to a place, when it is there; it goes on elsewhere, as `found` does, when not.
    fn found_field(&mut self, of: &Expr, name: &str, blank: Option<&Expr>, dst: u16, unless: &mut Vec<usize>) {
        let row = self.slot();
        self.found(of, row, unless);
        if let Some(at) = tuple_place(name) {
            self.op(Op::Place { dst, src: Src::Slot(row), at });
        } else {
            self.read_field(Src::Slot(row), name, blank, dst);
        }
    }

    // A field of a value to a place, and what it reads as when it is forgotten.
    fn read_field(&mut self, src: Src, name: &str, blank: Option<&Expr>, dst: u16) {
        let field = self.field(name);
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
            Pattern::Tag(name, _) => Shape::Tag(self.code.str(name.clone())),
            Pattern::Ok(_) => Shape::Ok,
            Pattern::Err(_) => Shape::Err,
            Pattern::Held(_) | Pattern::Shape(_) => unreachable!("every value is of the shape of a name"),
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
    fn matched(&mut self, of: &Expr, name: &str) {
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
                Held::At(Src::Slot(slot))
            }
        };
        self.scope.push((name.to_string(), held));
    }

    // The lines of a block, whose last gives a value to a place, when they give one.
    fn lines(&mut self, lines: &[Stmt], gives: Option<u16>) {
        let (before, names) = (self.next, self.scope.len());
        for (n, line) in lines.iter().enumerate() {
            self.line(line, gives.filter(|_| n + 1 == lines.len()));
        }
        self.next = before;
        self.scope.truncate(names);
    }

    fn line(&mut self, line: &Stmt, gives: Option<u16>) {
        match &line.kind {
            // A tuple named by a line is most often read whole, and what may be missing is most often asked for.
            StmtKind::Let { name, expr, .. } => match self.fixed(expr) {
                Some(known) => self.scope.push((name.clone(), Held::At(known))),
                None if missing(expr) => self.matched(expr, name),
                None => self.named_place(name, expr),
            },
            StmtKind::Var { name, expr, .. } => self.named_place(name, expr),
            StmtKind::Assign { name, expr } => {
                let Some(Src::Slot(slot)) = self.local(name) else { unreachable!("a var is in a place") };
                self.into(expr, slot);
            }
            StmtKind::Result(expr) => {
                let dst = gives.expect("lines that give a value end with it");
                self.into(expr, dst);
            }
            StmtKind::Return(expr) => self.gives(expr),
            StmtKind::Break | StmtKind::Continue => {
                let ends = matches!(line.kind, StmtKind::Break);
                let turn = self.turns.last().expect("a loop of these lines");
                let (walks, gathers) = if ends { turn.outside } else { turn.inside };
                self.leave(self.loops - walks, self.gathers - gathers);
                let to = self.op(Op::Jump(0));
                let turn = self.turns.last_mut().expect("a loop of these lines");
                if ends { turn.breaks.push(to) } else { turn.nexts.push(to) }
            }
            StmtKind::If { cond, then, els } => {
                let (before, names) = (self.next, self.scope.len());
                let mut unless = Vec::new();
                self.when(cond, &mut unless);
                self.lines(then, gives);
                self.scope.truncate(names);
                self.next = before;
                if els.is_empty() {
                    self.patch_all(unless);
                    return;
                }
                let leaves = matches!(
                    then.last().map(|line| &line.kind),
                    Some(StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue)
                );
                let to_end = (!leaves).then(|| self.op(Op::Jump(0)));
                self.patch_all(unless);
                self.lines(els, gives);
                if let Some(at) = to_end {
                    self.patch(at);
                }
            }
            StmtKind::Each { item, list, body, .. } => {
                let before = self.next;
                let outside = (self.loops, self.gathers);
                let over = self.over(list, "for");
                let breaks = self.each(item, over, None, |builder| {
                    let inside = (builder.loops, builder.gathers);
                    builder.turns.push(Turn { inside, outside, breaks: Vec::new(), nexts: Vec::new() });
                    builder.lines(body, None);
                    let turn = builder.turns.pop().expect("the loop begun");
                    builder.patch_all(turn.nexts);
                    turn.breaks
                });
                self.patch_all(breaks);
                self.next = before;
            }
            StmtKind::While { cond, body } => {
                let (before, names) = (self.next, self.scope.len());
                let around = (self.loops, self.gathers);
                let top = self.here();
                let mut unless = Vec::new();
                self.when(cond, &mut unless);
                self.turns.push(Turn { inside: around, outside: around, breaks: Vec::new(), nexts: Vec::new() });
                self.lines(body, None);
                let turn = self.turns.pop().expect("the loop begun");
                self.patch_all(turn.nexts);
                self.op(Op::Loop { top, steps: 0 });
                self.patch_all(unless);
                self.patch_all(turn.breaks);
                self.scope.truncate(names);
                self.next = before;
            }
            // Only what a `forget` cleared is of none of the shapes of its kind.
            StmtKind::Unmatched => {
                if let Some(dst) = gives {
                    let src = self.constant(Value::Forgotten);
                    self.op(Op::Move { dst, src });
                }
            }
            StmtKind::Cases { .. } => {}
            other => unreachable!("{other:?} is no line of a value"),
        }
    }

    // A value in a place of its own, by a name, until the lines it is one of end.
    fn named_place(&mut self, name: &str, value: &Expr) {
        let slot = self.slot();
        self.into(value, slot);
        self.scope.push((name.to_string(), Held::At(Src::Slot(slot))));
    }

    // So many walks and maps left before their end.
    fn leave(&mut self, walks: u16, gathers: u16) {
        if walks > 0 || gathers > 0 {
            self.op(Op::Leave { walks, gathers });
        }
    }

    // The value a `return` ends a pure or a function with.
    fn gives(&mut self, e: &Expr) {
        let before = self.next;
        let Exit { inside, loops, gathers, .. } = self.exit;
        let (walks, gathers) = (self.loops - loops, self.gathers - gathers);
        let mut src = match inside {
            Some((dst, _)) if walks == 0 && gathers == 0 => {
                self.into(e, dst);
                Src::Slot(dst)
            }
            _ => self.src(e),
        };
        // What is read of a row is read before its loop is left.
        if (walks > 0 || gathers > 0) && matches!(src, Src::Row(_) | Src::OfRow(..)) {
            let held = self.slot();
            self.op(Op::Move { dst: held, src });
            src = Src::Take(held);
        }
        self.leave(walks, gathers);
        if let Some((dst, end)) = inside {
            if src != Src::Slot(dst) {
                self.op(Op::Move { dst, src });
            }
            let to = self.op(Op::Jump(0));
            self.outs.push((to, end));
        } else {
            self.op(Op::Return(src));
        }
        self.next = before;
    }

    // A function: its code apart, with what it holds of the names here, each a value it is given after its arguments; a
    // constant is one there too. One that holds nothing is made once.
    fn function(&mut self, it: &Lambda, dst: u16) {
        let mut names: Vec<&str> = it.params.iter().map(|param| param.name.as_str()).collect();
        let mut known: Vec<(String, Src)> = Vec::new();
        let mut held: Vec<Expr> = Vec::new();
        let own: BTreeSet<String> = names.iter().map(|name| (*name).to_string()).collect();
        let free: BTreeSet<String> = free_names(&it.body, &own).into_iter().collect();
        for name in &free {
            match self.named(name) {
                Some(Held::At(at @ Src::Const(_))) => known.push((name.clone(), at)),
                Some(_) => {
                    names.push(name);
                    held.push(Expr::new(it.body.span.clone(), ExprKind::Name(name.clone())));
                }
                None => {}
            }
        }
        let func = Builder::compile(self.code, &names, known, &it.body, Whole::Pure, self.inside);
        let func = place(self.code.func(func));
        if held.is_empty() {
            let src = self.constant(Value::Func(Arc::new(func::Func::new(func, Vec::new()))));
            self.op(Op::Move { dst, src });
        } else {
            let (first, n) = self.all(&held);
            self.op(Op::Closure { dst, func, first, n });
        }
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

    // The ways out of each `?`, at the end of the function, and of each `return` of a pure written here.
    fn leave_all(&mut self) {
        for (at, end) in std::mem::take(&mut self.outs) {
            self.ops[at] = Op::Jump(self.ends[end]);
        }
        for leave in std::mem::take(&mut self.leaves) {
            let Leave { from, mut gives, spare, walks, gathers, exit } = leave;
            self.patch_all(from);
            if walks > 0 || gathers > 0 {
                // What is read of a row is read before its loop is left.
                if matches!(gives, Src::Row(_) | Src::OfRow(..)) {
                    self.op(Op::Move { dst: spare, src: gives });
                    gives = Src::Take(spare);
                }
                self.leave(walks, gathers);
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
            ExprKind::Text(_) => self.fail(Stop::too_long()),
            ExprKind::Money { cur, .. } => self.fail(format!("{cur} is not a currency")),
            ExprKind::Number(_) | ExprKind::Bool(_) | ExprKind::None => unreachable!("a constant"),
            ExprKind::Interp(parts) => {
                // What it begins with is an operand, which one that nothing reads after grows from.
                let (onto, parts) = match parts.split_first() {
                    Some((Part::Expr(hole), rest)) => (self.src(hole), rest),
                    _ => (self.constant(Value::text("")), &parts[..]),
                };
                let mut pieces = Vec::new();
                for part in parts {
                    pieces.push(match part {
                        Part::Lit(text) => Piece::Lit(self.code.str(text.clone())),
                        Part::Expr(hole) => Piece::Hole(self.src(hole)),
                    });
                }
                self.code.interps.push(pieces);
                self.op(Op::Interp { dst, onto, at: place(self.code.interps.len() - 1) });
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
            ExprKind::Rows { held, by, .. } if by.is_empty() => {
                let global = self.code.global(held);
                self.op(Op::Name { dst, global, tag: false });
            }
            ExprKind::Rows { held, args, by, .. } => {
                let (first, n) = self.all(by.iter().map(|at| &args[*at]));
                let name = self.code.str(held.clone());
                self.op(Op::Rows { dst, name, first, n });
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
                    self.matched(&it.of, held);
                }
                self.into(&it.body, dst);
            }
            // Only what a `forget` cleared is of none of the shapes of its kind.
            ExprKind::Unmatched => {
                let src = self.constant(Value::Forgotten);
                self.op(Op::Move { dst, src });
            }
            ExprKind::Is { pattern: Pattern::Held(_) | Pattern::Shape(_), .. } => {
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
            ExprKind::Fold { list, init, acc, item, body, .. } => self.fold(list, init, acc, item, body, dst),
            ExprKind::Map { list, item, body, agg, init, by, where_, .. } => {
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
            ExprKind::Field { base: Base::Maybe, .. } => {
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
            // The field of a row an `expect` needs: the line stops at one that is not there.
            ExprKind::Field { a, name, blank, base: Base::Must, .. } => {
                let mut unless = Vec::new();
                self.found_field(a, name, blank.as_deref(), dst, &mut unless);
                let to_end = self.op(Op::Jump(0));
                self.patch_all(unless);
                self.fail(format!("{} is not there", show_written(a)));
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
            ExprKind::Record { name, fields, .. } => self.record(name, fields, dst),
            ExprKind::Tag { name, args } => {
                let (first, n) = self.all(args);
                let (tag, nests) = (self.code.str(name.clone()), self.code.nests(name));
                self.op(Op::Held { dst, tag, first, n, nests });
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
            ExprKind::Block(lines) => self.lines(lines, Some(dst)),
            ExprKind::Lambda(it) => self.function(it, dst),
            ExprKind::Apply { of, args } => {
                let func = self.src(of);
                let (first, n) = self.all(args);
                self.op(Op::Apply { dst, func, first, n });
            }
            ExprKind::Range { from, to } => {
                let (from, to) = (self.src(from), self.src(to));
                self.op(Op::Range { dst, from, to });
            }
        }
    }

    // A record, of the values it says; one written from another is that one with them, and the fields it does not say are
    // read of it only where it is not of the names the record has.
    fn record(&mut self, name: &str, fields: &[FieldValue], dst: u16) {
        let (copied, said): (Vec<&FieldValue>, Vec<&FieldValue>) = fields.iter().partition(|field| field.copied);
        let (first, given) = self.all(said.iter().map(|field| &field.value));
        let mut order: Vec<(Arc<str>, usize)> = Vec::new();
        for (given, field) in said.iter().chain(&copied).enumerate() {
            // A field written twice holds what it was given last.
            let field = self.code.shared(field.name.clone());
            match order.iter_mut().find(|(known, _)| *known == field) {
                Some(held) => held.1 = given,
                None => order.push((field, given)),
            }
        }
        order.sort_by(|a, b| crate::text::order(&a.0, &b.0));
        let name = self.code.shared(name.to_string());
        let nests = self.code.nests(&name);
        let made = RecordCode { name, fields: order, given, nests };
        let Some(of) = copied_from(fields) else {
            self.code.records.push(made);
            self.op(Op::Record { dst, at: place(self.code.records.len() - 1), first });
            return;
        };
        let of = self.src(of);
        let rest = copied.iter().map(|field| self.field(&field.name)).collect();
        self.code.copies.push(CopyCode { made, rest });
        self.op(Op::Copy { dst, of, at: place(self.code.copies.len() - 1), first });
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

    // What a loop goes over, worked out once: the numbers of a range written there, or a list, whose walk is begun.
    fn over(&mut self, list: &Expr, word: &str) -> Over {
        let ExprKind::Range { from, to } = &list.kind else {
            self.walk(list, word);
            return Over::Walk;
        };
        let at = self.slot();
        self.into(from, at);
        let to = match self.src(to) {
            Src::Take(slot) => Src::Slot(slot),
            known @ Src::Const(_) => known,
            // A line of the loop may change what a name holds.
            src => {
                let dst = self.slot();
                self.op(Op::Move { dst, src });
                Src::Slot(dst)
            }
        };
        Over::Numbers { at, to }
    }

    // The row a loop over this is at.
    fn row(&self, over: Over) -> Src {
        match over {
            Over::Walk => Src::Row(self.loops),
            Over::Numbers { at, .. } => Src::Slot(at),
        }
    }

    // What is worked out between the start of a loop and its first row, which the walk begun is around.
    fn before_rows<T>(&mut self, over: Over, work_out: impl FnOnce(&mut Self) -> T) -> T {
        let walks = u16::from(matches!(over, Over::Walk));
        self.loops += walks;
        let made = work_out(self);
        self.loops -= walks;
        made
    }

    // A loop: `body` for each row `where_` holds of, with the row named.
    fn each<T>(&mut self, item: &str, over: Over, where_: Option<&Expr>, body: impl FnOnce(&mut Self) -> T) -> T {
        let (before, names) = (self.next, self.scope.len());
        self.scope.push((item.to_string(), Held::At(self.row(over))));
        // The loop goes on to its next row at its end, so a row costs no step of the machine to go back.
        let first = match over {
            Over::Walk => self.op(Op::Jump(0)),
            Over::Numbers { at, to } => self.op(Op::UnlessBin { op: Bin::Lt, a: Src::Slot(at), b: to, to: 0 }),
        };
        let top = self.here();
        let made = self.before_rows(over, |builder| {
            let mut unless = Vec::new();
            if let Some(where_) = where_ {
                builder.when(where_, &mut unless);
                // A name a `where` finds is the `where`'s own.
                builder.scope.truncate(names + 1);
            }
            let made = body(builder);
            builder.patch_all(unless);
            made
        });
        match over {
            Over::Walk => {
                self.patch(first);
                self.op(Op::Next { top, steps: 0 });
            }
            Over::Numbers { at, to } => {
                self.op(Op::UpTo { item: at, to, top, steps: 0 });
                self.patch(first);
            }
        }
        self.scope.truncate(names);
        self.next = before;
        made
    }

    fn fold(&mut self, list: &Expr, init: &Expr, acc: &str, item: &str, body: &Expr, dst: u16) {
        let over = self.over(list, "fold");
        let carried = self.slot();
        self.before_rows(over, |builder| builder.into(init, carried));
        self.scope.push((acc.to_string(), Held::At(Src::Slot(carried))));
        self.each(item, over, None, |builder| builder.into(body, carried));
        self.scope.pop();
        self.op(Op::Move { dst, src: Src::Take(carried) });
    }

    // Whether what is asked of each row holds of one: the code goes on when it does, and elsewhere when it does not.
    fn holds(&mut self, test: &Test, row: Src, unless: &mut Vec<usize>) {
        let (before, names) = (self.next, self.scope.len());
        match test {
            Test::Here(it) => {
                let param = it.params.first().map_or("", |param| &param.name);
                self.scope.push((param.to_string(), Held::At(row)));
                if ends_early(&it.body) {
                    let held = self.slot();
                    self.written(&it.body, held);
                    unless.push(self.op(Op::Unless { src: Src::Take(held), to: 0 }));
                } else {
                    self.when(&it.body, unless);
                }
            }
            Test::Held(func) => {
                let given = self.slot();
                self.op(Op::Move { dst: given, src: row });
                self.op(Op::Apply { dst: given, func: Src::Slot(*func), first: given, n: 1 });
                unless.push(self.op(Op::Unless { src: Src::Take(given), to: 0 }));
            }
        }
        self.scope.truncate(names);
        self.next = before;
    }

    // `filter`, `find`, `any`, and `all` of a list, each a loop over it, which ends as soon as what it gives is known.
    fn asked_of_each(&mut self, name: &str, list: &Expr, test: &Expr, dst: u16) {
        let over = self.over(list, name);
        let test = if let ExprKind::Lambda(it) = &test.kind {
            Test::Here(it)
        } else {
            let func = self.slot();
            self.before_rows(over, |builder| builder.into(test, func));
            Test::Held(func)
        };
        let row = self.row(over);
        if name == "filter" {
            self.op(Op::Gather);
            self.gathers += 1;
            self.each("", over, None, |builder| {
                let mut unless = Vec::new();
                builder.holds(&test, row, &mut unless);
                builder.op(Op::KeepValue(row));
                builder.patch_all(unless);
            });
            self.op(Op::Gathered { dst });
            self.gathers -= 1;
            return;
        }
        let (yes, no) = (self.constant(Value::Bool(true)), self.constant(Value::Bool(false)));
        let found = self.each("", over, None, |builder| {
            let mut unless = Vec::new();
            builder.holds(&test, row, &mut unless);
            // The first that does not hold ends an `all`, and the first that does the others.
            let on = (name == "all").then(|| builder.op(Op::Jump(0)));
            if name == "all" {
                builder.patch_all(std::mem::take(&mut unless));
            }
            builder.op(match name {
                "find" => Op::Some { dst, src: row },
                "any" => Op::Move { dst, src: yes },
                _ => Op::Move { dst, src: no },
            });
            builder.leave(u16::from(matches!(over, Over::Walk)), 0);
            let found = builder.op(Op::Jump(0));
            on.into_iter().chain(unless).for_each(|at| builder.patch(at));
            found
        });
        let src = match name {
            "find" => self.constant(Value::None),
            "any" => no,
            _ => yes,
        };
        self.op(Op::Move { dst, src });
        self.patch(found);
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
            let field = self.field(name);
            self.op(Op::FieldsOf { dst, list, field });
            return;
        }
        // Of an aggregate the rows are kept, which those of a walk are.
        let over = if agg.is_none() {
            self.over(list, "map")
        } else {
            self.walk(list, "map");
            Over::Walk
        };
        self.op(Op::Gather);
        self.gathers += 1;
        self.each(item, over, where_, |builder| {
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
            let field = self.field(name);
            self.op(Op::FieldTotal { dst, list, start, field, sum });
            return;
        }
        let over = self.over(list, "map");
        let total = self.slot();
        self.op(Op::Move { dst: total, src: start });
        self.each(item, over, where_, |builder| {
            let asks = matches!(body.kind, ExprKind::Binop { .. } | ExprKind::Is { .. } | ExprKind::Unop { .. });
            if sum || !asks {
                let src = builder.src(body);
                builder.op(if sum { Op::AddTo { total, src } } else { Op::Tally { total, src } });
                return;
            }
            // One more when the condition holds, which makes no truth of it first.
            let names = builder.scope.len();
            let mut unless = Vec::new();
            builder.when(body, &mut unless);
            builder.scope.truncate(names);
            let src = builder.constant(Value::Bool(true));
            builder.op(Op::Tally { total, src });
            builder.patch_all(unless);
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
        // Each parameter names what it is given, worked out once: a constant, a row, and what a name holds where they are
        // kept, which a pure does not change, and anything else in a place of its own.
        let mut given = Vec::with_capacity(args.len());
        for (param, arg) in small.params.iter().zip(args) {
            let held = self.fixed(arg).or_else(|| match &arg.kind {
                ExprKind::Name(name) => self.local(name),
                _ => None,
            });
            let src = held.unwrap_or_else(|| {
                let slot = self.slot();
                self.into(arg, slot);
                Src::Slot(slot)
            });
            given.push((param.clone(), Held::At(src)));
        }
        let (own, names) = (self.own, self.scope.len());
        self.scope.extend(given);
        self.own = names;
        self.inside += 1;
        self.written(&small.body, dst);
        self.inside -= 1;
        self.own = own;
        self.scope.truncate(names);
        true
    }

    // The value of the body of a pure or of a function written here, to a place: a `?` and a `return` of it end it, and go
    // on after it.
    fn written(&mut self, body: &Expr, dst: u16) {
        let end = self.ends.len();
        self.ends.push(0);
        let exit = Exit { inside: Some((dst, end)), pure: true, loops: self.loops, gathers: self.gathers };
        let around = std::mem::replace(&mut self.exit, exit);
        self.into(body, dst);
        self.exit = around;
        self.ends[end] = self.here();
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
            let read = Read { kind: kind.clone(), one: name == "one", personal };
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
            ("filter" | "find" | "any" | "all", [test], _) => self.asked_of_each(name, recv, test, dst),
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
        ExprKind::Is { pattern, .. } => pattern.named().next().is_some(),
        ExprKind::Binop { op, .. } => op == "and",
        _ => false,
    }
}
