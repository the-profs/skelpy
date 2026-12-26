//! The kinds that JSON is read as, each as the reader needs it: worked out once from what the program declares, kept
//! beside the expression that reads, and sent to a window with the pure that does.

use super::JSON;
use crate::syntax::ast::TUPLE;
use crate::value::list::List;
use crate::value::number::Number;
use crate::value::{Currency, Value};
use std::sync::Arc;

/// A kind that JSON is read as.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A text.
    Text,
    /// `true` or `false`.
    Bool,
    /// A number of a kind.
    Number(Number),
    /// An amount of a currency.
    Money(Currency),
    /// An `Id`.
    Id,
    /// A kind that a text writes, `Time` or `Zone`, by its name.
    Written(Arc<str>),
    /// Bytes.
    Bytes,
    /// JSON of any form.
    Json,
    /// A value that may be missing.
    Option(Box<Kind>),
    /// What was asked for, or a mistake.
    Result(Box<[Kind; 2]>),
    /// Values in order.
    List(Box<Kind>),
    /// Values each once.
    Set(Box<Kind>),
    /// A value for each key.
    Map(Box<[Kind; 2]>),
    /// Two values or more, each of its own kind.
    Tuple(Vec<Kind>),
    /// A record or an enum, by its place among those of the reading.
    Named(usize),
}

/// A record or an enum that JSON is read as.
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    /// Its name in the program.
    pub name: Arc<str>,
    /// It as a mistake says it, with the kinds it was given, `Page[Item]`.
    pub shown: Arc<str>,
    /// What it holds.
    pub of: Parts,
}

/// What a record or an enum holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Parts {
    /// The fields of a record, in the order of their names in a value.
    Fields(Vec<(Arc<str>, Kind)>),
    /// The tags of an enum, each by its name in a value, with the kinds of what it holds.
    Tags(Vec<(Arc<str>, Vec<Kind>)>),
}

/// How JSON is read as a kind: the kind, and the records and the enums that it holds, however far in, each once.
#[derive(Clone, Debug, PartialEq)]
pub struct Reads {
    /// The kind.
    pub kind: Kind,
    /// The records and the enums.
    pub named: Vec<Named>,
}

impl Kind {
    /// A kind that holds no other and is of no declaration, by its name and the currency of an amount; none of another.
    #[must_use]
    pub fn plain(name: &str, currency: Option<&str>) -> Option<Kind> {
        Some(match name {
            "Text" => Kind::Text,
            "Bool" => Kind::Bool,
            "Money" => Kind::Money(Currency::of(&currency?.to_uppercase())?),
            "Id" => Kind::Id,
            "Time" | "Duration" | "Date" | "TimeOfDay" | "Zoned" | "Zone" => Kind::Written(name.into()),
            "Bytes" => Kind::Bytes,
            JSON => Kind::Json,
            _ => Kind::Number(Number::of(name)?),
        })
    }

    /// The kind as a mistake says it.
    #[must_use]
    pub fn shown(&self, named: &[Named]) -> String {
        let all = |kinds: &[Kind]| kinds.iter().map(|kind| kind.shown(named)).collect::<Vec<_>>().join(", ");
        match self {
            Kind::Option(of) => format!("Option[{}]", of.shown(named)),
            Kind::List(of) => format!("List[{}]", of.shown(named)),
            Kind::Set(of) => format!("Set[{}]", of.shown(named)),
            Kind::Result(of) => format!("Result[{}]", all(&**of)),
            Kind::Map(of) => format!("Map[{}]", all(&**of)),
            Kind::Tuple(of) => format!("({})", all(of)),
            Kind::Named(at) => named[*at].shown.to_string(),
            Kind::Money(currency) => format!("Money[{}]", currency.as_str().to_lowercase()),
            plain => plain.name().to_string(),
        }
    }

    // The name of a kind, without what it holds.
    fn name(&self) -> &str {
        match self {
            Kind::Text => "Text",
            Kind::Bool => "Bool",
            Kind::Number(number) => number.name(),
            Kind::Money(_) => "Money",
            Kind::Id => "Id",
            Kind::Written(name) => name,
            Kind::Bytes => "Bytes",
            Kind::Json => JSON,
            Kind::Option(_) => "Option",
            Kind::Result(_) => "Result",
            Kind::List(_) => "List",
            Kind::Set(_) => "Set",
            Kind::Map(_) => "Map",
            Kind::Tuple(_) => TUPLE,
            Kind::Named(_) => "",
        }
    }

