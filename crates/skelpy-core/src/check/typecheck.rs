//! The type checker. A value has a kind (Int, Text, Money[eur], a record, a list of something, an Option of something),
//! and the checker reads every expression and statement and says where a kind does not fit, before the program
//! starts. It says so only when it knows: a name whose kind the program does not fix is `any`, which fits wherever it
//! is put.
//!
//! The checker reads the program and changes nothing while it reads. What it finds is kept and written on the program
//! once it is done: the kind of each expression, by its id; the record each field read is read from, and the empty
//! value it is read as once forgotten; the record of each field a write names; the inputs that hold a number; and what
//! each screen keeps for its window. A step of a path and an element, which have no id, are named by where they are
//! while the checker reads, which nothing moves until what it found is written.

use super::cases::miscounted;
use super::control::control_kind;
use super::expr::{is_database, second_statement, unknown_tag};
use super::given::{Given, Said};
use super::growing::Turns;
use super::interfaces::{asked_name, asks};
use super::library::{Method, Takes, asked, gives, is_asked, kinds_with, library, method_of};
use super::personal::{personal_access, personal_of};
use super::program::{Program, WindowName};
use super::pure::{comes_back, pure_reads, rounds};
use super::steps;
use super::through::{leaving, picks};
use super::types::{
    ANY_SOURCE, Ask, KINDS, Marks, Named, Ty, TyKind, Whose, alike, each, fits, is_kind, join, mixed_source, show,
    show_marked, unnumbered, unpersonal,
};
use super::value_kind::type_of;
use super::walk::{
    any_stmt, children, each_stmt, each_ui, inner_blocks, inner_uis_mut, values_of, walk_expr, walk_stmts, walk_ui,
};
use crate::bounds::FOR_ITEMS_MOST;
use crate::errors::suggest::{did_you_mean, slip};
use crate::errors::{CompileError, Found, Replace, Result, Span, foreign};
use crate::ordered::Ordered;
use crate::syntax::ast::{
    self, Action, Aggregate, Base, El, Expr, ExprKind, FUNCTION, Form, ItemKind, KindParam, Model, ModelKind, Param,
    Part, Path, Pattern, SType, Source, Step, Stmt, StmtKind, TUPLE, Ui, UiKind, Unop,
};
use crate::syntax::show::{show_expr, show_kinds, show_param, show_tag, show_type, show_written, written_name};
use crate::text::own_name;
use crate::value::Value;
use crate::value::number::{DIGITS, NUMBERS, Number, ROUNDINGS, Width, an};
use crate::value::time::{Date, UNITS};
use crate::zones::Zone;
use asks::{Unknown, Use};
use lines::{Gives, Lines, Wanted};
use rows::{Known, Stood, Unshown};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::rc::Rc;

mod asks;
mod lines;
mod rows;
mod uses;

fn number(kind: Number) -> Ty {
    Ty::of(TyKind::Number(kind))
}
fn int() -> Ty {
    number(Number::Int)
}
fn text() -> Ty {
    Ty::of(TyKind::Text)
}
fn boolean() -> Ty {
    Ty::of(TyKind::Bool)
}
fn id() -> Ty {
    Ty::of(TyKind::Id)
}
fn time() -> Ty {
    Ty::of(TyKind::Time)
}
fn duration() -> Ty {
    Ty::of(TyKind::Duration)
}
fn rec(name: &str) -> Ty {
    Ty::of(TyKind::Rec(Named::plain(name)))
}

// The kinds whose values are put in order: by `<`, by `min` and `max`, and by a field of a row, `first ... by`.
fn ordered(t: &Ty) -> bool {
    match &t.kind {
        TyKind::Number(_)
        | TyKind::Money(_)
        | TyKind::Time
        | TyKind::Duration
        | TyKind::Date
        | TyKind::Zoned
        | TyKind::Text
        | TyKind::Any => true,
        TyKind::Taken(kind) => Ask::Ordered.is_asked(kind),
        _ => false,
    }
}

// The operators that order two values.
fn order(op: &str) -> bool {
    matches!(op, "<" | ">" | "<=" | ">=")
}

/// The kinds a screen's address holds, beside a number and a tag.
pub const ADDRESS_KINDS: [&str; 7] = ["Id", "Text", "Bool", "Money", "Time", "Duration", "Date"];

/// The kinds a column of a database holds, and an answer of a service, beside a number and a tag.
pub const COLUMN_KINDS: [&str; 8] = ["Text", "Bool", "Money", "Id", "Time", "Duration", "Date", "Bytes"];

// The empty value of a kind, as an expression: what a forgotten value is read as. A kind with no empty value, an Id, a
// Time, a Date, a tuple, a tag, or a record, has none, and a forgotten one stays forgotten.
fn blank_of(ty: &Ty, span: &Span) -> Option<Expr> {
    let kind = match &ty.kind {
        TyKind::Text => ExprKind::Text(String::new()),
        TyKind::Number(Number::Int) => ExprKind::Int(0),
        TyKind::Number(kind) => ExprKind::Number(kind.zero()),
        TyKind::Money(Some(cur)) => ExprKind::Money { cents: 0, cur: cur.clone() },
        TyKind::Bool => ExprKind::Bool(false),
        TyKind::Opt(_) => ExprKind::None,
        TyKind::List(_) => ExprKind::List(Vec::new()),
        TyKind::Duration => ExprKind::Number(Value::Duration(0)),
        TyKind::Map(..) => ExprKind::Entries(Vec::new()),
        // `Set.of([])` and `Bytes.of([])`.
        TyKind::Set(_) | TyKind::Bytes => ExprKind::Method {
            recv: Box::new(Expr::new(
                span.clone(),
                ExprKind::Name(if ty.kind == TyKind::Bytes { "Bytes" } else { "Set" }.into()),
            )),
            name: "of".into(),
            args: vec![Expr::new(span.clone(), ExprKind::List(Vec::new()))],
            kind: None,
            as_: None,
            in_: None,
            purpose: None,
        },
        _ => return None,
    };
    Some(Expr::new(span.clone(), kind))
}

// Whether an expression is numbers written in the program, whose kind the place they are in says, or holds some. What a
// component was given is of the kind its prop said, and no other place says another.
fn is_literal(e: &Expr) -> bool {
    e.said.is_none() && is_written(e)
}

fn is_written(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(_) | ExprKind::Literal(_) | ExprKind::None | ExprKind::Unmatched => true,
        ExprKind::Unop { op, a } => *op != Unop::Not && is_literal(a),
        ExprKind::Binop { op, a, b } => {
            matches!(op.as_str(), "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "<<" | ">>")
                && is_literal(a)
                && is_literal(b)
        }
        ExprKind::Some(value) | ExprKind::Ok(value) | ExprKind::Err(value) => is_literal(value),
        ExprKind::Match(one) => is_literal(&one.body),
        ExprKind::Block(lines) => {
            let values = values_of(lines);
            !values.is_empty() && values.into_iter().all(is_literal)
        }
        ExprKind::List(items) => items.iter().all(is_literal),
        ExprKind::Tuple(items) | ExprKind::Tag { args: items, .. } => items.iter().any(is_literal),
        ExprKind::Record { fields, .. } => fields.iter().any(|field| is_literal(&field.value)),
        ExprKind::Entries(entries) => {
            entries.is_empty() || entries.iter().any(|(key, value)| is_literal(key) || is_literal(value))
        }
        // `Set.of([1, 2])`: what a kind is made of, written.
        ExprKind::Method { recv, name, args, .. } => {
            name == "of"
                && matches!(&recv.kind, ExprKind::Name(kind) if kind == "Set" || kind == "Map")
                && args.iter().all(is_literal)
        }
        ExprKind::If { then, els, .. } => is_literal(then) && is_literal(els),
        _ => false,
    }
}

// How a number is written: its digits, and their form.
fn written(e: &Expr) -> (String, Form) {
    match &e.kind {
        ExprKind::Literal(literal) => (literal.text.clone(), literal.form),
        ExprKind::Int(n) => (n.to_string(), Form::Whole),
        _ => unreachable!("a number written"),
    }
}

// Whether a kind takes a number written so: any takes a whole one, and the next ones only what has a point.
fn holds_form(kind: Number, form: Form) -> bool {
    match form {
        Form::Whole => true,
        Form::Point => !kind.is_whole(),
        Form::Exponent => kind == Number::Float,
    }
}

// A value as it is written before a method: in parentheses when it is worked out by an operator.
fn asked_of(e: &Expr) -> String {
    let shown = show_expr(e);
    if matches!(e.kind, ExprKind::Binop { .. } | ExprKind::Unop { .. } | ExprKind::If { .. }) {
        format!("({shown})")
    } else {
        shown
    }
}

// A call that says no rounding, with one, as its help writes it.
fn rounded_call(recv: &Expr, name: &str, args: &[Expr]) -> String {
    let given: Vec<String> = args.iter().take(args.len().saturating_sub(1)).map(show_expr).collect();
    format!("{}.{name}({}, \"half_even\")", asked_of(recv), given.join(", "))
}

// Whether a field asked of a number is a length of time by a name: `n.min`, `5.minutes`, `2.weeks`.
fn of_time(name: &str) -> bool {
    let one = name.strip_suffix('s').unwrap_or(name);
    UNITS.iter().any(|(unit, _)| *unit == name || *unit == one)
        || ["milli", "millisecond", "sec", "second", "minute", "h", "hr", "d", "week", "month"].contains(&one)
}

// What can be done with a value of a kind that a pure takes: with one of any kind, or of any that has what it asks for.
fn any_kind(KindParam { name, asks, .. }: &KindParam) -> String {
    let all = Ask::ALL.map(Ask::name).join(", ");
    if asks.is_empty() {
        return format!(
            "{name} stands for any kind, and a value of any kind is kept, given, and compared with ==: ask it for what \
             only some kinds do, {name}: Shape, an interface, or one of the language, {all}"
        );
    }
    let said = asks.iter().map(|one| one.name.as_str()).collect::<Vec<_>>().join(" + ");
    format!(
        "{name} stands for any kind that has {said}, and does what is said of these: ask it for more, or take what else it \
         does as a function, by: pure({name}) -> {name}"
    )
}

// What stands beside a value of a kind that a pure takes, in an operator that is not of the two.
fn beside_taken(kind: &KindParam, left: &Expr, right: &Expr) -> String {
    if Ask::Number.is_asked(kind) && (is_literal(left) || is_literal(right)) {
        return format!(
            "a number written where {} is wanted is whole, from 0 to 127, which every Number holds",
            kind.name
        );
    }
    any_kind(kind)
}

// A record or an enum that takes kinds as one says them, `Page[Kind]`, and what stands there.
fn kinds_to_say(name: &str, kinds: &[KindParam]) -> (String, String) {
    match kinds {
        [one] => (format!("{name}[Kind]"), format!("with a kind for its {}", one.name)),
        kinds => (format!("{name}{}", show_kinds(kinds)), "with a kind for each".into()),
    }
}

// What an operator of a kind of time and another kind says of how the other is written.
fn time_help(a: &TyKind, b: &TyKind) -> Option<String> {
    use TyKind as K;
    let one = |kind: &K| *a == *kind || *b == *kind;
    let int = K::Number(Number::Int);
    if one(&int) && one(&K::Time) {
        return Some(
            "a Time moves by a length of time, 10.min, and an Int n of milliseconds since 1970 is Time.epoch + n * 1.ms"
                .into(),
        );
    }
    if one(&int) && (one(&K::Duration) || one(&K::Zoned)) {
        return Some("an amount of time has a unit, 10.min, and an Int n of milliseconds is n * 1.ms".into());
    }
    if one(&K::Date) && one(&K::Duration) {
        return Some("a Date moves by a count of days, day + 30, and by day.plus_months(1)".into());
    }
    if one(&K::Date) && one(&K::Zoned) {
        return Some("the day of a Zoned is its date()".into());
    }
    if one(&K::Date) && one(&K::Time) {
        return Some("the day of a Time is of a zone: time.in_zone(\"Europe/Rome\").date()".into());
    }
    if one(&K::Zoned) && one(&K::Time) {
        return Some("the instant of a Zoned is its time()".into());
    }
    None
}

// Two values put in one text, `"n {a}"` for `"n " + a`.
fn shown_whole(a: &Expr, b: &Expr) -> String {
    let part = |e: &Expr| match &e.kind {
        ExprKind::Text(s) => s.clone(),
        _ => format!("{{{}}}", show_expr(e)),
    };
    format!("a text shows a value in a hole: \"{}{}\"", part(a), part(b))
}

// How two numbers of two kinds are brought to one, as a mistake says it.
fn into_one(x: Number, y: Number) -> String {
    format!("both sides are of one kind: {}.of(...) or {}.of(...) gives a number in the other's", x.name(), y.name())
}

// Of the kinds of two values written side by side, the one that takes both: where two numbers are written, a `Float`,
// then a `Decimal`, then an `Int`, wherever in the kinds they are. None when nothing takes both.
fn wide(a: &Ty, b: &Ty) -> Option<Ty> {
    let rank = |kind: Number| match kind {
        Number::Float => 2,
        Number::Decimal => 1,
        _ => 0,
    };
    match (&a.kind, &b.kind) {
        (TyKind::Number(x), TyKind::Number(y)) => Some(if rank(*y) > rank(*x) { b.clone() } else { a.clone() }),
        (TyKind::Opt(x), TyKind::Opt(y)) => wide(x, y).map(Ty::opt),
        (TyKind::Opt(x), _) if !b.is_any() => wide(x, b).map(Ty::opt),
        (_, TyKind::Opt(y)) if !a.is_any() => wide(a, y).map(Ty::opt),
        _ if alike(a, b) => each(a, b, wide),
        _ => join(a, b),
    }
}

// As `wide`, of the kinds of any number of them.
fn widest(kinds: &[Ty]) -> Option<Ty> {
    let (first, rest) = kinds.split_first()?;
    rest.iter().try_fold(first.clone(), |all, next| wide(&all, next))
}

// What each shared value's own name gives a value read from it: a copy of its source, for a replica, and the source as
// it is now, for a value with a replica. Worked out once, and read at every read of the value.
fn shared_marks(prog: &Program) -> HashMap<String, Marks> {
    let mut out: HashMap<String, Marks> = HashMap::new();
    for name in prog.shared.keys() {
        let Some(of) = prog.shared_of(name).and_then(|shared| shared.replica_of.clone()) else { continue };
        out.entry(of.clone()).or_insert_with(|| Marks { sources: BTreeSet::from([of.clone()]), ..Marks::default() });
        // A replica reads as a copy, even of a value that has a replica of its own.
        out.insert(name.to_string(), Marks { copies: BTreeSet::from([of]), ..Marks::default() });
    }
    out
}

// The names a body may read, each with its kind. Its own names, in the order they were given, come first; below them
// are the names the server gives, then the shared state, then, in a test, the names of the effects. Those below are
// the checker's, made once and read where they are: a body is never given a copy of the whole state, and a block inside
// it has its own names over those of the block around it, which it reads where they are too.
#[derive(Default)]
struct Scope<'up> {
    around: Option<&'up Scope<'up>>,
    own: Ordered<Ty>,
    globals: Option<Rc<Ordered<Ty>>>,
    shared: Option<Rc<Ordered<Ty>>>,
    effects: Option<Rc<Ordered<Ty>>>,
}

impl Scope<'_> {
    // The names of a block inside this one.
    fn inner(&self) -> Scope<'_> {
        let Scope { globals, shared, effects, .. } = self;
        let (globals, shared, effects) = (globals.clone(), shared.clone(), effects.clone());
        Scope { around: Some(self), own: Ordered::default(), globals, shared, effects }
    }

    // This one and each around it, from the innermost.
    fn blocks(&self) -> impl Iterator<Item = &Self> {
        std::iter::successors(Some(self), |scope| scope.around)
    }

    fn get(&self, name: &str) -> Option<&Ty> {
        self.blocks()
            .find_map(|scope| scope.own.get(name))
            .or_else(|| self.globals.as_ref().and_then(|globals| globals.get(name)))
            .or_else(|| self.shared.as_ref().and_then(|shared| shared.get(name)))
            .or_else(|| self.effects.as_ref().and_then(|effects| effects.get(name)))
    }

    fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    fn set(&mut self, name: impl Into<String>, ty: Ty) {
        self.own.insert(name, ty);
    }

    // Whether a name is the shared state itself, and not a local or a name the server gives of the same spelling.
    fn is_shared(&self, name: &str) -> bool {
        !self.blocks().any(|scope| scope.own.contains(name))
            && !self.globals.as_ref().is_some_and(|globals| globals.contains(name))
            && self.shared.as_ref().is_some_and(|shared| shared.contains(name))
    }

    // Every name, each once: the shared state first, then the names the server gives, a body's own, and the effects.
    fn keys(&self) -> Vec<&str> {
        let mut seen: HashSet<&str> = HashSet::new();
        let mut own: Vec<&Ordered<Ty>> = self.blocks().map(|scope| &scope.own).collect();
        own.reverse();
        let below = [self.shared.as_deref(), self.globals.as_deref()].into_iter().flatten();
        let layers = below.chain(own).chain(self.effects.as_deref());
        layers.flat_map(Ordered::keys).filter(|name| seen.insert(name)).collect()
    }
}

/// A mistake of kinds: where, what, what to try, and the declaration it was found in.
#[derive(Clone, Debug)]
pub struct TypeError {
    /// Where.
    pub span: Span,
    /// What.
    pub message: String,
    /// What to try.
    pub help: Option<String>,
    /// The edit that does it.
    pub replace: Vec<Replace>,
    /// The declaration it was found in.
    pub in_: String,
    // The field that a row has not, when that is what is wrong.
    unshown: Option<Unshown>,
}

// Where a statement runs: an effect, a test, or a screen's actions, and the first result an effect gives.
struct Ctx<'a> {
    effect: Option<&'a ast::Effect>,
    result: Option<Ty>,
}

impl Ctx<'_> {
    fn none() -> Ctx<'static> {
        Ctx { effect: None, result: None }
    }
}

/// What the checker found, which is written on the program once it is done.
#[derive(Default)]
struct Notes {
    rec: HashMap<u32, Option<String>>,
    blank: HashMap<u32, Expr>,
    // The fields read of what may be missing.
    base: HashMap<u32, Base>,
    // The values put where an Option of them is asked for, each with how many times `some` is written around it.
    lifted: HashMap<u32, u32>,
    // The value `some` was just written around, which is read next and has it already.
    wrapped: Option<u32>,
    step_rec: HashMap<usize, Option<String>>,
    model_kind: HashMap<usize, ModelKind>,
    // The value of each number written whose kind is not `Int`, and of a sum without a start the zero it starts from.
    number: HashMap<u32, Value>,
    // What is wrong with the numbers written, by the expression: said once every place has said its kind.
    unheld: HashMap<u32, TypeError>,
}

fn place_of<T>(node: &T) -> usize {
    std::ptr::from_ref(node) as usize
}

#[allow(clippy::struct_excessive_bools)]
struct Checker<'a> {
    prog: &'a Program,
    errors: Vec<TypeError>,
    at: String,
    // Inside an `expect`, where a missing row fails the line and is not an error of the program.
    asserting: bool,
    // In the first step of a migration that does not say what it reads: the names it reads, which it says with their
    // kinds; and whether they are said, which they are not after a step before that is a mistake.
    unsaid: Option<(Vec<String>, bool)>,
    // Whether the last step of a migration is checked, which may leave out the field the compiler adds.
    migrating: bool,
    // The kind of each shared value, which every body reads where it is.
    shared: Rc<Ordered<Ty>>,
    // The names the server gives every call: the caller, the operator, the clock, and the like.
    globals: Rc<Ordered<Ty>>,
    // The name of each effect as a Text, which a test compares with the names in the history; made once, when a test
    // is first read.
    effect_names: Option<Rc<Ordered<Ty>>>,
    // What each shared value's own name gives a value read from it, and what each pure gives by what it reads.
    marks: Rc<HashMap<String, Marks>>,
    read_marks: HashMap<String, Marks>,
    rows: Ordered<Ty>,
    // What each effect gives: the kind it says, or the kind its body gives when it says none. Known before any body
    // that calls it is read.
    results: HashMap<String, Ty>,
    gate_calls: HashMap<String, &'a ast::GateCall>,
    // The two records that a test is given, which no program declares.
    built_in: HashMap<&'static str, Ordered<Ty>>,
    // The rows of views read on a screen, and what each screen's presence holds.
    dynamic: HashMap<String, Ordered<Ty>>,
    // The record that a row of each view and of each message is of.
    behind: Rc<HashMap<String, Named>>,
    // Whether the name of a view is a kind, that of its rows, in the kind being read: in what a pure and a component are
    // given and hold while they run, and in nothing that is kept or sent.
    held: bool,
    // The views and the messages whose rows are read in the places of those of their record, in the pure being read.
    standing: Vec<String>,
    // The pures given such rows.
    stood: Known,
    let_call: Option<u32>,
    screen_name: String,
    // The rows of each flow, while a screen or a component is checked.
    flow_rows: HashMap<String, Ty>,
    // The own values of the screen being checked, which its actions set as they set a local.
    owns: Ordered<Ty>,
    // The actions the component being checked alone is given, which it calls by their names.
    given_actions: HashSet<String>,
    // What an effect gives to a window name with `=`, checked when every screen has said what it keeps.
    assigns: Vec<(String, Ty, &'a Expr, String)>,
    // What the body of each pure is made from. Those that call one another are typed together, each with what is known
    // of the others so far, until nothing more is.
    made_from: HashMap<String, Marks>,
    // The place among `rounds` of each pure.
    round_of: HashMap<&'a str, usize>,
    // The pure being read, when one is, and what each gives the kinds that others take.
    within: Option<&'a str>,
    turns: Turns,
    // The kinds that the declaration being read takes.
    kinds: &'a [KindParam],
    // What each use of a declaration that asks something of the kinds it takes gives them, by its expression.
    uses: HashMap<u32, Use<'a>>,
    // Whether a pure of the program asks something of the kinds it takes.
    asking: bool,
    // The methods that an interface of the program asks for, of a value whose kind is not known, by their expression.
    unknown: HashMap<u32, Unknown<'a>>,
    // What each step of a migration made, by its place among the items.
    shapes: HashMap<usize, Option<Ordered<Ty>>>,
    types: HashMap<u32, Ty>,
    windows: Ordered<Ordered<WindowName>>,
    found: Notes,
    // While the kinds of the shared values a program does not fix are found from what is written into them: each
    // such value's kind, as what is written says it.
    learning: Option<Ordered<Ty>>,
    // The places of written kinds that do not say what they hold, each said once.
    bare: HashSet<Span>,
    // The places of the kinds a pure or an effect says it gives, said with the kind its body gives, where it is read.
    result_places: HashSet<Span>,
    // The shared values some effect or test writes.
    written: HashSet<String>,
    // Whether this reads the program only to learn kinds, and says nothing.
    quiet: bool,
    // What the pure, the function, or the effect being read gives, which `?` and `return` end early; none where there is
    // nothing to end.
    gives: Option<Gives<'a>>,
    // The lines being read, and what is known of what they hold.
    lines: Lines,
    // The kind each function written in the program is asked to be, by its expression, where its place says it.
    asked: HashMap<u32, Ty>,
    // The `if`s a `match` is written as, whose branches are its cases.
    case_ifs: HashSet<u32>,
    // Whether what is read is read only for what it is made of, the body of a fold or the lines of a block, which says
    // nothing: it is read again.
    probing: bool,
}

