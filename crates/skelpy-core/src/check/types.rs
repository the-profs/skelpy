//! Types, checked before a program runs. A name whose kind the program does not fix is `any`, and `any` fits wherever
//! it is put, so a program that is right is never refused for what the checker could not tell.

use crate::syntax::ast::KindParam;
use crate::value::json::JSON;
use crate::value::number::Number;
use std::collections::BTreeSet;
use std::sync::Arc;

/// The kinds of the language besides the numbers, as a program names them.
pub const KINDS: [&str; 18] = [
    "Text",
    "Bool",
    "Id",
    "Time",
    "Duration",
    "Date",
    "TimeOfDay",
    "Zoned",
    "Zone",
    "Bytes",
    "Money",
    "List",
    "Map",
    "Set",
    "Option",
    "Result",
    "Replica",
    "Personal",
];

/// Whether a name is a kind of the language, which no record, enum, view, or message takes: `Json` is one too, an enum
/// that the linker gives a program which names it.
#[must_use]
pub fn is_kind(name: &str) -> bool {
    KINDS.contains(&name) || name == JSON || Number::of(name).is_some()
}

/// The kind of the language of a name that holds no other and is no number.
#[must_use]
pub fn plain(name: &str) -> Option<TyKind> {
    Some(match name {
        "Text" => TyKind::Text,
        "Bool" => TyKind::Bool,
        "Id" => TyKind::Id,
        "Time" => TyKind::Time,
        "Duration" => TyKind::Duration,
        "Date" => TyKind::Date,
        "TimeOfDay" => TyKind::TimeOfDay,
        "Zoned" => TyKind::Zoned,
        "Zone" => TyKind::Zone,
        "Bytes" => TyKind::Bytes,
        _ => return None,
    })
}

/// An interface of the language: what its own kinds do, or some of them, which a declaration asks of a kind it takes,
/// `T: Ordered`, and a program implements for none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Two values are put in order, with `<` and what sorts.
    Ordered,
    /// A value is a key of a map, and what a set holds.
    Key,
    /// A value is shown in a text, `"{x}"`.
    Shown,
    /// A number of any kind, which is all of these and is added, taken away, and multiplied.
    Number,
}

impl Ask {
    /// Every one of them.
    pub const ALL: [Ask; 4] = [Ask::Ordered, Ask::Key, Ask::Shown, Ask::Number];

    /// Its name, as a program writes it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Ask::Ordered => "Ordered",
            Ask::Key => "Key",
            Ask::Shown => "Shown",
            Ask::Number => "Number",
        }
    }

    /// The one of a name, when it is one of the language.
    #[must_use]
    pub fn of(name: &str) -> Option<Ask> {
        Ask::ALL.into_iter().find(|ask| ask.name() == name)
    }

    /// Whether a kind that a declaration takes is asked for it, by its name or as part of `Number`.
    #[must_use]
    pub fn is_asked(self, kind: &KindParam) -> bool {
        kind.asks.iter().filter_map(|one| Ask::of(&one.name)).any(|one| one == self || one == Ask::Number)
    }
}

/// A copy whose source is not known: what an effect takes as `Replica[T]`.
pub const ANY_SOURCE: &str = "*";

/// Whose a person's value is, as a value made from it says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// The caller's own.
    Own,
    /// Someone else's.
    Other,
}

/// What a value came from, beside its kind: the values it holds a copy of, which may be old, `copies`; the values with
/// a replica it read as they are now, `sources`; whose person's value it holds, when it holds one; and the kinds taken
/// by the pure around it whose values it compared whole, `wholes`, which are a person's where such a kind holds one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    /// The sources it holds a copy of.
    pub copies: BTreeSet<String>,
    /// The values with a replica it read as they are now.
    pub sources: BTreeSet<String>,
    /// Whose person's value it holds.
    pub personal: Option<Whose>,
    /// The kinds taken whose values it compared whole.
    pub wholes: BTreeSet<String>,
}

