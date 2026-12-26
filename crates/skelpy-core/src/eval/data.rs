//! What the kinds of data besides the numbers are asked: times, days, and zones, bytes, tuples, maps, and sets
//! (docs/reference.md, "The library"). The checker holds a program to what each has; what it cannot know, a day
//! past the calendar's end, stops the effect and is said.

use super::Stop;
use super::library::{Bin, Nothing};
use crate::hash::Hash;
use crate::value::key::{Key, map_of, set_of};
use crate::value::number::{Fixed, Width};
use crate::value::time::{Date, TimeOfDay, Zoned, parse_duration};
use crate::value::tree::Tree;
use crate::value::{Value, base64, base64_url, hex, unbase64, unbase64_url, unhex};
use crate::zones::{Zone, read_time};
use std::sync::Arc;

/// A method of a kind of data, or of a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    InZone,
    Unix,
    Year,
    Month,
    Day,
    Weekday,
    Hour,
    Minute,
    Second,
    PlusDays,
    PlusMonths,
    PlusYears,
    At,
    Start,
    Time,
    Date,
    TimeOfDay,
    Offset,
    Zone,
    Bytes,
    Slice,
    List,
    Hex,
    Base64,
    Base64Url,
    Hash(Hash),
    Keyed(Hash),
    Text,
    Has,
    With,
    Without,
    Within,
    Keys,
    Values,
    Entries,
    Take,
    Skip,
    Reverse,
    Enumerate,
    Zip,
    Chunks,
    Windows,
    IndexOf,
    Join,
    Chars,
    Lines,
    Codes,
    Plain,
    Split,
    SplitOnce,
    Replace,
    Repeat,
    PadStart,
    PadEnd,
}

impl Ask {
    /// The method of this name.
    pub(crate) fn of(name: &str) -> Option<Ask> {
        Some(match name {
            "in_zone" => Ask::InZone,
            "unix" => Ask::Unix,
            "year" => Ask::Year,
            "month" => Ask::Month,
            "day" => Ask::Day,
            "weekday" => Ask::Weekday,
            "hour" => Ask::Hour,
            "minute" => Ask::Minute,
            "second" => Ask::Second,
            "plus_days" => Ask::PlusDays,
            "plus_months" => Ask::PlusMonths,
            "plus_years" => Ask::PlusYears,
            "at" => Ask::At,
            "start" => Ask::Start,
            "time" => Ask::Time,
            "date" => Ask::Date,
            "time_of_day" => Ask::TimeOfDay,
            "offset" => Ask::Offset,
            "zone" => Ask::Zone,
            "bytes" => Ask::Bytes,
            "slice" => Ask::Slice,
            "list" => Ask::List,
            "hex" => Ask::Hex,
            "base64" => Ask::Base64,
            "base64_url" => Ask::Base64Url,
            "sha256" => Ask::Hash(Hash::Sha256),
            "sha512" => Ask::Hash(Hash::Sha512),
            "hmac_sha256" => Ask::Keyed(Hash::Sha256),
            "hmac_sha512" => Ask::Keyed(Hash::Sha512),
            "text" => Ask::Text,
            "has" => Ask::Has,
            "with" => Ask::With,
            "without" => Ask::Without,
            "within" => Ask::Within,
            "keys" => Ask::Keys,
            "values" => Ask::Values,
            "entries" => Ask::Entries,
            "take" => Ask::Take,
            "skip" => Ask::Skip,
            "reverse" => Ask::Reverse,
            "enumerate" => Ask::Enumerate,
            "zip" => Ask::Zip,
            "chunks" => Ask::Chunks,
            "windows" => Ask::Windows,
            "index_of" => Ask::IndexOf,
            "join" => Ask::Join,
            "chars" => Ask::Chars,
            "lines" => Ask::Lines,
            "codes" => Ask::Codes,
            "plain" => Ask::Plain,
            "split_once" => Ask::SplitOnce,
            "replace" => Ask::Replace,
            "repeat" => Ask::Repeat,
            "pad_start" => Ask::PadStart,
            "pad_end" => Ask::PadEnd,
            _ => return None,
        })
    }
}

