//! The code of the virtual machine: each pure of a program, and each expression asked of it, compiled once to a
//! function (`build`), a list of operations whose values are in the places of the function's frame. An operation reads
//! its operands where they are, a name, a field of one, a number the program writes, the row a loop is at, and writes
//! one place, so nothing is copied only to be read. The names a function does not make, the shared state and what the
//! server or the window gives, it reads by their names (`Names`).

use super::build::{Builder, Whole, small};
use super::constants::{Constants, With};
use super::data::Make;
use super::library::{Asks, Bin, Lib};
use super::lists::Keyed;
use super::stopped::{Line, Within};
use super::texts::Matching;
use super::{Read, Site, Totalled};
use crate::check::program::Program;
use crate::check::walk::walk_expr;
use crate::pattern::Pattern;
use crate::signature::Algorithm;
use crate::syntax::ast::{Expr, ExprKind};
use crate::value::json::Reads;
use crate::value::number::{Number, OneOp};
use crate::value::{Currency, Value};
use crate::zones::Zone;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Where an operation reads a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Src {
    /// A place of the frame.
    Slot(u16),
    /// A place of the frame no operation reads after this one (`live`), whose value is the operation's to take.
    Take(u16),
    /// A constant.
    Const(u32),
    /// The row a loop of the function is at, by how deep the loop is among them.
    Row(u16),
    /// A field of a place of the frame, by its place among the fields the code reads.
    Of(u16, u32),
    /// A field of the row a loop is at, by how deep the loop is, and the field as for a place.
    OfRow(u16, u32),
}

/// What a value is asked to be.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Shape {
    /// None, or sealed.
    None,
    /// Some.
    Some,
    /// Ok.
    Ok,
    /// Err.
    Err,
    /// The tag of the name.
    Tag(u32),
}

