//! The operators and the library (docs/reference.md, "The library"): what each kind can be asked, and nothing else.
//! The type checker holds a program to the list; a value that is not what a method asks for is said as it stops.

use super::data::{self, Ask};
use super::{Stop, lists, texts};
use crate::bounds::TEXT_BYTES_MOST;
use crate::text;
use crate::value::key::Key;
use crate::value::list::List;
use crate::value::number::{
    self, BitsOp, DIGITS, Decimal, Float, FloatOp, Number, OneOp, Rounding, Whole, WholeOp, bits_of, bits_op, one_op,
    whole_op,
};
use crate::value::time::TimeOfDay;
use crate::value::{Currency, Text, Value};
use std::cmp::Ordering;
use std::sync::Arc;

/// An operator of two values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bin {
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    ShiftLeft,
    ShiftRight,
    And,
    Or,
}

impl Bin {
    /// The operator a program writes.
    pub(crate) fn of(op: &str) -> Option<Bin> {
        Some(match op {
            "==" => Bin::Eq,
            "!=" => Bin::Ne,
            "<" => Bin::Lt,
            ">" => Bin::Gt,
            "<=" => Bin::Le,
            ">=" => Bin::Ge,
            "+" => Bin::Add,
            "-" => Bin::Sub,
            "*" => Bin::Mul,
            "/" => Bin::Div,
            "%" => Bin::Rem,
            "&" => Bin::BitAnd,
            "|" => Bin::BitOr,
            "^" => Bin::BitXor,
            "<<" => Bin::ShiftLeft,
            ">>" => Bin::ShiftRight,
            "and" => Bin::And,
            "or" => Bin::Or,
            _ => return None,
        })
    }

    pub(crate) fn text(self) -> &'static str {
        match self {
            Bin::Eq => "==",
            Bin::Ne => "!=",
            Bin::Lt => "<",
            Bin::Gt => ">",
            Bin::Le => "<=",
            Bin::Ge => ">=",
            Bin::Add => "+",
            Bin::Sub => "-",
            Bin::Mul => "*",
            Bin::Div => "/",
            Bin::Rem => "%",
            Bin::BitAnd => "&",
            Bin::BitOr => "|",
            Bin::BitXor => "^",
            Bin::ShiftLeft => "<<",
            Bin::ShiftRight => ">>",
            Bin::And => "and",
            Bin::Or => "or",
        }
    }

    // The operator of two whole numbers of one kind that it is.
    fn whole(self) -> Option<WholeOp> {
        Some(match self {
            Bin::Add => WholeOp::Add,
            Bin::Sub => WholeOp::Sub,
            Bin::Mul => WholeOp::Mul,
            Bin::Div => WholeOp::Div,
            Bin::Rem => WholeOp::Rem,
            Bin::BitAnd => WholeOp::And,
            Bin::BitOr => WholeOp::Or,
            Bin::BitXor => WholeOp::Xor,
            _ => return None,
        })
    }

    pub(crate) fn order(self, ordering: Ordering) -> Option<bool> {
        Some(match self {
            Bin::Lt => ordering.is_lt(),
            Bin::Gt => ordering.is_gt(),
            Bin::Le => ordering.is_le(),
            Bin::Ge => ordering.is_ge(),
            _ => return None,
        })
    }
}

/// A method of the library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lib {
    Length,
    Trim,
    Lower,
    Upper,
    StartsWith,
    EndsWith,
    First,
    Last,
    Percent,
    Times,
    Split,
    Abs,
    One(OneOp),
    Wrapping(WholeOp),
    Rotate(BitsOp),
    Divide,
    Round,
    Fixed,
    /// Its digits by three.
    Grouped,
    InBase,
    /// The whole number of a kind that a text writes in a base.
    ReadIn(Number),
    Modulo,
    Clamp,
    Float(FloatOp),
    Data(Ask),
}

impl Lib {
    /// The method of this name.
    pub(crate) fn of(name: &str) -> Option<Lib> {
        Some(match name {
            "length" => Lib::Length,
            "trim" => Lib::Trim,
            "lower" => Lib::Lower,
            "upper" => Lib::Upper,
            "starts_with" => Lib::StartsWith,
            "ends_with" => Lib::EndsWith,
            "first" => Lib::First,
            "last" => Lib::Last,
            "percent" => Lib::Percent,
            "split" => Lib::Split,
            "times" => Lib::Times,
            "abs" => Lib::Abs,
            "count_ones" => Lib::One(OneOp::CountOnes),
            "leading_zeros" => Lib::One(OneOp::LeadingZeros),
            "trailing_zeros" => Lib::One(OneOp::TrailingZeros),
            "wrapping_add" => Lib::Wrapping(WholeOp::WrappingAdd),
            "wrapping_sub" => Lib::Wrapping(WholeOp::WrappingSub),
            "wrapping_mul" => Lib::Wrapping(WholeOp::WrappingMul),
            "rotate_left" => Lib::Rotate(BitsOp::RotateLeft),
            "rotate_right" => Lib::Rotate(BitsOp::RotateRight),
            "divide" => Lib::Divide,
            "round" => Lib::Round,
            "fixed" => Lib::Fixed,
            "grouped" => Lib::Grouped,
            "in_base" => Lib::InBase,
            "modulo" => Lib::Modulo,
            "clamp" => Lib::Clamp,
            _ => match Ask::of(name) {
                Some(ask) => Lib::Data(ask),
                None => Lib::Float(FloatOp::of(name)?),
            },
        })
    }
}

/// The kind of a value as a mistake of an operator says it.
pub(crate) fn kind(value: &Value) -> &'static str {
    match value {
        Value::Int(_) => "int",
        Value::Fixed(n) => n.width().name(),
        Value::Decimal(_) => "decimal",
        Value::Float(_) => "float",
        Value::Text(_) => "text",
        Value::Bool(_) => "bool",
        Value::Money { .. } => "money",
        Value::Id(_) => "id",
        Value::None => "none",
        Value::Some(_) => "some",
        Value::Ok(_) => "ok",
        Value::Err(_) => "err",
        Value::Personal(_) => "personal",
        Value::Locked { .. } => "locked",
        Value::Forgotten => "forgotten",
        Value::Sealed => "sealed",
        Value::Time(_) => "time",
        Value::Duration(_) => "duration",
        Value::Date(_) => "date",
        Value::TimeOfDay(_) => "time of day",
        Value::Zoned(_) => "zoned",
        Value::Zone(_) => "zone",
        Value::Bytes(_) => "bytes",
        Value::Tuple(_) => "tuple",
        Value::Map(_) => "map",
        Value::Set(_) => "set",
        Value::Tag(_) | Value::Held(_) => "tag",
        Value::List(_) => "list",
        Value::Rec(_) => "rec",
        Value::Func(_) => "function",
    }
}

