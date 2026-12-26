//! The bytes of a value, read as `docs/spec/values.md` says, and shown as its text, so a case says in words what a
//! frame holds. This reader is the suite's own, written from the specification and not from a build of Skelpy, so it
//! measures every build the same way; `conformance/spec/values.json` holds the examples it and the builds agree on.

use std::cmp::Ordering;
use std::fmt::Write;

// The names of the zones, each before the first space or `=` of its line, which the specification says a `zoned` holds.
const ZONES: &str = include_str!("../../../crates/skelpy-core/data/offsets.txt");

// How deep a value may nest, itself the first level.
const DEEPEST: usize = 512;

// The first and the last day a `date` holds, 0001-01-01 and 9999-12-31, in days since 1970-01-01.
const FIRST_DAY: i32 = -719_162;
const LAST_DAY: i32 = 2_932_896;

/// Why bytes are not a value.
#[derive(Debug, PartialEq, Eq)]
pub struct NotAValue(pub String);

/// A value, as its bytes say it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// `none`.
    None,
    /// `true` or `false`.
    Bool(bool),
    /// A whole number.
    Int(i64),
    /// A whole number of a fixed size: how many bytes it has, whether it has a sign, and its digits.
    Fixed(usize, bool, String),
    /// An exact decimal: its units, and how many of their digits are after the point.
    Decimal(i128, u8),
    /// The bits of a finite number of 64 bits.
    Float(u64),
    /// An instant, in milliseconds since 1970.
    Time(i64),
    /// A length of time, in milliseconds.
    Duration(i64),
    /// A day, in days since 1970-01-01.
    Date(i32),
    /// An instant, in milliseconds since 1970, and the zone it is read in.
    Zoned(i64, String),
    /// A time of day, in milliseconds after midnight.
    TimeOfDay(i64),
    /// A time zone, by its name.
    Zone(String),
    /// Bytes.
    Bytes(Vec<u8>),
    /// A text.
    Text(String),
    /// An `Id`.
    Id([u8; 16]),
    /// An amount in the minor unit of its currency.
    Money(i64, String),
    /// A list.
    List(Vec<Value>),
    /// A tuple.
    Tuple(Vec<Value>),
    /// A map: each key and its value, in the order of the keys.
    Map(Vec<(Value, Value)>),
    /// A set, in the order of its keys.
    Set(Vec<Value>),
    /// A record, with its type and version when it has one, and its fields in the order of the bytes.
    Rec(Option<(String, i64)>, Vec<(String, Value)>),
    /// A tag.
    Tag(String),
    /// A tag with the values it holds.
    Held(String, Vec<Value>),
    /// `some` of a value.
    Some(Box<Value>),
    /// `ok` of a value.
    Ok(Box<Value>),
    /// `err` of a value.
    Err(Box<Value>),
    /// A person's value, whose it is, the value, and the end of the day it is kept until, when it is kept for a time.
    Personal(Box<Value>, Box<Value>, Option<i64>),
    /// A person's value that `forget` cleared.
    Forgotten,
    /// A person's value sent to a window that is not theirs.
    Sealed,
    /// A person's value sealed with their key: whose it is, its sealed bytes, and the end of its day.
    Locked(Box<Value>, Vec<u8>, Option<i64>),
}

impl Value {
    /// A field of a record, by its name: the first of that name.
    pub fn field(&self, name: &str) -> Option<&Value> {
        match self {
            Value::Rec(_, fields) => fields.iter().find(|(key, _)| key == name).map(|(_, value)| value),
            _ => None,
        }
    }

    /// Whether the value is of a kind that only a log of format 6 holds, bytes 17 to 32, or holds one.
    pub fn has_newer_kinds(&self) -> bool {
        match self {
            Value::Fixed(..)
            | Value::Decimal(..)
            | Value::Float(_)
            | Value::Time(_)
            | Value::Duration(_)
            | Value::Date(_)
            | Value::Zoned(..)
            | Value::TimeOfDay(_)
            | Value::Zone(_)
            | Value::Bytes(_)
            | Value::Tuple(_)
            | Value::Map(_)
            | Value::Set(_)
            | Value::Held(..)
            | Value::Ok(_)
            | Value::Err(_) => true,
            Value::List(items) => items.iter().any(Value::has_newer_kinds),
            Value::Rec(_, fields) => fields.iter().any(|(_, value)| value.has_newer_kinds()),
            Value::Some(inner) | Value::Personal(_, inner, _) => inner.has_newer_kinds(),
            Value::None
            | Value::Bool(_)
            | Value::Int(_)
            | Value::Text(_)
            | Value::Id(_)
            | Value::Money(..)
            | Value::Tag(_)
            | Value::Forgotten
            | Value::Sealed
            | Value::Locked(..) => false,
        }
    }

    // Where the kind of a key goes among the others; none for a value that is no key.
    fn rank(&self) -> Option<u8> {
        Some(match self {
            Value::Bool(_) => 0,
            Value::Int(_) => 1,
            Value::Fixed(..) => 2,
            Value::Decimal(..) => 3,
            Value::Float(_) => 4,
            Value::Text(_) => 5,
            Value::Id(_) => 6,
            Value::Money(..) => 7,
            Value::Tag(_) => 8,
            Value::Held(_, held) if held.iter().all(|item| item.rank().is_some()) => 8,
            Value::Time(_) => 9,
            Value::Duration(_) => 10,
            Value::Date(_) => 11,
            Value::TimeOfDay(_) => 12,
            Value::Zone(_) => 13,
            Value::Bytes(_) => 14,
            Value::Tuple(items) if items.iter().all(|item| item.rank().is_some()) => 15,
            _ => return None,
        })
    }