/// An operation. `dst` is the place of the frame it writes; the other numbers are places in the code's tables, a
/// function's frame, or its operations.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Op {
    /// A value, to a place.
    Move { dst: u16, src: Src },
    /// A text with holes.
    Interp { dst: u16, onto: Src, at: u32 },
    /// A name the code does not make, by its place among the code's names; `tag` when it may be a tag, `Paid` or
    /// `orders.Paid`.
    Name { dst: u16, global: u32, tag: bool },
    /// `pending name`, of the calls given the `n` values from `first` before others.
    Pending { dst: u16, name: u32, first: u16, n: u16 },
    /// `refusal name`, of the calls given the `n` values from `first` before others.
    Refusal { dst: u16, name: u32, first: u16, n: u16 },
    /// `offline`.
    Offline { dst: u16 },
    /// The rows a window holds by a name that starts with this one, a text of the code's, and says the values in places
    /// one after another; none when it holds none by it yet.
    Rows { dst: u16, name: u32, first: u16, n: u16 },
    /// `t.key(args)`; its arguments are worked out as its text asks for them.
    Phrase { dst: u16, at: u32 },
    /// `forgotten who`.
    Forgotten { dst: u16, who: Src },
    /// `who in row.members`, of the rows, the person, and the row in places one after another.
    Related { dst: u16, at: u32, first: u16 },
    /// `some(value)`.
    Some { dst: u16, src: Src },
    /// A tag with the values in places one after another, which it holds; `nests` when one of them may hold another of
    /// its enum, however far in, so that how deep it nests is the program's to say as it runs.
    Held { dst: u16, tag: u32, first: u16, n: u16, nests: bool },
    /// `ok(value)`.
    Ok { dst: u16, src: Src },
    /// `err(value)`.
    Err { dst: u16, src: Src },
    /// Whether a value is of a shape.
    Is { dst: u16, src: Src, shape: Shape },
    /// On at the place when a value is not of a shape.
    UnlessIs { src: Src, shape: Shape, to: u32 },
    /// What a value that is some, or ok, holds, to a place; on at `to` when it is not, with the value where it was.
    BindSome { dst: u16, src: Src, to: u32 },
    /// The mistake a value that is err holds, to a place; on at `to` when it is not.
    BindErr { dst: u16, src: Src, to: u32 },
    /// What a value of a tag holds, to places one after another; on at `to` when it is of another, with the value where
    /// it was.
    BindHeld { src: Src, at: u32, first: u16, to: u32 },
    /// What a list or a map has at a key, to a place; on at `to` when it has nothing there: `rows[id] is some(row)`,
    /// which makes no `Option`.
    BindAt { dst: u16, held: Src, key: Src, to: u32 },
    /// On to the next row of a walk around the innermost, so many from the outermost, or elsewhere when it has none.
    Along { walk: u16, to: u32 },
    /// On at the place.
    Jump(u32),
    /// On at the place when the value does not hold.
    Unless { src: Src, to: u32 },
    /// On at the place when the value holds.
    When { src: Src, to: u32 },
    /// On at the place when the operator of two values does not hold.
    UnlessBin { op: Bin, a: Src, b: Src, to: u32 },
    /// Whether the value holds, or does not when `not`.
    Truth { dst: u16, src: Src, not: bool },
    /// `-` or `~`.
    One { dst: u16, op: OneOp, src: Src },
    /// An operator of two values.
    Bin { dst: u16, op: Bin, a: Src, b: Src },
    /// The same of two values in places of the frame, the first the operation's to take when `taken`. This, and the three
    /// after it, are written last, in the place of the others (`direct`).
    MathOf { dst: u16, op: Bin, a: u16, b: u16, taken: bool },
    /// The same of a value in a place and a constant.
    MathBy { dst: u16, op: Bin, a: u16, by: u32, taken: bool },
    /// On at the place when the operator of two values in places does not hold.
    UnlessOf { op: Bin, a: u16, b: u16, to: u32 },
    /// The same of a value in a place and a constant.
    UnlessBy { op: Bin, a: u16, by: u32, to: u32 },
    /// Stops with the text when the code does not run on the server.
    Server(u32),
    /// `declassify` of a value, worked out at the site, of at least so many rows.
    Declassify { dst: u16, src: Src, site: u32, rows: u32 },
    /// A field of a value, by its place among the fields the code reads.
    FieldOf { dst: u16, src: Src, field: u32 },
    /// A field of a value, and on at `to`; the code that follows says what it reads as when it is forgotten.
    FieldOr { dst: u16, src: Src, field: u32, to: u32 },
    /// A list, a map, or bytes, at a key or a place, as an `Option`.
    Index { dst: u16, held: Src, key: Src },
    /// A list of the values in places one after another.
    List { dst: u16, first: u16, n: u16 },
    /// An amount in the currency.
    Currency { dst: u16, src: Src, currency: Currency },
    /// A record of the values in places one after another.
    Record { dst: u16, at: u32, first: u16 },
    /// The record `of` with the values in places one after another in some of its fields, `Order { ..order, total: 3 }`:
    /// changed where it is when nothing else holds it.
    Copy { dst: u16, of: Src, at: u32, first: u16 },
    /// On at `other` when the name is not a message's.
    IfMessage { name: u32, other: u32 },
    /// A message of the values in places one after another.
    Message { dst: u16, name: u32, first: u16, n: u16 },
    /// `min`, when `min`, or `max` of two values.
    Least { dst: u16, a: Src, b: Src, min: bool },
    /// Stops with the text when the value is not a list.
    ListOf { src: Src, text: u32 },
    /// `append` of a list and a value.
    Append { dst: u16, list: Src, item: Src },
    /// A pure, of the values in places one after another, which are the first of its own frame.
    Call { dst: u16, func: u32, first: u16, n: u16 },
    /// A function: one of the code, with the values in places one after another, which it holds.
    Closure { dst: u16, func: u32, first: u16, n: u16 },
    /// The value of an expression that is worked out once, by its place in `Code::once`.
    Once { dst: u16, at: u32 },
    /// What a function gives of the values in places one after another, as `Call`; those it holds go after them.
    Apply { dst: u16, func: Src, first: u16, n: u16 },
    /// The end of a part of a function that is run by itself, an argument of a text.
    End,
    /// The value a function gives, and its end.
    Return(Src),
    /// The value a `?` ends an effect with.
    Gave(Src),
    /// So many of the innermost walks, and of the maps being gathered, left before their end.
    Leave { walks: u16, gathers: u16 },
    /// Before a loop each of whose rows asks another system by itself: a row whose ask has no answer yet is left
    /// where it asks, and the loop goes on at `to` with the row after it, so what the rows ask goes together.
    Tried { to: u32 },
    /// After that loop: when a row was left, the run waits here for the answers.
    TriedAll,
    /// Stops with the text.
    Fail(u32),
    /// A query of a database, of the database and the parameters in places one after another.
    Query { dst: u16, at: u32, first: u16, n: u16 },
    /// Stops with the text when the value is not a secret.
    SecretOr { src: Src, text: u32 },
    /// A model or a service, of it and the values in places one after another.
    Outside { dst: u16, at: u32, first: u16, n: u16 },
    /// How many times a model or a service was asked something, of what it was asked with in places one after another.
    Asked { dst: u16, at: u32, first: u16, n: u16 },
    /// `secret.verify(text)`.
    Verify { dst: u16, secret: Src, text: Src },
    /// `key.verify(message, signature, "ed25519")`, of the key, the message, and the signature in three places.
    Signed { dst: u16, first: u16, by: Algorithm },
    /// `Id.new()`.
    IdNew { dst: u16 },
    /// `Id.parse(text)`.
    IdParse { dst: u16, src: Src },
    /// `Json.read[Order](text)`, a text of JSON read as a kind.
    ReadJson { dst: u16, src: Src, at: u32 },
    /// `Json.write(value)`.
    WriteJson { dst: u16, src: Src },
    /// `K.of(x)`, `K.holds(x)`, `K.parse(text)`, and `K.wrap(x)`, of a kind of number.
    OfKind { dst: u16, kind: Number, asks: Asks, src: Src },
    /// What a kind makes of the values in places one after another, `Date.of(2026, 12, 25)`; stops with the text when
    /// it makes none.
    Make { dst: u16, make: Make, first: u16, n: u8, name: u32 },
    /// A tuple of the values in places one after another.
    Tuple { dst: u16, first: u16, n: u16 },
    /// A map of `n` values in places one after another, each key and its value after it.
    Entries { dst: u16, first: u16, n: u16 },
    /// What a tuple holds at a place, and what an Option of one does.
    Place { dst: u16, src: Src, at: u32 },
    /// `id.short()`.
    Short { dst: u16, src: Src },
    /// A method of the library, of the values in places one after another; stops with the name when the value is not of
    /// its kind.
    Library { dst: u16, recv: Src, lib: Lib, first: u16, n: u8, name: u32 },
    /// `at.in_zone("Europe/Rome")`, of a zone the program writes, which is looked up once, as it is compiled.
    InZone { dst: u16, src: Src, zone: Zone },
    /// `text.contains(part)`.
    Contains { dst: u16, whole: Src, part: Src },
    /// What a pattern is asked of a text, with what a `Replace` puts in place of each match in the place `with`.
    Match { dst: u16, src: Src, at: u32, asks: Matching, with: u16 },
    /// The text of what was between the matches of a pattern, and of the values kept between each two.
    Woven { dst: u16, apart: Src },
    /// `of`, the times a name is among the names.
    Of { dst: u16, names: Src, name: Src },
    /// The rows a list keeps under what a field of theirs holds, to a place, when they are fewer than those the place
    /// has: what a walk goes over in place of every row (`List::kept_under`).
    Under { found: u16, list: Src, field: u32, key: Src },
    /// A walk of a list begun, the innermost; stops with the text when it is not one.
    Walk { src: Src, text: u32 },
    /// The innermost walk, which has not begun, put past so many of its rows.
    SkipRows { many: Src },
    /// On to the next row of the innermost walk, and on at `top` for as many steps (`cost`), or, when there is none, the
    /// walk ended.
    Next { top: u32, steps: u32 },
    /// The next number of a loop over numbers, to the place of the one it is at, and on at `top` for as many steps, or,
    /// when it is `to`, the loop ended.
    UpTo { item: u16, to: Src, top: u32, steps: u32 },
    /// Back to the start of a loop that a condition ends, for as many steps.
    Loop { top: u32, steps: u32 },
    /// The whole numbers from one to the one before another, as a list.
    Range { dst: u16, from: Src, to: Src },
    /// The rows and values of a map begin.
    Gather,
    /// The row the innermost walk is at and a value are kept.
    Keep(Src),
    /// A value is kept, without its row.
    KeepValue(Src),
    /// A value is kept, with its key.
    KeepBy { key: Src, value: Src },
    /// The values kept, as a list.
    Gathered { dst: u16 },
    /// What is made of the values kept with their keys, or with none, where each is its own.
    Settled { dst: u16, how: Keyed },
    /// The values kept, each under the key of a map at the place it was made of.
    Valued { dst: u16, map: Src },
    /// A value in the place of the one kept, with what it goes by in the next, when it goes before it, or after it for the
    /// `last`. One whose key was forgotten comes after every one that has one.
    Best { kept: u16, value: Src, key: Src, last: bool },
    /// The value `Best` kept, if there was one.
    Kept { dst: u16, kept: u16 },
    /// The rows kept are told to the hooks as an aggregate's.
    Totalled(u32),
    /// How many of the values kept hold.
    Count { dst: u16 },
    /// The mean of the values kept.
    Mean { dst: u16 },
    /// The values kept, added to the start.
    Sum { dst: u16, start: Src },
    /// One more in the count kept in a place when the value holds.
    Tally { total: u16, src: Src },
    /// A value added to the total kept in a place.
    AddTo { total: u16, src: Src },
    /// A count of the rows of a list whose field holds, or a sum of their field from the constant `start`, worked out in
    /// one step over the rows as the list keeps them: a `count` or a `sum` whose function reads a field of the row and
    /// nothing else, as most do, or that is given none, which then costs no step of the machine for each row.
    FieldTotal { dst: u16, list: Src, start: u32, field: u32, sum: bool },
    /// The field of each row of a list, as a list, in one step: a `map` whose function reads a field of the row and nothing
    /// else.
    FieldsOf { dst: u16, list: Src, field: u32 },
}