/// What a kind makes of what it is given, `Date.of(2026, 12, 25)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Make {
    Time,
    Duration,
    Date,
    Zoned,
    Zone,
    TimeOfDay,
    DateOfParts,
    TimeOfDayOfParts,
    Bytes,
    BytesOfHex,
    BytesOfBase64,
    BytesOfBase64Url,
    Map,
    Set,
    TextOfCodes,
    TimeOfUnix,
}

impl Make {
    /// What a kind is asked of itself by this name.
    pub(crate) fn of(kind: &str, name: &str) -> Option<Make> {
        Some(match (kind, name) {
            ("Time", "parse") => Make::Time,
            ("Duration", "parse") => Make::Duration,
            ("Date", "parse") => Make::Date,
            ("Zoned", "parse") => Make::Zoned,
            ("Zone", "parse") => Make::Zone,
            ("TimeOfDay", "parse") => Make::TimeOfDay,
            ("Date", "of_parts") => Make::DateOfParts,
            ("TimeOfDay", "of_parts") => Make::TimeOfDayOfParts,
            ("Bytes", "of") => Make::Bytes,
            ("Bytes", "of_hex") => Make::BytesOfHex,
            ("Bytes", "of_base64") => Make::BytesOfBase64,
            ("Bytes", "of_base64_url") => Make::BytesOfBase64Url,
            ("Map", "of") => Make::Map,
            ("Set", "of") => Make::Set,
            ("Text", "of_codes") => Make::TextOfCodes,
            ("Time", "of_unix") => Make::TimeOfUnix,
            _ => return None,
        })
    }
}

fn count(n: usize) -> Value {
    Value::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

fn option(value: Option<Value>) -> Value {
    value.map_or(Value::None, |value| Value::Some(Arc::new(value)))
}

fn byte(n: u8) -> Value {
    Value::Fixed(Fixed::of_bytes(Width::U8, &[n]).expect("a byte is a u8"))
}

// What an operator of times says when it gives one that is not kept.
#[cold]
fn past(op: Bin) -> Stop {
    Stop::said(format!("{} gives a time outside 64 bits of milliseconds", op.text()))
}

fn day(date: Option<Date>) -> Result<Date, Stop> {
    date.ok_or_else(|| Stop::said("a Date is from the year 1 to the year 9999, and this is outside them"))
}

fn moved(at: Option<Zoned>) -> Result<Value, Stop> {
    at.map(Value::Zoned)
        .ok_or_else(|| Stop::said("a Date is from the year 1 to the year 9999, and this is outside them"))
}

/// A key of a map or a set.
pub(crate) fn key(value: &Value) -> Result<Key, Stop> {
    Key::of(value.clone()).ok_or_else(|| Stop::said(format!("{} is not a key", value.kind_name())))
}

// The key a value is, when a program may look for one: what was forgotten is no key, and nothing is found at it.
fn sought(value: &Value) -> Result<Option<Key>, Stop> {
    if let Value::Forgotten = value { Ok(None) } else { key(value).map(Some) }
}

// What a map or a set has at a key: nothing at one that was forgotten, which is no key.
fn found<'m, V: Clone>(held: &'m Tree<Key, V>, at: &Value) -> Result<Option<&'m V>, Stop> {
    match at {
        Value::Forgotten => Ok(None),
        at if Key::is(at) => Ok(Key::find(held, at)),
        other => Err(Stop::said(format!("{} is not a key", other.kind_name()))),
    }
}

