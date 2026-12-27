//! What the parser reads a program into: items, statements, expressions, and what a screen draws. A field the
//! checker writes later, as the record a field read is of, is here too, empty until it does.

use super::show::written_name;
use crate::errors::Span;
use crate::value::json::Reads;
use crate::value::{Currency, Value};
use std::sync::Arc;

/// An expression, at its place. `level` is how deep it nests, counted as it is built: 0 for a form that is not
/// counted, which a form around it takes as 1. `id` names it among all others, so the checker keeps what it finds of
/// it, its kind, apart from it: a copy made of it, as a component put in its place, takes new ones
/// (`check::walk::renew`). Two expressions are equal when they are written alike at the same place.
#[derive(Clone, Debug)]
pub struct Expr {
    /// Where it starts.
    pub span: Span,
    /// What it is.
    pub kind: ExprKind,
    /// How deep it nests.
    pub level: u32,
    /// Which expression it is.
    pub id: u32,
    /// The kind of the place that it was given to, a prop of a component, where it is put for what was given.
    pub said: Option<Arc<SType>>,
    /// Which of the values that a page works out once it is, one read in many places (`check::once`).
    pub once: Option<u32>,
}

impl PartialEq for Expr {
    fn eq(&self, other: &Expr) -> bool {
        self.span == other.span && self.kind == other.kind
    }
}

/// A new name for an expression, never given before in this process.
#[must_use]
pub fn next_id() -> u32 {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Expr {
    /// What a `some` the checker wrote around a value holds, where an Option of it was asked for: it is at the very
    /// place of the value, which one a program writes is not. None for any other expression.
    #[must_use]
    pub fn lifted(&self) -> Option<&Expr> {
        match &self.kind {
            ExprKind::Some(value) if value.span == self.span => Some(value),
            _ => None,
        }
    }

    /// An expression at a place, with a name of its own.
    #[must_use]
    pub fn new(span: Span, kind: ExprKind) -> Expr {
        Expr { span, kind, level: 0, id: next_id(), said: None, once: None }
    }
}

/// A part of a text with holes.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    /// Text as it is written.
    Lit(String),
    /// A hole, shown as a screen shows it.
    Expr(Expr),
}

/// What a call of another system sends a person's data for, `for support`.
#[derive(Clone, Debug, PartialEq)]
pub struct CallPurpose {
    /// The purpose.
    pub name: String,
    /// Where it is named.
    pub span: Span,
}

/// A field of a record written in an expression.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldValue {
    /// Its name.
    pub name: String,
    /// Its value.
    pub value: Expr,
    /// Where its name is.
    pub at: Option<Span>,
    /// Whether it is taken from the record that `..order` names, and not said.
    pub copied: bool,
}

/// What a record is written from, once the fields it gives are written as the others are: `order` of
/// `Order { ..order, total: 3 }`.
#[must_use]
pub fn copied_from(fields: &[FieldValue]) -> Option<&Expr> {
    fields.iter().filter(|field| field.copied).find_map(|field| match &field.value.kind {
        ExprKind::Field { a, .. } => Some(&**a),
        _ => None,
    })
}

/// A number as a program writes it, whose kind is that of the place it is written in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Literal {
    /// Its digits, without what stands between them, in base ten.
    pub text: String,
    /// How it is written.
    pub form: Form,
}

/// How a number is written, which says the kinds it may be of and the one it is of where nothing else says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// `12`, of any kind, an `Int` by itself.
    Whole,
    /// `1.5`, a `Decimal` by itself, or a `Float`.
    Point,
    /// `1e9`, a `Float`.
    Exponent,
}

/// Whether what a field is read of is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Base {
    /// It is, or the field is an Option itself, which is none of a row that is not there.
    There,
    /// It may be missing, so what is read is an Option of the field: `orders[id].total`.
    Maybe,
    /// It may be missing, and the `expect` that reads the field fails when it is.
    Must,
}

/// The forms of an expression.
#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    /// A whole number; one a duration makes may pass 64 bits, which is said later.
    Int(i128),
    /// A number an `Int` does not hold, before the checker says its kind.
    Literal(Literal),
    /// A number of a kind other than `Int`, as the checker read a literal.
    Number(Value),
    /// A text without holes.
    Text(String),
    /// A text with holes, `"only {left} left"`.
    Interp(Vec<Part>),
    /// A pattern given to a method of a text, `r"\d+"`, as written between its quotes.
    Pattern(String),
    /// `true` or `false`.
    Bool(bool),
    /// An amount, `5 eur`.
    Money {
        /// The amount in the smallest unit.
        cents: i64,
        /// The currency, in capitals.
        cur: String,
    },
    /// A name.
    Name(String),
    /// `not a`, `-a`, or `~a`.
    Unop {
        /// Which.
        op: Unop,
        /// What it is of.
        a: Box<Expr>,
    },
    /// `a + b` and the other operators.
    Binop {
        /// The operator as it is written.
        op: String,
        /// Its left.
        a: Box<Expr>,
        /// Its right.
        b: Box<Expr>,
    },
    /// A call, `place(3) as anna in acme`.
    Call {
        /// What is called.
        name: String,
        /// Its arguments.
        args: Vec<Expr>,
        /// Who calls, in a test.
        as_: Option<As>,
        /// The organisation it runs in.
        in_: Option<Box<Expr>>,
    },
    /// A field read, `a.name`. `rec`, `blank`, and `base` are the checker's.
    Field {
        /// What it is read of.
        a: Box<Expr>,
        /// The field.
        name: String,
        /// Where the field's name is.
        at: Option<Span>,
        /// The record whose field this is.
        rec: Option<String>,
        /// What a person's field reads as once forgotten.
        blank: Option<Box<Expr>>,
        /// Whether what it is read of is there.
        base: Base,
    },
    /// `a[i]`.
    Index {
        /// What is indexed.
        a: Box<Expr>,
        /// The index.
        i: Box<Expr>,
    },
    /// `preview place(3)`.
    Preview {
        /// The effect.
        name: String,
        /// Its arguments.
        args: Vec<Expr>,
    },
    /// A method, `db.query[Product](...)`, `helper.ask(prompt) for support`.
    Method {
        /// What it is called on.
        recv: Box<Expr>,
        /// The method.
        name: String,
        /// Its arguments.
        args: Vec<Expr>,
        /// The kind its answer is read as.
        kind: Option<Box<SType>>,
        /// How JSON is read as that kind, as the checker finds, where JSON is what is read.
        reads: Option<Arc<Reads>>,
        /// Who calls, in a test.
        as_: Option<As>,
        /// The organisation it runs in.
        in_: Option<Box<Expr>>,
        /// What it sends a person's data for.
        purpose: Option<Box<CallPurpose>>,
        /// Whether it is asked of a text, as the checker finds: `take` and `skip` are of a text too, and go over no values
        /// then.
        of_text: bool,
    },
    /// `[a, b]`.
    List(Vec<Expr>),
    /// `(a, b)`.
    Tuple(Vec<Expr>),
    /// `["tea": 250]`, a map of each key and its value, and `[:]`, one of none.
    Entries(Vec<(Expr, Expr)>),
    /// `none`.
    None,
    /// `some(a)`.
    Some(Box<Expr>),
    /// `ok(a)`, what a `Result` holds when what it is of was done.
    Ok(Box<Expr>),
    /// `err(a)`, what a `Result` holds when it was not.
    Err(Box<Expr>),
    /// `Circle(2.0)`, a tag of an enum with what it holds; made by the linker of a call of its name.
    Tag {
        /// The tag.
        name: String,
        /// What it holds, in order.
        args: Vec<Expr>,
    },
    /// `a?`: what an Option or a Result holds, or the end of the pure or the effect, which gives what is missing.
    Try(Box<Expr>),
    /// `match a { ... }`.
    Match(Box<Match>),
    /// Where a `match` goes when no case holds, which the checker refuses but for a forgotten value: it is forgotten.
    Unmatched,
    /// `a is some(found)`.
    Is {
        /// What is asked of.
        a: Box<Expr>,
        /// What it is asked to be.
        pattern: Pattern,
    },
    /// `if cond { a } else { b }`.
    If {
        /// The condition.
        cond: Box<Expr>,
        /// When it holds.
        then: Box<Expr>,
        /// When it does not.
        els: Box<Expr>,
    },
    /// `declassify(a)`.
    Declassify {
        /// The total it publishes.
        expr: Box<Expr>,
        /// How many rows it counts at least, when the program says: `declassify(total, 10)`.
        rows: Option<i64>,
    },
    /// `pending name`, or `pending name(id)`.
    Pending {
        /// The effect.
        name: String,
        /// What a call was given first, for one of those alone.
        args: Vec<Expr>,
    },
    /// `refusal name`, or `refusal name(id)`.
    Refusal {
        /// The effect.
        name: String,
        /// What a call was given first, for one of those alone.
        args: Vec<Expr>,
        /// Whether it is the `err` that the effect gives, and no text, as the checker finds.
        err: bool,
    },
    /// `history.of(bank.post("/charges", _))`, in a test: how many times a model or a service was asked so.
    Asked(Box<Request>),
    /// The rows of a flow of the arguments, `named(search)` in a view, made by the checker.
    Rows {
        /// The flow.
        flow: String,
        /// The arguments.
        args: Vec<Expr>,
        /// The name the window holds them by, or that its names for them start with (`check::draws`).
        held: String,
        /// The arguments, by their place, that read a row the expression is drawn inside.
        by: Vec<usize>,
    },
    /// `t.key(args)` in a view, made by the checker.
    Phrase {
        /// The texts it is of.
        set: String,
        /// The key.
        key: String,
        /// What fills its holes.
        args: Vec<Expr>,
    },
    /// `offline`, made by the checker.
    Offline,
    /// `forgotten who`.
    Forgotten(Box<Expr>),
    /// `who in row.members as (Owner, Editor)`. `rows` and `by` are the checker's.
    Related {
        /// The person.
        who: Box<Expr>,
        /// The row.
        row: Box<Expr>,
        /// The relation.
        relation: String,
        /// The roles asked.
        roles: Option<Vec<String>>,
        /// The collection of the relation's rows.
        rows: Option<Box<Expr>>,
        /// The field of those rows that names the row.
        by: Option<String>,
    },
    /// `Order { qty: 1 }`, and `Order { ..order, qty: 1 }`.
    Record {
        /// The record.
        name: String,
        /// Its fields.
        fields: Vec<FieldValue>,
        /// What `..order` names, until the fields it gives are known and are written here as the others (`copies.rs`).
        from: Option<Box<Expr>>,
    },
    /// `a eur`, three letters after a value.
    Currency {
        /// The value.
        a: Box<Expr>,
        /// The currency, in capitals.
        cur: String,
    },
    /// Lines between braces that give a value: the body of a pure or of a function, or a branch. One of a single value is
    /// that value itself, so a block always holds more.
    Block(Vec<Stmt>),
    /// `|a, b| a + b`, a function.
    Lambda(Box<Lambda>),
    /// `f(a)` of a local `f` that holds a function; made by the checker of a call of its name.
    Apply {
        /// The function.
        of: Box<Expr>,
        /// What it is given.
        args: Vec<Expr>,
    },
    /// `a..b`, the whole numbers from `a` to the one before `b`.
    Range {
        /// The first.
        from: Box<Expr>,
        /// The one after the last.
        to: Box<Expr>,
    },
}