/// A number a result that 64 bits cannot hold stops at, with the server's log saying why.
pub(crate) fn checked(n: Option<i64>, op: &str) -> Result<i64, Stop> {
    n.ok_or_else(|| past(op))
}

#[cold]
fn past(op: &str) -> Stop {
    Stop::said(format!("{op} gives a number outside 64 bits"))
}

/// What a kind of number asks and gives of one, `K.of(x)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asks {
    Of,
    Holds,
    Parse,
    Wrap,
}

impl Asks {
    /// What a program asks by this name.
    pub(crate) fn of(name: &str) -> Option<Asks> {
        Some(match name {
            "of" => Asks::Of,
            "holds" => Asks::Holds,
            "parse" => Asks::Parse,
            "wrap" => Asks::Wrap,
            _ => return None,
        })
    }
}

/// A kind of number asked of a value.
pub(crate) fn of_kind(kind: Number, asks: Asks, value: &Value) -> Result<Value, Stop> {
    let name = kind.name();
    match asks {
        Asks::Holds if unknown(&[value]) => Ok(Value::Bool(false)),
        Asks::Parse if unknown(&[value]) => Ok(Value::None),
        _ if unknown(&[value]) => Ok(Value::Forgotten),
        Asks::Parse => {
            let Value::Text(text) = value else { return Err(Stop::said(format!("{name}.parse takes a Text"))) };
            Ok(kind.parse(text).map_or(Value::None, |n| Value::Some(Arc::new(n))))
        }
        _ if Number::of_value(value).is_none() => Err(Stop::said(format!("{name} is asked of a number"))),
        Asks::Holds => Ok(Value::Bool(kind.convert(value).is_some())),
        Asks::Of => kind.convert(value).ok_or_else(|| {
            let rounded = match value {
                Value::Float(n) if n.get().fract() != 0.0 => "round()",
                Value::Decimal(n) if n.round(0, Rounding::HalfEven).as_ref() != Some(n) => "round(0, \"half_even\")",
                _ => "",
            };
            Stop::said(if kind.is_whole() && !rounded.is_empty() {
                format!("{} is not whole, as {name} is: x.{rounded} is the nearest that is", value.show())
            } else {
                format!("{} is not held by {name}, which holds {}", value.show(), kind.range())
            })
        }),
        Asks::Wrap => kind.wrap(value).ok_or_else(|| Stop::said(format!("{name}.wrap takes a whole number"))),
    }
}

// A result its kind does not hold, which stops the effect.
fn held(n: Option<Value>, op: &str, kind: Number) -> Result<Value, Stop> {
    n.ok_or_else(|| {
        Stop::said(match kind {
            Number::Int => format!("{op} gives a number outside 64 bits"),
            Number::Fixed(_) => format!("{op} gives a number outside {}, {}", kind.name(), kind.range()),
            Number::Decimal => format!("{op} gives a Decimal of more than {DIGITS} digits"),
            Number::Float => format!("{op} gives no Float: one is a number, and finite"),
        })
    })
}

// An operator of two numbers of one kind, and of a whole number and the count of a shift; none when it is not of them.
fn numbers(op: Bin, a: &Value, b: &Value) -> Option<Result<Value, Stop>> {
    let kind = Number::of_value(a)?;
    let text = op.text();
    if let (Bin::ShiftLeft | Bin::ShiftRight, Value::Int(count)) = (op, b) {
        let bits = bits_of(a)?;
        let shift = if op == Bin::ShiftLeft { BitsOp::Left } else { BitsOp::Right };
        return Some(bits_op(shift, a, *count).ok_or_else(|| {
            Stop::said(format!("{text} moves the bits of {} by 0 to {}, and not by {count}", kind.name(), bits - 1))
        }));
    }
    if Number::of_value(b)? != kind {
        return None;
    }
    if op.order(Ordering::Equal).is_some() {
        return order(a, b).ok().and_then(|ordering| op.order(ordering)).map(|held| Ok(Value::Bool(held)));
    }
    if matches!(op, Bin::Div | Bin::Rem) && *b == kind.zero() {
        return Some(Err(Stop::said("division by zero")));
    }
    let result = match (a, b) {
        (Value::Float(x), Value::Float(y)) => {
            let (x, y) = (x.get(), y.get());
            Float::of(match op {
                Bin::Add => x + y,
                Bin::Sub => x - y,
                Bin::Mul => x * y,
                Bin::Div => x / y,
                Bin::Rem => x % y,
                _ => return None,
            })
            .map(Value::Float)
        }
        (Value::Decimal(x), Value::Decimal(y)) => match op {
            Bin::Add | Bin::Sub | Bin::Mul => decimals(op, x, y),
            _ => return None,
        },
        _ => whole_op(op.whole()?, a, b),
    };
    Some(held(result, text, kind))
}

/// A number with its sign turned, or every bit of it.
pub(crate) fn one(op: OneOp, value: &Value) -> Result<Value, Stop> {
    let text = if op == OneOp::Not { "~" } else { "-" };
    let result = match value {
        Value::Float(n) if op == OneOp::Neg => Float::of(-n.get()).map(Value::Float),
        Value::Decimal(n) if op == OneOp::Neg => Some(Value::Decimal(n.neg())),
        Value::Money { amount, currency } if op == OneOp::Neg => {
            return Ok(Value::Money { amount: checked(amount.checked_neg(), text)?, currency: *currency });
        }
        Value::Duration(ms) if op == OneOp::Neg => return Ok(Value::Duration(checked(ms.checked_neg(), text)?)),
        Value::Int(_) | Value::Fixed(_) => one_op(op, value),
        Value::Forgotten => return Ok(Value::Forgotten),
        _ => return Err(Stop::said(format!("cannot {text} {}", kind(value)))),
    };
    held(result, text, Number::of_value(value).unwrap_or(Number::Int))
}

