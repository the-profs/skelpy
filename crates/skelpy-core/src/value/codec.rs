//! The bytes of a value (docs/spec/values.md): a byte that says its kind, then what the kind holds, little-endian.

use super::held::Held;
use super::key::Key;
use super::list::shared_ends;
use super::number::{Decimal, Fixed, Float, Width};
use super::time::{Date, TimeOfDay, Zoned};
use super::tree::Tree;
use super::{Currency, Locked, Personal, Rec, Shape, Value};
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
    let mut reader = Reader::of(bytes);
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

/// What writing a value for a log asks at each person's value it comes to, so the value is sealed as it is written,
/// and not walked once before to make another that is.
pub trait Seals {
    /// The value a person's value is written as, sealed or forgotten; none for one written as it is, the values it
    /// holds asked in turn.
    fn sealed(&mut self, personal: &Personal) -> Option<Value>;

    /// A sealed value was written, one given by `sealed` or one the value held.
    fn wrote(&mut self, locked: &Locked);
}

/// The bytes of a value written after what a buffer holds, each person's value in it as `seals` gives it: the same
/// bytes as those of the value with each of them put in its place.
///
/// # Errors
///
/// As `encode`; the buffer then holds what was written before the value was found too long.
pub fn encode_sealing(value: &Value, out: &mut Vec<u8>, seals: &mut dyn Seals) -> Result<(), TooLong> {
    write(value, &mut Sealing { out, seals })
}

/// The start of the bytes of a record without a type that has so many fields, each written after it by `field_into`
/// or `text_field_into`, in the order of their names: what `encode` writes of such a record, without the record being
/// made.
///
/// # Errors
///
/// As `encode`.
pub fn rec_into(fields: usize, out: &mut Vec<u8>) -> Result<(), TooLong> {
    out.byte(REC);
    length(fields, out)
}

/// A field of a record begun by `rec_into`: its name, and its value as `encode_sealing` writes one, a level inside the
/// record.
///
/// # Errors
///
/// As `encode`.
pub fn field_into(name: &str, value: &Value, out: &mut Vec<u8>, seals: &mut dyn Seals) -> Result<(), TooLong> {
    text(name, out)?;
    written(value, &mut Sealing { out, seals }, 1)
}

/// A field of a record begun by `rec_into` that holds a text, without the value of the text being made.
///
/// # Errors
///
/// As `encode`.
pub fn text_field_into(name: &str, held: &str, out: &mut Vec<u8>) -> Result<(), TooLong> {
    text(name, out)?;
    out.byte(TEXT);
    text(held, out)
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
    let mut reader = Reader::of(bytes);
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
    let mut reader = Reader::of(bytes);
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

    /// The value a person's value is written as in its place, which only what seals as it writes gives.
    fn sealed(&mut self, _personal: &Personal) -> Option<Value> {
        None
    }

    /// A sealed value was written.
    fn wrote(&mut self, _locked: &Locked) {}
}

// A vector that keeps the bytes of a value, each person's value in it written as `seals` gives it.
struct Sealing<'a> {
    out: &'a mut Vec<u8>,
    seals: &'a mut dyn Seals,
}

impl Sink for Sealing<'_> {
    fn put(&mut self, bytes: &[u8]) {
        self.out.extend_from_slice(bytes);
    }

    fn byte(&mut self, byte: u8) {
        self.out.push(byte);
    }

    fn sealed(&mut self, personal: &Personal) -> Option<Value> {
        self.seals.sealed(personal)
    }

    fn wrote(&mut self, locked: &Locked) {
        self.seals.wrote(locked);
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
            // What it is sealed as is sealed or forgotten, and is asked for nothing again.
            if let Some(sealed) = out.sealed(personal) {
                return written(&sealed, out, depth);
            }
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
            out.wrote(locked);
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
    // The shape of the record a thread read last at each depth of a value. The rows of a list, and the events of a log
    // one after another, have the shape of the one before them: its names are then compared with the bytes read, and
    // none is looked up, held again, or hashed into a shape. There are at most `MAX_DEPTH` of them.
    static READ_SHAPES: std::cell::RefCell<Vec<Option<Arc<Shape>>>> = const { std::cell::RefCell::new(Vec::new()) };
}