/// A function written where it is used, `|qty: Int| qty * 2`.
#[derive(Clone, Debug, PartialEq)]
pub struct Lambda {
    /// What it is given, one or more.
    pub params: Vec<LambdaParam>,
    /// What it gives.
    pub body: Expr,
}

/// What a function is given: its name, and its kind when the function says it.
#[derive(Clone, Debug, PartialEq)]
pub struct LambdaParam {
    /// Its name.
    pub name: String,
    /// The shape the program wrote for it, `(id, total)`, when it names what it holds and not it.
    pub shape: Option<Box<Shape>>,
    /// Its kind.
    pub ty: Option<SType>,
    /// Where.
    pub span: Span,
}

/// `not`, `-`, or `~`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unop {
    /// `not`.
    Not,
    /// `-`.
    Neg,
    /// `~`, every bit turned.
    Bits,
}

/// What `is` asks.
#[derive(Clone, Debug, PartialEq)]
pub enum Pattern {
    /// `is none`.
    None,
    /// `is some`, or `is some(name)`.
    Some(String),
    /// `is ok`, or `is ok(name)`.
    Ok(String),
    /// `is err`, or `is err(name)`.
    Err(String),
    /// `is Paid`, and `is Rect(width, height)`, with a name for each value the tag holds, empty for one that is given
    /// none; of a tag that holds values and is asked by its name alone, no names.
    Tag(String, Vec<String>),
    /// A name of a case that takes whatever is there: the parser makes it of `some((id, total))`, and it always holds.
    Held(String),
    /// A shape that no one question asks, `is (Paid, some(total))`: the first of the conditions the parser writes it as.
    /// It always holds, and the ones joined to it by `and` ask what the shape does.
    Shape(Box<Asks>),
}

/// What an `is` asks of a shape by more than one condition.
#[derive(Clone, Debug, PartialEq)]
pub struct Asks {
    /// The name the conditions read the value by, worked out once; none when it is a name, which they read itself.
    pub held: Option<String>,
    /// The shape, as the program writes it, for the checker to hold the value to.
    pub shape: Shape,
    /// How many conditions after this one ask it.
    pub conditions: usize,
}

impl Pattern {
    /// The names it gives to what it finds, in order.
    pub fn named(&self) -> impl Iterator<Item = &String> {
        let names = match self {
            Pattern::Some(name) | Pattern::Ok(name) | Pattern::Err(name) | Pattern::Held(name) => {
                std::slice::from_ref(name)
            }
            Pattern::Tag(_, names) => names,
            Pattern::Shape(asks) => asks.held.as_slice(),
            Pattern::None => &[],
        };
        names.iter().filter(|name| !name.is_empty())
    }

    /// The names it gives to what it finds, to change.
    pub fn named_mut(&mut self) -> impl Iterator<Item = &mut String> {
        let names = match self {
            Pattern::Some(name) | Pattern::Ok(name) | Pattern::Err(name) | Pattern::Held(name) => {
                std::slice::from_mut(name)
            }
            Pattern::Tag(_, names) => names,
            Pattern::Shape(asks) => asks.held.as_mut_slice(),
            Pattern::None => &mut [],
        };
        names.iter_mut().filter(|name| !name.is_empty())
    }
}

/// `match of { case -> value ... }` as an expression. The parser writes its cases as the `if`s they are, so each rule of
/// a condition and of the names it gives holds of a case with no rule of its own: `some(n) if n > 3 -> n` is
/// `if of is some(n) and n > 3 { n } else ...`, and the last `else` is `Unmatched`.
#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    /// What it matches.
    pub of: Expr,
    /// The name `body` reads `of` by, worked out once; none when `of` is a name, which `body` reads itself.
    pub held: Option<String>,
    /// The cases as the program writes them, for the checker to find one that is missing.
    pub cases: Vec<Case>,
    /// The cases as `if`s.
    pub body: Expr,
}

/// A case of a `match`: what it takes, and whether an `if` after it may not take it.
#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    /// What it takes.
    pub shape: Shape,
    /// Whether it says `if`.
    pub guarded: bool,
}

/// A shape, what a case, an `is`, or a name takes, and where it is written.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    /// Where it is.
    pub span: Span,
    /// What it takes.
    pub kind: ShapeKind,
}

/// The kinds of a shape.
#[derive(Clone, Debug, PartialEq)]
pub enum ShapeKind {
    /// `_`, anything.
    Any,
    /// A name, which takes anything and names it.
    Name(String),
    /// `none`.
    None,
    /// `some(a)`.
    Some(Box<Shape>),
    /// `ok(a)`.
    Ok(Box<Shape>),
    /// `err(a)`.
    Err(Box<Shape>),
    /// `Paid`, and `Rect(width, height)`, with the shape of each value it holds.
    Tag(String, Vec<Shape>),
    /// `3`, `"tea"`, `true`, `250 eur`: a value written.
    Value(Expr),
    /// `(a, b)`.
    Tuple(Vec<Shape>),
    /// `Order { state: Paid, total }`, with the fields it says.
    Record(String, Vec<(String, Shape)>),
    /// `Paid | Shipped`.
    Either(Vec<Shape>),
}

/// A name that a shape gives, `total` of `(id, Order { total })`, with where it is and the steps to it from the whole.
#[derive(Clone, Debug, PartialEq)]
pub struct PartName {
    /// Where.
    pub at: Span,
    /// The place of a tuple or the field of a record, for each shape it is inside: `1`, and `total`.
    pub steps: Vec<String>,
    /// The name.
    pub name: String,
}

impl Shape {
    /// The names it gives to what is always there, a part of a tuple or of a record, in the order they are written.
    #[must_use]
    pub fn names(&self) -> Vec<PartName> {
        let inside = |step: String, part: &Shape| {
            part.names().into_iter().map(move |mut one| {
                one.steps.insert(0, step.clone());
                one
            })
        };
        match &self.kind {
            ShapeKind::Name(name) => vec![PartName { at: self.span.clone(), steps: Vec::new(), name: name.clone() }],
            ShapeKind::Tuple(all) => {
                all.iter().enumerate().flat_map(|(place, part)| inside(place.to_string(), part)).collect()
            }
            ShapeKind::Record(_, fields) => {
                fields.iter().flat_map(|(field, part)| inside(field.clone(), part)).collect()
            }
            _ => Vec::new(),
        }
    }