    // A kind as a window is sent it: its name and what it holds, or the place of a record or an enum.
    fn value(&self) -> Value {
        let held: Vec<Value> = match self {
            Kind::Named(at) => return Value::Int(i64::try_from(*at).unwrap_or(i64::MAX)),
            Kind::Money(currency) => vec![Value::text(currency.as_str())],
            Kind::Option(of) | Kind::List(of) | Kind::Set(of) => vec![of.value()],
            Kind::Result(of) | Kind::Map(of) => of.iter().map(Kind::value).collect(),
            Kind::Tuple(of) => of.iter().map(Kind::value).collect(),
            _ => Vec::new(),
        };
        Value::List(std::iter::once(Value::text(self.name())).chain(held).collect())
    }

    fn of_value(value: &Value) -> Option<Kind> {
        let parts = match value {
            Value::Int(at) => return Some(Kind::Named(usize::try_from(*at).ok()?)),
            Value::List(parts) => parts,
            _ => return None,
        };
        let mut parts = parts.iter();
        let Some(Value::Text(name)) = parts.next() else { return None };
        if &**name == "Money" {
            return Kind::plain(name, Some(&text(parts.next()?)?));
        }
        let mut held: Vec<Kind> = parts.map(Kind::of_value).collect::<Option<_>>()?;
        Some(match (&**name, held.as_mut_slice()) {
            (TUPLE, _) => Kind::Tuple(held),
            (plain, []) => Kind::plain(plain, None)?,
            ("Option", [_]) => Kind::Option(Box::new(held.pop()?)),
            ("List", [_]) => Kind::List(Box::new(held.pop()?)),
            ("Set", [_]) => Kind::Set(Box::new(held.pop()?)),
            ("Result", [_, _]) => Kind::Result(Box::new(held.try_into().ok()?)),
            ("Map", [_, _]) => Kind::Map(Box::new(held.try_into().ok()?)),
            _ => return None,
        })
    }
}

fn text(value: &Value) -> Option<Arc<str>> {
    if let Value::Text(text) = value { Some((&**text).into()) } else { None }
}

fn list(value: &Value) -> Option<&List> {
    if let Value::List(items) = value { Some(items) } else { None }
}

impl Reads {
    /// A kind that is of no declaration.
    #[must_use]
    pub fn of(kind: Kind) -> Reads {
        Reads { kind, named: Vec::new() }
    }

    /// The kind as a mistake says it.
    #[must_use]
    pub fn shown(&self) -> String {
        self.kind.shown(&self.named)
    }

    /// It as a window is sent it.
    #[must_use]
    pub fn value(&self) -> Value {
        let pair = |name: &str, of: Value| Value::Tuple([Value::text(name), of].into());
        let named = self.named.iter().map(|one| {
            let (fields, parts) = match &one.of {
                Parts::Fields(fields) => (true, fields.iter().map(|(name, kind)| pair(name, kind.value())).collect()),
                Parts::Tags(tags) => {
                    let held = |kinds: &[Kind]| Value::List(kinds.iter().map(Kind::value).collect());
                    (false, tags.iter().map(|(name, kinds)| pair(name, held(kinds))).collect())
                }
            };
            let parts = Value::List(parts);
            Value::Tuple([Value::text(&*one.name), Value::text(&*one.shown), Value::Bool(fields), parts].into())
        });
        Value::Tuple([self.kind.value(), Value::List(named.collect())].into())
    }

    /// It read back; none of a value that is not one.
    #[must_use]
    pub fn of_value(value: &Value) -> Option<Reads> {
        let Value::Tuple(parts) = value else { return None };
        let [kind, named] = &**parts else { return None };
        let pair = |value: &Value| {
            let Value::Tuple(pair) = value else { return None };
            let [name, of] = &**pair else { return None };
            Some((text(name)?, of.clone()))
        };
        let named = list(named)?.iter().map(|one| {
            let Value::Tuple(parts) = one else { return None };
            let [name, shown, Value::Bool(fields), parts] = &**parts else { return None };
            let parts = list(parts)?.iter().map(pair).collect::<Option<Vec<_>>>()?.into_iter();
            let of = if *fields {
                Parts::Fields(parts.map(|(name, of)| Some((name, Kind::of_value(&of)?))).collect::<Option<_>>()?)
            } else {
                let held = |of: &Value| list(of)?.iter().map(Kind::of_value).collect::<Option<Vec<_>>>();
                Parts::Tags(parts.map(|(name, of)| Some((name, held(&of)?))).collect::<Option<_>>()?)
            };
            Some(Named { name: text(name)?, shown: text(shown)?, of })
        });
        let named: Vec<Named> = named.collect::<Option<_>>()?;
        Some(Reads { kind: Kind::of_value(kind)?, named })
    }
}