impl<'a> Checker<'a> {
    fn new(prog: &'a Program) -> Checker<'a> {
        let mut presence = Ordered::default();
        presence.insert("count", int());
        let mut history = Ordered::default();
        history.insert("empty", boolean());
        history.insert("last", rec("HistoryLast"));
        history.insert("names", Ty::list(text()));
        let mut last = Ordered::default();
        last.insert("name", text());
        last.insert("who", id());
        Checker {
            prog,
            errors: Vec::new(),
            at: String::new(),
            asserting: false,
            unsaid: None,
            migrating: false,
            shared: Rc::default(),
            globals: Rc::new(globals_of(prog)),
            effect_names: None,
            marks: Rc::new(shared_marks(prog)),
            read_marks: HashMap::new(),
            rows: Ordered::default(),
            results: HashMap::new(),
            gate_calls: HashMap::new(),
            built_in: HashMap::from([("Presence", presence), ("History", history), ("HistoryLast", last)]),
            dynamic: HashMap::new(),
            behind: Rc::default(),
            held: false,
            standing: Vec::new(),
            stood: HashMap::new(),
            let_call: None,
            screen_name: String::new(),
            flow_rows: HashMap::new(),
            owns: Ordered::default(),
            given_actions: HashSet::new(),
            assigns: Vec::new(),
            made_from: HashMap::new(),
            round_of: (rounds(prog).iter().enumerate())
                .flat_map(|(at, round)| round.iter().map(move |name| (name.as_str(), at)))
                .collect(),
            shapes: HashMap::new(),
            types: HashMap::new(),
            windows: Ordered::default(),
            found: Notes::default(),
            learning: None,
            bare: HashSet::new(),
            result_places: HashSet::new(),
            written: HashSet::new(),
            quiet: false,
            gives: None,
            lines: Lines::default(),
            asked: HashMap::new(),
            case_ifs: HashSet::new(),
            within: None,
            turns: Turns::default(),
            kinds: &[],
            asking: asks(prog),
            uses: HashMap::new(),
            unknown: HashMap::new(),
            probing: false,
        }
    }

    fn run(&mut self) {
        let prog = self.prog;
        for (_, gate) in prog.gates() {
            for call in &gate.calls {
                self.gate_calls.insert(call.name.clone(), call);
            }
        }
        self.result_places = result_places(prog);
        self.find_behind();
        self.records();
        self.collections();
        for item in &prog.items {
            if let ItemKind::Shared(shared) = &item.kind {
                self.declare_shared(shared);
            }
        }
        self.declared_results();
        self.infer();
        for name in prog.flows.keys() {
            self.flow(prog.flow(name).expect("a flow"));
        }
        for name in prog.pures.keys() {
            self.pure_marks(name);
        }
        if let Err(wrong) = self.turns.check() {
            self.err(&wrong.span, wrong.reason, wrong.help);
        }
        for name in prog.effects.keys() {
            self.at = format!("effect {name}");
            self.effect(prog.effect(name).expect("an effect"), prog.span(*prog.effects.get(name).expect("an effect")));
        }
        for (index, item) in prog.items.iter().enumerate() {
            let name = super::names::declared_name(&item.kind).unwrap_or_default();
            self.at = format!("{} {name}", crate::syntax::parser::item_kind(&item.kind));
            match &item.kind {
                ItemKind::Test(test) => self.test(test),
                ItemKind::Screen(screen) => self.screen(screen),
                ItemKind::View(ast::View { allow: Some(allow), of, .. })
                | ItemKind::Message(ast::Message { allow: Some(allow), of, .. }) => {
                    let mut scope = self.row_scope(of);
                    self.need(allow, &mut scope, &boolean());
                }
                ItemKind::Every(every) => self.every(every, &item.span),
                ItemKind::Migrate(migrate) => {
                    self.with_kinds(prog.kinds_of(&migrate.record), |checker| checker.migrate(index, migrate));
                }
                ItemKind::Invariant(invariant) => self.invariant(invariant, &item.span),
                _ => {}
            }
        }
        self.components();
        self.check_uses();
        self.window_assigns();
        self.rows_kept();
        self.open_shared();
        let mut unheld: Vec<TypeError> = std::mem::take(&mut self.found.unheld).into_values().collect();
        unheld.sort_by_key(|error| (error.span.line, error.span.col));
        self.errors.extend(unheld);
    }

    // What each effect that says its result gives, known before any body that calls it is read. A mistake in the kind
    // it says is said where the effect is read.
    fn declared_results(&mut self) {
        let prog = self.prog;
        self.quiet = true;
        for name in prog.effects.keys() {
            if let Some(ret) = &prog.effect(name).expect("an effect").ret {
                let t = self.declared(ret);
                self.results.insert(name.to_string(), t);
            }
        }
        self.quiet = false;
    }

    // The kinds the program does not say, found from what its bodies give: the result of an effect that says none, and
    // the kind of a shared value whose kind is open, from what its effects and tests write into it. Each body that can
    // teach a kind is read with what is known, and read again only when a kind it names becomes more known, until
    // nothing more is. A kind only becomes more known, and never deeper than a value may be, so it ends. What is still
    // open after it is said where the program declares it.
    fn infer(&mut self) {
        let prog = self.prog;
        let bodies = Bodies::of(prog);
        self.written = bodies.writes.iter().flatten().cloned().collect();
        let order = bodies.result_order();
        let open = |shared: &Ordered<Ty>, name: &str| shared.get(name).is_some_and(holds_any);
        let teaching: Vec<usize> =
            (0..bodies.all.len()).filter(|at| bodies.writes[*at].iter().any(|name| open(&self.shared, name))).collect();
        if order.is_empty() && teaching.is_empty() {
            return;
        }
        // A replica is what its source is.
        let mut replicas: HashMap<&str, Vec<&str>> = HashMap::new();
        for name in prog.shared.keys() {
            if let Some(of) = &prog.shared_of(name).expect("a shared").replica_of {
                replicas.entry(of.as_str()).or_default().push(name);
            }
        }
        // The probe reads with what is known, says nothing, and gives back the kinds it learned.
        let mut probe = Checker::new(prog);
        probe.quiet = true;
        probe.gate_calls.clone_from(&self.gate_calls);
        probe.globals = Rc::clone(&self.globals);
        probe.marks = Rc::clone(&self.marks);
        probe.shared = std::mem::take(&mut self.shared);
        probe.rows = std::mem::take(&mut self.rows);
        probe.results = std::mem::take(&mut self.results);
        let mut gives = vec![false; bodies.all.len()];
        let mut queued = vec![false; bodies.all.len()];
        let mut queue: VecDeque<usize> = VecDeque::new();
        for at in &order {
            gives[*at] = true;
        }
        for at in order.into_iter().chain(teaching) {
            if !queued[at] {
                queued[at] = true;
                queue.push_back(at);
            }
        }
        while let Some(at) = queue.pop_front() {
            queued[at] = false;
            if !gives[at] && !bodies.writes[at].iter().any(|name| open(&probe.shared, name)) {
                continue;
            }
            probe.learning = Some(Ordered::default());
            let gave = match bodies.all[at] {
                Body::Effect(effect, span) => probe.effect(effect, span),
                Body::Test(test) => {
                    probe.test(test);
                    None
                }
            };
            let learned = probe.learning.take().unwrap_or_default();
            let mut woken: Vec<usize> = Vec::new();
            if gives[at]
                && let Body::Effect(effect, _) = bodies.all[at]
            {
                let known = probe.results.get(&effect.name).cloned().unwrap_or_else(Ty::any);
                if let Some(now) = gave.and_then(|gave| more_known(&known, &gave)) {
                    probe.results.insert(effect.name.clone(), now);
                    woken.extend(bodies.callers.get(&effect.name).into_iter().flatten());
                }
            }
            for (name, said) in learned.iter() {
                let Some(known) = probe.shared.get(name).filter(|known| holds_any(known)).cloned() else { continue };
                let Some(now) = more_known(&known, said) else { continue };
                for one in replicas.get(name).into_iter().flatten().copied().chain([name]) {
                    if let TyKind::List(of) = &now.kind {
                        probe.rows.insert(one, (**of).clone());
                    }
                    probe.put_shared(one, now.clone());
                    woken.extend(bodies.readers.get(one).into_iter().flatten());
                }
            }
            for one in woken {
                if !queued[one] {
                    queued[one] = true;
                    queue.push_back(one);
                }
            }
        }
        self.shared = probe.shared;
        self.rows = probe.rows;
        self.results = probe.results;
    }

    // A shared value whose kind nothing says is a mistake where it is declared. Another mistake can leave a kind open, so
    // it is said only of a program without one.
    // A shared map is one value, locked, logged, and sent whole, and a row in one would be too: a window that reads one row
    // would be sent them all, past the view that says who reads a row and which of its fields.
    fn rows_kept(&mut self) {
        fn holds_row(t: &Ty) -> Option<&Ty> {
            match &t.kind {
                TyKind::Rec(_) => Some(t),
                _ => t.holds().into_iter().find_map(holds_row),
            }
        }
        let prog = self.prog;
        for (name, at) in prog.shared.iter() {
            let Some(t) = self.shared.get(name).filter(|t| matches!(t.kind, TyKind::Map(..))) else { continue };
            let Some(row) = holds_row(t).map(show) else { continue };
            self.err(
                prog.span(*at),
                format!("{name} is a map, which is one value, and {row} is a row: rows are kept in a List"),
                Some(format!("shared {name}: List[{row}] = [], each found by its id, {name}[id]")),
            );
        }
    }

    fn open_shared(&mut self) {
        if !self.errors.is_empty() {
            return;
        }
        let prog = self.prog;
        for (name, at) in prog.shared.iter() {
            let shared = prog.shared_of(name).expect("a shared");
            let Some(t) = self.shared.get(name) else { continue };
            if shared.replica_of.is_some() || shared.ty.is_some() || !holds_any(t) {
                continue;
            }
            let span = prog.span(*at).clone();
            let help = match &t.kind {
                TyKind::Opt(_) => format!("shared {name}: Option[Kind] = none, with the kind it holds"),
                TyKind::Map(..) => {
                    format!("shared {name}: Map[Text, Int] = [:], with the kinds of its keys and its values")
                }
                TyKind::Set(_) => format!("shared {name}: Set[Text] = Set.of([]), with the kind it holds"),
                TyKind::Rec(of) | TyKind::Tag(Some(of)) => {
                    let (whole, with) = kinds_to_say(&of.name, prog.kinds_of(&of.name));
                    format!("shared {name}: {whole} = ..., {with}")
                }
                _ => format!("shared {name}: List[Row] = [], with the record of its rows"),
            };
            let why = if self.written.contains(name) {
                "what is written into it does not say what it holds"
            } else {
                "no effect writes it"
            };
            self.err(&span, format!("nothing says what {name} holds: {why}, and it does not say its kind"), Some(help));
        }
    }

    // Whether what is found is not said: it is said by the reading that keeps it.
    fn silent(&self) -> bool {
        self.quiet || self.probing
    }

    fn err(&mut self, span: &Span, message: impl Into<String>, help: Option<String>) {
        if self.silent() {
            return;
        }
        self.errors.push(TypeError {
            span: span.clone(),
            message: message.into(),
            help,
            replace: Vec::new(),
            in_: self.at.clone(),
            unshown: None,
        });
    }

    fn err_edit(&mut self, span: &Span, message: impl Into<String>, help: Option<String>, replace: Vec<Replace>) {
        if self.silent() {
            return;
        }
        self.errors.push(TypeError {
            span: span.clone(),
            message: message.into(),
            help,
            replace,
            in_: self.at.clone(),
            unshown: None,
        });
    }

    // A name that is not there: the help says the nearest, and the edit makes it when that one is sure.
    fn err_name<'n>(
        &mut self,
        span: &Span,
        message: impl Into<String>,
        word: &str,
        names: impl IntoIterator<Item = &'n str>,
    ) {
        if self.silent() {
            return;
        }
        let message = message.into();
        let ours = if message.starts_with("unknown type") { foreign::kind(word) } else { foreign::value(word) };
        let is_root = message.starts_with("unknown name");
        // What stands before a dot may be a module that the file imports.
        let mut names: Vec<&str> = names.into_iter().collect();
        if let Some(brought) = self.prog.brought_to(span).filter(|_| is_root) {
            names.extend(brought.modules.iter().map(String::as_str));
        }
        let near = || self.prog.near(span, word, names);
        let mut found = ours.map_or_else(near, |ours| foreign::written(span, word, ours));
        if let Some(module) = self.prog.import_of(word).filter(|_| is_root) {
            (found.help, found.replace) = (Some(module), Vec::new());
        }
        self.err_edit(span, message, found.help, found.replace);
    }

    // ---- what the program declares

    fn records(&mut self) {
        let prog = self.prog;
        for name in prog.records.keys() {
            let record = prog.record(name).expect("a record");
            self.with_kinds(&record.kinds, |checker| {
                for field in &record.fields {
                    checker.unmarked(&field.ty, &format!("{} of {}", field.name, record.name));
                }
            });
        }
        for name in prog.enums.keys() {
            let one = prog.enum_of(name).expect("an enum");
            self.with_kinds(&one.kinds, |checker| {
                for tag in &one.tags {
                    for ty in &tag.holds {
                        checker.unmarked(ty, &format!("what {} holds", tag.name));
                    }
                }
            });
        }
    }

    // A row and a shared value hold what was written into them, which is their own: `Replica[T]` is the kind of what an
    // effect or a pure takes, and a copy kept as state is declared `replica copy of value`.
    fn unmarked(&mut self, ty: &SType, what: &str) -> Ty {
        fn mentions(item: &SType, name: &str) -> bool {
            item.name == name || item.args.iter().any(|arg| mentions(arg, name))
        }
        let t = self.declared(ty);
        if mentions(ty, "Replica") {
            self.err(
                &ty.span,
                format!("{what} holds what is written into it, and Replica[...] is the kind of a parameter"),
                Some("declare a copy kept as state as replica copy of value".into()),
            );
        }
        if mentions(ty, "Personal") {
            let first = what.split(' ').next().unwrap_or(what);
            let shown = show_type(ty.args.first().unwrap_or(ty));
            self.err(
                &ty.span,
                format!("{what} is a person's only as a field that names whose it is"),
                Some(format!("personal {first} of owner: {shown}")),
            );
        }
        t
    }

    // Whether a written kind holds something and does not say what, `List` for `List[Kind]`, and the place, which is said
    // once, as the first to ask it takes it. The kind a pure or an effect gives is said where it is read, with what its
    // body gives (`bare_result`), and not by whatever reads it first.
    fn says_nothing(&mut self, ty: &SType) -> bool {
        is_bare(self.prog, ty)
            && !self.silent()
            && !self.result_places.contains(&ty.span)
            && self.bare.insert(ty.span.clone())
    }

    /// The kind that a written type stands for.
    #[allow(clippy::too_many_lines)]
    fn declared(&mut self, ty: &SType) -> Ty {
        if self.says_nothing(ty) {
            let (message, help) = self.bare_said(ty);
            self.err(&ty.span, message, Some(help));
        }
        if let Some(kind) = Number::of(&ty.name) {
            return number(kind);
        }
        // How many kinds it holds: two for a map, one for the other kinds that hold something, and none for the rest.
        let takes = match ty.name.as_str() {
            TUPLE | FUNCTION => ty.args.len(),
            "Map" | "Result" => 2,
            "Money" | "List" | "Option" | "Personal" | "Replica" | "Set" => 1,
            name => self.prog.kinds_of(name).len(),
        };
        let known = |name: &str| {
            let prog = self.prog;
            let ours = prog.records.contains(name) || prog.enums.contains(name) || prog.shown_of(name).is_some();
            is_kind(name) || ours || ty.taken().is_some()
        };
        if !ty.args.is_empty() && ty.args.len() != takes && (takes > 0 || known(&ty.name)) {
            let (message, help) = match takes {
                0 => {
                    let alone = ty.taken().unwrap_or(&ty.name);
                    (format!("{alone} holds no other kind, and is written alone"), alone.to_string())
                }
                _ if !is_kind(&ty.name) => {
                    let (name, kinds) = (&ty.name, self.prog.kinds_of(&ty.name));
                    let word = if takes == 1 { "one kind".to_string() } else { format!("{takes} kinds") };
                    (
                        format!("{name} takes {word}, and is given {}", ty.args.len()),
                        format!("{name}{}", show_kinds(kinds)),
                    )
                }
                1 => (
                    format!("{0} holds one kind, {0}[...]", ty.name),
                    format!("{}[{}]", ty.name, show_type(&ty.args[0])),
                ),
                _ if ty.name == "Result" => (
                    "a Result says the kind it holds when it was done, and when it was not".into(),
                    "Result[Id, Text]".into(),
                ),
                _ => ("a Map says the kind of its keys and of its values".into(), "Map[Text, Int]".into()),
            };
            self.err(&ty.span, message, Some(help));
        }
        let arg = |checker: &mut Self| ty.args.first().map_or_else(Ty::any, |arg| checker.declared(arg));
        match ty.name.as_str() {
            "Text" => return text(),
            "Bool" => return boolean(),
            "Id" => return id(),
            "Time" => return time(),
            "Duration" => return duration(),
            "Date" => return Ty::of(TyKind::Date),
            "Zoned" => return Ty::of(TyKind::Zoned),
            "Bytes" => return Ty::of(TyKind::Bytes),
            TUPLE => return Ty::of(TyKind::Tuple(ty.args.iter().map(|arg| self.declared(arg)).collect())),
            FUNCTION => {
                if !self.silent() && self.bare.insert(ty.span.clone()) {
                    self.err(
                        &ty.span,
                        "a function is not kept, and is not sent",
                        Some("a pure takes one and gives one: pure twice(f: pure(Int) -> Int, n: Int) -> Int { f(f(n)) }".into()),
                    );
                }
                return Ty::any();
            }
            "Set" => {
                let of = arg(self);
                self.key_kind(&of, &ty.span);
                return Ty::set(of);
            }
            "Map" => {
                let key = arg(self);
                self.key_kind(&key, &ty.span);
                let value = ty.args.get(1).map_or_else(Ty::any, |arg| self.declared(arg));
                return Ty::map(key, value);
            }
            "Money" => {
                // A sum of money is always in one currency, named where it is declared, so two currencies never meet.
                let Some(cur) = ty.args.first() else {
                    self.err(&ty.span, "Money names its currency", Some("Money[eur]".into()));
                    return Ty::of(TyKind::Money(None));
                };
                if !(cur.name.len() == 3 && cur.name.bytes().all(|b| b.is_ascii_alphabetic())) {
                    self.err(
                        &ty.span,
                        format!("{} is not a currency, which is three letters", cur.name),
                        Some("Money[eur]".into()),
                    );
                }
                return Ty::of(TyKind::Money(Some(cur.name.to_uppercase())));
            }
            "List" => return Ty::list(arg(self)),
            "Option" => return Ty::opt(arg(self)),
            "Result" => {
                let ok = arg(self);
                let err = ty.args.get(1).map_or_else(Ty::any, |arg| self.declared(arg));
                return Ty::result(ok, err);
            }
            // A person's value whose subject this parameter does not name.
            "Personal" => return arg(self).personal(Whose::Other),
            // A copy that may be old, of a value this parameter does not name.
            "Replica" => {
                return arg(self)
                    .with_marks([&Marks { copies: BTreeSet::from([ANY_SOURCE.to_string()]), ..Marks::default() }]);
            }
            "secret" => return Ty::of(TyKind::Secret),
            _ => {}
        }
        if let Some(name) = ty.taken() {
            let kind = self.kinds.iter().find(|kind| kind.name == name);
            return kind.map_or_else(|| Ty::taken(&KindParam::named(name)), Ty::taken);
        }
        let prog = self.prog;
        let kinds = prog.kinds_of(&ty.name);
        let used = |checker: &mut Self| {
            let args = (0..kinds.len()).map(|at| ty.args.get(at).map_or_else(Ty::any, |arg| checker.declared(arg)));
            let args: Vec<Ty> = args.collect();
            checker.held_to(&ty.name, kinds, &args, &ty.span);
            Named { name: ty.name.clone(), args }
        };
        if prog.enums.contains(&ty.name) {
            return Ty::of(TyKind::Tag(Some(used(self))));
        }
        // A message is the row it was made from, with the fields it lists.
        if prog.records.contains(&ty.name) || prog.messages.contains(&ty.name) {
            return Ty::of(TyKind::Rec(used(self)));
        }
        if let Some(view) = prog.view(&ty.name) {
            if self.held {
                return self.row_of(view);
            }
            self.err(
                &ty.span,
                format!("{} is a view, whose rows a window reads, and is not kept or sent", ty.name),
                Some(format!("its rows are of the record {}", show_type(&view.of))),
            );
            return Ty::any();
        }
        // The names other languages give two of the kinds, each of which is no name of ours.
        if ["i64", "f64"].contains(&ty.name.as_str())
            && let Some(same) = foreign::kind(&ty.name)
        {
            let edit = Replace::Text { span: ty.span.clone(), old: ty.name.clone(), text: same.into(), short: None };
            self.err_edit(&ty.span, format!("{} is {same}", ty.name), Some(format!("write {same}")), vec![edit]);
            return number(if same == "Int" { Number::Int } else { Number::Float });
        }
        if prog.interfaces.get(&ty.name).is_some() || Ask::of(&ty.name).is_some() {
            self.err(
                &ty.span,
                format!("{} is an interface, what a kind can do, and no kind itself", ty.name),
                Some(format!("take any kind that has it: pure name[T: {0}](x: T)", ty.name)),
            );
            return Ty::any();
        }
        let names =
            prog.records.keys().chain(prog.enums.keys()).chain(prog.messages.keys()).chain(KINDS).chain(NUMBERS);
        let message = format!("unknown type {}", ty.name);
        // `T` where nothing takes it.
        if ty.name.len() == 1 && ty.args.is_empty() {
            let name = &ty.name;
            let help =
                format!("a pure, a record, or an enum takes a kind by its name: pure first[{name}](all: List[{name}])");
            self.err(&ty.span, message, Some(help));
        } else {
            self.err_name(&ty.span, message, &ty.name, names);
        }
        Ty::any()
    }

    // What is wrong with a written kind that holds something and does not say what, and how it says it.
    fn bare_said(&self, ty: &SType) -> (String, String) {
        let name = &ty.name;
        let help = match (name.as_str(), self.prog.kinds_of(name)) {
            ("Map", _) => "Map[Text, Int], with the kinds of its keys and of its values".into(),
            ("Result", _) => "Result[Id, Text], with the kind it holds when it was done, and when it was not".into(),
            (_, []) => format!("{name}[Kind], with the kind it holds"),
            (_, kinds) => {
                let (whole, with) = kinds_to_say(name, kinds);
                format!("{whole}, {with}")
            }
        };
        (format!("{name} says what it holds, {name}[...]"), help)
    }

    // A row of a record, of which nothing else is known: any kind for each it takes.
    fn unknown(&self, record: &str) -> Ty {
        let args = vec![Ty::any(); self.prog.kinds_of(record).len()];
        Ty::of(TyKind::Rec(Named { name: record.to_string(), args }))
    }

    // The kind of a place of a record or an enum, in the use of it that `of` is.
    fn place_of(&mut self, of: &Named, ty: &SType) -> Ty {
        let kinds = self.prog.kinds_of(&of.name);
        let around = std::mem::replace(&mut self.held, false);
        let place = self.with_kinds(kinds, |checker| checker.declared(ty));
        self.held = around;
        Given::said(kinds, &of.args).put(&place, &Ty::any())
    }

    // What `read` finds of a declaration that takes these kinds, which its places name.
    fn with_kinds<T>(&mut self, kinds: &'a [KindParam], read: impl FnOnce(&mut Self) -> T) -> T {
        let around = std::mem::replace(&mut self.kinds, kinds);
        let out = read(self);
        self.kinds = around;
        out
    }

    // The record a view or a message is of.
    fn record_of(&mut self, of: &SType) -> Named {
        match self.declared(of).kind {
            TyKind::Rec(of) => of,
            _ => Named::plain(&of.name),
        }
    }

    // How a value of one kind is made of another that is asked for, when there is one way a program most often means.
    fn turned(&self, got: &Ty, want: &Ty) -> Option<String> {
        use TyKind as K;
        Some(
            match (&got.kind, &want.kind) {
                (K::Duration, K::Number(Number::Int)) => {
                    "a Duration is counted in a unit: long / 1.ms, or long / 1.min"
                }
                (K::Time, K::Number(Number::Int)) => "the milliseconds of a Time are (time - Time.epoch) / 1.ms",
                (K::Number(Number::Int), K::Duration) => {
                    "a Duration has a unit, 10.min, and an Int n of milliseconds is n * 1.ms"
                }
                (K::Number(Number::Int), K::Time) => {
                    "the Time of an Int n of milliseconds since 1970 is Time.epoch + n * 1.ms"
                }
                (K::Time, K::Date) => "the day of a Time is of a zone: time.in_zone(\"Europe/Rome\").date()",
                (K::Zoned, K::Date) => "the day of a Zoned is its date()",
                (K::Zoned, K::Time) => "the instant of a Zoned is its time()",
                (K::Time, K::Zoned) => "a Time is read in a zone: time.in_zone(\"Europe/Rome\")",
                (K::List(_), K::Set(_)) => "a Set is made of a List, Set.of([1, 2]), and an empty one is Set.of([])",
                (K::List(_), K::Map(..)) => "a Map is made of a List of pairs, Map.of(pairs), and an empty one is [:]",
                (K::Set(_), K::List(_)) => "the values of a Set are a List: set.list()",
                (K::Map(..), K::List(_)) => "a Map gives a List of its keys(), its values(), or its entries()",
                _ => return self.part_of_row(got, want),
            }
            .into(),
        )
    }

    // The kind of what a component is given, or a pure: that of a row of a view too, which nothing keeps or sends.
    fn held(&mut self, ty: &SType) -> Ty {
        let around = std::mem::replace(&mut self.held, true);
        let out = self.declared(ty);
        self.held = around;
        out
    }

    // The kind of what a pure or a function is given or gives, or of what a `var` holds: a function's too.
    fn taken(&mut self, ty: &SType) -> Ty {
        let Some((gives, takes)) = ty.args.split_last().filter(|_| ty.name == FUNCTION) else {
            return self.held(ty);
        };
        Ty::func(takes.iter().map(|arg| self.taken(arg)).collect(), self.taken(gives))
    }

    // A key of a map, and what a set holds, is a value equal or not to another whole.
    fn key_kind(&mut self, of: &Ty, span: &Span) {
        if !self.is_key(of, &mut HashSet::new()) {
            let help = self.how(of, Ask::Key.name(), span);
            self.err(span, format!("{} is not a key", show(of)), Some(help));
        }
    }

    fn table(&self, record: &str) -> Option<&Ordered<Ty>> {
        self.built_in.get(record).or_else(|| self.dynamic.get(record))
    }

    fn fields_of(&self, record: &str) -> Vec<String> {
        if let Some(built) = self.table(record) {
            return built.keys().map(str::to_string).collect();
        }
        self.prog.fields_of(record).map(|field| field.name.clone()).collect()
    }

    fn names_in(&self, scope: &Scope) -> Vec<String> {
        let prog = self.prog;
        scope
            .keys()
            .into_iter()
            .chain(self.shared.keys())
            .chain(prog.flows.keys())
            .chain(prog.effects.keys())
            .map(str::to_string)
            .collect()
    }

    fn window_assigns(&mut self) {
        for (name, mut got, expr, at) in std::mem::take(&mut self.assigns) {
            let kept: Vec<(String, Ty)> = self
                .windows
                .iter()
                .filter_map(|(screen, names)| Some((screen.to_string(), names.get(&name)?.ty.clone())))
                .collect();
            for (screen, want) in kept {
                got = self.settle(expr, got, &want);
                if !fits(&got, &want) {
                    self.errors.push(TypeError {
                        span: expr.span.clone(),
                        message: format!("{name} is {} on screen {screen}, found {}", show(&want), show(&got)),
                        help: None,
                        replace: Vec::new(),
                        in_: at.clone(),
                        unshown: None,
                    });
                }
            }
        }
    }

    fn field_type(&mut self, of: &Named, name: &str) -> Option<Ty> {
        if let Some(built) = self.table(&of.name) {
            return built.get(name).cloned();
        }
        let prog = self.prog;
        if let Some(message) = prog.message(&of.name) {
            let of = self.behind[&of.name].clone();
            return ast::is_named(&message.fields, name).then(|| self.field_type(&of, name)).flatten();
        }
        let found = prog.record(&of.name)?.fields.iter().find(|field| field.name == name)?;
        Some(self.place_of(of, &found.ty))
    }

    // The kinds a tag holds, in the use of its enum that `of` is when it is known; none when no enum has it.
    fn held_by(&mut self, tag: &str, of: Option<&Named>) -> Option<Vec<Ty>> {
        let prog = self.prog;
        let one = prog.tags.get(tag)?;
        let open = Named::plain(one);
        let of = of.filter(|of| of.name == *one).unwrap_or(&open);
        let holds = &prog.enum_of(one)?.tag(tag)?.holds;
        Some(holds.iter().map(|ty| self.place_of(of, ty)).collect())
    }

    // Whether a value of a kind may be a key of a map and in a set (`value::key`): what a tag holds is to be one too.
    fn is_key(&mut self, of: &Ty, met: &mut HashSet<String>) -> bool {
        match &of.kind {
            TyKind::Any
            | TyKind::Number(_)
            | TyKind::Text
            | TyKind::Bool
            | TyKind::Id
            | TyKind::Time
            | TyKind::Duration
            | TyKind::Date
            | TyKind::Money(_)
            | TyKind::Bytes
            | TyKind::Tag(None) => true,
            TyKind::Taken(kind) => Ask::Key.is_asked(kind),
            TyKind::Tuple(all) => all.iter().all(|of| self.is_key(of, met)),
            TyKind::Tag(Some(of)) => {
                let prog = self.prog;
                let held = prog.enum_of(&of.name).filter(|_| met.insert(show(&Ty::of(TyKind::Tag(Some(of.clone()))))));
                held.into_iter().flat_map(|one| &one.tags).flat_map(|tag| &tag.holds).all(|ty| {
                    let of = self.place_of(of, ty);
                    self.is_key(&of, met)
                })
            }
            _ => false,
        }
    }

    // The rows a collection holds are what the program shows of it and writes into it. A collection whose rows nothing
    // says stays `any`, and two kinds of row written into one collection are a mistake.
    fn collections(&mut self) {
        let prog = self.prog;
        // A collection that says what it holds is held to it, by the writes and by the flows.
        for name in prog.shared.keys() {
            let shared = prog.shared_of(name).expect("a shared");
            let Some(ty) = &shared.ty else { continue };
            let want = self.declared(ty);
            if let TyKind::List(of) = &want.kind
                && !of.is_any()
            {
                let span = prog.span(*prog.shared.get(name).expect("a shared")).clone();
                self.learn(name, of, &span);
            }
        }
        for name in prog.flows.keys() {
            let flow = prog.flow(name).expect("a flow");
            if let Some(view) = prog.view(&flow.view)
                && prog.records.contains(&view.of.name)
            {
                let span = prog.span(*prog.flows.get(name).expect("a flow")).clone();
                let row = self.declared(&view.of);
                self.learn(&flow.collection, &row, &span);
            }
        }
        let bodies = prog.effects.keys().map(|name| &prog.effect(name).expect("an effect").body).chain(
            prog.tests.iter().filter_map(|at| match &prog.items[*at].kind {
                ItemKind::Test(test) => Some(&test.body),
                _ => None,
            }),
        );
        let mut writes = Vec::new();
        for body in bodies {
            collect_writes(body, prog, &mut writes);
        }
        for (root, record, span) in writes {
            let row = self.unknown(&record);
            self.learn(&root, &row, &span);
        }
        for name in prog.shared.keys() {
            let Some(of) = &prog.shared_of(name).expect("a shared").replica_of else { continue };
            if let Some(row) = self.rows.get(of).cloned()
                && !self.rows.contains(name)
            {
                self.rows.insert(name, row);
            }
        }
    }

    fn learn(&mut self, name: &str, row: &Ty, span: &Span) {
        match self.rows.get(name) {
            None => self.rows.insert(name, row.clone()),
            Some(known) => {
                if join(known, row).is_none() {
                    let message = format!("{name} holds {} and {}", show(known), show(row));
                    self.err(span, message, None);
                }
            }
        }
    }

    fn declare_shared(&mut self, item: &'a ast::Shared) {
        let mut t = self.expr(&item.init, &mut Scope::default());
        // A start is worked out when the program starts, before there is any state, so a pure it calls reads none.
        let mut reading: Vec<(&Span, &str, String)> = Vec::new();
        walk_expr(&item.init, &mut |e| {
            if let ExprKind::Call { name, .. } | ExprKind::Preview { name, .. } = &e.kind
                && self.prog.pures.contains(name)
                && let Some(read) = pure_reads(self.prog, name).first()
            {
                reading.push((&e.span, name, read.clone()));
            }
        });
        for (span, name, read) in reading {
            self.err(
                span,
                format!("{name} reads {read}, and the start of {} is worked out before there is any state", item.name),
                Some("a start calls only pures that read nothing but their arguments".into()),
            );
        }
        if let Some(ty) = &item.ty {
            let want = self.unmarked(ty, &item.name);
            t = self.settle(&item.init, t, &want);
            if !fits(&t, &want) {
                self.err(
                    &item.init.span,
                    format!("{} is {}, found {}", item.name, show(&want), show(&t)),
                    self.turned(&t, &want),
                );
            }
            t = want;
        }
        if let Some(of) = &item.replica_of
            && let Some(source) = self.shared.get(of)
        {
            t = source.clone();
        }
        if let TyKind::List(of) = &t.kind
            && of.is_any()
        {
            t = Ty::list(self.rows.get(&item.name).cloned().unwrap_or_else(Ty::any));
        }
        self.put_shared(&item.name, t);
    }