    /// The shapes it holds, in the order they are written.
    #[must_use]
    pub fn parts(&self) -> Vec<&Shape> {
        match &self.kind {
            ShapeKind::Some(of) | ShapeKind::Ok(of) | ShapeKind::Err(of) => vec![of],
            ShapeKind::Tag(_, all) | ShapeKind::Tuple(all) | ShapeKind::Either(all) => all.iter().collect(),
            ShapeKind::Record(_, fields) => fields.iter().map(|(_, shape)| shape).collect(),
            _ => Vec::new(),
        }
    }

    /// The shapes it holds, to change.
    pub fn parts_mut(&mut self) -> Vec<&mut Shape> {
        match &mut self.kind {
            ShapeKind::Some(of) | ShapeKind::Ok(of) | ShapeKind::Err(of) => vec![of],
            ShapeKind::Tag(_, all) | ShapeKind::Tuple(all) | ShapeKind::Either(all) => all.iter_mut().collect(),
            ShapeKind::Record(_, fields) => fields.iter_mut().map(|(_, shape)| shape).collect(),
            _ => Vec::new(),
        }
    }

    /// The shapes a `|` parts, or the one it is.
    #[must_use]
    pub fn each(&self) -> Vec<&Shape> {
        match &self.kind {
            ShapeKind::Either(all) => all.iter().collect(),
            _ => vec![self],
        }
    }

    /// Whether it asks nothing of a value: it takes any, and names no part of it.
    #[must_use]
    pub fn asks_nothing(&self) -> bool {
        match &self.kind {
            ShapeKind::Any => true,
            ShapeKind::Tuple(_) | ShapeKind::Record(..) => self.parts().into_iter().all(Shape::asks_nothing),
            ShapeKind::Either(all) => all.iter().any(Shape::asks_nothing),
            _ => false,
        }
    }

    /// The first part of it that a value of its kind may not be; none of a shape that holds of every one, as `(a, _)`
    /// and `Order { id, total }` do.
    #[must_use]
    pub fn asks(&self) -> Option<&Shape> {
        match &self.kind {
            ShapeKind::Any | ShapeKind::Name(_) => None,
            ShapeKind::Tuple(_) | ShapeKind::Record(..) => self.parts().into_iter().find_map(Shape::asks),
            ShapeKind::Either(all) if all.iter().any(|one| one.asks().is_none()) => None,
            _ => Some(self),
        }
    }
}

/// What is written where a name goes and none is wanted, `|_, price| price`.
pub const NO_NAME: &str = "_";

/// The name of the kind of a tuple, which a program writes as the kinds it holds between parentheses.
pub const TUPLE: &str = "()";

/// The name of the kind of a function, which a program writes `pure(Int) -> Bool`: it holds the kind of each value the
/// function is given, and then the kind of what it gives.
pub const FUNCTION: &str = "pure";

/// The kind that has an interface, as the interface names it and an implementation of it may: `other: Self`.
pub const SELF: &str = "Self";

/// What the name of a kind starts with where it is one that the declaration around it takes, the `T` of
/// `record Page[T]`: the linker writes it there, so the name is told from a declaration's in every module.
pub const TAKEN: char = '\'';

/// A kind as it is written, `Option[Id]`, `Map[Text, Int]`; the name of a tuple's, `(Int, Text)`, is `TUPLE`, and of a
/// function's, `pure(Int) -> Bool`, `FUNCTION`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SType {
    /// Its name.
    pub name: String,
    /// The kinds it holds, in order.
    pub args: Vec<SType>,
    /// Where.
    pub span: Span,
}

impl SType {
    /// A kind by its name alone, of which nothing else is said.
    #[must_use]
    pub fn named(name: &str) -> SType {
        SType { name: name.to_string(), args: Vec::new(), span: Span::default() }
    }

    /// The name of the kind that the declaration around it takes, when it is one, `T`.
    #[must_use]
    pub fn taken(&self) -> Option<&str> {
        self.name.strip_prefix(TAKEN)
    }

    /// Whether it is said with a kind that the declaration around it takes, `List[T]`.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.find(&|part| part.taken().is_some()).is_some()
    }

    /// The first kind written in it, itself among them, that is as asked.
    #[must_use]
    pub fn find(&self, asked: &impl Fn(&SType) -> bool) -> Option<&SType> {
        if asked(self) { Some(self) } else { self.args.iter().find_map(|arg| arg.find(asked)) }
    }
}

/// A parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Param {
    /// Its name.
    pub name: String,
    /// Its kind.
    pub ty: SType,
    /// Where.
    pub span: Span,
    /// Whose it is, for a person's.
    pub personal: Option<String>,
    /// Whether it is a secret the server gives.
    pub secret: bool,
}

/// A step of a path.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// `.name`; `rec` is the checker's.
    Field {
        /// The field.
        name: String,
        /// Where.
        at: Option<Span>,
        /// The record whose field it is.
        rec: Option<String>,
    },
    /// `[i]`.
    Index(Expr),
}

/// What a write changes, `notes[id].text`.
#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    /// The name it starts from.
    pub root: String,
    /// The steps from it.
    pub steps: Vec<Step>,
    /// Where.
    pub span: Span,
}

/// A replica an effect reads, `reads catalog[product]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    /// The replica.
    pub name: String,
    /// The row.
    pub key: Option<Expr>,
    /// Where.
    pub span: Span,
}

/// A call with its arguments, `done(k)`.
#[derive(Clone, Debug, PartialEq)]
pub struct CallRef {
    /// What is called.
    pub name: String,
    /// Its arguments.
    pub args: Vec<Expr>,
}

/// A statement.
#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    /// Where.
    pub span: Span,
    /// What it is.
    pub kind: StmtKind,
}

impl Stmt {
    /// The kind that a line which makes a name says after it.
    pub fn said_kind_mut(&mut self) -> Option<&mut SType> {
        match &mut self.kind {
            StmtKind::Let { ty, .. }
            | StmtKind::Var { ty, .. }
            | StmtKind::Local { ty, .. }
            | StmtKind::Presence { ty, .. }
            | StmtKind::Own { ty, .. }
            | StmtKind::Derived { ty, .. } => ty.as_mut(),
            _ => None,
        }
    }
}

