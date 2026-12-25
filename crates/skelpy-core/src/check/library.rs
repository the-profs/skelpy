//! The library as the checker knows it (docs/reference.md, "The library"): every method of each kind, and what a kind
//! is asked of itself, `Date.of(2026, 12, 25)`, with what each takes and gives. What is not here does not compile.

use super::types::{Ty, TyKind};
use crate::syntax::ast::{Expr, ExprKind};
use crate::value::number::{Number, ROUNDINGS, Width};
use crate::value::time::parse_clock;
use crate::zones::Zone;

/// What a method takes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Takes {
    /// An `Int`.
    Int,
    /// A `Text`.
    Text,
    /// How a result is rounded, written.
    Rounding,
    /// A value of the kind the method is asked of.
    Same,
    /// A `Decimal`.
    Decimal,
    /// A share in whole parts of a hundred, or a `Decimal` of them.
    Share,
    /// The name of a zone, `Europe/Rome`.
    Zone,
    /// A time of day, `09:30`.
    Clock,
    /// A key of the map, or what the set holds.
    Key,
    /// A value of the map.
    Item,
    /// A list of what a kind made of one holds.
    Items,
    /// A function that says yes or no of each value the list holds.
    Test,
}

/// What a method gives, of the kind it is asked of.
#[derive(Clone, Copy)]
pub(super) enum Gives {
    Bool,
    Int,
    Decimal,
    Text,
    Time,
    Duration,
    Date,
    Zoned,
    Bytes,
    Same,
    OptOfItem,
    OptOfSame,
    OptOfText,
    ListOfSame,
    ListOfKeys,
    ListOfItems,
    ListOfEntries,
    ListOfBytes,
}

/// A method: its name, what it takes, and what it gives. One name may be of two, which take as many values as the other
/// does not.
pub(super) type Method = (&'static str, &'static [Takes], Gives);

fn byte() -> Ty {
    Ty::of(TyKind::Number(Number::Fixed(Width::U8)))
}

impl Takes {
    /// What it takes, as a mistake says it.
    pub(super) fn name(self) -> &'static str {
        match self {
            Takes::Int => "Int",
            Takes::Text => "Text",
            Takes::Rounding => "rounding",
            Takes::Same => "a value of its kind",
            Takes::Decimal => "Decimal",
            Takes::Share => "Int or Decimal",
            Takes::Zone => "the Text of a zone",
            Takes::Clock => "the Text of a time of day",
            Takes::Key => "a key",
            Takes::Item => "a value",
            Takes::Items => "a List",
            Takes::Test => "a function that gives a Bool",
        }
    }

    /// The one kind it takes of a value asked of this kind; none when a value is held to more than a kind.
    pub(super) fn kind(self, recv: &Ty) -> Option<Ty> {
        let place = |at: usize| recv.holds().get(at).map_or_else(Ty::any, |of| (*of).clone());
        Some(match self {
            Takes::Int => Ty::of(TyKind::Number(Number::Int)),
            Takes::Text | Takes::Zone | Takes::Clock => Ty::of(TyKind::Text),
            Takes::Same => Ty::of(recv.kind.clone()),
            Takes::Decimal => Ty::of(TyKind::Number(Number::Decimal)),
            Takes::Key => place(0),
            Takes::Item => place(1),
            Takes::Items => Ty::list(match &recv.kind {
                TyKind::Bytes => byte(),
                TyKind::Map(key, value) => Ty::of(TyKind::Tuple(vec![(**key).clone(), (**value).clone()])),
                _ => place(0),
            }),
            Takes::Test => Ty::func(vec![place(0).with_marks([&recv.marks])], Ty::of(TyKind::Bool)),
            Takes::Rounding | Takes::Share => return None,
        })
    }

    /// What is wrong with a value written in the program that is of the kind and is not one it takes, with the help.
    pub(super) fn written(self, given: &Expr) -> Option<(String, String)> {
        let ExprKind::Text(text) = &given.kind else { return None };
        match self {
            Takes::Zone if Zone::of(text).is_none() => Some((
                format!("{text} is not a time zone"),
                "a name such as Europe/Rome, America/New_York, or UTC, or an offset, +01:00".into(),
            )),
            Takes::Clock if parse_clock(text).is_none() => {
                Some((format!("{text} is not a time of day"), "two digits for each, \"09:30\" or \"09:30:15\"".into()))
            }
            _ => None,
        }
    }

    /// Whether a value is how a result is rounded.
    pub(super) fn is_rounding(given: &Expr) -> bool {
        matches!(&given.kind, ExprKind::Text(text) if ROUNDINGS.contains(&text.as_str()))
    }
}