impl Marks {
    /// What another value came from added to what this one did: it is someone else's when one of the two is.
    pub fn add(&mut self, other: &Marks) {
        self.copies.extend(other.copies.iter().cloned());
        self.sources.extend(other.sources.iter().cloned());
        self.wholes.extend(other.wholes.iter().cloned());
        if other.personal.is_some() && self.personal != Some(Whose::Other) {
            self.personal = other.personal;
        }
    }
}

/// A kind, with its marks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ty {
    /// What it is.
    pub kind: TyKind,
    /// What it came from.
    pub marks: Marks,
}

/// A record or an enum of the program, with the kind given for each one it takes: `Page` of `Item`, for `Page[Item]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// Its name.
    pub name: String,
    /// The kinds it is given, in order.
    pub args: Vec<Ty>,
}

/// The kinds of a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TyKind {
    /// Any kind: the checker does not know it.
    Any,
    /// A number of one kind, `Int`, `u8`, `Decimal`, `Float`.
    Number(Number),
    /// `Text`.
    Text,
    /// `Bool`.
    Bool,
    /// `Id`.
    Id,
    /// `Time`.
    Time,
    /// `Duration`.
    Duration,
    /// `Date`.
    Date,
    /// `TimeOfDay`.
    TimeOfDay,
    /// `Zoned`.
    Zoned,
    /// `Zone`.
    Zone,
    /// `Bytes`.
    Bytes,
    /// `Money[cur]`, or of a currency not known.
    Money(Option<String>),
    /// A tag of an enum, or of one not known.
    Tag(Option<Named>),
    /// A record.
    Rec(Named),
    /// A kind that the declaration around it takes, the `T` of `pure first[T](xs: List[T])`: one not known there, and the
    /// same one wherever it is named, of which what the declaration asks for is known.
    Taken(Arc<KindParam>),
    /// `List[T]`.
    List(Box<Ty>),
    /// `Option[T]`.
    Opt(Box<Ty>),
    /// `Result[T, E]`.
    Result(Box<Ty>, Box<Ty>),
    /// `(A, B)`.
    Tuple(Vec<Ty>),
    /// `Map[K, V]`.
    Map(Box<Ty>, Box<Ty>),
    /// `Set[T]`.
    Set(Box<Ty>),
    /// `pure(A, B) -> C`, a function: what it is given, and what it gives.
    Func(Vec<Ty>, Box<Ty>),
    /// A secret: queried, or a text verified against it, and nothing else.
    Secret,
}

impl Named {
    /// One that takes no kinds.
    #[must_use]
    pub fn plain(name: &str) -> Named {
        Named { name: name.to_string(), args: Vec::new() }
    }

    // It with the next of these for each kind it is given.
    fn given(&self, with: impl Iterator<Item = Ty>) -> Named {
        Named { name: self.name.clone(), args: with.take(self.args.len()).collect() }
    }
}

impl Ty {
    /// A kind without marks.
    #[must_use]
    pub fn of(kind: TyKind) -> Ty {
        Ty { kind, marks: Marks::default() }
    }

    /// `t` with what the values of `from` came from added to its own: a value made from others came from all they came
    /// from, and is someone else's when one of them is.
    #[must_use]
    pub fn with_marks<'a>(&self, from: impl IntoIterator<Item = &'a Marks>) -> Ty {
        let mut out = self.clone();
        for marks in from {
            out.marks.add(marks);
        }
        out
    }
}

impl Ty {
    /// Any kind.
    #[must_use]
    pub fn any() -> Ty {
        Ty::of(TyKind::Any)
    }

    /// An `Option` of a kind.
    #[must_use]
    pub fn opt(of: Ty) -> Ty {
        Ty::of(TyKind::Opt(Box::new(of)))
    }

    /// A `Result` of what it holds when it was done, and when it was not.
    #[must_use]
    pub fn result(ok: Ty, err: Ty) -> Ty {
        Ty::of(TyKind::Result(Box::new(ok), Box::new(err)))
    }

    /// A `List` of a kind.
    #[must_use]
    pub fn list(of: Ty) -> Ty {
        Ty::of(TyKind::List(Box::new(of)))
    }

    /// A `Map` of a kind of key and a kind of value.
    #[must_use]
    pub fn map(key: Ty, value: Ty) -> Ty {
        Ty::of(TyKind::Map(Box::new(key), Box::new(value)))
    }