/// The forms of a statement.
#[derive(Clone, Debug, PartialEq)]
pub enum StmtKind {
    /// `allow expr`.
    Allow(Expr),
    /// `let name = expr`.
    Let {
        /// The name.
        name: String,
        /// The shape the program wrote for it, `(id, total)`, when it names what it holds and not it.
        shape: Option<Box<Shape>>,
        /// Its kind, when the line says it.
        ty: Option<SType>,
        /// The value.
        expr: Expr,
    },
    /// `if cond { } else { }`.
    If {
        /// The condition.
        cond: Expr,
        /// When it holds.
        then: Vec<Stmt>,
        /// When it does not.
        els: Vec<Stmt>,
    },
    /// The cases of a `match` of an effect or a test, before the `if`s the parser writes them as: for the checker to
    /// find one that is missing.
    Cases {
        /// What it matches, or the name it is held by.
        of: Expr,
        /// The cases.
        cases: Vec<Case>,
        /// Whether it is written `let some(order) = found else { ... }`: its first case holds the lines after it, and
        /// the other the lines of the `else`.
        goes_on: bool,
    },
    /// Where a `match` of an effect goes when no case holds, as `ExprKind::Unmatched`: nothing is done.
    Unmatched,
    /// `for item in list limit 20 { }`.
    For {
        /// The name of each.
        item: String,
        /// The shape the program wrote for it, `(id, total)`, when it names what it holds and not it.
        shape: Option<Box<Shape>>,
        /// The list.
        list: Expr,
        /// At most how many.
        limit: i64,
        /// What is done with each.
        body: Vec<Stmt>,
    },
    /// `var name: Kind = expr`, a local that a line may change, in a block that gives a value.
    Var {
        /// The name.
        name: String,
        /// Its kind, when the line says it.
        ty: Option<SType>,
        /// The start value.
        expr: Expr,
    },
    /// `for item in list { }`, in a block that gives a value or in a test.
    Each {
        /// The name of each.
        item: String,
        /// The shape the program wrote for it, `(id, total)`, when it names what it holds and not it.
        shape: Option<Box<Shape>>,
        /// The list.
        list: Expr,
        /// What is done with each.
        body: Vec<Stmt>,
    },
    /// `while cond { }`, in a block that gives a value.
    While {
        /// The condition.
        cond: Expr,
        /// What is done while it holds.
        body: Vec<Stmt>,
    },
    /// `return expr`, which ends the pure, the function, or the effect it is in; an effect that gives nothing back may
    /// end with a `return` alone.
    Return(Option<Expr>),
    /// `break`, which ends the loop it is in.
    Break,
    /// `continue`, which goes on to the next turn of the loop it is in.
    Continue,
    /// `name = expr`.
    Assign {
        /// The name.
        name: String,
        /// The value.
        expr: Expr,
    },
    /// `path <- expr`.
    Write {
        /// What is written.
        path: Path,
        /// The value.
        expr: Expr,
    },
    /// A call on a line of its own.
    Call {
        /// What is called.
        name: String,
        /// Its arguments.
        args: Vec<Expr>,
        /// Who calls, in a test.
        as_: Option<As>,
        /// The organisation it runs in.
        in_: Option<Expr>,
    },
    /// `session anna`.
    Session(String),
    /// `close session anna`.
    Close(String),
    /// `database shop "create ..."` or `database shop from "shop.sql"`.
    Database {
        /// The connection.
        name: String,
        /// Its statements.
        sql: Option<String>,
        /// The file of them.
        file: Option<String>,
    },
    /// `bank.post("/charge", _) -> "paid"`: what a model or a service answers the test, from this line on.
    Answers(Box<Answers>),
    /// `expect expr`.
    Expect(Expr),
    /// `expect reject "text"`, `expect failure name`, `expect done or reject "text"`: how the calls before it ended.
    ExpectEnd(Vec<End>),
    /// `local name = expr`.
    Local {
        /// The name.
        name: String,
        /// Its kind, when the line says it.
        ty: Option<SType>,
        /// The start value.
        expr: Expr,
    },
    /// `presence name = expr across`.
    Presence {
        /// The name.
        name: String,
        /// Its kind, when the line says it.
        ty: Option<SType>,
        /// The start value.
        expr: Expr,
        /// Shared whatever the arguments of the screen.
        across: bool,
    },
    /// `own name = expr`.
    Own {
        /// The name.
        name: String,
        /// Its kind, when the line says it.
        ty: Option<SType>,
        /// The start value.
        expr: Expr,
    },
    /// `derived name = expr`.
    Derived {
        /// The name.
        name: String,
        /// Its kind, when the line says it.
        ty: Option<SType>,
        /// What it works out.
        expr: Expr,
    },
    /// `tell focus "name"`, `tell go Screen(args) in org`.
    Tell {
        /// The gesture.
        op: String,
        /// What it is given as a text, or the screen of `go`.
        arg: String,
        /// Its arguments.
        args: Vec<Expr>,
        /// The organisation of `go`.
        in_: Option<Expr>,
    },
    /// `reject "text"`.
    Reject(Expr),
    /// `forget who`.
    Forget(Expr),
    /// `after 0.ms name(args) in org key k then done(k) else failed(k)`.
    After(Box<After>),
    /// `stop name(args)`.
    Stop {
        /// What is stopped.
        name: String,
        /// Its arguments.
        args: Vec<Expr>,
    },
    /// `drop path`.
    Drop(Path),
    /// `at 5.min { }`, `at (visit.start - 1.hour) { }`: what a test does once the clock moved.
    At {
        /// When.
        wait: Wait,
        /// What happens then.
        body: Vec<Stmt>,
    },
    /// `at once { buy(go) as anna  buy(go) as bruno }`: calls of a test, made at the same moment.
    AtOnce {
        /// The calls, each of a window, or a message of a gate.
        body: Vec<Stmt>,
    },
    /// `measure { sorted(cards) }`: the lines of a bench whose time is taken.
    Measure {
        /// The lines.
        body: Vec<Stmt>,
    },
    /// `gate name key "k" { }`.
    GateCall {
        /// The gate.
        name: String,
        /// The key.
        key: String,
        /// What it does.
        body: Vec<Stmt>,
    },
    /// A value, the result of an effect.
    Result(Expr),
    /// `queue name full { }`.
    QueueFull {
        /// The queue.
        name: String,
        /// What it does.
        body: Vec<Stmt>,
    },
}

/// When a message is due, or what a test moves its clock to.
#[derive(Clone, Debug, PartialEq)]
pub enum Wait {
    /// A length of time that is written, `15.min`, in milliseconds.
    Ms(f64),
    /// What an expression gives, `(booking.start - 1.day)`: a length of time from now, or the time itself.
    Worked(Expr),
}

/// Who makes a call of a test.
#[derive(Clone, Debug, PartialEq)]
pub enum As {
    /// The window of a name, `buy(go) as anna`.
    Window(String),
    /// The person whose `Id` a name of the test holds, `for all (who: Id) { buy(go) as who }`.
    Person(Box<Expr>),
}

impl As {
    /// What says the person, when that is a name of the test.
    #[must_use]
    pub fn person(&self) -> Option<&Expr> {
        if let As::Person(who) = self { Some(who) } else { None }
    }

    /// What says the person, to change in place.
    pub fn person_mut(&mut self) -> Option<&mut Expr> {
        if let As::Person(who) = self { Some(who) } else { None }
    }
}

/// How a call of a test ended, as a line after it says.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// `done`: it was done.
    Done,
    /// `failure name`: it failed so.
    Failure(String),
    /// `reject "only {_} left"`: it was refused with these texts, one after another, and any other between two of them.
    Reject(Vec<Expr>),
}

impl End {
    /// The texts of a refusal.
    #[must_use]
    pub fn texts(&self) -> &[Expr] {
        if let End::Reject(texts) = self { texts } else { &[] }
    }

    /// The texts of a refusal, to change in place.
    pub fn texts_mut(&mut self) -> &mut [Expr] {
        if let End::Reject(texts) = self { texts } else { &mut [] }
    }
}

/// What a model or a service answers a test when it is asked what is said.
#[derive(Clone, Debug, PartialEq)]
pub struct Answers {
    /// What it is asked.
    pub asked: Request,
    /// What it answers.
    pub reply: Reply,
}

/// What a model or a service is asked, as a test says it: `bank.post("/charges", _)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// The secret that names it.
    pub system: String,
    /// `ask`, `get`, or `post`.
    pub method: String,
    /// What it is asked with; none for `_`, whatever it is.
    pub args: Vec<Option<Expr>>,
}

/// The answer of a model or a service, as a test says it.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    /// A text, or a value sent as JSON.
    Value(Expr),
    /// `status 402`: a status it fails with.
    Status(i64),
    /// `nothing`: it is not reached.
    Nothing,
}

/// A message an effect sends after it commits, `after 0.ms name(args) in org key k then done(k) else failed(k)`.
#[derive(Clone, Debug, PartialEq)]
pub struct After {
    /// When.
    pub wait: Wait,
    /// What is called.
    pub name: String,
    /// Its arguments.
    pub args: Vec<Expr>,
    /// The organisation it runs in.
    pub in_: Option<Expr>,
    /// Its key.
    pub key: Option<Expr>,
    /// The connection of a write to a database.
    pub exec: Option<String>,
    /// What records it was done.
    pub then: Option<CallRef>,
    /// What runs if it is refused.
    pub compensate: Option<Else>,
}

/// What a message says of its refusal.
#[derive(Clone, Debug, PartialEq)]
pub enum Else {
    /// `else nothing`: it is done.
    Nothing,
    /// `else failed(k)`: this effect runs.
    Call(CallRef),
}

impl After {
    /// The effect that runs if it is refused.
    #[must_use]
    pub fn undo(&self) -> Option<&CallRef> {
        match &self.compensate {
            Some(Else::Call(call)) => Some(call),
            Some(Else::Nothing) | None => None,
        }
    }

    /// What runs after it, its `then` and its `else`.
    pub fn follows(&self) -> impl Iterator<Item = &CallRef> {
        self.then.iter().chain(self.undo())
    }

    /// As `follows`, to change them.
    pub fn follows_mut(&mut self) -> impl Iterator<Item = &mut CallRef> {
        self.then.iter_mut().chain(self.compensate.as_mut().and_then(Else::call_mut))
    }
}

impl Else {
    /// The effect it runs, to change it.
    pub fn call_mut(&mut self) -> Option<&mut CallRef> {
        match self {
            Else::Call(call) => Some(call),
            Else::Nothing => None,
        }
    }
}

/// A name the log knew for a declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WasName {
    /// The name.
    pub name: String,
    /// Where.
    pub span: Span,
    /// One the compiler adds itself.
    pub implied: bool,
}

/// A field of a record.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// Its name.
    pub name: String,
    /// Its kind.
    pub ty: SType,
    /// Whose it is.
    pub personal: Option<String>,
    /// What it is kept for.
    pub purposes: Option<Vec<String>>,
    /// How long, in milliseconds.
    pub keep: Option<f64>,
    /// A field the compiler adds.
    pub implicit: bool,
    /// Where.
    pub span: Option<Span>,
}

/// A field of a view read from a row of a replica.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lookup {
    /// The field.
    pub name: String,
    /// The replica.
    pub replica: String,
    /// The field of the view's row that names the replica's.
    pub key: String,
    /// The replica's field.
    pub field: String,
    /// Where.
    pub span: Span,
}

/// A field of a view that reaches only the window of a person the row names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owned {
    /// The field.
    pub name: String,
    /// The field that names the person, or the row.
    pub to: String,
    /// The relation of that row.
    pub relation: Option<String>,
    /// Where.
    pub span: Span,
}

/// A name brought by an import or a `use`, and what it is called here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alias {
    /// The name.
    pub name: String,
    /// What it is called here.
    pub as_: String,
}

/// A time of day of `every`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Daily {
    /// The minute after midnight.
    pub minute: u32,
    /// The time zone.
    pub zone: String,
    /// Where.
    pub span: Span,
}