    // Two keys in the order of the keys.
    fn key_order(&self, other: &Value) -> Ordering {
        // JavaScript's order of two strings, by their units of 16 bits.
        let units = |a: &str, b: &str| a.encode_utf16().cmp(b.encode_utf16());
        match (self, other) {
            (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
            (Value::Int(a), Value::Int(b))
            | (Value::Time(a), Value::Time(b))
            | (Value::Duration(a), Value::Duration(b))
            | (Value::TimeOfDay(a), Value::TimeOfDay(b)) => a.cmp(b),
            // Those with a sign are first, then those of fewer bytes.
            (Value::Fixed(size, sign, a), Value::Fixed(other_size, other_sign, b)) => {
                (!sign, size).cmp(&(!other_sign, other_size)).then_with(|| digits_order(a, b))
            }
            (Value::Decimal(..), Value::Decimal(..)) => digits_order(&self.digits(), &other.digits()),
            (Value::Float(a), Value::Float(b)) => f64::from_bits(*a).total_cmp(&f64::from_bits(*b)),
            (Value::Text(a), Value::Text(b)) | (Value::Tag(a), Value::Tag(b)) | (Value::Zone(a), Value::Zone(b)) => {
                units(a, b)
            }
            (Value::Id(a), Value::Id(b)) => a.cmp(b),
            (Value::Money(a, currency), Value::Money(b, other)) => currency.cmp(other).then(a.cmp(b)),
            (Value::Date(a), Value::Date(b)) => a.cmp(b),
            (Value::Bytes(a), Value::Bytes(b)) => a.cmp(b),
            (Value::Tuple(a), Value::Tuple(b)) => each_order(a, b),
            // A tag by its name, and then by what it holds, which is less than any of it when it holds nothing.
            (Value::Tag(name), Value::Held(other, _)) => units(name, other).then(Ordering::Less),
            (Value::Held(name, _), Value::Tag(other)) => units(name, other).then(Ordering::Greater),
            (Value::Held(name, a), Value::Held(other, b)) => units(name, other).then_with(|| each_order(a, b)),
            _ => self.rank().cmp(&other.rank()),
        }
    }

    // The digits of a decimal, with a point when some are after it; none of another kind.
    fn digits(&self) -> String {
        let Value::Decimal(units, scale) = self else { return String::new() };
        let digits = format!("{:0>width$}", units.unsigned_abs(), width = usize::from(*scale) + 1);
        let (whole, part) = digits.split_at(digits.len() - usize::from(*scale));
        let (sign, point) = (if *units < 0 { "-" } else { "" }, if part.is_empty() { "" } else { "." });
        format!("{sign}{whole}{point}{part}")
    }

    /// The text of a value, as a case writes it.
    pub fn text(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        match self {
            Value::None => out.push_str("none"),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Value::Int(n) => {
                let _ = write!(out, "{n}");
            }
            Value::Fixed(bytes, sign, digits) => {
                let _ = write!(out, "{}{}({digits})", if *sign { 'i' } else { 'u' }, bytes * 8);
            }
            Value::Decimal(..) => {
                let _ = write!(out, "decimal({})", self.digits());
            }
            Value::Float(bits) => {
                let _ = write!(out, "float({})", shortest(f64::from_bits(*bits)));
            }
            Value::Time(ms) => {
                let _ = write!(out, "time({ms})");
            }
            Value::Duration(ms) => {
                let _ = write!(out, "duration({ms})");
            }
            Value::Date(days) => {
                let (year, month, day) = calendar(*days);
                let _ = write!(out, "date({year:04}-{month:02}-{day:02})");
            }
            Value::Zoned(ms, zone) => {
                let _ = write!(out, "zoned({ms}, {})", quoted(zone));
            }
            Value::TimeOfDay(ms) => {
                let _ = write!(out, "time_of_day({})", clock(*ms));
            }
            Value::Zone(zone) => {
                let _ = write!(out, "zone({})", quoted(zone));
            }
            Value::Bytes(bytes) => {
                out.push_str("bytes(");
                hex(bytes, out);
                out.push(')');
            }
            Value::Text(text) => out.push_str(&quoted(text)),
            Value::Id(bytes) => {
                out.push('#');
                hex(bytes, out);
            }
            Value::Money(amount, currency) => {
                let _ = write!(out, "money({amount}, {})", quoted(currency));
            }
            Value::List(items) => many(out, "[", items, ']', Value::write),
            Value::Tuple(items) => many(out, "tuple(", items, ')', Value::write),
            Value::Set(keys) => many(out, "set(", keys, ')', Value::write),
            Value::Map(entries) => many(out, "map(", entries, ')', |(key, value), out| {
                key.write(out);
                out.push_str(": ");
                value.write(out);
            }),
            Value::Rec(ty, fields) => {
                if let Some((name, version)) = ty {
                    let _ = write!(out, "{name}@{version}");
                }
                many(out, "{", fields, '}', |(name, value), out| {
                    let _ = write!(out, "{name}: ");
                    value.write(out);
                });
            }
            Value::Tag(name) => {
                let _ = write!(out, ".{name}");
            }
            Value::Held(name, held) => many(out, &format!(".{name}("), held, ')', Value::write),
            Value::Some(value) | Value::Ok(value) | Value::Err(value) => {
                out.push_str(match self {
                    Value::Some(_) => "some(",
                    Value::Ok(_) => "ok(",
                    _ => "err(",
                });
                value.write(out);
                out.push(')');
            }
            Value::Personal(owner, value, until) => {
                out.push_str("personal(");
                owner.write(out);
                out.push_str(", ");
                value.write(out);
                if let Some(day) = until {
                    let _ = write!(out, ", until {day}");
                }
                out.push(')');
            }
            Value::Forgotten => out.push_str("forgotten"),
            Value::Sealed => out.push_str("sealed"),
            Value::Locked(owner, bytes, until) => {
                out.push_str("locked(");
                owner.write(out);
                let _ = write!(out, ", {} bytes", bytes.len());
                if let Some(day) = until {
                    let _ = write!(out, ", until {day}");
                }
                out.push(')');
            }
        }
    }
}

// The order of two lists of keys: of the first that differ, and else the shorter first.
fn each_order(a: &[Value], b: &[Value]) -> Ordering {
    let differ = a.iter().zip(b).map(|(a, b)| a.key_order(b)).find(|order| order.is_ne());
    differ.unwrap_or_else(|| a.len().cmp(&b.len()))
}

// What is held between two brackets, each written by `item`, after `, ` but the first.
fn many<T>(out: &mut String, open: &str, held: &[T], close: char, item: impl Fn(&T, &mut String)) {
    out.push_str(open);
    for (i, one) in held.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        item(one, out);
    }
    out.push(close);
}

