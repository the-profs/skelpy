//! The values of a range that a test is tried with, `price in 1 eur..500 eur`: any of them from its first up to its end,
//! which is none of them, by the kind they are of. No list of them is made, as there may be more than any list holds.

use super::super::START;
use super::super::simulate::Random;
use super::draws::Draws;
use super::known::{Known, Said, Sort};
use super::values::{DECIMAL_MOST, FLOAT_LEFT, FLOAT_MOST, FLOAT_RIGHT};
use super::values::{day_said, decimal_of, float_of, length_said, of_float, size, whole_said};
use skelpy_core::value::Value;
use skelpy_core::value::number::{DIGITS, Decimal, Fixed, Float, Whole};
use skelpy_core::value::time::{Date, TimeOfDay};

/// What a value of a range can stand for of what a program writes.
pub(super) fn sort_of(value: &Value) -> Option<Sort> {
    Some(match value {
        Value::Int(_) | Value::Fixed(_) => Sort::Whole,
        Value::Decimal(_) => Sort::Decimal,
        Value::Float(_) => Sort::Float,
        Value::Money { .. } => Sort::Amount,
        Value::Duration(_) | Value::Time(_) => Sort::Length,
        Value::Date(_) => Sort::Day,
        Value::TimeOfDay(_) => Sort::Clock,
        _ => return None,
    })
}

/// A value of a range, made of the numbers that come next: none when it has none, or when they say one that is not in
/// it.
pub(super) fn between(from: &Value, to: &Value, draws: &mut Draws<'_>, known: &Known) -> Option<Value> {
    match (from, to) {
        (Value::Int(from), Value::Int(to)) => {
            let (from, to, said) = (i128::from(*from), i128::from(*to), whole_said(draws));
            let n = whole(from, to, said, draws, one_of(from, to, &known.wholes))?;
            i64::try_from(n).ok().map(Value::Int)
        }
        (Value::Fixed(from), Value::Fixed(to)) => fixed(*from, *to, draws, known).map(Value::Fixed),
        (Value::Decimal(from), Value::Decimal(to)) => decimal(from, to, draws).map(Value::Decimal),
        (Value::Float(from), Value::Float(to)) => float(*from, *to, draws).map(Value::Float),
        (Value::Money { amount: from, currency }, Value::Money { amount: to, .. }) => {
            let said = draws.put(Sort::Amount);
            let said = said.and_then(|said| if let Said::Amount(cents) = said { Some((*cents).into()) } else { None });
            let (from, to) = (i128::from(*from), i128::from(*to));
            let amount = whole(from, to, said, draws, one_of(from, to, &known.amounts))?;
            Some(Value::Money { amount: i64::try_from(amount).ok()?, currency: *currency })
        }
        (Value::Duration(from), Value::Duration(to)) => {
            let said = length_said(draws).map(i128::from);
            let ms = whole((*from).into(), (*to).into(), said, draws, on_the_clock)?;
            i64::try_from(ms).ok().map(Value::Duration)
        }
        (Value::Time(from), Value::Time(to)) => {
            // A length that is written is before the time a test starts at, or after it.
            let (said, before) = (length_said(draws), draws.chosen(|random| random.below(2) == 0) == Some(true));
            let said = said.map(|ms| i128::from(START) + if before { -i128::from(ms) } else { ms.into() });
            after(*from, *to, said, draws, on_the_clock).map(Value::Time)
        }
        (Value::Date(from), Value::Date(to)) => {
            let days = after(from.days(), to.days(), day_said(draws).map(i128::from), draws, of_a_calendar)?;
            Date::of_days(days).map(Value::Date)
        }
        (Value::TimeOfDay(from), Value::TimeOfDay(to)) => {
            let said = draws.put(Sort::Clock);
            let said = said.and_then(|said| if let Said::Clock(time) = said { Some(time.ms().into()) } else { None });
            let ms = after(from.ms(), to.ms(), said, draws, on_the_clock)?;
            TimeOfDay::of_ms(ms).map(Value::TimeOfDay)
        }
        _ => None,
    }
}

// A whole number of a range: `said`, when it is one of them, and else its first or its last now and then, and most of
// the time one that `choose` makes of any of them. The simplest is the nearest to 0.
fn whole(
    from: i128,
    to: i128,
    said: Option<i128>,
    draws: &mut Draws<'_>,
    choose: impl FnOnce(&mut Random, i128) -> i128,
) -> Option<i128> {
    let most = to.checked_sub(1).filter(|most| from <= *most)?;
    let said = said.filter(|n| (from..=most).contains(n));
    Some(draws.whole(from, most, said, |random| match random.below(16) {
        0 => from,
        1 => most,
        _ => {
            let any = from.saturating_add_unsigned(random.up_to(most.abs_diff(from)));
            choose(random, any)
        }
    }))
}

// One of a range that 0 is no simpler than any other of, as of times: the simplest is the first.
fn after(
    from: i64,
    to: i64,
    said: Option<i128>,
    draws: &mut Draws<'_>,
    choose: impl FnOnce(&mut Random, i128) -> i128,
) -> Option<i64> {
    let first = i128::from(from);
    let said = said.map(|n| n - first);
    let after = whole(0, i128::from(to) - first, said, draws, |random, any| choose(random, first + any) - first)?;
    i64::try_from(first + after).ok()
}