/// Two values of one kind in their order: numbers, amounts of one currency, times, texts by their characters, `false` and
/// then `true`, and tuples by what they hold first, and then by what is next.
pub(crate) fn order(a: &Value, b: &Value) -> Result<Ordering, Stop> {
    match (a, b) {
        (Value::Int(left), Value::Int(right))
        | (Value::Time(left), Value::Time(right))
        | (Value::Duration(left), Value::Duration(right)) => Ok(left.cmp(right)),
        (Value::Date(left), Value::Date(right)) => Ok(left.cmp(right)),
        (Value::TimeOfDay(left), Value::TimeOfDay(right)) => Ok(left.cmp(right)),
        (Value::Zoned(left), Value::Zoned(right)) => Ok(left.at.cmp(&right.at)),
        (Value::Money { amount: left, currency }, Value::Money { amount: right, currency: other })
            if currency == other =>
        {
            Ok(left.cmp(right))
        }
        (Value::Text(left), Value::Text(right)) => Ok(text::order(left, right)),
        (Value::Fixed(left), Value::Fixed(right)) if left.width() == right.width() => Ok(left.cmp(right)),
        (Value::Decimal(left), Value::Decimal(right)) => Ok(left.cmp(right)),
        (Value::Float(left), Value::Float(right)) => Ok(left.cmp(right)),
        (Value::Bool(left), Value::Bool(right)) => Ok(left.cmp(right)),
        (Value::Tuple(left), Value::Tuple(right)) if left.len() == right.len() => {
            for (left, right) in left.iter().zip(right.iter()) {
                let ordering = order(left.reveal(), right.reveal())?;
                if ordering.is_ne() {
                    return Ok(ordering);
                }
            }
            Ok(Ordering::Equal)
        }
        _ => Err(Stop::said(format!("cannot order {} and {}", kind(a), kind(b)))),
    }
}

/// The same of two keys that values are put in order by, or the least or the most of which is looked for: one that was
/// forgotten, or a part of one, stands to every other as `lost` says.
pub(crate) fn order_of_keys(a: &Value, b: &Value, lost: Ordering) -> Result<Ordering, Stop> {
    match (a.reveal(), b.reveal()) {
        (Value::Forgotten, Value::Forgotten) => Ok(Ordering::Equal),
        (Value::Forgotten, _) => Ok(lost),
        (_, Value::Forgotten) => Ok(lost.reverse()),
        (Value::Tuple(x), Value::Tuple(y)) if x.len() == y.len() => {
            for (x, y) in x.iter().zip(y.iter()) {
                let ordering = order_of_keys(x, y, lost)?;
                if ordering.is_ne() {
                    return Ok(ordering);
                }
            }
            Ok(Ordering::Equal)
        }
        (a, b) => order(a, b),
    }
}

/// Whether a value among these is one a person took back, `forget`, of a kind that reads as no empty value: a `Date`, a
/// `Time`, an `Id`, or what was worked out of one. An expression goes on without it, so a person forgotten stops
/// nothing that others count on.
pub(crate) fn unknown(values: &[&Value]) -> bool {
    values.iter().any(|value| matches!(value, Value::Forgotten))
}

// Whether a tuple holds one, wherever in it, so that it stands in no order.
fn holds_unknown(value: &Value) -> bool {
    match value.reveal() {
        Value::Forgotten => true,
        Value::Tuple(items) => items.iter().any(holds_unknown),
        _ => false,
    }
}

/// So many steps taken from those left, or none left.
#[inline]
pub(crate) fn step(left: &mut u64, n: u64) -> Result<(), Stop> {
    if let Some(rest) = left.checked_sub(n) {
        *left = rest;
        Ok(())
    } else {
        *left = 0;
        Err(Stop::out_of_steps())
    }
}

/// How many steps so many bytes of a text, or of bytes, are.
pub(crate) fn steps_of(bytes: usize) -> u64 {
    bytes as u64 / 64
}

/// How many steps so many bytes of a text are that are worked out one by one, a number or a date written out, and not
/// copied.
pub(crate) fn written(bytes: usize) -> u64 {
    bytes as u64 / 16
}

/// How many steps so many bytes of a text are that is taken apart into values, of a few letters each at the least.
pub(crate) fn taken_apart(bytes: usize) -> u64 {
    bytes as u64 / 8
}

/// How many steps an operation that reads a value whole takes for what is in it, besides its own.
pub(crate) fn whole(value: &Value) -> u64 {
    match value {
        Value::List(items) => items.len() as u64,
        Value::Map(map) => map.len() as u64,
        Value::Set(set) => set.len() as u64,
        Value::Text(text) => steps_of(text.len()),
        Value::Bytes(bytes) => steps_of(bytes.len()),
        Value::Tuple(items) => items.iter().map(|item| 1 + whole(item)).sum(),
        Value::Held(held) => held.values().iter().map(|item| 1 + whole(item)).sum(),
        _ => 0,
    }
}

/// How many steps a key looked for among so many takes: the halvings that leave one, and at each, of a tuple, of a long
/// text, or of bytes, what it is compared with.
pub(crate) fn sought(key: &Value, among: usize) -> u64 {
    u64::from(usize::BITS - among.leading_zeros()) * (1 + whole(key))
}

/// How many steps two values put in order, or compared, take when they are texts or bytes: the shorter tells them apart
/// or is read whole. What else holds others counts them as it is walked.
pub(crate) fn compared(a: &Value, b: &Value) -> u64 {
    match (a, b) {
        (Value::Text(a), Value::Text(b)) => steps_of(a.len().min(b.len())),
        (Value::Bytes(a), Value::Bytes(b)) => steps_of(a.len().min(b.len())),
        (Value::Tuple(_), Value::Tuple(_)) => whole(a).min(whole(b)),
        _ => 0,
    }
}