// Two hex digits for each byte.
fn hex(bytes: &[u8], out: &mut String) {
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
}

// Two numbers by the value their digits write, `-12`, `0.05`, without a zero that changes nothing.
fn digits_order(a: &str, b: &str) -> Ordering {
    match (a.strip_prefix('-'), b.strip_prefix('-')) {
        (Some(a), Some(b)) => digits_order(b, a),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => {
            let [(whole, part), (other_whole, other_part)] =
                [a, b].map(|digits| digits.split_once('.').unwrap_or((digits, "")));
            // Of two whole parts the longer is the larger; the digits after the point are in the order of their places.
            (whole.len(), whole, part).cmp(&(other_whole.len(), other_whole, other_part))
        }
    }
}

fn leap(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

// The days of each month of a year.
fn months(year: i32) -> [i32; 12] {
    [31, if leap(year) { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
}

// The days before a year, from the first of the year 1.
fn days_before(year: i32) -> i32 {
    let past = year - 1;
    past * 365 + past / 4 - past / 100 + past / 400
}

// The year, the month, and the day of the month of a day a `date` holds, by the days since 1970-01-01.
fn calendar(days: i32) -> (i32, usize, i32) {
    let mut left = days - FIRST_DAY;
    // A year has at most 366 days, so this is the year of the day or one before it.
    let mut year = left / 366 + 1;
    while days_before(year + 1) <= left {
        year += 1;
    }
    left -= days_before(year);
    let mut month = 1;
    for length in months(year) {
        if left < length {
            break;
        }
        left -= length;
        month += 1;
    }
    (year, month, left + 1)
}

// The days since 1970-01-01 of a day as its text writes it, `2026-12-25`; none of a text that is no day of a calendar.
fn days_of(text: &str) -> Option<i32> {
    let mut parts = text
        .split('-')
        .map(|part| part.bytes().all(|byte| byte.is_ascii_digit()).then(|| part.parse::<i32>().ok()).flatten());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    let month = usize::try_from(month).ok()?;
    let held = |length: &i32| (1..=*length).contains(&day);
    if parts.next().is_some() || text.len() != 10 || year == 0 {
        return None;
    }
    let lengths = months(year);
    lengths.get(month.checked_sub(1)?).filter(|length| held(length))?;
    Some(FIRST_DAY + days_before(year) + lengths[..month - 1].iter().sum::<i32>() + day - 1)
}

// So many milliseconds are a day.
const DAY: i64 = 86_400_000;

// A time of day as ISO 8601 writes it, `09:30`, with the seconds and the thousandths of one that it has.
fn clock(ms: i64) -> String {
    let mut out = format!("{:02}:{:02}", ms / 3_600_000, ms / 60_000 % 60);
    let (second, part) = (ms / 1000 % 60, ms % 1000);
    if second != 0 || part != 0 {
        let _ = write!(out, ":{second:02}");
    }
    if part != 0 {
        let _ = write!(out, ".{part:03}");
    }
    out
}

// The milliseconds after midnight of a time of day, as `clock` writes it.
fn clock_of(text: &str) -> Option<u32> {
    let mut parts = text.split([':', '.']);
    let mut next = || parts.next().map_or(Some(0), |part| part.parse::<i64>().ok());
    let ms = ((next()? * 60 + next()?) * 60 + next()?) * 1000 + next()?;
    (clock(ms) == text && ms < DAY).then(|| u32::try_from(ms).ok()).flatten()
}

// Whether a text is a zone in its one form: a name of the list, or an offset, `+01:00`.
fn is_zone(text: &str) -> bool {
    let named = |line: &str| line.split([' ', '=']).next() == Some(text);
    if !text.starts_with(['+', '-']) {
        return !text.is_empty() && ZONES.lines().any(named);
    }
    let two = |at: usize, most: u8| {
        text.get(at..at + 2).is_some_and(|two| {
            two.bytes().all(|byte| byte.is_ascii_digit()) && two.parse::<u8>().is_ok_and(|n| n <= most)
        })
    };
    text.len() == 6 && text.get(3..4) == Some(":") && two(1, 23) && two(4, 59) && text != "-00:00"
}

// A finite number as JavaScript writes one: its shortest digits, with an exponent from 10 to the 21st and below 10 to
// the minus 6th.
fn shortest(n: f64) -> String {
    let size = n.abs();
    if size != 0.0 && !(1e-6..1e21).contains(&size) {
        let text = format!("{n:e}");
        return if size < 1.0 { text } else { text.replace('e', "e+") };
    }
    n.to_string()
}

/// The one value the bytes hold; what is left after it is refused.
pub fn decode(bytes: &[u8]) -> Result<Value, NotAValue> {
    let mut reader = Reader { bytes, at: 0, depth: 0 };
    let value = reader.value()?;
    if reader.at != bytes.len() {
        return Err(NotAValue(format!("{} bytes after the value", bytes.len() - reader.at)));
    }
    Ok(value)
}

/// The text of the one value the bytes hold; what is left after it is refused.
pub fn text_of(bytes: &[u8]) -> Result<String, NotAValue> {
    decode(bytes).map(|value| value.text())
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    // How many values the one read is inside of.
    depth: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], NotAValue> {
        if n > self.bytes.len() - self.at {
            return Err(NotAValue(format!(
                "{n} bytes asked at {}, and {} are left",
                self.at,
                self.bytes.len() - self.at
            )));
        }
        let piece = &self.bytes[self.at..self.at + n];
        self.at += n;
        Ok(piece)
    }

    fn u8(&mut self) -> Result<u8, NotAValue> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<usize, NotAValue> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    }

    fn i64(&mut self) -> Result<i64, NotAValue> {
        let b = self.take(8)?;
        Ok(i64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    }

    fn text(&mut self) -> Result<String, NotAValue> {
        let n = self.u32()?;
        let bytes = self.take(n)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| NotAValue("a text that is not UTF-8".to_string()))
    }

    // A count of items, which cannot be more than the bytes left, as each takes one at least.
    fn count(&mut self) -> Result<usize, NotAValue> {
        let n = self.u32()?;
        if n > self.bytes.len() - self.at {
            return Err(NotAValue(format!("{n} items, and {} bytes are left", self.bytes.len() - self.at)));
        }
        Ok(n)
    }

    // A key of a map or a set, which goes after the one before it.
    fn key(&mut self, before: Option<&Value>) -> Result<Value, NotAValue> {
        let key = self.value()?;
        if key.rank().is_none() {
            return Err(NotAValue(format!("{} is no key", key.text())));
        }
        match before {
            Some(before) if before.key_order(&key).is_ge() => {
                Err(NotAValue(format!("the key {} after {}", key.text(), before.text())))
            }
            _ => Ok(key),
        }
    }

    fn value(&mut self) -> Result<Value, NotAValue> {
        if self.depth == DEEPEST {
            return Err(NotAValue(format!("a value more than {DEEPEST} deep")));
        }
        self.depth += 1;
        let value = self.of_kind();
        self.depth -= 1;
        value
    }

    fn of_kind(&mut self) -> Result<Value, NotAValue> {
        let kind = self.u8()?;
        Ok(match kind {
            0 => Value::None,
            1 => Value::Bool(self.u8()? == 1),
            2 => Value::Int(self.i64()?),
            3 => Value::Text(self.text()?),
            4 => {
                let mut id = [0; 16];
                id.copy_from_slice(self.take(16)?);
                Value::Id(id)
            }
            5 => {
                let amount = self.i64()?;
                let currency = self.text()?;
                if currency.len() != 3 || !currency.bytes().all(|byte| byte.is_ascii_uppercase()) {
                    return Err(NotAValue(format!("a currency that is not three capital letters, {currency}")));
                }
                Value::Money(amount, currency)
            }
            6 => {
                let n = self.count()?;
                Value::List((0..n).map(|_| self.value()).collect::<Result<_, _>>()?)
            }
            7 => Value::Rec(None, self.fields()?),
            8 => Value::Tag(self.text()?),
            9 => Value::Some(Box::new(self.value()?)),
            28 => Value::Ok(Box::new(self.value()?)),
            29 => Value::Err(Box::new(self.value()?)),
            30 => {
                let name = self.text()?;
                let n = self.count()?;
                if n == 0 {
                    return Err(NotAValue(format!("the tag {name} with nothing it holds, which is a tag alone")));
                }
                Value::Held(name, (0..n).map(|_| self.value()).collect::<Result<_, _>>()?)
            }
            10 | 15 => {
                let until = if kind == 15 { Some(self.i64()?) } else { None };
                let owner = self.value()?;
                Value::Personal(Box::new(owner), Box::new(self.value()?), until)
            }
            11 => Value::Forgotten,
            12 => {
                let name = self.text()?;
                let version = self.i64()?;
                Value::Rec(Some((name, version)), self.fields()?)
            }
            13 => Value::Sealed,
            14 | 16 => {
                let until = if kind == 16 { Some(self.i64()?) } else { None };
                let owner = self.value()?;
                let n = self.u32()?;
                Value::Locked(Box::new(owner), self.take(n)?.to_vec(), until)
            }
            17..=19 => self.number(kind)?,
            20..=27 | 31 | 32 => self.data(kind)?,
            other => return Err(NotAValue(format!("no kind is the byte {other}"))),
        })
    }

    // A number of a kind besides `int`.
    fn number(&mut self, kind: u8) -> Result<Value, NotAValue> {
        Ok(match kind {
            17 => {
                let code = self.u8()?;
                let (n, sign) = (usize::from(code & 0x7f), code & 0x80 == 0);
                if !matches!(n, 1 | 2 | 4 | 8 | 16) || (n == 8 && sign) {
                    return Err(NotAValue(format!("no width is the byte {code}")));
                }
                let bytes = self.take(n)?;
                // The bytes above those it has are its sign.
                let fill = if sign && bytes[n - 1] & 0x80 != 0 { 0xff } else { 0 };
                let mut wide = [fill; 16];
                wide[..n].copy_from_slice(bytes);
                let digits =
                    if sign { i128::from_le_bytes(wide).to_string() } else { u128::from_le_bytes(wide).to_string() };
                Value::Fixed(n, sign, digits)
            }
            18 => {
                let scale = self.u8()?;
                let mut units = [0; 16];
                units.copy_from_slice(self.take(16)?);
                let units = i128::from_le_bytes(units);
                let digits = units.unsigned_abs().to_string();
                if digits.len() > 38 || scale > 38 || (scale > 0 && digits.ends_with('0')) {
                    return Err(NotAValue(format!("{units} with {scale} digits after its point is not a form of one")));
                }
                Value::Decimal(units, scale)
            }
            _ => {
                let mut bits = [0; 8];
                bits.copy_from_slice(self.take(8)?);
                let bits = u64::from_le_bytes(bits);
                if !f64::from_bits(bits).is_finite() || bits == 1 << 63 {
                    return Err(NotAValue("a float that is not finite, or a zero with a sign".into()));
                }
                Value::Float(bits)
            }
        })
    }

    // The name of a zone, in its one form.
    fn zone(&mut self) -> Result<String, NotAValue> {
        let zone = self.text()?;
        if !is_zone(&zone) {
            return Err(NotAValue(format!("a zone that is none, or is not in its one form, {zone}")));
        }
        Ok(zone)
    }

    // A kind of time, bytes, a tuple, a map, or a set.
    fn data(&mut self, kind: u8) -> Result<Value, NotAValue> {
        Ok(match kind {
            20 => Value::Time(self.i64()?),
            21 => Value::Duration(self.i64()?),
            22 => {
                let b = self.take(4)?;
                let days = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                if !(FIRST_DAY..=LAST_DAY).contains(&days) {
                    return Err(NotAValue(format!("the day {days}, which is not of the years 1 to 9999")));
                }
                Value::Date(days)
            }
            23 => {
                let at = self.i64()?;
                Value::Zoned(at, self.zone()?)
            }
            31 => {
                let ms = i64::try_from(self.u32()?).unwrap_or(i64::MAX);
                if ms >= DAY {
                    return Err(NotAValue(format!("the time of day {ms}, which is past the end of the day")));
                }
                Value::TimeOfDay(ms)
            }
            32 => Value::Zone(self.zone()?),
            24 => {
                let n = self.u32()?;
                Value::Bytes(self.take(n)?.to_vec())
            }
            25 => {
                let n = self.count()?;
                if n < 2 {
                    return Err(NotAValue(format!("a tuple of {n}")));
                }
                Value::Tuple((0..n).map(|_| self.value()).collect::<Result<_, _>>()?)
            }
            26 => {
                let mut entries: Vec<(Value, Value)> = Vec::new();
                for _ in 0..self.count()? {
                    let key = self.key(entries.last().map(|(key, _)| key))?;
                    entries.push((key, self.value()?));
                }
                Value::Map(entries)
            }
            _ => {
                let mut keys: Vec<Value> = Vec::new();
                for _ in 0..self.count()? {
                    let key = self.key(keys.last())?;
                    keys.push(key);
                }
                Value::Set(keys)
            }
        })
    }

    fn fields(&mut self) -> Result<Vec<(String, Value)>, NotAValue> {
        let n = self.count()?;
        (0..n).map(|_| Ok((self.text()?, self.value()?))).collect()
    }
}

/// The bytes of the value a text writes, as it writes it: keys out of their order, a tuple of one, or a zone that is
/// none are written so, which a case sends to see them refused. A `locked` value is not written by its text, which does
/// not hold its bytes.
pub fn bytes_of(text: &str) -> Result<Vec<u8>, NotAValue> {
    let mut writer = Writer { text, at: 0, out: Vec::new() };
    writer.value()?;
    writer.space();
    if writer.at != text.len() {
        return Err(NotAValue(format!("more after the value at {} of {text}", writer.at)));
    }
    Ok(writer.out)
}

struct Writer<'a> {
    text: &'a str,
    at: usize,
    out: Vec<u8>,
}