    /// A `Set` of a kind.
    #[must_use]
    pub fn set(of: Ty) -> Ty {
        Ty::of(TyKind::Set(Box::new(of)))
    }

    /// A function given values of these kinds, which gives one of another.
    #[must_use]
    pub fn func(takes: Vec<Ty>, gives: Ty) -> Ty {
        Ty::of(TyKind::Func(takes, Box::new(gives)))
    }

    /// The kinds it holds, or a function is given and gives, in the order a program writes them.
    #[must_use]
    pub fn holds(&self) -> Vec<&Ty> {
        match &self.kind {
            TyKind::List(of) | TyKind::Opt(of) | TyKind::Set(of) => vec![of],
            TyKind::Map(a, b) | TyKind::Result(a, b) => vec![a, b],
            TyKind::Tuple(all) => all.iter().collect(),
            TyKind::Func(takes, gives) => takes.iter().chain([&**gives]).collect(),
            TyKind::Rec(of) | TyKind::Tag(Some(of)) => of.args.iter().collect(),
            _ => Vec::new(),
        }
    }

    /// The kind with each kind it holds put for the next of these; none when there are not enough.
    #[must_use]
    pub fn holding(&self, mut with: impl Iterator<Item = Ty>) -> Option<Ty> {
        let mut next = || with.next().map(Box::new);
        let kind = match &self.kind {
            TyKind::List(_) => TyKind::List(next()?),
            TyKind::Opt(_) => TyKind::Opt(next()?),
            TyKind::Set(_) => TyKind::Set(next()?),
            TyKind::Map(..) => TyKind::Map(next()?, next()?),
            TyKind::Result(..) => TyKind::Result(next()?, next()?),
            TyKind::Tuple(all) => {
                let len = all.len();
                TyKind::Tuple(with.take(len).collect())
            }
            TyKind::Func(takes, _) => {
                let takes: Vec<Ty> = with.by_ref().take(takes.len()).collect();
                TyKind::Func(takes, Box::new(with.next()?))
            }
            TyKind::Rec(of) => TyKind::Rec(of.given(with)),
            TyKind::Tag(Some(of)) => TyKind::Tag(Some(of.given(with))),
            other => other.clone(),
        };
        Some(Ty { kind, marks: self.marks.clone() })
    }

    /// The kind with each kind it holds as `one` makes it.
    ///
    /// # Panics
    ///
    /// Never: it is made of as many kinds as it holds.
    #[must_use]
    pub fn each_held(&self, one: impl Fn(&Ty) -> Ty) -> Ty {
        self.holding(self.holds().into_iter().map(one)).expect("as many kinds as it holds")
    }

    /// A kind that the declaration around it takes.
    #[must_use]
    pub fn taken(kind: &KindParam) -> Ty {
        Ty::of(TyKind::Taken(Arc::new(kind.clone())))
    }

    /// Whether it is a kind that the declaration around it takes, and asks this of.
    #[must_use]
    pub fn is_asked(&self, ask: Ask) -> bool {
        matches!(&self.kind, TyKind::Taken(kind) if ask.is_asked(kind))
    }

    /// Whether it is any kind.
    #[must_use]
    pub fn is_any(&self) -> bool {
        self.kind == TyKind::Any
    }

    /// `t` with the mark of a person: whose value it holds.
    #[must_use]
    pub fn personal(&self, whose: Whose) -> Ty {
        self.with_marks([&Marks { personal: Some(whose), ..Marks::default() }])
    }

    /// What a list or an Option holds, or none of another kind.
    #[must_use]
    pub fn inner(&self) -> Option<&Ty> {
        match &self.kind {
            TyKind::List(of) | TyKind::Opt(of) => Some(of),
            _ => None,
        }
    }
}