/// A call a gate takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateCall {
    /// The effect.
    pub name: String,
    /// Its parameters.
    pub params: Vec<Param>,
}

/// An event of a widget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WidgetEvent {
    /// Its name.
    pub name: String,
    /// What the widget gives with it.
    pub params: Vec<Param>,
    /// Where.
    pub span: Span,
}

/// A name and its place, where a declaration only names something: `retired`, `locks`, the fields a view shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// The name.
    pub name: String,
    /// Where.
    pub span: Span,
}

/// Whether a name is one of those said.
#[must_use]
pub fn is_named(all: &[Named], name: &str) -> bool {
    all.iter().any(|one| one.name == name)
}

/// Where an effect runs among the organisations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// `outside tenant`.
    Outside,
    /// `across tenants`.
    Across,
}

/// A source of a secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// `env("NAME")`.
    Env,
    /// `connect("memory://...")`.
    Connect,
    /// `postgres(env(...))`.
    Postgres,
    /// `mysql(env(...))`.
    Mysql,
    /// `sqlite("file.db")` or `sqlite(env(...))`.
    Sqlite,
    /// `model(...)`.
    Model,
    /// `http(...)`.
    Http,
}

impl Source {
    /// Its name, as the program writes it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Source::Env => "env",
            Source::Connect => "connect",
            Source::Postgres => "postgres",
            Source::Mysql => "mysql",
            Source::Sqlite => "sqlite",
            Source::Model => "model",
            Source::Http => "http",
        }
    }
}

/// An item, as it is written, and whether the file exports it.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Where; an item is placed at its name.
    pub span: Span,
    /// What it is.
    pub kind: ItemKind,
    /// Whether it is exported.
    pub exported: bool,
    /// The lines it is written on.
    pub lines: Lines,
}

/// The lines of a file that a declaration is written on, from 1, none of the comments above it: a view's are all those of
/// its file, and one that no file writes has none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    /// The first, 0 when it has none.
    pub first: u32,
    /// The last.
    pub last: u32,
}

/// The texts of a view's languages, as the reading of a program's files finds them: the name of the set, the files
/// joined by `+`; the holes of each key, in the order of the first language's file; and each language's texts, as their
/// parts, each in the order its file gives them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextsRead {
    /// The name of the set.
    pub set: String,
    /// The holes of each key.
    pub holes: Vec<(String, Vec<String>)>,
    /// Each language's texts.
    pub table: TextTable,
}

/// Each language's texts, by key, in the order their files give them.
pub type TextTable = Vec<(String, Vec<(String, TextForms)>)>;

/// A text of a language: one, or one for each form a number is counted in (`crate::plural`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextForms {
    /// The argument whose form chooses the text, by its place; none for a text of one form.
    pub by: Option<usize>,
    /// The text of each form, by its name; a text of one form is `other`.
    pub forms: Vec<(String, Vec<TextPart>)>,
}

impl TextsRead {
    /// The holes of a key.
    #[must_use]
    pub fn holes_of(&self, key: &str) -> Option<&Vec<String>> {
        self.holes.iter().find(|(one, _)| one == key).map(|(_, holes)| holes)
    }
}

/// A part of a text a view reads: text, or the place of an argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextPart {
    /// Text.
    Lit(String),
    /// The argument at this place.
    Arg(usize),
}

/// The forms of an item.
#[derive(Clone, Debug, PartialEq)]
pub enum ItemKind {
    /// `shared name: Type = init was old`, or a replica, `replica name of source = init`.
    Shared(Shared),
    /// `record Name { fields }`.
    Record(Record),
    /// `purpose name "text"`.
    Purpose(Purpose),
    /// `retired a, B`.
    Retired(Vec<Named>),
    /// `log keep 2.years`: how long the log keeps the events that hold nothing of a person's, in milliseconds.
    LogKeep(f64),
    /// `migrate Record 1 -> 2 { body }`.
    Migrate(Migrate),
    /// `view Name(Record) for p { allow ..., fields }`.
    View(View),
    /// `message Name(Record) for p { allow ..., fields }`.
    Message(Message),
    /// `pure name(params) -> Type for p { body }`.
    Pure(Pure),
    /// `interface Name { pures }`.
    Interface(Interface),
    /// `implement Interface for Kind { pures }`.
    Implement(Implement),
    /// A pure that asks something of a kind it takes, once the program holds a pure of its own for each kind it is used
    /// with (`check/versions.rs`): what the program wrote, which nothing calls.
    Versioned(Pure),
    /// `effect name(params) -> Type locks a reads b for p outside tenant was old { body }`.
    Effect(Effect),
    /// `tenant Company members Member`.
    Tenant {
        /// The organisation's record.
        record: String,
        /// Who belongs to one.
        members: String,
    },
    /// `relation members of Project in memberships by project across tenants`.
    Relation {
        /// Its name.
        name: String,
        /// The record it ties to.
        record: String,
        /// The collection of its rows.
        collection: String,
        /// The field of its rows that names the row.
        by: String,
        /// Whether it ties a person of another organisation.
        across: bool,
    },
    /// A screen of a view.
    Screen(Box<Screen>),
    /// `flow name(collection, params) as View limit 10 from end where cond sort field desc`.
    Flow(Flow),
    /// `enum Name { tags }`.
    Enum(Enum),
    /// `test "name" { body }`.
    Test(Test),
    /// A component of a view or an icon.
    Component(Component),
    /// A screen of nodes of a `.sky` file, read so that `check --fix` moves it to a view.
    OldScreen(Box<OldScreen>),
    /// A component of nodes of a `.sky` file.
    OldComponent {
        /// Its name.
        name: String,
        /// Its props.
        params: Vec<Param>,
        /// What it draws.
        ui: Vec<OldUi>,
    },
    /// `asset name = "path"`.
    Asset {
        /// Its name.
        name: String,
        /// Its file.
        path: String,
        /// Its address, the checker's.
        address: Option<String>,
    },
    /// `import widget Name from "path" { props, on events }`.
    Widget(Widget),
    /// `style "file.css"` or `font "file.woff2"`.
    Sheet {
        /// `style` or `font`.
        role: SheetRole,
        /// Its file.
        path: String,
        /// Its address, the checker's.
        address: Option<String>,
    },
    /// `texts "i18n/it.json", ...`.
    Texts {
        /// The files.
        paths: Vec<String>,
        /// What the checker read of them.
        read: Option<TextsRead>,
    },
    /// `use shop { base as unit }`, `use shop as s`.
    Use {
        /// The package or its module.
        package: String,
        /// The names it brings.
        names: Option<Vec<Alias>>,
        /// What it is called.
        as_: Option<String>,
    },
    /// `import orders`, `import orders as o`, `import orders { a as b }`.
    Import {
        /// The module.
        module: String,
        /// What it is called.
        as_: Option<String>,
        /// The names it brings.
        names: Option<Vec<Alias>>,
        /// Whether a `use` of a package made it, which the reading of the program's files says.
        from_use: bool,
    },
    /// `every 1.day at "03:00" in "Europe/Rome" { name(args) }`.
    Every(Every),
    /// `secret name = source(...)`.
    Secret(Box<Secret>),
    /// `gate name secret s key k: Type was old { calls }`.
    Gate(Gate),
    /// `invariant expr`.
    Invariant(Invariant),
}

impl ItemKind {
    /// Whether it brings names of other files: an import of a module, or a use of a package.
    #[must_use]
    pub const fn brings(&self) -> bool {
        matches!(self, ItemKind::Import { .. } | ItemKind::Use { .. })
    }
}

/// `shared name: Type = init was old`, or a replica, `replica name of source = init`.
#[derive(Clone, Debug, PartialEq)]
pub struct Shared {
    /// Its name.
    pub name: String,
    /// Its kind.
    pub ty: Option<SType>,
    /// Its start.
    pub init: Expr,
    /// What it is a replica of.
    pub replica_of: Option<String>,
    /// The names the log knew.
    pub was: Option<Vec<WasName>>,
}

/// A kind that a record, an enum, or a pure takes, the `T` of `record Page[T]`: whatever kind it is given stands there,
/// or one that has what it asks for, `T: Shape`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindParam {
    /// Its name.
    pub name: String,
    /// The interfaces it asks for, `Shape + Ordered`.
    pub asks: Vec<Named>,
    /// Where it is.
    pub span: Span,
}

impl KindParam {
    /// One of which only its name is known.
    #[must_use]
    pub fn named(name: &str) -> KindParam {
        KindParam { name: name.to_string(), asks: Vec::new(), span: Span::default() }
    }
}

/// `interface Shape { pure area(self) -> Float }`: what a kind that has it can do.
#[derive(Clone, Debug, PartialEq)]
pub struct Interface {
    /// Its name.
    pub name: String,
    /// The pures it asks for.
    pub pures: Vec<Signature>,
}

/// A pure as an interface asks for it: what it is given, first a value of the kind itself, and what it gives.
#[derive(Clone, Debug, PartialEq)]
pub struct Signature {
    /// Its name.
    pub name: String,
    /// Its parameters.
    pub params: Vec<Param>,
    /// What it gives.
    pub ret: SType,
    /// Where it is.
    pub span: Span,
}

