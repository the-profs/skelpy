//! The operators and the library (docs/reference.md, "The library"): what each kind can be asked, and nothing else.
//! The type checker holds a program to the list; a value that is not what a method asks for is said as it stops.

use super::Stop;
use crate::text;
use crate::value::list::List;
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
            "and" => Bin::And,
            "or" => Bin::Or,
            _ => return None,
        })
    }

    fn text(self) -> &'static str {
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
            Bin::And => "and",
            Bin::Or => "or",
        }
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
    Split,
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
            _ => return None,
        })
    }
}

/// The kind of a value as a mistake of an operator says it.
pub(crate) fn kind(value: &Value) -> &'static str {
    match value {
        Value::Int(_) => "int",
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
        Value::Tag(_) => "tag",
        Value::List(_) => "list",
        Value::Rec(_) => "rec",
    }
}

/// A number a result that 64 bits cannot hold stops at, with the server's log saying why.
pub(crate) fn checked(n: Option<i64>, op: &str) -> Result<i64, Stop> {
    n.ok_or_else(|| Stop::said(format!("{op} gives a number outside 64 bits")))
}

fn wide(n: i128, op: &str) -> Result<i64, Stop> {
    checked(i64::try_from(n).ok(), op)
}

/// Two values of one kind in their order: numbers, amounts of one currency, and texts by their characters.
pub(crate) fn order(a: &Value, b: &Value) -> Result<Ordering, Stop> {
    match (a, b) {
        (Value::Int(left), Value::Int(right)) => Ok(left.cmp(right)),
        (Value::Money { amount: left, currency }, Value::Money { amount: right, currency: other })
            if currency == other =>
        {
            Ok(left.cmp(right))
        }
        (Value::Text(left), Value::Text(right)) => Ok(text::order(left, right)),
        _ => Err(Stop::said(format!("cannot order {} and {}", kind(a), kind(b)))),
    }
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
            if matches!(a, Value::Tag(_)) != matches!(b, Value::Tag(_)) {
                return Err(Stop::said("cannot compare a tag with another type"));
            }
            return Ok(Value::Bool((a == b) == (op == Bin::Eq)));
        }
        Bin::And => return Ok(Value::Bool(a.is_truthy() && b.is_truthy())),
        Bin::Or => return Ok(Value::Bool(a.is_truthy() || b.is_truthy())),
        _ => {}
    }
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => {
            let (x, y) = (*x, *y);
            match op {
                Bin::Add => return Ok(Value::Int(checked(x.checked_add(y), text)?)),
                Bin::Sub => return Ok(Value::Int(checked(x.checked_sub(y), text)?)),
                Bin::Mul => return Ok(Value::Int(checked(x.checked_mul(y), text)?)),
                Bin::Div => {
                    if y == 0 {
                        return Err(Stop::said("division by zero"));
                    }
                    return Ok(Value::Int(checked(x.checked_div(y), text)?));
                }
                Bin::Rem => {
                    if y == 0 {
                        return Err(Stop::said("division by zero"));
                    }
                    // The remainder has the sign of what is divided; of the least number by -1 it is 0.
                    return Ok(Value::Int(x.wrapping_rem(y)));
                }
                _ => {}
            }
            if let Some(held) = op.order(x.cmp(&y)) {
                return Ok(Value::Bool(held));
            }
        }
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
    match (a, b, op) {
        (Value::Money { amount, currency }, Value::Int(n), Bin::Mul) => {
            return Ok(Value::Money { amount: checked(amount.checked_mul(*n), text)?, currency: *currency });
        }
        (Value::Money { .. }, _, Bin::Div | Bin::Rem) | (_, Value::Money { .. }, Bin::Div | Bin::Rem) => {
            return Err(Stop::said("money cannot be divided"));
        }
        (Value::Text(x), Value::Text(y), Bin::Add) => return Ok(Value::text(format!("{x}{y}"))),
        (Value::List(x), Value::List(y), Bin::Add) => {
            return Ok(Value::List(x.iter().chain(y.iter()).cloned().collect()));
        }
        _ => {}
    }
    Err(Stop::said(format!("cannot {text} {} and {}", kind(a), kind(b))))
}