/// How many steps a method takes for what it reads of the value it is asked of, and for what it makes.
pub(crate) fn walked(recv: &Value, lib: Lib, args: &[Value]) -> u64 {
    match (recv, lib, args) {
        // The nodes on the way to one of its values, as to one of a map; what else is asked of a list says its own, and
        // so does what is asked of a text as of one.
        (Value::List(items), Lib::Data(Ask::With), _) => u64::from(usize::BITS - items.len().leading_zeros()) / 4,
        (Value::Text(_), Lib::Data(_) | Lib::Split | Lib::Length, _)
        | (Value::List(_), ..)
        | (Value::Map(_) | Value::Set(_), Lib::Length | Lib::First | Lib::Last, _)
        | (Value::Bytes(_), Lib::Length, _) => 0,
        (Value::Map(map), Lib::Data(Ask::Has | Ask::With | Ask::Without), [key, ..]) => sought(key, map.len()),
        (Value::Set(set), Lib::Data(Ask::Has | Ask::With | Ask::Without), [key, ..]) => sought(key, set.len()),
        (Value::Text(_), Lib::StartsWith | Lib::EndsWith, [part, ..]) => compared(recv, part),
        // A value for each byte.
        (Value::Bytes(bytes), Lib::Data(Ask::List), _) => bytes.len() as u64,
        (Value::Bytes(bytes), Lib::Data(Ask::Hash(_)), _) => hashed(bytes.len()),
        // Of the key, of the message, and of the hash of the two.
        (Value::Bytes(bytes), Lib::Data(Ask::Keyed(_)), [Value::Bytes(key)]) => {
            hashed(0) + hashed(key.len()) + hashed(bytes.len())
        }
        (Value::Bytes(bytes), Lib::Data(Ask::Slice), [Value::Int(from), Value::Int(to)]) => {
            steps_of(data::slice(bytes, *from, *to).len())
        }
        // Past the digits that tell one `Float` from another, each is worked out of all the number is written with.
        (Value::Float(n), Lib::Fixed | Lib::Grouped, [Value::Int(places), ..]) if *n != Float::ZERO => {
            const TELLING: u64 = 17;
            let size = n.get().abs().log10();
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let whole = size.max(0.0) as u64;
            let digits = whole + u64::try_from(*places).unwrap_or(0).min(u64::from(DIGITS));
            if digits > TELLING { digits * (32 + whole) / 256 } else { 0 }
        }
        // Letters that are not of ASCII are looked for one by one.
        (Value::Text(text), Lib::Lower | Lib::Upper, _) if !text.is_ascii() => written(text.len()),
        (_, Lib::Split, [Value::Int(n), ..]) if *n <= MOST_PARTS => u64::try_from(*n).unwrap_or(0),
        _ => whole(recv),
    }
}

// The nearest to a value from the least to the most, of one kind.
fn clamped(value: &Value, least: &Value, most: &Value) -> Result<Value, Stop> {
    if order(least, most)?.is_gt() {
        let (least, most) = (least.show(), most.show());
        return Err(Stop::said(format!("clamp takes the least and then the most, and {least} is more than {most}")));
    }
    let raised = if order(value, least)?.is_lt() { least } else { value };
    Ok(if order(raised, most)?.is_gt() { most.clone() } else { raised.clone() })
}

/// How many steps so many bytes take to be hashed: one for each 16 of them, and the few of the last block.
pub(crate) fn hashed(bytes: usize) -> u64 {
    2 + bytes as u64 / 16
}

/// Whether a text, or bytes, of so many bytes may be made.
pub(crate) fn held_bytes(bytes: usize) -> Result<(), Stop> {
    if bytes > TEXT_BYTES_MOST { Err(Stop::said(Stop::too_long())) } else { Ok(()) }
}

/// A text and then another. One that nothing else holds grows where it is, and takes the steps of what is added alone;
/// any other is copied, for a step and those of all of it.
pub(crate) fn joined(text: Text, more: &str, left: &mut u64) -> Result<Value, Stop> {
    held_bytes(text.len() + more.len())?;
    step(left, if text.grows() { steps_of(more.len()) } else { 1 + steps_of(text.len() + more.len()) })?;
    let mut all = text.into_string(more.len());
    all.push_str(more);
    Ok(Value::text(all))
}

// What a walk of values finds, given how many it may read, at the cost of a step for each few of them.
fn read<T>(left: &mut u64, walk: impl FnOnce(&mut usize) -> Option<T>) -> Result<T, Stop> {
    const FEW: u64 = 8;
    let most = usize::try_from(left.saturating_mul(FEW)).unwrap_or(usize::MAX);
    let mut values = most;
    let found = walk(&mut values);
    *left = left.saturating_sub((most - values) as u64 / FEW);
    found.ok_or_else(Stop::out_of_steps)
}

/// How many levels a value nests.
pub(crate) fn depth(value: &Value, left: &mut u64) -> Result<usize, Stop> {
    read(left, |values| value.depth_within(values))
}

/// Whether two values are the same.
pub(crate) fn same(a: &Value, b: &Value, left: &mut u64) -> Result<bool, Stop> {
    if !matches!(
        a,
        Value::List(_)
            | Value::Rec(_)
            | Value::Tuple(_)
            | Value::Held(_)
            | Value::Map(_)
            | Value::Set(_)
            | Value::Some(_)
            | Value::Ok(_)
            | Value::Err(_)
            | Value::Personal(_)
    ) {
        step(left, compared(a, b))?;
        return Ok(a == b);
    }
    read(left, |values| a.equal(b, values))
}

/// What an operator of the kinds asked for gives when what it works out is not kept, or divides by nothing.
pub(crate) struct Nothing;

/// An operator of two amounts of one currency, or of one and how many times it is taken: none when it is not of them, and
/// `Nothing` when it gives a number outside 64 bits.
#[inline(always)]
#[allow(clippy::inline_always)]
pub(crate) fn amounts(op: Bin, a: &Value, b: &Value) -> Option<Result<Value, Nothing>> {
    let (made, currency) = match (op, a, b) {
        (_, Value::Money { amount: x, currency }, Value::Money { amount: y, currency: other }) if currency == other => {
            let made = match op {
                Bin::Add => x.checked_add(*y),
                Bin::Sub => x.checked_sub(*y),
                _ => return op.order(x.cmp(y)).map(|held| Ok(Value::Bool(held))),
            };
            (made, currency)
        }
        (Bin::Mul, Value::Money { amount, currency }, Value::Int(n))
        | (Bin::Mul, Value::Int(n), Value::Money { amount, currency }) => (amount.checked_mul(*n), currency),
        _ => return None,
    };
    Some(made.map(|amount| Value::Money { amount, currency: *currency }).ok_or(Nothing))
}