/// No field: the values themselves.
pub(crate) const NO_FIELD: u32 = u32::MAX;

/// A function: its operations, and how many places its frame has, the first its parameters.
pub(crate) struct Func {
    pub(crate) ops: Vec<Op>,
    pub(crate) params: usize,
    pub(crate) slots: usize,
    /// How many steps a call of it takes for what its lines do (`cost`).
    pub(crate) enters: u32,
    /// The names a condition binds, for what it guards.
    pub(crate) binds: Vec<(String, u16)>,
    /// The line each operation was written on, said when a run stops (`stopped`).
    pub(crate) lines: Vec<Line>,
}

/// A part of a text with holes: what it writes, or a value it shows.
pub(crate) enum Piece {
    Lit(u32),
    Hole(Src),
}

/// `t.key(args)`: the name its text is given under, where the operations of each argument start, which leave its value in
/// `arg`, and where the code goes on.
pub(crate) struct PhraseCode {
    pub(crate) key: u32,
    pub(crate) args: Vec<usize>,
    pub(crate) arg: u16,
    pub(crate) after: u32,
}

/// `who in row.members as (Owner)`: the field of the relation's rows that names the row, and the roles asked.
pub(crate) struct RelationCode {
    pub(crate) by: String,
    pub(crate) roles: Option<Vec<String>>,
}