/// The mean of `Int`s or of amounts of one currency, to the nearest unit, a half up; none of no values.
pub(crate) fn mean(values: &[Value]) -> Result<Value, Stop> {
    let Some(first) = values.first() else { return Ok(Value::None) };
    let mut total: i128 = 0;
    for value in values {
        total += i128::from(match value {
            Value::Int(n) => *n,
            Value::Money { amount, .. } => *amount,
            _ => return Err(Stop::said("mean expects Int or Money")),
        });
    }
    let n = i128::try_from(values.len()).unwrap_or(i128::MAX);
    // The floor of (2 total + n) / 2n, which goes down for a total below zero too.
    let quotient = (2 * total + n).div_euclid(2 * n);
    let unit = wide(quotient, "mean")?;
    let value = match first {
        Value::Money { currency, .. } => Value::Money { amount: unit, currency: *currency },
        _ => Value::Int(unit),
    };
    Ok(Value::Some(Arc::new(value)))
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
            Some((_, best_key)) if last => order(&key, best_key)?.is_ge(),
            Some((_, best_key)) => order(&key, best_key)?.is_lt(),
        };
        if better {
            best = Some((row, key));
        }
    }
    Ok(best.map_or(Value::None, |(row, _)| Value::Some(Arc::new(row.clone()))))
}

/// The number a text writes: digits, with a minus before them, and nothing else; none for anything else, and for a
/// number beyond the 64 bits an `Int` holds.
pub(crate) fn parse_int(text: &str) -> Value {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || digits.len() > 19 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Value::None;
    }
    text.parse::<i64>().map_or(Value::None, |n| Value::Some(Arc::new(Value::Int(n))))
}

/// A whole number divided, rounded as it says: `down` toward zero, `up` away from it, `half_up` to the nearer and
/// away from zero at a half, and anything else to the nearer and the even one at a half.
fn divide(n: i128, d: i128, rounding: &str) -> i128 {
    let q = n / d;
    let r = n % d;
    if r == 0 {
        return q;
    }
    let away = if (n < 0) == (d < 0) { q + 1 } else { q - 1 };
    match rounding {
        "down" => return q,
        "up" => return away,
        _ => {}
    }
    let twice = r.abs() * 2;
    let half = d.abs();
    let up = match twice.cmp(&half) {
        Ordering::Less => false,
        Ordering::Greater => true,
        Ordering::Equal => rounding == "half_up" || q % 2 != 0,
    };
    if up { away } else { q }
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
        (Value::Money { amount, currency }, Lib::Percent) => match (int(0), text(1)) {
            (Some(p), Some(rounding)) => Some(Value::Money {
                amount: wide(divide(i128::from(*amount) * i128::from(p), 100, rounding), "percent")?,
                currency: *currency,
            }),
            _ => None,
        },
        (Value::Money { amount, currency }, Lib::Split) => match int(0) {
            Some(n) => Some(split(*amount, *currency, n)?),
            None => None,
        },
        _ => None,
    })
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
    use super::{Bin, bin, divide, mean, parse_int};
    use crate::value::Value;
    use std::sync::Arc;

    #[test]
    fn a_number_is_rounded_as_it_says() {
        assert_eq!(divide(250, 100, "half_even"), 2);
        assert_eq!(divide(350, 100, "half_even"), 4);
        assert_eq!(divide(250, 100, "half_up"), 3);
        assert_eq!(divide(-250, 100, "half_up"), -3);
        assert_eq!(divide(-251, 100, "down"), -2);
        assert_eq!(divide(-251, 100, "up"), -3);
    }

    #[test]
    fn a_mean_is_to_the_nearest_unit_a_half_up() {
        let ints = |xs: &[i64]| xs.iter().map(|n| Value::Int(*n)).collect::<Vec<_>>();
        let some = |n| Value::Some(Arc::new(Value::Int(n)));
        assert_eq!(mean(&ints(&[1, 2])), Ok(some(2)));
        assert_eq!(mean(&ints(&[1, 2, 2])), Ok(some(2)));
        assert_eq!(mean(&ints(&[-1, -2])), Ok(some(-1)));
        assert_eq!(mean(&ints(&[-1, -2, -2])), Ok(some(-2)));
        assert_eq!(mean(&[]), Ok(Value::None));
    }

    #[test]
    fn a_number_parses_within_64_bits() {
        assert_eq!(parse_int("-42"), Value::Some(Arc::new(Value::Int(-42))));
        assert_eq!(parse_int("9223372036854775808"), Value::None);
        assert_eq!(parse_int("+1"), Value::None);
        assert_eq!(parse_int("-"), Value::None);
        assert_eq!(parse_int("١"), Value::None);
    }

    #[test]
    fn the_least_number_divided_by_minus_one_is_outside_64_bits() {
        let least = || Value::Int(i64::MIN);
        assert!(bin(Bin::Div, &least(), &Value::Int(-1)).is_err());
        assert_eq!(bin(Bin::Rem, &least(), &Value::Int(-1)), Ok(Value::Int(0)));
    }
}