/// What a method of the library gives, asked of a value of this kind.
pub(super) fn gives(what: Gives, recv: &Ty) -> Ty {
    let place = |at: usize| recv.holds().get(at).map_or_else(Ty::any, |of| (*of).clone());
    let text = || Ty::of(TyKind::Text);
    match what {
        Gives::Bool => Ty::of(TyKind::Bool),
        Gives::Int => Ty::of(TyKind::Number(Number::Int)),
        Gives::Decimal => Ty::of(TyKind::Number(Number::Decimal)),
        Gives::Text => text(),
        Gives::Time => Ty::of(TyKind::Time),
        Gives::Duration => Ty::of(TyKind::Duration),
        Gives::Date => Ty::of(TyKind::Date),
        Gives::Zoned => Ty::of(TyKind::Zoned),
        Gives::Bytes => Ty::of(TyKind::Bytes),
        Gives::Same => recv.clone(),
        Gives::OptOfItem => Ty::opt(place(0)),
        Gives::OptOfSame => Ty::opt(recv.clone()),
        Gives::OptOfText => Ty::opt(text()),
        Gives::ListOfSame => Ty::list(recv.clone()),
        Gives::ListOfKeys => Ty::list(place(0)),
        Gives::ListOfItems => Ty::list(place(1)),
        Gives::ListOfEntries => Ty::list(Ty::of(TyKind::Tuple(vec![place(0), place(1)]))),
        Gives::ListOfBytes => Ty::list(byte()),
    }
}