/// A record a program makes, `Order { qty: 1 }`: its name, and its fields in the order a record keeps them, each by
/// the place among the values given of the value it was given last, so a record is made without sorting its fields; and
/// whether one of its kind may hold another of it, however far in, as a tree does, so that how deep it nests is the
/// program's to say as it runs.
pub(crate) struct RecordCode {
    pub(crate) name: Arc<str>,
    pub(crate) fields: Vec<(Arc<str>, usize)>,
    pub(crate) given: u16,
    pub(crate) nests: bool,
}

/// A record written from another: the record, whose fields are the ones said, each by its place among the values given,
/// and then the others, each after those; and the code that reads each of the others.
pub(crate) struct CopyCode {
    pub(crate) made: RecordCode,
    pub(crate) rest: Vec<u32>,
}

/// A tag whose values a condition names: its name, and how many it holds.
pub(crate) struct HeldCode {
    pub(crate) tag: u32,
    pub(crate) n: u16,
}

/// A query: its SQL, and what its rows are read as.
pub(crate) struct QueryCode {
    pub(crate) sql: u32,
    pub(crate) read: Read,
}

/// A model or a service asked: the method, how the JSON of its answer is read as the kind that the call names, and
/// whether it is sent a person's data.
pub(crate) struct OutsideCode {
    pub(crate) method: u32,
    pub(crate) reads: Option<Arc<Reads>>,
    pub(crate) personal: bool,
}

/// What a test says a model or a service was asked: the system, the method, and whether each value it was asked with is
/// said, or may be any.
pub(crate) struct AskedCode {
    pub(crate) system: u32,
    pub(crate) method: u32,
    pub(crate) said: Vec<bool>,
}