impl Writer<'_> {
    fn rest(&self) -> &str {
        &self.text[self.at..]
    }

    fn space(&mut self) {
        self.at += self.rest().len() - self.rest().trim_start().len();
    }

    fn mistake(&self, what: &str) -> NotAValue {
        NotAValue(format!("expected {what} at {} of {}", self.at, self.text))
    }

    fn eat(&mut self, word: &str) -> Result<(), NotAValue> {
        self.space();
        if !self.rest().starts_with(word) {
            return Err(self.mistake(word));
        }
        self.at += word.len();
        Ok(())
    }

    fn peek(&mut self) -> Option<char> {
        self.space();
        self.rest().chars().next()
    }

    fn name(&mut self) -> Result<String, NotAValue> {
        self.space();
        let len = self.rest().find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(self.rest().len());
        if len == 0 || self.rest().starts_with(|c: char| c.is_ascii_digit()) {
            return Err(self.mistake("a name"));
        }
        let name = self.rest()[..len].to_string();
        self.at += len;
        Ok(name)
    }

    fn integer(&mut self) -> Result<i64, NotAValue> {
        self.space();
        let len = self
            .rest()
            .char_indices()
            .find(|&(i, c)| !(c.is_ascii_digit() || (i == 0 && c == '-')))
            .map_or(self.rest().len(), |(i, _)| i);
        let number = self.rest()[..len].parse().map_err(|_| self.mistake("a whole number of 64 bits"))?;
        self.at += len;
        Ok(number)
    }

    fn quoted(&mut self) -> Result<String, NotAValue> {
        self.space();
        let mut end = None;
        let mut escaped = false;
        for (i, c) in self.rest().char_indices().skip(1) {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                end = Some(i);
                break;
            }
        }
        let end = end.filter(|_| self.rest().starts_with('"')).ok_or_else(|| self.mistake("a text in quotes"))?;
        let text: String = serde_json::from_str(&self.rest()[..=end]).map_err(|_| self.mistake("a text in quotes"))?;
        self.at += end + 1;
        Ok(text)
    }

    fn put_text(&mut self, text: &str) {
        self.out.extend_from_slice(&u32::try_from(text.len()).unwrap_or(u32::MAX).to_le_bytes());
        self.out.extend_from_slice(text.as_bytes());
    }

    fn put_count(&mut self, at: usize, n: usize) {
        self.out[at..at + 4].copy_from_slice(&u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes());
    }

    // Items in brackets, `[a, b]` or `{a: 1}`, each written by `item`, their count before them.
    fn items(&mut self, close: char, item: fn(&mut Self) -> Result<(), NotAValue>) -> Result<(), NotAValue> {
        let count_at = self.out.len();
        self.out.extend_from_slice(&[0; 4]);
        let mut n = 0;
        if self.peek() == Some(close) {
            self.at += 1;
        } else {
            loop {
                item(self)?;
                n += 1;
                if self.peek() == Some(',') {
                    self.at += 1;
                    continue;
                }
                self.eat(&close.to_string())?;
                break;
            }
        }
        self.put_count(count_at, n);
        Ok(())
    }

    // A key and its value, `"a": 1`.
    fn entry(&mut self) -> Result<(), NotAValue> {
        self.value()?;
        self.eat(":")?;
        self.value()
    }

    fn field(&mut self) -> Result<(), NotAValue> {
        let name = self.name()?;
        self.put_text(&name);
        self.eat(":")?;
        self.value()
    }

    fn value(&mut self) -> Result<(), NotAValue> {
        match self.peek().ok_or_else(|| self.mistake("a value"))? {
            '"' => {
                let text = self.quoted()?;
                self.out.push(3);
                self.put_text(&text);
            }
            '#' => {
                self.at += 1;
                let id = self.rest().get(..32).and_then(unhex).ok_or_else(|| self.mistake("32 hex digits"))?;
                self.out.push(4);
                self.out.extend_from_slice(&id);
                self.at += 32;
            }
            '-' | '0'..='9' => {
                let n = self.integer()?;
                self.out.push(2);
                self.out.extend_from_slice(&n.to_le_bytes());
            }
            '[' => {
                self.at += 1;
                self.out.push(6);
                self.items(']', Self::value)?;
            }
            '{' => {
                self.at += 1;
                self.out.push(7);
                self.items('}', Self::field)?;
            }
            '.' => {
                self.at += 1;
                // A tag of a module is named with it, `.shapes.Circle`.
                let mut name = self.name()?;
                while self.rest().starts_with('.') {
                    self.at += 1;
                    name = format!("{name}.{}", self.name()?);
                }
                // What it holds is written against its name, `.Circle(2)`.
                let holds = self.rest().starts_with('(');
                self.out.push(if holds { 30 } else { 8 });
                self.put_text(&name);
                if holds {
                    self.at += 1;
                    self.items(')', Self::value)?;
                }
            }
            _ => self.word()?,
        }
        Ok(())
    }

    // What is between the parenthesis after a word and the one that closes it.
    fn inside(&mut self) -> Result<String, NotAValue> {
        self.eat("(")?;
        let end = self.rest().find(')').ok_or_else(|| self.mistake("a )"))?;
        let inside = self.rest()[..end].to_string();
        self.at += end + 1;
        Ok(inside)
    }

    // A number of a kind besides `int`, after the word that says its kind.
    fn number(&mut self, word: &str) -> Result<(), NotAValue> {
        match word {
            "decimal" => {
                let digits = self.inside()?;
                let (whole, part) = digits.split_once('.').unwrap_or((&digits, ""));
                let units: i128 = format!("{whole}{part}").parse().map_err(|_| self.mistake("a decimal"))?;
                self.out.extend_from_slice(&[18, u8::try_from(part.len()).map_err(|_| self.mistake("a decimal"))?]);
                self.out.extend_from_slice(&units.to_le_bytes());
            }
            "float" => {
                let n: f64 = self.inside()?.parse().map_err(|_| self.mistake("a float"))?;
                self.out.push(19);
                self.out.extend_from_slice(&n.to_le_bytes());
            }
            _ => {
                let digits = self.inside()?;
                let bytes = word[1..].parse::<u8>().unwrap_or(8) / 8;
                let signed = word.starts_with('i');
                let wide = if signed {
                    digits.parse::<i128>().map(i128::to_le_bytes)
                } else {
                    digits.parse::<u128>().map(u128::to_le_bytes)
                };
                let wide = wide.map_err(|_| self.mistake("a whole number"))?;
                self.out.extend_from_slice(&[17, if signed { bytes } else { bytes | 0x80 }]);
                self.out.extend_from_slice(&wide[..usize::from(bytes)]);
            }
        }
        Ok(())
    }

    // A kind of time, bytes, a tuple, a map, or a set, after the word that says it.
    fn data(&mut self, word: &str) -> Result<(), NotAValue> {
        match word {
            "time" | "duration" => {
                self.eat("(")?;
                let ms = self.integer()?;
                self.eat(")")?;
                self.out.push(if word == "time" { 20 } else { 21 });
                self.out.extend_from_slice(&ms.to_le_bytes());
            }
            "date" => {
                let days = days_of(&self.inside()?).ok_or_else(|| self.mistake("a day, 2026-12-25"))?;
                self.out.push(22);
                self.out.extend_from_slice(&days.to_le_bytes());
            }
            "zoned" => {
                self.eat("(")?;
                let at = self.integer()?;
                self.eat(",")?;
                let zone = self.quoted()?;
                self.eat(")")?;
                self.out.push(23);
                self.out.extend_from_slice(&at.to_le_bytes());
                self.put_text(&zone);
            }
            "time_of_day" => {
                let ms = clock_of(&self.inside()?).ok_or_else(|| self.mistake("a time of day, 09:30"))?;
                self.out.push(31);
                self.out.extend_from_slice(&ms.to_le_bytes());
            }
            "zone" => {
                self.eat("(")?;
                let zone = self.quoted()?;
                self.eat(")")?;
                self.out.push(32);
                self.put_text(&zone);
            }
            "bytes" => {
                let digits = self.inside()?;
                let bytes = unhex(&digits).ok_or_else(|| self.mistake("two hex digits for each byte"))?;
                self.out.push(24);
                self.out.extend_from_slice(&u32::try_from(bytes.len()).unwrap_or(u32::MAX).to_le_bytes());
                self.out.extend_from_slice(&bytes);
            }
            "tuple" | "set" => {
                self.eat("(")?;
                self.out.push(if word == "tuple" { 25 } else { 27 });
                self.items(')', Self::value)?;
            }
            _ => {
                self.eat("(")?;
                self.out.push(26);
                self.items(')', Self::entry)?;
            }
        }
        Ok(())
    }

    fn word(&mut self) -> Result<(), NotAValue> {
        let word = self.name()?;
        match word.as_str() {
            "none" => self.out.push(0),
            "decimal" | "float" | "i8" | "i16" | "i32" | "i128" | "u8" | "u16" | "u32" | "u64" | "u128" => {
                self.number(&word)?;
            }
            "time" | "duration" | "date" | "zoned" | "time_of_day" | "zone" | "bytes" | "tuple" | "map" | "set" => {
                self.data(&word)?;
            }
            "true" | "false" => self.out.extend_from_slice(&[1, u8::from(word == "true")]),
            "forgotten" => self.out.push(11),
            "sealed" => self.out.push(13),
            "some" | "ok" | "err" => {
                self.eat("(")?;
                self.out.push(match word.as_str() {
                    "some" => 9,
                    "ok" => 28,
                    _ => 29,
                });
                self.value()?;
                self.eat(")")?;
            }
            "money" => {
                self.eat("(")?;
                let amount = self.integer()?;
                self.eat(",")?;
                let currency = self.quoted()?;
                self.eat(")")?;
                self.out.push(5);
                self.out.extend_from_slice(&amount.to_le_bytes());
                self.put_text(&currency);
            }
            "personal" => {
                self.eat("(")?;
                let kind_at = self.out.len();
                self.out.push(10);
                let mut whose = Writer { text: self.text, at: self.at, out: Vec::new() };
                whose.value()?;
                whose.eat(",")?;
                whose.value()?;
                self.at = whose.at;
                if self.peek() == Some(',') {
                    self.at += 1;
                    self.eat("until")?;
                    let day = self.integer()?;
                    self.out[kind_at] = 15;
                    self.out.extend_from_slice(&day.to_le_bytes());
                }
                self.out.extend_from_slice(&whose.out);
                self.eat(")")?;
            }
            _ => {
                // A record with a type, `Order@2{...}`.
                self.eat("@")?;
                let version = self.integer()?;
                self.eat("{")?;
                self.out.push(12);
                self.put_text(&word);
                self.out.extend_from_slice(&version.to_le_bytes());
                self.items('}', Self::field)?;
            }
        }
        Ok(())
    }
}

