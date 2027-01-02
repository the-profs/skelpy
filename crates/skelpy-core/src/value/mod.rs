//! The values of Skelpy (docs/spec/values.md): what a program computes, the state keeps, the log writes, and a
//! window and the server send each other, with where two of them differ (`apart`), their bytes (`codec`), their JSON (`json`), the changes a window is
//! sent of a list of rows (`delta`), and a person's values (`personal`).

pub mod apart;
pub mod codec;
pub mod delta;
pub mod func;
pub mod held;
pub mod json;
pub mod key;
pub mod list;
pub mod number;
pub mod order;
pub mod personal;
pub mod rec;
pub mod text;
pub mod time;
pub mod tree;

use func::Func;
pub use held::Held;
use key::{Key, map_of, set_of};
use list::{List, Slot};
use number::{Decimal, Fixed, Float, Number};
pub use rec::{Rec, Shape};
pub use text::Text;
use time::{Date, TimeOfDay, Zoned};
use tree::Tree;

use crate::syntax::show::quoted;
use crate::text::own_name;
use crate::zones::{Zone, iso_instant, read_time};
use std::fmt::Write;
use std::sync::Arc;

// The values of a list, or of what else holds some, put after a text between its signs: whether they are within `most`.
fn within<'v>(
    (open, close): (&str, &str),
    items: impl Iterator<Item = (Option<&'v str>, &'v Value)>,
    out: &mut String,
    most: usize,
    written: Option<Declared<'_>>,
) -> bool {
    out.push_str(open);
    for (n, (name, item)) in items.enumerate() {
        if n > 0 {
            out.push_str(", ");
        }
        if let Some(name) = name {
            out.push_str(name);
            out.push_str(": ");
        }
        if !item.put(out, most, written) {
            return false;
        }
    }
    out.push_str(close);
    out.len() <= most
}

// The most bytes written one by one.
const FEW_BYTES: usize = 16;

/// The fields of a record, by its name, in the order that a program declares them.
pub type Declared<'d> = &'d dyn Fn(&str) -> Vec<String>;

/// A value. Its kinds are those of the specification; `Int` and `Money` of a program are `Int` and `Money` here.
///
/// A value is small, three words, and a copy of it is cheap: what it holds beyond a word or two, a text, a list, a
/// record, a person's value, is shared by the values that hold it, as the state, a window's copy, and an event hold
/// one list, and a change makes one of its own.
#[derive(Clone, Debug, Default)]
pub enum Value {
    /// Nothing: a missing value, an `Option` that is empty.
    #[default]
    None,
    /// True or false.
    Bool(bool),
    /// A whole number of 64 bits.
    Int(i64),
    /// A whole number of a fixed size, `u8`.
    Fixed(Fixed),
    /// An exact decimal.
    Decimal(Decimal),
    /// A `Float`.
    Float(Float),
    /// A text.
    Text(Text),
    /// An `Id`: 16 bytes.
    Id([u8; 16]),
    /// An amount in the smallest unit of its currency, and the currency.
    Money {
        /// The amount.
        amount: i64,
        /// The currency, `EUR`.
        currency: Currency,
    },
    /// An instant, in milliseconds since 1970.
    Time(i64),
    /// A length of time, in milliseconds.
    Duration(i64),
    /// A day of the calendar.
    Date(Date),
    /// A time of day.
    TimeOfDay(TimeOfDay),
    /// An instant and the zone it is read in.
    Zoned(Zoned),
    /// A time zone.
    Zone(Zone),
    /// Bytes.
    Bytes(Arc<[u8]>),
    /// Two values or more, each of its own kind.
    Tuple(Arc<[Value]>),
    /// A value for each key, in the order of the keys, persistent (`key`, `tree`).
    Map(Tree<Key, Value>),
    /// Values each once, in their order, persistent.
    Set(Tree<Key, ()>),
    /// Values in order, persistent and indexed by the key each answers to (`list`).
    List(List),
    /// Fields in order, with a type's name and its version or without, in one allocation after a shape that records of
    /// the same names share (`rec`).
    Rec(Rec),
    /// A tag of an enum, by its name, `Paid` or `orders.Paid`.
    Tag(Arc<str>),
    /// A tag of an enum with the values it holds, `Circle(2.0)` (`held`).
    Held(Held),
    /// An `Option` that holds a value.
    Some(Arc<Value>),
    /// A `Result` that went well, with what it gives.
    Ok(Arc<Value>),
    /// A `Result` that did not, with its mistake.
    Err(Arc<Value>),
    /// A person's value: whose it is, and the value itself.
    Personal(Arc<Personal>),
    /// A person's value that `forget` cleared.
    Forgotten,
    /// Someone else's person's value, as a window that is not theirs receives it.
    Sealed,
    /// A person's value as the log keeps it on disk: sealed with its subject's key.
    Locked(Arc<Locked>),
    /// A function a pure is given or gives, or a line names: the checker keeps it out of all that is stored, sent, or
    /// shown, so it is a value only while a program computes (`func`).
    Func(Arc<Func>),
}

/// A currency: three capital letters, `EUR`, as ISO 4217 writes one and as a program names it, `Money[eur]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Currency([u8; 3]);

impl Currency {
    /// The currency of three capital letters, A to Z; none of any other text.
    #[must_use]
    pub fn of(code: &str) -> Option<Currency> {
        let bytes: [u8; 3] = code.as_bytes().try_into().ok()?;
        bytes.iter().all(u8::is_ascii_uppercase).then_some(Currency(bytes))
    }

    /// Its three letters.
    #[must_use]
    pub fn as_str(&self) -> &str {
        // Three letters A to Z are always UTF-8.
        std::str::from_utf8(&self.0).unwrap_or_default()
    }

    /// How many digits an amount of it has after the point, as ISO 4217 says: two, but for the currencies with none,
    /// as the yen, those of three, as the dinar of Kuwait, and those of four. Its smallest unit is that part of it, so
    /// `100 jpy` is a hundred yen and `100 eur` one euro.
    #[must_use]
    pub fn digits(self) -> u32 {
        match &self.0 {
            b"BIF" | b"CLP" | b"DJF" | b"GNF" | b"ISK" | b"JPY" | b"KMF" | b"KRW" | b"PYG" | b"RWF" | b"UGX"
            | b"UYI" | b"VND" | b"VUV" | b"XAF" | b"XOF" | b"XPF" => 0,
            b"BHD" | b"IQD" | b"JOD" | b"KWD" | b"LYD" | b"OMR" | b"TND" => 3,
            b"CLF" | b"UYW" => 4,
            _ => 2,
        }
    }

    /// An amount of its smallest units as a number of it, `-12.50`, `1200` of a yen.
    #[must_use]
    pub fn write(self, amount: i64) -> String {
        let (abs, unit, digits) = (amount.unsigned_abs(), 10u64.pow(self.digits()), self.digits() as usize);
        let sign = if amount < 0 { "-" } else { "" };
        if digits == 0 { format!("{sign}{abs}") } else { format!("{sign}{}.{:0digits$}", abs / unit, abs % unit) }
    }