/// What an operator gives of two decimals: none when a `Decimal` does not hold it, and for one that is not of them.
pub(crate) fn decimals(op: Bin, x: &Decimal, y: &Decimal) -> Option<Value> {
    let made = match op {
        Bin::Add => x.add(y),
        Bin::Sub => x.add(&y.neg()),
        Bin::Mul => x.mul(y),
        _ => return op.order(x.cmp(y)).map(Value::Bool),
    };
    made.map(Value::Decimal)
}

/// An operator of two values, which takes the steps that what it walks of them costs from those left.
pub(crate) fn bin(op: Bin, a: &Value, b: &Value, left: &mut u64) -> Result<Value, Stop> {
    let text = op.text();
    match op {
        Bin::Eq | Bin::Ne => {
            if !unknown(&[a, b]) && a.tag().is_some() != b.tag().is_some() {
                return Err(Stop::said("cannot compare a tag with another type"));
            }
            return Ok(Value::Bool(same(a, b, left)? == (op == Bin::Eq)));
        }
        Bin::And => return Ok(Value::Bool(a.is_truthy() && b.is_truthy())),
        Bin::Or => return Ok(Value::Bool(a.is_truthy() || b.is_truthy())),
        _ => {}
    }
    if let Some(made) = amounts(op, a, b) {
        return made.map_err(|Nothing| past(text));
    }
    if let Some(made) = data::moments(op, a, b) {
        return made.map_err(|Nothing| data::no_moment(op, b));
    }
    // The digits of two decimals are brought to one point, or taken apart to be multiplied.
    if let (Value::Decimal(_), Value::Decimal(_)) = (a, b) {
        step(left, 1)?;
    }
    if let Some(result) = numbers(op, a, b) {
        return result;
    }
    // Of two maps or two sets the smaller is walked, and bytes and a list put after others are.
    let walked = match (a, b) {
        (Value::Map(_) | Value::Set(_), _) => whole(a).min(whole(b)),
        (Value::Bytes(x), Value::Bytes(y)) => {
            held_bytes(x.len() + y.len())?;
            steps_of(x.len() + y.len())
        }
        (Value::Text(_) | Value::Tuple(_), _) if op.order(Ordering::Equal).is_some() => compared(a, b),
        (Value::List(x), Value::List(y)) if op == Bin::Add => x.joined(y) as u64,
        (Value::List(_), _) => whole(b),
        _ => 0,
    };
    step(left, walked)?;
    if let Some(result) = data::bin(op, a, b) {
        return result;
    }
    // What is worked out of a forgotten value is as unknown as it is, and stands in no order to any other.
    if holds_unknown(a) || holds_unknown(b) {
        return Ok(if op.order(Ordering::Equal).is_some() { Value::Bool(false) } else { Value::Forgotten });
    }
    match (a, b, op) {
        (
            Value::Date(_) | Value::TimeOfDay(_) | Value::Zoned(_) | Value::Text(_) | Value::Bool(_) | Value::Tuple(_),
            _,
            op,
        ) if op.order(Ordering::Equal).is_some() => {
            return Ok(Value::Bool(op.order(order(a, b)?).unwrap_or_default()));
        }
        (Value::Text(x), Value::Text(y), Bin::Add) => return joined(x.clone(), y, left),
        (Value::List(x), Value::List(y), Bin::Add) => return Ok(Value::List(x.clone().concat(y))),
        _ => {}
    }
    Err(Stop::said(format!("cannot {text} {} and {}", kind(a), kind(b))))
}

/// The mean of whole numbers of one kind, of amounts of one currency, or of lengths of time, to the nearest unit, a half
/// up, or of `Float`s; none of no values. A forgotten value is not one of them.
pub(crate) fn mean(values: &mut Vec<Value>) -> Result<Value, Stop> {
    values.retain(|value| !unknown(&[value]));
    let Some(first) = values.first() else { return Ok(Value::None) };
    let of_wrong = || Stop::said("mean expects numbers, Money, or Durations");
    if let Value::Float(_) = first {
        let mut total = 0.0;
        for value in &*values {
            let Value::Float(n) = value else { return Err(of_wrong()) };
            total += n.get();
        }
        #[allow(clippy::cast_precision_loss)]
        let n = Float::of(total / values.len() as f64).map(Value::Float);
        return Ok(Value::Some(Arc::new(held(n, "mean", Number::Float)?)));
    }
    let kind = Number::of_value(first).unwrap_or(Number::Int);
    // The sizes above zero and below it apart, which 128 bits hold for all but the largest kinds.
    let (mut above, mut below) = (0u128, 0u128);
    for value in &*values {
        let whole = match value {
            Value::Money { amount, .. } | Value::Duration(amount) => Whole::of(i128::from(*amount)),
            other => Whole::of_value(other).ok_or_else(of_wrong)?,
        };
        let side = if whole.minus { &mut below } else { &mut above };
        *side = side.checked_add(whole.size).ok_or_else(|| Stop::said("mean adds up more than 128 bits hold"))?;
    }
    let n = values.len() as u128;
    let (minus, total) = if above >= below { (false, above - below) } else { (true, below - above) };
    let (size, left) = (total / n, total % n);
    // To the nearer, and up at a half: away from zero above it, and toward it below.
    let away = if minus { left > n - left } else { left > 0 && left >= n - left };
    let whole = Whole { minus: minus && (size > 0 || away), size: size + u128::from(away) };
    let result = match first {
        Value::Money { currency, .. } => match Number::Int.of_whole(whole) {
            Some(Value::Int(amount)) => Some(Value::Money { amount, currency: *currency }),
            _ => None,
        },
        Value::Duration(_) => match Number::Int.of_whole(whole) {
            Some(Value::Int(ms)) => Some(Value::Duration(ms)),
            _ => None,
        },
        _ => kind.of_whole(whole),
    };
    Ok(Value::Some(Arc::new(held(result, "mean", kind)?)))
}

/// Whether the value of a key goes before the one kept with another: the least of them, or the `last` of the greatest,
/// and past every one that has a key, one whose key was forgotten.
pub(crate) fn goes_before(key: &Value, kept: &Value, last: bool) -> Result<bool, Stop> {
    Ok(if last {
        order_of_keys(key, kept, Ordering::Less)?.is_ge()
    } else {
        order_of_keys(key, kept, Ordering::Greater)?.is_lt()
    })
}

