//! Types, checked before a program runs. A name whose kind the program does not fix is `any`, and `any` fits wherever
//! it is put, so a program that is right is never refused for what the checker could not tell.

use std::collections::BTreeSet;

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
    /// `Int`.
    Int,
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
