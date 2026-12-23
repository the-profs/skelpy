//! Types, checked before a program runs. A name whose kind the program does not fix is `any`, and `any` fits wherever
//! it is put, so a program that is right is never refused for what the checker could not tell.

use crate::value::number::Number;
use std::collections::BTreeSet;

/// The kinds of the language besides the numbers, as a program names them.
pub const KINDS: [&str; 9] = ["Text", "Bool", "Id", "Time", "Money", "List", "Option", "Replica", "Personal"];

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
/// a replica it read as they are now, `sources`; and whose person's value it holds, when it holds one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    /// The sources it holds a copy of.
    pub copies: BTreeSet<String>,
    /// The values with a replica it read as they are now.
    pub sources: BTreeSet<String>,
    /// Whose person's value it holds.
    pub personal: Option<Whose>,
}

/// A kind, with its marks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ty {
    /// What it is.
    pub kind: TyKind,
    /// What it came from.
    pub marks: Marks,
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
    /// `Money[cur]`, or of a currency not known.
    Money(Option<String>),
    /// A tag of an enum, or of one not known.
    Tag(Option<String>),
    /// A record.
    Rec(String),
    /// `List[T]`.
    List(Box<Ty>),
    /// `Option[T]`.
    Opt(Box<Ty>),
    /// A secret: queried, or a text verified against it, and nothing else.
    Secret,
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
            out.marks.copies.extend(marks.copies.iter().cloned());
            out.marks.sources.extend(marks.sources.iter().cloned());
            if marks.personal.is_some() && out.marks.personal != Some(Whose::Other) {
                out.marks.personal = marks.personal;
            }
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

    /// A `List` of a kind.
    #[must_use]
    pub fn list(of: Ty) -> Ty {
        Ty::of(TyKind::List(Box::new(of)))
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

    /// What a list or an Option holds, or none.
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
        TyKind::Money(cur) => {
            cur.as_ref().map_or_else(|| "Money".into(), |cur| format!("Money[{}]", cur.to_lowercase()))
        }
        TyKind::Tag(of) => of.clone().unwrap_or_else(|| "a tag".into()),
        TyKind::Rec(name) => name.clone(),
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
    let mut out = t.clone();
    out.marks.personal = None;
    out.kind = match out.kind {
        TyKind::Opt(of) => TyKind::Opt(Box::new(unpersonal(&of))),
        TyKind::List(of) => TyKind::List(Box::new(unpersonal(&of))),
        other => other,
    };
    out
}

/// Whether a value of kind `got` may be put where `want` is asked for.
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
    if let K::Opt(of) = &got.kind {
        return matches!(&want.kind, K::Opt(want) if fits(of, want));
    }
    if let K::Opt(want) = &want.kind {
        return fits(got, want);
    }
    match (&got.kind, &want.kind) {
        (K::Money(a), K::Money(b)) | (K::Tag(a), K::Tag(b)) => a.is_none() || b.is_none() || a == b,
        (K::Rec(a), K::Rec(b)) => a == b,
        (K::Number(a), K::Number(b)) => a == b,
        (K::List(a), K::List(b)) => fits(a, b),
        (K::Number(_) | K::Money(_) | K::Tag(_) | K::Rec(_) | K::List(_), _) => false,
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
    if let (TyKind::Opt(x), TyKind::Opt(y)) = (&a.kind, &b.kind) {
        return join(x, y).map(Ty::opt);
    }
    if fits(a, b) {
        let vague = matches!(b.kind, TyKind::Money(None) | TyKind::Tag(None));
        return Some(if vague { a.clone() } else { b.clone() });
    }
    fits(b, a).then(|| a.clone())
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