/// A method of the library asked of a value with these arguments, each revealed; none when the value is not of a
/// kind the method is of. One of a list takes its steps from those left.
pub(crate) fn library(recv: &Value, lib: Lib, args: &[Value], left: &mut u64) -> Result<Option<Value>, Stop> {
    let text = |at: usize| match args.get(at) {
        Some(Value::Text(text)) => Some(&**text),
        _ => None,
    };
    let int = |at: usize| match args.get(at) {
        Some(Value::Int(n)) => Some(*n),
        _ => None,
    };
    let made = match (recv, lib) {
        (Value::Text(s), Lib::Length) => Some(Value::Int(i64::try_from(s.length()).unwrap_or(i64::MAX))),
        // A text without spaces at its ends is itself, and is not copied.
        (Value::Text(s), Lib::Trim) => {
            let trimmed = text::trim(s);
            Some(if trimmed.len() == s.len() { Value::Text(s.clone()) } else { Value::text(trimmed) })
        }
        (Value::Text(s), Lib::Lower) => Some(Value::text(s.to_lowercase())),
        (Value::Text(s), Lib::Upper) => Some(Value::text(s.to_uppercase())),
        (Value::Text(s), Lib::StartsWith) => text(0).map(|t| Value::Bool(s.starts_with(t))),
        (Value::Text(s), Lib::EndsWith) => text(0).map(|t| Value::Bool(s.ends_with(t))),
        (Value::List(items), Lib::Length) => Some(Value::Int(i64::try_from(items.len()).unwrap_or(i64::MAX))),
        (Value::List(items), Lib::First) => {
            Some(items.first().map_or(Value::None, |item| Value::Some(Arc::new(item.clone()))))
        }
        (Value::List(items), Lib::Last) => {
            Some(items.last().map_or(Value::None, |item| Value::Some(Arc::new(item.clone()))))
        }
        (Value::Money { amount, currency }, Lib::Percent | Lib::Times) => {
            let rate = match (args.first(), lib) {
                (Some(Value::Decimal(rate)), _) => Some(*rate),
                (Some(Value::Int(share)), Lib::Percent) => Decimal::of_parts(i128::from(*share), 0),
                _ => return Ok(None),
            };
            let Some(rounding) = text(1).and_then(Rounding::of) else { return Ok(None) };
            let (name, over) = if lib == Lib::Times { ("times", 1) } else { ("percent", 100) };
            let amount = rate.and_then(|rate| rate.of_amount(*amount, over, rounding));
            Some(Value::Money { amount: checked(amount, name)?, currency: *currency })
        }
        (Value::Money { amount, currency }, Lib::Divide) => divided(*amount, *currency, args)?,
        (Value::Money { amount, currency }, Lib::Split) => match int(0) {
            Some(n) => Some(split(*amount, *currency, n)?),
            None => None,
        },
        (Value::Map(map), Lib::First | Lib::Last) => {
            let end = if lib == Lib::First { map.nth(0) } else { map.last() };
            let entry = |(key, value): (&Key, &Value)| Value::Tuple([key.value().clone(), value.clone()].into());
            Some(end.map_or(Value::None, |end| Value::Some(Arc::new(entry(end)))))
        }
        (Value::Set(set), Lib::First | Lib::Last) => {
            let end = if lib == Lib::First { set.nth(0) } else { set.last() };
            Some(end.map_or(Value::None, |(item, ())| Value::Some(Arc::new(item.value().clone()))))
        }
        (Value::Time(_) | Value::Duration(_) | Value::TimeOfDay(_), Lib::Float(op)) => match args {
            [Value::Duration(step)] => stepped(recv, op, *step)?,
            _ => None,
        },
        (Value::Duration(ms), Lib::Abs) => Some(Value::Duration(checked(ms.checked_abs(), "abs")?)),
        (Value::Money { amount, currency }, Lib::Abs) => {
            Some(Value::Money { amount: checked(amount.checked_abs(), "abs")?, currency: *currency })
        }
        (Value::Duration(_), Lib::Clamp) => match args {
            [least @ Value::Duration(_), most @ Value::Duration(_)] => Some(clamped(recv, least, most)?),
            _ => None,
        },
        (Value::Money { .. }, Lib::Clamp) => match args {
            [least @ Value::Money { .. }, most @ Value::Money { .. }] => Some(clamped(recv, least, most)?),
            _ => None,
        },
        (Value::Text(text), Lib::ReadIn(kind)) => match args {
            [Value::Int(base)] => {
                let read = kind.parse_in(text, base_of(*base)?);
                Some(read.map_or(Value::None, |n| Value::Some(Arc::new(n))))
            }
            _ => None,
        },
        (Value::Forgotten, Lib::ReadIn(_)) => Some(Value::None),
        (Value::Forgotten, _) => Some(Value::Forgotten),
        (_, Lib::Grouped) => grouped(recv, args, left)?,
        (_, Lib::InBase) => match (Whole::of_value(recv), int(0)) {
            (Some(whole), Some(base)) => Some(Value::text(whole.in_base(base_of(base)?))),
            _ => None,
        },
        (Value::List(items), Lib::Data(what)) => lists::ask(items, what, args, left)?,
        (Value::Text(text), Lib::Data(what)) => texts::ask(text, what, args, left)?,
        (Value::Text(text), Lib::Split) => texts::ask(text, Ask::Split, args, left)?,
        (_, Lib::Data(what)) => data::ask(recv, what, args)?,
        (Value::Bytes(_) | Value::Map(_) | Value::Set(_), Lib::Length) => data::length(recv),
        _ => match number_library(recv, lib, args)? {
            None if args.iter().any(|arg| unknown(&[arg])) => Some(Value::Forgotten),
            made => made,
        },
    };
    // Letters of another case, and bytes written as digits, may be more bytes than what they are of.
    if let Some(Value::Text(text)) = &made {
        held_bytes(text.len())?;
    }
    Ok(made)
}

// The digits after the point a method is given; none when it is not given a number.
fn places_at(args: &[Value], at: usize) -> Result<Option<u32>, Stop> {
    let Some(Value::Int(n)) = args.get(at) else { return Ok(None) };
    match u32::try_from(*n) {
        Ok(n) if n <= DIGITS => Ok(Some(n)),
        _ => Err(Stop::said(format!("a number has 0 to {DIGITS} digits after its point, and not {n}"))),
    }
}

