//! The bytes of a value (docs/spec/values.md): a byte that says its kind, then what the kind holds, little-endian.

use super::held::Held;
use super::key::Key;
use super::list::shared_ends;
use super::number::{Decimal, Fixed, Float, Width};
use super::time::{Date, TimeOfDay, Zoned};
use super::tree::Tree;
use super::{Currency, Locked, Personal, Rec, Value};
use crate::zones::Zone;
use std::sync::Arc;

const NONE: u8 = 0;
const BOOL: u8 = 1;
const INT: u8 = 2;
const TEXT: u8 = 3;
const ID: u8 = 4;
const MONEY: u8 = 5;
const LIST: u8 = 6;
const REC: u8 = 7;
const TAG: u8 = 8;
const SOME: u8 = 9;
const PERSONAL: u8 = 10;
const FORGOTTEN: u8 = 11;
const TYPED: u8 = 12;
const SEALED: u8 = 13;
const LOCKED: u8 = 14;
const PERSONAL_UNTIL: u8 = 15;
const LOCKED_UNTIL: u8 = 16;
const FIXED: u8 = 17;
const DECIMAL: u8 = 18;
const FLOAT: u8 = 19;
const TIME: u8 = 20;
const DURATION: u8 = 21;
const DATE: u8 = 22;
const ZONED: u8 = 23;
const BYTES: u8 = 24;
const TUPLE: u8 = 25;
const MAP: u8 = 26;
const SET: u8 = 27;
const OK: u8 = 28;
const ERR: u8 = 29;
const HELD: u8 = 30;
const TIME_OF_DAY: u8 = 31;
const ZONE: u8 = 32;

/// How deep the bytes of a value may nest, each list, record, tuple, map, set, `some`, tag that holds values, and
/// person's value one level: deeper bytes are not a value, and a value deeper has no bytes. It bounds what a window, a
/// node, or a file can make a reader walk, so no bytes run a reader out of its stack.
pub const MAX_DEPTH: usize = 512;

/// How deep a value of a program may be, which a commit and a call's arguments are held to: what carries one, an
/// event, a frame to a window, a checkpoint, nests it less than `MAX_DEPTH - VALUE_DEPTH` deeper.
pub const VALUE_DEPTH: usize = MAX_DEPTH - 64;

/// What is wrong of a value nested deeper than `VALUE_DEPTH`.
#[must_use]
pub fn too_deep() -> String {
    format!("nests deeper than {VALUE_DEPTH} values, each inside another")
}

/// Why bytes are not a value.
#[derive(Debug, PartialEq, Eq)]
pub struct NotAValue(pub String);

/// The whole number a field of the record the bytes hold says, read without making the record: each value before it
/// is passed over by its length. None when the bytes hold no record, or the record has no such field that is an `Int`.
///
/// # Errors
/// When the bytes are not a value.
pub fn int_field(bytes: &[u8], name: &str) -> Result<Option<i64>, NotAValue> {
    let mut reader = Reader { bytes, at: 0, depth: 0 };
    if reader.u8()? != REC {
        reader.at = 0;
        reader.skip()?;
        return if reader.at == bytes.len() { Ok(None) } else { Err(NotAValue("bytes after the value".to_string())) };
    }
    reader.depth = 1;
    let mut found = None;
    for _ in 0..reader.count()? {
        let n = reader.u32()?;
        let field = reader.take(n)?;
        if found.is_none() && field == name.as_bytes() && reader.bytes.get(reader.at) == Some(&INT) {
            reader.at += 1;
            found = Some(reader.i64()?);
        } else {
            reader.skip()?;
        }
    }
    if reader.at != bytes.len() {
        return Err(NotAValue("bytes after the value".to_string()));
    }
    Ok(found)
}

/// Why a value has no bytes: a length that a `u32` does not hold, a nesting deeper than `MAX_DEPTH`, or a function.
#[derive(Debug, PartialEq, Eq)]
pub struct TooLong;

/// The bytes of a value.
///
/// # Errors
///
/// A text, a list, a record, or sealed bytes longer than a `u32` counts, which has no bytes.
pub fn encode(value: &Value) -> Result<Vec<u8>, TooLong> {
    let mut out = Vec::new();
    write(value, &mut out)?;
    Ok(out)
}

