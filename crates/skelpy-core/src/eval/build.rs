//! The compiler of an expression to the operations of a function (`code`).

use super::code::{
    AskedCode, Code, CopyCode, Func, HeldCode, Op, OutsideCode, PhraseCode, Piece, QueryCode, RecordCode, RelationCode,
    Shape, Src, place,
};
use super::data::Make;
use super::library::{Asks, Bin, Lib};
use super::stopped::Line;
use super::texts::Matching;
use super::{Read, Site, Stop};
use super::{cost, direct, live};
use crate::bounds::TEXT_BYTES_MOST;
use crate::check::walk::{children, free_names, inner_blocks, stmt_exprs, tuple_place, walk_own};
use crate::signature::Algorithm;
use crate::syntax::ast::{
    Base, Expr, ExprKind, FieldValue, Lambda, Part, Pattern, SType, Stmt, StmtKind, Unop, copied_from,
};
use crate::syntax::show::show_written;
use crate::text::own_name;
use crate::value::func;
use crate::value::json::{JSON, Reads};
use crate::value::number::{Number, OneOp};
use crate::value::{Currency, Value};
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

mod chain;

use chain::Chain;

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
    // Where the loop compiled last goes on to its next row.
    turned: u32,
    // Whether what is compiled is a row of a chain each of whose values asks another system by itself
    // (`Chain::asks_each`): the values a `flat_map` of it makes of one then ask by themselves too.
    trying: bool,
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
    // The line what is compiled is written on, and what that line is written in, which a run that stops says
    // (`stopped`); and of each operation so far, the one it was written on.
    written_on: u32,
    within: u32,
    lines: Vec<Line>,
}

// The methods that ask another system, which the call waits for: those of a database, and those of a model or a
// service. No other method has the name of one.
const QUERIES: [&str; 2] = ["query", "one"];
const CALLS: [&str; 3] = ["ask", "get", "post"];

// Whether an expression asks another system.
fn asks(e: &Expr) -> bool {
    let mut any = false;
    crate::check::walk::walk_expr(e, &mut |e| {
        any |=
            matches!(&e.kind, ExprKind::Method { name, .. } if QUERIES.contains(&&**name) || CALLS.contains(&&**name));
    });
    any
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
    // The parts of a tuple a `match` reads, or a function gives, in places one after another. No tuple is made for them.
    Parts { first: u16, n: u16 },
    // The two of a tuple that a chain gives of a value and its place, or of the values of two lists, where they are kept.
    Pair([Src; 2]),
}

// A loop of lines: how many walks and maps are around its body, and around itself, and the operations of a `break` and of
// a `continue`, which go on where they end once it is known.
struct Turn {
    inside: (u16, u16),
    outside: (u16, u16),
    breaks: Vec<usize>,
    nexts: Vec<usize>,
}

// What a loop goes over, and how many lists that its `zip`s go over with it, whose walks were begun before its own.
#[derive(Clone, Copy)]
struct Over {
    rows: Rows,
    beside: u16,
}

// The list whose walk was begun, or the numbers from the one in a place to the one before another, which make no list.
#[derive(Clone, Copy)]
enum Rows {
    Walk,
    Numbers { at: u16, to: Src },
}

impl Over {
    // A walk begun, and nothing beside it.
    const WALK: Over = Over { rows: Rows::Walk, beside: 0 };