fn base_of(n: i64) -> Result<u32, Stop> {
    let base = u32::try_from(n).ok().filter(|base| (2..=36).contains(base));
    base.ok_or_else(|| Stop::said(format!("a base is from 2 to 36, and not {n}")))
}

// A number, or an amount in the digits of its currency, by three: with what goes between the groups, and what in the
// place of the point where it may have one, after how many digits follow it.
fn grouped(recv: &Value, args: &[Value], left: &mut u64) -> Result<Option<Value>, Stop> {
    let (shown, texts) = match (recv, args) {
        (Value::Int(_) | Value::Fixed(_), texts) => (Some(recv.show()), texts),
        (Value::Money { amount, currency }, texts) => (Some(currency.write(*amount)), texts),
        (Value::Decimal(_) | Value::Float(_), [_, texts @ ..]) => {
            let Some(places) = places_at(args, 0)? else { return Ok(None) };
            let shown = if let Value::Decimal(n) = recv { n.fixed_text(places) } else { None };
            (if let Value::Float(n) = recv { n.fixed_text(places) } else { shown }, texts)
        }
        _ => return Ok(None),
    };
    let (by, point) = match texts {
        [Value::Text(by)] => (&**by, ""),
        [Value::Text(by), Value::Text(point)] => (&**by, &**point),
        _ => return Ok(None),
    };
    let Some(shown) = shown else {
        return Err(Stop::said(format!("grouped gives a Decimal of more than {DIGITS} digits")));
    };
    let bytes = shown.len() + (shown.len() / 3).saturating_mul(by.len()).saturating_add(point.len());
    held_bytes(bytes)?;
    step(left, steps_of(bytes))?;
    Ok(Some(Value::text(number::grouped(&shown, by, point))))
}

// A time to a step of time: the last whole number of steps from where it is counted, the start of 1970, of the day, or of
// the length, `floor`, or the next one when it is between two, `ceil`.
fn stepped(value: &Value, op: FloatOp, step: i64) -> Result<Option<Value>, Stop> {
    let to = |ms: i64| {
        if step <= 0 {
            return Err(Stop::said(format!("{} takes a step longer than 0s", op.name())));
        }
        let past = ms.rem_euclid(step);
        let to = if op == FloatOp::Ceil && past > 0 { ms.checked_add(step - past) } else { ms.checked_sub(past) };
        checked(to, op.name())
    };
    Ok(match (value, op) {
        (Value::Time(ms), FloatOp::Floor | FloatOp::Ceil) => Some(Value::Time(to(*ms)?)),
        (Value::Duration(ms), FloatOp::Floor | FloatOp::Ceil) => Some(Value::Duration(to(*ms)?)),
        (Value::TimeOfDay(time), FloatOp::Floor) => TimeOfDay::of_ms(to(time.ms())?).map(Value::TimeOfDay),
        _ => None,
    })
}

// How a method is told to round.
fn rounding_at(args: &[Value], at: usize) -> Option<Rounding> {
    match args.get(at) {
        Some(Value::Text(text)) => Rounding::of(text),
        _ => None,
    }
}

// An amount divided: by another of its currency, how many times that goes in it, with as many digits after the point as
// it says, and by a number, an amount.
fn divided(amount: i64, currency: Currency, args: &[Value]) -> Result<Option<Value>, Stop> {
    let zero = || Stop::said("division by zero");
    let whole = |n: i64| Decimal::of_parts(i128::from(n), 0);
    if let Some(Value::Money { amount: by, currency: other }) = args.first() {
        let (Some(places), Some(rounding), true) = (places_at(args, 1)?, rounding_at(args, 2), *other == currency)
        else {
            return Ok(None);
        };
        if *by == 0 {
            return Err(zero());
        }
        let made = whole(amount).zip(whole(*by)).and_then(|(amount, by)| amount.divide(&by, places, rounding));
        return held(made.map(Value::Decimal), "divide", Number::Decimal).map(Some);
    }
    let by = match args.first() {
        Some(Value::Decimal(by)) => Some(*by),
        Some(Value::Int(by)) => whole(*by),
        _ => None,
    };
    let (Some(by), Some(rounding)) = (by, rounding_at(args, 1)) else { return Ok(None) };
    if by == Decimal::ZERO {
        return Err(zero());
    }
    Ok(Some(Value::Money { amount: checked(by.into_amount(amount, rounding), "divide")?, currency }))
}