    /// The amount a text writes as a number of it, `-12.5`, in its smallest units: digits, and a point with at most as
    /// many after it as it has; none of any other text, and of one that 64 bits do not hold.
    #[must_use]
    pub fn read(self, text: &str) -> Option<i64> {
        let plain = text.strip_prefix('-').unwrap_or(text);
        let (whole, part) = plain.split_once('.').map_or((plain, None), |(whole, part)| (whole, Some(part)));
        let digits = self.digits() as usize;
        let held = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        if !held(whole) || part.is_some_and(|part| !held(part) || part.len() > digits) {
            return None;
        }
        let sign = if plain.len() < text.len() { "-" } else { "" };
        format!("{sign}{whole}{:0<digits$}", part.unwrap_or_default()).parse().ok()
    }
}

impl std::fmt::Display for Currency {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(self.as_str())
    }
}

/// A person's value as the log keeps it on disk.
#[derive(Clone, Debug, PartialEq)]
pub struct Locked {
    /// Whose it is.
    pub subject: Value,
    /// The bytes it is sealed in.
    pub sealed: Vec<u8>,
    /// For a value kept for a time, the end of the day after which it is cleared, in milliseconds since 1970.
    pub until: Option<i64>,
}

/// A person's value.
#[derive(Clone, Debug)]
pub struct Personal {
    /// Whose it is, an `Id`, or none when it was written before a subject was known.
    pub subject: Value,
    /// The value itself.
    pub value: Value,
    /// For a field the program keeps for a time, the end of the day after which it is cleared, in milliseconds since
    /// 1970.
    pub until: Option<i64>,
    /// The people besides the subject a view shows it to, by a relation of its row. A window is not sent them, and
    /// they are no part of its bytes or of its equality.
    pub readers: Vec<Value>,
}

impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        let mut left = usize::MAX;
        self.equal(other, &mut left).unwrap_or(false)
    }
}

/// How deep the deepest of these nests, and 0 of none, as `Value::depth_within` finds it.
pub(crate) fn deepest<'v>(values: impl IntoIterator<Item = &'v Value>, left: &mut usize) -> Option<usize> {
    let mut most = 0;
    for value in values {
        most = most.max(value.depth_within(left)?);
    }
    Some(most)
}

// Whether values are the same as others, one by one, as `Value::equal` compares two.
fn all_same<'v>(
    a: impl ExactSizeIterator<Item = &'v Value>,
    b: impl ExactSizeIterator<Item = &'v Value>,
    left: &mut usize,
) -> Option<bool> {
    if a.len() != b.len() {
        return Some(false);
    }
    for (a, b) in a.zip(b) {
        if !a.equal(b, left)? {
            return Some(false);
        }
    }
    Some(true)
}

// Whether two texts, or two runs of bytes, are the same, as `Value::equal` compares two values.
fn same_bytes(a: &[u8], b: &[u8], left: &mut usize) -> Option<bool> {
    if a.len() != b.len() {
        return Some(false);
    }
    *left = left.checked_sub(a.len() / 8)?;
    Some(a == b)
}

// A text or bytes no longer than this are read to tell whether two are the same: a longer one is the same as another
// only when both are the one thing.
const SAME_BYTES: usize = 64;

/// The letters a short `Id` is written in: Crockford's base 32, without I, L, O, and U.
const SHORT: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