/// The bytes of a value written after what a buffer holds.
///
/// # Errors
///
/// As `encode`; the buffer then holds what was written before the value was found too long.
pub fn encode_into(value: &Value, out: &mut Vec<u8>) -> Result<(), TooLong> {
    write(value, out)
}

/// The bytes of a list of these values, the same as those of the list, without making the list.
///
/// # Errors
///
/// As `encode`.
pub fn encode_list(items: &[Value]) -> Result<Vec<u8>, TooLong> {
    let mut out = Vec::new();
    out.byte(LIST);
    length(items.len(), &mut out)?;
    for item in items {
        write(item, &mut out)?;
    }
    Ok(out)
}

/// How many bytes a value has, counted without making them.
///
/// # Errors
///
/// As `encode`.
pub fn size(value: &Value) -> Result<usize, TooLong> {
    let mut count = Count { bytes: 0, most: usize::MAX };
    write(value, &mut count)?;
    Ok(count.bytes)
}

/// How many bytes a value has, when they are no more than `most`: none when they are more, or when it has none. It counts
/// no further than that, so a value that a program worked out to hold one many times over, each time a list or a record
/// doubled, costs what it may take and not what it would.
#[must_use]
pub fn size_within(value: &Value, most: usize) -> Option<usize> {
    let mut count = Count { bytes: 0, most };
    write(value, &mut count).ok()?;
    Some(count.bytes).filter(|bytes| *bytes <= most)
}

/// How many bytes a value written over an earlier one gives it, when they are no more than `most`, as `size_within`
/// counts them. Of a list, a map, or a set written over another, they are those of the rows or the entries that are not
/// the same ones as the earlier one's, found through what the two do not share: a list made again by the places of its
/// rows, from both ends. So a row put in a collection of any size is measured as one row, and what a write leaves as it
/// was, which the state holds already, is not read. Of any other value they are all its bytes.
#[must_use]
pub fn size_apart(value: &Value, earlier: &Value, most: usize) -> Option<usize> {
    let mut left = most;
    let mut count = |part: &Value| {
        left -= size_within(part, left)?;
        Some(())
    };
    match (earlier, value) {
        (Value::List(was), Value::List(now)) => {
            if let Some(slots) = now.apart_from(was) {
                slots.into_iter().filter_map(|slot| now.row(slot)).try_for_each(&mut count)?;
            } else {
                let (prev, next): (Vec<&Value>, Vec<&Value>) = (was.iter().collect(), now.iter().collect());
                let (head, tail) = shared_ends(&prev, &next, |a, b| a.same(b));
                next[head..next.len() - tail].iter().copied().try_for_each(&mut count)?;
            }
        }
        // An entry that is there after the write is counted, its key and what it holds, and the walk ends at the bound.
        (Value::Map(was), Value::Map(now)) => {
            let within = now.differs_from(was, Value::same, |key, _, held| {
                held.is_none_or(|held| count(key.value()).and_then(|()| count(held)).is_some())
            });
            if !within {
                return None;
            }
        }
        (Value::Set(was), Value::Set(now)) => {
            let member = |key: &Key, _, held: Option<&()>| held.is_none() || count(key.value()).is_some();
            if !now.differs_from(was, |(), ()| true, member) {
                return None;
            }
        }
        _ => return size_within(value, most),
    }
    Some(most - left)
}

/// The one value the bytes hold.
///
/// # Errors
///
/// Bytes that are not one value, as the specification says: a kind byte it does not know, a length longer than the
/// bytes left, a text that is not UTF-8, or bytes left after the value.
pub fn decode(bytes: &[u8]) -> Result<Value, NotAValue> {
    let mut reader = Reader { bytes, at: 0, depth: 0 };
    let value = reader.value()?;
    if reader.at != bytes.len() {
        return Err(NotAValue(format!("{} bytes after the value", bytes.len() - reader.at)));
    }
    Ok(value)
}

/// The values the bytes hold one after another, as a log of a build before 0.1.0 and a message are, up to the first
/// bytes that are not one, and where those start: the end of the bytes when all are values.
#[must_use]
pub fn decode_all(bytes: &[u8]) -> (Vec<Value>, usize) {
    let mut reader = Reader { bytes, at: 0, depth: 0 };
    let mut values = Vec::new();
    while reader.at < bytes.len() {
        let start = reader.at;
        match reader.value() {
            Ok(value) => values.push(value),
            Err(_) => return (values, start),
        }
    }
    (values, reader.at)
}