/// `implement Shape for Circle { pure area(self) -> Float { ... } }`: how one kind does what an interface asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Implement {
    /// The interface.
    pub interface: Named,
    /// The kind, with the kinds it takes as themselves, `Group[T]`.
    pub of: SType,
    /// The kinds it takes, `implement Shape for Group[T: Shape]`.
    pub kinds: Vec<KindParam>,
    /// The pures, each an item of its own.
    pub pures: Vec<Item>,
}

/// `record Name { fields }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    /// Its name.
    pub name: String,
    /// The kinds it takes, `record Page[T]`.
    pub kinds: Vec<KindParam>,
    /// The record whose rows its rows belong to, each with its domain, `record Line of Order`.
    pub of: Option<String>,
    /// Its fields.
    pub fields: Vec<Field>,
    /// The names the log knew.
    pub was: Option<Vec<WasName>>,
}

/// `view Name(Record) for p { allow ..., fields }`.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// Its name.
    pub name: String,
    /// The kind of its record, `Order` or `Page[Order]`.
    pub of: SType,
    /// Its fields.
    pub fields: Vec<Named>,
    /// Fields read from a replica.
    pub lookups: Vec<Lookup>,
    /// Fields that reach one person's window.
    pub owned: Vec<Owned>,
    /// Who may read it.
    pub allow: Option<Expr>,
    /// What it uses a person's data for.
    pub purposes: Option<Vec<String>>,
}

/// `message Name(Record) for p { allow ..., fields }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    /// Its name.
    pub name: String,
    /// The kind of its record, `Order` or `Page[Order]`.
    pub of: SType,
    /// Its fields.
    pub fields: Vec<Named>,
    /// Who may read it.
    pub allow: Option<Expr>,
    /// What it uses a person's data for.
    pub purposes: Option<Vec<String>>,
}

/// `pure name(params) -> Type for p { body }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Pure {
    /// Its name.
    pub name: String,
    /// The kinds it takes, `pure first[T](xs: List[T])`.
    pub kinds: Vec<KindParam>,
    /// Its parameters.
    pub params: Vec<Param>,
    /// What it gives.
    pub ret: SType,
    /// Its body.
    pub body: Expr,
    /// What it uses a person's data for.
    pub purposes: Option<Vec<String>>,
    /// The rows each `declassify` of its body says it counts, as an effect's are kept.
    pub declassify_rows: Vec<(Span, Bound)>,
}

/// `effect name(params) -> Type locks a reads b for p outside tenant was old { body }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Effect {
    /// Its name.
    pub name: String,
    /// Its parameters.
    pub params: Vec<Param>,
    /// What it gives.
    pub ret: Option<SType>,
    /// What it holds.
    pub locks: Vec<Named>,
    /// The domain it works in, a row and the rows of it, `locks orders[order]`: the collection of its roots and the
    /// parameter that names the row.
    pub domain: Option<DomainLock>,
    /// The replicas it reads.
    pub reads: Vec<Read>,
    /// Its body.
    pub body: Vec<Stmt>,
    /// The names the log knew.
    pub was: Option<Vec<WasName>>,
    /// What it uses a person's data for.
    pub purposes: Option<Vec<String>>,
    /// Where it runs among the organisations.
    pub place: Option<Place>,
    /// How many bytes its commit writes at most, when it says: `commits 256.kib`.
    pub commits: Option<Bound>,
    /// How long a call of it waits behind another, in milliseconds, when it says: `waits 5.s`.
    pub waits: Option<Bound>,
    /// How many steps a call of it takes at most, when it says: `steps 50_000_000`.
    pub steps: Option<Bound>,
    /// The rows each `declassify` of its body says it counts, by where the `declassify` is: `declassify(total, 10)`.
    pub declassify_rows: Vec<(Span, Bound)>,
}

impl Effect {
    /// How many bytes its commit writes at most, and keeps of what other systems answered it.
    #[must_use]
    pub fn commit_bytes(&self) -> i64 {
        self.commits.as_ref().map_or(crate::bounds::COMMIT_BYTES, |bound| bound.value)
    }

    /// How long a call of it waits behind another before it is refused as busy, in milliseconds.
    #[must_use]
    pub fn wait_ms(&self) -> i64 {
        self.waits.as_ref().map_or(crate::bounds::WAIT_MS, |bound| bound.value)
    }

    /// How many steps what a call of it computes takes at most.
    #[must_use]
    pub fn steps(&self) -> i64 {
        self.steps.as_ref().map_or(crate::bounds::STEPS, |bound| bound.value)
    }

    /// Where the number a `declassify` of its body says is, by where the `declassify` is.
    #[must_use]
    pub fn declassify_rows_at(&self, declassify: &Span) -> Option<&Bound> {
        self.declassify_rows.iter().find(|(at, _)| at == declassify).map(|(_, bound)| bound)
    }
}

/// A number a program writes as a bound, in the unit the language keeps it in, bytes or milliseconds, and where it is
/// written, so a mistake points at it and `check --fix` writes another there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bound {
    /// The number.
    pub value: i64,
    /// Where it is written.
    pub span: Span,
    /// How it is written, `256.kib`.
    pub written: String,
}

/// `flow name(collection, params) as View limit 10 from end where cond sort field desc`.
#[derive(Clone, Debug, PartialEq)]
pub struct Flow {
    /// Its name.
    pub name: String,
    /// Its collection.
    pub collection: String,
    /// Its parameters.
    pub params: Vec<Param>,
    /// The view it sends.
    pub view: String,
    /// At most how many rows a window holds, when it says.
    pub limit: Option<Bound>,
    /// The last rows.
    pub from_end: bool,
    /// The rows it keeps.
    pub where_: Option<Expr>,
    /// The field it orders by.
    pub sort: Option<Named>,
    /// From the largest.
    pub desc: bool,
}

impl Flow {
    /// How many rows a window holds of it at most.
    #[must_use]
    pub fn rows(&self) -> i64 {
        self.limit.as_ref().map_or(crate::bounds::FLOW_ROWS, |bound| bound.value)
    }
}

/// `enum Name { tags }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Enum {
    /// Its name.
    pub name: String,
    /// The kinds it takes, `enum Tree[T]`.
    pub kinds: Vec<KindParam>,
    /// Its tags.
    pub tags: Vec<Tag>,
    /// The names the log knew.
    pub was: Option<Vec<WasName>>,
}

/// A tag of an enum, `Paid`, or one that holds values, `Rect(Float, Float)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    /// Its name.
    pub name: String,
    /// The kind of each value it holds, in order.
    pub holds: Vec<SType>,
    /// Where it is.
    pub span: Span,
}

impl Enum {
    /// The names of its tags, in order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.tags.iter().map(|tag| tag.name.as_str())
    }

    /// A tag by its name.
    #[must_use]
    pub fn tag(&self, name: &str) -> Option<&Tag> {
        self.tags.iter().find(|tag| tag.name == name)
    }

    /// A tag by its own name, without the module it is of, as another system, a column, and an address name one.
    #[must_use]
    pub fn own_tag(&self, name: &str) -> Option<&Tag> {
        self.tags.iter().find(|tag| crate::text::own_name(&tag.name) == name)
    }

    /// Whether each of its tags is a name and holds nothing, so that a value of it is a word.
    #[must_use]
    pub fn plain(&self) -> bool {
        self.tags.iter().all(|tag| tag.holds.is_empty())
    }
}

/// A component of a view or an icon.
#[derive(Clone, Debug, PartialEq)]
pub struct Component {
    /// Its name.
    pub name: String,
    /// Its props.
    pub params: Vec<Param>,
    /// Its own values.
    pub own: Vec<Stmt>,
    /// What it draws.
    pub ui: Vec<Ui>,
}

impl Component {
    /// Whether it takes a prop of this name, as its file writes it.
    #[must_use]
    pub fn takes(&self, name: &str) -> bool {
        self.params.iter().any(|param| written_name(&param.name) == name)
    }
}

/// `import widget Name from "path" { props, on events }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    /// Its name.
    pub name: String,
    /// Its file.
    pub path: String,
    /// Its props.
    pub props: Vec<Param>,
    /// Its events.
    pub events: Vec<WidgetEvent>,
    /// Its address, the checker's.
    pub address: Option<String>,
}

/// `purpose name "text"`.
#[derive(Clone, Debug, PartialEq)]
pub struct Purpose {
    /// Its name.
    pub name: String,
    /// What it is.
    pub text: String,
}

/// `migrate Record 1 -> 2 { body }`, and `migrate Record 1 -> 2 { field: value }`, which says only what changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Migrate {
    /// The record.
    pub record: String,
    /// From this version.
    pub from: i64,
    /// To this one.
    pub to: i64,
    /// The fields of the row as it was that the first step reads, each with its kind, `(price: Int)`: the program no
    /// longer declares the record they were of.
    pub reads: Option<Vec<Param>>,
    /// The row it makes: of a step that says only what changed, a record of what it says, until the linker writes the
    /// rest.
    pub body: Expr,
    /// Whether it says only what changed, and the other fields are as they were.
    pub rest: bool,
}