impl Value {
    /// Whether two values are the same, each value of a list, a record, or another that holds some compared once and
    /// taken from `left`, and with it one for each 8 bytes of a text, or of bytes, that is read to tell; none when there
    /// are more of them than that. A value a program works out may hold the same one many times over, so it is compared
    /// of what it may cost.
    pub fn equal(&self, other: &Value, left: &mut usize) -> Option<bool> {
        *left = left.checked_sub(1)?;
        Some(match (self, other) {
            (Value::None, Value::None) | (Value::Forgotten, Value::Forgotten) | (Value::Sealed, Value::Sealed) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Int(a), Value::Int(b))
            | (Value::Time(a), Value::Time(b))
            | (Value::Duration(a), Value::Duration(b)) => a == b,
            (Value::Date(a), Value::Date(b)) => a == b,
            (Value::TimeOfDay(a), Value::TimeOfDay(b)) => a == b,
            (Value::Zoned(a), Value::Zoned(b)) => a == b,
            (Value::Zone(a), Value::Zone(b)) => a == b,
            (Value::Bytes(a), Value::Bytes(b)) => same_bytes(a, b, left)?,
            (Value::Fixed(a), Value::Fixed(b)) => a == b,
            (Value::Decimal(a), Value::Decimal(b)) => a == b,
            (Value::Float(a), Value::Float(b)) => a == b,
            (Value::Text(a), Value::Text(b)) => same_bytes(a.as_bytes(), b.as_bytes(), left)?,
            (Value::Tag(a), Value::Tag(b)) => a == b,
            (Value::Held(a), Value::Held(b)) => {
                Held::ptr_eq(a, b) || (a.tag() == b.tag() && all_same(a.values().iter(), b.values().iter(), left)?)
            }
            (Value::Id(a), Value::Id(b)) => a == b,
            (Value::Money { amount: a, currency: x }, Value::Money { amount: b, currency: y }) => a == b && x == y,
            (Value::Tuple(a), Value::Tuple(b)) => Arc::ptr_eq(a, b) || all_same(a.iter(), b.iter(), left)?,
            (Value::List(a), Value::List(b)) => a.same(b) || all_same(a.iter(), b.iter(), left)?,
            (Value::Rec(a), Value::Rec(b)) => {
                Rec::ptr_eq(a, b) || (*a.shape() == *b.shape() && all_same(a.values().iter(), b.values().iter(), left)?)
            }
            (Value::Map(a), Value::Map(b)) if a.same(b) => true,
            (Value::Map(a), Value::Map(b)) => {
                all_same(a.iter().map(|(key, _)| key.value()), b.iter().map(|(key, _)| key.value()), left)?
                    && all_same(a.iter().map(|(_, item)| item), b.iter().map(|(_, item)| item), left)?
            }
            (Value::Set(a), Value::Set(b)) if a.same(b) => true,
            (Value::Set(a), Value::Set(b)) => {
                all_same(a.iter().map(|(key, ())| key.value()), b.iter().map(|(key, ())| key.value()), left)?
            }
            (Value::Some(a), Value::Some(b)) | (Value::Ok(a), Value::Ok(b)) | (Value::Err(a), Value::Err(b)) => {
                Arc::ptr_eq(a, b) || a.equal(b, left)?
            }
            (Value::Personal(a), Value::Personal(b)) => {
                a.subject == b.subject && a.until == b.until && a.value.equal(&b.value, left)?
            }
            (Value::Locked(a), Value::Locked(b)) => a == b,
            _ => false,
        })
    }

    /// Whether two values are one and the same, which makes them equal without reading what they hold: a record, a list,
    /// or anything else that holds values is the same as another when both are the one thing, as a row a write did not
    /// touch is in the list before it and in the list after; and a value that holds none when the two are equal. Two
    /// that are not the same may still be equal, as a row made again with what it held is.
    #[must_use]
    pub fn same(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Rec(a), Value::Rec(b)) => Rec::ptr_eq(a, b),
            (Value::Held(a), Value::Held(b)) => Held::ptr_eq(a, b),
            (Value::Tuple(a), Value::Tuple(b)) => Arc::ptr_eq(a, b),
            (Value::List(a), Value::List(b)) => a.same(b),
            (Value::Map(a), Value::Map(b)) => a.same(b),
            (Value::Set(a), Value::Set(b)) => a.same(b),
            (Value::Some(a), Value::Some(b)) | (Value::Ok(a), Value::Ok(b)) | (Value::Err(a), Value::Err(b)) => {
                Arc::ptr_eq(a, b) || a.same(b)
            }
            (Value::Personal(a), Value::Personal(b)) => Arc::ptr_eq(a, b),
            (Value::Locked(a), Value::Locked(b)) => Arc::ptr_eq(a, b),
            (Value::Func(a), Value::Func(b)) => Arc::ptr_eq(a, b),
            (Value::Bytes(a), Value::Bytes(b)) => Arc::ptr_eq(a, b) || (a.len() <= SAME_BYTES && a == b),
            (Value::Text(a), Value::Text(b)) => {
                a.len() == b.len() && (a.as_ptr() == b.as_ptr() || (a.len() <= SAME_BYTES && a == b))
            }
            // What holds nothing is compared as it is, at the cost of a few bytes.
            (a, b) => !a.holds_values() && !b.holds_values() && a == b,
        }
    }

    // Whether a value is of a kind that holds others, or bytes of any length.
    fn holds_values(&self) -> bool {
        self.holds_others() || matches!(self, Value::Locked(_) | Value::Func(_) | Value::Bytes(_) | Value::Text(_))
    }

    // Whether a value is of a kind that holds other values, which `map_changed` looks into.
    fn holds_others(&self) -> bool {
        matches!(
            self,
            Value::Rec(_)
                | Value::Held(_)
                | Value::Tuple(_)
                | Value::List(_)
                | Value::Map(_)
                | Value::Set(_)
                | Value::Some(_)
                | Value::Ok(_)
                | Value::Err(_)
                | Value::Personal(_)
        )
    }

    /// A text.
    #[must_use]
    pub fn text(text: impl Into<Text>) -> Value {
        Value::Text(text.into())
    }

    /// The items of a list, and none of anything else.
    #[must_use]
    pub fn items(&self) -> &List {
        match self {
            Value::List(items) => items,
            _ => List::empty(),
        }
    }

    /// A field of a record, or nothing: of a value that is not a record, so fields can be read in a chain.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&Value> {
        match self {
            Value::Rec(rec) => rec.get(name),
            _ => None,
        }
    }

    /// The name of a tag, and the values it holds, none of one that is a name alone; none of a value that is no tag.
    #[must_use]
    pub fn tag(&self) -> Option<(&Arc<str>, &[Value])> {
        match self {
            Value::Tag(name) => Some((name, &[])),
            Value::Held(held) => Some((held.tag(), held.values())),
            _ => None,
        }
    }

    /// The value a person's value holds, and any other value as it is.
    #[must_use]
    pub fn reveal(&self) -> &Value {
        match self {
            Value::Personal(personal) => &personal.value,
            other => other,
        }
    }

    /// Whether a condition takes the value as true: `true`, and any value but `false`, `none`, and `forgotten`.
    #[must_use]
    pub fn is_truthy(&self) -> bool {
        !matches!(self, Value::Bool(false) | Value::None | Value::Forgotten)
    }

    /// How many levels the value nests: each list, record, tuple, map, set, `some`, `ok`, `err`, tag that holds values,
    /// function, and person's value is one, and so is what holds nothing.
    #[must_use]
    pub fn depth(&self) -> usize {
        self.depth_within(&mut { usize::MAX }).unwrap_or(usize::MAX)
    }

    /// How many levels the value nests, each value it reads to find it taken from `left`; none when there are more of
    /// them than that. A record keeps its own, and so does a tag that holds values, so this reads no further than the
    /// first of them it meets that were asked before.
    pub fn depth_within(&self, left: &mut usize) -> Option<usize> {
        *left = left.checked_sub(1)?;
        Some(
            1 + match self {
                Value::Rec(rec) => return rec.depth_within(left),
                Value::Held(held) => return held.depth_within(left),
                Value::List(items) => deepest(items.iter(), left)?,
                Value::Tuple(items) => deepest(items.iter(), left)?,
                Value::Map(map) => deepest(map.iter().flat_map(|(key, item)| [key.value(), item]), left)?,
                Value::Set(set) => deepest(set.iter().map(|(key, ())| key.value()), left)?,
                Value::Some(inner) | Value::Ok(inner) | Value::Err(inner) => inner.depth_within(left)?,
                Value::Personal(personal) => deepest([&personal.subject, &personal.value], left)?,
                Value::Locked(locked) => locked.subject.depth_within(left)?,
                Value::Func(func) => return Some(func.depth()),
                _ => 0,
            },
        )
    }

    /// Whether it is a map or a set. One of the state holds no row, so nothing of a person's, and what the world does with
    /// a write of it does not read the entries that did not change.
    #[must_use]
    pub fn is_table(&self) -> bool {
        matches!(self, Value::Map(_) | Value::Set(_))
    }

    /// The value with each value it holds, in a list, a record, a tag, `some`, `ok`, `err`, or a person's value, given to
    /// `change`, in one walk; a value that holds none is itself.
    #[must_use]
    pub fn map_children(self, change: &mut impl FnMut(Value) -> Value) -> Value {
        match self {
            Value::List(items) => Value::List(items.iter().cloned().map(&mut *change).collect()),
            Value::Rec(rec) => {
                let values: Vec<Value> = rec.values().iter().cloned().map(&mut *change).collect();
                Value::Rec(rec.with_values(values.into_iter()))
            }
            Value::Held(held) => {
                let values: Vec<Value> = held.values().iter().cloned().map(&mut *change).collect();
                Value::Held(held.with_values(values.into_iter()))
            }
            Value::Tuple(items) => Value::Tuple(items.iter().cloned().map(&mut *change).collect()),
            // A key stays one: what `change` makes of it that is none is not taken.
            Value::Map(map) => Value::Map(map_of(
                map.iter()
                    .map(|(key, item)| {
                        let key = Key::of(change(key.value().clone())).unwrap_or_else(|| key.clone());
                        (key, change(item.clone()))
                    })
                    .collect(),
            )),
            Value::Set(set) => Value::Set(set_of(
                set.iter()
                    .map(|(key, ())| Key::of(change(key.value().clone())).unwrap_or_else(|| key.clone()))
                    .collect(),
            )),
            Value::Some(inner) => Value::Some(Arc::new(change(Arc::unwrap_or_clone(inner)))),
            Value::Ok(inner) => Value::Ok(Arc::new(change(Arc::unwrap_or_clone(inner)))),
            Value::Err(inner) => Value::Err(Arc::new(change(Arc::unwrap_or_clone(inner)))),
            Value::Personal(personal) => {
                let personal = Arc::unwrap_or_clone(personal);
                Value::Personal(Arc::new(Personal { value: change(personal.value), ..personal }))
            }
            other => other,
        }
    }

    /// The value with each value it holds, in a list, a record, a tag, `some`, `ok`, `err`, or a person's value, changed as
    /// `change` says, or none when `change` changes none of them: what it did not change is shared with this value, and a
    /// list is changed at the rows that change (`List::set_each`).
    #[must_use]
    pub fn map_changed(&self, change: &mut impl FnMut(&Value) -> Option<Value>) -> Option<Value> {
        // The values of what holds a few in order, with those that change, or none when none does.
        fn few(values: &[Value], change: &mut impl FnMut(&Value) -> Option<Value>) -> Option<Vec<Value>> {
            let mut out: Option<Vec<Value>> = None;
            for (at, child) in values.iter().enumerate() {
                if let Some(next) = change(child) {
                    out.get_or_insert_with(|| values.to_vec())[at] = next;
                }
            }
            out
        }
        match self {
            Value::List(items) => {
                let mut changed: Vec<(Slot, Value)> = Vec::new();
                for (slot, item) in items.rows() {
                    if let Some(next) = change(item) {
                        changed.push((slot, next));
                    }
                }
                if changed.is_empty() {
                    return None;
                }
                Some(Value::List(items.clone().set_each(changed)))
            }
            Value::Rec(rec) => few(rec.values(), change).map(|values| Value::Rec(rec.with_values(values.into_iter()))),
            Value::Held(held) => {
                few(held.values(), change).map(|values| Value::Held(held.with_values(values.into_iter())))
            }
            Value::Tuple(items) => few(items, change).map(|values| Value::Tuple(values.into())),
            Value::Map(map) => {
                let (mut next, mut keys) = (map.clone(), Vec::new());
                let mut any = false;
                for (key, item) in map {
                    if let Some(changed) = change(item) {
                        next = next.insert(key.clone(), changed);
                        any = true;
                    }
                    if let Some(changed) = change(key.value()).and_then(Key::of) {
                        keys.push((key, changed));
                    }
                }
                if keys.is_empty() {
                    return any.then_some(Value::Map(next));
                }
                // A map whose keys change is made again: one may take the place another leaves.
                let mut keys = keys.into_iter().peekable();
                let entries = next.iter().map(|(key, item)| {
                    let key = keys.next_if(|(was, _)| *was == key).map_or_else(|| key.clone(), |(_, now)| now);
                    (key, item.clone())
                });
                Some(Value::Map(map_of(entries.collect())))
            }
            Value::Set(set) => {
                let mut keys: Option<Vec<Key>> = None;
                for (at, (key, ())) in set.iter().enumerate() {
                    if let Some(next) = change(key.value()).and_then(Key::of) {
                        keys.get_or_insert_with(|| set.iter().map(|(key, ())| key.clone()).collect())[at] = next;
                    }
                }
                keys.map(|keys| Value::Set(set_of(keys)))
            }
            Value::Some(inner) => change(inner).map(|next| Value::Some(Arc::new(next))),
            Value::Ok(inner) => change(inner).map(|next| Value::Ok(Arc::new(next))),
            Value::Err(inner) => change(inner).map(|next| Value::Err(Arc::new(next))),
            Value::Personal(personal) => change(&personal.value).map(|next| {
                Value::Personal(Arc::new(Personal {
                    subject: personal.subject.clone(),
                    value: next,
                    until: personal.until,
                    readers: personal.readers.clone(),
                }))
            }),
            _ => None,
        }
    }

    /// Each value `rule` gives another for becomes that other: this value itself, and every value it holds, however
    /// deep. What is put in a value's place is not looked into. Whether one changed. The value is read once: what
    /// nothing else holds is changed in its own memory, and what something else holds too is made again only where
    /// a value in it changes (`made_all`), so the other keeps what it had and what does not change stays shared. A
    /// map, a set, and a tag are made again as `map_changed` makes them.
    #[inline]
    pub fn change_all(&mut self, rule: &impl Fn(&Value) -> Option<Value>) -> bool {
        match rule(self) {
            Some(next) => {
                *self = next;
                true
            }
            // Most values hold no other, and are done with here.
            None => self.holds_others() && self.change_held(rule),
        }
    }

    // What `change_all` does to the values this one holds.
    fn change_held(&mut self, rule: &impl Fn(&Value) -> Option<Value>) -> bool {
        let each = |values: &mut [Value]| values.iter_mut().fold(false, |any, value| value.change_all(rule) | any);
        let own = match self {
            Value::List(items) => return items.change(None, rule),
            Value::Rec(rec) => rec.change_own(each),
            Value::Tuple(items) => Arc::get_mut(items).map(each),
            Value::Some(inner) | Value::Ok(inner) | Value::Err(inner) => {
                Arc::get_mut(inner).map(|inner| inner.change_all(rule))
            }
            Value::Personal(personal) => Arc::get_mut(personal).map(|personal| personal.value.change_all(rule)),
            _ => None,
        };
        own.unwrap_or_else(|| {
            let made = self.map_changed(&mut |child| child.made_all(rule));
            made.map(|made| *self = made).is_some()
        })
    }

    /// The value made of this one with each value `rule` gives another for as that other, as `change_all` changes
    /// it, and none when nothing in it changes. This value keeps what it holds, and the one made shares with it what
    /// does not change.
    #[inline]
    #[must_use]
    pub fn made_all(&self, rule: &impl Fn(&Value) -> Option<Value>) -> Option<Value> {
        match rule(self) {
            None if self.holds_others() => self.map_changed(&mut |child| child.made_all(rule)),
            made => made,
        }
    }

    /// Whether the value, or a value it holds, in a list, a record, a tag, `some`, `ok`, `err`, or a person's value, is one
    /// `test` holds of.
    #[must_use]
    pub fn any(&self, test: &impl Fn(&Value) -> bool) -> bool {
        if test(self) {
            return true;
        }
        match self {
            Value::List(items) => items.iter().any(|child| child.any(test)),
            Value::Rec(rec) => rec.values().iter().any(|child| child.any(test)),
            Value::Held(held) => held.values().iter().any(|child| child.any(test)),
            Value::Tuple(items) => items.iter().any(|child| child.any(test)),
            Value::Map(map) => map.iter().any(|(key, child)| key.value().any(test) || child.any(test)),
            Value::Set(set) => set.iter().any(|(key, ())| key.value().any(test)),
            Value::Some(inner) | Value::Ok(inner) | Value::Err(inner) => inner.any(test),
            Value::Personal(personal) => personal.value.any(test),
            _ => false,
        }
    }

    /// Goes through the value and what it holds, each before what is in it, which is gone through where `visit` says so.
    /// What a map and a set are found by holds nothing, and is no one's.
    pub fn each(&self, visit: &mut impl FnMut(&Value) -> bool) {
        if !visit(self) {
            return;
        }
        match self {
            Value::List(items) => items.iter().for_each(|child| child.each(visit)),
            Value::Rec(rec) => rec.values().iter().for_each(|child| child.each(visit)),
            Value::Held(held) => held.values().iter().for_each(|child| child.each(visit)),
            Value::Tuple(items) => items.iter().for_each(|child| child.each(visit)),
            Value::Map(map) => map.iter().for_each(|(_, child)| child.each(visit)),
            Value::Some(inner) | Value::Ok(inner) | Value::Err(inner) => inner.each(visit),
            Value::Personal(personal) => personal.value.each(visit),
            _ => {}
        }
    }

    /// Whether the value holds a record with a field of that name.
    #[must_use]
    pub fn has_field(&self, name: &str) -> bool {
        self.any(&|item| matches!(item, Value::Rec(rec) if rec.shape().position(name).is_some()))
    }

    /// An `Id` as its 32 hex digits, small: the key it is kept under, and how `skelpy call` and a screen's address
    /// write it. Any other value as `show` says it.
    #[must_use]
    pub fn key(&self) -> String {
        match self {
            Value::Id(bytes) => hex(bytes),
            other => other.show(),
        }
    }

    /// What the value is, said as a program says a kind: `Int`, `Money[eur]`, `List`, `Order`, as a mistake about a
    /// value that came from outside says it.
    #[must_use]
    pub fn kind_name(&self) -> String {
        match self {
            Value::Int(_) => "Int".to_string(),
            Value::Fixed(n) => n.width().name().to_string(),
            Value::Decimal(_) => "Decimal".to_string(),
            Value::Float(_) => "Float".to_string(),
            Value::Text(_) => "Text".to_string(),
            Value::Bool(_) => "Bool".to_string(),
            Value::Id(_) => "Id".to_string(),
            Value::Money { currency, .. } => format!("Money[{}]", currency.as_str().to_ascii_lowercase()),
            Value::Time(_) => "Time".to_string(),
            Value::Duration(_) => "Duration".to_string(),
            Value::Date(_) => "Date".to_string(),
            Value::TimeOfDay(_) => "TimeOfDay".to_string(),
            Value::Zoned(_) => "Zoned".to_string(),
            Value::Zone(_) => "Zone".to_string(),
            Value::Bytes(_) => "Bytes".to_string(),
            Value::Tuple(items) => {
                format!("({})", items.iter().map(Value::kind_name).collect::<Vec<_>>().join(", "))
            }
            Value::Map(_) => "Map".to_string(),
            Value::Set(_) => "Set".to_string(),
            Value::List(_) => "List".to_string(),
            Value::Rec(rec) => rec.ty().as_ref().map_or_else(|| "a record".to_string(), |(name, _)| name.to_string()),
            Value::Tag(name) => name.to_string(),
            Value::Held(held) => held.tag().to_string(),
            Value::None => "none".to_string(),
            Value::Some(_) => "some".to_string(),
            Value::Ok(_) => "ok".to_string(),
            Value::Err(_) => "err".to_string(),
            Value::Personal(personal) => format!("personal {}", personal.value.kind_name()),
            Value::Forgotten => "forgotten".to_string(),
            Value::Sealed => "sealed".to_string(),
            Value::Locked(_) => "locked".to_string(),
            Value::Func(_) => "a function".to_string(),
        }
    }

    /// Whether the value holds what only the server makes, a person's mark, `forgotten`, or `sealed`, which a value
    /// from outside never holds.
    #[must_use]
    pub fn made_by_server(&self) -> bool {
        self.any(&|item| matches!(item, Value::Personal(_) | Value::Forgotten | Value::Sealed))
    }

    /// The value as a word, as `skelpy call` and a gate say what a call gave: nothing for none, an amount of money in
    /// its smallest units, and anything else as it is shown.
    #[must_use]
    pub fn result_text(&self) -> String {
        match self.reveal() {
            Value::None => String::new(),
            Value::Money { amount, .. } => amount.to_string(),
            other => other.show(),
        }
    }

    /// The value as a program shows it in a text.
    #[must_use]
    pub fn show(&self) -> String {
        let mut out = String::new();
        self.show_to(&mut out, usize::MAX);
        out
    }

    /// The value as a page shows it in a text or an attribute, written after `out`: a text as it is, none and what was
    /// forgotten as nothing, `some` as what it holds, and any other as a program shows it.
    pub fn write_shown(&self, out: &mut String) {
        match self {
            Value::Text(text) => out.push_str(text),
            Value::None | Value::Forgotten => {}
            Value::Some(inner) => inner.write_shown(out),
            other => out.push_str(&other.show()),
        }
    }

    /// The value as a program shows it, put after a text that is to hold no more bytes than `most`: whether it does. What
    /// would go past it is not worked out, so a value that holds one many times over costs what is shown.
    pub fn show_to(&self, out: &mut String, most: usize) -> bool {
        self.put(out, most, None)
    }

    /// The value as a line of a program writes it, a text between its quotes and a record after its name, cut once it is
    /// longer than `most` bytes.
    #[must_use]
    pub fn written(&self, most: usize) -> String {
        self.written_by(most, &|_| Vec::new())
    }

    /// As `written`, the fields of each record in the order that its kind declares them.
    #[must_use]
    pub fn written_by(&self, most: usize, declared: Declared<'_>) -> String {
        let mut out = String::new();
        if !self.put(&mut out, most, Some(declared)) {
            let cut = (0..=most.min(out.len())).rev().find(|at| out.is_char_boundary(*at)).unwrap_or(0);
            out.truncate(cut);
            out.push_str("...");
        }
        out
    }

    // The value put after a text as a program writes it, when that is not how it is shown: whether it was.
    fn put_as_literal(&self, out: &mut String) -> bool {
        match self {
            // One that is whole is written with its point, which says that it is no `Int`.
            Value::Float(n) => {
                let shown = n.show();
                let whole = shown.bytes().all(|b| b.is_ascii_digit() || b == b'-');
                out.push_str(&shown);
                out.push_str(if whole { ".0" } else { "" });
            }
            Value::Text(text) => out.push_str(&quoted(text)),
            // An amount is written in the smallest part of its currency.
            Value::Money { amount, currency } => {
                let _ = write!(out, "{amount} {}", currency.to_string().to_lowercase());
            }
            Value::Duration(ms) => out.push_str(&time::write_duration_by_units(*ms)),
            Value::Date(day) => {
                let (year, month, day) = day.parts();
                let _ = write!(out, "Date.of({year}, {month}, {day})");
            }
            Value::TimeOfDay(time) => out.push_str(&quoted(&time.show())),
            Value::Zone(zone) => out.push_str(&quoted(&zone.name())),
            // A long one, as a hash, is read and compared in hex.
            Value::Bytes(bytes) if bytes.len() <= FEW_BYTES => {
                let each: Vec<String> = bytes.iter().map(|byte| format!("0x{byte:02x}")).collect();
                let _ = write!(out, "Bytes.of([{}])", each.join(", "));
            }
            _ => return false,
        }
        true
    }

    // The value put after a text, as it is shown, or as a program writes it, when it is given the fields that a kind
    // declares: whether it is within `most`.
    fn put(&self, out: &mut String, most: usize, written: Option<Declared<'_>>) -> bool {
        if written.is_some() && self.put_as_literal(out) {
            return out.len() <= most;
        }
        match self {
            Value::Int(n) => {
                let _ = write!(out, "{n}");
            }
            Value::Fixed(n) => out.push_str(&n.show()),
            Value::Decimal(n) => out.push_str(&n.show()),
            Value::Float(n) => out.push_str(&n.show()),
            Value::Text(text) => out.push_str(text),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Value::Money { amount, currency } => {
                let shown = currency.write(*amount);
                let (sign, size) = shown.strip_prefix('-').map_or(("", &*shown), |size| ("-", size));
                let _ = write!(out, "{sign}{currency} {size}");
            }
            Value::Id(bytes) => out.push_str(&hex(bytes)),
            Value::Time(at) => out.push_str(&iso_instant(*at)),
            Value::Duration(ms) => out.push_str(&time::show_duration(*ms)),
            Value::Date(day) => out.push_str(&day.show()),
            Value::TimeOfDay(time) => out.push_str(&time.show()),
            Value::Zoned(at) => out.push_str(&at.show()),
            Value::Zone(zone) => out.push_str(&zone.name()),
            Value::Bytes(bytes) => out.push_str(&hex(bytes)),
            Value::None => out.push_str("none"),
            Value::Forgotten => out.push_str("forgotten"),
            Value::Sealed | Value::Locked(_) => {}
            // A tag of a module, `orders.Paid`, is shown as its own name.
            Value::Tag(name) => out.push_str(own_name(name)),
            Value::Held(held) => {
                out.push_str(own_name(held.tag()));
                return within(("(", ")"), held.values().iter().map(|item| (None, item)), out, most, written);
            }
            Value::Personal(personal) => return personal.value.put(out, most, written),
            Value::Some(inner) => return within(("some(", ")"), std::iter::once((None, &**inner)), out, most, written),
            Value::Ok(inner) => return within(("ok(", ")"), std::iter::once((None, &**inner)), out, most, written),
            Value::Err(inner) => return within(("err(", ")"), std::iter::once((None, &**inner)), out, most, written),
            Value::Tuple(items) => {
                return within(("(", ")"), items.iter().map(|item| (None, item)), out, most, written);
            }
            Value::List(items) => return within(("[", "]"), items.iter().map(|item| (None, item)), out, most, written),
            Value::Set(set) => {
                let signs = if written.is_some() { ("Set.of([", "])") } else { ("{", "}") };
                return within(signs, set.iter().map(|(key, ())| (None, key.value())), out, most, written);
            }
            Value::Rec(rec) if let (Some(declared), Some((name, _))) = (written, rec.ty()) => {
                let order = declared(name);
                let place = |field: &str| order.iter().position(|one| one == field).unwrap_or(usize::MAX);
                let mut fields: Vec<_> = rec.iter().map(|(name, item)| (Some(&**name), item)).collect();
                fields.sort_by_key(|(field, _)| place(field.unwrap_or_default()));
                out.push_str(own_name(name));
                out.push(' ');
                return within(("{ ", " }"), fields.into_iter(), out, most, written);
            }
            Value::Rec(rec) => {
                return within(("{ ", " }"), rec.iter().map(|(name, item)| (Some(&**name), item)), out, most, written);
            }
            Value::Map(map) if map.is_empty() => out.push_str("[:]"),
            Value::Map(map) => {
                out.push('[');
                for (n, (key, item)) in map.iter().enumerate() {
                    if n > 0 {
                        out.push_str(", ");
                    }
                    if !key.value().put(out, most, written) {
                        return false;
                    }
                    out.push_str(": ");
                    if !item.put(out, most, written) {
                        return false;
                    }
                }
                out.push(']');
            }
            Value::Func(_) => out.push_str("a function"),
        }
        out.len() <= most
    }

    /// The value a person types for a kind besides `Text`, in an input of a page or as a word of a command: a number as a
    /// program writes one, `true` or `false`, bytes in hex, and a kind of time as `typed_form` says it. None for a text
    /// that is not one, and for a kind no one types.
    #[must_use]
    pub fn typed(kind: &str, text: &str) -> Option<Value> {
        match kind {
            "Bool" => match text {
                "true" => Some(Value::Bool(true)),
                "false" => Some(Value::Bool(false)),
                _ => None,
            },
            "Date" => Date::parse(text).map(Value::Date),
            "Duration" => time::parse_duration(text).map(Value::Duration),
            "Time" => read_time(text).map(Value::Time),
            "TimeOfDay" => TimeOfDay::parse(text).map(Value::TimeOfDay),
            "Zoned" => Zoned::parse(text).map(Value::Zoned),
            "Zone" => Zone::of(text).map(Value::Zone),
            "Bytes" => unhex(text).map(|bytes| Value::Bytes(bytes.into())),
            _ => Number::of(kind)?.parse(text),
        }
    }

    /// How a kind that is typed is written, as a mistake says it: `a day of the calendar, 2026-12-25`. None of a number, a
    /// `Bool`, and a kind no one types.
    #[must_use]
    pub fn typed_form(kind: &str) -> Option<&'static str> {
        Some(match kind {
            "Time" => "a time with its zone, 2026-12-25T09:30:00Z",
            "Duration" => "a length of time by its units, 1h 30min",
            "Date" => "a day of the calendar, 2026-12-25",
            "TimeOfDay" => "a time of day, 09:30",
            "Zoned" => "a time in a zone, 2026-12-25T09:30:00+01:00 Europe/Rome",
            "Zone" => "a time zone, Europe/Rome",
            "Bytes" => "bytes in hex, 00ff",
            _ => return None,
        })
    }

    /// The tag of an enum that a text names, by the name it is shown with: `Open` for `orders.Open`.
    #[must_use]
    pub fn tag_of<'t>(tags: impl IntoIterator<Item = &'t str>, text: &str) -> Option<Value> {
        let found = tags.into_iter().find(|tag| own_name(tag) == text)?;
        Some(Value::Tag(found.into()))
    }

    // What each byte is as a hex digit, in small letters or capitals, and sixteen for a byte that is none.
    const HEX: [u8; 256] = {
        let mut digits = [16; 256];
        let mut at: u8 = 0;
        while at < 16 {
            digits[b"0123456789abcdef"[at as usize] as usize] = at;
            digits[b"0123456789ABCDEF"[at as usize] as usize] = at;
            at += 1;
        }
        digits
    };

    /// The `Id` that 32 hex digits write, in small letters or capitals, or none for a text that is not them.
    #[must_use]
    pub fn id_of_hex(text: &str) -> Option<Value> {
        if text.len() != 32 {
            return None;
        }
        let mut bytes = [0; 16];
        let mut all = 0;
        for (byte, pair) in bytes.iter_mut().zip(text.as_bytes().chunks_exact(2)) {
            let (high, low) = (Self::HEX[usize::from(pair[0])], Self::HEX[usize::from(pair[1])]);
            *byte = high << 4 | low & 15;
            all |= high | low;
        }
        // No digit is above fifteen, and what is no digit is.
        (all < 16).then_some(Value::Id(bytes))
    }

    /// The `Id` that a uuid writes, `8-4-4-4-12` hex digits, or none for a text that is not one.
    #[must_use]
    pub fn id_of_uuid(text: &str) -> Option<Value> {
        let groups = [8, 4, 4, 4, 12];
        if !text.split('-').map(str::len).eq(groups) {
            return None;
        }
        Value::id_of_hex(&text.replace('-', ""))
    }

    /// An `Id` as a person reads it: eight characters of its last forty bits, in two groups, `7KQH-3MZP`. It is to
    /// read, and does not name a row: two identities may share it. None of a value that is not an `Id`.
    #[must_use]
    pub fn short(&self) -> Option<String> {
        let Value::Id(bytes) = self else { return None };
        let bits = bytes[11..].iter().fold(0u64, |bits, byte| (bits << 8) | u64::from(*byte));
        let letters: String = (0..8).rev().map(|i| char::from(SHORT[((bits >> (i * 5)) & 31) as usize])).collect();
        Some(format!("{}-{}", &letters[..4], &letters[4..]))
    }

    /// The `n`th identity a seed hands out, the same in every build (docs/spec/seed.md): a world read back from its log
    /// goes on with the same ones as the world that wrote it.
    #[must_use]
    pub fn seeded_id(seed: u32, n: u32) -> Value {
        let mut state = (seed ^ 0x9E37_79B9).wrapping_mul(2_654_435_761) ^ n.wrapping_add(1).wrapping_mul(0x85EB_CA6B);
        if state == 0 {
            state = 1;
        }
        let mut bytes = [0; 16];
        for chunk in bytes.chunks_mut(4) {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            chunk.copy_from_slice(&state.to_be_bytes());
        }
        Value::Id(bytes)
    }
}

