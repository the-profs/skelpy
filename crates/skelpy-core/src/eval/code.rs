//! The code of the virtual machine: each pure of a program, and each expression asked of it, compiled once to a
//! function, a list of operations on a stack of values, whose names are places in the function's frame. The names it
//! does not make, the shared state and what the server or the window gives, it reads by their names (`Names`).

use super::data::Make;
use super::library::{Asks, Bin, Lib};
use super::{Read, Site, Totalled};
use crate::check::program::Program;
use crate::syntax::ast::{Aggregate, Expr, ExprKind, Part, Pattern, SType, Unop};
use crate::value::number::{Number, OneOp};
use crate::value::{Currency, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// An operation. The numbers are places in the code's tables, a function's frame, or its operations.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Op {
    /// A constant.
    Push(u32),
    /// A text the program writes, held to the most bytes a text has.
    Text(u32),
    /// A text with holes, whose values are on the stack.
    Interp(u32),
    /// A name of the frame.
    Load(u16),
    /// The top, to a name of the frame.
    Store(u16),
    /// A name the code does not make, by its place among the code's names; `tag` when it may be a tag, `Paid` or
    /// `orders.Paid`.
    Name { global: u32, tag: bool },
    /// `pending name`.
    Pending(u32),
    /// `refusal name`, by the name the window keeps it under, among the code's names.
    Refusal(u32),
    /// `offline`.
    Offline,
    /// `t.key(args)`; its arguments are worked out as its text asks for them.
    Phrase(u32),
    /// `forgotten who`.
    Forgotten,
    /// `who in row.members`, of the rows, the person, and the row on the stack.
    Related(u32),
    /// `some(top)`.
    Some,
    /// Whether the top is none, or sealed.
    IsNone,
    /// Whether the top is some.
    IsSome,
    /// Whether the top is the tag.
    IsTag(u32),
    /// Whether the top is some, and what it holds to a name of the frame when it is.
    BindSome(u16),
    /// On at the place.
    Jump(u32),
    /// On at the place when the top does not hold.
    JumpUnless(u32),
    /// `false`, on at the place, when the top does not hold.
    AndElse(u32),
    /// `true`, on at the place, when the top holds.
    OrElse(u32),
    /// Whether the top holds.
    Truth,
    /// `not`.
    Not,
    /// `-` or `~`.
    One(OneOp),
    /// An operator of the two values on top.
    Bin(Bin),
    /// Stops with the text when the code does not run on the server.
    Server(u32),
    /// `declassify` of the top, worked out at the site, of at least so many rows.
    Declassify(u32, u32),
    /// A field of the top; what the code that follows, up to `end`, gives when it is forgotten and there is such code.
    Field { name: u32, blank: bool, end: u32 },
    /// A field of a name of the frame, as `Field` reads one of the top.
    LocalField { slot: u16, name: u32, blank: bool, end: u32 },
    /// A whole number the program writes.
    Int(i64),
    /// A list, at a key or a place.
    Index,
    /// A list of the values on top.
    List(u32),
    /// An amount of the top in the currency.
    Currency(Currency),
    /// A record of the values on top.
    Record(u32),
    /// On at `other` when the name is not a message's.
    IfMessage { name: u32, other: u32 },
    /// A message of the values on top.
    Message { name: u32, n: u32 },
    /// `min` or `max` of the two values on top.
    Least(bool),
    /// Stops with the text when the top is not a list.
    ListOf(u32),
    /// `append` of the list and the value on top.
    Append,
    /// A pure, of the values on top.
    Call { func: u32, n: u32 },
    /// Stops with the text.
    Fail(u32),
    /// A query of the database and the values on top.
    Query { sql: u32, read: u32, n: u32 },
    /// Stops with the text when the top is not a secret.
    SecretOr(u32),
    /// A model or a service of the values on top.
    Outside { method: u32, kind: u32, n: u32, personal: bool },
    /// `secret.verify(text)`.
    Verify,
    /// `Id.new()`.
    IdNew,
    /// `Id.parse(text)`.
    IdParse,
    /// `K.of(x)`, `K.holds(x)`, `K.parse(text)`, and `K.wrap(x)`, of a kind of number.
    OfKind { kind: Number, asks: Asks },
    /// What a kind makes of the values on top, `Date.of(2026, 12, 25)`; stops with the text when it makes none.
    Make { make: Make, n: u8, name: u32 },
    /// A tuple of the values on top.
    Tuple(u32),
    /// A map of the values on top, each key and its value after it.
    Entries(u32),
    /// What a tuple holds at a place, and what an Option of one does.
    Place(u32),
    /// `id.short()`.
    Short,
    /// A method of the library, of the values on top; stops with the name when the value is not of its kind.
    Library { lib: Lib, n: u8, name: u32 },
    /// `text.contains(part)`.
    Contains,
    /// `of`, the times a name is among the names.
    Of,
    /// A walk of the list on top begun.
    Walk,
    /// The next item of the last walk begun to the name `item`, or, when there is none, the walk ended and on at
    /// `exit`.
    Next { item: u16, exit: u32 },
    /// The rows and values of a map begin.
    Gather,
    /// The row and the value on top are kept.
    Keep(u16),
    /// The values kept, as a list.
    Gathered,
    /// The row `first` or `last` chooses, by the field when there is one.
    Choose { last: bool, by: u32 },
    /// The rows kept are told to the hooks as an aggregate's.
    Totalled(u32),
    /// How many of the values kept hold.
    Count,
    /// The mean of the values kept.
    Mean,
    /// The values kept, added to the start on top.
    Sum,
    /// The value on top kept, without its row: a map that gives its values and no aggregate of them.
    KeepValue,
    /// One more in the count kept in a name of the frame when the value on top holds.
    Tally(u16),
    /// The value on top added to the total kept in a name of the frame.
    AddTo(u16),
    /// A count of the rows of the list under the top whose field holds, or a sum of their field from the start on top,
    /// worked out in one step over the rows as the list keeps them: a `count` or a `sum` whose body reads a field of
    /// the row and nothing else, as most do, which then costs no step of the machine for each row.
    FieldTotal { name: u32, sum: bool },
    /// The field of each row of the list on top, as a list, in one step: a `map` whose body reads a field of the row
    /// and nothing else.
    FieldsOf(u32),
}

