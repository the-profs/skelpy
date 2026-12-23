//! The operators and the library (docs/reference.md, "The library"): what each kind can be asked, and nothing else.
//! The type checker holds a program to the list; a value that is not what a method asks for is said as it stops.

use super::Stop;
use super::data::{self, Ask};
use crate::text;
use crate::value::list::List;
use crate::value::number::{
    BitsOp, DIGITS, Decimal, Float, FloatOp, Number, OneOp, Rounding, Whole, WholeOp, bits_of, bits_op, one_op,
    whole_op,
};
use crate::value::{Currency, Value};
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

    fn order(self, ordering: Ordering) -> Option<bool> {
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
        Value::Personal(_) => "personal",
        Value::Locked { .. } => "locked",
        Value::Forgotten => "forgotten",
        Value::Sealed => "sealed",
        Value::Time(_) => "time",
        Value::Duration(_) => "duration",
        Value::Date(_) => "date",
        Value::Zoned(_) => "zoned",
        Value::Bytes(_) => "bytes",
        Value::Tuple(_) => "tuple",
        Value::Map(_) => "map",
        Value::Set(_) => "set",
        Value::Tag(_) => "tag",
        Value::List(_) => "list",
        Value::Rec(_) => "rec",
    }
}

/// A number a result that 64 bits cannot hold stops at, with the server's log saying why.
pub(crate) fn checked(n: Option<i64>, op: &str) -> Result<i64, Stop> {
    n.ok_or_else(|| Stop::said(format!("{op} gives a number outside 64 bits")))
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
        Asks::Of => kind
            .convert(value)
            .ok_or_else(|| Stop::said(format!("{} is not held by {name}, which holds {}", value.show(), kind.range()))),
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
            Bin::Add => x.add(y),
            Bin::Sub => x.add(&y.neg()),
            Bin::Mul => x.mul(y),
            _ => return None,
        }
        .map(Value::Decimal),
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

/// Two values of one kind in their order: numbers, amounts of one currency, times, and texts by their characters.
pub(crate) fn order(a: &Value, b: &Value) -> Result<Ordering, Stop> {
    match (a, b) {
        (Value::Int(left), Value::Int(right))
        | (Value::Time(left), Value::Time(right))
        | (Value::Duration(left), Value::Duration(right)) => Ok(left.cmp(right)),
        (Value::Date(left), Value::Date(right)) => Ok(left.cmp(right)),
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
        _ => Err(Stop::said(format!("cannot order {} and {}", kind(a), kind(b)))),
    }
}

/// Whether a value among these is one a person took back, `forget`, of a kind that reads as no empty value: a `Date`, a
/// `Time`, an `Id`, or what was worked out of one. An expression goes on without it, so a person forgotten stops
/// nothing that others count on.
pub(crate) fn unknown(values: &[&Value]) -> bool {
    values.iter().any(|value| matches!(value, Value::Forgotten))
}