// The bytes that hex digits write, two for each; none of a text of anything else.
fn unhex(digits: &str) -> Option<Vec<u8>> {
    if !digits.len().is_multiple_of(2) || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    (0..digits.len()).step_by(2).map(|at| u8::from_str_radix(&digits[at..at + 2], 16).ok()).collect()
}

// A text in double quotes, escaped as JSON escapes it.
fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Spec {
        values: Vec<Example>,
        refused: Vec<Refused>,
    }
    #[derive(Deserialize)]
    struct Example {
        text: String,
        hex: String,
    }
    #[derive(Deserialize)]
    struct Refused {
        why: String,
        hex: String,
    }

    fn bytes(hex: &str) -> Vec<u8> {
        unhex(hex).expect("hex")
    }

    fn spec() -> Spec {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../spec/values.json");
        serde_json::from_str(&std::fs::read_to_string(path).expect("the examples are there")).expect("they are JSON")
    }

    #[test]
    fn every_example_reads_as_its_text() {
        let spec = spec();
        assert!(spec.values.len() > 20);
        for example in &spec.values {
            assert_eq!(text_of(&bytes(&example.hex)).as_deref(), Ok(example.text.as_str()), "{}", example.hex);
        }
    }

    #[test]
    fn bytes_that_are_not_a_value_are_refused() {
        for example in spec().refused {
            assert!(text_of(&bytes(&example.hex)).is_err(), "{}", example.why);
        }
    }

    #[test]
    fn every_text_but_a_locked_one_writes_its_bytes() {
        for example in spec().values.iter().filter(|example| !example.text.starts_with("locked")) {
            assert_eq!(bytes_of(&example.text), Ok(bytes(&example.hex)), "{}", example.text);
        }
        assert!(bytes_of("{qty: }").is_err());
        assert!(bytes_of("[1, 2] 3").is_err());
        assert!(bytes_of("#0123456789abcdef0123456789abcé0").is_err());
    }

    // Two keys of a set, each as its text, in the order they are given.
    fn set_of(a: &str, b: &str) -> Result<String, NotAValue> {
        text_of(&bytes_of(&format!("set({a}, {b})")).expect("a text that writes a set"))
    }

    #[test]
    fn keys_are_read_in_one_order_and_no_other() {
        let id = |last: &str| format!("#0123456789abcdef0123456789abcd{last}");
        let (low, high) = (id("00"), id("ff"));
        // Each after the one before it, those of one kind together.
        let ordered = [
            "false",
            "true",
            "-9223372036854775808",
            "-1",
            "2",
            "10",
            "i8(-128)",
            "i8(127)",
            "i16(-1)",
            "i32(-1)",
            "i128(-170141183460469231731687303715884105728)",
            "i128(-9)",
            "i128(9)",
            "i128(10)",
            "u8(0)",
            "u8(9)",
            "u8(10)",
            "u16(0)",
            "u32(0)",
            "u64(0)",
            "u128(0)",
            "u128(340282366920938463463374607431768211455)",
            "decimal(-99999999999999999999999999999999999999)",
            "decimal(-1.5)",
            "decimal(-1.25)",
            "decimal(-0.00000000000000000000000000000000000001)",
            "decimal(0)",
            "decimal(0.00000000000000000000000000000000000001)",
            "decimal(0.05)",
            "decimal(0.5)",
            "decimal(1)",
            "decimal(1.25)",
            "decimal(1.5)",
            "decimal(9.99)",
            "decimal(10)",
            "decimal(99999999999999999999999999999999999999)",
            "float(-1e+300)",
            "float(-1.5)",
            "float(0)",
            "float(5e-324)",
            "float(10)",
            r#""""#,
            r#""B""#,
            r#""a""#,
            r#""ab""#,
            r#""é""#,
            // The two units of U+1F600 are below the one of U+FF5E, and its bytes above.
            "\"\u{1f600}\"",
            "\"\u{ff5e}\"",
            &low,
            &high,
            r#"money(5, "EUR")"#,
            r#"money(-5, "USD")"#,
            r#"money(5, "USD")"#,
            ".Held",
            ".Paid",
            "time(-1)",
            "time(1)",
            "duration(-1)",
            "duration(1)",
            "date(0001-01-01)",
            "date(1969-12-31)",
            "date(9999-12-31)",
            "bytes()",
            "bytes(00)",
            "bytes(00ff)",
            "bytes(01)",
            r#"tuple(1, "a")"#,
            r#"tuple(1, "a", false)"#,
            r#"tuple(1, "b")"#,
            r#"tuple(2, "a")"#,
            "tuple(tuple(1, 2), 3)",
        ];
        for (at, a) in ordered.iter().enumerate() {
            for (other, b) in ordered.iter().enumerate() {
                let read = set_of(a, b);
                assert_eq!(read.is_ok(), at < other, "{a}, {b}: {read:?}");
            }
        }
        let anna = format!("personal({low}, 1)");
        for no_key in ["none", "some(1)", "[]", "{}", "map()", "set()", "zoned(0, \"UTC\")", "forgotten", &anna] {
            assert!(text_of(&bytes_of(&format!("set({no_key})")).unwrap()).is_err(), "{no_key}");
            assert!(text_of(&bytes_of(&format!("map(tuple(1, {no_key}): 1)")).unwrap()).is_err(), "{no_key}");
        }
    }

    #[test]
    fn every_day_of_a_date_is_written_and_read_back() {
        for days in FIRST_DAY..=LAST_DAY {
            let (year, month, day) = calendar(days);
            assert_eq!(days_of(&format!("{year:04}-{month:02}-{day:02}")), Some(days));
        }
        assert_eq!((calendar(FIRST_DAY), calendar(0), calendar(LAST_DAY)), ((1, 1, 1), (1970, 1, 1), (9999, 12, 31)));
        for wrong in ["2026-02-29", "1900-02-29", "2026-13-01", "2026-00-01", "2026-1-01", "0000-01-01", "2026-12-25-1"]
        {
            assert_eq!(days_of(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_zone_is_a_name_or_an_offset_in_one_form() {
        for zone in ["Europe/Rome", "UTC", "GMT+0", "Etc/GMT-14", "+00:00", "-05:30", "+23:59"] {
            assert!(is_zone(zone), "{zone}");
        }
        for wrong in
            ["", "europe/rome", "Europe/Rom", "Mars/Base", "-00:00", "+1:00", "+0100", "+24:00", "+01:60", "+é:0"]
        {
            assert!(!is_zone(wrong), "{wrong}");
        }
    }

    #[test]
    fn a_value_of_a_newer_kind_is_found_wherever_it_is() {
        for (text, newer) in [
            ("[1, {a: some(\"x\")}, .Held]", false),
            ("[1, {a: some(time(0))}]", true),
            ("map()", true),
            ("Order@1{at: tuple(1, 2)}", true),
            ("personal(#0123456789abcdef0123456789abcdef, bytes())", true),
        ] {
            assert_eq!(decode(&bytes_of(text).unwrap()).unwrap().has_newer_kinds(), newer, "{text}");
        }
    }

    #[test]
    fn a_value_nested_too_deep_is_refused() {
        // Lists one inside the other, the innermost holding `none`.
        let nested = |levels: usize| [[6, 1, 0, 0, 0].repeat(levels - 1), vec![0]].concat();
        let read = std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
            assert!(decode(&nested(DEEPEST)).is_ok());
            assert!(decode(&nested(DEEPEST + 1)).is_err() && decode(&nested(1_000_000)).is_err());
        });
        read.expect("a thread").join().expect("it reads as deep as a value may be");
    }

    #[test]
    fn a_bool_not_written_as_one_is_false() {
        assert_eq!(text_of(&[1, 2]).as_deref(), Ok("false"));
    }
}