/// `every 1.day at "03:00" in "Europe/Rome" { name(args) }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Every {
    /// How often, in milliseconds.
    pub ms: f64,
    /// What is called.
    pub name: String,
    /// Its arguments.
    pub args: Vec<Expr>,
    /// The time of day.
    pub daily: Option<Daily>,
}

/// `gate name secret s key k: Type was old { calls }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Gate {
    /// Its name.
    pub name: String,
    /// Its secret.
    pub secret: String,
    /// The field of the key.
    pub key: String,
    /// How long a key it took is kept, so that the message sent again is not run again, in milliseconds: `keep 90.days`.
    pub keep: Option<f64>,
    /// The calls it takes.
    pub calls: Vec<GateCall>,
    /// The names the log knew.
    pub was: Option<Vec<WasName>>,
}

impl Gate {
    /// How long a key it took is kept, in milliseconds.
    #[must_use]
    pub fn keep_ms(&self) -> i64 {
        self.keep.map_or(crate::bounds::GATE_KEEP_MS, crate::bounds::whole_ms)
    }
}

/// `test "name" { body }`, or `test "name" for all (n: Int) { body }`; and `bench "name" { body }`, whose body measures a
/// block of its lines.
#[derive(Clone, Debug, PartialEq)]
pub struct Test {
    /// Whether it is a bench.
    pub bench: bool,
    /// Its name.
    pub name: String,
    /// The values it is tried with, when it is of more than one run.
    pub with: Option<TriedWith>,
    /// Its body.
    pub body: Vec<Stmt>,
}

/// What a test is tried with: any of the values, `for all (seats in 1..20, price: Money[eur]) where price > 0 eur`, or
/// each of those of its lists, `for each (seats in [1, 20])`.
#[derive(Clone, Debug, PartialEq)]
pub struct TriedWith {
    /// Whether it is each of them, and not any.
    pub each: bool,
    /// Its values, at least one, each of which may read those before it.
    pub values: Vec<Tried>,
    /// What holds of them.
    pub where_: Option<Expr>,
}

impl TriedWith {
    /// What it is worked out from, in order: the lists, and what holds of the values.
    pub fn exprs(&self) -> impl Iterator<Item = &Expr> {
        let lists =
            self.values.iter().filter_map(|one| if let Among::List(list) = &one.of { Some(list) } else { None });
        lists.chain(&self.where_)
    }

    /// The same, to change.
    pub fn exprs_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        let lists = self.values.iter_mut();
        let lists = lists.filter_map(|one| if let Among::List(list) = &mut one.of { Some(list) } else { None });
        lists.chain(&mut self.where_)
    }
}

/// A value that a test is tried with.
#[derive(Clone, Debug, PartialEq)]
pub struct Tried {
    /// Its name, or the text of the shape that names what it holds.
    pub name: String,
    /// That shape, `(roman, value) in [("IV", 4), ("IX", 9)]`, whose names the lists after it, the `where`, and the
    /// lines of the test read, each through a `let` of its own.
    pub shape: Option<Box<Shape>>,
    /// Where it is named.
    pub span: Span,
    /// What it is one of.
    pub of: Among,
}

/// What a value that a test is tried with is one of.
#[derive(Clone, Debug, PartialEq)]
pub enum Among {
    /// The values of a kind, `price: Money[eur]`.
    Kind(SType),
    /// Those of a list, `seats in 1..20`.
    List(Expr),
}

/// `invariant expr`.
#[derive(Clone, Debug, PartialEq)]
pub struct Invariant {
    /// The rule.
    pub expr: Expr,
    /// How it is written.
    pub text: String,
}

/// `style` or `font`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetRole {
    /// A stylesheet.
    Style,
    /// A font.
    Font,
}

/// A screen of a view.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// Its name.
    pub name: String,
    /// Its parameters.
    pub params: Vec<Param>,
    /// The views it sees.
    pub sees: Vec<String>,
    /// Who may open it.
    pub allow: Option<Expr>,
    /// Its locals.
    pub locals: Vec<Stmt>,
    /// Its presence.
    pub presence: Vec<Stmt>,
    /// Its own values.
    pub own: Vec<Stmt>,
    /// What it draws.
    pub ui: Vec<Ui>,
    /// Whether it opens at `/`.
    pub home: bool,
    /// The names the log knew.
    pub was: Option<Vec<WasName>>,
    /// Whether it is of no organisation.
    pub outside: bool,
}

/// A screen of nodes of a `.sky` file.
#[derive(Clone, Debug, PartialEq)]
pub struct OldScreen {
    /// Its name.
    pub name: String,
    /// Its parameters.
    pub params: Vec<Param>,
    /// The views it sees.
    pub sees: Vec<String>,
    /// Who may open it.
    pub allow: Option<Expr>,
    /// Its locals.
    pub locals: Vec<Stmt>,
    /// Its presence.
    pub presence: Vec<Stmt>,
    /// What it draws.
    pub ui: Vec<OldUi>,
    /// The names the log knew.
    pub was: Option<Vec<WasName>>,
}

/// A secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Secret {
    /// Its name.
    pub name: String,
    /// The variable of the environment that holds it, or the address of `connect`.
    pub env: String,
    /// Where it comes from.
    pub source: Source,
    /// The file of an `SQLite` database.
    pub file: Option<String>,
    /// The address of a model or a service.
    pub address: Option<String>,
    /// The model asked for.
    pub model: Option<String>,
    /// The system keeps nothing.
    pub keeps_nothing: bool,
    /// The path where a service deletes a person.
    pub forget_path: Option<String>,
    /// How long a model or a service is waited for, in milliseconds, when it says: `waits 30.s`.
    pub waits: Option<Bound>,
    /// The header of HTTP a post carries its key in, by which a service knows one it is sent again:
    /// `once by "Idempotency-Key"`.
    pub once_by: Option<String>,
    /// The names the log knew.
    pub was: Option<Vec<WasName>>,
}

impl Secret {
    /// How long a model or a service is waited for, in milliseconds.
    #[must_use]
    pub fn wait_ms(&self) -> i64 {
        let default =
            if self.source == Source::Model { crate::bounds::MODEL_WAIT_MS } else { crate::bounds::SERVICE_WAIT_MS };
        self.waits.as_ref().map_or(default, |bound| bound.value)
    }

    /// The longest one ask of the system takes, in milliseconds: none for one that is asked nothing, or that answers at
    /// once.
    #[must_use]
    pub fn ask_ms(&self) -> Option<i64> {
        match self.source {
            Source::Model | Source::Http => Some(crate::bounds::ask_ms(self.wait_ms())),
            Source::Postgres | Source::Mysql | Source::Sqlite => Some(crate::bounds::DATABASE_ASK_MS),
            _ => None,
        }
    }
}

/// An action of a screen.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// A call.
    Call {
        /// What is called.
        name: String,
        /// Its arguments.
        args: Vec<Expr>,
        /// Where.
        span: Span,
    },
    /// `name = expr`.
    Assign {
        /// The name.
        name: String,
        /// The value.
        expr: Expr,
        /// Where.
        span: Span,
    },
    /// `go Screen(args) in org`.
    Go {
        /// The screen.
        name: String,
        /// Its arguments.
        args: Vec<Expr>,
        /// The organisation it opens in.
        in_: Option<Expr>,
        /// Where.
        span: Span,
    },
    /// `back`.
    Back(Span),
}

/// A look of a node of a screen of nodes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// Its ink, `#RRGGBB`.
    pub ink: Option<String>,
    /// Its paper.
    pub paper: Option<String>,
    /// Its padding.
    pub pad: Option<i64>,
    /// Its radius.
    pub radius: Option<i64>,
    /// Its size.
    pub size: Option<i64>,
    /// Its widest.
    pub cap: Option<i64>,
    /// How it grows.
    pub grow: Option<i64>,
    /// Its face.
    pub face: Option<String>,
}

/// An attribute of an element of a view.
#[derive(Clone, Debug, PartialEq)]
pub struct Attr {
    /// Its name.
    pub name: String,
    /// Its value, a text with holes.
    pub parts: Vec<Part>,
    /// `:name`, a value.
    pub bound: bool,
    /// Where.
    pub span: Span,
}

/// What an element does when the user acts on it.
#[derive(Clone, Debug, PartialEq)]
pub struct On {
    /// The event.
    pub event: String,
    /// What it does.
    pub action: Action,
    /// The condition it waits on.
    pub when: Option<Expr>,
    /// Where.
    pub span: Span,
}

/// What a component is given.
#[derive(Clone, Debug, PartialEq)]
pub struct Arg {
    /// The prop or the event, `""` for a component of nodes given by place.
    pub name: String,
    /// A value.
    pub expr: Option<Expr>,
    /// An action.
    pub action: Option<Action>,
    /// Where it is given.
    pub span: Span,
}