// A name of a field or of a record, held once by all that read it on this thread.
fn name_of(bytes: &[u8]) -> Result<Arc<str>, NotAValue> {
    READ_NAMES.with_borrow_mut(|names| {
        if let Some(name) = names.get(bytes) {
            return Ok(name.clone());
        }
        let name: Arc<str> = std::str::from_utf8(bytes).map_err(|_| not_utf8())?.into();
        if names.len() >= NAMES {
            names.clear();
        }
        names.insert(bytes.into(), name.clone());
        Ok(name)
    })
}

// What is said of a text whose bytes are not one. It is made aside, as what is said of bytes that are not there is:
// reading a value that is one makes none of it, and stays short.
// The map of entries read, in the order of their keys, and the set of keys read: made apart from the readers, so that
// what making one takes of the stack is not held while the values of a map, or the keys of either, are read.
#[inline(never)]
fn map_read(entries: Vec<(Key, Value)>) -> Value {
    Value::Map(Tree::from_sorted(entries))
}

#[inline(never)]
fn set_read(keys: Vec<Key>) -> Value {
    Value::Set(Tree::from_sorted(keys.into_iter().map(|key| (key, ()))))
}

// The shape of a record read with these names and this type, which the record read next at its depth is read by.
#[inline(never)]
fn shape_read(depth: usize, names: &[Arc<str>], ty: Option<&(Arc<str>, i64)>) -> Arc<Shape> {
    let shape = Shape::of(&names.iter().collect::<Vec<_>>(), ty);
    READ_SHAPES.with_borrow_mut(|shapes| {
        if shapes.len() <= depth {
            shapes.resize(depth + 1, None);
        }
        shapes[depth] = Some(shape.clone());
    });
    shape
}

#[cold]
fn not_utf8() -> NotAValue {
    NotAValue("a text that is not UTF-8".to_string())
}