    // A shared value's kind, as what is read of it: what is read of a replica is a copy, row by row too, and what is read
    // of its source is the source now.
    fn put_shared(&mut self, name: &str, mut t: Ty) {
        let marks = self.marks_of(name);
        t.marks.copies.clear();
        t.marks.sources.clear();
        if let TyKind::List(of) = &mut t.kind {
            of.marks.copies.clear();
            of.marks.sources.clear();
            **of = of.with_marks([&marks]);
        }
        Rc::make_mut(&mut self.shared).insert(name, t.with_marks([&marks]));
    }

    // The shared state, which every body may read.
    fn state(&self) -> Scope<'static> {
        Scope { shared: Some(Rc::clone(&self.shared)), ..Scope::default() }
    }

    // What every body of a call may read: the shared state, and the names the server gives.
    fn globals(&self) -> Scope<'static> {
        Scope { globals: Some(Rc::clone(&self.globals)), ..self.state() }
    }

    // What a shared value's own name gives a value read from it.
    fn marks_of(&self, name: &str) -> Marks {
        self.marks.get(name).cloned().unwrap_or_default()
    }

    // What a pure gives by what it reads of the shared state, worked out once for every call of it.
    fn read_marks_of(&mut self, pure: &str) -> Marks {
        if let Some(found) = self.read_marks.get(pure) {
            return found.clone();
        }
        let mut out = Marks::default();
        for read in pure_reads(self.prog, pure) {
            if let Some(marks) = self.marks.get(read) {
                out.copies.extend(marks.copies.iter().cloned());
                out.sources.extend(marks.sources.iter().cloned());
            }
        }
        self.read_marks.insert(pure.to_string(), out.clone());
        out
    }

    // A row's own fields, which a view's or a message's `allow` names.
    fn row_scope(&mut self, of: &SType) -> Scope<'static> {
        let mut scope = self.globals();
        let of = self.record_of(of);
        if let Some(record) = self.prog.record(&of.name) {
            for field in &record.fields {
                let t = self.row_field(&of, field);
                scope.set(field.name.clone(), t);
            }
        }
        scope
    }

    // A field of a row as a name: a personal one is its person's, someone the row does not say is the caller.
    fn row_field(&mut self, of: &Named, field: &ast::Field) -> Ty {
        let t = self.place_of(of, &field.ty);
        if field.personal.is_some() { t.personal(Whose::Other) } else { t }
    }

    fn param_scope(&mut self, params: &[Param], scope: Scope<'static>) -> Scope<'static> {
        self.params_in(params, scope, Checker::declared)
    }

    // The same, with the kind of each as `kind` reads it: a pure's may be a function.
    fn params_in(
        &mut self,
        params: &[Param],
        mut scope: Scope<'static>,
        kind: impl Fn(&mut Self, &SType) -> Ty,
    ) -> Scope<'static> {
        for param in params {
            let t = kind(self, &param.ty);
            // `personal x of caller` is the caller's own, and of any other parameter someone else's.
            let t = match &param.personal {
                Some(of) => t.personal(if of == "caller" { Whose::Own } else { Whose::Other }),
                None => t,
            };
            scope.set(param.name.clone(), t);
        }
        scope
    }
}

// The names the server gives every call, which every body of an effect, a test, a view's `allow`, or a screen reads.
fn globals_of(prog: &Program) -> Ordered<Ty> {
    let mut out = Ordered::default();
    out.insert("caller", id());
    // The organisation a call runs in, in a program with a tenant.
    if prog.tenant.is_some() {
        out.insert("tenant", id());
    }
    out.insert("operator", id());
    out.insert("clock", id());
    out.insert("anyone", boolean());
    // A gate is a caller with an identity.
    for (_, gate) in prog.gates() {
        out.insert(gate.name.clone(), id());
    }
    out
}

// The places of the kinds the pures and the effects say they give, and of every kind inside them.
fn result_places(prog: &Program) -> HashSet<Span> {
    fn add(ty: &SType, out: &mut HashSet<Span>) {
        out.insert(ty.span.clone());
        for arg in &ty.args {
            add(arg, out);
        }
    }
    let mut out = HashSet::new();
    for name in prog.pures.keys() {
        add(&prog.pure(name).expect("a pure").ret, &mut out);
    }
    for name in prog.effects.keys() {
        if let Some(ret) = &prog.effect(name).expect("an effect").ret {
            add(ret, &mut out);
        }
    }
    out
}

// A body whose reading can teach a kind: an effect, which writes and gives a result, or a test, which sets what it
// starts from.
#[derive(Clone, Copy)]
enum Body<'a> {
    Effect(&'a ast::Effect, &'a Span),
    Test(&'a ast::Test),
}

// The bodies of a program and what each touches, found once from what is written: the shared values it names and those
// it writes, and the effects whose results it reads; and, by name, the bodies that name a shared value, and those that
// read an effect's result.
struct Bodies<'a> {
    all: Vec<Body<'a>>,
    writes: Vec<Vec<String>>,
    calls: Vec<Vec<String>>,
    readers: HashMap<String, Vec<usize>>,
    callers: HashMap<String, Vec<usize>>,
    effect_at: HashMap<&'a str, usize>,
}

impl<'a> Bodies<'a> {
    fn of(prog: &'a Program) -> Bodies<'a> {
        let mut all = Vec::new();
        let mut effect_at = HashMap::new();
        for (name, at) in prog.effects.iter() {
            effect_at.insert(name, all.len());
            all.push(Body::Effect(prog.effect(name).expect("an effect"), prog.span(*at)));
        }
        for item in &prog.items {
            if let ItemKind::Test(test) = &item.kind {
                all.push(Body::Test(test));
            }
        }
        let mut bodies = Bodies {
            writes: vec![Vec::new(); all.len()],
            calls: vec![Vec::new(); all.len()],
            readers: HashMap::new(),
            callers: HashMap::new(),
            effect_at,
            all,
        };
        for at in 0..bodies.all.len() {
            let (stmts, test) = match bodies.all[at] {
                Body::Effect(effect, _) => (&effect.body, false),
                Body::Test(test) => (&test.body, true),
            };
            let mut named: Vec<&str> = Vec::new();
            let mut writes: Vec<&str> = Vec::new();
            let mut calls: Vec<&str> = Vec::new();
            let add = |list: &mut Vec<&'a str>, name: &'a str| {
                if !list.contains(&name) {
                    list.push(name);
                }
            };
            walk_stmts(stmts, &mut |e| match &e.kind {
                ExprKind::Name(name) if prog.shared.contains(name) => add(&mut named, name),
                ExprKind::Call { name, .. } if prog.effects.contains(name) => add(&mut calls, name),
                _ => {}
            });
            each_stmt(stmts, &mut |stmt| match &stmt.kind {
                StmtKind::Write { path, .. } if prog.shared.contains(&path.root) => {
                    add(&mut named, &path.root);
                    add(&mut writes, &path.root);
                }
                StmtKind::Drop(path) if prog.shared.contains(&path.root) => add(&mut named, &path.root),
                // A test sets a shared value it starts from with `=`.
                StmtKind::Assign { name, .. } if test && prog.shared.contains(name) => {
                    add(&mut named, name);
                    add(&mut writes, name);
                }
                _ => {}
            });
            for name in named {
                bodies.readers.entry(name.to_string()).or_default().push(at);
            }
            for name in &calls {
                bodies.callers.entry((*name).to_string()).or_default().push(at);
            }
            bodies.writes[at] = writes.into_iter().map(str::to_string).collect();
            bodies.calls[at] = calls.into_iter().map(str::to_string).collect();
        }
        bodies
    }

    // The effects that say no result, give one, and whose result a body reads, each after the effects whose results it
    // reads. Effects that call each other are refused before kinds are read, so there is always such an order.
    fn result_order(&self) -> Vec<usize> {
        let needed: Vec<bool> = (0..self.all.len())
            .map(|at| match self.all[at] {
                Body::Effect(effect, _) => {
                    effect.ret.is_none()
                        && self.callers.contains_key(&effect.name)
                        && any_stmt(&effect.body, &|stmt| matches!(stmt.kind, StmtKind::Result(_)))
                }
                Body::Test(_) => false,
            })
            .collect();
        // Each effect is left once every effect it reads the result of is; one already met is not met again.
        let mut seen = vec![false; self.all.len()];
        let mut order = Vec::new();
        for start in (0..self.all.len()).filter(|at| needed[*at]) {
            if seen[start] {
                continue;
            }
            seen[start] = true;
            let mut path: Vec<(usize, usize)> = vec![(start, 0)];
            while let Some(&(at, next)) = path.last() {
                let Some(callee) = self.calls[at].get(next) else {
                    order.push(at);
                    path.pop();
                    continue;
                };
                path.last_mut().expect("a step").1 += 1;
                let callee = self.effect_at[callee.as_str()];
                if needed[callee] && !seen[callee] {
                    seen[callee] = true;
                    path.push((callee, 0));
                }
            }
        }
        order
    }
}

// How deep a kind is learned from what is written: one deeper is said by the program.
const LEARNED: usize = 16;

// The kind two sayings of one value share, when it is more known than what was known: never deeper than one a program
// means, so that a value written from itself, `xs <- [xs]`, is not learned without end.
fn more_known(known: &Ty, said: &Ty) -> Option<Ty> {
    fn deeper(t: &Ty, than: usize) -> bool {
        than == 0 || t.holds().into_iter().any(|of| deeper(of, than - 1))
    }
    let now = refine(known, said)?;
    (!deeper(&now, LEARNED + 1) && show(&now) != show(known)).then_some(now)
}

// Each write of a whole row of a record into a collection, `rows[id] <- Row { ... }`: the collection, the record, and
// where.
fn collect_writes(stmts: &[Stmt], prog: &Program, out: &mut Vec<(String, String, Span)>) {
    for stmt in stmts {
        if let StmtKind::Write { path, expr, .. } = &stmt.kind
            && path.steps.len() == 1
            && matches!(path.steps[0], Step::Index(_))
            && let ExprKind::Record { name, .. } = &expr.kind
            && prog.records.contains(name)
        {
            out.push((path.root.clone(), name.clone(), stmt.span.clone()));
        }
        for block in inner_blocks(stmt) {
            collect_writes(block, prog, out);
        }
    }
}

// ---- the items
impl<'a> Checker<'a> {
    fn flow(&mut self, flow: &'a ast::Flow) {
        let prog = self.prog;
        let Some(where_) = &flow.where_ else { return };
        let mut scope = self.param_scope(&flow.params, self.globals());
        if let Some(view) = prog.view(&flow.view)
            && let Some(record) = prog.record(&view.of.name)
        {
            let of = self.record_of(&view.of);
            // A row's own fields are what the condition names. The caller and the parameters stay what they are.
            for field in &record.fields {
                if field.name != "caller" && !flow.params.iter().any(|param| param.name == field.name) {
                    let t = self.row_field(&of, field);
                    scope.set(field.name.clone(), t);
                }
            }
        }
        self.need(where_, &mut scope, &boolean());
    }

    // Reads a pure, or, when it is said what it is given, what it is with that.
    fn pure(&mut self, pure: &'a ast::Pure, stood: Option<Stood>) {
        // A pure reads its arguments and the shared state, wherever it is called: what a call or a window has besides,
        // the caller, the clock, a secret, is given to it as an argument.
        let kinds = std::mem::replace(&mut self.kinds, &pure.kinds);
        let mut scope = self.params_in(&pure.params, self.state(), Checker::taken);
        let want = match stood {
            None => self.taken(&pure.ret),
            Some(stood) => stood.put_in(&pure.params, &mut scope),
        };
        let around = self.within.replace(&pure.name);
        self.gives = Some(Gives { name: pure.name.clone(), kind: Wanted::Said(want.clone()), effect: false });
        self.ask(&pure.body, &want);
        let got = self.expr(&pure.body, &mut scope);
        self.gives = None;
        let got = self.given(&pure.name, &pure.body, got, &want);
        self.bare_result(&pure.ret, Some(&got));
        (self.within, self.kinds) = (around, kinds);
    }

    // What a pure's body is made from, the pure typed first when it has not been, with those it calls back.
    fn pure_marks(&mut self, name: &str) -> Marks {
        if let Some(known) = self.made_from.get(name) {
            return known.clone();
        }
        let prog = self.prog;
        let round = &rounds(prog)[self.round_of[name]];
        // Each is read as itself, and not as a part of the body that calls it: once, with what it says kept.
        let at = std::mem::take(&mut self.at);
        let asserting = std::mem::replace(&mut self.asserting, false);
        let probing = std::mem::replace(&mut self.probing, true);
        let unsaid = self.unsaid.take();
        let gives = self.gives.take();
        let lines = std::mem::take(&mut self.lines);
        let let_call = self.let_call.take();
        let mut more = comes_back(prog, round);
        if more {
            self.made_from.extend(round.iter().map(|one| (one.clone(), Marks::default())));
        }
        while more {
            more = false;
            for one in round {
                more |= self.pure_body(one);
            }
        }
        self.probing = false;
        for one in round {
            self.pure_body(one);
        }
        (self.at, self.asserting, self.probing, self.unsaid) = (at, asserting, probing, unsaid);
        (self.gives, self.lines, self.let_call) = (gives, lines, let_call);
        self.made_from[name].clone()
    }

    // Reads a pure. Whether its body is made from more than was known.
    fn pure_body(&mut self, name: &str) -> bool {
        let pure = self.prog.pure(name).expect("a pure");
        self.at = format!("pure {name}");
        self.pure(pure, None);
        let mut from = Marks::default();
        for part in std::iter::once(&pure.body).chain(leaving(&pure.body)) {
            from.add(&self.came(part));
        }
        self.made_from.insert(name.to_string(), from.clone()).as_ref() != Some(&from)
    }

    // An effect's body, and the first result it gives, which is what it gives when it says no kind.
    fn effect(&mut self, effect: &'a ast::Effect, span: &Span) -> Option<Ty> {
        for param in &effect.params {
            // An effect files a person's value under the person, whom its parameter names.
            if param.ty.name == "Personal" {
                let shown = show_type(param.ty.args.first().unwrap_or(&param.ty));
                self.err(
                    &param.ty.span,
                    format!("{} is a person's only as a parameter that names whose it is", param.name),
                    Some(format!("personal {} of caller: {shown}", param.name)),
                );
            }
        }
        let mut scope = self.param_scope(&effect.params, self.globals());
        // `now` is the time of the event the effect makes, so a replay reads the same one.
        scope.set("now", time());
        let mut ctx = Ctx { effect: Some(effect), result: None };
        let want = effect.ret.as_ref().map(|ret| self.declared(ret));
        let kind = want.clone().map_or(Wanted::Nothing, Wanted::Said);
        self.gives = Some(Gives { name: effect.name.clone(), kind, effect: true });
        self.stmts(&effect.body, &mut scope, &mut ctx);
        self.gives = None;
        if let Some(ret) = &effect.ret {
            // A result that does not say what it holds is told what its body gives, when that is known.
            self.bare_result(ret, ctx.result.as_ref());
        }
        if let Some(want) = want
            && !ends(&effect.body)
        {
            if any_stmt(&effect.body, &|stmt| matches!(stmt.kind, StmtKind::Result(_))) {
                self.err(
                    span,
                    format!("{} returns {}, and a way through it gives no result", effect.name, show(&want)),
                    Some("each branch of its last if or match gives one, or rejects: if found { a } else { b }".into()),
                );
            } else {
                self.err(span, format!("{} returns {} and gives no result", effect.name, show(&want)), None);
            }
        }
        ctx.result
    }

    // A result written `List` or `Option`, or with one inside, `Option[List]`, which does not say what it holds: each
    // such place is told the kind the body gives there, with the edit that writes it, when the body says it. Said once,
    // where the pure or the effect is read, and never by a call that reads the result first.
    fn bare_result(&mut self, ret: &SType, got: Option<&Ty>) {
        let mut places = Vec::new();
        bare_places(self.prog, ret, got, &mut places);
        if places.is_empty() || self.silent() || !self.bare.insert(ret.span.clone()) {
            return;
        }
        let whole = filled(self.prog, ret, got).map(|ret| show_type(&ret));
        for (written, known) in places {
            let (message, says) = self.bare_said(written);
            match known {
                Some(known) => {
                    let shown = show(&known);
                    let help = format!("{}, as the body gives", whole.as_deref().unwrap_or(&shown));
                    let replace = vec![Replace::Text {
                        span: written.span.clone(),
                        old: written.name.clone(),
                        text: shown,
                        short: None,
                    }];
                    self.err_edit(&written.span, message, Some(help), replace);
                }
                None => self.err(&written.span, message, Some(says)),
            }
        }
    }

    fn test(&mut self, test: &'a ast::Test) {
        // What a test can ask of the run so far, which the runtime puts in scope for it and nowhere else.
        let mut scope = self.globals();
        scope.set("presence", rec("Presence"));
        scope.set("history", rec("History"));
        // A test compares the names in the history with the names of effects, each the text of its name.
        let prog = self.prog;
        let names = self.effect_names.get_or_insert_with(|| {
            let mut names = Ordered::default();
            for name in prog.effects.keys() {
                names.insert(name, text());
            }
            Rc::new(names)
        });
        scope.effects = Some(Rc::clone(names));
        self.stmts(&test.body, &mut scope, &mut Ctx::none());
    }

    // A step of a migration reads the fields the record had, which the program no longer declares. The first step says
    // them with their kinds, `migrate Order 1 -> 2 (price: Int)`; a later step reads what the step before it wrote, and a
    // name that was not written is a mistake. The last step makes the record as it is now, and that is held to the record.
    fn migrate(&mut self, index: usize, item: &'a ast::Migrate) {
        if Some(&item.to) != self.prog.version.get(&item.record) {
            self.made(index);
            return;
        }
        let mut scope = self.step_scope(index, item);
        self.migrating = true;
        let got = self.expr(&item.body, &mut scope);
        self.migrating = false;
        self.step_said(index, item);
        // The row it makes is of the kinds the row it reads was of.
        let kinds = self.prog.kinds_of(&item.record).iter().map(Ty::taken);
        let want = Ty::of(TyKind::Rec(Named { name: item.record.clone(), args: kinds.collect() }));
        let got = self.settle(&item.body, got, &want);
        if !fits(&got, &want) {
            self.err(
                &item.body.span,
                format!("a migration of {0} makes {0}, found {1}", item.record, show(&got)),
                None,
            );
        }
    }

    // What a step reads: what the step before it made, or, for the first, what it says it reads. A first step that says
    // nothing has each name it reads gathered, and said at its end.
    fn step_scope(&mut self, index: usize, item: &ast::Migrate) -> Scope<'static> {
        let mut scope = Scope::default();
        let span = self.prog.span(index).clone();
        let before = self.step_before(item);
        if !matches!(before, Before::First) && item.reads.is_some() {
            self.err(
                &span,
                format!(
                    "migrate {} {} -> {} reads what the step before it made, and says nothing of it",
                    item.record, item.from, item.to
                ),
                Some(format!("migrate {} {} -> {} {{ ... }}", item.record, item.from, item.to)),
            );
        }
        match &before {
            Before::Made(fields) => {
                for (name, ty) in fields.iter() {
                    scope.set(name, ty.clone());
                }
                return scope;
            }
            // The step before is a mistake, said where it is.
            Before::Mistaken => {
                self.unsaid = Some((Vec::new(), false));
                return scope;
            }
            Before::First => {}
        }
        let Some(reads) = &item.reads else {
            self.unsaid = Some((Vec::new(), true));
            return scope;
        };
        for (at, param) in reads.iter().enumerate() {
            // A field said twice would be read as the second, with the first hidden behind it.
            if reads[..at].iter().any(|before| before.name == param.name) {
                let once: Vec<String> = steps::said(item)
                    .enumerate()
                    .filter(|(one, said)| !reads[..*one].iter().any(|before| before.name == said.name))
                    .map(|(_, said)| format!("{}: {}", said.name, show_type(&said.ty)))
                    .collect();
                self.err(
                    &param.span,
                    format!(
                        "the first step of a migration of {} says the fields it reads, each once, and {} is said twice",
                        item.record, param.name
                    ),
                    Some(format!("migrate {} {} -> {} ({}) {{", item.record, item.from, item.to, once.join(", "))),
                );
            }
            if param.secret {
                self.err(
                    &param.span,
                    format!("a row holds no secret, and a step reads {} by its kind", param.name),
                    Some(format!("{}: {}", param.name, show_type(&param.ty))),
                );
            }
            // Whose a field was is said by the row it was in.
            if let Some(of) = &param.personal
                && !reads.iter().any(|other| other.name == *of)
            {
                self.err(
                    &param.span,
                    format!("personal of {of} is not a field the step reads"),
                    Some(format!("{of}: Id, personal {} of {of}: {}", param.name, show_type(&param.ty))),
                );
            }
        }
        // One that says only what changed reads the fields it leaves, which are said for it, and those it says.
        if item.rest {
            self.unsaid = Some((Vec::new(), true));
        }
        self.param_scope(reads, scope)
    }

    // The names a first step read without saying them, said at the step.
    fn step_said(&mut self, index: usize, item: &ast::Migrate) {
        let Some((unsaid, first)) = self.unsaid.take() else { return };
        if unsaid.is_empty() || !first {
            return;
        }
        let span = self.prog.span(index).clone();
        // A field the record still has is offered with its kind now, and whose it is, which is most often what it was.
        let record = self.prog.record(&item.record);
        let read = steps::said(item).map(|param| match &param.personal {
            Some(of) => format!("personal {} of {of}: {}", param.name, show_type(&param.ty)),
            None => format!("{}: {}", param.name, show_type(&param.ty)),
        });
        let kinds: Vec<String> = read
            .chain(unsaid.iter().map(|name| {
                let now = record.and_then(|record| record.fields.iter().find(|field| field.name == *name));
                let kind = now.map_or_else(|| "...".to_string(), |field| show_type(&field.ty));
                match now.and_then(|field| field.personal.as_ref()) {
                    Some(of) => format!("personal {name} of {of}: {kind}"),
                    None => format!("{name}: {kind}"),
                }
            }))
            .collect();
        self.err(
            &span,
            format!(
                "the first step of a migration of {} says the fields it reads, with their kinds: {}",
                item.record,
                unsaid.join(", ")
            ),
            Some(format!("migrate {} {} -> {} ({}) {{", item.record, item.from, item.to, kinds.join(", "))),
        );
    }

    // What the migration into this step's version made, as the fields it has: none for the first step, and none inside
    // for one whose step before is a mistake.
    fn step_before(&mut self, item: &ast::Migrate) -> Before {
        let prog = self.prog;
        let before: Vec<usize> = prog
            .items
            .iter()
            .enumerate()
            .filter(|(_, other)| matches!(&other.kind, ItemKind::Migrate(other) if other.record == item.record && other.to == item.from))
            .map(|(at, _)| at)
            .collect();
        match before.first() {
            None => Before::First,
            Some(at) => self.made(*at).map_or(Before::Mistaken, Before::Made),
        }
    }

    // A step that is not the last makes the record as it was, which the program does not declare, so its literal is
    // read field by field and not held to the record. It is read once.
    fn made(&mut self, index: usize) -> Option<Ordered<Ty>> {
        if let Some(shape) = self.shapes.get(&index) {
            return shape.clone();
        }
        self.shapes.insert(index, None);
        let prog = self.prog;
        let ItemKind::Migrate(item) = &prog.items[index].kind else { unreachable!() };
        let mut scope = self.step_scope(index, item);
        let ExprKind::Record { fields, .. } = &item.body.kind else {
            // Read as the record now, its fields would be mistakes of their own: the literal is what to write.
            self.unsaid = None;
            self.err(
                &item.body.span,
                format!(
                    "a step of a migration of {0} before the last is a record literal, the {0} as it was at version {1}",
                    item.record, item.to
                ),
                Some(format!("{} {{ ... }}, with an if inside a field", item.record)),
            );
            return None;
        };
        let mut out = Ordered::default();
        for field in fields {
            let t = self.expr(&field.value, &mut scope);
            if out.contains(&field.name) {
                self.err(&field.value.span, format!("{} is given twice", field.name), None);
            }
            out.insert(field.name.clone(), t);
        }
        self.step_said(index, item);
        self.shapes.insert(index, Some(out.clone()));
        Some(out)
    }

    // A rule of the state reads the state and nothing else: not who calls, nor when, so it holds or not of the state.
    fn invariant(&mut self, item: &'a ast::Invariant, span: &Span) {
        let mut scope = self.state();
        let got = self.expr(&item.expr, &mut scope);
        if !fits(&got, &boolean()) {
            self.err(
                span,
                format!("an invariant is a Bool, found {}", show(&got)),
                Some("invariant stock >= 0".into()),
            );
        }
    }

    fn every(&mut self, item: &'a ast::Every, span: &Span) {
        if item.ms <= 0.0 {
            self.err(span, "every needs a time that is more than nothing", Some("every 1.min { tick() }".into()));
        }
        if let Some(daily) = &item.daily {
            if (item.ms - 86_400_000.0).abs() > f64::EPSILON {
                self.err(
                    &daily.span,
                    "a time of day is for every 1.day",
                    Some("every 1.day at \"03:00\" in \"Europe/Rome\"".into()),
                );
            }
            if Zone::of(&daily.zone).is_none() {
                self.err(
                    &daily.span,
                    format!("{} is not a time zone", daily.zone),
                    Some("a name such as Europe/Rome, America/New_York, or UTC".into()),
                );
            }
        }
        let mut scope = self.globals();
        self.call_effect(&item.name, &item.args, &mut scope, span, "every");
    }

    // Every place that names an effect to run, a button, an input, `after`, `stop`, an `else`, `every`, says one that
    // the program has, with the arguments it takes. A name that is not one is a mistake, with the nearest.
    fn call_effect(&mut self, name: &str, args: &'a [Expr], scope: &mut Scope, span: &Span, at: &str) {
        let prog = self.prog;
        if let Some(effect) = prog.effect(name) {
            self.call_args(name, &effect.params, args, scope, span);
            return;
        }
        for arg in args {
            self.expr(arg, scope);
        }
        if prog.pures.contains(name) {
            self.err(span, format!("{name} is a pure, and {at} runs an effect"), None);
        } else {
            self.err_name(span, format!("unknown effect {name}"), name, prog.effects.keys());
        }
    }
}

// ---- statements
impl<'a> Checker<'a> {
    fn stmts(&mut self, body: &'a [Stmt], scope: &mut Scope, ctx: &mut Ctx<'a>) {
        for stmt in body {
            self.stmt(stmt, scope, ctx);
        }
    }