/// A value of a kind made of others or read from a text, each revealed; none when they are not what it is made of.
pub(crate) fn make(what: Make, args: &[Value]) -> Result<Option<Value>, Stop> {
    Ok(Some(match (what, args) {
        (Make::Time, [Value::Text(text)]) => option(read_time(text).map(Value::Time)),
        (Make::TimeOfUnix, [Value::Int(seconds)]) => {
            let ms = seconds.checked_mul(1000);
            Value::Time(ms.ok_or_else(|| Stop::said("Time.of_unix goes past what a Time holds"))?)
        }
        (Make::Duration, [Value::Text(text)]) => option(parse_duration(text).map(Value::Duration)),
        (Make::Date, [Value::Text(text)]) => option(Date::parse(text).map(Value::Date)),
        (Make::Zoned, [Value::Text(text)]) => option(Zoned::parse(text).map(Value::Zoned)),
        (Make::Zone, [Value::Text(text)]) => option(Zone::of(text).map(Value::Zone)),
        (Make::TimeOfDay, [Value::Text(text)]) => option(TimeOfDay::parse(text).map(Value::TimeOfDay)),
        (Make::DateOfParts, [Value::Int(y), Value::Int(m), Value::Int(d)]) => {
            option(Date::of(*y, *m, *d).map(Value::Date))
        }
        (Make::TimeOfDayOfParts, [Value::Int(h), Value::Int(m), rest @ ..]) => {
            let second = match rest {
                [] => 0,
                [Value::Int(s)] => *s,
                _ => return Ok(None),
            };
            option(TimeOfDay::of(*h, *m, second).map(Value::TimeOfDay))
        }
        (Make::BytesOfHex, [Value::Text(text)]) => option(unhex(text).map(|bytes| Value::Bytes(bytes.into()))),
        (Make::BytesOfBase64, [Value::Text(text)]) => option(unbase64(text).map(|bytes| Value::Bytes(bytes.into()))),
        (Make::BytesOfBase64Url, [Value::Text(text)]) => {
            option(unbase64_url(text).map(|bytes| Value::Bytes(bytes.into())))
        }
        (Make::Bytes, [Value::List(items)]) => {
            let bytes: Option<Arc<[u8]>> = items
                .iter()
                .map(|item| match item.reveal() {
                    Value::Fixed(n) if n.width() == Width::U8 => n.bytes().first().copied(),
                    _ => None,
                })
                .collect();
            match bytes {
                Some(bytes) => Value::Bytes(bytes),
                None => return Ok(None),
            }
        }
        // One of a number that is no character is no text.
        (Make::TextOfCodes, [Value::List(items)]) => {
            let c = |item: &Value| match item.reveal() {
                Value::Int(n) => u32::try_from(*n).ok().and_then(char::from_u32),
                _ => None,
            };
            option(items.iter().map(c).collect::<Option<String>>().map(Value::text))
        }
        (Make::Set, [Value::List(items)]) => {
            Value::Set(set_of(items.iter().filter_map(|item| sought(item).transpose()).collect::<Result<_, _>>()?))
        }
        (Make::Map, [Value::List(items)]) => {
            let mut entries = Vec::with_capacity(items.len());
            for item in items.iter() {
                let Value::Tuple(pair) = item.reveal() else { return Ok(None) };
                let [at, value] = &**pair else { return Ok(None) };
                if let Some(at) = sought(at)? {
                    entries.push((at, value.clone()));
                }
            }
            Value::Map(map_of(entries))
        }
        (_, args) if args.iter().any(|arg| matches!(arg, Value::Forgotten)) => Value::Forgotten,
        _ => return Ok(None),
    }))
}

/// A method of a kind of data asked of a value with these arguments, each revealed; none when the value is not of a
/// kind the method is of.
pub(crate) fn ask(recv: &Value, what: Ask, args: &[Value]) -> Result<Option<Value>, Stop> {
    Ok(Some(match (recv, what, args) {
        (Value::Time(at), Ask::InZone, [Value::Zone(zone)]) => Value::Zoned(Zoned { at: *at, zone: *zone }),
        // The second a time is in, whatever part of it is past.
        (Value::Time(at), Ask::Unix, []) => Value::Int(at.div_euclid(1000)),
        (Value::TimeOfDay(time), ..) => return Ok(of_time(*time, what, args)),
        (Value::Date(date), ..) => return of_date(*date, what, args),
        (Value::Zoned(at), ..) => return of_zoned(*at, what, args),
        (Value::Bytes(bytes), ..) => return Ok(of_bytes(bytes, what, args)),
        (Value::Map(map), Ask::Has, [at]) => Value::Bool(found(map, at)?.is_some()),
        (Value::Map(map), Ask::Keys, []) => Value::List(map.iter().map(|(key, _)| key.value().clone()).collect()),
        (Value::Map(map), Ask::Values, []) => Value::List(map.iter().map(|(_, value)| value.clone()).collect()),
        (Value::Map(map), Ask::Entries, []) => Value::List(
            map.iter().map(|(key, value)| Value::Tuple([key.value().clone(), value.clone()].into())).collect(),
        ),
        (Value::Set(set), Ask::Has, [item]) => Value::Bool(found(set, item)?.is_some()),
        (Value::Set(set), Ask::Within, [Value::Set(other)]) => {
            Value::Bool(set.len() <= other.len() && set.iter().all(|(item, ())| other.get(item).is_some()))
        }
        (Value::Set(set), Ask::List, []) => Value::List(set.iter().map(|(item, ())| item.value().clone()).collect()),
        _ => return Ok(None),
    }))
}