// What reads a few bytes is always put where it is called: left to the compiler, the four bytes of a length were a
// call each, a tenth of what opening a log takes (docs/design/disk.md, "What reading costs").
#[allow(clippy::inline_always)]
impl<'a> Reader<'a> {
    fn of(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, at: 0, depth: 0 }
    }

    #[inline(always)]
    fn left(&self) -> usize {
        self.bytes.len() - self.at
    }

    #[inline(always)]
    fn take(&mut self, n: usize) -> Result<&'a [u8], NotAValue> {
        if n > self.left() {
            return Err(self.cut_short(n));
        }
        let bytes = self.bytes;
        let piece = &bytes[self.at..self.at + n];
        self.at += n;
        Ok(piece)
    }

    #[cold]
    fn cut_short(&self, n: usize) -> NotAValue {
        NotAValue(format!("{n} bytes asked at {}, and {} are left", self.at, self.left()))
    }

    #[inline(always)]
    fn u8(&mut self) -> Result<u8, NotAValue> {
        Ok(self.take(1)?[0])
    }

    #[inline(always)]
    fn u32(&mut self) -> Result<usize, NotAValue> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    }

    #[inline(always)]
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
    #[inline(always)]
    fn count(&mut self) -> Result<usize, NotAValue> {
        let n = self.u32()?;
        if n > self.left() {
            return Err(self.too_many(n));
        }
        Ok(n)
    }

    #[cold]
    fn too_many(&self, n: usize) -> NotAValue {
        NotAValue(format!("{n} items, and {} bytes are left", self.left()))
    }

    // The bytes a length says, as they are in what is read: a text's, or a name's.
    #[inline(always)]
    fn counted(&mut self) -> Result<&'a [u8], NotAValue> {
        let n = self.u32()?;
        self.take(n)
    }

    // A text, where it is in the bytes read: what holds it copies it once, into the place it keeps it.
    fn text(&mut self) -> Result<&'a str, NotAValue> {
        // A byte order mark at the start is part of the text.
        std::str::from_utf8(self.counted()?).map_err(|_| not_utf8())
    }

    // A name of a field or of a record, held once.
    fn name(&mut self) -> Result<Arc<str>, NotAValue> {
        name_of(self.counted()?)
    }

    // A record, from its type's name and version on when it is `typed`: the names and the values of its fields. One of
    // the shape of the record read before it at its depth takes that shape, its names found the same byte for byte.
    // A name is text, and one that is none is refused where it stands: the names of the record before were found to
    // be, and the bytes that are theirs are not looked at again.
    #[inline(never)]
    fn record(&mut self, typed: bool) -> Result<Value, NotAValue> {
        let depth = self.depth;
        let last = READ_SHAPES.with_borrow(|shapes| shapes.get(depth).cloned().flatten());
        let held = last.as_ref().and_then(|shape| shape.ty().as_ref());
        // The name of the type, when it is not the one the record before has.
        let (mut said, mut version) = (None, 0);
        if typed {
            let name = self.counted()?;
            if held.is_none_or(|(held, _)| held.as_bytes() != name) {
                said = Some(name_of(name)?);
            }
            version = self.i64()?;
        }
        let same_type = match held {
            Some((_, held)) => typed && said.is_none() && *held == version,
            None => !typed,
        };
        let n = self.count()?;
        let before = last.as_ref().filter(|shape| same_type && shape.names().len() == n);
        let mut values = Vec::with_capacity(n);
        // The names, once one is not the name the shape before has there.
        let mut own: Option<Vec<Arc<str>>> = None;
        for at in 0..n {
            let name = self.counted()?;
            if own.is_none() && before.is_none_or(|shape| shape.names()[at].as_bytes() != name) {
                let same = before.map_or(&[][..], |shape| &shape.names()[..at]);
                let mut names = Vec::with_capacity(n);
                names.extend_from_slice(same);
                own = Some(names);
            }
            if let Some(names) = &mut own {
                names.push(name_of(name)?);
            }
            values.push(self.value()?);
        }
        let fits = own.is_none() && before.is_some();
        let shape = match last {
            Some(shape) if fits => shape,
            last => {
                // The type the bytes name, or the one of the record before, of another version or of other fields.
                let held = last.as_ref().and_then(|shape| shape.ty().as_ref()).map(|(name, _)| name.clone());
                let ty = if typed { said.or(held).map(|name| (name, version)) } else { None };
                shape_read(depth, &own.unwrap_or_default(), ty.as_ref())
            }
        };
        Ok(Value::Rec(Rec::of(shape, values.into_iter())))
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

    #[cold]
    fn too_deep() -> NotAValue {
        NotAValue(format!("a value nested deeper than {MAX_DEPTH}"))
    }

    // One level deeper, refused past `MAX_DEPTH`.
    #[inline(always)]
    fn enter(&mut self) -> Result<(), NotAValue> {
        if self.depth >= MAX_DEPTH {
            return Err(Reader::too_deep());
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

    // A value, one level deeper. What a level takes of the stack of the thread that reads is this, which waits for the
    // value to take the level back, and the reader of what holds the value: `value_inner` is left for that reader, and
    // is not waited in. A value nests `MAX_DEPTH` deep, and is read on a stack an eighth of a thread's
    // (`bytes_nested_deeper_than_a_reader_walks_are_not_a_value_and_run_no_reader_out_of_its_stack`).
    #[inline(never)]
    fn value(&mut self) -> Result<Value, NotAValue> {
        self.enter()?;
        let value = self.value_inner();
        self.depth -= 1;
        value
    }

    // A value, by the byte that says its kind. One that holds values is read by a reader of its own, the last thing
    // done here, so nothing of this one stays on the stack while the values it holds are read.
    #[inline(never)]
    fn value_inner(&mut self) -> Result<Value, NotAValue> {
        let kind = self.u8()?;
        Ok(match kind {
            LIST => return self.list(),
            REC => return self.record(false),
            TYPED => return self.record(true),
            TUPLE => return self.tuple(),
            MAP => return self.map(),
            SET => return self.set(),
            HELD => return self.held(),
            SOME | OK | ERR => return self.wrapped(kind),
            PERSONAL | PERSONAL_UNTIL => return self.personal(kind == PERSONAL_UNTIL),
            LOCKED | LOCKED_UNTIL => return self.locked(kind == LOCKED_UNTIL),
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
            TEXT => Value::Text(self.text()?.into()),
            ID => {
                let mut bytes = [0; 16];
                bytes.copy_from_slice(self.take(16)?);
                Value::Id(bytes)
            }
            MONEY => {
                let amount = self.i64()?;
                let code = self.text()?;
                let currency = Currency::of(code)
                    .ok_or_else(|| NotAValue(format!("a currency that is not three capital letters, {code}")))?;
                Value::Money { amount, currency }
            }
            TAG => Value::Tag(self.name()?),
            FORGOTTEN => Value::Forgotten,
            SEALED => Value::Sealed,
            other => return Err(NotAValue(format!("no kind is the byte {other}"))),
        })
    }

    // So many values, one after another.
    #[inline(always)]
    fn values(&mut self, n: usize) -> Result<Vec<Value>, NotAValue> {
        let mut values = Vec::with_capacity(n);
        for _ in 0..n {
            values.push(self.value()?);
        }
        Ok(values)
    }

    #[inline(never)]
    fn list(&mut self) -> Result<Value, NotAValue> {
        let n = self.count()?;
        Ok(Value::List(self.values(n)?.into()))
    }

    #[inline(never)]
    fn tuple(&mut self) -> Result<Value, NotAValue> {
        let n = self.count()?;
        if n < 2 {
            return Err(NotAValue(format!("a tuple of {n}")));
        }
        Ok(Value::Tuple(self.values(n)?.into()))
    }

    #[inline(never)]
    fn map(&mut self) -> Result<Value, NotAValue> {
        let n = self.count()?;
        let mut entries: Vec<(Key, Value)> = Vec::with_capacity(n);
        for _ in 0..n {
            let key = self.key(entries.last().map(|(key, _)| key))?;
            entries.push((key, self.value()?));
        }
        Ok(map_read(entries))
    }

    #[inline(never)]
    fn set(&mut self) -> Result<Value, NotAValue> {
        let n = self.count()?;
        let mut keys: Vec<Key> = Vec::with_capacity(n);
        for _ in 0..n {
            let key = self.key(keys.last())?;
            keys.push(key);
        }
        Ok(set_read(keys))
    }

    // A tag and the values it holds.
    #[inline(never)]
    fn held(&mut self) -> Result<Value, NotAValue> {
        let tag = self.name()?;
        let n = self.count()?;
        if n == 0 {
            return Err(NotAValue(format!("a tag {tag} that holds none")));
        }
        Ok(Value::Held(Held::new(tag, self.values(n)?.into_iter())))
    }

    // The value `some`, `ok`, or `err` holds, as the byte of the kind says.
    #[inline(never)]
    fn wrapped(&mut self, kind: u8) -> Result<Value, NotAValue> {
        let inner = Arc::new(self.value()?);
        Ok(match kind {
            SOME => Value::Some(inner),
            OK => Value::Ok(inner),
            _ => Value::Err(inner),
        })
    }

    // A person's value: until when it is kept, when it is for a time, whose it is, and the value.
    #[inline(never)]
    fn personal(&mut self, timed: bool) -> Result<Value, NotAValue> {
        let until = if timed { Some(self.i64()?) } else { None };
        let subject = self.value()?;
        let value = self.value()?;
        Ok(Value::Personal(Arc::new(Personal { subject, value, until, readers: Vec::new() })))
    }

    // A person's value sealed with their key.
    #[inline(never)]
    fn locked(&mut self, timed: bool) -> Result<Value, NotAValue> {
        let until = if timed { Some(self.i64()?) } else { None };
        let subject = self.value()?;
        let n = self.u32()?;
        Ok(Value::Locked(Arc::new(Locked { subject, sealed: self.take(n)?.to_vec(), until })))
    }
}

#[cfg(test)]
mod tests {
    use super::{decode, encode, not_utf8, size, size_apart, size_within};
    use crate::value::key::{Key, map_of, set_of};
    use crate::value::list::List;
    use crate::value::{Rec, Value};
    use std::sync::Arc;

    fn key(n: i64) -> Key {
        Key::of(Value::Int(n)).expect("a key")
    }

    // A record read after another at its depth is the record written, whatever the two have in common: the names, some
    // of them, the type, or nothing; and those of the same names and type share them.
    #[test]
    fn a_record_read_after_another_is_the_one_written() {
        let of = |ty: Option<(&str, i64)>, fields: &[(&str, i64)]| {
            let fields = fields.iter().map(|(name, n)| (Arc::from(*name), Value::Int(*n))).collect();
            Value::Rec(Rec::new(fields, ty.map(|(name, version)| (Arc::from(name), version))))
        };
        let rows = vec![
            of(Some(("Crate", 2)), &[("id", 1), ("shelf", 4), ("qty", 9)]),
            of(Some(("Crate", 2)), &[("id", 2), ("shelf", 4), ("qty", 3)]),
            // The names of the one before, of another version, of another type, and of none.
            of(Some(("Crate", 3)), &[("id", 3), ("shelf", 4), ("qty", 3)]),
            of(Some(("Crane", 3)), &[("id", 4), ("shelf", 4), ("qty", 3)]),
            of(None, &[("id", 5), ("shelf", 4), ("qty", 3)]),
            // Its first names and then another, one name fewer, one more, the same in another order, and one twice.
            of(None, &[("id", 6), ("shelf", 4), ("weight", 3)]),
            of(None, &[("id", 7), ("shelf", 4)]),
            of(None, &[("id", 8), ("shelf", 4), ("qty", 3), ("weight", 1)]),
            of(None, &[("weight", 1), ("qty", 3), ("shelf", 4), ("id", 9)]),
            of(None, &[("id", 10), ("id", 11)]),
            of(None, &[]),
            of(Some(("Empty", 1)), &[]),
            of(None, &[]),
            of(Some(("Crate", 2)), &[("id", 12), ("shelf", 4), ("qty", 9)]),
            of(Some(("Crate", 2)), &[("id", 13), ("shelf", 4), ("qty", 9)]),
        ];
        // Each holds one of the same names a level deeper, where the one before it is another.
        let nested: Vec<Value> = rows
            .iter()
            .map(|row| Value::Rec(Rec::new(vec![("row".into(), row.clone()), ("n".into(), Value::Int(0))], None)))
            .collect();
        for written in [Value::List(rows.clone().into()), Value::List(nested.into())] {
            let bytes = encode(&written).expect("bytes");
            // Read twice: the second time each depth begins with the shape the first left there.
            for _ in 0..2 {
                assert_eq!(decode(&bytes), Ok(written.clone()));
            }
        }
        let Ok(Value::List(read)) = decode(&encode(&Value::List(rows.into())).expect("bytes")) else {
            panic!("a list reads as one")
        };
        let shape = |at: usize| match &read[at] {
            Value::Rec(rec) => rec.shape().clone(),
            other => panic!("a record reads as one, not {other:?}"),
        };
        assert!(Arc::ptr_eq(&shape(0), &shape(1)));
        assert!(Arc::ptr_eq(&shape(0), &shape(14)));
        assert!(!Arc::ptr_eq(&shape(1), &shape(2)));
        assert_eq!(shape(9).names().len(), 2);
        // A name that is no text is refused wherever it stands, the shape before it having a name there or not.
        let no_text = Err(not_utf8());
        let good = encode(&Value::List(vec![of(None, &[("id", 1), ("qty", 2)]); 2].into())).expect("bytes");
        let at = good.windows(3).rposition(|name| name == b"qty").expect("the name");
        let mut bad = good.clone();
        bad[at] = 0xff;
        assert!(decode(&good).is_ok());
        assert_eq!(decode(&bad), no_text);
        // So is the name of a type: of a record alone, of one of no fields, and of one after a record of its fields,
        // which leaves a shape of another type, or of none, where it is read.
        let spoiled = |written: &Value, name: &[u8]| {
            let mut bytes = encode(written).expect("bytes");
            let at = bytes.windows(name.len()).rposition(|part| part == name).expect("the name");
            bytes[at] = 0xff;
            bytes
        };
        let alone = of(Some(("Crate", 2)), &[("id", 1), ("qty", 2)]);
        let after = |ty| Value::List(vec![of(ty, &[("id", 1), ("qty", 2)]), alone.clone()].into());
        for written in [alone.clone(), of(Some(("Crate", 2)), &[]), after(Some(("Crate", 2))), after(None)] {
            assert_eq!(decode(&encode(&written).expect("bytes")), Ok(written.clone()));
            assert_eq!(decode(&spoiled(&written, b"Crate")), no_text);
        }
        // It is refused where it stands: before what is read after it, whatever that is. Bytes that end after the name
        // of a type that is no text are refused for the name, and those that end after one that is, for their end.
        let whole = encode(&alone).expect("bytes");
        let end = whole.windows(5).position(|part| part == b"Crate").expect("the name") + 5;
        let mut cut = whole[..end].to_vec();
        assert!(decode(&cut).is_err_and(|err| err != not_utf8()));
        cut[end - 1] = 0xff;
        assert_eq!(decode(&cut), Err(not_utf8()));
        // And a name of the record before, read again, is the text it was: no other bytes pass for it.
        let pair = Value::List(vec![alone.clone(), alone.clone()].into());
        assert_eq!(decode(&spoiled(&pair, b"Crate")), no_text);
        assert_eq!(decode(&spoiled(&pair, b"qty")), no_text);
        assert_eq!(decode(&encode(&pair).expect("bytes")), Ok(pair));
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