/// Where the bytes of a value go: a vector that keeps them, or a count of how many there are.
trait Sink {
    fn put(&mut self, bytes: &[u8]);
    fn byte(&mut self, byte: u8);

    /// Whether it takes no more, and what is left of the value is not written.
    fn full(&self) -> bool {
        false
    }
}

impl Sink for Vec<u8> {
    fn put(&mut self, bytes: &[u8]) {
        self.extend_from_slice(bytes);
    }

    fn byte(&mut self, byte: u8) {
        self.push(byte);
    }
}

/// A count of the bytes a value has, which keeps none of them, up to the first past the most it counts.
struct Count {
    bytes: usize,
    most: usize,
}

impl Sink for Count {
    fn put(&mut self, bytes: &[u8]) {
        self.bytes += bytes.len();
    }

    fn byte(&mut self, _byte: u8) {
        self.bytes += 1;
    }

    fn full(&self) -> bool {
        self.bytes > self.most
    }
}

fn length(n: usize, out: &mut impl Sink) -> Result<(), TooLong> {
    out.put(&u32::try_from(n).map_err(|_| TooLong)?.to_le_bytes());
    Ok(())
}

fn text(text: &str, out: &mut impl Sink) -> Result<(), TooLong> {
    length(text.len(), out)?;
    out.put(text.as_bytes());
    Ok(())
}

fn write(value: &Value, out: &mut impl Sink) -> Result<(), TooLong> {
    written(value, out, 0)
}

// One arm for each kind, in the order of its byte.
#[allow(clippy::too_many_lines)]
fn written(value: &Value, out: &mut impl Sink, depth: usize) -> Result<(), TooLong> {
    if depth >= MAX_DEPTH || out.full() {
        return Err(TooLong);
    }
    match value {
        Value::None => out.byte(NONE),
        Value::Bool(b) => out.put(&[BOOL, u8::from(*b)]),
        Value::Int(n) => {
            out.byte(INT);
            out.put(&n.to_le_bytes());
        }
        Value::Fixed(n) => {
            out.put(&[FIXED, n.width().code()]);
            out.put(n.bytes());
        }
        Value::Decimal(n) => {
            let (units, scale) = n.parts();
            out.put(&[DECIMAL, scale]);
            out.put(&units.to_le_bytes());
        }
        Value::Float(n) => {
            out.byte(FLOAT);
            out.put(&n.get().to_le_bytes());
        }
        Value::Time(at) => {
            out.byte(TIME);
            out.put(&at.to_le_bytes());
        }
        Value::Duration(ms) => {
            out.byte(DURATION);
            out.put(&ms.to_le_bytes());
        }
        Value::Date(day) => {
            out.byte(DATE);
            out.put(&day.days().to_le_bytes()[..4]);
        }
        Value::Zoned(zoned) => {
            out.byte(ZONED);
            out.put(&zoned.at.to_le_bytes());
            text(&zoned.zone.name(), out)?;
        }
        Value::TimeOfDay(time) => {
            out.byte(TIME_OF_DAY);
            out.put(&time.ms().to_le_bytes()[..4]);
        }
        Value::Zone(zone) => {
            out.byte(ZONE);
            text(&zone.name(), out)?;
        }
        Value::Bytes(bytes) => {
            out.byte(BYTES);
            length(bytes.len(), out)?;
            out.put(bytes);
        }
        Value::Tuple(items) => {
            out.byte(TUPLE);
            length(items.len(), out)?;
            for item in items.iter() {
                written(item, out, depth + 1)?;
            }
        }
        Value::Map(map) => {
            out.byte(MAP);
            length(map.len(), out)?;
            for (key, item) in map {
                written(key.value(), out, depth + 1)?;
                written(item, out, depth + 1)?;
            }
        }
        Value::Set(set) => {
            out.byte(SET);
            length(set.len(), out)?;
            for (key, ()) in set {
                written(key.value(), out, depth + 1)?;
            }
        }
        Value::Text(s) => {
            out.byte(TEXT);
            text(s, out)?;
        }
        Value::Id(bytes) => {
            out.byte(ID);
            out.put(bytes);
        }
        Value::Money { amount, currency } => {
            out.byte(MONEY);
            out.put(&amount.to_le_bytes());
            text(currency.as_str(), out)?;
        }
        Value::List(items) => {
            out.byte(LIST);
            length(items.len(), out)?;
            for item in items.iter() {
                written(item, out, depth + 1)?;
            }
        }
        Value::Rec(rec) => {
            if let Some((name, version)) = &rec.ty() {
                out.byte(TYPED);
                text(name, out)?;
                out.put(&version.to_le_bytes());
            } else {
                out.byte(REC);
            }
            length(rec.len(), out)?;
            for (name, item) in rec.iter() {
                text(name, out)?;
                written(item, out, depth + 1)?;
            }
        }
        Value::Tag(name) => {
            out.byte(TAG);
            text(name, out)?;
        }
        Value::Held(held) => {
            out.byte(HELD);
            text(held.tag(), out)?;
            length(held.values().len(), out)?;
            for item in held.values() {
                written(item, out, depth + 1)?;
            }
        }
        Value::Some(inner) => {
            out.byte(SOME);
            written(inner, out, depth + 1)?;
        }
        Value::Ok(inner) => {
            out.byte(OK);
            written(inner, out, depth + 1)?;
        }
        Value::Err(inner) => {
            out.byte(ERR);
            written(inner, out, depth + 1)?;
        }
        Value::Personal(personal) => {
            if let Some(day) = personal.until {
                out.byte(PERSONAL_UNTIL);
                out.put(&day.to_le_bytes());
            } else {
                out.byte(PERSONAL);
            }
            written(&personal.subject, out, depth + 1)?;
            written(&personal.value, out, depth + 1)?;
        }
        Value::Func(_) => return Err(TooLong),
        Value::Forgotten => out.byte(FORGOTTEN),
        Value::Sealed => out.byte(SEALED),
        Value::Locked(locked) => {
            if let Some(day) = locked.until {
                out.byte(LOCKED_UNTIL);
                out.put(&day.to_le_bytes());
            } else {
                out.byte(LOCKED);
            }
            written(&locked.subject, out, depth + 1)?;
            length(locked.sealed.len(), out)?;
            out.put(&locked.sealed);
        }
    }
    Ok(())
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    // How deep the value being read is nested.
    depth: usize,
}