/// No field to order by.
pub(crate) const NO_FIELD: u32 = u32::MAX;

// The place of a tuple a field names, `1` of `pair.1`; none for the field of a record, whose name starts with no digit.
fn tuple_place(name: &str) -> Option<u32> {
    name.parse().ok()
}

// The field a body reads of the row it is given and nothing else, `l.price` of `l`: one that is no person's, whose
// forgotten value the code says nothing of.
fn row_field<'e>(item: &str, body: &'e Expr) -> Option<&'e str> {
    match &body.kind {
        ExprKind::Field { a, name, blank: None, .. }
            if matches!(&a.kind, ExprKind::Name(held) if held == item) && tuple_place(name).is_none() =>
        {
            Some(name)
        }
        _ => None,
    }
}

/// A function: its operations, and how many names its frame has, the first its parameters.
pub(crate) struct Func {
    pub(crate) name: String,
    pub(crate) ops: Vec<Op>,
    pub(crate) params: usize,
    pub(crate) slots: usize,
    /// The names a condition binds, for what it guards.
    pub(crate) binds: Vec<(String, u16)>,
}

/// `t.key(args)`: the name its text is given under, the operations of each argument, and where the code goes on.
pub(crate) struct PhraseCode {
    pub(crate) key: u32,
    pub(crate) args: Vec<(usize, usize)>,
    pub(crate) after: u32,
}

/// `who in row.members as (Owner)`: the field of the relation's rows that names the row, and the roles asked.
pub(crate) struct RelationCode {
    pub(crate) by: String,
    pub(crate) roles: Option<Vec<String>>,
}

/// A record a program makes, `Order { qty: 1 }`: its name, and its fields in the order a record keeps them, each by
/// the place among the values given of the value it was given last, so a record is made without sorting its fields.
pub(crate) struct RecordCode {
    pub(crate) name: Arc<str>,
    pub(crate) fields: Vec<(Arc<str>, usize)>,
    pub(crate) given: u32,
}