/// What a component is given for a slot.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    /// The slot, `""` for the one without a name.
    pub name: String,
    /// What it shows.
    pub children: Vec<Ui>,
}

/// What `for item in source key k` says.
#[derive(Clone, Debug, PartialEq)]
pub struct ForHead {
    /// The name of each.
    pub item: String,
    /// The shape that names what each holds, whose text is then the name.
    pub shape: Option<Box<Shape>>,
    /// The flow, or `""` for a list read in place.
    pub flow: String,
    /// The list read in place; before the linker tells a flow from a value, what is walked, whichever it is.
    pub source: Option<Expr>,
    /// The flow's arguments.
    pub args: Vec<Expr>,
    /// The key.
    pub key: Option<Expr>,
}

/// What a screen draws.
#[derive(Clone, Debug, PartialEq)]
pub struct Ui {
    /// Where.
    pub span: Span,
    /// What it is.
    pub kind: UiKind,
}

/// The nodes of a view.
#[derive(Clone, Debug, PartialEq)]
pub enum UiKind {
    /// A text with holes.
    Text(Vec<Part>),
    /// `s-if`.
    If {
        /// The condition.
        cond: Expr,
        /// When it holds.
        then: Vec<Ui>,
        /// When it does not.
        els: Vec<Ui>,
    },
    /// `s-for`.
    For {
        /// What it walks.
        head: Box<ForHead>,
        /// What each shows.
        children: Vec<Ui>,
    },
    /// A component used.
    Component {
        /// The component.
        name: String,
        /// Its props and events.
        args: Vec<Arg>,
        /// The attributes that fall to its root.
        attrs: Vec<Attr>,
        /// What it is given for each slot.
        slots: Vec<Slot>,
    },
    /// An element.
    El(Box<El>),
    /// Where a component puts what it was given.
    Slot {
        /// The slot.
        name: String,
        /// What it holds when it was given nothing.
        children: Vec<Ui>,
    },
    /// A component put in its place, which the checker makes: what it was given for each prop, of the kind the prop
    /// is, the own values of this instance, renamed for it, and its nodes. A screen with own values is one too.
    Given {
        /// The component.
        component: String,
        /// What each prop was given.
        props: Vec<Given>,
        /// The own values of this instance.
        owns: Vec<OwnValue>,
        /// Its nodes.
        children: Vec<Ui>,
    },
    /// A widget put in its place, which the checker makes: the file the window fetches, what it is given for each
    /// prop, the action of each event, and the attributes of the frame it runs in.
    Widget(Box<WidgetUse>),
}

/// What a prop of a component or a widget is given, and its kind.
#[derive(Clone, Debug, PartialEq)]
pub struct Given {
    /// The prop.
    pub name: String,
    /// What it is given.
    pub expr: Expr,
    /// Its kind.
    pub ty: SType,
}

/// An own value of one instance of a component, or of a screen.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnValue {
    /// Its name, of this instance alone.
    pub name: String,
    /// The kind it is said to be of.
    pub ty: Option<SType>,
    /// What it starts from.
    pub expr: Expr,
}

/// A widget put in its place.
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetUse {
    /// The widget.
    pub name: String,
    /// Where the window fetches its file.
    pub address: String,
    /// What each prop is given.
    pub props: Vec<Given>,
    /// What each event does, with the names the widget gives it.
    pub on: Vec<WidgetOn>,
    /// The attributes of its frame.
    pub attrs: Vec<Attr>,
}

/// What an event of a widget does.
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetOn {
    /// The event.
    pub event: String,
    /// What the widget gives with it.
    pub params: Vec<Param>,
    /// How the JSON list of what it gives is read; none when a parameter is of a kind that JSON is not read as, which the
    /// checker refuses.
    pub reads: Option<Arc<Reads>>,
    /// What it does.
    pub action: Action,
    /// Where.
    pub span: Span,
}

/// What a control is bound to by `s-model`: a local or an own value of the window, `seats`, or a field of the record one
/// holds, `draft.seats`.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// The local or own value.
    pub name: String,
    /// The field, and the one of the record it holds, and so on: none for the value itself.
    pub fields: Vec<String>,
    /// Where.
    pub span: Span,
    /// The kind it is bound to, which the checker says.
    pub kind: Option<ModelKind>,
}

impl Model {
    /// It as the view writes it, with the name the view gave its value.
    #[must_use]
    pub fn written(&self) -> String {
        let root = written_name(&self.name);
        self.fields.iter().fold(root.to_string(), |path, field| format!("{path}.{field}"))
    }
}

/// What a control bound by `s-model` is read as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelKind {
    /// A kind of the language, by its name.
    Of(&'static str),
    /// One of these tags of an enum.
    Tags(Vec<String>),
    /// An amount of a currency.
    Money(Currency),
    /// One of a kind, or none when the control is empty.
    Maybe(Box<ModelKind>),
}

impl ModelKind {
    /// What a person typed or chose, as a value of the kind: none when it is not one.
    #[must_use]
    pub fn read(&self, text: &str) -> Option<Value> {
        match self {
            ModelKind::Of("Text") => Some(Value::text(text)),
            ModelKind::Of("Id") => Value::id_of_hex(text.trim()),
            ModelKind::Of(kind) => Value::typed(kind, text.trim()),
            ModelKind::Tags(tags) => Value::tag_of(tags.iter().map(String::as_str), text),
            ModelKind::Money(currency) => {
                let amount = currency.read(text.trim())?;
                Some(Value::Money { amount, currency: *currency })
            }
            ModelKind::Maybe(_) if text.trim().is_empty() => Some(Value::None),
            ModelKind::Maybe(kind) => Some(Value::Some(Arc::new(kind.read(text)?))),
        }
    }
}

/// An element of a view.
#[derive(Clone, Debug, PartialEq)]
pub struct El {
    /// Its tag.
    pub tag: String,
    /// Its attributes.
    pub attrs: Vec<Attr>,
    /// What it does when acted on.
    pub on: Vec<On>,
    /// What an input is bound to.
    pub model: Option<Model>,
    /// The flow whose window it is.
    pub scroll: Option<String>,
    /// Whether its inputs clear when a call of its buttons commits.
    pub form: bool,
    /// How long `@input` waits, in milliseconds.
    pub live_ms: Option<i64>,
    /// What it shows.
    pub children: Vec<Ui>,
    /// Of an element with `s-form`, each input inside it and the value it starts with, which the checker says.
    pub resets: Option<Vec<(String, Expr)>>,
}

/// A node of a screen of nodes.
#[derive(Clone, Debug, PartialEq)]
pub struct OldUi {
    /// Where.
    pub span: Span,
    /// Its look.
    pub look: Option<Look>,
    /// What it is.
    pub kind: OldUiKind,
}

/// The nodes of a screen of a `.sky` file before 3.9.
#[derive(Clone, Debug, PartialEq)]
pub enum OldUiKind {
    /// `column` or `row`, with its gap.
    Line {
        /// `column` or `row`.
        word: String,
        /// The gap.
        gap: i64,
        /// What it holds.
        children: Vec<OldUi>,
    },
    /// `scroll`, `table`, `cell`, `layer`, or `form`.
    Block {
        /// The word.
        word: String,
        /// What it holds.
        children: Vec<OldUi>,
    },
    /// `text "..."`.
    Text(Vec<Part>),
    /// `button "label" -> action`.
    Button {
        /// Its label as written.
        label: String,
        /// Its label with holes.
        parts: Vec<Part>,
        /// What it does.
        action: Action,
    },
    /// `if`.
    If {
        /// The condition.
        cond: Expr,
        /// When it holds.
        then: Vec<OldUi>,
        /// When it does not.
        els: Vec<OldUi>,
    },
    /// `for`.
    For {
        /// What it walks.
        head: ForHead,
        /// What each shows.
        children: Vec<OldUi>,
    },
    /// A component used.
    Component {
        /// The component.
        name: String,
        /// What it is given.
        args: Vec<Arg>,
    },
    /// `input name: Int label "..." check c hint "..." placeholder "..." live 300.ms -> call else call`.
    Input(Box<OldInput>),
}

/// An input of a screen of nodes.
#[derive(Clone, Debug, PartialEq)]
pub struct OldInput {
    /// The local it is bound to.
    pub name: String,
    /// How long it waits, in milliseconds.
    pub live_ms: f64,
    /// Its check.
    pub check: Option<String>,
    /// Its hint.
    pub hint: Option<String>,
    /// Its placeholder.
    pub placeholder: Option<String>,
    /// Its label.
    pub label: Option<String>,
    /// What it calls.
    pub call: Option<CallRef>,
    /// What it calls when its check does not hold.
    pub els: Option<CallRef>,
    /// Whether it reads an `Int`.
    pub int: bool,
}

/// The domain an effect works in, `locks orders[order]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DomainLock {
    /// The collection of the roots.
    pub collection: String,
    /// The parameter that names the root.
    pub param: String,
    /// Where.
    pub span: Span,
}