/// A map or a set with a key put in, or taken out, of the value and the arguments given to it, each revealed, which it
/// takes: one nothing else holds is changed where it is. None when the value is neither.
pub(crate) fn changed(recv: Value, what: Ask, args: &mut [Value]) -> Result<Option<Value>, Stop> {
    Ok(Some(match (recv, what, args) {
        (Value::Map(mut map), Ask::With, [at, value]) => {
            if let Some(at) = sought(at)? {
                map.put(at, std::mem::take(value));
            }
            Value::Map(map)
        }
        (Value::Map(map), Ask::Without, [at]) => {
            Value::Map(sought(at)?.map_or_else(|| map.clone(), |at| map.remove(&at)))
        }
        (Value::Set(mut set), Ask::With, [item]) => {
            if let Some(item) = sought(item)? {
                set.put(item, ());
            }
            Value::Set(set)
        }
        (Value::Set(set), Ask::Without, [item]) => {
            Value::Set(sought(item)?.map_or_else(|| set.clone(), |item| set.remove(&item)))
        }
        _ => return Ok(None),
    }))
}

fn of_date(date: Date, what: Ask, args: &[Value]) -> Result<Option<Value>, Stop> {
    let (year, month, of_month) = date.parts();
    Ok(Some(match (what, args) {
        (Ask::Year, []) => Value::Int(year),
        (Ask::Month, []) => Value::Int(month),
        (Ask::Day, []) => Value::Int(of_month),
        (Ask::Weekday, []) => Value::Int(date.weekday()),
        (Ask::PlusMonths, [Value::Int(n)]) => Value::Date(day(date.plus_months(*n))?),
        (Ask::PlusYears, [Value::Int(n)]) => Value::Date(day(years(date, *n))?),
        (Ask::At, [Value::TimeOfDay(time), Value::Zone(zone)]) => Value::Zoned(date.at(*time, *zone)),
        (Ask::Start, [Value::Zone(zone)]) => Value::Zoned(date.at(TimeOfDay::MIDNIGHT, *zone)),
        _ => return Ok(None),
    }))
}

// So many years later, as many times twelve months.
fn years(date: Date, n: i64) -> Option<Date> {
    date.plus_months(n.checked_mul(12)?)
}

fn of_time(time: TimeOfDay, what: Ask, args: &[Value]) -> Option<Value> {
    Some(Value::Int(match (what, args) {
        (Ask::Hour, []) => time.hour(),
        (Ask::Minute, []) => time.minute(),
        (Ask::Second, []) => time.second(),
        _ => return None,
    }))
}

fn of_zoned(at: Zoned, what: Ask, args: &[Value]) -> Result<Option<Value>, Stop> {
    Ok(Some(match (what, args) {
        (Ask::Time, []) => Value::Time(at.at),
        (Ask::Date, []) => Value::Date(day(at.date())?),
        (Ask::TimeOfDay, []) => Value::TimeOfDay(at.clock()),
        (Ask::Hour | Ask::Minute | Ask::Second, []) => return Ok(of_time(at.clock(), what, args)),
        (Ask::Weekday, []) => Value::Int(day(at.date())?.weekday()),
        (Ask::Offset, []) => Value::Duration(at.zone.offset_at(at.at)),
        (Ask::Zone, []) => Value::Zone(at.zone),
        (Ask::PlusDays, [Value::Int(n)]) => moved(at.moved(|date| date.plus_days(*n)))?,
        (Ask::PlusMonths, [Value::Int(n)]) => moved(at.moved(|date| date.plus_months(*n)))?,
        (Ask::PlusYears, [Value::Int(n)]) => moved(at.moved(|date| years(date, *n)))?,
        _ => return Ok(None),
    }))
}