/// The code of a program.
pub struct Code {
    pub(crate) funcs: Vec<Func>,
    pures: HashMap<String, usize>,
    pub(crate) consts: Vec<Value>,
    pub(crate) strs: Vec<Arc<str>>,
    // Where each text of `strs` is, so each is held once.
    str_at: HashMap<Arc<str>, u32>,
    // The names the code reads and does not make, each once, in the order it first reads them.
    globals: Vec<Arc<str>>,
    global_at: HashMap<Arc<str>, u32>,
    pub(crate) interps: Vec<Vec<Option<u32>>>,
    pub(crate) phrases: Vec<PhraseCode>,
    pub(crate) relations: Vec<RelationCode>,
    pub(crate) records: Vec<RecordCode>,
    pub(crate) sites: Vec<Site>,
    pub(crate) totals: Vec<Totalled>,
    pub(crate) reads: Vec<Read>,
    pub(crate) kinds: Vec<Option<SType>>,
    /// What tells this code from every other made in the process, by which a machine knows the code it ran last.
    pub(crate) serial: u64,
}

/// The serial of the next code made.
static SERIALS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl Code {
    /// The code of a program's pures.
    #[must_use]
    pub fn new(prog: &Program) -> Code {
        let pures: Vec<&crate::syntax::ast::Pure> = prog.pures.keys().filter_map(|name| prog.pure(name)).collect();
        Code::of_pures(
            pures
                .iter()
                .map(|pure| (pure.name.as_str(), pure.params.iter().map(|p| p.name.as_str()).collect(), &pure.body)),
        )
    }

    /// The code of pures given by their names, their parameters, and their bodies, as a window is sent those it
    /// previews.
    #[must_use]
    pub fn of_pures<'p>(pures: impl IntoIterator<Item = (&'p str, Vec<&'p str>, &'p Expr)>) -> Code {
        let mut code = Code {
            serial: SERIALS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            funcs: Vec::new(),
            pures: HashMap::new(),
            consts: Vec::new(),
            strs: Vec::new(),
            str_at: HashMap::new(),
            globals: Vec::new(),
            global_at: HashMap::new(),
            interps: Vec::new(),
            phrases: Vec::new(),
            relations: Vec::new(),
            records: Vec::new(),
            sites: Vec::new(),
            totals: Vec::new(),
            reads: Vec::new(),
            kinds: Vec::new(),
        };
        // Each pure has its place before any is compiled, so a pure calls one declared after it.
        let pures: Vec<(&str, Vec<&str>, &Expr)> = pures.into_iter().collect();
        for (at, (name, _, _)) in pures.iter().enumerate() {
            code.pures.insert((*name).to_string(), at);
            code.funcs.push(Func {
                name: (*name).to_string(),
                ops: Vec::new(),
                params: 0,
                slots: 0,
                binds: Vec::new(),
            });
        }
        for (at, (name, params, body)) in pures.iter().enumerate() {
            code.funcs[at] = code.compile(name, params, body, false);
        }
        code
    }

    /// The names the code reads and does not make, the shared state and what a server or a window gives, in the order
    /// `Global::at` counts them, so a host that keeps their values in that order finds each at once.
    #[must_use]
    pub fn globals(&self) -> &[Arc<str>] {
        &self.globals
    }

    /// The function of a pure.
    #[must_use]
    pub fn pure(&self, name: &str) -> Option<usize> {
        self.pures.get(name).copied()
    }

    /// The names a condition binds when it holds, in the order `Machine::run_bound` gives their values.
    #[must_use]
    pub fn binds(&self, func: usize) -> Vec<&str> {
        self.funcs[func].binds.iter().map(|(name, _)| name.as_str()).collect()
    }

    /// An expression as a function of the names given, in their order: its value.
    pub fn add(&mut self, expr: &Expr, params: &[&str]) -> usize {
        let func = self.compile("", params, expr, false);
        self.funcs.push(func);
        self.funcs.len() - 1
    }

    /// A condition as a function of the names given: its value, and the names it binds when it holds, `rows[id] is
    /// some(row) and row.n > 3` binds `row`, for the block it guards.
    pub fn add_bound(&mut self, expr: &Expr, params: &[&str]) -> usize {
        let func = self.compile("", params, expr, true);
        self.funcs.push(func);
        self.funcs.len() - 1
    }

    fn compile(&mut self, name: &str, params: &[&str], expr: &Expr, bound: bool) -> Func {
        let mut builder = Builder {
            code: self,
            ops: Vec::new(),
            scope: Vec::new(),
            slots: 0,
            released: std::collections::HashSet::new(),
        };
        for param in params {
            let slot = builder.slot();
            builder.scope.push(((*param).to_string(), slot));
        }
        let binds = if bound {
            let before = builder.scope.len();
            builder.cond(expr);
            builder.scope.split_off(before)
        } else {
            builder.expr(expr);
            Vec::new()
        };
        Func {
            name: name.to_string(),
            ops: builder.ops,
            params: params.len(),
            slots: usize::from(builder.slots),
            binds,
        }
    }

    fn str(&mut self, text: impl Into<String>) -> u32 {
        let text: Arc<str> = text.into().into();
        if let Some(at) = self.str_at.get(&text) {
            return *at;
        }
        let at = place(self.strs.len());
        self.strs.push(text.clone());
        self.str_at.insert(text, at);
        at
    }

    // A name the code reads, held once: its place among them.
    fn global(&mut self, name: &str) -> u32 {
        if let Some(at) = self.global_at.get(name) {
            return *at;
        }
        let name: Arc<str> = name.into();
        let at = place(self.globals.len());
        self.globals.push(name.clone());
        self.global_at.insert(name, at);
        at
    }

    // A text, held once.
    fn shared(&mut self, text: impl Into<String>) -> Arc<str> {
        let at = self.str(text);
        self.strs[at as usize].clone()
    }

    fn constant(&mut self, value: Value) -> u32 {
        self.consts.push(value);
        place(self.consts.len() - 1)
    }
}