/// The bytes hex digits say, two for each byte; none when they are not hex.
#[must_use]
pub fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len()).step_by(2).map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok()).collect()
}

/// Bytes as hex digits, two small ones for each byte.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    // The digits are written where they go, two at a time: an `Id` is said so wherever a row is named.
    let mut out = vec![0; bytes.len() * 2];
    for (pair, byte) in out.chunks_exact_mut(2).zip(bytes) {
        pair[0] = DIGITS[usize::from(byte >> 4)];
        pair[1] = DIGITS[usize::from(byte & 0xf)];
    }
    String::from_utf8(out).unwrap_or_default()
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/// The letters of base64 for an address or a file's name, where `+` and `/` mean something else.
const BASE64_URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn encode_with(bytes: &[u8], letters: &[u8; 64], padded: bool) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(chunk.get(1).copied().unwrap_or(0)) << 8)
            | u32::from(chunk.get(2).copied().unwrap_or(0));
        for at in 0..4 {
            if at <= chunk.len() {
                out.push(char::from(letters[((n >> (18 - 6 * at)) & 63) as usize]));
            } else if padded {
                out.push('=');
            }
        }
    }
    out
}

// One text for each: what does not write back the same, as a text cut short or without its padding, is not read.
fn decode_with(text: &str, letters: &[u8; 64], padded: bool) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut bits) = (0u32, 0);
    for c in text.bytes().filter(|c| *c != b'=') {
        let value = u32::try_from(letters.iter().position(|letter| *letter == c)?).ok()?;
        held = (held << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((held >> bits) & 0xff).ok()?);
        }
    }
    (encode_with(&out, letters, padded) == text).then_some(out)
}