/// The bytes from a place to the one before another: what is outside them is not there.
pub(crate) fn slice(bytes: &[u8], from: i64, to: i64) -> &[u8] {
    let place = |n: i64| usize::try_from(n.max(0)).unwrap_or(usize::MAX).min(bytes.len());
    bytes.get(place(from)..place(to)).unwrap_or_default()
}

fn of_bytes(bytes: &Arc<[u8]>, what: Ask, args: &[Value]) -> Option<Value> {
    Some(match (what, args) {
        (Ask::Slice, [Value::Int(from), Value::Int(to)]) => Value::Bytes(slice(bytes, *from, *to).into()),
        (Ask::List, []) => Value::List(bytes.iter().map(|n| byte(*n)).collect()),
        (Ask::Hex, []) => Value::text(hex(bytes)),
        (Ask::Base64, []) => Value::text(base64(bytes)),
        (Ask::Base64Url, []) => Value::text(base64_url(bytes)),
        (Ask::Hash(hash), []) => Value::Bytes(hash.of(bytes).into()),
        (Ask::Keyed(hash), [Value::Bytes(key)]) => Value::Bytes(hash.keyed(key, bytes).into()),
        (Ask::Text, []) => option(std::str::from_utf8(bytes).ok().map(Value::text)),
        _ => return None,
    })
}

/// How many things a kind of data holds; none of a kind that holds none.
pub(crate) fn length(value: &Value) -> Option<Value> {
    Some(count(match value {
        Value::Bytes(bytes) => bytes.len(),
        Value::Map(map) => map.len(),
        Value::Set(set) => set.len(),
        _ => return None,
    }))
}

/// What a map has at a key, or bytes at a place; none of another kind.
pub(crate) fn at(value: &Value, index: &Value) -> Result<Option<Value>, Stop> {
    Ok(match (value, index) {
        (Value::Map(map), at) => found(map, at)?.cloned(),
        (Value::Bytes(bytes), Value::Int(n)) => usize::try_from(*n).ok().and_then(|at| bytes.get(at)).map(|n| byte(*n)),
        _ => None,
    })
}

/// An operator of two times, of two lengths of time, or of one and what it is moved by or taken so many times: none when
/// it is not of them, and `Nothing` when it is and gives none, as `no_moment` says.
#[inline(always)]
#[allow(clippy::inline_always)]
pub(crate) fn moments(op: Bin, a: &Value, b: &Value) -> Option<Result<Value, Nothing>> {
    use Value as V;
    let made = match (op, a, b) {
        (Bin::Sub, V::Time(x), V::Time(y)) | (Bin::Sub, V::Duration(x), V::Duration(y)) => {
            x.checked_sub(*y).map(V::Duration)
        }
        (Bin::Add, V::Time(x), V::Duration(y)) | (Bin::Add, V::Duration(y), V::Time(x)) => {
            x.checked_add(*y).map(V::Time)
        }
        (Bin::Sub, V::Time(x), V::Duration(y)) => x.checked_sub(*y).map(V::Time),
        (Bin::Add, V::Duration(x), V::Duration(y)) => x.checked_add(*y).map(V::Duration),
        (Bin::Mul, V::Duration(x), V::Int(y)) | (Bin::Mul, V::Int(y), V::Duration(x)) => {
            x.checked_mul(*y).map(V::Duration)
        }
        (Bin::Div, V::Duration(x), V::Int(y)) => x.checked_div(*y).map(V::Duration),
        (Bin::Div, V::Duration(x), V::Duration(y)) => x.checked_div(*y).map(V::Int),
        (Bin::Rem, V::Duration(x), V::Duration(y)) => (*y != 0).then(|| V::Duration(x.wrapping_rem(*y))),
        (_, V::Time(x), V::Time(y)) | (_, V::Duration(x), V::Duration(y)) => {
            return op.order(x.cmp(y)).map(|held| Ok(V::Bool(held)));
        }
        _ => return None,
    };
    Some(made.ok_or(Nothing))
}