// A place in a table, which a program never makes too many of to count in 32 bits.
fn place(at: usize) -> u32 {
    u32::try_from(at).expect("a table of the code within 32 bits")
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

struct Builder<'c> {
    code: &'c mut Code,
    ops: Vec<Op>,
    scope: Vec<(String, u16)>,
    slots: u16,
    /// The expressions a `declassify` releases, whose aggregates keep the rows they read.
    released: std::collections::HashSet<u32>,
}

impl Builder<'_> {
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
            Op::Jump(to) | Op::JumpUnless(to) | Op::AndElse(to) | Op::OrElse(to) => *to = here,
            Op::Next { exit, .. } => *exit = here,
            Op::Field { end, .. } | Op::LocalField { end, .. } => *end = here,
            Op::IfMessage { other, .. } => *other = here,
            other => unreachable!("{other:?} does not go on elsewhere"),
        }
    }

    fn slot(&mut self) -> u16 {
        self.slots += 1;
        self.slots - 1
    }

    fn local(&self, name: &str) -> Option<u16> {
        self.scope.iter().rev().find(|(known, _)| known == name).map(|(_, slot)| *slot)
    }

    fn fail(&mut self, text: impl Into<String>) {
        let text = self.code.str(text);
        self.op(Op::Fail(text));
    }

    fn push(&mut self, value: Value) {
        let at = self.code.constant(value);
        self.op(Op::Push(at));
    }

    fn site(&mut self, e: &Expr) -> u32 {
        self.code.sites.push(Site { id: e.id, span: e.span.clone() });
        place(self.code.sites.len() - 1)
    }

    fn all(&mut self, exprs: &[Expr]) -> u32 {
        for e in exprs {
            self.expr(e);
        }
        place(exprs.len())
    }

    // A condition, whose `is some(found)` names what it finds for the rest of an `and` and for what the condition
    // guards: the names it adds to the scope, which the caller takes away when what it guards ends.
    fn cond(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Is { a, pattern: Pattern::Some(name) } if !name.is_empty() => {
                self.expr(a);
                let slot = self.slot();
                self.op(Op::BindSome(slot));
                self.scope.push((name.clone(), slot));
            }
            ExprKind::Binop { op, a, b } if op == "and" => {
                self.cond(a);
                // The right side is not read when the left does not hold.
                let jump = self.op(Op::AndElse(0));
                self.cond(b);
                self.op(Op::Truth);
                self.patch(jump);
            }
            _ => self.expr(e),
        }
    }

    // A walk of the list on top begun, once it is found to be a list.
    fn walk(&mut self, word: &str) {
        let text = self.code.str(format!("{word} expects a list"));
        self.op(Op::ListOf(text));
        self.op(Op::Walk);
    }

    #[allow(clippy::too_many_lines)]
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Int(n) => match i64::try_from(*n) {
                Ok(n) => {
                    self.op(Op::Int(n));
                }
                Err(_) => self.fail(format!("{n} gives a number outside 64 bits")),
            },
            // A number the checker did not read is one of a program it refused.
            ExprKind::Literal(literal) => self.fail(format!("{} is of no kind", literal.text)),
            ExprKind::Number(value) => self.push(value.clone()),
            ExprKind::Text(text) => {
                let at = self.code.constant(Value::text(text.as_str()));
                self.op(Op::Text(at));
            }
            ExprKind::Interp(parts) => {
                let mut pieces = Vec::new();
                for part in parts {
                    match part {
                        Part::Lit(text) => pieces.push(Some(self.code.str(text.clone()))),
                        Part::Expr(hole) => {
                            self.expr(hole);
                            pieces.push(None);
                        }
                    }
                }
                self.code.interps.push(pieces);
                self.op(Op::Interp(place(self.code.interps.len() - 1)));
            }
            ExprKind::Bool(b) => self.push(Value::Bool(*b)),
            ExprKind::Money { cents, cur } => match Currency::of(cur) {
                Some(currency) => self.push(Value::Money { amount: *cents, currency }),
                None => self.fail(format!("{cur} is not a currency")),
            },
            ExprKind::None => self.push(Value::None),
            ExprKind::Name(name) => {
                if let Some(slot) = self.local(name) {
                    self.op(Op::Load(slot));
                } else {
                    let tag = tag_like(name);
                    let global = self.code.global(name);
                    self.op(Op::Name { global, tag });
                }
            }
            ExprKind::Pending(name) => {
                let name = self.code.str(name.clone());
                self.op(Op::Pending(name));
            }
            ExprKind::Refusal(name) => {
                let name = self.code.global(&format!("refusal:{name}"));
                self.op(Op::Refusal(name));
            }
            ExprKind::Offline => {
                self.op(Op::Offline);
            }
            ExprKind::Phrase { set, key, args } => {
                let key = self.code.global(&format!("t:{set}:{key}"));
                let at = place(self.code.phrases.len());
                self.code.phrases.push(PhraseCode { key, args: Vec::new(), after: 0 });
                self.op(Op::Phrase(at));
                // Each argument is worked out where its text puts it, and the code goes on past them.
                let mut ranges = Vec::new();
                for arg in args {
                    let start = self.ops.len();
                    self.expr(arg);
                    ranges.push((start, self.ops.len()));
                }
                let after = self.here();
                let phrase = &mut self.code.phrases[at as usize];
                phrase.args = ranges;
                phrase.after = after;
            }
            ExprKind::Forgotten(who) => {
                self.expr(who);
                self.op(Op::Forgotten);
            }
            ExprKind::Related { who, row, relation, roles, rows, by } => {
                let (Some(rows), Some(by)) = (rows, by) else {
                    self.fail(format!("relation {relation} is not settled"));
                    return;
                };
                self.expr(rows);
                self.expr(who);
                self.expr(row);
                self.code.relations.push(RelationCode { by: by.clone(), roles: roles.clone() });
                self.op(Op::Related(place(self.code.relations.len() - 1)));
            }
            ExprKind::Some(inner) => {
                self.expr(inner);
                self.op(Op::Some);
            }
            ExprKind::Is { a, pattern } => {
                self.expr(a);
                match pattern {
                    Pattern::None => self.op(Op::IsNone),
                    Pattern::Some(_) => self.op(Op::IsSome),
                    Pattern::Tag(name) => {
                        let name = self.code.str(name.clone());
                        self.op(Op::IsTag(name))
                    }
                };
            }
            ExprKind::If { cond, then, els } => {
                let before = self.scope.len();
                self.cond(cond);
                let to_else = self.op(Op::JumpUnless(0));
                self.expr(then);
                self.scope.truncate(before);
                let to_end = self.op(Op::Jump(0));
                self.patch(to_else);
                self.expr(els);
                self.patch(to_end);
            }
            ExprKind::Declassify { expr: inner, rows } => {
                let text = self.code.str("declassify is only available inside an effect");
                self.op(Op::Server(text));
                self.released.insert(inner.id);
                self.expr(inner);
                let site = self.site(inner);
                let rows = u32::try_from(rows.unwrap_or(crate::bounds::DECLASSIFY_ROWS)).unwrap_or(u32::MAX);
                self.op(Op::Declassify(site, rows));
            }
            ExprKind::Fold { list, init, acc, item, body } => self.fold(list, init, acc, item, body),
            ExprKind::Map { list, item, body, agg, init, by, where_ } => {
                self.map(e, list, item, body, *agg, init.as_deref(), by.as_deref(), where_.as_deref());
            }
            ExprKind::Unop { op, a } => {
                self.expr(a);
                self.op(match op {
                    Unop::Not => Op::Not,
                    Unop::Neg => Op::One(OneOp::Neg),
                    Unop::Bits => Op::One(OneOp::Not),
                });
            }
            ExprKind::Binop { op, a, b } => match op.as_str() {
                "and" => {
                    let before = self.scope.len();
                    self.cond(e);
                    self.scope.truncate(before);
                }
                // `or` stops at the first side that holds, so the other side is not read.
                "or" => {
                    self.expr(a);
                    let jump = self.op(Op::OrElse(0));
                    self.expr(b);
                    self.op(Op::Truth);
                    self.patch(jump);
                }
                _ => {
                    self.expr(a);
                    self.expr(b);
                    if let Some(bin) = Bin::of(op) {
                        self.op(Op::Bin(bin));
                    } else {
                        self.fail(format!("cannot {op} these"));
                    }
                }
            },
            ExprKind::Field { a, name, .. } if let Some(at) = tuple_place(name) => {
                self.expr(a);
                self.op(Op::Place(at));
            }
            ExprKind::Field { a, name, blank, .. } => {
                let name = self.code.str(name.clone());
                let local = match &a.kind {
                    ExprKind::Name(local) => self.local(local),
                    _ => None,
                };
                let at = if let Some(slot) = local {
                    self.op(Op::LocalField { slot, name, blank: blank.is_some(), end: 0 })
                } else {
                    self.expr(a);
                    self.op(Op::Field { name, blank: blank.is_some(), end: 0 })
                };
                if let Some(blank) = blank {
                    self.expr(blank);
                }
                self.patch(at);
            }
            ExprKind::Index { a, i } => {
                self.expr(a);
                self.expr(i);
                self.op(Op::Index);
            }
            ExprKind::List(items) => {
                let n = self.all(items);
                self.op(Op::List(n));
            }
            ExprKind::Tuple(items) => {
                let n = self.all(items);
                self.op(Op::Tuple(n));
            }
            ExprKind::Entries(entries) => {
                for (key, value) in entries {
                    self.expr(key);
                    self.expr(value);
                }
                self.op(Op::Entries(place(entries.len())));
            }
            ExprKind::Currency { a, cur } => {
                self.expr(a);
                if let Some(currency) = Currency::of(cur) {
                    self.op(Op::Currency(currency));
                } else {
                    self.fail(format!("{cur} is not a currency"));
                }
            }
            ExprKind::Record { name, fields } => {
                let mut order: Vec<(Arc<str>, usize)> = Vec::new();
                for (given, field) in fields.iter().enumerate() {
                    self.expr(&field.value);
                    // A field written twice holds what it was given last.
                    let field = self.code.shared(field.name.clone());
                    match order.iter_mut().find(|(known, _)| *known == field) {
                        Some(held) => held.1 = given,
                        None => order.push((field, given)),
                    }
                }
                order.sort_by(|a, b| crate::text::order(&a.0, &b.0));
                let name = self.code.shared(name.clone());
                self.code.records.push(RecordCode { name, fields: order, given: place(fields.len()) });
                self.op(Op::Record(place(self.code.records.len() - 1)));
            }
            ExprKind::Call { name, args, .. } => self.call(name, args),
            ExprKind::Preview { name, args } => {
                let n = self.all(args);
                if let Some(func) = self.code.pure(name) {
                    self.op(Op::Call { func: place(func), n });
                } else {
                    self.fail(format!("unknown pure {name}"));
                }
            }
            ExprKind::Method { recv, name, args, kind, purpose, .. } => {
                self.method(recv, name, args, kind.as_deref(), purpose.is_some());
            }
        }
    }

    fn fold(&mut self, list: &Expr, init: &Expr, acc: &str, item: &str, body: &Expr) {
        self.expr(list);
        self.walk("fold");
        self.expr(init);
        let carried = self.slot();
        self.op(Op::Store(carried));
        let each = self.slot();
        let before = self.scope.len();
        self.scope.push((acc.to_string(), carried));
        self.scope.push((item.to_string(), each));
        let top = self.here();
        let next = self.op(Op::Next { item: each, exit: 0 });
        self.expr(body);
        self.op(Op::Store(carried));
        self.op(Op::Jump(top));
        self.patch(next);
        self.scope.truncate(before);
        self.op(Op::Load(carried));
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
    ) {
        // A count, or a sum from a start the program writes, that no `declassify` releases keeps no rows: it is worked
        // out as the rows go by, in their order, with the start first as the first build adds it.
        let start = match init {
            None => Some(Value::Int(0)),
            Some(Expr { kind: ExprKind::Int(n), .. }) => i64::try_from(*n).ok().map(Value::Int),
            Some(Expr { kind: ExprKind::Number(value), .. }) => Some(value.clone()),
            Some(Expr { kind: ExprKind::Money { cents, cur }, .. }) => {
                Currency::of(cur).map(|currency| Value::Money { amount: *cents, currency })
            }
            Some(_) => None,
        };
        let streamed = match agg {
            _ if self.released.contains(&e.id) => None,
            Some(Aggregate::Count) => Some((Value::Int(0), false)),
            Some(Aggregate::Sum) => start.map(|start| (start, true)),
            _ => None,
        };
        if let Some((start, sum)) = streamed {
            self.streamed(list, item, body, where_, start, sum);
            return;
        }
        if agg.is_none()
            && where_.is_none()
            && let Some(name) = row_field(item, body)
        {
            self.expr(list);
            let text = self.code.str("map expects a list".to_string());
            self.op(Op::ListOf(text));
            let name = self.code.str(name.to_string());
            self.op(Op::FieldsOf(name));
            return;
        }
        self.expr(list);
        self.walk("map");
        self.op(Op::Gather);
        let each = self.slot();
        self.scope.push((item.to_string(), each));
        let top = self.here();
        let next = self.op(Op::Next { item: each, exit: 0 });
        if let Some(where_) = where_ {
            self.expr(where_);
            self.op(Op::JumpUnless(top));
        }
        self.expr(body);
        // A map of values keeps no rows: only `first` and `last`, and an aggregate a `declassify` reads, need them.
        self.op(if agg.is_none() { Op::KeepValue } else { Op::Keep(each) });
        self.op(Op::Jump(top));
        self.patch(next);
        self.scope.pop();
        let totalled = |builder: &mut Builder, mean: bool| {
            let collection = name_of(list);
            builder.code.totals.push(Totalled { site: Site { id: e.id, span: e.span.clone() }, collection, mean });
            builder.op(Op::Totalled(place(builder.code.totals.len() - 1)));
        };
        match agg {
            None => {
                self.op(Op::Gathered);
            }
            Some(agg @ (Aggregate::First | Aggregate::Last)) => {
                let by = by.map_or(NO_FIELD, |by| self.code.str(by.to_string()));
                self.op(Op::Choose { last: agg == Aggregate::Last, by });
            }
            Some(Aggregate::Count) => {
                totalled(self, false);
                self.op(Op::Count);
            }
            Some(Aggregate::Mean) => {
                totalled(self, true);
                self.op(Op::Mean);
            }
            Some(Aggregate::Sum) => {
                totalled(self, false);
                match init {
                    Some(init) => self.expr(init),
                    None => self.push(Value::Int(0)),
                }
                self.op(Op::Sum);
            }
        }
    }

    // A count or a sum worked out as the rows go by: the total kept in a name of the frame, from its start.
    fn streamed(&mut self, list: &Expr, item: &str, body: &Expr, where_: Option<&Expr>, start: Value, sum: bool) {
        if where_.is_none()
            && let Some(name) = row_field(item, body)
        {
            self.expr(list);
            let text = self.code.str("map expects a list".to_string());
            self.op(Op::ListOf(text));
            self.push(start);
            let name = self.code.str(name.to_string());
            self.op(Op::FieldTotal { name, sum });
            return;
        }
        self.expr(list);
        self.walk("map");
        let total = self.slot();
        self.push(start);
        self.op(Op::Store(total));
        let each = self.slot();
        self.scope.push((item.to_string(), each));
        let top = self.here();
        let next = self.op(Op::Next { item: each, exit: 0 });
        if let Some(where_) = where_ {
            self.expr(where_);
            self.op(Op::JumpUnless(top));
        }
        self.expr(body);
        self.op(if sum { Op::AddTo(total) } else { Op::Tally(total) });
        self.op(Op::Jump(top));
        self.patch(next);
        self.scope.pop();
        self.op(Op::Load(total));
    }

    fn call(&mut self, name: &str, args: &[Expr]) {
        // A message is the program's to say, and is asked first.
        let text = self.code.str(name.to_string());
        let check = self.op(Op::IfMessage { name: text, other: 0 });
        let n = self.all(args);
        self.op(Op::Message { name: text, n });
        let to_end = self.op(Op::Jump(0));
        self.patch(check);
        match (name, args) {
            ("min" | "max", [a, b]) => {
                self.expr(a);
                self.expr(b);
                self.op(Op::Least(name == "min"));
            }
            ("append", [list, item]) => {
                self.expr(list);
                let text = self.code.str("append expects a list");
                self.op(Op::ListOf(text));
                self.expr(item);
                self.op(Op::Append);
            }
            _ => {
                let n = self.all(args);
                if let Some(func) = self.code.pure(name) {
                    self.op(Op::Call { func: place(func), n });
                } else {
                    self.fail(format!("{name} is not a value expression"));
                }
            }
        }
        self.patch(to_end);
    }

    fn method(&mut self, recv: &Expr, name: &str, args: &[Expr], kind: Option<&SType>, personal: bool) {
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
            self.expr(recv);
            let n = self.all(&args[1..]);
            let sql = self.code.str(sql.clone());
            self.code.reads.push(Read { kind: kind.name.clone(), one: name == "one", personal });
            let read = place(self.code.reads.len() - 1);
            self.op(Op::Query { sql, read, n });
            return;
        }
        if matches!(name, "ask" | "get" | "post") && recv_name.is_some() {
            self.expr(recv);
            let text = self.code.str(unknown);
            self.op(Op::SecretOr(text));
            let text = self.code.str(format!("{name} is only available on the server"));
            self.op(Op::Server(text));
            let n = self.all(args);
            let method = self.code.str(name.to_string());
            self.code.kinds.push(kind.cloned());
            let kind = place(self.code.kinds.len() - 1);
            self.op(Op::Outside { method, kind, n, personal });
            return;
        }
        // A kind of number asked of one value, unless a name of the body is called as the kind is.
        if let [value] = args
            && let Some(kind) = recv_name.filter(|name| self.local(name).is_none()).and_then(Number::of)
            && let Some(asks) = Asks::of(name)
        {
            self.expr(value);
            self.op(Op::OfKind { kind, asks });
            return;
        }
        if let Some(make) = recv_name.filter(|name| self.local(name).is_none()).and_then(|kind| Make::of(kind, name)) {
            let n = u8::try_from(self.all(args)).expect("a kind is made of few arguments");
            let name = self.code.str(unknown);
            self.op(Op::Make { make, n, name });
            return;
        }
        match (name, args, recv_name) {
            ("verify", [text], _) => {
                self.expr(recv);
                self.expr(text);
                self.op(Op::Verify);
            }
            ("new", [], Some("Id")) => {
                self.op(Op::IdNew);
            }
            ("parse", [text], Some("Id")) => {
                self.expr(text);
                self.op(Op::IdParse);
            }
            ("short", [], _) => {
                self.expr(recv);
                self.op(Op::Short);
            }
            _ => {
                if let Some(lib) = Lib::of(name) {
                    self.expr(recv);
                    let n = u8::try_from(self.all(args)).expect("a method of the library has few arguments");
                    let name = self.code.str(unknown);
                    self.op(Op::Library { lib, n, name });
                } else if name == "contains" && args.len() == 1 {
                    self.expr(recv);
                    self.expr(&args[0]);
                    self.op(Op::Contains);
                } else if name == "of" && args.len() == 1 {
                    self.expr(recv);
                    self.expr(&args[0]);
                    self.op(Op::Of);
                } else {
                    self.fail(unknown);
                }
            }
        }
    }
}