// Any of a range most of the time, and else one that is near 0, at an end, or named by the program.
fn one_of(from: i128, to: i128, known: &[u128]) -> impl FnOnce(&mut Random, i128) -> i128 {
    let most = from.unsigned_abs().max(to.saturating_sub(1).unsigned_abs());
    move |random, any| {
        if random.below(4) > 0 {
            return any;
        }
        let size = i128::try_from(size(random, most, known)).unwrap_or(i128::MAX);
        if from < 0 && random.below(2) == 0 { -size } else { size }
    }
}

// A time, or a length of it, as often to the hour, to the minute, and to the second as it is to the millisecond.
fn on_the_clock(random: &mut Random, any: i128) -> i128 {
    any - any.rem_euclid([1, 1000, 60_000, 3_600_000][random.below(4)])
}

// A day, now and then the last of its month, which a program that counts days is wrong at.
fn of_a_calendar(random: &mut Random, any: i128) -> i128 {
    let last = || {
        let (year, month, _) = Date::of_days(i64::try_from(any).ok()?)?.parts();
        Date::of(year, month, 1)?.plus_months(1)?.plus_days(-1)
    };
    if random.below(4) > 0 { any } else { last().map_or(any, |last| last.days().into()) }
}

fn fixed(from: Fixed, to: Fixed, draws: &mut Draws<'_>, known: &Known) -> Option<Fixed> {
    let said = whole_said(draws);
    let (first, end) = (from.whole(), to.whole());
    if let (Some(first), Some(end)) = (first.signed(), end.signed()) {
        let n = whole(first, end, said, draws, one_of(first, end, &known.wholes))?;
        return Fixed::of(from.width(), Whole::of(n));
    }
    // Of a `U128` above what has a sign, by how far it is from the first.
    let most = end.size.checked_sub(1)?.checked_sub(first.size)?;
    let said = said.and_then(|n| u128::try_from(n).ok()?.checked_sub(first.size)).filter(|after| *after <= most);
    let after = draws.number(most, |random| match random.below(16) {
        _ if said.is_some() => said.unwrap_or(0),
        0 => 0,
        1 => most,
        2..=5 => size(random, most, &known.wholes),
        _ => random.up_to(most),
    });
    Fixed::of(from.width(), Whole { minus: false, size: first.size + after })
}

fn decimal(from: &Decimal, to: &Decimal, draws: &mut Draws<'_>) -> Option<Decimal> {
    if from >= to {
        return None;
    }
    let said = draws.put(Sort::Decimal);
    let said = said.and_then(|said| if let Said::Decimal(n) = said { Some(n) } else { None });
    let said = said.filter(|n| (from..to).contains(n));
    let made = draws.chosen(|random| {
        if let Some(said) = said {
            return said.parts();
        }
        // Of the digits after the point that its ends have, of fewer, or of a few more.
        let written = from.parts().1.max(to.parts().1);
        let places = match random.below(4) {
            0 => random.below(usize::from(written) + 1),
            1 => usize::from(written) + random.below(12),
            _ => usize::from(written) + random.below(3),
        };
        let any = |places: u8| {
            let (least, end) = (units(from, places)?, units(to, places)?);
            let most = end.checked_sub(1).filter(|most| least <= *most)?;
            Some((least.saturating_add_unsigned(random.up_to(most.abs_diff(least))), places))
        };
        (0..=u8::try_from(places).unwrap_or(0)).rev().find_map(any).unwrap_or_else(|| from.parts())
    });
    let at = draws.row.len();
    let places = draws.next(DIGITS.into(), made.map(|(_, places)| places.into()));
    let units = draws.whole(-DECIMAL_MOST, DECIMAL_MOST, made.map(|(units, _)| units), |_| 0);
    Some(decimal_of(draws, at, places, units)).filter(|n| (from..to).contains(&n))
}

// The least whole number of units with so many digits after the point that a decimal is not above.
fn units(n: &Decimal, places: u8) -> Option<i128> {
    let (units, scale) = n.parts();
    let Some(fewer) = scale.checked_sub(places) else {
        let units = units.checked_mul(10i128.checked_pow(u32::from(places - scale))?)?;
        return (units.abs() <= DECIMAL_MOST).then_some(units);
    };
    let unit = 10i128.checked_pow(fewer.into())?;
    Some(units.div_euclid(unit) + i128::from(units.rem_euclid(unit) > 0))
}

fn float(from: Float, to: Float, draws: &mut Draws<'_>) -> Option<Float> {
    if from >= to {
        return None;
    }
    let said = draws.put(Sort::Float);
    let said = said.and_then(|said| if let Said::Float(n) = said { Some(*n) } else { None });
    let said = said.filter(|n| (from..to).contains(n));
    let made = draws.chosen(|random| {
        // Each end by its part, as the length of a wide range may be more than a `Float` holds.
        let part = random.roll();
        let any = from.get() * (1.0 - part) + to.get() * part;
        // Of a few digits most of the time, as a program writes one.
        let short = format!("{any:.0$e}", random.below(5)).parse().ok().filter(|_| random.below(4) > 0);
        let made = short.into_iter().chain([any]).filter_map(Float::of).find(|n| (from..to).contains(n));
        of_float(said.or(made).unwrap_or(from).get())
    });
    let at = draws.row.len();
    let moved = draws.next(FLOAT_LEFT + FLOAT_RIGHT, made.map(|(moved, _)| moved));
    let digits = draws.whole(-FLOAT_MOST, FLOAT_MOST, made.map(|(_, digits)| digits), |_| 0);
    Some(float_of(draws, at, moved, digits)).filter(|n| (from..to).contains(n))
}