/// A pure whose body is small, which is written where it is called.
pub(super) struct Small {
    pub(super) params: Vec<String>,
    pub(super) body: Expr,
}

/// The code of a program.
pub struct Code {
    pub(crate) funcs: Vec<Func>,
    // The small pures, each by its function.
    small: HashMap<usize, Arc<Small>>,
    pures: HashMap<String, usize>,
    // The constants, each by its function: where its value is among `consts`. And what each pure that takes nothing came
    // to when it was run with nothing outside it (`constants`).
    constants: HashMap<usize, u32>,
    pub(super) alone: Arc<Constants>,
    pub(crate) consts: Vec<Value>,
    // Where each whole number and each truth of `consts` is.
    const_at: HashMap<(u8, i64), u32>,
    pub(crate) strs: Vec<Arc<str>>,
    // Where each text of `strs` is, so each is held once.
    str_at: HashMap<Arc<str>, u32>,
    // The names the code reads and does not make, each once, in the order it first reads them.
    globals: Vec<Arc<str>>,
    global_at: HashMap<Arc<str>, u32>,
    // The names of the messages of the program, which a call of one of them may be of.
    pub(super) messages: HashSet<String>,
    // The tags of the program, which are read as the constants they are; none when they are not known.
    pub(super) tags: HashSet<String>,
    // The kinds of record whose rows may hold others of their kind, and the tags that may hold others of their enum;
    // none when they are not known, and any may.
    nests: Option<HashSet<String>>,
    // The name of each field the code reads somewhere. Each place in the code that reads one has its own, so the machine
    // keeps where it found it there.
    pub(crate) fields: Vec<u32>,
    pub(crate) interps: Vec<Vec<Piece>>,
    pub(crate) phrases: Vec<PhraseCode>,
    pub(crate) relations: Vec<RelationCode>,
    pub(crate) records: Vec<RecordCode>,
    pub(crate) copies: Vec<CopyCode>,
    pub(crate) patterns: Vec<Pattern>,
    pub(crate) helds: Vec<HeldCode>,
    pub(crate) sites: Vec<Site>,
    pub(crate) totals: Vec<Totalled>,
    pub(crate) queries: Vec<QueryCode>,
    pub(crate) outside: Vec<OutsideCode>,
    pub(crate) asked: Vec<AskedCode>,
    pub(crate) reads: Vec<Arc<Reads>>,
    // The functions of the expressions that are worked out once, and where that of each number is.
    pub(crate) once: Vec<u32>,
    once_at: HashMap<u32, u32>,
    // What the lines of the code are written in, each once (`stopped`).
    pub(super) withins: Vec<Within>,
    pub(super) within_at: HashMap<Within, u32>,
    /// What tells this code from every other made in the process, by which a machine knows the code it ran last.
    pub(crate) serial: u64,
}

/// What a program says of its kinds that its pures are compiled with: what is given pures and not their program, a
/// window or the engine of a page, is told it, and its code is then the code the program's own is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kinds {
    /// The tags a name may be, those of the enums.
    pub tags: HashSet<String>,
    /// The records that may hold another of their kind, in a field or in what a field holds, however far in, and the
    /// tags of the enums that may. None when it is not told, and each is then taken for one that may: how deep what
    /// is made of it nests is found each time, which takes steps a program that knows its kinds does not take.
    pub nests: Option<HashSet<String>>,
    /// The version of each record that is not at its first, which one made of it says.
    pub versions: HashMap<String, i64>,
}

impl Kinds {
    /// What a program says of its kinds, for the code of these expressions of it, bodies of its pures among them: of
    /// the tags they name, of the records and the tags they write, and of the records they read JSON as.
    #[must_use]
    pub fn of<'e>(prog: &Program, exprs: impl IntoIterator<Item = &'e Expr>) -> Kinds {
        let (mut tags, mut made, mut read) = (HashSet::new(), HashSet::new(), HashSet::new());
        for expr in exprs {
            walk_expr(expr, &mut |inside| match &inside.kind {
                ExprKind::Name(name) if prog.tags.contains(name) => {
                    tags.insert(name.clone());
                }
                ExprKind::Record { name, .. } | ExprKind::Tag { name, .. } => {
                    made.insert(name.clone());
                }
                // What JSON is read as is made of each record it may hold.
                ExprKind::Method { reads: Some(reads), .. } => {
                    read.extend(reads.named.iter().map(|one| one.name.to_string()));
                }
                _ => {}
            });
        }
        let mut nests = nesting(prog);
        nests.retain(|name| made.contains(name));
        let changed = prog.version.iter().filter(|(_, version)| **version > 1);
        let versions = changed.filter(|(record, _)| made.contains(*record) || read.contains(*record));
        Kinds {
            tags,
            nests: Some(nests),
            versions: versions.map(|(record, version)| (record.clone(), *version)).collect(),
        }
    }
}