/// The methods of a kind of value.
#[allow(clippy::too_many_lines)]
pub(super) fn library(kind: &TyKind) -> Option<&'static [Method]> {
    use Takes as T;
    const TEXT: &[Method] = &[
        ("contains", &[T::Text], Gives::Bool),
        ("length", &[], Gives::Int),
        ("trim", &[], Gives::Text),
        ("lower", &[], Gives::Text),
        ("upper", &[], Gives::Text),
        ("starts_with", &[T::Text], Gives::Bool),
        ("ends_with", &[T::Text], Gives::Bool),
        ("bytes", &[], Gives::Bytes),
    ];
    const LIST: &[Method] = &[
        ("length", &[], Gives::Int),
        ("first", &[], Gives::OptOfItem),
        ("last", &[], Gives::OptOfItem),
        ("filter", &[T::Test], Gives::Same),
        ("find", &[T::Test], Gives::OptOfItem),
        ("any", &[T::Test], Gives::Bool),
        ("all", &[T::Test], Gives::Bool),
    ];
    const MONEY: &[Method] = &[
        ("percent", &[T::Share, T::Rounding], Gives::Same),
        ("times", &[T::Decimal, T::Rounding], Gives::Same),
        ("divide", &[T::Same, T::Int, T::Rounding], Gives::Decimal),
        ("divide", &[T::Share, T::Rounding], Gives::Same),
        ("split", &[T::Int], Gives::ListOfSame),
    ];
    const WHOLE: &[Method] = &[
        ("abs", &[], Gives::Same),
        ("count_ones", &[], Gives::Int),
        ("leading_zeros", &[], Gives::Int),
        ("trailing_zeros", &[], Gives::Int),
        ("rotate_left", &[T::Int], Gives::Same),
        ("rotate_right", &[T::Int], Gives::Same),
        ("wrapping_add", &[T::Same], Gives::Same),
        ("wrapping_sub", &[T::Same], Gives::Same),
        ("wrapping_mul", &[T::Same], Gives::Same),
    ];
    const DECIMAL: &[Method] = &[
        ("abs", &[], Gives::Same),
        ("divide", &[T::Same, T::Int, T::Rounding], Gives::Same),
        ("round", &[T::Int, T::Rounding], Gives::Same),
        ("fixed", &[T::Int], Gives::Text),
    ];
    const FLOAT: &[Method] = &[
        ("abs", &[], Gives::Same),
        ("floor", &[], Gives::Same),
        ("ceil", &[], Gives::Same),
        ("trunc", &[], Gives::Same),
        ("round", &[], Gives::Same),
        ("sqrt", &[], Gives::Same),
        ("cbrt", &[], Gives::Same),
        ("pow", &[T::Same], Gives::Same),
        ("exp", &[], Gives::Same),
        ("ln", &[], Gives::Same),
        ("log2", &[], Gives::Same),
        ("log10", &[], Gives::Same),
        ("sin", &[], Gives::Same),
        ("cos", &[], Gives::Same),
        ("tan", &[], Gives::Same),
        ("asin", &[], Gives::Same),
        ("acos", &[], Gives::Same),
        ("atan", &[], Gives::Same),
        ("atan2", &[T::Same], Gives::Same),
        ("sinh", &[], Gives::Same),
        ("cosh", &[], Gives::Same),
        ("tanh", &[], Gives::Same),
        ("hypot", &[T::Same], Gives::Same),
        ("fixed", &[T::Int], Gives::Text),
    ];
    const ID: &[Method] = &[("short", &[], Gives::Text)];
    const TIME: &[Method] = &[("in_zone", &[T::Zone], Gives::Zoned)];
    const DURATION: &[Method] = &[("abs", &[], Gives::Same)];
    const DATE: &[Method] = &[
        ("year", &[], Gives::Int),
        ("month", &[], Gives::Int),
        ("day", &[], Gives::Int),
        ("weekday", &[], Gives::Int),
        ("plus_months", &[T::Int], Gives::Same),
        ("plus_years", &[T::Int], Gives::Same),
        ("at", &[T::Clock, T::Zone], Gives::Zoned),
        ("start", &[T::Zone], Gives::Zoned),
    ];
    const ZONED: &[Method] = &[
        ("time", &[], Gives::Time),
        ("date", &[], Gives::Date),
        ("hour", &[], Gives::Int),
        ("minute", &[], Gives::Int),
        ("second", &[], Gives::Int),
        ("weekday", &[], Gives::Int),
        ("offset", &[], Gives::Duration),
        ("zone", &[], Gives::Text),
        ("plus_days", &[T::Int], Gives::Same),
        ("plus_months", &[T::Int], Gives::Same),
        ("plus_years", &[T::Int], Gives::Same),
    ];
    const BYTES: &[Method] = &[
        ("length", &[], Gives::Int),
        ("slice", &[T::Int, T::Int], Gives::Same),
        ("list", &[], Gives::ListOfBytes),
        ("hex", &[], Gives::Text),
        ("base64", &[], Gives::Text),
        ("text", &[], Gives::OptOfText),
    ];
    const MAP: &[Method] = &[
        ("length", &[], Gives::Int),
        ("has", &[T::Key], Gives::Bool),
        ("with", &[T::Key, T::Item], Gives::Same),
        ("without", &[T::Key], Gives::Same),
        ("keys", &[], Gives::ListOfKeys),
        ("values", &[], Gives::ListOfItems),
        ("entries", &[], Gives::ListOfEntries),
    ];
    const SET: &[Method] = &[
        ("length", &[], Gives::Int),
        ("has", &[T::Key], Gives::Bool),
        ("with", &[T::Key], Gives::Same),
        ("without", &[T::Key], Gives::Same),
        ("within", &[T::Same], Gives::Bool),
        ("list", &[], Gives::ListOfKeys),
    ];
    Some(match kind {
        TyKind::Text => TEXT,
        TyKind::List(_) => LIST,
        TyKind::Money(_) => MONEY,
        TyKind::Id => ID,
        TyKind::Number(Number::Decimal) => DECIMAL,
        TyKind::Number(Number::Float) => FLOAT,
        TyKind::Number(_) => WHOLE,
        TyKind::Time => TIME,
        TyKind::Duration => DURATION,
        TyKind::Date => DATE,
        TyKind::Zoned => ZONED,
        TyKind::Bytes => BYTES,
        TyKind::Map(..) => MAP,
        TyKind::Set(_) => SET,
        _ => return None,
    })
}