/// The names of fields and of records a thread read so far, each held once by all the records that have it, so the rows
/// of a log read back share their names as the rows a program makes do, and a name is made once for a whole log and
/// not once for each value. A program has few names; past this many, as bytes that are not a program's may hold, they
/// are let go and read again.
const NAMES: usize = 4096;

thread_local! {
    static READ_NAMES: std::cell::RefCell<crate::map::Map<Box<[u8]>, Arc<str>>> =
        std::cell::RefCell::new(crate::map::Map::default());
}

impl<'a> Reader<'a> {
    fn left(&self) -> usize {
        self.bytes.len() - self.at
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], NotAValue> {
        if n > self.left() {
            return Err(NotAValue(format!("{n} bytes asked at {}, and {} are left", self.at, self.left())));
        }
        let bytes = self.bytes;
        let piece = &bytes[self.at..self.at + n];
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

    // A zone, by its name in its one form.
    fn zone(&mut self) -> Result<Zone, NotAValue> {
        let name = self.name()?;
        Zone::of(&name)
            .filter(|zone| *zone.name() == *name)
            .ok_or_else(|| NotAValue(format!("a zone that is not one, or not in its one form, {name}")))
    }

    // A count of items, which cannot be more than the bytes left, as each takes one at least.
    fn count(&mut self) -> Result<usize, NotAValue> {
        let n = self.u32()?;
        if n > self.left() {
            return Err(NotAValue(format!("{n} items, and {} bytes are left", self.left())));
        }
        Ok(n)
    }

    fn text(&mut self) -> Result<String, NotAValue> {
        let n = self.u32()?;
        let bytes = self.take(n)?;
        // A byte order mark at the start is part of the text.
        String::from_utf8(bytes.to_vec()).map_err(|_| NotAValue("a text that is not UTF-8".to_string()))
    }

    // A name of a field or of a record, held once.
    fn name(&mut self) -> Result<Arc<str>, NotAValue> {
        let n = self.u32()?;
        let bytes = self.take(n)?;
        READ_NAMES.with_borrow_mut(|names| {
            if let Some(name) = names.get(bytes) {
                return Ok(name.clone());
            }
            let name: Arc<str> =
                std::str::from_utf8(bytes).map_err(|_| NotAValue("a text that is not UTF-8".to_string()))?.into();
            if names.len() >= NAMES {
                names.clear();
            }
            names.insert(bytes.into(), name.clone());
            Ok(name)
        })
    }

    fn fields(&mut self) -> Result<Vec<(Arc<str>, Value)>, NotAValue> {
        let n = self.count()?;
        let mut fields = Vec::with_capacity(n);
        for _ in 0..n {
            let name = self.name()?;
            fields.push((name, self.value()?));
        }
        Ok(fields)
    }

    // The next key of a map or a set, which goes after the one before.
    fn key(&mut self, before: Option<&Key>) -> Result<Key, NotAValue> {
        let value = self.value()?;
        // A person's value is no key as it is: a map made of one holds what it holds.
        Some(value)
            .filter(|value| !matches!(value, Value::Personal(_)))
            .and_then(Key::of)
            .filter(|key| before.is_none_or(|before| before < key))
            .ok_or_else(|| NotAValue("a key that is not one, or not in the order of the keys".to_string()))
    }

    // The width of a whole number of a fixed size.
    fn width(&mut self) -> Result<Width, NotAValue> {
        let code = self.u8()?;
        Width::of_code(code).ok_or_else(|| NotAValue(format!("{code} is not the width of a whole number")))
    }

    // A value passed over: its bytes, as far as its kind and its lengths say, and nothing made of them.
    fn skip(&mut self) -> Result<(), NotAValue> {
        self.enter()?;
        let skipped = self.skip_inner();
        self.depth -= 1;
        skipped
    }

    // One level deeper, refused past `MAX_DEPTH`.
    fn enter(&mut self) -> Result<(), NotAValue> {
        if self.depth >= MAX_DEPTH {
            return Err(NotAValue(format!("a value nested deeper than {MAX_DEPTH}")));
        }
        self.depth += 1;
        Ok(())
    }

    fn skip_inner(&mut self) -> Result<(), NotAValue> {
        let kind = self.u8()?;
        match kind {
            NONE | FORGOTTEN | SEALED => {}
            BOOL => {
                self.take(1)?;
            }
            INT | FLOAT | TIME | DURATION => {
                self.take(8)?;
            }
            DATE | TIME_OF_DAY => {
                self.take(4)?;
            }
            DECIMAL => {
                self.take(17)?;
            }
            FIXED => {
                let width = self.width()?;
                self.take(width.bytes())?;
            }
            ID => {
                self.take(16)?;
            }
            TEXT | TAG | BYTES | ZONE => {
                let n = self.u32()?;
                self.take(n)?;
            }
            MONEY | ZONED => {
                self.take(8)?;
                let n = self.u32()?;
                self.take(n)?;
            }
            LIST | TUPLE | SET | HELD => {
                if kind == HELD {
                    let n = self.u32()?;
                    self.take(n)?;
                }
                for _ in 0..self.count()? {
                    self.skip()?;
                }
            }
            MAP => {
                for _ in 0..self.count()? {
                    self.skip()?;
                    self.skip()?;
                }
            }
            REC | TYPED => {
                if kind == TYPED {
                    let n = self.u32()?;
                    self.take(n + 8)?;
                }
                for _ in 0..self.count()? {
                    let n = self.u32()?;
                    self.take(n)?;
                    self.skip()?;
                }
            }
            SOME | OK | ERR => self.skip()?,
            PERSONAL | PERSONAL_UNTIL => {
                if kind == PERSONAL_UNTIL {
                    self.take(8)?;
                }
                self.skip()?;
                self.skip()?;
            }
            LOCKED | LOCKED_UNTIL => {
                if kind == LOCKED_UNTIL {
                    self.take(8)?;
                }
                self.skip()?;
                let n = self.u32()?;
                self.take(n)?;
            }
            other => return Err(NotAValue(format!("no kind is the byte {other}"))),
        }
        Ok(())
    }

    fn value(&mut self) -> Result<Value, NotAValue> {
        self.enter()?;
        let value = self.value_inner();
        self.depth -= 1;
        value
    }

    #[allow(clippy::too_many_lines)]
    fn value_inner(&mut self) -> Result<Value, NotAValue> {
        let kind = self.u8()?;
        Ok(match kind {
            NONE => Value::None,
            // A byte other than 1 is false.
            BOOL => Value::Bool(self.u8()? == 1),
            INT => Value::Int(self.i64()?),
            FIXED => {
                let width = self.width()?;
                let bytes = self.take(width.bytes())?;
                Value::Fixed(Fixed::of_bytes(width, bytes).expect("as many bytes as the width has"))
            }
            DECIMAL => {
                let scale = self.u8()?;
                let mut units = [0; 16];
                units.copy_from_slice(self.take(16)?);
                Decimal::of_parts(i128::from_le_bytes(units), scale)
                    .map(Value::Decimal)
                    .ok_or_else(|| NotAValue("a decimal that is not in its one form".to_string()))?
            }
            FLOAT => {
                let n = f64::from_bits(self.i64()?.cast_unsigned());
                Float::of(n)
                    .filter(|kept| kept.get().to_bits() == n.to_bits())
                    .map(Value::Float)
                    .ok_or_else(|| NotAValue("a Float that is not finite, or a zero with a sign".to_string()))?
            }
            TIME => Value::Time(self.i64()?),
            DURATION => Value::Duration(self.i64()?),
            DATE => {
                let b = self.take(4)?;
                Date::of_days(i64::from(i32::from_le_bytes([b[0], b[1], b[2], b[3]])))
                    .map(Value::Date)
                    .ok_or_else(|| NotAValue("a day outside the years 1 to 9999".to_string()))?
            }
            ZONED => {
                let at = self.i64()?;
                Value::Zoned(Zoned { at, zone: self.zone()? })
            }
            TIME_OF_DAY => i64::try_from(self.u32()?)
                .ok()
                .and_then(TimeOfDay::of_ms)
                .map(Value::TimeOfDay)
                .ok_or_else(|| NotAValue("a time of day of 24 hours or more".to_string()))?,
            ZONE => Value::Zone(self.zone()?),
            BYTES => {
                let n = self.u32()?;
                Value::Bytes(self.take(n)?.into())
            }
            TUPLE => {
                let n = self.count()?;
                if n < 2 {
                    return Err(NotAValue(format!("a tuple of {n}")));
                }
                Value::Tuple((0..n).map(|_| self.value()).collect::<Result<_, _>>()?)
            }
            MAP => {
                let n = self.count()?;
                let mut entries: Vec<(Key, Value)> = Vec::with_capacity(n);
                for _ in 0..n {
                    let key = self.key(entries.last().map(|(key, _)| key))?;
                    entries.push((key, self.value()?));
                }
                Value::Map(Tree::from_sorted(entries))
            }
            SET => {
                let n = self.count()?;
                let mut keys: Vec<Key> = Vec::with_capacity(n);
                for _ in 0..n {
                    let key = self.key(keys.last())?;
                    keys.push(key);
                }
                Value::Set(Tree::from_sorted(keys.into_iter().map(|key| (key, ()))))
            }
            TEXT => Value::Text(self.text()?.into()),
            ID => {
                let mut bytes = [0; 16];
                bytes.copy_from_slice(self.take(16)?);
                Value::Id(bytes)
            }
            MONEY => {
                let amount = self.i64()?;
                let code = self.text()?;
                let currency = Currency::of(&code)
                    .ok_or_else(|| NotAValue(format!("a currency that is not three capital letters, {code}")))?;
                Value::Money { amount, currency }
            }
            LIST => {
                let n = self.count()?;
                let mut items = Vec::with_capacity(n);
                for _ in 0..n {
                    items.push(self.value()?);
                }
                Value::List(items.into())
            }
            REC => Value::Rec(Rec::new(self.fields()?, None)),
            TYPED => {
                let name = self.name()?;
                let version = self.i64()?;
                Value::Rec(Rec::new(self.fields()?, Some((name, version))))
            }
            TAG => Value::Tag(self.name()?),
            HELD => {
                let tag = self.name()?;
                let n = self.count()?;
                if n == 0 {
                    return Err(NotAValue(format!("a tag {tag} that holds none")));
                }
                let values = (0..n).map(|_| self.value()).collect::<Result<Vec<_>, _>>()?;
                Value::Held(Held::new(tag, values.into_iter()))
            }
            SOME => Value::Some(Arc::new(self.value()?)),
            OK => Value::Ok(Arc::new(self.value()?)),
            ERR => Value::Err(Arc::new(self.value()?)),
            PERSONAL | PERSONAL_UNTIL => {
                let until = if kind == PERSONAL_UNTIL { Some(self.i64()?) } else { None };
                let subject = self.value()?;
                let value = self.value()?;
                Value::Personal(Arc::new(Personal { subject, value, until, readers: Vec::new() }))
            }
            FORGOTTEN => Value::Forgotten,
            SEALED => Value::Sealed,
            LOCKED | LOCKED_UNTIL => {
                let until = if kind == LOCKED_UNTIL { Some(self.i64()?) } else { None };
                let subject = self.value()?;
                let n = self.u32()?;
                Value::Locked(Arc::new(Locked { subject, sealed: self.take(n)?.to_vec(), until }))
            }
            other => return Err(NotAValue(format!("no kind is the byte {other}"))),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{size, size_apart, size_within};
    use crate::value::Value;
    use crate::value::key::{Key, map_of, set_of};
    use crate::value::list::List;

    fn key(n: i64) -> Key {
        Key::of(Value::Int(n)).expect("a key")
    }

    // What a write gives a list, a map, or a set is what it changes of the one there, whatever both hold.
    #[test]
    fn a_value_written_over_another_is_measured_by_what_it_does_not_share_with_it() {
        let text = |n: i64| Value::text(format!("a label of some length, number {n}"));
        let list: List = (0..50_000).map(text).collect();
        let (was, whole) = (Value::List(list.clone()), size(&Value::List(list.clone())).expect("bytes"));
        assert!(whole > 1_000_000);
        // One put after the last, one changed, and the list without its first: each the bytes of what was written.
        let one = size(&text(-1)).expect("bytes");
        assert_eq!(size_apart(&Value::List(list.push(text(-1))), &was, 100), Some(one));
        let set = list.set(list.slot_at(9).expect("a slot"), text(-1));
        assert_eq!(size_apart(&Value::List(set), &was, 100), Some(one));
        assert_eq!(size_apart(&Value::List(list.slice(1, usize::MAX)), &was, 100), Some(0));
        assert_eq!(size_apart(&was, &was, 0), Some(0));
        // A list made again without one of its values, as a `filter` makes it, shares its ends with the one before.
        let without: List = list.iter().filter(|held| **held != text(700)).cloned().collect();
        assert_eq!(size_apart(&Value::List(without), &was, 100), Some(0));
        // One that shares nothing with it is the bytes of each of its values, and above a bound it is none.
        let other: List = (0..50_000).map(|n| text(n + 1)).collect();
        let each: usize = other.iter().map(|held| size(held).expect("bytes")).sum();
        assert_eq!(size_apart(&Value::List(other.clone()), &was, usize::MAX), Some(each));
        assert_eq!(size_apart(&Value::List(other), &was, whole / 2), None);
        // An entry of a map and a member of a set.
        let map = map_of((0..50_000).map(|n| (key(n), text(n))).collect());
        let mut next = map.clone();
        next.put(key(7), text(-1));
        next.put(key(60_000), text(-1));
        let entry = one + size(&Value::Int(60_000)).expect("bytes");
        let over = size_apart(&Value::Map(next.remove(&key(9))), &Value::Map(map.clone()), 200);
        assert_eq!(over, Some(entry + one + size(&Value::Int(7)).expect("bytes")));
        let members = set_of((0..50_000).map(key).collect());
        let mut more = members.clone();
        more.put(key(-3), ());
        let member = size(&Value::Int(-3)).expect("bytes");
        assert_eq!(size_apart(&Value::Set(more), &Value::Set(members), 100), Some(member));
        // Anything else, and a value written over one of another kind, is all its bytes.
        assert_eq!(size_apart(&text(1), &text(1), 1_000), size_within(&text(1), 1_000));
        assert_eq!(size_apart(&was, &Value::None, usize::MAX), Some(whole));
        assert_eq!(size_apart(&Value::Map(map), &Value::None, 1_000), None);
    }
}