    #[allow(clippy::too_many_lines)]
    fn stmt(&mut self, stmt: &'a Stmt, scope: &mut Scope, ctx: &mut Ctx<'a>) {
        let prog = self.prog;
        match &stmt.kind {
            // An `allow` answers yes or no, and ends nothing.
            StmtKind::Allow(expr) => {
                let gives = self.gives.take();
                self.need(expr, scope, &boolean());
                self.gives = gives;
            }
            StmtKind::Cases { of, cases, goes_on } => {
                let t = self.expr(of, scope);
                if !self.cases(&t, cases, &stmt.span, *goes_on)
                    && let ExprKind::Name(name) = &of.kind
                {
                    // What is wrong with a case is said once, and not again by the condition it is.
                    scope.set(name.clone(), Ty::any());
                }
            }
            StmtKind::Let { name, shape, ty, expr } => {
                // `let x = effect(...)` is a call of an effect on a line of its own, which gives its result; the lines of a
                // value call none.
                if let ExprKind::Call { name: called, .. } = &expr.kind
                    && prog.effects.contains(called)
                    && !self.in_a_value()
                {
                    self.let_call = Some(expr.id);
                }
                let t = self.named(name, ty.as_ref(), expr, scope);
                scope.set(name.clone(), self.shaped(shape.as_deref(), t));
                self.let_call = None;
            }
            StmtKind::Local { name, ty, expr }
            | StmtKind::Presence { name, ty, expr, .. }
            | StmtKind::Own { name, ty, expr }
            | StmtKind::Derived { name, ty, expr } => {
                let t = self.named(name, ty.as_ref(), expr, scope);
                scope.set(name.clone(), t);
            }
            StmtKind::Assign { name, expr } => {
                // A test says what a secret of the environment holds, which it reads from no environment.
                if ctx.effect.is_none()
                    && let Some(secret) = prog.secret(name)
                {
                    self.need(expr, scope, &text());
                    if secret.source != Source::Env {
                        self.err(
                            &stmt.span,
                            format!("{name} is {}, and a test says what a secret of env holds", secret.source.name()),
                            None,
                        );
                    }
                    return;
                }
                let got = self.expr(expr, scope);
                // A test sets a shared value it starts from, which says its kind as a write does.
                if ctx.effect.is_none() && scope.is_shared(name) {
                    self.learn_kind(name, got.clone());
                }
                match scope.get(name).cloned() {
                    Some(want) => {
                        let got = self.settle(expr, got, &want);
                        if !fits(&got, &want) {
                            self.err(
                                &expr.span,
                                format!("{name} is {}, found {}", show(&want), show(&got)),
                                self.turned(&got, &want),
                            );
                        }
                    }
                    None => {
                        if ctx.effect.is_some() {
                            self.assigns.push((name.clone(), got, expr, self.at.clone()));
                        }
                    }
                }
            }
            StmtKind::Write { path, expr, .. } => self.write(path, expr, &stmt.span, scope),
            StmtKind::Drop(path) => {
                self.path(path, scope, &stmt.span, false);
            }
            StmtKind::If { cond, then, els } => {
                self.condition(cond, scope);
                let mut inner = scope.inner();
                self.bind_pattern(cond, &mut inner);
                self.stmts(then, &mut inner, ctx);
                self.stmts(els, &mut scope.inner(), ctx);
            }
            StmtKind::For { item, shape, list, limit, body } => {
                let t = self.expr(list, scope);
                if !matches!(t.kind, TyKind::List(_) | TyKind::Any) {
                    self.err(&list.span, format!("a for walks a list, found {}", show(&t)), None);
                }
                if *limit < 1 || *limit > FOR_ITEMS_MOST {
                    let clamped = (*limit).clamp(1, FOR_ITEMS_MOST);
                    self.err(
                        &stmt.span,
                        format!("limit {limit} of a for is from 1 to {FOR_ITEMS_MOST}"),
                        Some(format!("for {item} in {} limit {clamped} {{ ... }}", show_expr(list))),
                    );
                }
                let mut inner = scope.inner();
                let each = match &t.kind {
                    TyKind::List(of) => of.with_marks([&t.marks]),
                    _ => Ty::any(),
                };
                inner.set(item.clone(), self.shaped(shape.as_deref(), each));
                self.stmts(body, &mut inner, ctx);
            }
            StmtKind::Call { name, args, in_, .. } => self.call_stmt(name, args, in_.as_ref(), &stmt.span, scope),
            StmtKind::After(after) => {
                self.organisation(after.in_.as_ref(), scope);
                self.after(after, &stmt.span, scope);
            }
            StmtKind::Stop { name, args } => self.call_effect(name, args, scope, &stmt.span, "stop"),
            StmtKind::Reject(expr) => self.need(expr, scope, &text()),
            StmtKind::Forget(subject) => {
                let t = self.expr(subject, scope);
                if !fits(&t, &id()) {
                    self.err(&subject.span, format!("forget names a person by Id, found {}", show(&t)), None);
                }
            }
            StmtKind::At { body, .. } | StmtKind::QueueFull { body, .. } | StmtKind::GateCall { body, .. } => {
                self.stmts(body, &mut scope.inner(), ctx);
            }
            StmtKind::Result(expr) => {
                let mut got = self.expr(expr, scope);
                if let Some(effect) = ctx.effect
                    && let Some(ret) = &effect.ret
                {
                    let want = self.declared(ret);
                    got = self.settle(expr, got, &want);
                    if !fits(&got, &want) {
                        self.err(
                            &expr.span,
                            format!("{} returns {}, found {}", effect.name, show(&want), show(&got)),
                            self.turned(&got, &want),
                        );
                    }
                }
                // `ok(id)` says what it holds when it was done, and another branch what it holds when it was not.
                ctx.result = match ctx.result.take() {
                    Some(before) => Some(refine(&before, &got).unwrap_or(before)),
                    None => Some(got),
                };
            }
            StmtKind::Expect(expr) => {
                self.asserting = true;
                self.need(expr, scope, &boolean());
                self.asserting = false;
            }
            StmtKind::Session(name) => scope.set(name.clone(), id()),
            StmtKind::Database { name, .. } => match prog.secret(name) {
                None => self.err(&stmt.span, format!("{name} is not a connection of this program"), None),
                Some(secret) if matches!(secret.source, Source::Sqlite | Source::Postgres | Source::Mysql) => {}
                Some(secret) => self.err(
                    &stmt.span,
                    format!("{name} is no database of SQL, but {}", secret.source.name()),
                    match secret.source {
                        Source::Model => Some(format!("say what it answers: {name}.ask(_) -> \"...\"")),
                        Source::Http => Some(format!("say what it answers: {name}.get(\"/path\") -> \"...\"")),
                        _ => None,
                    },
                ),
            },
            StmtKind::Answers(answers) => self.answers(answers, &stmt.span, scope),
            StmtKind::Tell { op, arg, args, in_ } => {
                self.organisation(in_.as_ref(), scope);
                match prog.screen(arg).filter(|_| op == "go") {
                    Some(screen) => self.call_args(arg, &screen.params, args, scope, &stmt.span),
                    None => {
                        for given in args {
                            let got = self.expr(given, scope);
                            if op == "download" && !fits(&got, &text()) {
                                self.err(&given.span, format!("a download is Text, found {}", show(&got)), None);
                            }
                        }
                    }
                }
            }
            StmtKind::Unmatched | StmtKind::Close(_) | StmtKind::ExpectFailure(_) | StmtKind::ExpectReject(_) => {}
            StmtKind::Var { .. }
            | StmtKind::Each { .. }
            | StmtKind::While { .. }
            | StmtKind::Return(_)
            | StmtKind::Break
            | StmtKind::Continue => unreachable!("a line of a block that gives a value"),
        }
    }

    // `x is some(found)` names what x holds, for the rest of an `and` and for the block the condition guards.
    fn bind_pattern(&mut self, cond: &'a Expr, scope: &mut Scope) {
        match &cond.kind {
            ExprKind::Is { a, pattern: Pattern::Tag(tag, names) } => {
                if names.is_empty() {
                    return;
                }
                let Some(of) = self.types.get(&a.id).cloned() else { return };
                let marks = all_marks(&of);
                // What is no tag of the enum holds nothing known, which was said where it is asked.
                let held = match within(&of) {
                    TyKind::Tag(of) => self.held_by(tag, of.as_ref()).unwrap_or_default(),
                    _ => Vec::new(),
                };
                for (at, name) in names.iter().enumerate().filter(|(_, name)| !name.is_empty()) {
                    scope.set(name.clone(), held.get(at).map_or_else(Ty::any, |of| of.with_marks([&marks])));
                }
            }
            ExprKind::Is { a, pattern } => {
                let Some(name) = pattern.named().next() else { return };
                // The condition was read just before, and what it asks of with it.
                let held = match (pattern, self.types.get(&a.id)) {
                    (Pattern::Held(_) | Pattern::Shape(_), Some(t)) => t.clone(),
                    (Pattern::Some(_), Some(Ty { kind: TyKind::Opt(of), marks }))
                    | (Pattern::Ok(_), Some(Ty { kind: TyKind::Result(of, _), marks }))
                    | (Pattern::Err(_), Some(Ty { kind: TyKind::Result(_, of), marks })) => of.with_marks([marks]),
                    _ => Ty::any(),
                };
                scope.set(name.clone(), held);
            }
            ExprKind::Binop { op, a, b } if op == "and" => {
                self.bind_pattern(a, scope);
                self.bind_pattern(b, scope);
            }
            _ => {}
        }
    }

    fn condition(&mut self, cond: &'a Expr, scope: &mut Scope) {
        let got = self.expr(cond, scope);
        self.truth(cond, &got, "a condition is");
    }

    // What says whether is a Bool. An Option is asked whether it holds anything, or for what it holds: `some(false)`
    // taken for a yes would let in whom a program keeps out.
    fn truth(&mut self, e: &Expr, got: &Ty, what: &str) {
        if !matches!(got.kind, TyKind::Any | TyKind::Bool) {
            self.err(&e.span, format!("{what} a Bool, found {}", show(got)), self.asked_as(e, got));
        }
    }

    // What asks of a value that is no Bool what a program that takes it for one means.
    fn asked_as(&self, e: &Expr, got: &Ty) -> Option<String> {
        if is_literal(e) || matches!(e.kind, ExprKind::Text(_)) {
            return None;
        }
        let shown = show_written(e);
        let calls = !self.at.starts_with("pure ");
        Some(match &got.kind {
            TyKind::Opt(of) if of.kind == TyKind::Bool => format!("{shown} is some(held) and held"),
            TyKind::Opt(of) if of.kind == TyKind::Id && calls => {
                format!("{shown} == some(caller), whether it is who calls, or {shown} is some, whether there is one")
            }
            TyKind::Opt(_) => format!("{shown} is some, whether there is one"),
            TyKind::Id if matches!(&e.kind, ExprKind::Name(name) if name == "caller") => {
                "anyone, whoever calls, or caller == operator, whether the operator does".into()
            }
            TyKind::Id if calls => format!("caller == {shown}, whether it is who calls"),
            TyKind::Number(_) => format!("{shown} > 0, whether there is any"),
            TyKind::Text => format!("{shown} != \"\", whether there is any"),
            TyKind::List(_) | TyKind::Set(_) | TyKind::Map(..) => {
                format!("{shown}.length() > 0, whether it holds anything")
            }
            _ => return None,
        })
    }

    fn need(&mut self, expr: &'a Expr, scope: &mut Scope, want: &Ty) {
        let got = self.expr(expr, scope);
        if want.kind == TyKind::Bool && matches!(got.kind, TyKind::Opt(_)) {
            self.truth(expr, &got, "expected");
            return;
        }
        let got = self.settle(expr, got, want);
        if !fits(&got, want) {
            let help = if want.kind == TyKind::Bool { self.asked_as(expr, &got) } else { self.turned(&got, want) };
            self.err(&expr.span, format!("expected {}, found {}", show(want), show(&got)), help);
        }
    }

    // A path that is written names a row that is there or is made by it: each row it reads by index is the row, and not
    // an Option, so a field that is an Option itself is written as one.
    fn path(&mut self, path: &'a Path, scope: &mut Scope, span: &Span, writing: bool) -> Ty {
        let Some(mut t) = scope.get(&path.root).or_else(|| self.shared.get(&path.root)).cloned() else {
            let names = self.names_in(scope);
            self.err_name(
                &path.span,
                format!("unknown name {}", path.root),
                &path.root,
                names.iter().map(String::as_str),
            );
            return Ty::any();
        };
        for (index, step) in path.steps.iter().enumerate() {
            match step {
                Step::Index(i) => {
                    let key = self.expr(i, scope);
                    let shared = (index == 0 && self.is_shared(&path.root, scope)).then_some(path.root.as_str());
                    t = self.indexed(&t, &key, &i.span, shared);
                    if writing && let TyKind::Opt(of) = t.kind {
                        t = *of;
                    }
                }
                Step::Field { name, at, .. } => {
                    self.found.step_rec.insert(place_of(step), field_record(&t).map(|of| of.name.clone()));
                    t = self.field_of(&t, name, at.as_ref().unwrap_or(span));
                }
            }
        }
        t
    }

    // What a write says of the kind of a shared value, while the kinds are learned.
    fn learn_kind(&mut self, name: &str, said: Ty) {
        let Some(learning) = &mut self.learning else { return };
        let now = match learning.get(name) {
            Some(before) => refine(before, &said),
            None => Some(said),
        };
        if let Some(now) = now {
            learning.insert(name, now);
        }
    }

    fn write(&mut self, path: &'a Path, expr: &'a Expr, span: &Span, scope: &mut Scope) {
        let got = self.expr(expr, scope);
        let root = &path.root;
        // A shared value whose kind is open learns it from what is written into it: whole, or a row by its key.
        if self.learning.is_some() && (scope.is_shared(root) || (!scope.has(root) && self.shared.contains(root))) {
            match path.steps.as_slice() {
                [] => self.learn_kind(root, got.clone()),
                [Step::Index(_)] => self.learn_kind(root, Ty::list(got.clone())),
                _ => {}
            }
        }
        let want = if path.steps.is_empty() {
            if !scope.has(root) && !self.shared.contains(root) {
                let names: Vec<String> = self.shared.keys().map(str::to_string).collect();
                self.err_name(&path.span, format!("unknown name {root}"), root, names.iter().map(String::as_str));
            }
            scope.get(root).or_else(|| self.shared.get(root)).cloned().unwrap_or_else(Ty::any)
        } else {
            self.path(path, scope, span, true)
        };
        // What is written into a value is its value now, and a copy of it may be old.
        let current = self.shared.get(root).is_some_and(|shared| shared.marks.sources.contains(root));
        if current && (got.marks.copies.contains(root) || got.marks.copies.contains(ANY_SOURCE)) {
            let message = if got.marks.copies.contains(root) {
                format!("a replica of {root} is not written into {root}")
            } else {
                format!("a copy that may be old is not written into {root}")
            };
            self.err(
                span,
                message,
                Some("a replica may be old; the current value is written from what is current".into()),
            );
        }
        let got = self.settle(expr, got, &want);
        if got.kind == TyKind::Secret {
            self.err(&expr.span, "a secret cannot be stored", None);
        } else if !fits(&got, &want) {
            // A value that may be missing, where what is inside it would do, is tested first.
            let help = match &got.kind {
                TyKind::Opt(of) if !matches!(want.kind, TyKind::Opt(_)) && fits(of, &want) => {
                    Some("it may be missing: test it with is some(found) first, and write found".into())
                }
                _ => self.turned(&got, &want),
            };
            self.err(&expr.span, format!("{} is {}, found {}", describe(path), show(&want), show(&got)), help);
        }
    }

    // `as anna in acme`, `go Projects() in id`: the organisation a call runs in, or a screen opens in, an Id of one, in a
    // program with a tenant.
    fn organisation(&mut self, place: Option<&'a Expr>, scope: &mut Scope) {
        let Some(place) = place else { return };
        if self.prog.tenant.is_none() {
            self.err(
                &place.span,
                "in names an organisation, and the program keeps none apart",
                Some("tenant Company members Member".into()),
            );
        }
        self.need(place, scope, &id());
    }

    fn call_stmt(&mut self, name: &str, args: &'a [Expr], in_: Option<&'a Expr>, span: &Span, scope: &mut Scope) {
        self.organisation(in_, scope);
        let prog = self.prog;
        if let Some(effect) = prog.effect(name) {
            self.call_args(name, &effect.params, args, scope, span);
            return;
        }
        if let Some(gate) = self.gate_calls.get(name).copied() {
            self.call_args(name, &gate.params, args, scope, span);
            return;
        }
        for arg in args {
            self.expr(arg, scope);
        }
        if prog.pures.contains(name) {
            let help = format!("let found = {name}(...), or an effect that changes something");
            self.err(span, format!("{name} is a pure, and what it gives is not used here"), Some(help));
            return;
        }
        self.err_name(span, format!("unknown effect {name}"), name, prog.effects.keys());
    }

    fn after(&mut self, after: &'a ast::After, span: &Span, scope: &mut Scope) {
        if let ast::Wait::Worked(wait) = &after.wait {
            let t = self.expr(wait, scope);
            if !matches!(t.kind, TyKind::Any | TyKind::Duration | TyKind::Time | TyKind::Zoned) {
                let help = matches!(t.kind, TyKind::Date).then(|| {
                    format!("an hour of a day is a time, {}.at(\"09:00\", \"Europe/Rome\")", show_written(wait))
                });
                self.err(
                    &wait.span,
                    format!("after waits a Duration, or until a Time or a Zoned, found {}", show(&t)),
                    help,
                );
            }
        }
        match &after.exec {
            Some(conn) => self.exec(after, conn, span, scope),
            None => self.call_effect(&after.name, &after.args, scope, span, "after"),
        }
        if let Some(key) = &after.key {
            // A key is written in the log as text, and only these kinds are: a field of a for's item may be another.
            let t = self.expr(key, scope);
            if !matches!(t.kind, TyKind::Any | TyKind::Text | TyKind::Number(Number::Int) | TyKind::Id) {
                self.err(&key.span, format!("a crossing key is a Text, an Int, or an Id, found {}", show(&t)), None);
            }
        }
        if let Some(then) = &after.then {
            self.call_effect(&then.name, &then.args, scope, span, "then");
        }
        if let Some(undo) = after.undo() {
            self.call_effect(&undo.name, &undo.args, scope, span, "else");
        }
    }

    // A write to a database: a connection, a statement that is a literal, and parameters a database takes.
    fn exec(&mut self, after: &'a ast::After, conn: &str, span: &Span, scope: &mut Scope) {
        let source = self.prog.secret(conn).map(|secret| secret.source);
        if !source.is_some_and(is_database) {
            // A model and a service are asked by an effect, which `after` runs once the call commits.
            let (said, help) = match source {
                Some(Source::Env) | None => (
                    format!("{conn} is a secret, and only a connection to a database is written"),
                    format!("secret {conn} = postgres(env(\"...\"))"),
                ),
                _ => (
                    format!("after runs an effect or writes to a database, and {conn} is neither"),
                    format!("after 0.ms send(id) key id, with effect send(id: Id, {conn}: secret), which asks {conn}"),
                ),
            };
            self.err(span, said, Some(help));
            for arg in &after.args {
                self.expr(arg, scope);
            }
            return;
        }
        if after.name != format!("{conn}.exec") {
            self.err(
                span,
                format!("a call writes to {conn} with exec once it commits, and not with {}", after.name),
                Some(format!("after 0.ms {conn}.exec(\"insert into t (a) values ($1)\", a) key a else failed(a)")),
            );
            return;
        }
        let Some((sql, params)) = after.args.split_first().filter(|(sql, _)| matches!(sql.kind, ExprKind::Text(_)))
        else {
            self.err(
                span,
                "a write is a literal statement, and its parameters stay separate",
                Some(format!("after 0.ms {conn}.exec(\"insert into t (a) values ($1)\", a) key a else failed(a)")),
            );
            for arg in &after.args {
                self.expr(arg, scope);
            }
            return;
        };
        let ExprKind::Text(s) = &sql.kind else { unreachable!() };
        self.expr(sql, scope);
        if second_statement(s).is_some() {
            self.err(
                &sql.span,
                "a write is one statement, and a ; starts another",
                Some("send each statement as a write of its own, each with its key".into()),
            );
        }
        if starts_select(s) {
            let start = utf16_prefix(crate::syntax::parser::js_trim(s), 30);
            self.err(
                &sql.span,
                "exec writes, and a select is a query",
                Some(format!("{conn}.query[Row](\"{start}...\")")),
            );
        }
        self.sql_params(params, scope);
    }

    // What a statement of a database takes as a parameter: a number, a text, a truth, an amount, an Id, a Time, a tag, or
    // an Option of one, which is NULL when it is none.
    fn sql_params(&mut self, params: &'a [Expr], scope: &mut Scope) {
        fn takes(prog: &Program, t: &Ty) -> bool {
            match &t.kind {
                TyKind::Any
                | TyKind::Number(_)
                | TyKind::Text
                | TyKind::Bool
                | TyKind::Money(_)
                | TyKind::Id
                | TyKind::Time
                | TyKind::Duration
                | TyKind::Date
                | TyKind::Bytes
                | TyKind::Tag(None) => true,
                // One that holds values is no one value.
                TyKind::Tag(Some(of)) => prog.is_plain(&of.name),
                TyKind::Opt(of) => takes(prog, of),
                _ => false,
            }
        }
        for param in params {
            let t = self.expr(param, scope);
            if !takes(self.prog, &t) {
                self.err(
                    &param.span,
                    format!("a {} is not a parameter of a statement", show(&t)),
                    Some(
                        "a parameter is a number, a Text, a Bool, an amount, an Id, a Time, a Duration, a Date, Bytes, a tag, or an Option of one"
                            .into(),
                    ),
                );
            }
        }
    }