/// Bytes in base64, with its padding.
#[must_use]
pub fn base64(bytes: &[u8]) -> String {
    encode_with(bytes, BASE64, true)
}

/// The bytes of base64; none when it is not base64.
#[must_use]
pub fn unbase64(text: &str) -> Option<Vec<u8>> {
    decode_with(text, BASE64, true)
}

/// Bytes in the base64 of addresses, `-` and `_` for `+` and `/`, without padding.
#[must_use]
pub fn base64_url(bytes: &[u8]) -> String {
    encode_with(bytes, BASE64_URL, false)
}

/// The bytes of the base64 of addresses; none when it is not that.
#[must_use]
pub fn unbase64_url(text: &str) -> Option<Vec<u8>> {
    decode_with(text, BASE64_URL, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Two values are the same when they are one thing, or hold nothing and are equal: told without reading them.
    #[test]
    fn the_same_value_is_told_without_reading_what_it_holds() {
        let row = |n: i64| Value::Rec(Rec::sorted(vec![("n".into(), Value::Int(n))]));
        let held = row(1);
        assert!(held.same(&held.clone()) && !held.same(&row(1)) && held == row(1));
        let list = Value::List((0..100).map(row).collect());
        assert!(list.same(&list.clone()) && !list.same(&Value::List((0..100).map(row).collect())));
        let some = Value::Some(Arc::new(held.clone()));
        assert!(some.same(&Value::Some(Arc::new(held.clone()))) && !some.same(&Value::Some(Arc::new(row(1)))));
        // What holds nothing is the same as its equal, and a short text too, but not a long one made twice.
        assert!(Value::Int(4).same(&Value::Int(4)) && !Value::Int(4).same(&Value::Int(5)));
        assert!(Value::None.same(&Value::None) && !Value::None.same(&Value::Int(0)));
        assert!(Value::text("tea").same(&Value::text("tea")) && !Value::text("tea").same(&Value::text("sea")));
        let long = Value::text("a".repeat(200));
        assert!(long.same(&long.clone()) && !long.same(&Value::text("a".repeat(200))));
        assert!(!Value::Int(1).same(&Value::text("1")));
    }

    #[test]
    fn base64_goes_there_and_back() {
        for text in ["", "f", "fo", "foo", "foob", "fooba", "foobar"] {
            assert_eq!(unbase64(&base64(text.as_bytes())).as_deref(), Some(text.as_bytes()));
        }
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(b"fo"), "Zm8=");
        // Each has one text: what is cut short, is not padded, or ends in bits that are nobody's is not read.
        for text in ["Zm8", "Zm9=", "Z", "Zg=", "Zg===", "=Zg=", "Zg==Zg==", "Zm 8="] {
            assert_eq!(unbase64(text), None, "{text}");
        }
        assert_eq!(unbase64_url("Zm8").as_deref(), Some(&b"fo"[..]));
        assert_eq!((unbase64_url("Zm8="), unbase64_url("Zm9")), (None, None));
    }

    fn rec(fields: &[(&str, Value)]) -> Value {
        Value::Rec(Rec::sorted(fields.iter().map(|(key, value)| ((*key).into(), value.clone())).collect()))
    }

    #[test]
    fn a_value_is_three_words() {
        // What a value holds beyond them is shared, so a list of values is a list of three words each.
        assert!(std::mem::size_of::<Value>() <= 24);
    }

    #[test]
    fn a_value_is_shown_as_a_program_shows_it() {
        assert_eq!(
            Value::Money { amount: -1205, currency: Currency::of("EUR").expect("a currency") }.show(),
            "-EUR 12.05"
        );
        assert_eq!(
            Value::Money { amount: i64::MIN, currency: Currency::of("EUR").expect("a currency") }.show(),
            "-EUR 92233720368547758.08"
        );
        assert_eq!(Value::Tag("orders.Paid".into()).show(), "Paid");
        assert_eq!(rec(&[("b", Value::Int(2)), ("a", Value::text("x"))]).show(), "{ a: x, b: 2 }");
        assert_eq!(
            Value::Some(Arc::new(Value::List(vec![Value::Bool(true), Value::None].into()))).show(),
            "some([true, none])"
        );
    }

    #[test]
    fn a_person_s_value_is_equal_whoever_reads_it() {
        let personal = |readers| {
            Value::Personal(Arc::new(Personal {
                subject: Value::Id([1; 16]),
                value: Value::text("x"),
                until: None,
                readers,
            }))
        };
        assert_eq!(personal(vec![]), personal(vec![Value::Id([2; 16])]));
        assert_ne!(Value::Int(7), Value::text("7"));
    }

    #[test]
    fn an_id_is_written_in_hex_and_short() {
        let id = Value::id_of_hex("0123456789ABCDEF0123456789abcdef").unwrap();
        assert_eq!(id.key(), "0123456789abcdef0123456789abcdef");
        assert_eq!(Value::id_of_hex("0123"), None);
        // Every byte is read back from how it is written.
        for byte in 0..=u8::MAX {
            let id = Value::Id([byte; 16]);
            assert_eq!(Value::id_of_hex(&id.key()), Some(id));
        }
        // What is no digit makes it no `Id`, wherever it stands: the signs beside the digits and the letters in the
        // order of the bytes, and a letter of two bytes.
        for wrong in ["g", "G", "/", ":", "@", "`", " ", "-"] {
            for at in [0, 1, 16, 30, 31] {
                let mut text = id.key();
                text.replace_range(at..=at, wrong);
                assert_eq!(Value::id_of_hex(&text), None, "{text}");
            }
        }
        assert_eq!(Value::id_of_hex("0123456789abcdef0123456789abcd\u{e9}"), None);
        assert_eq!(Value::Id([0xff; 16]).short().as_deref(), Some("ZZZZ-ZZZZ"));
        assert_eq!(Value::Id([0; 16]).short().as_deref(), Some("0000-0000"));
    }

    #[test]
    fn a_condition_takes_all_but_false_none_and_forgotten() {
        assert!(Value::Int(0).is_truthy());
        assert!(!Value::Bool(false).is_truthy());
        assert!(!Value::Forgotten.is_truthy());
        assert!(rec(&[("x", Value::List(vec![rec(&[("id", Value::Int(1))])].into()))]).has_field("id"));
    }

    #[test]
    fn a_change_reaches_what_each_kind_holds_and_none_leaves_the_value_as_it_is() {
        fn moved(value: &Value) -> Option<Value> {
            match value {
                // 1 and 2 take each other's place, which a map changed in place would lose one of.
                Value::Int(n @ 1..=2) => Some(Value::Int(3 - n)),
                other => other.map_changed(&mut moved),
            }
        }
        let key = |n: i64| Key::of(Value::Int(n)).expect("a key");
        let one = |n: i64| {
            Value::Some(Arc::new(Value::Tuple(
                vec![
                    Value::Map(map_of(vec![(key(n), Value::List(vec![Value::Int(n)].into())), (key(7), Value::None)])),
                    Value::Set(set_of(vec![key(n), key(7)])),
                    rec(&[("x", Value::Int(n))]),
                ]
                .into(),
            )))
        };
        assert_eq!(moved(&one(1)), Some(one(2)));
        assert_eq!(moved(&one(9)), None);
        let both = Value::Map(map_of(vec![(key(1), Value::text("a")), (key(2), Value::text("b"))]));
        assert_eq!(moved(&both).map(|both| both.show()).as_deref(), Some("[1: b, 2: a]"));
        // Two keys that become one are one, with what was last in their order.
        let joined = both.map_changed(&mut |child| matches!(child, Value::Int(_)).then_some(Value::Int(5)));
        assert_eq!(joined.map(|joined| joined.show()).as_deref(), Some("[5: b]"));
    }

    // A record keeps how deep it is once asked. One changed in its own memory is as deep as what it holds now, as a
    // record made of the same values says: deeper or less deep, the record that holds the value and the one around it.
    #[test]
    fn a_record_changed_where_it_is_is_as_deep_as_what_it_holds_now() {
        let rec = |held: Value| Value::Rec(Rec::named(vec![("n", Value::Int(1)), ("held", held)]));
        let lists = || Value::List(vec![Value::List(vec![Value::text("deep")].into())].into());
        let places = |value: &Value| match (value, value.field("held")) {
            (Value::Rec(outer), Some(Value::Rec(inner))) => (outer.addr(), inner.addr()),
            other => panic!("{other:?}"),
        };
        let mut value = rec(rec(Value::Int(7)));
        let (was, at) = (value.depth(), places(&value));
        assert!(value.change_all(&|held| (*held == Value::Int(7)).then(lists)));
        assert_eq!((value.depth(), places(&value)), (rec(rec(lists())).depth(), at));
        assert_eq!(value.depth(), was + 2);
        assert!(value.change_all(&|held| matches!(held, Value::List(_)).then_some(Value::Int(7))));
        assert_eq!((value.depth(), places(&value)), (was, at));
        // Nothing changed: it is what it was, and says so.
        assert!(!value.change_all(&|held| (*held == Value::Int(9)).then_some(Value::Int(0))));
        assert_eq!((value.depth(), places(&value)), (was, at));
    }
}