/// What an operator of times says when it gives nothing, by the second of them.
#[cold]
pub(crate) fn no_moment(op: Bin, b: &Value) -> Stop {
    match (op, b) {
        (Bin::Div | Bin::Rem, Value::Duration(0) | Value::Int(0)) => Stop::said("division by zero"),
        _ => past(op),
    }
}

/// An operator of two values that are not both numbers, amounts, times, texts, or lists; none when it is not of them.
pub(crate) fn bin(op: Bin, a: &Value, b: &Value) -> Option<Result<Value, Stop>> {
    use Value as V;
    let held = |n: Option<i64>, of: &dyn Fn(i64) -> Value| Some(n.map(of).ok_or_else(|| past(op)));
    let days = |day: Date, n: Option<i64>| {
        let made = n.and_then(|n| day.plus_days(n));
        Some(self::day(made).map(V::Date))
    };
    match (op, a, b) {
        (Bin::Sub, V::Zoned(x), V::Zoned(y)) => held(x.at.checked_sub(y.at), &V::Duration),
        (Bin::Add, V::Zoned(x), V::Duration(y)) | (Bin::Add, V::Duration(y), V::Zoned(x)) => {
            held(x.at.checked_add(*y), &|at| V::Zoned(Zoned { at, zone: x.zone }))
        }
        (Bin::Sub, V::Zoned(x), V::Duration(y)) => {
            held(x.at.checked_sub(*y), &|at| V::Zoned(Zoned { at, zone: x.zone }))
        }
        (Bin::Add, V::Date(x), V::Int(n)) | (Bin::Add, V::Int(n), V::Date(x)) => days(*x, Some(*n)),
        (Bin::Sub, V::Date(x), V::Int(n)) => days(*x, n.checked_neg()),
        (Bin::Sub, V::Date(x), V::Date(y)) => Some(Ok(V::Int(x.days() - y.days()))),
        (Bin::Sub, V::TimeOfDay(x), V::TimeOfDay(y)) => Some(Ok(V::Duration(x.ms() - y.ms()))),
        (Bin::Add, V::Bytes(x), V::Bytes(y)) => Some(Ok(V::Bytes([&**x, &**y].concat().into()))),
        // The smaller is put in the larger, whose nodes it shares.
        (Bin::Add, V::Map(x), V::Map(y)) => {
            let (mut both, small) = if y.len() > x.len() { (y.clone(), x) } else { (x.clone(), y) };
            for (key, value) in small {
                // Of a key both have, the value of the second.
                if y.len() <= x.len() || y.get(key).is_none() {
                    both.put(key.clone(), value.clone());
                }
            }
            Some(Ok(V::Map(both)))
        }
        (Bin::BitOr, V::Set(x), V::Set(y)) => {
            let (mut both, small) = if x.len() >= y.len() { (x.clone(), y) } else { (y.clone(), x) };
            small.iter().for_each(|(item, ())| both.put(item.clone(), ()));
            Some(Ok(V::Set(both)))
        }
        (Bin::BitAnd, V::Set(x), V::Set(y)) => {
            let (large, small) = if x.len() >= y.len() { (x, y) } else { (y, x) };
            Some(Ok(V::Set(set_of(
                small.iter().filter(|(item, ())| large.get(*item).is_some()).map(|(item, ())| item.clone()).collect(),
            ))))
        }
        (Bin::Sub, V::Set(x), V::Set(y)) if y.len() < x.len() => {
            Some(Ok(V::Set(y.iter().fold(x.clone(), |all, (item, ())| all.remove(item)))))
        }
        (Bin::Sub, V::Set(x), V::Set(y)) => Some(Ok(V::Set(set_of(
            x.iter().filter(|(item, ())| y.get(*item).is_none()).map(|(item, ())| item.clone()).collect(),
        )))),
        _ => None,
    }
}

/// A `Time` as the clocks of a zone show it, and what is unknown as it is; none of any other value.
pub(super) fn in_zone(at: &Value, zone: Zone) -> Option<Value> {
    match at.reveal() {
        Value::Time(at) => Some(Value::Zoned(Zoned { at: *at, zone })),
        Value::Forgotten => Some(Value::Forgotten),
        _ => None,
    }
}