/// A kind as a mistake names it.
#[must_use]
pub fn show(t: &Ty) -> String {
    match &t.kind {
        TyKind::Any => "a value".into(),
        TyKind::Number(number) => number.name().into(),
        TyKind::Text => "Text".into(),
        TyKind::Bool => "Bool".into(),
        TyKind::Id => "Id".into(),
        TyKind::Time => "Time".into(),
        TyKind::Duration => "Duration".into(),
        TyKind::Date => "Date".into(),
        TyKind::TimeOfDay => "TimeOfDay".into(),
        TyKind::Zoned => "Zoned".into(),
        TyKind::Zone => "Zone".into(),
        TyKind::Bytes => "Bytes".into(),
        TyKind::Tuple(all) => format!("({})", all.iter().map(show).collect::<Vec<_>>().join(", ")),
        TyKind::Map(key, value) if key.is_any() && value.is_any() => "Map".into(),
        TyKind::Map(key, value) => format!("Map[{}, {}]", show(key), show(value)),
        TyKind::Result(ok, err) if ok.is_any() && err.is_any() => "a Result".into(),
        TyKind::Result(ok, err) => format!("Result[{}, {}]", show(ok), show(err)),
        TyKind::Set(of) if of.is_any() => "Set".into(),
        TyKind::Set(of) => format!("Set[{}]", show(of)),
        TyKind::Money(cur) => {
            cur.as_ref().map_or_else(|| "Money".into(), |cur| format!("Money[{}]", cur.to_lowercase()))
        }
        TyKind::Tag(None) => "a tag".into(),
        TyKind::Rec(of) | TyKind::Tag(Some(of)) if of.args.iter().all(Ty::is_any) => of.name.clone(),
        TyKind::Rec(of) | TyKind::Tag(Some(of)) => {
            format!("{}[{}]", of.name, of.args.iter().map(show).collect::<Vec<_>>().join(", "))
        }
        TyKind::Taken(kind) => kind.name.clone(),
        TyKind::List(of) => {
            if of.is_any() {
                "List".into()
            } else {
                format!("List[{}]", show(of))
            }
        }
        TyKind::Opt(of) => {
            if of.is_any() {
                "an Option".into()
            } else {
                format!("Option[{}]", show(of))
            }
        }
        TyKind::Func(takes, gives) => {
            format!("pure({}) -> {}", takes.iter().map(show).collect::<Vec<_>>().join(", "), show(gives))
        }
        TyKind::Secret => "a secret".into(),
    }
}

/// A kind as it is written, with `Replica[...]` around a value that holds a copy that may be old, and `Personal[...]`
/// around a person's.
#[must_use]
pub fn show_marked(t: &Ty) -> String {
    let inner = if t.marks.copies.is_empty() { show(t) } else { format!("Replica[{}]", show(t)) };
    if t.marks.personal.is_some() { format!("Personal[{inner}]") } else { inner }
}

/// `t` without the mark of a person: what `declassify` publishes of many. Inside too: a mean is an Option of what it
/// averaged.
#[must_use]
pub fn unpersonal(t: &Ty) -> Ty {
    let mut out = t.each_held(unpersonal);
    out.marks.personal = None;
    out.marks.wholes.clear();
    out
}

/// `t` with each number it holds left open, as a number written is of the kind its place says.
#[must_use]
pub fn unnumbered(t: &Ty) -> Ty {
    if matches!(t.kind, TyKind::Number(_)) {
        return Ty { kind: TyKind::Any, marks: t.marks.clone() };
    }
    t.each_held(unnumbered)
}