    fn walks(self) -> u16 {
        self.beside + u16::from(matches!(self.rows, Rows::Walk))
    }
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
        ExprKind::Method { .. } if let Some(chain) = Chain::of(e) => chain.places(),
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

// What a place holds, which is read there as often as it is asked for.
fn stays(src: Src) -> Src {
    if let Src::Take(slot) = src { Src::Slot(slot) } else { src }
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
    /// written inside pures that are themselves written where they are called is `inside` as many, and its lines are
    /// written in `within` (`Code::within`).
    pub(super) fn compile(
        code: &mut Code,
        params: &[&str],
        known: Vec<(String, Src)>,
        expr: &Expr,
        whole: Whole,
        (inside, within): (usize, u32),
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
            turned: 0,
            trying: false,
            turns: Vec::new(),
            released: HashSet::new(),
            gathers: 0,
            exit: Exit { inside: None, pure: whole == Whole::Pure, loops: 0, gathers: 0 },
            ends: Vec::new(),
            outs: Vec::new(),
            leaves: Vec::new(),
            written_on: expr.span.line,
            within,
            lines: Vec::new(),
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
        let Builder { mut ops, slots, lines, .. } = builder;
        let read: Vec<u16> = binds.iter().map(|(_, slot)| *slot).collect();
        live::settle(code, &mut ops, slots, &read);
        let enters = cost::settle(code, &mut ops);
        direct::settle(code, &mut ops);
        Func { ops, params: params.len(), slots: usize::from(slots), enters, binds, lines }
    }

    fn op(&mut self, op: Op) -> usize {
        let written = (self.written_on, self.within);
        if self.lines.last().is_none_or(|last| (last.number, last.within) != written) {
            self.lines.push(Line { from: self.here(), number: written.0, within: written.1 });
        }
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
            | Op::Along { to, .. }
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
            // A constant is its value, where the code keeps it.
            ExprKind::Call { name, args, .. } | ExprKind::Preview { name, args } if args.is_empty() => {
                return self.code.constant_of(name).map(Src::Const);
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
        if let Some(held) = self.in_place(e) {
            return held;
        }
        if let ExprKind::Field { a, name, blank: None, base: Base::There, .. } = &e.kind
            && tuple_place(name).is_none()
        {
            match self.in_place(a) {
                Some(Src::Slot(slot)) => return Src::Of(slot, self.field(name)),
                Some(Src::Row(depth)) => return Src::OfRow(depth, self.field(name)),
                _ => {}
            }
        }
        let slot = self.slot();
        self.into(e, slot);
        Src::Take(slot)
    }

    // Where the value of a name is kept, or a part of a tuple that is in a place of its own.
    fn in_place(&self, e: &Expr) -> Option<Src> {
        match &e.kind {
            ExprKind::Name(name) => self.local(name),
            ExprKind::Field { a, name, base: Base::There, .. } => {
                let ExprKind::Name(held) = &a.kind else { return None };
                let at = tuple_place(name)?;
                match self.named(held)? {
                    Held::Parts { first, n } => {
                        u16::try_from(at).ok().filter(|at| *at < n).map(|at| Src::Slot(first + at))
                    }
                    Held::Pair(both) => both.get(at as usize).copied(),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    // A walk of a list begun, once it is found to be one. Those beside it are worked out after it, and their walks begun
    // before its own, which is the innermost. Where every row it is walked for holds a value in a field, one of `under`,
    // the rows walked are those the list keeps under it, the fewest of them (`List::kept_under`).
    fn walk(&mut self, list: &Expr, word: &str, others: &[&Expr], under: &[(&str, &Expr)]) -> Over {
        let before = self.next;
        let mut src = self.src(list);
        if !under.is_empty() {
            let (whole, found) = (stays(src), self.slot());
            self.op(Op::Move { dst: found, src: whole });
            for (field, key) in under {
                let (field, kept) = (self.code.str(*field), self.next);
                let key = self.src(key);
                self.op(Op::Under { found, list: whole, field, key });
                self.next = kept;
            }
            src = Src::Slot(found);
        }
        let beside = self.beside(others);
        self.next = before;
        let text = self.code.str(format!("{word} expects a list"));
        self.op(Op::Walk { src, text });
        Over { rows: Rows::Walk, beside }
    }

    // The walks of the lists a loop goes over beside its own, begun: how many they are.
    fn beside(&mut self, others: &[&Expr]) -> u16 {
        let around = self.loops;
        for other in others {
            self.walk(other, "zip", &[], &[]);
            self.loops += 1;
        }
        std::mem::replace(&mut self.loops, around) - around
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
        let around = std::mem::replace(&mut self.written_on, e.span.line);
        match &e.kind {
            _ if e.once.is_some() => self.unless(e, unless),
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
                if let Some(name) = pattern.named().next() {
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
            _ => self.unless(e, unless),
        }
        self.written_on = around;
    }

    // On when a value is true.
    fn unless(&mut self, e: &Expr, unless: &mut Vec<usize>) {
        let before = self.next;
        let src = self.src(e);
        self.next = before;
        unless.push(self.op(Op::Unless { src, to: 0 }));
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
            _ if e.once.is_some() => self.held_in(e, dst, unless),
            ExprKind::Index { a: held, i } => {
                let (held, key) = (self.src(held), self.src(i));
                unless.push(self.op(Op::BindAt { dst, held, key, to: 0 }));
            }
            ExprKind::Some(value) => self.into(value, dst),
            ExprKind::None | ExprKind::Unmatched => unless.push(self.op(Op::Jump(0))),
            ExprKind::If { cond, then, els } => {
                let names = self.scope.len();
                let mut other = Vec::new();
                self.when(cond, &mut other);
                self.found(then, dst, unless);
                self.scope.truncate(names);
                self.next = before;
                if matches!(els.kind, ExprKind::None | ExprKind::Unmatched) {
                    unless.append(&mut other);
                } else {
                    let to_end = self.op(Op::Jump(0));
                    self.patch_all(other);
                    self.found(els, dst, unless);
                    self.patch(to_end);
                }
            }
            ExprKind::Match(it) => {
                let names = self.scope.len();
                if let Some(held) = &it.held {
                    self.matched(&it.of, held);
                }
                self.found(&it.body, dst, unless);
                self.scope.truncate(names);
            }
            ExprKind::Name(_) if let Some((there, value)) = self.maybe(e) => {
                unless.push(self.op(Op::Unless { src: Src::Slot(there), to: 0 }));
                self.op(Op::Move { dst, src: Src::Slot(value) });
            }
            ExprKind::Field { a, name, blank, base: Base::Maybe, .. } => {
                self.found_field(a, name, blank.as_deref(), dst, unless);
            }
            _ => self.held_in(e, dst, unless),
        }
        self.next = before;
    }

    // What an `Option` holds to a place, when it holds something.
    fn held_in(&mut self, e: &Expr, dst: u16, unless: &mut Vec<usize>) {
        let src = self.src(e);
        unless.push(self.op(Op::BindSome { dst, src, to: 0 }));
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
        let (before, names, around) = (self.next, self.scope.len(), self.written_on);
        for (n, line) in lines.iter().enumerate() {
            self.written_on = line.span.line;
            self.line(line, gives.filter(|_| n + 1 == lines.len()));
        }
        self.written_on = around;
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
            StmtKind::Return(expr) => match expr {
                Some(expr) => self.gives(expr),
                None => self.gives(&Expr::new(line.span.clone(), ExprKind::None)),
            },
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
                let gone = self.goes_over(&Chain::walked(list, body), "for");
                let mut breaks = Vec::new();
                self.turns(&gone, &mut |builder, value| {
                    builder.scope.push((item.clone(), value));
                    let inside = (builder.loops, builder.gathers);
                    builder.turns.push(Turn { inside, outside, breaks: Vec::new(), nexts: Vec::new() });
                    builder.lines(body, None);
                    let turn = builder.turns.pop().expect("the loop begun");
                    builder.patch_all(turn.nexts);
                    breaks = turn.breaks;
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

    // The value a `return` ends a pure, a function, or an effect with.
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
            self.op(if self.exit.pure { Op::Return(src) } else { Op::Gave(src) });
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
        let func = Builder::compile(self.code, &names, known, &it.body, Whole::Pure, (self.inside, self.within));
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

    // The value of an expression to a place, by operations of the line it is written on.
    fn value(&mut self, e: &Expr, dst: u16) {
        let around = std::mem::replace(&mut self.written_on, e.span.line);
        self.worked_out(e, dst);
        self.written_on = around;
    }

    #[allow(clippy::too_many_lines)]
    fn worked_out(&mut self, e: &Expr, dst: u16) {
        if let Some(src) = self.fixed(e) {
            self.op(Op::Move { dst, src });
            return;
        }
        if let Some(number) = e.once {
            let at = self.code.once(e, number);
            self.op(Op::Once { dst, at });
            return;
        }
        match &e.kind {
            ExprKind::Int(n) => self.fail(format!("{n} gives a number outside 64 bits")),
            // A number the checker did not read is one of a program it refused.
            ExprKind::Literal(literal) => self.fail(format!("{} is of no kind", literal.text)),
            ExprKind::Text(_) => self.fail(Stop::too_long()),
            ExprKind::Pattern(_) => self.fail("a pattern is no value"),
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
                    Some(held @ (Held::Parts { .. } | Held::Pair(_))) => {
                        self.whole_to(held, dst);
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
            ExprKind::Asked(asked) => {
                let (system, method) = (self.code.str(asked.system.clone()), self.code.str(asked.method.clone()));
                let (first, n) = self.all(asked.args.iter().flatten());
                let said = asked.args.iter().map(Option::is_some).collect();
                self.code.asked.push(AskedCode { system, method, said });
                self.op(Op::Asked { dst, at: place(self.code.asked.len() - 1), first, n });
            }
            ExprKind::Pending { name, args } => {
                let name = self.code.str(name.clone());
                let (first, n) = self.all(args);
                self.op(Op::Pending { dst, name, first, n });
            }
            ExprKind::Refusal { name, args, .. } => {
                let name = self.code.str(name.clone());
                let (first, n) = self.all(args);
                self.op(Op::Refusal { dst, name, first, n });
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
                    if let Some(src) = self.in_place(e) {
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
            ExprKind::Method { recv, name, args, kind, reads, purpose, .. } => match Chain::of(e) {
                Some(chain) => self.chain(e, &chain, dst),
                None => self.method(recv, (name, args), (kind.as_deref(), reads.as_ref()), purpose.is_some(), dst),
            },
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
    fn over(&mut self, list: &Expr, word: &str, others: &[&Expr], under: &[(&str, &Expr)]) -> Over {
        let ExprKind::Range { from, to } = &list.kind else { return self.walk(list, word, others, under) };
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
        Over { rows: Rows::Numbers { at, to }, beside: self.beside(others) }
    }

    // The row a loop over this is at.
    fn row(&self, over: Over) -> Src {
        match over.rows {
            Rows::Walk => Src::Row(self.loops + over.beside),
            Rows::Numbers { at, .. } => Src::Slot(at),
        }
    }

    // What is worked out between the start of a loop and its first row, which the walk begun is around.
    fn before_rows<T>(&mut self, over: Over, work_out: impl FnOnce(&mut Self) -> T) -> T {
        self.loops += over.walks();
        let made = work_out(self);
        self.loops -= over.walks();
        made
    }

    // A loop: `body` for each row.
    fn each<T>(&mut self, over: Over, body: impl FnOnce(&mut Self) -> T) -> T {
        let (before, names) = (self.next, self.scope.len());
        // The loop goes on to its next row at its end, so a row costs no step of the machine to go back.
        let first = match over.rows {
            Rows::Walk => self.op(Op::Jump(0)),
            Rows::Numbers { at, to } => self.op(Op::UnlessBin { op: Bin::Lt, a: Src::Slot(at), b: to, to: 0 }),
        };
        let top = self.here();
        let made = self.before_rows(over, body);
        match over.rows {
            Rows::Walk => {
                self.patch(first);
                self.turned = self.here();
                self.op(Op::Next { top, steps: 0 });
            }
            Rows::Numbers { at, to } => {
                self.turned = self.here();
                self.op(Op::UpTo { item: at, to, top, steps: 0 });
                self.patch(first);
            }
        }
        self.leave(over.beside, 0);
        self.scope.truncate(names);
        self.next = before;
        made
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
        // A constant, where no message of its name is said in its place.
        if args.is_empty()
            && let Some(at) = self.code.constant_at(func)
        {
            self.op(Op::Move { dst, src: Src::Const(at) });
            return true;
        }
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
        // Its lines are of the pure, called from this line.
        let called = (self.within, self.written_on);
        let within = self.code.within(Some(name), &small.body.span, Some(called));
        let around = std::mem::replace(&mut self.within, within);
        self.written(&small.body, dst);
        self.within = around;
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
    fn method(
        &mut self,
        recv: &Expr,
        (name, args): (&str, &[Expr]),
        (kind, reads): (Option<&SType>, Option<&Arc<Reads>>),
        personal: bool,
        dst: u16,
    ) {
        let unknown = format!("{name} is not a value expression");
        let recv_name = match &recv.kind {
            ExprKind::Name(n) => Some(n.as_str()),
            _ => None,
        };
        if QUERIES.contains(&name) {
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
        if CALLS.contains(&name) && recv_name.is_some() {
            let system = self.slot();
            self.into(recv, system);
            let text = self.code.str(unknown);
            self.op(Op::SecretOr { src: Src::Slot(system), text });
            let text = self.code.str(format!("{name} is only available on the server"));
            self.op(Op::Server(text));
            let (_, n) = self.all(args);
            let method = self.code.str(name.to_string());
            self.code.outside.push(OutsideCode { method, reads: reads.cloned(), personal });
            self.op(Op::Outside { dst, at: place(self.code.outside.len() - 1), first: system, n });
            return;
        }
        if let (Some(JSON), [value]) = (recv_name, args) {
            let src = self.src(value);
            match (name, reads) {
                ("write", _) => _ = self.op(Op::WriteJson { dst, src }),
                ("read", Some(reads)) => {
                    self.code.reads.push(reads.clone());
                    self.op(Op::ReadJson { dst, src, at: place(self.code.reads.len() - 1) });
                }
                _ => self.fail(unknown),
            }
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
        if let ("parse", [text, _], Some(kind)) = (name, args, of_kind.and_then(Number::of)) {
            let recv = self.src(text);
            let (first, n) = self.all(&args[1..]);
            let name = self.code.str(unknown);
            self.op(Op::Library { dst, recv, lib: Lib::ReadIn(kind), first, n: Self::few(n), name });
            return;
        }
        if let Some(make) = of_kind.and_then(|kind| Make::of(kind, name)) {
            let (first, n) = self.all(args);
            let name = self.code.str(unknown);
            self.op(Op::Make { dst, make, first, n: Self::few(n), name });
            return;
        }
        if let Some((Expr { kind: ExprKind::Pattern(pattern), .. }, with)) = args.split_first()
            && let Some(asks) = Matching::of(name)
        {
            self.patterned(recv, (pattern, asks), with.first(), dst);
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
            ("verify", [message, signature, Expr { kind: ExprKind::Text(by), .. }], _) => {
                let Some(by) = Algorithm::of(by) else { return self.fail(unknown) };
                let (first, _) = self.all([recv, message, signature]);
                self.op(Op::Signed { dst, first, by });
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
            ("in_zone", [Expr { kind: ExprKind::Number(Value::Zone(zone)), .. }], _) => {
                let src = self.src(recv);
                self.op(Op::InZone { dst, src, zone: *zone });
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