/// The method of a name among those of a kind, for a call that gives this many values: the first of the name when none
/// takes as many.
pub(super) fn method_of(all: &'static [Method], name: &str, given: usize) -> Option<&'static Method> {
    let mut named = all.iter().filter(|(one, _, _)| *one == name);
    named.clone().find(|(_, takes, _)| takes.len() == given).or_else(|| named.next())
}

/// The kinds whose values have a method, by their names, for one asked of a value of another kind.
pub(super) fn kinds_with(method: &str) -> Vec<&'static str> {
    let any = Ty::any;
    [
        ("Text", TyKind::Text),
        ("List", TyKind::List(Box::new(any()))),
        ("Money", TyKind::Money(None)),
        ("Id", TyKind::Id),
        ("Int", TyKind::Number(Number::Int)),
        ("Decimal", TyKind::Number(Number::Decimal)),
        ("Float", TyKind::Number(Number::Float)),
        ("Time", TyKind::Time),
        ("Duration", TyKind::Duration),
        ("Date", TyKind::Date),
        ("Zoned", TyKind::Zoned),
        ("Bytes", TyKind::Bytes),
        ("Map", TyKind::Map(Box::new(any()), Box::new(any()))),
        ("Set", TyKind::Set(Box::new(any()))),
    ]
    .into_iter()
    .filter(|(_, kind)| library(kind).is_some_and(|all| all.iter().any(|(name, _, _)| *name == method)))
    .map(|(name, _)| name)
    .collect()
}

/// Whether a name is a kind that is asked something itself, `Id.new()`, `u8.of(x)`, `Date.parse(text)`.
pub(super) fn is_asked(name: &str) -> bool {
    name == "Id" || Number::of(name).is_some() || asked(name).is_some()
}

/// What a kind is asked of itself, by its name: the kind, open where what it is given says it, and what it has.
pub(super) fn asked(name: &str) -> Option<(Ty, &'static [Method])> {
    use Takes as T;
    const TIME: &[Method] = &[("parse", &[T::Text], Gives::OptOfSame)];
    const DATE: &[Method] = &[("of", &[T::Int, T::Int, T::Int], Gives::Same), ("parse", &[T::Text], Gives::OptOfSame)];
    const BYTES: &[Method] = &[
        ("of", &[T::Items], Gives::Same),
        ("of_hex", &[T::Text], Gives::OptOfSame),
        ("of_base64", &[T::Text], Gives::OptOfSame),
    ];
    const OF: &[Method] = &[("of", &[T::Items], Gives::Same)];
    Some(match name {
        "Time" => (Ty::of(TyKind::Time), TIME),
        "Duration" => (Ty::of(TyKind::Duration), TIME),
        "Date" => (Ty::of(TyKind::Date), DATE),
        "Zoned" => (Ty::of(TyKind::Zoned), TIME),
        "Bytes" => (Ty::of(TyKind::Bytes), BYTES),
        "Map" => (Ty::map(Ty::any(), Ty::any()), OF),
        "Set" => (Ty::set(Ty::any()), OF),
        _ => return None,
    })
}