    // Whether a call gives an argument for each parameter it is to fill; what it gives is read when it does not, and
    // that is said with what it takes.
    fn as_many(&mut self, name: &str, takes: &[&Param], args: &[&'a Expr], scope: &mut Scope, span: &Span) -> bool {
        if args.len() == takes.len() {
            return true;
        }
        for arg in args {
            self.ask(arg, &Ty::any());
            self.expr(arg, scope);
        }
        self.not_as_many(name, takes, args.len(), span);
        false
    }

    fn not_as_many(&mut self, name: &str, takes: &[&Param], given: usize, span: &Span) {
        let word = if takes.len() == 1 { "argument" } else { "arguments" };
        let params: Vec<String> = takes.iter().map(|param| show_param(param)).collect();
        let help = format!("{name}({})", params.join(", "));
        self.err(span, format!("{name} takes {} {word}, found {given}", takes.len()), Some(help));
    }

    fn call_args(&mut self, name: &str, all: &[Param], args: &'a [Expr], scope: &mut Scope, span: &Span) {
        // A secret parameter is given by the server, so a call does not pass it.
        let params: Vec<&Param> = all.iter().filter(|param| !param.secret).collect();
        if !self.as_many(name, &params, &args.iter().collect::<Vec<_>>(), scope, span) {
            return;
        }
        let effect = self.prog.effects.contains(name);
        for (param, arg) in params.into_iter().zip(args) {
            let want = self.declared(&param.ty);
            self.ask(arg, &want);
            let got = self.expr(arg, scope);
            let got = self.settle(arg, got, &want);
            if !fits(&got, &want) {
                let help = self.turned(&got, &want).map(|help| {
                    let of_a_row = effect && self.standing_in(&got, &want).is_some();
                    if of_a_row { format!("{help}: give its id, and read the row in the effect") } else { help }
                });
                self.err(&arg.span, format!("{} of {name} is {}, found {}", param.name, show(&want), show(&got)), help);
            } else if effect && !got.marks.copies.is_empty() && want.marks.copies.is_empty() {
                // An effect takes a copy that may be old only where its parameter says so, which is how it knows.
                self.err(
                    &arg.span,
                    format!(
                        "{} of {name} is {}, and this is {}, a copy that may be old",
                        param.name,
                        show(&want),
                        show_marked(&got)
                    ),
                    Some(format!("take it as one: {}: Replica[{}]", param.name, show_type(&param.ty))),
                );
            }
        }
    }

    // Whether a name is the shared state, and not a local of the same name.
    fn is_shared(&self, name: &str, scope: &Scope) -> bool {
        self.shared.contains(name) && scope.is_shared(name)
    }
}

// `select` or `with` as the first word of a statement, which is a query.
fn starts_select(sql: &str) -> bool {
    let start = sql.trim_start_matches(crate::syntax::parser::js_space);
    ["select", "with"].iter().any(|word| {
        start.len() >= word.len()
            && start.is_char_boundary(word.len())
            && start[..word.len()].eq_ignore_ascii_case(word)
            && !start[word.len()..].chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

// The first `units` units of UTF-16 of a text, as JavaScript's `slice` counts them, without halving a letter.
fn utf16_prefix(text: &str, units: usize) -> &str {
    let mut used = 0;
    for (at, c) in text.char_indices() {
        used += c.len_utf16();
        if used > units {
            return &text[..at];
        }
    }
    text
}

// A path as a mistake names it: `rows[...].name`.
fn describe(path: &Path) -> String {
    let mut out = path.root.clone();
    for step in &path.steps {
        match step {
            Step::Field { name, .. } => {
                out.push('.');
                out.push_str(name);
            }
            Step::Index(_) => out.push_str("[...]"),
        }
    }
    out
}

// The kind of a value, or of the one there is when it may be missing.
fn within(t: &Ty) -> &TyKind {
    match &t.kind {
        TyKind::Opt(of) => &of.kind,
        kind => kind,
    }
}

// The record that a field is read from, kept on the field so that whether it is personal is a fact of that record.
fn field_record(t: &Ty) -> Option<&Named> {
    match within(t) {
        TyKind::Rec(of) => Some(of),
        _ => None,
    }
}

// ---- expressions
impl<'a> Checker<'a> {
    fn expr(&mut self, e: &'a Expr, scope: &mut Scope) -> Ty {
        let prog = self.prog;
        self.found.lifted.remove(&e.id);
        let t = self.kind_of(e, scope);
        // A value made from others came from what they came from, and a pure's from what it reads too; that of lines from
        // what they give, and a function's from all it may give.
        let parts = match &e.kind {
            ExprKind::Block(lines) => picks(lines),
            ExprKind::Lambda(it) => std::iter::once(&it.body).chain(leaving(&it.body)).collect(),
            _ => children(e),
        };
        let mut from: Vec<Marks> = parts.into_iter().map(|part| self.came(part)).collect();
        // What a record holds in a person's field is theirs there, and the record itself is no one's: it is read, shown,
        // and forgotten by its fields.
        if let ExprKind::Record { name, fields, .. } = &e.kind {
            for (field, marks) in fields.iter().zip(&mut from) {
                if personal_of(prog, Some(name), &field.name) == Some(true) {
                    marks.personal = None;
                    marks.wholes.clear();
                }
            }
        }
        if let ExprKind::Call { name, .. } | ExprKind::Preview { name, .. } = &e.kind
            && prog.pures.contains(name)
        {
            from.push(self.read_marks_of(name));
            // What a pure reads of a person itself, from a row it reads or one it is given.
            if self.pure_marks(name).personal.is_some() {
                from.push(Marks { personal: Some(Whose::Other), ..Marks::default() });
            }
        }
        let mut t = t.with_marks(&from);
        // What `declassify` publishes is of many people, and no one's.
        if matches!(e.kind, ExprKind::Declassify { .. }) {
            t = unpersonal(&t);
        }
        self.types.insert(e.id, t.clone());
        let Some(said) = &e.said else { return t };
        let said = self.held(said);
        let t = self.settle_open(e, t, &said, true);
        if !fits(&t, &said) {
            return t;
        }
        let t = refine(&t, &said).map_or(t.clone(), |all| Ty { kind: all.kind, marks: t.marks });
        self.types.insert(e.id, t.clone());
        t
    }

    // A hole of a text shows one value as words.
    fn shown(&mut self, e: &'a Expr, scope: &mut Scope) {
        let t = self.expr(e, scope);
        if let Some((message, help)) = self.not_shown(&t) {
            self.err(&e.span, message, help);
        }
    }

    // Why a text does not show a value of a kind, and what to do. A value that may be missing is tested first, and a list
    // or a record is shown field by field.
    fn not_shown(&self, t: &Ty) -> Option<(String, Option<String>)> {
        let said = |message: String, help: &str| Some((message, Some(help.to_string())));
        match &t.kind {
            TyKind::Opt(_) => said(
                format!("{} may be missing, and a text shows a value", show(t)),
                "test it with is some(name), and show the name",
            ),
            TyKind::Result(..) => said(
                format!("{} is one of two, and a text shows a value", show(t)),
                "match it, and show what each holds",
            ),
            TyKind::Tag(Some(of)) if !self.prog.is_plain(&of.name) => said(
                format!("{} may hold others, and a text shows a value", of.name),
                "match it, and show what each holds",
            ),
            TyKind::Rec(_) => said(format!("a text shows a value, and this is {}", show(t)), "show one of its fields"),
            TyKind::List(_) | TyKind::Map(..) | TyKind::Set(_) | TyKind::Tuple(_) => {
                said(format!("a text shows a value, and this is {}", show(t)), "show one of its values")
            }
            TyKind::Func(..) => {
                said(format!("a text shows a value, and this is {}", show(t)), "call it, and show what it gives")
            }
            TyKind::Taken(kind) if !Ask::Shown.is_asked(kind) => said(
                format!("a text shows a value, and {} may be a kind that is none, as a List is", kind.name),
                &format!("ask {0} for what a text shows, {0}: Shown", kind.name),
            ),
            TyKind::Secret => Some(("a secret is never shown".into(), None)),
            _ => None,
        }
    }

    #[allow(clippy::too_many_lines)]
    fn kind_of(&mut self, e: &'a Expr, scope: &mut Scope) -> Ty {
        let prog = self.prog;
        match &e.kind {
            ExprKind::Int(_) | ExprKind::Literal(_) if self.numbers_are_open() => Ty::any(),
            ExprKind::Int(_) => {
                self.found.number.remove(&e.id);
                int()
            }
            ExprKind::Literal(literal) => {
                let kind = match literal.form {
                    Form::Whole => Number::Int,
                    Form::Point => Number::Decimal,
                    Form::Exponent => Number::Float,
                };
                self.literal(e, false, &literal.text, kind)
            }
            ExprKind::Number(Value::Duration(_)) => duration(),
            ExprKind::Number(Value::Time(_)) => time(),
            ExprKind::Number(value) => Number::of_value(value).map_or_else(Ty::any, number),
            ExprKind::Text(_) => text(),
            ExprKind::Interp(parts) => {
                for part in parts {
                    if let Part::Expr(inner) = part {
                        self.shown(inner, scope);
                    }
                }
                text()
            }
            ExprKind::Bool(_) | ExprKind::Pending(_) | ExprKind::Offline => boolean(),
            ExprKind::Money { cur, .. } => Ty::of(TyKind::Money(Some(cur.clone()))),
            ExprKind::Currency { a, cur } => {
                let t = self.expr(a, scope);
                if !fits(&t, &int()) {
                    self.err(&a.span, format!("a money suffix follows an Int, found {}", show(&t)), None);
                }
                Ty::of(TyKind::Money(Some(cur.clone())))
            }
            ExprKind::None => Ty::opt(Ty::any()),
            ExprKind::Some(value) => Ty::opt(self.expr(value, scope)),
            ExprKind::Tag { name, args } => self.tag(e, name, args, scope),
            ExprKind::Ok(value) => Ty::result(self.expr(value, scope), Ty::any()),
            ExprKind::Err(value) => Ty::result(Ty::any(), self.expr(value, scope)),
            ExprKind::Try(value) => {
                let t = self.expr(value, scope);
                self.ended(e, value, &t)
            }
            ExprKind::Unmatched => Ty::any(),
            ExprKind::Match(one) => {
                let t = self.expr(&one.of, scope);
                let mut inner = scope.inner();
                let known = self.cases(&t, &one.cases, &e.span, false);
                let held = match (&one.held, &one.of.kind) {
                    (Some(held), _) => Some(held),
                    (None, ExprKind::Name(name)) if !known => Some(name),
                    _ => None,
                };
                if let Some(held) = held {
                    // What is wrong with a case is said once, and not again by the condition it is.
                    inner.set(held.clone(), if known { t } else { Ty::any() });
                }
                let mut case = &one.body;
                for _ in one.cases.iter().take_while(|case| case.guarded || !case.shape.asks_nothing()) {
                    let ExprKind::If { els, .. } = &case.kind else { break };
                    self.case_ifs.insert(case.id);
                    case = els;
                }
                self.expr(&one.body, &mut inner)
            }
            ExprKind::Rows { flow: name, args, .. } => {
                if let Some(flow) = prog.flow(name) {
                    self.call_args(name, &flow.params, args, scope, &e.span);
                }
                self.flow_rows.get(name).cloned().unwrap_or_else(Ty::any)
            }
            ExprKind::Refusal(name) => {
                if !prog.effects.contains(name) {
                    self.err_name(&e.span, format!("unknown effect {name}"), name, prog.effects.keys());
                }
                Ty::opt(text())
            }
            ExprKind::Phrase { args, set, key } => {
                // Each argument is shown in a hole, as a text shows it.
                for arg in args {
                    self.shown(arg, scope);
                }
                // The one a text is counted by is a number, in every language that counts by it.
                let texts = prog.texts.get(set).into_iter().flat_map(|texts| &texts.table);
                let counted: BTreeSet<usize> =
                    texts.filter_map(|(_, texts)| texts.iter().find(|(held, _)| held == key)?.1.by).collect();
                for arg in counted.into_iter().filter_map(|at| args.get(at)) {
                    let got = self.expr(arg, scope);
                    if !matches!(got.kind, TyKind::Number(_) | TyKind::Any) {
                        self.err(
                            &arg.span,
                            format!(
                                "t.{key} is counted by {}, which is {} and not a number",
                                show_expr(arg),
                                show(&got)
                            ),
                            None,
                        );
                    }
                }
                text()
            }
            ExprKind::Forgotten(subject) => {
                self.expr(subject, scope);
                boolean()
            }
            ExprKind::Related { who, row, relation, roles, .. } => {
                self.related(e, who, row, relation, roles.as_deref(), scope)
            }
            ExprKind::Declassify { expr: inner, .. } => self.expr(inner, scope),
            ExprKind::Name(n) => self.name(e, n, scope),
            ExprKind::Unop { op, a } => {
                let t = self.expr(a, scope);
                if *op == Unop::Not {
                    self.truth(a, &t, "not wants");
                    return boolean();
                }
                self.found.number.remove(&e.id);
                match &t.kind {
                    TyKind::Any => t,
                    TyKind::Number(kind) if *op == Unop::Bits => {
                        if !kind.is_whole() {
                            self.err(&a.span, format!("~ turns the bits of a whole number, found {}", show(&t)), None);
                        }
                        t
                    }
                    TyKind::Number(kind) => {
                        // A number an `Int` does not hold may be held with its sign, as its least one is.
                        if let ExprKind::Literal(literal) = &a.kind {
                            self.found.unheld.remove(&a.id);
                            return self.literal(e, true, &literal.text, *kind);
                        }
                        if let Number::Fixed(width) = kind
                            && !width.is_signed()
                        {
                            self.err(&e.span, format!("{} has no sign, and is not below zero", an(*kind)), None);
                        }
                        t
                    }
                    // A refund is an amount below zero, as `-75 eur`.
                    TyKind::Money(_) | TyKind::Duration if *op == Unop::Neg => t,
                    _ => {
                        let wants = if *op == Unop::Bits {
                            "~ wants a whole number"
                        } else {
                            "a minus wants a number or an amount"
                        };
                        let help = match &t.kind {
                            TyKind::Taken(kind) if *op == Unop::Neg && Ask::Number.is_asked(kind) => Some(format!(
                                "a Number may be of a kind without a sign, as a u8 is: 0 - {}, which stops on one below zero",
                                show_written(a)
                            )),
                            TyKind::Taken(kind) => Some(any_kind(kind)),
                            _ => None,
                        };
                        self.err(&a.span, format!("{wants}, found {}", show(&t)), help);
                        Ty::any()
                    }
                }
            }
            ExprKind::Binop { op, a, b } => self.binop(e, op, a, b, scope),
            ExprKind::Field { a, name, at, .. } => {
                let base = self.expr(a, scope);
                let of = field_record(&base);
                // Of a row of a view, the record it is of, when the field is the record's.
                let record = of.map(|of| {
                    let behind = self.behind.get(&of.name).map(|record| &record.name);
                    behind.filter(|_| prog.fields_of(&of.name).any(|field| field.name == *name)).unwrap_or(&of.name)
                });
                let record = record.cloned();
                self.found.rec.insert(e.id, record.clone());
                let t = self.field_of(&base, name, at.as_ref().unwrap_or(&e.span));
                // A personal field may be forgotten, and is then read as the empty value of its kind.
                let personal = record.as_deref().and_then(|record| prog.record(record)).is_some_and(|record| {
                    record.fields.iter().any(|field| field.name == *name && field.personal.is_some())
                });
                let field = match (&base.kind, of) {
                    (TyKind::Opt(_), Some(of)) => self.field_type(of, name),
                    (TyKind::Opt(of), None) => match &of.kind {
                        TyKind::Tuple(all) => name.parse::<usize>().ok().and_then(|at| all.get(at)).cloned(),
                        _ => None,
                    },
                    _ => None,
                };
                // The field of what may be missing is an Option of it, but for a field that is one already.
                let there = match (&base.kind, &field) {
                    (TyKind::Opt(_), _) if self.asserting => Base::Must,
                    (TyKind::Opt(_), Some(Ty { kind: TyKind::Opt(_), .. })) => Base::There,
                    (TyKind::Opt(_), _) => Base::Maybe,
                    _ => Base::There,
                };
                self.found.base.insert(e.id, there);
                if personal && let Some(blank) = blank_of(field.as_ref().unwrap_or(&t), &e.span) {
                    self.found.blank.insert(e.id, blank);
                }
                // A personal field of a row is its subject's, someone the effect does not know to be the caller.
                if personal_access(prog, record.as_deref(), name) { t.personal(Whose::Other) } else { t }
            }
            ExprKind::Index { a, i } => {
                let base = self.expr(a, scope);
                let mut key = self.expr(i, scope);
                if let TyKind::Map(of, _) = &base.kind {
                    key = self.settle(i, key, of);
                }
                // In a test no one else writes, and a position of a shared list stays where it is.
                let shared = match &a.kind {
                    ExprKind::Name(n) if self.is_shared(n, scope) && scope.effects.is_none() => Some(n.as_str()),
                    _ => None,
                };
                self.indexed(&base, &key, &i.span, shared)
            }
            ExprKind::List(items) => {
                let items: Vec<&Expr> = items.iter().collect();
                Ty::list(self.of_one(&items, "a list holds", scope))
            }
            ExprKind::Tuple(items) => Ty::of(TyKind::Tuple(items.iter().map(|x| self.expr(x, scope)).collect())),
            ExprKind::Entries(entries) => {
                let (keys, values): (Vec<&Expr>, Vec<&Expr>) = entries.iter().map(|(key, value)| (key, value)).unzip();
                let key = self.of_one(&keys, "the keys of a map are", scope);
                if let Some(first) = keys.first() {
                    self.key_kind(&key, &first.span);
                }
                // A key written twice says two values, one of which would be lost.
                let mut seen: HashSet<String> = HashSet::new();
                for key in keys {
                    if let Some(said) = self.key_written(key)
                        && !seen.insert(said)
                    {
                        self.err(&key.span, format!("{} is a key twice", show_expr(key)), None);
                    }
                }
                Ty::map(key, self.of_one(&values, "the values of a map are", scope))
            }
            ExprKind::Is { a, pattern } => self.is_test(e, a, pattern, scope),
            ExprKind::If { cond, then, els } => {
                self.condition(cond, scope);
                let mut inner = scope.inner();
                self.bind_pattern(cond, &mut inner);
                self.under(cond);
                let a = self.expr(then, &mut inner);
                let b = self.expr(els, scope);
                self.past();
                let (a, b) = self.settle_both((then, &a), (els, &b));
                join(&a, &b).unwrap_or_else(|| {
                    let what = if self.case_ifs.contains(&e.id) { "cases of a match" } else { "branches of an if" };
                    self.err(&els.span, format!("the {what} are {} and {}", show(&a), show(&b)), None);
                    Ty::any()
                })
            }
            ExprKind::Fold { list, init, acc, item, shapes: [carried, shape], body } => {
                let t = self.expr(list, scope);
                let mut start = self.expr(init, scope);
                let each = self.item_of(&t, &list.span);
                let mut inner = scope.inner();
                inner.set(item.clone(), self.shaped(shape.as_deref(), each));
                self.ask(body, &start);
                // In lines read until nothing more is known of what they hold, what a fold carries is one of those.
                if self.lines.are_settled() {
                    start = self.starts(acc, init, start, None);
                } else {
                    // A number written as the start is of the kind the body goes on with, and what is carried came from
                    // what the body is made from too: it is read once for these alone.
                    let written = is_literal(init);
                    inner.set(acc.clone(), if written { unnumbered(&start) } else { start.clone() });
                    let probing = std::mem::replace(&mut self.probing, true);
                    let goes = self.expr(body, &mut inner);
                    self.probing = probing;
                    if written && !is_literal(body) {
                        start = self.settle(init, start, &goes);
                    }
                    // An empty start says less than what it goes on with, which is what the body is given.
                    let marks = start.marks.clone();
                    start = refine(&start, &goes).unwrap_or(start).with_marks([&marks, &goes.marks]);
                    // Read for a fold around this one, which only asks what it goes on with, so folds in folds are read
                    // as often as they are deep and not twice for each.
                    if probing {
                        return refine(&goes, &start).unwrap_or(start);
                    }
                }
                inner.set(acc.clone(), self.shaped(carried.as_deref(), start.clone()));
                let got = self.expr(body, &mut inner);
                let got = self.settle(body, got, &start);
                self.put(acc, &got);
                if !fits(&got, &start) && !fits(&start, &got) {
                    self.err(
                        &body.span,
                        format!("a fold starts from {} and goes on with {}", show(&start), show(&got)),
                        None,
                    );
                }
                refine(&start, &got).unwrap_or(start)
            }
            ExprKind::Map { .. } => self.map(e, scope),
            ExprKind::Record { name, fields, .. } => self.record(e, name, fields, scope),
            ExprKind::Call { name, args, in_, .. } => self.call(e, name, args, in_.as_deref(), scope),
            ExprKind::Preview { name, args } => self.pure_call(e, name, &args.iter().collect::<Vec<_>>(), None, scope),
            ExprKind::Method { .. } => self.method(e, scope),
            ExprKind::Block(lines) => self.block(lines, scope),
            ExprKind::Lambda(it) => self.function(e, it, scope),
            ExprKind::Apply { of, args } => self.apply(e, of, args, scope),
            ExprKind::Range { from, to } => {
                self.need(from, scope, &int());
                self.need(to, scope, &int());
                Ty::list(int())
            }
        }
    }

    // A key the program writes whole, as a text that another writing of it shares, `1.5` and `1.50`; none for one that is
    // worked out.
    fn key_written(&self, key: &Expr) -> Option<String> {
        if let Some(value) = self.found.number.get(&key.id) {
            return Some(value.show());
        }
        match &key.kind {
            ExprKind::Int(_) | ExprKind::Text(_) | ExprKind::Bool(_) | ExprKind::Money { .. } | ExprKind::Number(_) => {
                Some(show_expr(key))
            }
            ExprKind::Unop { op: Unop::Neg, a } => Some(format!("-{}", self.key_written(a)?)),
            ExprKind::Tuple(items) => {
                let items: Option<Vec<String>> = items.iter().map(|item| self.key_written(item)).collect();
                Some(format!("({})", items?.join(", ")))
            }
            // `Date.of(2026, 12, 25)`.
            ExprKind::Method { recv, name, args, .. } if name == "of" && matches!(recv.kind, ExprKind::Name(_)) => {
                let args: Option<Vec<String>> = args.iter().map(|arg| self.key_written(arg)).collect();
                Some(format!("{}.of({})", show_expr(recv), args?.join(", ")))
            }
            ExprKind::Name(name) if self.prog.tags.contains(name) => Some(name.clone()),
            _ => None,
        }
    }

    // The one kind of values side by side, of a list, or of the keys or the values of a map: the numbers written among
    // them are of the kind of the first that is not one written.
    fn of_one(&mut self, items: &[&'a Expr], what: &str, scope: &mut Scope) -> Ty {
        let given = items.iter().map(|x| self.expr(x, scope)).collect();
        self.united(items, given, what)
    }

    // The same of values that have been read.
    fn united(&mut self, items: &[&'a Expr], given: Vec<Ty>, what: &str) -> Ty {
        // What those not written share, and then what takes those written with it.
        let known = items.iter().zip(&given).filter(|(x, _)| !is_literal(x));
        let known = known.fold(Ty::any(), |all, (_, t)| join(&all, t).unwrap_or(all));
        let kind = if known.is_any() {
            widest(&given)
        } else {
            Some(given.iter().fold(known, |all, t| join(&all, t).unwrap_or(all)))
        };
        let mut of = Ty::any();
        let mut wrong = false;
        for (x, t) in items.iter().zip(given) {
            let t = match &kind {
                Some(kind) => self.settle(x, t, kind),
                None => t,
            };
            if let Some(joined) = join(&of, &t) {
                of = joined;
                continue;
            }
            let (at, t) = self.wrong_end(x, &t, |t| join(&of, t).is_some());
            let message = format!("{what} {}, found {}", show(&of), show(t));
            self.err(&at.span, message, None);
            wrong = true;
        }
        // Of more than one kind, which was said, they are of any for what reads them, which is no second mistake.
        if wrong { Ty::any() } else { of }
    }

    #[allow(clippy::too_many_arguments)]
    fn map(&mut self, e: &'a Expr, scope: &mut Scope) -> Ty {
        let ExprKind::Map { list, item, shape, body, agg, init, by, where_ } = &e.kind else { unreachable!("a map") };
        let t = self.expr(list, scope);
        let mut inner = scope.inner();
        let each = self.item_of(&t, &list.span);
        inner.set(item.clone(), self.shaped(shape.as_deref(), each));
        let got = self.expr(body, &mut inner);
        if let Some(where_) = where_ {
            self.need(where_, &mut inner, &boolean());
        }
        match agg {
            Some(Aggregate::Count) => {
                if !fits(&got, &boolean()) {
                    self.err(
                        &body.span,
                        format!("count counts the rows for which its body is true, and it is {}", show(&got)),
                        None,
                    );
                }
                int()
            }
            Some(agg @ (Aggregate::First | Aggregate::Last)) => {
                let name = agg.name();
                let each = self.item_of(&t, &list.span);
                if !fits(&got, &boolean()) {
                    self.err(
                        &body.span,
                        format!("{name} finds a row for which its body is true, and it is {}", show(&got)),
                        Some(format!("{name}(rows) {{ r in r.state == Waiting }} by turn")),
                    );
                }
                if let Some(by) = by {
                    let field = self.field_of(&each, by, &e.span);
                    let plain = field.inner().filter(|_| matches!(field.kind, TyKind::Opt(_))).unwrap_or(&field);
                    if !ordered(plain) || matches!(field.kind, TyKind::Opt(_)) {
                        self.err(
                            &e.span,
                            format!(
                                "{name} orders by a field that is a number, an amount, a time, or a Text, and {by} is {}",
                                show(&field)
                            ),
                            None,
                        );
                    }
                }
                Ty::opt(each)
            }
            Some(Aggregate::Mean) => {
                match got.kind {
                    TyKind::Any | TyKind::Money(_) | TyKind::Duration => {}
                    TyKind::Number(kind) if kind != Number::Decimal => {}
                    TyKind::Number(_) => self.err(
                        &body.span,
                        "a mean of Decimals is not exact, and does not say how it rounds",
                        Some("divide the sum by the count: sum(rows) { r in r.rate }.divide(Decimal.of(rows.length()), 4, \"half_even\")".into()),
                    ),
                    _ => self.err(&body.span, format!("mean is of numbers, Money, or Durations, and this is {}", show(&got)), None),
                }
                // There is no mean of no rows.
                Ty::opt(got)
            }
            Some(Aggregate::Sum) => {
                // A sum without a start starts from the zero of the kind it adds.
                self.found.number.remove(&e.id);
                let (start, got) = match (init, &got.kind) {
                    (Some(init), _) => {
                        let start = self.expr(init, scope);
                        self.settle_pair((init, &start), (body, &got))
                    }
                    (None, TyKind::Number(kind)) => {
                        if *kind != Number::Int {
                            self.found.number.insert(e.id, kind.zero());
                        }
                        (number(*kind), got)
                    }
                    (None, TyKind::Duration) => {
                        self.found.number.insert(e.id, Value::Duration(0));
                        (duration(), got)
                    }
                    // The version of the pure for each kind has the zero of its own.
                    (None, _) if got.is_asked(Ask::Number) => (Ty::of(got.kind.clone()), got),
                    (None, _) => (int(), got),
                };
                let adds = got.is_asked(Ask::Number)
                    || matches!(got.kind, TyKind::Any | TyKind::Number(_) | TyKind::Money(_) | TyKind::Duration);
                if !adds {
                    self.err(
                        &body.span,
                        format!("sum adds numbers, Money, or Durations, and this is {}", show(&got)),
                        None,
                    );
                }
                if !fits(&got, &start) {
                    let help = matches!(got.kind, TyKind::Money(_))
                        .then(|| "give it a start: sum(rows, 0 eur) { r in r.total }".to_string());
                    self.err(&body.span, format!("a sum starts from {} and adds {}", show(&start), show(&got)), help);
                }
                start
            }
            None => Ty::list(got),
        }
    }

    fn name(&mut self, e: &'a Expr, n: &str, scope: &Scope) -> Ty {
        let prog = self.prog;
        if let Some(found) = scope.get(n) {
            return found.clone();
        }
        // The body being typed is a pure's, which reads its arguments and the shared state only.
        if self.at.starts_with("pure ") {
            if let Some(outer) = self.globals.get(n).cloned() {
                self.err(
                    &e.span,
                    format!("a pure reads its arguments and the shared state, and not {n}"),
                    Some("give it to the pure as an argument".into()),
                );
                return outer;
            }
            if prog.secret(n).is_some() {
                self.err(
                    &e.span,
                    format!("a pure reads its arguments and the shared state, and not the secret {n}"),
                    Some("read the secret in an effect".into()),
                );
                return Ty::of(TyKind::Secret);
            }
        }
        if let Some(of) = prog.tags.get(n) {
            if let Some(tag) = prog.enum_of(of).and_then(|one| one.tag(n)).filter(|tag| !tag.holds.is_empty()) {
                let (reason, _) = miscounted(n, 0, tag.holds.len()).expect("a tag that holds values");
                self.err(&e.span, reason, Some(show_tag(tag)));
            }
            let args = vec![Ty::any(); prog.kinds_of(of).len()];
            return Ty::of(TyKind::Tag(Some(Named { name: of.clone(), args })));
        }
        if n == "Id" {
            return Ty::any();
        }
        // A kind is named only before what it is asked, `u8.of(x)`, which method() reads.
        if is_asked(n) {
            if let Some((_, methods)) = asked(n) {
                let names: Vec<String> = methods.iter().map(|(name, _, _)| format!("{n}.{name}(...)")).collect();
                self.err(&e.span, format!("{n} is a kind, and is not a value"), Some(names.join(" or ")));
            } else {
                self.err(
                    &e.span,
                    format!("{n} is a kind, and is not a value; {n}.parse(text) reads one"),
                    Some(format!("{n}.parse(typed)")),
                );
            }
            return Ty::any();
        }
        if prog.secret(n).is_some() {
            return Ty::of(TyKind::Secret);
        }
        if let Some(flow) = prog.flow(n) {
            if self.flow_rows.contains_key(n) {
                self.not_as_many(n, &flow.params.iter().collect::<Vec<_>>(), 0, &e.span);
                return Ty::list(Ty::any());
            }
            self.err(
                &e.span,
                format!("{n} is a flow, which a screen's template reads"),
                Some(format!(
                    "read it in the template, first({n}) {{ r in ... }}; an effect or a pure of the program reads the collection {}, and a pure of a view is given the rows it reads",
                    flow.collection
                )),
            );
            return Ty::list(Ty::any());
        }
        if let Some((unsaid, _)) = &mut self.unsaid {
            if !unsaid.iter().any(|one| one == n) {
                unsaid.push(n.to_string());
            }
            return Ty::any();
        }
        // The run so far is a test's to ask, and the windows on a screen are the screen's.
        let whose = match n {
            "history" => Some("history is read in a test, which asks what the program did"),
            "presence" => Some("presence is read on a screen, and a test reads presence.count"),
            _ => None,
        };
        if let Some(whose) = whose {
            self.err(&e.span, whose, None);
            return Ty::any();
        }
        let names = self.names_in(scope);
        self.err_name(&e.span, format!("unknown name {n}"), n, names.iter().map(String::as_str));
        Ty::any()
    }

    fn item_of(&mut self, list: &Ty, span: &Span) -> Ty {
        match &list.kind {
            TyKind::List(of) => of.with_marks([&list.marks]),
            TyKind::Any => Ty::any(),
            _ => {
                self.err(
                    span,
                    format!("expected a List, found {}", show(list)),
                    self.turned(list, &Ty::list(Ty::any())),
                );
                Ty::any()
            }
        }
    }

    fn field_of(&mut self, t: &Ty, name: &str, span: &Span) -> Ty {
        match &t.kind {
            TyKind::Any => Ty::any(),
            // The field of a row that may be missing may be missing. In an `expect` it is read as the field of a row that
            // is there, because a row that is not there is a failed assertion, which is what the line says.
            TyKind::Opt(of) => {
                let inner = self.field_of(of, name, span);
                if self.asserting || matches!(inner.kind, TyKind::Opt(_)) { inner } else { Ty::opt(inner) }
            }
            TyKind::Rec(of) => {
                if let Some(found) = self.field_type(of, name) {
                    return found;
                }
                if self.not_shown_in(of, name, span) {
                    return Ty::any();
                }
                let fields = self.fields_of(&of.name);
                let message = format!("{} has no field {name}", of.name);
                self.err_name(span, message, name, fields.iter().map(String::as_str));
                Ty::any()
            }
            TyKind::Tuple(all) => {
                if let Some(found) = name.parse::<usize>().ok().and_then(|at| all.get(at)) {
                    return found.with_marks([&t.marks]);
                }
                let places = format!("its places are 0 to {}", all.len() - 1);
                self.err(span, format!("{} has no {name}", show(t)), Some(places));
                Ty::any()
            }
            _ => {
                let help = match &t.kind {
                    TyKind::Number(_) if of_time(name) => Some(format!(
                        "a length of time is a whole number and its unit, one of {}, and one of an Int n is n * 1.min",
                        UNITS.map(|(unit, _)| unit).join(", ")
                    )),
                    TyKind::Taken(kind) => Some(any_kind(kind)),
                    _ => None,
                };
                self.err(span, format!("{} has no field {name}", show(t)), help);
                Ty::any()
            }
        }
    }

    // A list of records is read by the id of a row, which is an Id. A list of anything else is read by position, and
    // only when it is not shared: the positions of a shared list move when someone else writes it.
    fn indexed(&mut self, t: &Ty, key: &Ty, span: &Span, shared: Option<&str>) -> Ty {
        let of = match &t.kind {
            TyKind::Any => return Ty::opt(Ty::any()),
            TyKind::List(of) => of,
            TyKind::Map(of, value) => {
                if !fits(key, of) {
                    self.err(span, format!("the keys of this map are {}, and this is {}", show(of), show(key)), None);
                }
                return Ty::opt((**value).clone());
            }
            TyKind::Bytes => {
                if !fits(key, &int()) {
                    self.err(span, format!("bytes are read by a position, an Int, and this is {}", show(key)), None);
                }
                return Ty::opt(number(Number::Fixed(Width::U8)));
            }
            _ => {
                self.err(span, format!("{} is not indexed", show(t)), None);
                return Ty::any();
            }
        };
        // The rows of a list that a program holds by a name of its own stay where they are, and a position reads one too.
        let placed = shared.is_none() && matches!(key.kind, TyKind::Number(Number::Int));
        if let TyKind::Rec(row) = &of.kind
            && shared.is_none()
            && key.kind == TyKind::Id
            && self.field_type(row, "id").is_none()
        {
            let help = format!("read it by a position, an Int, or give {} an id: Id", row.name);
            self.err(span, format!("{} has no id, and a list of it is not read by one", row.name), Some(help));
        } else if !placed && (matches!(of.kind, TyKind::Rec(_)) || (of.is_any() && shared.is_some())) {
            // An `Option[Id]`, as `ids[0]`, is an Id that may be missing: it is named first, and the row read by the name.
            let help = match &key.kind {
                TyKind::Opt(inner) if matches!(inner.kind, TyKind::Id | TyKind::Any) => {
                    "it may be missing: name it first, if ids[0] is some(id) { ... rows[id] ... }"
                }
                _ => "positions move when a row is added or dropped; find the row by its id",
            };
            if !matches!(key.kind, TyKind::Any | TyKind::Id) {
                self.err(
                    span,
                    format!(
                        "{} is read by the id of a row, an Id, and this is {}",
                        shared.unwrap_or("a list of rows"),
                        show(key)
                    ),
                    Some(help.into()),
                );
            }
        } else if let Some(shared) = shared
            && matches!(key.kind, TyKind::Id | TyKind::Any)
        {
            // Only a row, a record with an id, is kept by an Id.
            self.err(
                span,
                format!("{shared} holds {}, and what is kept by an Id is a row, a record with an id", show(of)),
                Some(format!(
                    "record Row {{ id: Id, value: {} }}, written {shared}[id] <- Row {{ id: id, value: ... }}",
                    show(of)
                )),
            );
        } else if let Some(shared) = shared {
            self.err(
                span,
                format!("{shared} is shared, and a position in it moves when someone else writes it"),
                Some("keep the values as rows with an id, and find one by its id".into()),
            );
        } else if !of.is_any() && !matches!(key.kind, TyKind::Any | TyKind::Number(Number::Int)) {
            self.err(span, format!("a list is read by a position, an Int, and this is {}", show(key)), None);
        }
        Ty::opt((**of).clone())
    }
}

// ---- operators, records, and calls
impl<'a> Checker<'a> {
    #[allow(clippy::too_many_lines)]
    fn binop(&mut self, e: &'a Expr, op: &str, left: &'a Expr, right: &'a Expr, scope: &mut Scope) -> Ty {
        let prog = self.prog;
        let a = self.expr(left, scope);
        let b = if op == "and" || op == "or" {
            // The right side is worked out by what the left one says.
            let mut inner = scope.inner();
            if op == "and" {
                self.bind_pattern(left, &mut inner);
            }
            self.under(left);
            let b = self.expr(right, &mut inner);
            self.past();
            b
        } else {
            self.expr(right, scope)
        };
        // A copy that may be old is never taken for the value it copies: no operator has one on one side and that value,
        // as it is now, on the other. A test may compare them, since it says what the program should have done.
        let compares = op == "==" || op == "!=" || order(op);
        // A number written on one side is of the kind of the other; the count of a shift is an Int by itself.
        let (a, b) = if op == "<<" || op == ">>" || op == "and" || op == "or" {
            (a, b)
        } else {
            self.settle_pair((left, &a), (right, &b))
        };
        let mixed = if op == "and" || op == "or" || self.at.starts_with("test ") {
            None
        } else {
            mixed_source(&a, &b).or_else(|| mixed_source(&b, &a))
        };
        if let Some((copy, source)) = mixed {
            let verb = if compares { "compared" } else { "combined" };
            let message = if copy == ANY_SOURCE {
                format!("a copy that may be old is not {verb} with {source}")
            } else {
                let replica = prog
                    .shared
                    .keys()
                    .find(|name| prog.shared_of(name).expect("a shared").replica_of.as_deref() == Some(source.as_str()))
                    .unwrap_or("a replica");
                format!("{replica} is a replica of {source}, and it is not {verb} with it")
            };
            self.err(
                &e.span,
                message,
                Some("a replica may be old; read the current value, or keep to the copy".into()),
            );
        }
        let (ka, kb) = (&a.kind, &b.kind);
        if *ka == TyKind::Secret || *kb == TyKind::Secret {
            let verb = if op == "==" || op == "!=" { "compared" } else { "combined" };
            self.err(
                &e.span,
                format!("a secret is not {verb}"),
                Some("compare a text with a secret by secret.verify(text)".into()),
            );
            return if compares { boolean() } else { Ty::any() };
        }
        if op == "and" || op == "or" {
            for (side, t) in [(left, &a), (right, &b)] {
                self.truth(side, t, &format!("{op} wants"));
            }
            return boolean();
        }
        if op == "==" || op == "!=" {
            // Two values that may both be missing are equal when neither is there, which `row.owner == other.owner` does
            // not mean, so one side says that it is there, `some(x)`. An assertion says what both are.
            let there = |side: &Expr| matches!(side.kind, ExprKind::Some(_));
            let both = matches!((ka, kb), (TyKind::Opt(_), TyKind::Opt(_)));
            let known = is_literal(left) || is_literal(right);
            let one = matches!(ka, TyKind::Opt(_)) || matches!(kb, TyKind::Opt(_));
            if one && !(both && (self.asserting || there(left) || there(right))) {
                let (missing, other) =
                    if matches!(ka, TyKind::Opt(_)) && !is_literal(left) { (left, right) } else { (right, left) };
                let help = if matches!(left.kind, ExprKind::None) || matches!(right.kind, ExprKind::None) {
                    let held = if matches!(left.kind, ExprKind::None) { right } else { left };
                    format!("{} is {}", show_written(held), if op == "==" { "none" } else { "some" })
                } else if both && !known {
                    format!("name one of them first: if {} is some(found)", show_written(missing))
                } else {
                    format!(
                        "{} {op} some({}), or name it first with is some(found)",
                        show_written(missing),
                        show_written(other)
                    )
                };
                self.err(
                    &e.span,
                    "an Option is tested with `is some` or `is none`, or named with `is some(found)`",
                    Some(help),
                );
                return boolean();
            }
            if !fits(&a, &b) && !fits(&b, &a) {
                let help = match (ka, kb) {
                    (TyKind::Number(kind), TyKind::Number(other)) => Some(into_one(*kind, *other)),
                    _ => time_help(ka, kb),
                };
                self.err(&e.span, format!("cannot compare {} with {}", show(&a), show(&b)), help);
            }
            self.compared_whole(&a, &e.span);
            self.compared_whole(&b, &e.span);
            // Two values compared whole are compared in all they hold, a personal field too.
            return boolean().with_marks([&compared(prog, &a), &compared(prog, &b)]);
        }
        if a.is_any() || b.is_any() {
            // The other side says what the result is, as far as it can.
            let known = if a.is_any() { &b } else { &a };
            if order(op) {
                return boolean();
            }
            return match &known.kind {
                TyKind::Number(_) if (op == "<<" || op == ">>") && a.is_any() => Ty::any(),
                // A number written beside a value of a kind that is not known is of that kind.
                TyKind::Number(_) if is_literal(if a.is_any() { right } else { left }) => Ty::any(),
                TyKind::Number(_) | TyKind::Text | TyKind::Money(_) => known.clone(),
                TyKind::Taken(kind) if Ask::Number.is_asked(kind) => known.clone(),
                _ => Ty::any(),
            };
        }
        if matches!(ka, TyKind::Opt(_)) || matches!(kb, TyKind::Opt(_)) {
            let missing = if matches!(ka, TyKind::Opt(_)) { &a } else { &b };
            self.err(&e.span, format!("{} may be missing: test it with `is some` first", show(missing)), None);
            return if order(op) { boolean() } else { Ty::any() };
        }
        if order(op) {
            if ordered(&a) && fits(&a, &b) {
                return boolean();
            }
            let help = match (ka, kb) {
                (TyKind::Number(kind), TyKind::Number(other)) => Some(into_one(*kind, *other)),
                (TyKind::Taken(_), TyKind::Taken(_)) if a == b => Some(self.how(&a, Ask::Ordered.name(), &e.span)),
                (TyKind::Taken(kind), _) | (_, TyKind::Taken(kind)) => Some(beside_taken(kind, left, right)),
                _ => time_help(ka, kb),
            };
            self.err(&e.span, format!("cannot order {} and {}", show(&a), show(&b)), help);
            return boolean();
        }
        match (ka, kb, op) {
            (TyKind::Number(kind), TyKind::Number(other), _) => return self.arithmetic(e, op, *kind, *other),
            // Two numbers of the one kind that a pure takes, whatever it is: what every kind of number does.
            (TyKind::Taken(kind), TyKind::Taken(_), "+" | "-" | "*") if Ask::Number.is_asked(kind) && fits(&a, &b) => {
                return a;
            }
            // A Time moves by a Duration, and so do the clocks of a zone; two of them are a Duration apart. A day of the
            // calendar moves by a count of days, and two are that many days apart. How many times one Duration goes in
            // another is an Int, and what is left of it a Duration.
            (TyKind::Time, TyKind::Time, "-") | (TyKind::Zoned, TyKind::Zoned, "-") => return duration(),
            (TyKind::Duration, TyKind::Duration, "/") | (TyKind::Date, TyKind::Date, "-") => return int(),
            (TyKind::Time | TyKind::Zoned | TyKind::Duration, TyKind::Duration, "+" | "-")
            | (TyKind::Duration, TyKind::Duration, "%")
            | (TyKind::Duration, TyKind::Number(Number::Int), "*" | "/")
            | (TyKind::Date, TyKind::Number(Number::Int), "+" | "-")
            | (TyKind::Bytes, TyKind::Bytes, "+")
            | (TyKind::Money(_), TyKind::Number(Number::Int), "*") => return a,
            (TyKind::Duration, TyKind::Time | TyKind::Zoned, "+")
            | (TyKind::Number(Number::Int), TyKind::Duration | TyKind::Money(_), "*")
            | (TyKind::Number(Number::Int), TyKind::Date, "+") => return b,
            // Two maps are one, the right one's value where both have a key; of two sets, what is in either, in both, or
            // in the left one alone.
            (TyKind::Map(..), TyKind::Map(..), "+") | (TyKind::Set(_), TyKind::Set(_), "|" | "&" | "-") => {
                return join(&a, &b).unwrap_or_else(|| {
                    self.err(&e.span, format!("cannot {op} {} and {}", show(&a), show(&b)), None);
                    a.clone()
                });
            }
            (TyKind::Money(cur), TyKind::Money(_), "+" | "-") => {
                if !fits(&a, &b) {
                    let verb = if op == "+" { "add" } else { "subtract" };
                    self.err(&e.span, format!("cannot {verb} {} and {}", show(&a), show(&b)), None);
                }
                return if cur.is_some() { a } else { b };
            }
            // An amount times a rate is not a whole number of its smallest units: `times` says how it rounds.
            (TyKind::Money(_), TyKind::Number(Number::Decimal), "*")
            | (TyKind::Number(Number::Decimal), TyKind::Money(_), "*") => {
                let turned = matches!(kb, TyKind::Money(_));
                let (price, rate) = if turned { (right, left) } else { (left, right) };
                self.err(
                    &e.span,
                    "an amount times a Decimal says how it rounds",
                    Some(format!("{}.times({}, \"half_even\")", asked_of(price), show_expr(rate))),
                );
                return if turned { b } else { a };
            }
            // How many times one amount goes in another is a number, and an amount over a number an amount: neither is
            // exact, and `divide` says how it rounds.
            (TyKind::Money(_), TyKind::Money(_), "/") if fits(&a, &b) => {
                let help = format!(
                    "{}.divide({}, 4, \"half_even\"), with 4 digits after the point",
                    asked_of(left),
                    show_expr(right)
                );
                self.err(&e.span, "a division of two amounts is not exact, and says how it rounds", Some(help));
                return number(Number::Decimal);
            }
            (TyKind::Money(_), TyKind::Number(by @ (Number::Int | Number::Decimal)), "/") => {
                let (price, by, whole) = (asked_of(left), show_expr(right), *by == Number::Int);
                let parts = if whole {
                    format!(", or {price}.split({by}), a List of parts that add back to it")
                } else {
                    String::new()
                };
                let help = format!("{price}.divide({by}, \"half_even\"){parts}");
                self.err(&e.span, "a division of an amount is not exact, and says how it rounds", Some(help));
                return a;
            }
            (TyKind::Text, TyKind::Text, "+") => return text(),
            // Two lists of one kind are one list, the first then the second: `cart.lines + [line]`.
            (TyKind::List(of), TyKind::List(_), "+") => {
                if !fits(&a, &b) && !fits(&b, &a) {
                    self.err(&e.span, format!("cannot add {} and {}", show(&a), show(&b)), None);
                }
                return if of.is_any() { b } else { a };
            }
            _ => {}
        }
        let help = match (ka, kb) {
            (TyKind::Text, _) | (_, TyKind::Text) if op == "+" => Some(shown_whole(left, right)),
            (TyKind::Money(_), TyKind::Number(Number::Float)) | (TyKind::Number(Number::Float), TyKind::Money(_)) => {
                let by = if op == "/" { "divide" } else { "times" };
                Some(format!("an amount is exact and a Float is not: a rate is a Decimal, a.{by}(rate, \"half_even\")"))
            }
            (TyKind::Money(_), _) if op == "%" => {
                Some("a.split(n) is a List of n parts that add back to the amount, with nothing left over".into())
            }
            (TyKind::Taken(kind), _) | (_, TyKind::Taken(kind)) => Some(match &kind.name {
                name if a == b && Ask::Number.is_asked(kind) => format!(
                    "what a division gives is of its kind, whole or rounded: take it as a function, by: pure({name}, {name}) -> {name}"
                ),
                _ if a == b && matches!(op, "+" | "-" | "*") => self.how(&a, Ask::Number.name(), &e.span),
                _ => beside_taken(kind, left, right),
            }),
            _ => time_help(ka, kb),
        };
        self.err(&e.span, format!("cannot {op} {} and {}", show(&a), show(&b)), help);
        Ty::any()
    }

    // An operator of two numbers: both of one kind, but for the count of a shift, an Int.
    fn arithmetic(&mut self, e: &Expr, op: &str, x: Number, y: Number) -> Ty {
        let shift = op == "<<" || op == ">>";
        let bits = shift || matches!(op, "&" | "|" | "^");
        let same = if shift { y == Number::Int } else { x == y };
        self.found.unheld.remove(&e.id);
        if !same {
            // The mistake is said once: what it gives is not known.
            let help = if shift { "the count of a shift is an Int".to_string() } else { into_one(x, y) };
            self.unheld(e, format!("cannot {op} {} and {}", x.name(), y.name()), Some(help));
            return if shift { number(x) } else { Ty::any() };
        } else if bits && !x.is_whole() {
            self.unheld(e, format!("{op} is of the bits of whole numbers, and this is {}", x.name()), None);
        } else if x == Number::Decimal && (op == "/" || op == "%") {
            let help = match &e.kind {
                ExprKind::Binop { a, b, .. } if op == "/" => {
                    format!("{}.divide({}, 4, \"half_even\"), with 4 digits after the point", asked_of(a), show_expr(b))
                }
                _ => "a.divide(b, 0, \"down\") is the whole part, and what is left is a - that * b".into(),
            };
            self.unheld(e, "a division of Decimals is not exact, and says how it rounds".into(), Some(help));
        }
        number(x)
    }

    // What is wrong with an expression of numbers: said at once, but for numbers written, whose place may still say
    // another kind for them.
    fn unheld(&mut self, e: &Expr, message: String, help: Option<String>) {
        if !is_literal(e) {
            self.err(&e.span, message, help);
            return;
        }
        let (span, in_) = (e.span.clone(), self.at.clone());
        let error = TypeError { span, message, help, replace: Vec::new(), in_, unshown: None };
        self.found.unheld.insert(e.id, error);
    }

    // A number written in the program, of this kind: noted for the program, or said when the kind does not hold it.
    fn literal(&mut self, e: &Expr, minus: bool, text: &str, kind: Number) -> Ty {
        let written = if minus { format!("-{text}") } else { text.to_string() };
        self.found.number.remove(&e.id);
        self.found.unheld.remove(&e.id);
        if let Some(value) = kind.parse(&written) {
            self.found.number.insert(e.id, value);
        } else {
            let message = match kind.ends() {
                Some((least, _)) if minus => format!("{written} is less than {} holds, {least}", an(kind)),
                Some((_, most)) => format!("{written} is larger than {} holds, {most}", an(kind)),
                None if kind == Number::Decimal => format!("{written} has more digits than a Decimal holds, {DIGITS}"),
                None => format!("{written} is larger than a Float holds, about 1.8e308"),
            };
            self.unheld(e, message, None);
        }
        number(kind)
    }

    // The kind of a value put where `want` is asked for. Numbers written in the program are of the kind asked for, and a
    // value put where an Option of it is asked for is put there as `some(value)`, in a branch of an `if` and an item of
    // a list, a tuple, or a map as well. Any other value is of the kind it is, whatever the place asks for.
    fn settle(&mut self, e: &'a Expr, got: Ty, want: &Ty) -> Ty {
        self.settle_open(e, got, want, e.said.is_none())
    }

    // The same, of an expression whose kind this place still says when it is `open`.
    #[allow(clippy::too_many_lines)]
    fn settle_open(&mut self, e: &'a Expr, got: Ty, want: &Ty, open: bool) -> Ty {
        // A use that says less than the place it is put in asks for learns it there, when it is of a pure that asks
        // something of what it is given.
        if fits(&got, want) && !(self.asking && holds_any(&got)) {
            return got;
        }
        if let TyKind::Opt(of) = &want.kind
            && !matches!(got.kind, TyKind::Opt(_) | TyKind::Secret)
        {
            let inner = self.settle_open(e, got.clone(), of, open);
            if !fits(&inner, of) {
                return got;
            }
            *self.found.lifted.entry(e.id).or_insert(0) += 1;
            let settled = Ty { kind: TyKind::Opt(Box::new(inner)), marks: got.marks };
            self.types.insert(e.id, settled.clone());
            return settled;
        }
        let holds = matches!(
            e.kind,
            ExprKind::Some(_)
                | ExprKind::Ok(_)
                | ExprKind::Err(_)
                | ExprKind::List(_)
                | ExprKind::Tuple(_)
                | ExprKind::Entries(_)
                | ExprKind::Tag { .. }
                | ExprKind::Record { .. }
                | ExprKind::Call { .. }
                | ExprKind::If { .. }
                | ExprKind::Match(_)
                | ExprKind::Block(_)
        ) || self.uses.contains_key(&e.id);
        if !open || !holds && !is_written(e) {
            return got;
        }
        let kind = match (&e.kind, &want.kind) {
            (ExprKind::Some(value), TyKind::Opt(of)) => {
                let inner = got.inner().cloned().unwrap_or_else(Ty::any);
                TyKind::Opt(Box::new(self.settle(value, inner, of)))
            }
            (ExprKind::Ok(value), TyKind::Result(of, _)) => {
                let TyKind::Result(inner, err) = &got.kind else { return got };
                TyKind::Result(Box::new(self.settle(value, (**inner).clone(), of)), err.clone())
            }
            (ExprKind::Err(value), TyKind::Result(_, of)) => {
                let TyKind::Result(ok, inner) = &got.kind else { return got };
                TyKind::Result(ok.clone(), Box::new(self.settle(value, (**inner).clone(), of)))
            }
            (ExprKind::Match(one), _) => {
                let of = self.types.get(&one.body.id).cloned().unwrap_or_else(Ty::any);
                self.settle(&one.body, of, want).kind
            }
            (ExprKind::Block(lines), _) => {
                let mut all = Ty::any();
                for value in values_of(lines) {
                    let kind = self.types.get(&value.id).cloned().unwrap_or_else(Ty::any);
                    let kind = self.settle(value, kind, want);
                    let Some(joined) = join(&all, &kind) else { return got };
                    all = joined;
                }
                all.kind
            }
            (ExprKind::List(items), TyKind::List(of)) => {
                let mut all = Ty::any();
                for item in items {
                    let kind = self.types.get(&item.id).cloned().unwrap_or_else(Ty::any);
                    let kind = self.settle(item, kind, of);
                    let Some(joined) = join(&all, &kind) else { return got };
                    all = joined;
                    if !fits(&all, of) {
                        break;
                    }
                }
                TyKind::List(Box::new(all))
            }
            (ExprKind::Tuple(items), TyKind::Tuple(all)) if items.len() == all.len() => {
                let kinds = items.iter().zip(all).map(|(item, of)| {
                    let kind = self.types.get(&item.id).cloned().unwrap_or_else(Ty::any);
                    self.settle(item, kind, of)
                });
                TyKind::Tuple(kinds.collect())
            }
            (ExprKind::Entries(entries), TyKind::Map(key, value)) => {
                let (mut keys, mut values) = (Ty::any(), Ty::any());
                for (at, item) in entries {
                    let of = |checker: &Self, e: &Expr| checker.types.get(&e.id).cloned().unwrap_or_else(Ty::any);
                    let (k, v) = (of(self, at), of(self, item));
                    let (k, v) = (self.settle(at, k, key), self.settle(item, v, value));
                    let (Some(k), Some(v)) = (join(&keys, &k), join(&values, &v)) else { return got };
                    (keys, values) = (k, v);
                }
                TyKind::Map(Box::new(keys), Box::new(values))
            }
            (ExprKind::Tag { .. } | ExprKind::Record { .. } | ExprKind::Call { .. }, _) => {
                let Some(kind) = self.settled_use(e, want) else { return got };
                kind
            }
            (ExprKind::Method { .. }, _) if self.uses.contains_key(&e.id) => {
                let Some(kind) = self.settled_use(e, want) else { return got };
                kind
            }
            // What a map or a set is made of, of the kind it is to hold.
            (ExprKind::Method { args, .. }, TyKind::Map(..) | TyKind::Set(_)) => {
                let [arg] = args.as_slice() else { return got };
                let Some(items) = Takes::Items.kind(want) else { return got };
                let given = self.types.get(&arg.id).cloned().unwrap_or_else(Ty::any);
                let settled = self.settle(arg, given, &items);
                if !fits(&settled, &items) {
                    return got;
                }
                want.kind.clone()
            }
            (ExprKind::Int(_) | ExprKind::Literal(_), TyKind::Number(kind)) => {
                let (text, form) = written(e);
                if !holds_form(*kind, form) {
                    return got;
                }
                self.literal(e, false, &text, *kind);
                want.kind.clone()
            }
            // A number that every kind holds, where a pure takes a number of any.
            (ExprKind::Int(0..=127), TyKind::Taken(kind)) if Ask::Number.is_asked(kind) => {
                self.found.number.remove(&e.id);
                want.kind.clone()
            }
            (ExprKind::Unop { op, a }, TyKind::Number(kind)) => {
                if *op == Unop::Neg && matches!(a.kind, ExprKind::Int(_) | ExprKind::Literal(_)) {
                    let (text, form) = written(a);
                    if !holds_form(*kind, form) {
                        return got;
                    }
                    self.found.unheld.remove(&a.id);
                    self.literal(e, true, &text, *kind);
                    want.kind.clone()
                } else {
                    let of = self.types.get(&a.id).cloned().unwrap_or_else(Ty::any);
                    self.settle(a, of, want).kind
                }
            }
            (ExprKind::Binop { op, a, b }, TyKind::Number(kind)) => {
                let of = |checker: &Self, e: &Expr| checker.types.get(&e.id).cloned().unwrap_or_else(Ty::any);
                let (left, right) = (of(self, a), of(self, b));
                let left = self.settle(a, left, want);
                let shift = op == "<<" || op == ">>";
                let right = if shift { right } else { self.settle(b, right, want) };
                if !fits(&left, want) || (!shift && !fits(&right, want)) {
                    return got;
                }
                self.arithmetic(e, op, *kind, if shift { Number::Int } else { *kind }).kind
            }
            (ExprKind::Binop { op, a, b }, TyKind::Taken(kind))
                if Ask::Number.is_asked(kind) && matches!(op.as_str(), "+" | "-" | "*") =>
            {
                for side in [a, b] {
                    let of = self.types.get(&side.id).cloned().unwrap_or_else(Ty::any);
                    if !fits(&self.settle(side, of, want), want) {
                        return got;
                    }
                }
                want.kind.clone()
            }
            (ExprKind::If { then, els, .. }, _) => {
                let of = |checker: &Self, e: &Expr| checker.types.get(&e.id).cloned().unwrap_or_else(Ty::any);
                let (a, b) = (of(self, then), of(self, els));
                let (a, b) = (self.settle(then, a, want), self.settle(els, b, want));
                match join(&a, &b) {
                    Some(both) => both.kind,
                    None => return got,
                }
            }
            _ => return got,
        };
        let settled = Ty { kind, marks: got.marks };
        self.types.insert(e.id, settled.clone());
        settled
    }

    // The two values of an `if`, which are of one kind: numbers written of the kind of the other, and a value beside one
    // that may be missing put as one that may be.
    fn settle_both(&mut self, (left, a): (&'a Expr, &Ty), (right, b): (&'a Expr, &Ty)) -> (Ty, Ty) {
        let (a, b) = self.settle_pair((left, a), (right, b));
        match join(&a, &b) {
            Some(both) => (self.settle(left, a, &both), self.settle(right, b, &both)),
            None => (a, b),
        }
    }

    // Two values that are to be of one kind, each with its expression: a number written is of the kind of the other,
    // and of two written, both are of the kind that holds both.
    fn settle_pair(&mut self, (left, a): (&'a Expr, &Ty), (right, b): (&'a Expr, &Ty)) -> (Ty, Ty) {
        match (is_literal(left), is_literal(right)) {
            (true, true) => {
                let Some(kind) = widest(&[a.clone(), b.clone()]) else { return (a.clone(), b.clone()) };
                (self.settle(left, a.clone(), &kind), self.settle(right, b.clone(), &kind))
            }
            (true, false) => (self.settle(left, a.clone(), b), b.clone()),
            (false, true) => (a.clone(), self.settle(right, b.clone(), a)),
            (false, false) => (a.clone(), b.clone()),
        }
    }

    // `who in row.members as Owner`: a person, and a row of the relation's record or its Id; each role is a tag of the
    // enum of the rows' role.
    fn related(
        &mut self,
        e: &'a Expr,
        who: &'a Expr,
        row: &'a Expr,
        relation: &str,
        roles: Option<&[String]>,
        scope: &mut Scope,
    ) -> Ty {
        let prog = self.prog;
        let found = prog.relations.get(relation);
        let person = self.expr(who, scope);
        if !fits(&person, &id()) {
            self.err(
                &who.span,
                format!("who is in a relation is a person, an Id, and this is {}", show(&person)),
                None,
            );
        }
        let t = self.expr(row, scope);
        let Some(found) = found else { return boolean() };
        let of = own_name(&found.record);
        if !fits(&t, &id()) && !matches!(&t.kind, TyKind::Rec(of) if of.name == found.record) {
            let mut lower = of.chars();
            let lower: String = lower.next().map(|c| c.to_lowercase().chain(lower).collect()).unwrap_or_default();
            let short = own_name(relation);
            self.err(&row.span, format!("{lower}.{short} reads a {of} or its Id, and this is {}", show(&t)), None);
        }
        let Some(roles) = roles else { return boolean() };
        let rows = prog
            .shared_of(&found.collection)
            .and_then(|shared| shared.ty.as_ref())
            .and_then(|ty| ty.args.first())
            .and_then(|arg| prog.record(&arg.name));
        let role = found
            .role
            .as_ref()
            .and_then(|role| rows.and_then(|rows| rows.fields.iter().find(|field| field.name == *role)));
        let Some(role) = role else {
            self.err(
                &e.span,
                format!("the rows of {} have no role, so as asks for none", found.collection),
                Some(format!("add role: Role to the record of {}, or remove as", found.collection)),
            );
            return boolean();
        };
        for name in roles {
            if prog.tags.get(name) != Some(&role.ty.name) {
                let tags = prog.enum_of(&role.ty.name).into_iter().flat_map(ast::Enum::names);
                self.err_name(
                    &e.span,
                    format!("{name} is not a role of {}, which are the tags of {}", found.collection, role.ty.name),
                    name,
                    tags,
                );
            }
        }
        boolean()
    }

    fn is_test(&mut self, e: &'a Expr, a: &'a Expr, pattern: &Pattern, scope: &mut Scope) -> Ty {
        // Whether a field is there is asked of the row as it may be, in an `expect` too.
        let of_what_is_there = |shape: &ast::Shape| !matches!(shape.kind, ast::ShapeKind::Tag(..));
        let asks = matches!(a.kind, ExprKind::Field { .. })
            && match pattern {
                Pattern::Tag(..) => false,
                Pattern::Shape(asks) => asks.shape.each().into_iter().any(of_what_is_there),
                _ => true,
            };
        let asserting = self.asserting;
        self.asserting = asserting && !asks;
        let subject = self.expr(a, scope);
        self.asserting = asserting;
        if let Pattern::Tag(name, names) = pattern {
            let of = self.prog.tags.get(name);
            if of.is_none() {
                let asked = if let TyKind::Tag(Some(tag)) = within(&subject) { Some(tag.name.as_str()) } else { None };
                let said = unknown_tag(self.prog, &e.span, name, asked);
                self.err_edit(&e.span, said.reason, said.help, said.replace);
                return boolean();
            }
            // A tag alone asks which it is, whatever it holds.
            let holds = if names.is_empty() { None } else { self.held_by(name, None) };
            if let Some((reason, help)) = holds.and_then(|holds| miscounted(name, names.len(), holds.len())) {
                self.err(&e.span, reason, Some(format!("is {help}")));
            }
            match within(&subject) {
                TyKind::Tag(Some(tag)) if of.is_some_and(|of| *of != tag.name) => {
                    let of = of.expect("an enum");
                    self.err(&e.span, format!("{name} is a tag of {of}, and this is {}", tag.name), None);
                }
                TyKind::Any | TyKind::Tag(_) => {}
                _ => self.err(&e.span, format!("{} is not a tag", show(&subject)), None),
            }
            return boolean();
        }
        let (word, holder, fit) = match pattern {
            Pattern::None => ("none", "an Option", matches!(subject.kind, TyKind::Opt(_))),
            Pattern::Some(_) => ("some", "an Option", matches!(subject.kind, TyKind::Opt(_))),
            Pattern::Ok(_) => ("ok", "a Result", matches!(subject.kind, TyKind::Result(..))),
            Pattern::Err(_) => ("err", "a Result", matches!(subject.kind, TyKind::Result(..))),
            Pattern::Shape(asks) => {
                // A tag is asked for within what may be there, as one alone is.
                let tags = asks.shape.each().into_iter().all(|one| matches!(one.kind, ast::ShapeKind::Tag(..)));
                let of = if tags { Ty::of(within(&subject).clone()) } else { subject };
                // What is wrong with the shape is said once, and not again by the conditions it is.
                if self.shaped(Some(&asks.shape), of.clone()) != of {
                    match &a.kind {
                        ExprKind::Name(name) => scope.set(name.clone(), Ty::any()),
                        _ => drop(self.types.insert(a.id, Ty::any())),
                    }
                }
                return boolean();
            }
            Pattern::Tag(..) | Pattern::Held(_) => return boolean(),
        };
        if !fit && !subject.is_any() {
            self.err(&e.span, format!("`is {word}` asks of {holder}, found {}", show(&subject)), None);
        }
        boolean()
    }

    // The kind that the names of a shape are parts of: any, once what is wrong with the shape is said.
    fn shaped(&mut self, shape: Option<&ast::Shape>, of: Ty) -> Ty {
        if shape.is_none_or(|shape| self.is_shape_of(shape, &of)) { of } else { Ty::any() }
    }

    // Whether a shape is one of a value of a kind: what is wrong with it is said.
    fn is_shape_of(&mut self, shape: &ast::Shape, of: &Ty) -> bool {
        let said = self.errors.len();
        let wrong = super::cases::unfit(shape, of, self);
        // A field that is not in a view is said as it is read, and is in no `wrong`.
        let fits = wrong.is_none() && self.errors.len() == said;
        if let Some((at, reason, help)) = wrong {
            self.err(at.as_ref().unwrap_or(&shape.span), reason, help);
        }
        fits
    }

    // What is wrong with the cases of a `match` over a value of a kind, said. Whether they are its cases.
    fn cases(&mut self, of: &Ty, cases: &[ast::Case], span: &Span, goes_on: bool) -> bool {
        let fit = cases.iter().all(|case| self.is_shape_of(&case.shape, of));
        if fit {
            for (at, reason, help) in super::cases::wrong_cases(self.prog, of, cases, goes_on) {
                self.err(at.as_ref().unwrap_or(span), reason, help);
            }
        }
        fit
    }

    // What `value?` gives: what an Option or a Result holds. When it holds none, the pure or the effect it is in ends
    // there, and gives what is missing, which is to be of the kind it gives.
    fn ended(&mut self, e: &Expr, value: &Expr, of: &Ty) -> Ty {
        let shown = show_expr(value);
        let held = of.holds().first().map_or_else(Ty::any, |held| (*held).clone());
        let Some(Gives { name, kind, .. }) = &mut self.gives else {
            self.err(
                &e.span,
                "? ends the pure or the effect it is in, and there is none here to end",
                Some(format!("{shown}.default(...), or match {shown} {{ ... }}")),
            );
            return held;
        };
        let name = name.clone();
        let (said, gives) = match kind {
            Wanted::Said(t) => (format!("{name} gives {}", show(t)), Some(t.kind.clone())),
            Wanted::Nothing => (format!("{name} says no result"), None),
            // What nothing says the kind of gives what each `?` in it does.
            Wanted::Open { tried, .. } => {
                let one = match &of.kind {
                    TyKind::Opt(_) => Ty::opt(Ty::any()),
                    TyKind::Result(_, err) => Ty::result(Ty::any(), (**err).clone()),
                    _ => Ty::any(),
                };
                let said = format!("another ? ends it with {}", show(tried));
                (
                    said,
                    join(tried, &one).map_or(Some(tried.kind.clone()), |both| {
                        *tried = both;
                        Some(tried.kind.clone())
                    }),
                )
            }
        };
        match &of.kind {
            TyKind::Any => {}
            TyKind::Opt(_) if matches!(gives, Some(TyKind::Any | TyKind::Opt(_))) => {}
            TyKind::Opt(_) => {
                let instead = if let Some(TyKind::Result(..)) = gives {
                    format!("{shown}.or_err(\"why\")?")
                } else {
                    format!("{shown}.default(...), or an Option as what {name} gives")
                };
                self.err(&e.span, format!("? ends {name} with none, and {said}"), Some(instead));
            }
            TyKind::Result(_, err) => {
                let fit = match &gives {
                    Some(TyKind::Result(_, own)) => fits(err, own),
                    other => *other == Some(TyKind::Any),
                };
                if !fit {
                    let instead = if let Some(TyKind::Result(..)) = gives {
                        format!("match {shown} {{ ok(held) -> ..., err(why) -> ... }}, with the err {name} gives")
                    } else {
                        format!(
                            "match {shown} {{ ok(held) -> ..., err(why) -> ... }}, or a Result as what {name} gives"
                        )
                    };
                    self.err(&e.span, format!("? ends {name} with an err of {}, and {said}", show(err)), Some(instead));
                }
            }
            _ => {
                self.err(
                    &e.span,
                    format!("? asks an Option or a Result for what it holds, found {}", show(of)),
                    Some(shown),
                );
                return Ty::any();
            }
        }
        held
    }

    fn call(&mut self, e: &'a Expr, name: &str, args: &'a [Expr], in_: Option<&'a Expr>, scope: &mut Scope) -> Ty {
        let prog = self.prog;
        self.organisation(in_, scope);
        if let Some(message) = prog.message(name) {
            let given: Vec<Ty> = args.iter().map(|arg| self.expr(arg, scope)).collect();
            if let [one] = given.as_slice() {
                // A row that may be missing is what an index gives, and the message is made of it when it is there.
                let row = Ty::of(within(one).clone());
                let want = self.declared(&message.of);
                if !fits(&row, &want) {
                    let message = format!("message {name} is made from {}, found {}", show(&want), show(one));
                    self.err(&args[0].span, message, None);
                }
            }
            return rec(name);
        }
        if name == "append" {
            let [list, item] = args else {
                let word = if args.len() == 1 { "argument" } else { "arguments" };
                self.err(&e.span, format!("append takes a list and a value, found {} {word}", args.len()), None);
                return Ty::any();
            };
            let t = self.expr(list, scope);
            let value = self.expr(item, scope);
            let of = self.item_of(&t, &list.span);
            let value = self.settle(item, value, &of);
            if !fits(&value, &of) {
                self.err(&item.span, format!("a list of {} cannot take {}", show(&of), show(&value)), None);
            }
            return if matches!(t.kind, TyKind::List(_)) { t } else { Ty::list(value) };
        }
        // `min(a, b)` and `max(a, b)`: two numbers, amounts of one currency, times, or texts, of the same kind. Neither a
        // pure nor an effect can take these names.
        if name == "min" || name == "max" {
            let given: Vec<Ty> = args.iter().map(|arg| self.expr(arg, scope)).collect();
            let [a, b] = given.as_slice() else {
                self.err(
                    &e.span,
                    format!("{name} takes two values, found {}", given.len()),
                    Some(format!("{name}(a, b)")),
                );
                return Ty::any();
            };
            let (a, b) = &self.settle_pair((&args[0], a), (&args[1], b));
            if !ordered(a) || !fits(a, b) || !fits(b, a) {
                self.err(
                    &e.span,
                    format!(
                        "{name} takes two numbers of one kind, two amounts of one currency, two times of one kind, or two Texts, found {} and {}",
                        show(a),
                        show(b)
                    ),
                    None,
                );
            }
            return if a.is_any() { b.clone() } else { a.clone() };
        }
        if let Some(effect) = prog.effect(name) {
            // An effect runs as a line, which commits or not; inside an expression it would run in the middle of one.
            if self.let_call != Some(e.id) {
                let (reason, help) = if self.in_a_value() {
                    ("a value calls none", "in the effect, on a line before the value")
                } else {
                    ("it is called on a line of its own", "and use x")
                };
                self.err(
                    &e.span,
                    format!("{name} is an effect, and {reason}"),
                    Some(format!("let x = {name}(...), {help}")),
                );
            }
            self.call_args(name, &effect.params, args, scope, &e.span);
            return self.results.get(name).cloned().unwrap_or_else(Ty::any);
        }
        self.pure_call(e, name, &args.iter().collect::<Vec<_>>(), None, scope)
    }
}

// What a value made by comparing one of this kind whole came from: a person's data when it holds some, and when a kind
// taken by the pure around it does, which each call of the pure knows.
fn compared(prog: &Program, t: &Ty) -> Marks {
    fn taken(t: &Ty, out: &mut BTreeSet<String>) {
        if let TyKind::Taken(kind) = &t.kind {
            out.insert(kind.name.clone());
        }
        t.holds().into_iter().for_each(|of| taken(of, out));
    }
    let mut out = Marks { personal: carries_personal(prog, t).then_some(Whose::Other), ..Marks::default() };
    taken(t, &mut out.wholes);
    out
}

/// Whether a value of this kind holds a personal field somewhere inside it.
#[must_use]
pub fn carries_personal(prog: &Program, ty: &Ty) -> bool {
    prog.reached_by(ty).into_iter().any(|name| prog.fields_of(name).any(|field| field.personal.is_some()))
}

// ---- methods, and what is outside the program
impl<'a> Checker<'a> {
    // A call to a model, `helper.ask(prompt)`, or to a service over HTTP, `crm.get(path)` and `crm.post(path, value)`,
    // which the value is sent to as JSON. Each answers a Text, which is what the other system said, shown as text and
    // never run; it holds what it was given, so it is a person's when what was sent is.
    fn outside_call(
        &mut self,
        e: &'a Expr,
        method: &str,
        kind: Option<&'a SType>,
        call_args: &'a [Expr],
        secret: &ast::Secret,
        args: &[Ty],
    ) -> Ty {
        let name = &secret.name;
        // `crm.get[Order](path)` reads the answer as JSON as the kind it names: a record, a list, an Option, or a value,
        // with records and lists inside.
        let answer = |checker: &mut Self| match kind {
            None => text(),
            Some(kind) => {
                checker.answer_kind(Said::new(kind), &mut HashSet::new());
                checker.declared(kind)
            }
        };
        let one_text = args.len() == 1 && fits(&args[0], &text());
        if secret.source == Source::Model {
            if method != "ask" {
                self.err(&e.span, format!("{name} is a model, and a model is asked: {name}.ask(prompt)"), None);
            } else if !one_text {
                self.err(
                    &e.span,
                    "ask takes the Text the model is asked",
                    Some(format!("{name}.ask(\"Summarize: {{text}}\")")),
                );
            }
            return answer(self);
        }
        match method {
            "get" => {
                if !one_text {
                    self.err(
                        &e.span,
                        "get takes the path asked for, a Text",
                        Some(format!("{name}.get(\"/orders/{{id}}\")")),
                    );
                }
            }
            "post" => {
                if args.len() != 2 || !fits(&args[0], &text()) {
                    self.err(
                        &e.span,
                        "post takes the path and the value it sends",
                        Some(format!("{name}.post(\"/tickets\", ticket)")),
                    );
                } else if args[1].kind == TyKind::Secret {
                    self.err(&call_args[1].span, "a secret is never sent", None);
                }
            }
            _ => self.err(
                &e.span,
                format!("{name} is a service over HTTP, and is asked by get or post"),
                Some(format!("{name}.get(\"/path\") or {name}.post(\"/path\", value)")),
            ),
        }
        answer(self)
    }

    // What a test says a model or a service answers: asked as the program asks it, each `_` whatever is sent.
    fn answers(&mut self, answers: &'a ast::Answers, span: &Span, scope: &mut Scope) {
        let ast::Answers { system, method, args, reply } = answers;
        let source = self.prog.secret(system).map(|secret| &secret.source);
        let (methods, example) = match source {
            Some(Source::Model) => (&["ask"][..], format!("{system}.ask(_) -> \"...\"")),
            Some(Source::Http) => {
                (&["get", "post"][..], format!("{system}.get(\"/path\") -> ..., or {system}.post(\"/path\", _) -> ..."))
            }
            _ => {
                let sql = matches!(source, Some(Source::Sqlite | Source::Postgres | Source::Mysql));
                let help = sql.then(|| format!("a test gives it its tables: database {system} \"create table ...\""));
                self.err(span, format!("{system} is not a model or a service of this program"), help);
                return;
            }
        };
        let takes = if method == "post" { 2 } else { 1 };
        if !methods.contains(&method.as_str()) || args.len() != takes {
            let asked = args.iter().map(|arg| arg.as_ref().map_or_else(|| "_".into(), show_expr)).collect::<Vec<_>>();
            self.err(span, format!("{system} is not asked {method}({})", asked.join(", ")), Some(example));
            return;
        }
        for (at, arg) in args.iter().enumerate() {
            let Some(arg) = arg else { continue };
            if at == 0 {
                self.need(arg, scope, &text());
            } else {
                self.sent(arg, scope);
            }
        }
        match reply {
            ast::Reply::Value(value) => self.sent(value, scope),
            ast::Reply::Status(status) if !(400..=599).contains(status) => self.err(
                span,
                format!("{status} is no status a system fails with, which is from 400 to 599"),
                Some("one that answers is said by its answer, -> \"...\"".into()),
            ),
            ast::Reply::Status(_) | ast::Reply::Nothing => {}
        }
    }

    // A value sent as JSON, any but a secret.
    fn sent(&mut self, value: &'a Expr, scope: &mut Scope) {
        if self.expr(value, scope).kind == TyKind::Secret {
            self.err(&value.span, "a secret is never sent", None);
        }
    }

    // A kind an answer of JSON is read as: what a value holds, a record of such kinds, or a list, an Option, a Result, a
    // set, a map, or a tuple of them.
    fn answer_kind(&mut self, said: Said, seen: &mut HashSet<String>) {
        let kind = said.ty;
        if ["Option", "Result", "List", "Set", "Map", TUPLE].contains(&kind.name.as_str()) && !kind.args.is_empty() {
            said.args().for_each(|arg| self.answer_kind(arg, seen));
            return;
        }
        let prog = self.prog;
        if Number::of(&kind.name).is_some() || COLUMN_KINDS.contains(&kind.name.as_str()) || kind.name == "Zoned" {
            return;
        }
        if !prog.enums.contains(&kind.name) && !prog.records.contains(&kind.name) {
            self.err(
                &kind.span,
                format!("an answer is read as a record, a list, an Option, or a value, and {} is not one", kind.name),
                None,
            );
        } else if seen.insert(said.shown()) {
            let used = said.used(prog.kinds_of(&kind.name));
            prog.parts_of(&kind.name).for_each(|held| self.answer_kind(used.place(held), seen));
        }
    }

    // The kind of a query's rows: a record whose fields a column can hold, each an Int, a Text, a Bool, an amount, an
    // Id, a Time, a tag of an enum, or an Option of one. Each row is checked against it when it comes.
    fn query_row(&mut self, kind: &SType) -> Ty {
        fn column(prog: &Program, said: Said) -> bool {
            let ty = said.ty;
            if ty.name == "Option" {
                return said.args().next().is_some_and(|arg| arg.ty.name != "Option" && column(prog, arg));
            }
            Number::of(&ty.name).is_some() || COLUMN_KINDS.contains(&ty.name.as_str()) || prog.is_plain(&ty.name)
        }
        let prog = self.prog;
        let Some(record) = prog.record(&kind.name) else {
            self.err(
                &kind.span,
                format!("the rows of a query are read as a record, and {} is not one", kind.name),
                None,
            );
            return Ty::any();
        };
        let used = Said::new(kind).used(&record.kinds);
        for field in &record.fields {
            if !column(prog, used.place(&field.ty)) {
                self.err(
                    &kind.span,
                    format!("{} of {} cannot be a column of a row", field.name, record.name),
                    Some(
                        "a row holds a number, a Text, a Bool, an amount, an Id, a Time, a Duration, a Date, Bytes, a tag, or an Option of one"
                            .into(),
                    ),
                );
            }
        }
        self.declared(kind)
    }

    // `K.of(x)`, `K.holds(x)`, `K.parse(text)`, and `K.wrap(x)`, of a kind of number `K`: a number in the kind, whether
    // the kind holds it, the number a text writes, which a person may type anything in, and the bits that fit.
    fn of_kind(&mut self, e: &'a Expr, kind: Number, name: &str, args: &'a [Expr], scope: &mut Scope) -> Ty {
        let mut given: Vec<Ty> = args.iter().map(|arg| self.expr(arg, scope)).collect();
        let shown = kind.name();
        // A number written to be brought into a kind is of that kind at once; one that is asked about, or cut to its
        // bits, is of the kind it has by itself, or of the largest when an Int does not hold it.
        if let ([arg], [one]) = (args, given.as_mut_slice()) {
            if name == "of" {
                *one = self.settle(arg, one.clone(), &number(kind));
            } else if self.found.unheld.contains_key(&arg.id) {
                *one = self.settle(arg, one.clone(), &number(Number::Fixed(Width::U128)));
            }
        }
        let one = match given.as_slice() {
            [one] => Some(one.kind.clone()),
            _ => None,
        };
        let is_number = matches!(one, Some(TyKind::Any | TyKind::Number(_)));
        let is_whole = match one {
            Some(TyKind::Any) => true,
            Some(TyKind::Number(one)) => one.is_whole(),
            _ => false,
        };
        let (fine, takes, result) = match name {
            "parse" => (matches!(one, Some(TyKind::Any | TyKind::Text)), "the Text to read", Ty::opt(number(kind))),
            "of" => (is_number, "one number", number(kind)),
            "holds" => (is_number, "one number", boolean()),
            "wrap" if kind.is_whole() => (is_whole, "one whole number", number(kind)),
            _ => {
                let has = if kind.is_whole() { "of, holds, parse, and wrap" } else { "of, holds, and parse" };
                self.err(&e.span, format!("{shown} has {has}, and not {name}"), Some(format!("{shown}.parse(text)")));
                return Ty::any();
            }
        };
        if !fine {
            let example = if name == "parse" { "typed" } else { "n" };
            self.err(&e.span, format!("{shown}.{name} takes {takes}"), Some(format!("{shown}.{name}({example})")));
        }
        result
    }

    // `Date.of(2026, 12, 25)`, `Set.of(items)`: a value of a kind made of others, or read from a text.
    fn of_itself(
        &mut self,
        e: &'a Expr,
        (kind, methods): (Ty, &'static [Method]),
        name: &str,
        args: &'a [Expr],
        scope: &mut Scope,
    ) -> Ty {
        let mut given: Vec<Ty> = args.iter().map(|arg| self.expr(arg, scope)).collect();
        let Some(method) = methods.iter().find(|(one, _, _)| *one == name) else {
            let names: Vec<&str> = methods.iter().map(|(one, _, _)| *one).collect();
            self.err(&e.span, format!("{} has {}, and not {name}", show(&kind), names.join(" and ")), None);
            return Ty::any();
        };
        self.asked_with(e, None, &kind, method, args, &mut given);
        if let (TyKind::Date, [year, month, day]) = (&kind.kind, args)
            && let (ExprKind::Int(y), ExprKind::Int(m), ExprKind::Int(d)) = (&year.kind, &month.kind, &day.kind)
        {
            let part = |n: &i128| i64::try_from(*n).ok();
            let made = part(y).zip(part(m)).zip(part(d)).and_then(|((y, m), d)| Date::of(y, m, d));
            if made.is_none() {
                self.err(&e.span, format!("{y}-{m:02}-{d:02} is not a day of the calendar"), None);
            }
        }
        // What a map or a set holds is what it is made of.
        let made = match (&kind.kind, given.first().and_then(Ty::inner)) {
            (TyKind::Set(_), Some(of)) => Ty::set(of.clone()),
            (TyKind::Map(..), Some(Ty { kind: TyKind::Tuple(pair), .. })) if pair.len() == 2 => {
                Ty::map(pair[0].clone(), pair[1].clone())
            }
            _ => kind,
        };
        if let TyKind::Set(of) | TyKind::Map(of, _) = &made.kind {
            self.key_kind(of, &e.span);
        }
        gives(method.2, &made)
    }

    // What a method is asked with, held to what it takes, and a number written there made of the kind it takes. `recv`
    // is what it is asked of, when that is a value.
    fn asked_with(
        &mut self,
        e: &'a Expr,
        recv: Option<&Expr>,
        t: &Ty,
        (name, wants, _): &Method,
        args: &'a [Expr],
        given: &mut [Ty],
    ) {
        if given.len() != wants.len() {
            let takes = if wants.is_empty() {
                "nothing".to_string()
            } else {
                wants.iter().map(|one| one.name()).collect::<Vec<_>>().join(" and ")
            };
            let word = if given.len() == 1 { "argument" } else { "arguments" };
            self.err(&e.span, format!("{name} takes {takes}, found {} {word}", given.len()), None);
            return;
        }
        for (i, want) in wants.iter().enumerate() {
            let kind = want.kind(t);
            if let Some(kind) = &kind {
                given[i] = self.settle(&args[i], given[i].clone(), kind);
            }
            let ok = match (want, &kind) {
                (_, Some(kind)) => fits(&given[i], kind),
                (Takes::Rounding, _) => Takes::is_rounding(&args[i]),
                _ => fits(&given[i], &int()) || given[i].kind == TyKind::Number(Number::Decimal),
            };
            if ok {
                if let Some((message, help)) = want.written(&args[i]) {
                    self.err(&args[i].span, message, Some(help));
                }
            } else if let (Takes::Rounding, Some(recv)) = (want, recv) {
                let all: Vec<String> = ROUNDINGS.iter().map(|one| format!("\"{one}\"")).collect();
                self.err(
                    &args[i].span,
                    format!("{name} says how it rounds, as one of {}", all.join(", ")),
                    Some(rounded_call(recv, name, args)),
                );
            } else {
                // A map and a set say what they hold.
                let of = match (want, &kind) {
                    (Takes::Key | Takes::Item | Takes::Items, Some(kind)) => match recv.map(|recv| &recv.kind) {
                        Some(ExprKind::Name(held)) => format!(": {} of {held} is {}", want.name(), show(kind)),
                        _ => format!(": {} here is {}", want.name(), show(kind)),
                    },
                    _ => String::new(),
                };
                let all: Vec<&str> = wants.iter().map(|one| one.name()).collect();
                self.err(
                    &args[i].span,
                    format!("{name} takes {}{of}, found {}", all.join(" and "), show(&given[i])),
                    None,
                );
            }
        }
    }

    // `found.default(0)`, what an Option or a Result holds, or a value when it holds none; and `found.or_err("why")`, an
    // Option as a Result. What is given is worked out only when it is needed.
    fn instead(&mut self, e: &'a Expr, name: &str, of: &Ty, args: &'a [Expr], given: &[Ty]) -> Ty {
        let held = of.holds().first().map_or_else(Ty::any, |held| (*held).clone());
        let ([arg], [got]) = (args, given) else {
            self.err(&e.span, format!("{name} takes 1 argument, found {}", given.len()), None);
            return if name == "default" { held } else { Ty::result(held, Ty::any()) };
        };
        if name == "or_err" {
            if let TyKind::Result(..) = of.kind {
                self.err(&e.span, format!("or_err makes a Result of an Option, and this is {}", show(of)), None);
            }
            return Ty::result(held, got.clone());
        }
        let got = self.settle(arg, got.clone(), &held);
        // Also where neither kind says all, `xs.first().default([])`.
        join(&held, &got).filter(|_| fits(&got, &held)).unwrap_or_else(|| {
            self.err(
                &arg.span,
                format!("default is {}, as what {} holds, found {}", show(&held), show(of), show(&got)),
                None,
            );
            held
        })
    }

    #[allow(clippy::too_many_lines)]
    fn method(&mut self, e: &'a Expr, scope: &mut Scope) -> Ty {
        let ExprKind::Method { recv, name, args, kind, .. } = &e.kind else { unreachable!() };
        let prog = self.prog;
        let recv_name = match &recv.kind {
            ExprKind::Name(n) => Some(n.as_str()),
            _ => None,
        };
        if recv_name == Some("Id") && name == "new" {
            for arg in args {
                self.expr(arg, scope);
            }
            return id();
        }
        if recv_name == Some("Id") && !scope.has("Id") && name != "parse" {
            self.err(
                &e.span,
                format!("Id has new and parse, and not {name}"),
                Some("Id.new(), or Id.parse(text)".into()),
            );
            for arg in args {
                self.expr(arg, scope);
            }
            return Ty::any();
        }
        // `Id.parse(text)`: the identity a text writes in its 32 hex digits, as a person reads theirs, or none.
        if recv_name == Some("Id") && name == "parse" {
            let given: Vec<Ty> = args.iter().map(|arg| self.expr(arg, scope)).collect();
            if given.len() != 1 || !fits(&given[0], &text()) {
                self.err(&e.span, "Id.parse takes the Text to read", Some("Id.parse(typed)".into()));
            }
            return Ty::opt(id());
        }
        if let Some(kind) = recv_name.filter(|name| !scope.has(name)).and_then(Number::of) {
            return self.of_kind(e, kind, name, args, scope);
        }
        if let Some(asked) = recv_name.filter(|name| !scope.has(name)).and_then(asked) {
            return self.of_itself(e, asked, name, args, scope);
        }
        let t = self.expr(recv, scope);
        self.is_known(e, recv, name, &t);
        if let Some(interface) = self.of_interface(e, name, &t) {
            let args: Vec<&Expr> = std::iter::once(&**recv).chain(args).collect();
            return self.pure_call(e, &asked_name(interface, name), &args, Some(recv.id), scope);
        }
        let secret = t.kind == TyKind::Secret;
        let query = secret && (name == "query" || name == "one");
        if query && let Some((sql, params)) = args.split_first() {
            self.expr(sql, scope);
            self.sql_params(params, scope);
        }
        let methods = if t.is_any() { None } else { library(&t.kind) };
        let method = methods.and_then(|all| method_of(all, name, args.len()));
        let mut given: Vec<Ty> = Vec::new();
        for (at, arg) in args.iter().enumerate().filter(|_| !query) {
            let takes = method.and_then(|(_, takes, _)| takes.get(at)?.kind(&t));
            self.ask(arg, &takes.unwrap_or_else(Ty::any));
            // What an Option or a Result has instead is worked out when it holds nothing.
            self.under(recv);
            given.push(self.expr(arg, scope));
            self.past();
        }
        let outside = if secret {
            recv_name.and_then(|n| prog.secret(n)).filter(|one| matches!(one.source, Source::Model | Source::Http))
        } else {
            None
        };
        if let Some(outside) = outside {
            return self.outside_call(e, name, kind.as_deref(), args, outside, &given);
        }
        if secret {
            if name == "exec" {
                let conn = recv_name.unwrap_or("db");
                self.err(
                    &e.span,
                    "a write to a database is a message, sent once the event is on disk, and not a value",
                    Some(format!("after 0.ms {conn}.exec(\"insert ...\", x) key x else failed(x)")),
                );
                return Ty::any();
            }
            if query && let Some(kind) = kind {
                let row = self.query_row(kind);
                return if name == "query" { Ty::list(row) } else { Ty::opt(row) };
            }

            if name == "verify" {
                if given.len() != 1 || !fits(&given[0], &text()) {
                    self.err(
                        &e.span,
                        "verify takes the Text to compare with the secret",
                        Some("allow pin.verify(code)".into()),
                    );
                }
                return boolean();
            }
            self.err(
                &e.span,
                format!("a secret is queried or verified, and {name} is neither"),
                Some("db.query(\"select ...\") or pin.verify(text)".into()),
            );
            return Ty::any();
        }
        if name == "contains" {
            if !fits(&t, &text()) {
                self.err(&recv.span, format!("contains is asked of a Text, found {}", show(&t)), None);
            }
            return boolean();
        }
        // How many times the history of a test has a name.
        if name == "of" && (t.is_any() || t == rec("History")) {
            return int();
        }
        if name == "short" {
            if !fits(&t, &id()) || !given.is_empty() {
                self.err(
                    &e.span,
                    format!("short is asked of an Id, with nothing, found {}", show(&t)),
                    Some("text \"{order.id.short()}\"".into()),
                );
            }
            return text();
        }
        if let TyKind::Opt(_) | TyKind::Result(..) = &t.kind
            && matches!(name.as_str(), "default" | "or_err")
        {
            return self.instead(e, name, &t, args, &given);
        }
        if let Some(method) = method {
            self.asked_with(e, Some(recv), &t, method, args, &mut given);
            // A value put in a map or a set that says nothing yet says what it holds.
            if name == "with" && holds_any(&t) {
                let said = match (&t.kind, given.as_slice()) {
                    (TyKind::Map(..), [key, value]) => Ty::map(key.clone(), value.clone()),
                    (TyKind::Set(_), [item]) => Ty::set(item.clone()),
                    _ => t.clone(),
                };
                self.key_kind(said.holds()[0], &e.span);
                return refine(&t, &said).unwrap_or(t);
            }
            return gives(method.2, &t);
        }
        if t.is_any() {
            return Ty::any();
        }
        let mut names: Vec<&str> = methods.map(|all| all.iter().map(|(one, _, _)| *one).collect()).unwrap_or_default();
        names.dedup();
        names.extend(self.by_interfaces(&t, &e.span));
        let shown = show(&t);
        // What another kind has is no slip of the keys, and one of those has the edit; otherwise the help lists the methods
        // of the kind.
        let others = kinds_with(name);
        let near = if names.is_empty() || !others.is_empty() {
            crate::errors::suggest::Slip::default()
        } else {
            slip(&e.span, name, names.iter().copied())
        };
        // What another language names so is said with what is written here.
        let ours = foreign::method(name).filter(|_| !names.contains(&name.as_str()));
        if names.is_empty() {
            let help = if let TyKind::Taken(kind) = &t.kind { Some(any_kind(kind)) } else { ours.map(str::to_string) };
            self.err(&e.span, format!("{shown} has no methods"), self.not_had(&t, name, &e.span).or(help));
        } else if near.replace.is_empty() {
            let mut has = format!("the methods of {shown} are {}", names.join(", "));
            if !others.is_empty() {
                has = format!("{name} is a method of {}; {has}", others.join(", "));
            }
            if let TyKind::Taken(kind) = &t.kind {
                has = format!("{has}; {}", any_kind(kind));
            }
            let help = ours.map_or_else(|| has.clone(), |ours| format!("{ours}; {has}"));
            let help = self.not_had(&t, name, &e.span).unwrap_or(help);
            self.err(&e.span, format!("{shown} has no method {name}"), Some(help));
        } else {
            self.err_edit(&e.span, format!("{shown} has no method {name}"), near.help, near.replace);
        }
        Ty::any()
    }
}

// ---- screens
impl<'a> Checker<'a> {
    fn screen(&mut self, screen: &'a ast::Screen) {
        let prog = self.prog;
        self.screen_name.clone_from(&screen.name);
        self.address(screen);
        let mut scope = self.param_scope(&screen.params, self.globals());
        self.flows_in(&mut scope);
        for local in screen.locals.iter().chain(&screen.presence) {
            self.stmt(local, &mut scope, &mut Ctx::none());
        }
        // A total of a flow is the value its expression has over the flow's rows.
        for total in prog.totals.values() {
            if total.screen == screen.name {
                let t = self.expr(&total.expr, &mut scope);
                scope.set(total.name.clone(), t);
            }
        }
        let mut keeps: Ordered<WindowName> = Ordered::default();
        for stmt in screen.locals.iter().chain(&screen.presence) {
            if let StmtKind::Local { name, .. } | StmtKind::Presence { name, .. } = &stmt.kind {
                let ty = scope.get(name).cloned().unwrap_or_else(Ty::any);
                self.kept_by_window(name, &ty, &stmt.span);
                keeps.insert(name.clone(), WindowName { ty, presence: matches!(stmt.kind, StmtKind::Presence { .. }) });
            }
        }
        self.windows.insert(screen.name.clone(), keeps);
        self.owns = Ordered::default();
        // `presence` is how many windows are there, and for each thing a window puts there, what the others put.
        let name = format!("presence of {}", screen.name);
        let mut others: Ordered<Ty> = Ordered::default();
        others.insert("count", int());
        for item in &screen.presence {
            if let StmtKind::Presence { name, .. } = &item.kind {
                others.insert(name.clone(), Ty::list(scope.get(name).cloned().unwrap_or_else(Ty::any)));
            }
        }
        self.dynamic.insert(name.clone(), others);
        scope.set("presence", rec(&name));
        if let Some(allow) = &screen.allow {
            self.need(allow, &mut scope, &boolean());
        }
        // A screen runs where the window is, and a secret never leaves the server.
        let mut secrets = Vec::new();
        walk_ui(&screen.ui, &mut |e| {
            if let ExprKind::Name(n) = &e.kind
                && prog.secret(n).is_some()
            {
                secrets.push((e.span.clone(), n.clone()));
            }
        });
        for (span, n) in secrets {
            self.err(&span, format!("{n} is a secret, and a screen cannot read it"), None);
        }
        self.ui(&screen.ui, &mut scope);
        self.flow_rows.clear();
    }

    // The rows of each flow as a view shows them, which a template reads by its name, and one that takes arguments by a
    // call.
    fn flows_in(&mut self, scope: &mut Scope) {
        let prog = self.prog;
        self.flow_rows.clear();
        for name in prog.flows.keys() {
            let flow = prog.flow(name).expect("a flow");
            let marks = self.marks_of(&flow.collection);
            let row = match prog.view(&flow.view) {
                Some(view) if prog.records.contains(&view.of.name) => self.row_of(view),
                _ => Ty::any(),
            };
            let rows = Ty::list(row.with_marks([&marks])).with_marks([&marks]);
            if flow.params.is_empty() {
                scope.set(name, rows.clone());
            }
            self.flow_rows.insert(name.to_string(), rows);
        }
    }

    // The components no screen draws, as those of a package that is published: a component that is drawn is checked
    // where it is, with what it is given, and one that is not yet, with its props of the kinds it says.
    fn components(&mut self) {
        let prog = self.prog;
        let mut drawn: HashSet<&str> = HashSet::new();
        for name in prog.screens.keys() {
            each_ui(&prog.screen(name).expect("a screen").ui, &mut |node| {
                if let UiKind::Given { component, .. } = &node.kind {
                    drawn.insert(component);
                }
            });
        }
        for name in prog.components.keys() {
            let component = prog.component(name).expect("a component");
            if drawn.contains(component.name.as_str()) {
                continue;
            }
            self.at = format!("component {name}");
            self.screen_name.clone_from(&component.name);
            let (actions, props): (Vec<Param>, Vec<Param>) =
                component.params.iter().cloned().partition(|param| param.ty.name == "Action");
            self.given_actions = actions.into_iter().map(|param| param.name).collect();
            let mut scope = self.params_in(&props, self.globals(), Checker::held);
            self.flows_in(&mut scope);
            scope.set("presence", Ty::any());
            self.owns = Ordered::default();
            for own in &component.own {
                if let StmtKind::Own { name, ty, expr } = &own.kind {
                    let t = self.named(name, ty.as_ref(), expr, &mut scope);
                    scope.set(name.clone(), t.clone());
                    self.owns.insert(name.clone(), t);
                }
            }
            self.ui(&component.ui, &mut scope);
            self.flow_rows.clear();
            self.given_actions.clear();
        }
    }

    // A screen has an address, which a browser shows and keeps: what it takes is written there, so it takes only what an
    // address holds and nothing that is a person's.
    fn address(&mut self, screen: &ast::Screen) {
        for param in &screen.params {
            if param.personal.is_some() || param.secret {
                let what = if param.secret { "a secret" } else { "personal" };
                self.err(
                    &param.span,
                    format!(
                        "screen {} takes {} as {what}, and a screen's address is kept in the browser's history",
                        screen.name, param.name
                    ),
                    Some("take the Id of the row it is in, and read it on the screen".into()),
                );
                continue;
            }
            let name = &param.ty.name;
            if Number::of(name).is_some() || ADDRESS_KINDS.contains(&name.as_str()) || self.prog.is_plain(name) {
                continue;
            }
            self.err(
                &param.ty.span,
                format!("screen {} takes {}: {}, and a screen's address holds only an Id, a number, a Text, a Bool, a Money, a Time, a Duration, a Date, or a tag", screen.name, param.name, show_type(&param.ty)),
                Some(format!("take the Id of the row, and read the row on the screen: {}: Id", param.name)),
            );
        }
    }

    #[allow(clippy::too_many_lines)]
    fn ui(&mut self, nodes: &'a [Ui], scope: &mut Scope) {
        let prog = self.prog;
        for node in nodes {
            match &node.kind {
                UiKind::Text(parts) => {
                    for part in parts {
                        if let Part::Expr(e) = part {
                            self.shown(e, scope);
                        }
                    }
                }
                UiKind::If { cond, then, els } => {
                    self.condition(cond, scope);
                    // `if rows[id] is some(row)` names the row for what the branch shows, as it does in an effect.
                    let mut inner = scope.inner();
                    self.bind_pattern(cond, &mut inner);
                    self.ui(then, &mut inner);
                    self.ui(els, scope);
                }
                UiKind::For { head, children } => {
                    let mut item = Ty::any();
                    if let Some(source) = &head.source {
                        let t = self.expr(source, scope);
                        item = self.item_of(&t, &source.span);
                    } else if !head.flow.is_empty() {
                        match prog.flow(&head.flow) {
                            Some(flow) => self.call_args(&head.flow, &flow.params, &head.args, scope, &node.span),
                            None => {
                                for arg in &head.args {
                                    self.expr(arg, scope);
                                }
                            }
                        }
                        if let Some(listed) = self.flow_rows.get(&head.flow)
                            && let TyKind::List(of) = &listed.kind
                        {
                            item = of.with_marks([&listed.marks]);
                        }
                    }
                    let mut inner = scope.inner();
                    inner.set(head.item.clone(), self.shaped(head.shape.as_deref(), item));
                    if let Some(key) = &head.key {
                        self.expr(key, &mut inner);
                    }
                    self.ui(children, &mut inner);
                }
                UiKind::El(el) => self.element(el, &node.span, scope),
                UiKind::Slot { children, .. } => self.ui(children, scope),
                UiKind::Given { component, props, owns, children } => {
                    // What a component is given is of the kind its prop is, where it is given.
                    for prop in props {
                        let got = self.expr(&prop.expr, scope);
                        let want = self.held(&prop.ty);
                        // What it reads of a row is read here, of the row that it is given.
                        let want = self.standing_in(&got, &want).unwrap_or(want);
                        let got = self.settle(&prop.expr, got, &want);
                        if !fits(&got, &want) {
                            self.err(
                                &prop.expr.span,
                                format!("{} of {component} is {}, found {}", prop.name, show(&want), show(&got)),
                                self.turned(&got, &want),
                            );
                        }
                    }
                    // Its own values are its own: what is inside it reads them, and its actions set them.
                    let mut inner = scope.inner();
                    let outer = self.owns.clone();
                    for (name, expr) in owns {
                        let t = self.expr(expr, &mut inner);
                        inner.set(name.clone(), t.clone());
                        self.owns.insert(name.clone(), t);
                    }
                    self.ui(children, &mut inner);
                    self.owns = outer;
                }
                UiKind::Widget(widget) => {
                    // A widget is given values the window holds, of the kind its prop is, and gives an event's action only
                    // what a window sends, which the server checks as it checks a click's.
                    for prop in &widget.props {
                        let got = self.expr(&prop.expr, scope);
                        let want = self.held(&prop.ty);
                        let got = self.settle(&prop.expr, got, &want);
                        if !fits(&got, &want) {
                            self.err(
                                &prop.expr.span,
                                format!("{} of {} is {}, found {}", prop.name, widget.name, show(&want), show(&got)),
                                self.turned(&got, &want),
                            );
                        }
                    }
                    for on in &widget.on {
                        let mut inner = scope.inner();
                        for param in &on.params {
                            if Number::of(&param.ty.name).is_none()
                                && !["Text", "Bool", "Id", "Time", "Duration", "Date", "Bytes"]
                                    .contains(&param.ty.name.as_str())
                            {
                                self.err(
                                    &param.span,
                                    format!(
                                        "{} of the event {} is {}, and a widget gives a number, a Text, a Bool, an Id, a Time, a Duration, a Date, or Bytes",
                                        param.name,
                                        on.event,
                                        show_type(&param.ty)
                                    ),
                                    None,
                                );
                            }
                            let t = self.declared(&param.ty);
                            inner.set(param.name.clone(), t);
                        }
                        self.action(&on.action, &mut inner);
                    }
                    for attr in &widget.attrs {
                        for part in &attr.parts {
                            if let Part::Expr(e) = part {
                                self.expr(e, scope);
                            }
                        }
                    }
                }
                UiKind::Component { .. } => {}
            }
        }
    }

    fn element(&mut self, el: &'a El, span: &Span, scope: &mut Scope) {
        let prog = self.prog;
        // An attribute shows its holes as a text does.
        for attr in &el.attrs {
            for part in &attr.parts {
                if let Part::Expr(e) = part {
                    self.shown(e, scope);
                }
            }
        }
        for on in &el.on {
            self.action(&on.action, scope);
            if let Some(when) = &on.when {
                let cond = self.expr(when, scope);
                if !fits(&cond, &boolean()) {
                    self.err(&when.span, format!("when takes a Bool, found {}", show(&cond)), None);
                }
            }
        }
        if let Some(model) = &el.model
            && let Some(kept) = self.modelled(model)
        {
            match control_kind(prog, el, model, &kept, &show(&kept)) {
                Ok(kind) => {
                    self.found.model_kind.insert(place_of(el), kind);
                }
                Err((wrong, help)) => self.err(&model.span, wrong, help),
            }
        }
        if let Some(scroll) = &el.scroll
            && !prog.flows.contains(scroll)
        {
            self.err_name(span, format!("unknown flow {scroll}"), scroll, prog.flows.keys());
        }
        self.ui(&el.children, scope);
    }

    // The kind of what a control is bound to: a value the window keeps, or a field of the record it holds, which is there
    // to be set, and is no person's, since whose it is only an argument of an effect says.
    fn modelled(&mut self, model: &Model) -> Option<Ty> {
        let prog = self.prog;
        let window = self.windows.get(&self.screen_name);
        let kept = window.and_then(|names| names.get(&model.name)).map(|kept| kept.ty.clone());
        let Some(mut held) = kept.or_else(|| self.owns.get(&model.name).cloned()) else {
            let root = written_name(&model.name);
            let names = window.into_iter().flat_map(Ordered::keys).chain(self.owns.keys());
            let names: Vec<String> = names.map(|name| written_name(name).to_string()).collect();
            let wrong = format!("{root} is not a local or an own value of screen {}", self.screen_name);
            let near = prog.near(&model.span, root, names.iter().map(String::as_str));
            let help = near.help.unwrap_or_else(|| "s-model binds an input to one of them".into());
            self.err_edit(&model.span, wrong, Some(help), near.replace);
            return None;
        };
        let mut path = written_name(&model.name).to_string();
        for field in &model.fields {
            let TyKind::Rec(of) = &held.kind else {
                if !held.is_any() {
                    let wrong = format!("{path} is {}, and a control is bound to a field of a record", show(&held));
                    self.err(&model.span, wrong, None);
                }
                return None;
            };
            let declared = prog.record(&of.name).and_then(|record| record.fields.iter().find(|one| one.name == *field));
            if declared.is_some_and(|one| one.personal.is_some()) {
                let wrong = format!("{path}.{field} is a person's, and a control is bound to no field of theirs");
                let given = format!("local {field}, and an effect that takes it as theirs: personal {field} of caller");
                self.err(&model.span, wrong, Some(given));
                return None;
            }
            held = self.field_of(&held, field, &model.span);
            path = format!("{path}.{field}");
        }
        Some(held)
    }

    fn action(&mut self, action: &'a Action, scope: &mut Scope) {
        let prog = self.prog;
        match action {
            Action::Call { name, args, .. } if self.given_actions.contains(name) => {
                for arg in args {
                    self.expr(arg, scope);
                }
            }
            Action::Call { name, args, span } => self.call_effect(name, args, scope, span, "a button"),
            Action::Assign { name, expr, span } => {
                let got = self.expr(expr, scope);
                // A button changes what its window keeps, as `=` does in an effect, and nothing else.
                let window = self.windows.get(&self.screen_name);
                let kept = window
                    .and_then(|names| names.get(name))
                    .map(|kept| kept.ty.clone())
                    .or_else(|| self.owns.get(name).cloned());
                match kept {
                    None => {
                        let names: Vec<&str> = window.map(|names| names.keys().collect()).unwrap_or_default();
                        let near = did_you_mean(name, names);
                        let message = if prog.shared.contains(name) {
                            format!("{name} is shared, and a button does not write shared state")
                        } else {
                            format!("{name} is not a local or a presence of screen {}", self.screen_name)
                        };
                        self.err(
                            span,
                            message,
                            Some(near.unwrap_or_else(|| "call an effect to change shared state".into())),
                        );
                    }
                    Some(kept) => {
                        let got = self.settle(expr, got, &kept);
                        if !fits(&got, &kept) {
                            self.err(
                                &expr.span,
                                format!("{name} is {}, found {}", show(&kept), show(&got)),
                                self.turned(&got, &kept),
                            );
                        }
                    }
                }
            }
            Action::Go { name, args, in_, span } => {
                self.organisation(in_.as_ref(), scope);
                if let Some(screen) = prog.screen(name) {
                    self.call_args(name, &screen.params, args, scope, span);
                } else {
                    for arg in args {
                        self.expr(arg, scope);
                    }
                    self.err_name(span, format!("unknown screen {name}"), name, prog.screens.keys());
                }
            }
            Action::Back(_) => {}
        }
    }
}

// Each form learns what its inputs are cleared to when its call commits: the value each one's local, or own value,
// starts with. A form is an element with `s-form`.
fn form_resets(ui: &mut [Ui], locals: &[Stmt], form: Option<&mut Vec<(String, Expr)>>, owns: &HashMap<String, Expr>) {
    fn reset(resets: &mut Vec<(String, Expr)>, name: &str, locals: &[Stmt], owns: &HashMap<String, Expr>) {
        let local = locals.iter().find_map(|stmt| match &stmt.kind {
            StmtKind::Local { name: one, expr, .. } if one == name => Some(expr),
            _ => None,
        });
        if let Some(init) = local.or_else(|| owns.get(name))
            && !resets.iter().any(|(one, _)| one == name)
        {
            resets.push((name.to_string(), init.clone()));
        }
    }
    let mut form = form;
    for node in ui {
        if let UiKind::El(el) = &mut node.kind
            && el.form
        {
            let mut resets = Vec::new();
            if let Some(model) = &el.model {
                reset(&mut resets, &model.name, locals, owns);
            }
            form_resets(&mut el.children, locals, Some(&mut resets), owns);
            el.resets = Some(resets);
            continue;
        }
        if let UiKind::El(el) = &node.kind
            && let Some(model) = &el.model
            && let Some(resets) = form.as_deref_mut()
        {
            reset(resets, &model.name, locals, owns);
        }
        let inside = match &node.kind {
            UiKind::Given { owns: given, .. } => {
                let mut inside = owns.clone();
                inside.extend(given.iter().cloned());
                inside
            }
            _ => owns.clone(),
        };
        for inner in inner_uis_mut(node) {
            form_resets(inner, locals, form.as_deref_mut(), &inside);
        }
    }
}

/// Checks the kinds of a program, and writes on it what the checker found: the kind of each expression, the record
/// of each field read and written, the inputs that hold an Int, the forms' resets, and what each screen keeps.
///
/// # Errors
///
/// Every mistake of kinds, each once: a mistake inside a component is found once for each place it is used.
pub fn check_types(prog: &mut Program) -> Result<()> {
    let mut checker = Checker::new(prog);
    checker.run();
    let Checker { errors, mut types, windows, found: mut notes, shared, results, shapes, uses, behind, .. } = checker;
    let uses = uses.into_iter().map(|(id, Use { of, with, .. })| (id, super::program::Use { of, with })).collect();
    let said = |ty: &Ty| type_of(ty, &Span::default());
    let kept = shared.iter().filter_map(|(name, ty)| Some((name.to_string(), said(ty)?))).collect();
    let gives = results.iter().filter_map(|(name, ty)| Some((name.clone(), said(ty)?))).collect();
    let mut made: HashMap<(String, i64), Vec<(String, SType)>> = HashMap::new();
    for &at in &prog.migrates {
        let ItemKind::Migrate(step) = &prog.items[at].kind else { continue };
        if let Some(reads) = &step.reads {
            let fields = reads.iter().map(|param| (param.name.clone(), param.ty.clone())).collect();
            made.insert((step.record.clone(), step.from), fields);
        }
        if let Some(Some(shape)) = shapes.get(&at) {
            let fields = shape.iter().filter_map(|(name, ty)| Some((name.to_string(), said(ty)?))).collect();
            made.insert((step.record.clone(), step.to), fields);
        }
    }
    (prog.kept, prog.gives, prog.made, prog.uses) = (kept, gives, made, uses);
    prog.behind = Rc::unwrap_or_clone(behind);
    prog.windows = windows;
    for item in &mut prog.items {
        super::walk::walk_item_mut(item, &mut |e| note(e, &mut notes, &mut types));
        if let ItemKind::Screen(screen) = &mut item.kind {
            let ast::Screen { ui, locals, .. } = screen.as_mut();
            form_resets(ui, locals, None, &HashMap::new());
            mark_inputs(ui, &notes);
        }
        let body = match &mut item.kind {
            ItemKind::Effect(effect) => Some(&mut effect.body),
            ItemKind::Test(test) => Some(&mut test.body),
            _ => None,
        };
        if let Some(body) = body {
            super::walk::each_stmt_mut(body, &mut |stmt| {
                if let StmtKind::Write { path, .. } | StmtKind::Drop(path) = &mut stmt.kind {
                    for step in &mut path.steps {
                        let place = place_of(step);
                        if let Step::Field { rec, .. } = step
                            && let Some(found) = notes.step_rec.get(&place)
                        {
                            rec.clone_from(found);
                        }
                    }
                }
            });
        }
    }
    for total in prog.totals.values_mut() {
        super::walk::walk_expr_mut(&mut total.expr, &mut |e| note(e, &mut notes, &mut types));
    }
    prog.types = types;
    let mut found = Found::default();
    for error in errors {
        let mut err = CompileError::new(error.span, error.message);
        err.help = error.help;
        err.replace = error.replace;
        found.push(err);
    }
    found.settle()
}

// What the checker found of an expression: the value of a number written, the start of a sum that has none, and of a
// field read the record it is read from, and what it is read as once forgotten.
fn note(e: &mut Expr, notes: &mut Notes, types: &mut HashMap<u32, Ty>) {
    let id = e.id;
    // A value put where an Option of it is asked for: `some` is written around it, and it is read next, on its own.
    if notes.wrapped == Some(id) {
        notes.wrapped = None;
    } else if let Some(times) = notes.lifted.get(&id).copied() {
        notes.wrapped = Some(id);
        let mut t = types.get(&id).cloned().unwrap_or_else(Ty::any);
        for _ in 0..times {
            let inner = std::mem::replace(e, Expr::new(e.span.clone(), ExprKind::None));
            types.insert(e.id, t.clone());
            let marks = t.marks.clone();
            t = t.inner().map_or_else(Ty::any, |of| of.with_marks([&marks]));
            types.insert(id, t.clone());
            e.level = inner.level;
            e.kind = ExprKind::Some(Box::new(inner));
        }
        return;
    }
    if let Some(value) = notes.number.get(&id) {
        if let ExprKind::Map { init, .. } = &mut e.kind {
            *init = Some(Box::new(Expr::new(e.span.clone(), ExprKind::Number(value.clone()))));
        } else {
            e.kind = match value {
                Value::Int(n) => ExprKind::Int(i128::from(*n)),
                other => ExprKind::Number(other.clone()),
            };
        }
        return;
    }
    if let ExprKind::Field { rec, blank, base, .. } = &mut e.kind {
        *base = notes.base.get(&id).copied().unwrap_or(Base::There);
        if let Some(found) = notes.rec.get(&id) {
            rec.clone_from(found);
        }
        if let Some(found) = notes.blank.get(&id) {
            *blank = Some(Box::new(found.clone()));
        }
    }
}

// Whether each way through a body ends with a result, or rejects.
fn ends(body: &[Stmt]) -> bool {
    match body.last().map(|stmt| &stmt.kind) {
        Some(StmtKind::Result(_) | StmtKind::Reject(_) | StmtKind::Unmatched) => true,
        Some(StmtKind::If { then, els, .. }) => ends(then) && ends(els),
        _ => false,
    }
}

fn mark_inputs(ui: &mut [Ui], notes: &Notes) {
    for node in ui {
        if let UiKind::El(el) = &mut node.kind
            && let Some(kind) = notes.model_kind.get(&place_of(&**el))
            && let Some(model) = &mut el.model
        {
            model.kind = Some(kind.clone());
        }
        for inner in inner_uis_mut(node) {
            mark_inputs(inner, notes);
        }
    }
}

// What a step of a migration reads from the step before it: nothing, for the first; the fields it made; or nothing known,
// when that step is a mistake.
enum Before {
    First,
    Made(Ordered<Ty>),
    Mistaken,
}

// What the program's kinds are made of, for the cases of a `match`.
impl super::cases::Kinds for Checker<'_> {
    fn is_of(&self, of: &Named, name: &str) -> bool {
        self.is_named(of, name)
    }

    fn field(&mut self, of: &Named, name: &str, at: &Span) -> std::result::Result<Ty, Option<String>> {
        let known = self.fields_of(&of.name);
        if !known.iter().any(|one| one == name) {
            // Said here, as what is wrong with it is not the shape.
            if self.not_shown_in(of, name, at) {
                return Ok(Ty::any());
            }
            return Err(did_you_mean(name, known.iter().map(String::as_str)));
        }
        Ok(self.field_type(of, name).unwrap_or_else(Ty::any))
    }

    fn held(&mut self, tag: &str, of: Option<&Named>) -> Option<Vec<Ty>> {
        self.held_by(tag, of)
    }
}

// What a value of a kind came from, with what each it holds came from.
fn all_marks(t: &Ty) -> Marks {
    let mut out = t.marks.clone();
    t.holds().into_iter().for_each(|of| out.add(&all_marks(of)));
    out
}

// Whether a kind is open anywhere in it: itself, or what a list or an Option holds.
pub(super) fn holds_any(t: &Ty) -> bool {
    match &t.kind {
        TyKind::Any => true,
        _ => t.holds().into_iter().any(holds_any),
    }
}

// The kind two sayings of one value share, the more known of the two wherever one of them is open; none when they
// cannot be one.
fn refine(a: &Ty, b: &Ty) -> Option<Ty> {
    match (&a.kind, &b.kind) {
        (TyKind::Any, _) => Some(b.clone()),
        (_, TyKind::Any) => Some(a.clone()),
        _ if alike(a, b) => each(a, b, refine),
        _ => join(a, b),
    }
}

// Whether a written kind holds something, or takes a kind, and does not say what.
fn is_bare(prog: &Program, ty: &SType) -> bool {
    ty.args.is_empty()
        && (matches!(ty.name.as_str(), "List" | "Option" | "Result" | "Personal" | "Replica" | "Map" | "Set")
            || !prog.kinds_of(&ty.name).is_empty())
}

// Whether a kind a body gives is of a written kind that holds something.
fn same_holder(written: &SType, got: &Ty) -> bool {
    match (written.name.as_str(), &got.kind) {
        ("List", TyKind::List(_))
        | ("Option", TyKind::Opt(_))
        | ("Map", TyKind::Map(..))
        | ("Result", TyKind::Result(..))
        | ("Set", TyKind::Set(_))
        | (TUPLE, TyKind::Tuple(_))
        | (FUNCTION, TyKind::Func(..)) => true,
        (name, TyKind::Rec(of) | TyKind::Tag(Some(of))) => of.name == name,
        _ => false,
    }
}

// What a kind a body gives holds at a place where a written kind holds something: what is inside a list or an Option,
// and the value itself for a person's value or a copy, which are marks on it.
fn inside<'t>(written: &SType, got: Option<&'t Ty>, at: usize) -> Option<&'t Ty> {
    let got = got?;
    if matches!(written.name.as_str(), "Personal" | "Replica") {
        return Some(got);
    }
    same_holder(written, got).then(|| got.holds().get(at).copied()).flatten()
}

// The kind a body gives where a written `List` or `Option` says nothing, when the body says all of it.
fn told<'t>(written: &SType, got: Option<&'t Ty>) -> Option<&'t Ty> {
    got.filter(|got| !holds_any(got) && same_holder(written, got))
}

// Each place of a written kind that does not say what it holds, with the kind the body gives there when it is known,
// read with the kind the body gives at the same place.
fn bare_places<'t>(prog: &Program, written: &'t SType, got: Option<&Ty>, out: &mut Vec<(&'t SType, Option<Ty>)>) {
    if is_bare(prog, written) {
        out.push((written, told(written, got).cloned()));
        return;
    }
    for (at, arg) in written.args.iter().enumerate() {
        bare_places(prog, arg, inside(written, got, at), out);
    }
}

// A written kind with each place that says nothing written as the body gives it, when the body says each.
fn filled(prog: &Program, written: &SType, got: Option<&Ty>) -> Option<SType> {
    if is_bare(prog, written) {
        return told(written, got).map(|kind| SType { name: show(kind), ..written.clone() });
    }
    let args: Option<Vec<SType>> =
        written.args.iter().enumerate().map(|(at, arg)| filled(prog, arg, inside(written, got, at))).collect();
    Some(SType { args: args?, ..written.clone() })
}