// A method of the library asked of a number.
fn number_library(recv: &Value, lib: Lib, args: &[Value]) -> Result<Option<Value>, Stop> {
    let Some(kind) = Number::of_value(recv) else { return Ok(None) };
    let int = |at: usize| match args.get(at) {
        Some(Value::Int(n)) => Some(*n),
        _ => None,
    };
    let (places, rounding) = (|at| places_at(args, at), |at| rounding_at(args, at));
    let result = match (recv, lib) {
        (Value::Float(n), Lib::Abs) => Float::of(n.get().abs()).map(Value::Float),
        (Value::Float(n), Lib::Round) => Float::of(n.get().round_ties_even()).map(Value::Float),
        (Value::Float(n), Lib::Fixed) => {
            let Some(places) = places(0)? else { return Ok(None) };
            n.fixed_text(places).map(Value::text)
        }
        (Value::Float(n), Lib::Float(op)) => {
            let other = match args.first() {
                Some(Value::Float(other)) => other.get(),
                Some(_) => return Ok(None),
                None => 0.0,
            };
            return held(Float::of(op.of_these(n.get(), other)).map(Value::Float), op.name(), kind).map(Some);
        }
        (Value::Decimal(n), Lib::Abs) => Some(Value::Decimal(n.abs())),
        (Value::Decimal(n), Lib::Round) => {
            let (Some(places), Some(rounding)) = (places(0)?, rounding(1)) else { return Ok(None) };
            n.round(places, rounding).map(Value::Decimal)
        }
        (Value::Decimal(n), Lib::Fixed) => {
            let Some(places) = places(0)? else { return Ok(None) };
            n.fixed_text(places).map(Value::text)
        }
        (Value::Decimal(n), Lib::Divide) => {
            let (Some(Value::Decimal(by)), Some(places), Some(rounding)) = (args.first(), places(1)?, rounding(2))
            else {
                return Ok(None);
            };
            if *by == Decimal::ZERO {
                return Err(Stop::said("division by zero"));
            }
            n.divide(by, places, rounding).map(Value::Decimal)
        }
        (Value::Int(_) | Value::Fixed(_), Lib::Abs) => one_op(OneOp::Abs, recv),
        (Value::Int(_) | Value::Fixed(_), Lib::One(op)) => one_op(op, recv),
        (Value::Int(_) | Value::Fixed(_), Lib::Wrapping(op)) => match args.first() {
            Some(other) if Number::of_value(other) == Some(kind) => whole_op(op, recv, other),
            _ => return Ok(None),
        },
        (Value::Int(_) | Value::Fixed(_), Lib::Rotate(op)) => {
            let (Some(count), Some(bits)) = (int(0), bits_of(recv)) else { return Ok(None) };
            // A turn of as many bits as there are is none, and one the other way is a turn of the rest.
            bits_op(op, recv, count.rem_euclid(i64::from(bits)))
        }
        (_, Lib::Modulo) => return modulo(recv, args.first(), kind),
        (_, Lib::Float(FloatOp::Pow)) => match int(0) {
            Some(to) => power(recv, to)?,
            None => return Ok(None),
        },
        (_, Lib::Clamp) => match args {
            [least, most] if [least, most].iter().all(|one| Number::of_value(one) == Some(kind)) => {
                Some(clamped(recv, least, most)?)
            }
            _ => return Ok(None),
        },
        _ => return Ok(None),
    };
    let name = match lib {
        Lib::Float(_) => "pow",
        Lib::Abs => "abs",
        Lib::Round => "round",
        Lib::Fixed => "fixed",
        Lib::Divide => "divide",
        _ => "a method",
    };
    held(result, name, kind).map(Some)
}

// What is left of a number divided by another, with the sign of that one, so that by one above zero it is from 0 up to it.
fn modulo(of: &Value, by: Option<&Value>, kind: Number) -> Result<Option<Value>, Stop> {
    let Some(by) = by.filter(|by| Number::of_value(by) == Some(kind)) else { return Ok(None) };
    let Some(rest) = numbers(Bin::Rem, of, by).transpose()? else { return Ok(None) };
    let zero = kind.zero();
    if rest == zero || order(&rest, &zero)? == order(by, &zero)? {
        return Ok(Some(rest));
    }
    numbers(Bin::Add, &rest, by).transpose()
}

// A number taken so many times as a factor; none when its kind does not hold it.
fn power(of: &Value, to: i64) -> Result<Option<Value>, Stop> {
    let mut left = u64::try_from(to)
        .map_err(|_| Stop::said(format!("a number is taken to a power of 0 or more, and not of {to}")))?;
    let times = |a: &Value, b: &Value| match (a, b) {
        (Value::Decimal(a), Value::Decimal(b)) => a.mul(b).map(Value::Decimal),
        _ => whole_op(WholeOp::Mul, a, b),
    };
    let Some(mut made) = Number::of_value(of).and_then(|kind| kind.convert(&Value::Int(1))) else { return Ok(None) };
    let mut square = of.clone();
    while left > 0 {
        if left & 1 == 1 {
            let Some(now) = times(&made, &square) else { return Ok(None) };
            made = now;
        }
        left >>= 1;
        // The last square is a factor of nothing.
        if left > 0 {
            let Some(now) = times(&square, &square) else { return Ok(None) };
            square = now;
        }
    }
    Ok(Some(made))
}

// How many parts an amount is split into at most.
const MOST_PARTS: i64 = 10_000;

// An amount in `n` parts that sum back to it: each the amount divided toward zero, and the smallest units left given
// one each to the first parts.
fn split(amount: i64, currency: Currency, n: i64) -> Result<Value, Stop> {
    if n < 1 {
        return Err(Stop::said("an amount is split into one part or more"));
    }
    if n > MOST_PARTS {
        return Err(Stop::said(format!("an amount is split into at most {MOST_PARTS} parts")));
    }
    let base = amount / n;
    let mut left = amount - base * n;
    let step = if left < 0 { -1 } else { 1 };
    let parts: List = (0..n)
        .map(|_| {
            let extra = if left == 0 { 0 } else { step };
            left -= extra;
            Value::Money { amount: base + extra, currency }
        })
        .collect();
    Ok(Value::List(parts))
}

#[cfg(test)]
mod tests {
    use super::{Asks, Bin, bin, mean, of_kind};
    use crate::value::Value;
    use crate::value::number::Number;
    use std::sync::Arc;

    #[test]
    fn a_mean_is_to_the_nearest_unit_a_half_up() {
        let ints = |xs: &[i64]| xs.iter().map(|n| Value::Int(*n)).collect::<Vec<_>>();
        let some = |n| Value::Some(Arc::new(Value::Int(n)));
        assert_eq!(mean(&mut ints(&[1, 2])), Ok(some(2)));
        assert_eq!(mean(&mut ints(&[1, 2, 2])), Ok(some(2)));
        assert_eq!(mean(&mut ints(&[-1, -2])), Ok(some(-1)));
        assert_eq!(mean(&mut ints(&[-1, -2, -2])), Ok(some(-2)));
        assert_eq!(mean(&mut Vec::new()), Ok(Value::None));
    }

    #[test]
    fn a_number_parses_within_64_bits() {
        let parse = |text: &str| of_kind(Number::Int, Asks::Parse, &Value::text(text)).expect("a text");
        assert_eq!(parse("-42"), Value::Some(Arc::new(Value::Int(-42))));
        assert_eq!(parse("9223372036854775808"), Value::None);
        assert_eq!(parse("+1"), Value::None);
        assert_eq!(parse("-"), Value::None);
        assert_eq!(parse("١"), Value::None);
    }

    #[test]
    fn the_least_number_divided_by_minus_one_is_outside_64_bits() {
        let least = || Value::Int(i64::MIN);
        assert!(bin(Bin::Div, &least(), &Value::Int(-1), &mut 0).is_err());
        assert_eq!(bin(Bin::Rem, &least(), &Value::Int(-1), &mut 0), Ok(Value::Int(0)));
    }
}