/// Whether a value of kind `got` is one of kind `want`, as far as either is known. A value is not an `Option` of it: a
/// place that asks for an `Option` takes one, and the checker writes `some(value)` there.
#[must_use]
pub fn fits(got: &Ty, want: &Ty) -> bool {
    use TyKind as K;
    // A secret goes only where a secret is asked for, which no value written, shown, or sent is.
    if got.kind == K::Secret || want.kind == K::Secret {
        return got.kind == want.kind;
    }
    if got.is_any() || want.is_any() {
        return true;
    }
    match (&got.kind, &want.kind) {
        (K::Money(a), K::Money(b)) => a.is_none() || b.is_none() || a == b,
        (K::Tag(None), K::Tag(_)) | (K::Tag(_), K::Tag(None)) => true,
        // Two of one declaration are given as many kinds, and each is held to the one in its place.
        (K::Tag(Some(a)), K::Tag(Some(b))) | (K::Rec(a), K::Rec(b)) => {
            a.name == b.name && a.args.iter().zip(&b.args).all(|(a, b)| fits(a, b))
        }
        (K::Taken(a), K::Taken(b)) => a.name == b.name,
        (K::Number(a), K::Number(b)) => a == b,
        (K::List(a), K::List(b)) | (K::Set(a), K::Set(b)) | (K::Opt(a), K::Opt(b)) => fits(a, b),
        (K::Map(a, x), K::Map(b, y)) | (K::Result(a, x), K::Result(b, y)) => fits(a, b) && fits(x, y),
        (K::Tuple(a), K::Tuple(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| fits(a, b)),
        // A function is given what the place it is in gives it, and gives what the place takes.
        (K::Func(a, x), K::Func(b, y)) => a.len() == b.len() && b.iter().zip(a).all(|(b, a)| fits(b, a)) && fits(x, y),
        (
            K::Number(_)
            | K::Money(_)
            | K::Tag(_)
            | K::Rec(_)
            | K::Taken(_)
            | K::List(_)
            | K::Set(_)
            | K::Map(..)
            | K::Tuple(_)
            | K::Result(..)
            | K::Opt(_)
            | K::Func(..),
            _,
        ) => false,
        (a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

/// The one kind that two values share, or none when they cannot.
#[must_use]
pub fn join(a: &Ty, b: &Ty) -> Option<Ty> {
    if a.is_any() {
        return Some(b.clone());
    }
    if b.is_any() {
        return Some(a.clone());
    }
    // A value and one that may be missing are one that may be missing.
    match (&a.kind, &b.kind) {
        (TyKind::Opt(x), TyKind::Opt(y)) => return join(x, y).map(Ty::opt),
        (TyKind::Opt(x), _) => return join(x, b).map(Ty::opt),
        (_, TyKind::Opt(y)) => return join(a, y).map(Ty::opt),
        _ if alike(a, b) => return each(a, b, join),
        _ => {}
    }
    if fits(a, b) {
        let vague = matches!(b.kind, TyKind::Money(None) | TyKind::Tag(None));
        return Some(if vague { a.clone() } else { b.clone() });
    }
    fits(b, a).then(|| a.clone())
}

/// Whether two kinds hold others in the same places: two lists, two maps, two of one record or enum that takes kinds.
/// What they share is what each place of them shares.
#[must_use]
pub fn alike(a: &Ty, b: &Ty) -> bool {
    match (&a.kind, &b.kind) {
        (TyKind::Rec(a), TyKind::Rec(b)) | (TyKind::Tag(Some(a)), TyKind::Tag(Some(b))) => {
            a.name == b.name && !a.args.is_empty()
        }
        (TyKind::List(_), TyKind::List(_))
        | (TyKind::Opt(_), TyKind::Opt(_))
        | (TyKind::Tuple(_), TyKind::Tuple(_))
        | (TyKind::Map(..), TyKind::Map(..))
        | (TyKind::Result(..), TyKind::Result(..))
        | (TyKind::Set(_), TyKind::Set(_))
        | (TyKind::Func(..), TyKind::Func(..)) => true,
        _ => false,
    }
}

/// The kind of two that hold as many kinds, each place of it what `both` makes of the two there; none when they do not,
/// or when a place has none.
#[must_use]
pub fn each(a: &Ty, b: &Ty, both: impl Fn(&Ty, &Ty) -> Option<Ty>) -> Option<Ty> {
    let (x, y) = (a.holds(), b.holds());
    if x.len() != y.len() {
        return None;
    }
    let all: Option<Vec<Ty>> = x.into_iter().zip(y).map(|(x, y)| both(x, y)).collect();
    Ty::of(a.kind.clone()).holding(all?.into_iter())
}

/// The source of a copy on one side that is the other side as it is now: the copy as it is marked, and the source.
#[must_use]
pub fn mixed_source(copy: &Ty, current: &Ty) -> Option<(String, String)> {
    for source in &current.marks.sources {
        if copy.marks.copies.contains(source) {
            return Some((source.clone(), source.clone()));
        }
        if copy.marks.copies.contains(ANY_SOURCE) {
            return Some((ANY_SOURCE.into(), source.clone()));
        }
    }
    None
}