/// An operator of two values.
pub(crate) fn bin(op: Bin, a: &Value, b: &Value) -> Result<Value, Stop> {
    let text = op.text();
    match op {
        Bin::Eq | Bin::Ne => {
            if [a, b].iter().any(|value| matches!(value, Value::None | Value::Some(_))) {
                return Err(Stop::said(
                    "cannot compare an Option: a row that may be missing is tested with `is some` or `is none`, or named with `is some(found)`",
                ));
            }
            if !unknown(&[a, b]) && matches!(a, Value::Tag(_)) != matches!(b, Value::Tag(_)) {
                return Err(Stop::said("cannot compare a tag with another type"));
            }
            return Ok(Value::Bool((a == b) == (op == Bin::Eq)));
        }
        Bin::And => return Ok(Value::Bool(a.is_truthy() && b.is_truthy())),
        Bin::Or => return Ok(Value::Bool(a.is_truthy() || b.is_truthy())),
        _ => {}
    }
    if let Some(result) = numbers(op, a, b) {
        return result;
    }
    if let Some(result) = data::bin(op, a, b) {
        return result;
    }
    match (a, b) {
        (Value::Money { amount: x, currency }, Value::Money { amount: y, currency: other }) if currency == other => {
            if let Some(held) = op.order(x.cmp(y)) {
                return Ok(Value::Bool(held));
            }
            let currency = *currency;
            match op {
                Bin::Add => return Ok(Value::Money { amount: checked(x.checked_add(*y), text)?, currency }),
                Bin::Sub => return Ok(Value::Money { amount: checked(x.checked_sub(*y), text)?, currency }),
                _ => {}
            }
        }
        _ => {}
    }
    // What is worked out of a forgotten value is as unknown as it is, and stands in no order to any other.
    if unknown(&[a, b]) {
        return Ok(if op.order(Ordering::Equal).is_some() { Value::Bool(false) } else { Value::Forgotten });
    }
    match (a, b, op) {
        (Value::Money { amount, currency }, Value::Int(n), Bin::Mul)
        | (Value::Int(n), Value::Money { amount, currency }, Bin::Mul) => {
            return Ok(Value::Money { amount: checked(amount.checked_mul(*n), text)?, currency: *currency });
        }
        (Value::Money { .. }, _, Bin::Div | Bin::Rem) | (_, Value::Money { .. }, Bin::Div | Bin::Rem) => {
            return Err(Stop::said("money cannot be divided"));
        }
        (Value::Time(_) | Value::Duration(_) | Value::Date(_) | Value::Zoned(_), _, op)
            if op.order(Ordering::Equal).is_some() =>
        {
            return Ok(Value::Bool(op.order(order(a, b)?).unwrap_or_default()));
        }
        (Value::Text(x), Value::Text(y), Bin::Add) => return Ok(Value::text(format!("{x}{y}"))),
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

/// The row of `first` or `last`: of the rows whose body holds, the one with the smallest field `by` (or the largest),
/// the earliest of those that tie (or the latest); without `by`, the first or the last in order.
pub(crate) fn chosen(rows: &[Value], held: &[Value], last: bool, by: Option<&str>) -> Result<Value, Stop> {
    let mut best: Option<(&Value, Value)> = None;
    for (row, holds) in rows.iter().zip(held) {
        if !holds.is_truthy() {
            continue;
        }
        let Some(by) = by else {
            if last || best.is_none() {
                best = Some((row, Value::None));
            }
            continue;
        };
        let key = row.reveal().field(by).map_or(Value::None, |key| key.reveal().clone());
        let better = match &best {
            None => true,
            // A row whose field was forgotten comes after every row that has one, whichever is asked for.
            Some((_, best_key)) if unknown(&[&key]) => last && unknown(&[best_key]),
            Some((_, best_key)) if unknown(&[best_key]) => true,
            Some((_, best_key)) if last => order(&key, best_key)?.is_ge(),
            Some((_, best_key)) => order(&key, best_key)?.is_lt(),
        };
        if better {
            best = Some((row, key));
        }
    }
    Ok(best.map_or(Value::None, |(row, _)| Value::Some(Arc::new(row.clone()))))
}

/// A method of the library asked of a value with these arguments, each revealed; none when the value is not of a
/// kind the method is of.
pub(crate) fn library(recv: &Value, lib: Lib, args: &[Value]) -> Result<Option<Value>, Stop> {
    let text = |at: usize| match args.get(at) {
        Some(Value::Text(text)) => Some(&**text),
        _ => None,
    };
    let int = |at: usize| match args.get(at) {
        Some(Value::Int(n)) => Some(*n),
        _ => None,
    };
    Ok(match (recv, lib) {
        (Value::Text(s), Lib::Length) => Some(Value::Int(i64::try_from(s.chars().count()).unwrap_or(i64::MAX))),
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
                (Some(Value::Decimal(rate)), Lib::Times) => Some(*rate),
                (Some(Value::Decimal(share)), _) => share.hundredth(),
                (Some(Value::Int(share)), Lib::Percent) => {
                    Decimal::of_parts(i128::from(*share), 0).and_then(|n| n.hundredth())
                }
                _ => return Ok(None),
            };
            let Some(rounding) = text(1).and_then(Rounding::of) else { return Ok(None) };
            let name = if lib == Lib::Times { "times" } else { "percent" };
            let amount = rate.and_then(|rate| rate.of_amount(*amount, rounding));
            Some(Value::Money { amount: checked(amount, name)?, currency: *currency })
        }
        (Value::Money { amount, currency }, Lib::Split) => match int(0) {
            Some(n) => Some(split(*amount, *currency, n)?),
            None => None,
        },
        (Value::Duration(ms), Lib::Abs) => Some(Value::Duration(checked(ms.checked_abs(), "abs")?)),
        (Value::Forgotten, _) => Some(Value::Forgotten),
        (_, Lib::Data(what)) => return data::ask(recv, what, args),
        (Value::Bytes(_) | Value::Map(_) | Value::Set(_), Lib::Length) => data::length(recv),
        _ => match number_library(recv, lib, args)? {
            None if args.iter().any(|arg| unknown(&[arg])) => Some(Value::Forgotten),
            made => made,
        },
    })
}

// A method of the library asked of a number.
fn number_library(recv: &Value, lib: Lib, args: &[Value]) -> Result<Option<Value>, Stop> {
    let Some(kind) = Number::of_value(recv) else { return Ok(None) };
    let int = |at: usize| match args.get(at) {
        Some(Value::Int(n)) => Some(*n),
        _ => None,
    };
    let places = |at: usize| {
        let Some(n) = int(at) else { return Ok(None) };
        match u32::try_from(n) {
            Ok(n) if n <= DIGITS => Ok(Some(n)),
            _ => Err(Stop::said(format!("a number has 0 to {DIGITS} digits after its point, and not {n}"))),
        }
    };
    let rounding = |at: usize| match args.get(at) {
        Some(Value::Text(text)) => Rounding::of(text),
        _ => None,
    };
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
        _ => return Ok(None),
    };
    let name = match lib {
        Lib::Abs => "abs",
        Lib::Round => "round",
        Lib::Fixed => "fixed",
        Lib::Divide => "divide",
        _ => "a method",
    };
    held(result, name, kind).map(Some)
}

// An amount in `n` parts that sum back to it: each the amount divided toward zero, and the smallest units left given
// one each to the first parts.
fn split(amount: i64, currency: Currency, n: i64) -> Result<Value, Stop> {
    if n < 1 {
        return Err(Stop::said("an amount is split into one part or more"));
    }
    if n > 10_000 {
        return Err(Stop::said("an amount is split into at most 10000 parts"));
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
        assert!(bin(Bin::Div, &least(), &Value::Int(-1)).is_err());
        assert_eq!(bin(Bin::Rem, &least(), &Value::Int(-1)), Ok(Value::Int(0)));
    }
}