/// The serial of the next code made.
static SERIALS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl Code {
    /// The code of a program's pures.
    #[must_use]
    pub fn new(prog: &Program) -> Code {
        let pures: Vec<&crate::syntax::ast::Pure> = prog.pures.keys().filter_map(|name| prog.pure(name)).collect();
        let code = Code::made(
            pures
                .iter()
                .map(|pure| (pure.name.as_str(), pure.params.iter().map(|p| p.name.as_str()).collect(), &pure.body)),
            prog.messages.keys().map(str::to_string).collect(),
            prog.tags.keys().map(str::to_string).collect(),
            Some(nesting(prog)),
            With { versions: Some(&prog.version), known: prog.constants.get().cloned() },
        );
        // What the constants are is the same for every code of the program, so the next one made works none out.
        prog.constants.get_or_init(|| code.alone.clone());
        code
    }

    /// The code of pures given by their names, their parameters, and their bodies, as a window is sent those it
    /// previews, of a program that says this of its kinds.
    #[must_use]
    pub fn of_pures<'p>(pures: impl IntoIterator<Item = (&'p str, Vec<&'p str>, &'p Expr)>, kinds: &Kinds) -> Code {
        let with = With { versions: Some(&kinds.versions), known: None };
        Code::made(pures, HashSet::new(), kinds.tags.clone(), kinds.nests.clone(), with)
    }

    fn made<'p>(
        pures: impl IntoIterator<Item = (&'p str, Vec<&'p str>, &'p Expr)>,
        messages: HashSet<String>,
        tags: HashSet<String>,
        nests: Option<HashSet<String>>,
        with: With<'_>,
    ) -> Code {
        let mut code = Code {
            serial: SERIALS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            funcs: Vec::new(),
            small: HashMap::new(),
            pures: HashMap::new(),
            constants: HashMap::new(),
            alone: Arc::default(),
            consts: Vec::new(),
            const_at: HashMap::new(),
            strs: Vec::new(),
            str_at: HashMap::new(),
            globals: Vec::new(),
            global_at: HashMap::new(),
            messages,
            tags,
            nests,
            fields: Vec::new(),
            interps: Vec::new(),
            phrases: Vec::new(),
            relations: Vec::new(),
            records: Vec::new(),
            copies: Vec::new(),
            patterns: Vec::new(),
            helds: Vec::new(),
            sites: Vec::new(),
            totals: Vec::new(),
            queries: Vec::new(),
            outside: Vec::new(),
            asked: Vec::new(),
            reads: Vec::new(),
            once: Vec::new(),
            once_at: HashMap::new(),
            withins: Vec::new(),
            within_at: HashMap::new(),
        };
        // Each pure has its place before any is compiled, so a pure calls itself, and one declared after it.
        let pures: Vec<(&str, Vec<&str>, &Expr)> = pures.into_iter().collect();
        for (at, (name, params, body)) in pures.iter().enumerate() {
            code.pures.insert((*name).to_string(), at);
            code.funcs.push(Func {
                ops: Vec::new(),
                params: 0,
                slots: 0,
                enters: 0,
                binds: Vec::new(),
                lines: Vec::new(),
            });
            if small(body) {
                let params = params.iter().map(|param| (*param).to_string()).collect();
                code.small.insert(at, Arc::new(Small { params, body: (*body).clone() }));
            }
        }
        code.compile_pures(&pures, with);
        code
    }

    /// What each pure that takes nothing came to when it was run with nothing outside it, by its name: its value, when it
    /// is a constant, or why it stops whenever it is called.
    #[must_use]
    pub fn alone(&self) -> &Constants {
        &self.alone
    }

    // A pure is a constant of this value, which each call of it compiled from now on reads.
    pub(super) fn keep_constant(&mut self, func: usize, value: Value) {
        let at = self.constant(value);
        self.constants.insert(func, at);
    }

    // Where the value of a constant is kept, of a pure that is one and is called with nothing. A message of the name is
    // the program's to say, and is asked first.
    pub(super) fn constant_of(&self, name: &str) -> Option<u32> {
        let func = self.pures.get(name).filter(|_| !self.messages.contains(name))?;
        self.constant_at(*func)
    }

    // The same, of a pure by its function.
    pub(super) fn constant_at(&self, func: usize) -> Option<u32> {
        self.constants.get(&func).copied()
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

    // A pure whose body is written where it is called.
    pub(super) fn small(&self, func: usize) -> Option<Arc<Small>> {
        self.small.get(&func).cloned()
    }

    /// The names a condition binds when it holds, in the order `Machine::run_bound` gives their values.
    #[must_use]
    pub fn binds(&self, func: usize) -> Vec<&str> {
        self.funcs[func].binds.iter().map(|(name, _)| name.as_str()).collect()
    }

    /// Whether an expression of an effect may end the effect before its value is worked out, by a `?` or a `return`
    /// of its own.
    #[must_use]
    pub fn ends_early(&self, func: usize) -> bool {
        self.funcs[func].ops.iter().any(|op| matches!(op, Op::Gave(_)))
    }

    /// An expression as a function of the names given, in their order: its value.
    pub fn add(&mut self, expr: &Expr, params: &[&str]) -> usize {
        let within = self.within(None, &expr.span, None);
        let func = Builder::compile(self, params, Vec::new(), expr, Whole::Value, (0, within));
        self.func(func)
    }

    /// A condition as a function of the names given: its value, and the names it binds when it holds, `rows[id] is
    /// some(row) and row.n > 3` binds `row`, for the block it guards.
    pub fn add_bound(&mut self, expr: &Expr, params: &[&str]) -> usize {
        let within = self.within(None, &expr.span, None);
        let func = Builder::compile(self, params, Vec::new(), expr, Whole::Bound, (0, within));
        self.func(func)
    }

    // An expression that is worked out once: the place of its function among those that are, the same for one number.
    pub(super) fn once(&mut self, expr: &Expr, number: u32) -> u32 {
        if let Some(at) = self.once_at.get(&number) {
            return *at;
        }
        let func = self.add(&Expr { once: None, ..expr.clone() }, &[]);
        let at = place(self.once.len());
        self.once.push(place(func));
        self.once_at.insert(number, at);
        at
    }

    // A function put among those of the code: its place.
    pub(super) fn func(&mut self, func: Func) -> usize {
        self.funcs.push(func);
        self.funcs.len() - 1
    }

    // Whether a record of a kind may hold another of it, or a tag another of its enum.
    pub(super) fn nests(&self, name: &str) -> bool {
        self.nests.as_ref().is_none_or(|names| names.contains(name))
    }

    pub(super) fn str(&mut self, text: impl Into<String>) -> u32 {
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
    pub(super) fn global(&mut self, name: &str) -> u32 {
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
    pub(super) fn shared(&mut self, text: impl Into<String>) -> Arc<str> {
        let at = self.str(text);
        self.strs[at as usize].clone()
    }

    // A constant, a whole number and a truth each held once.
    pub(super) fn constant(&mut self, value: Value) -> u32 {
        let known = match value {
            Value::Int(n) => (0, n),
            Value::Bool(b) => (1, i64::from(b)),
            _ => {
                self.consts.push(value);
                return place(self.consts.len() - 1);
            }
        };
        let next = place(self.consts.len());
        let at = *self.const_at.entry(known).or_insert(next);
        if at == next {
            self.consts.push(value);
        }
        at
    }
}

// The records that may hold another of their kind, in a field or in what a field holds, however far in, and the tags of
// the enums that may.
fn nesting(prog: &Program) -> HashSet<String> {
    let nests = |name: &str| prog.reached(prog.parts_of(name)).contains(&name);
    let records = prog.records.keys().filter(|name| nests(name)).map(str::to_string);
    let enums = prog.enums.keys().filter(|name| nests(name)).filter_map(|name| prog.enum_of(name));
    let tags = enums.flat_map(|one| one.tags.iter().filter(|tag| !tag.holds.is_empty()));
    records.chain(tags.map(|tag| tag.name.clone())).collect()
}

/// A place in a table, which a program never makes too many of to count in 32 bits.
pub(super) fn place(at: usize) -> u32 {
    u32::try_from(at).expect("a table of the code within 32 bits")
}
