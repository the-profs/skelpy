//! How an operation reads its operands: a place of the frame, a constant, the row a loop is at, or a field of one of
//! these, each where it is kept, so nothing is copied only to be read.

use super::Stop;
use super::code::{Code, NO_FIELD, Shape as Asked, Src};
use super::data;
use super::library::{Bin, bin, sought, step};
use super::machine::At;
use crate::value::list::List;
use crate::value::number::Float;
use crate::value::tree::Cursor;
use crate::value::{Shape, Value};
use std::sync::Arc;

/// For each place in the code that reads a field, the shape of the record it was last read of there and its place in it.
pub(super) type Known = Option<(Arc<Shape>, usize)>;

// The value an operand is, where it is kept. It is a part of each operation that reads one, but for a field that is not
// where it was the time before.
#[allow(clippy::inline_always)]
#[inline(always)]
pub(super) fn read<'v>(
    frame: &'v [Value],
    walks: &'v [Cursor<u64, Value>],
    places: &mut [Known],
    code: &'v Code,
    at: At,
    src: Src,
) -> Result<&'v Value, Box<Stop>> {
    match src {
        Src::Slot(slot) | Src::Take(slot) => Ok(&frame[usize::from(slot)]),
        Src::Const(n) => Ok(&code.consts[n as usize]),
        Src::Row(depth) => Ok(row(walks, at, depth)),
        Src::Of(slot, field) => field_ref(places, &frame[usize::from(slot)], code, field),
        Src::OfRow(depth, field) => field_ref(places, row(walks, at, depth), code, field),
    }
}

// The rows a loop comes to next, each asked of the memory before the first is read: the processor waits for them
// together, and not for one after another, which is most of what a loop over more rows than its caches hold costs.
pub(super) fn ask_for(rows: &[Value]) {
    let held = |row: &&Value| matches!(row, Value::Rec(row) if matches!(row.values().last(), Some(Value::None)));
    std::hint::black_box(rows.iter().filter(held).count());
}

// The row a loop is at.
#[inline]
fn row(walks: &[Cursor<u64, Value>], at: At, depth: u16) -> &Value {
    walks[at.walk + usize::from(depth)].current().expect("a loop is at a row")
}

// Whether a value is of a shape. What reaches only another window is sealed here, and is nothing.
pub(super) fn is(code: &Code, value: &Value, shape: Asked) -> bool {
    match shape {
        Asked::None => matches!(value, Value::None | Value::Sealed | Value::Forgotten),
        Asked::Some => matches!(value, Value::Some(_)),
        Asked::Ok => matches!(value, Value::Ok(_)),
        Asked::Err => matches!(value, Value::Err(_)),
        Asked::Tag(name) => {
            // What may be missing is the tag when it is there and is it.
            let value = if let Value::Some(held) = value { held } else { value };
            value.tag().is_some_and(|(tag, _)| *tag == code.strs[name as usize])
        }
    }
}

// The row of a list at a place, or the one that answers to a key.
fn row_at<'v>(rows: &'v List, key: &Value, left: &mut u64) -> Result<Option<&'v Value>, Stop> {
    if let Value::Int(n) = key {
        return Ok(usize::try_from(*n).ok().and_then(|at| rows.get(at)));
    }
    let (slot, read) = rows.look_for(key);
    step(left, sought(key, rows.len()) + read as u64)?;
    Ok(slot.and_then(|slot| rows.row(slot)))
}

// What a list or bytes have at a place, or a list or a map at a key.
pub(super) fn at_key(held: &Value, key: &Value, left: &mut u64) -> Result<Option<Value>, Stop> {
    if let Value::List(rows) = held {
        return Ok(row_at(rows, key, left)?.cloned());
    }
    let (held, key) = (held.reveal(), key.reveal());
    if let Value::Map(map) = held {
        step(left, sought(key, map.len()))?;
    }
    data::at(held, key)
}

// A count of the rows whose field holds, or the sum of their field from a start; of no field, how many rows there are, or
// the sum of the values themselves.
pub(super) fn field_total(
    places: &mut [Known],
    code: &Code,
    rows: &List,
    start: &Value,
    field: u32,
    sum: bool,
    left: &mut u64,
) -> Result<Value, Stop> {
    let mut fields = (field != NO_FIELD).then(|| Fields::new(code, field));
    if !sum && fields.is_none() {
        return Ok(Value::Int(i64::try_from(rows.len()).unwrap_or(i64::MAX)));
    }
    let mut total = start.clone();
    for row in rows.runs().flatten() {
        let held = match &mut fields {
            Some(fields) => fields.of(places, row)?,
            None => row.reveal(),
        };
        if !sum {
            if held.is_truthy()
                && let Value::Int(n) = &mut total
            {
                *n += 1;
            }
            continue;
        }
        // Two whole numbers, as most totals are, are added in place.
        if let (Value::Int(x), Value::Int(y)) = (&mut total, held)
            && let Some(n) = x.checked_add(*y)
        {
            *x = n;
            continue;
        }
        if let (Value::Float(x), Value::Float(y)) = (&mut total, held)
            && let Some(n) = Float::of(x.get() + y.get())
        {
            *x = n;
            continue;
        }
        total = bin(Bin::Add, &total, held, left)?;
    }
    Ok(total)
}

// A field of each row of a list read one after another: the place of the field in the shape of the row before, which
// the rows of one kind share, is where it is in the next, found without a look at the machine's places. The list read
// holds the shape, so one at its address is it.
pub(super) struct Fields<'c> {
    code: &'c Code,
    field: u32,
    last: Option<(*const Shape, usize)>,
}

impl<'c> Fields<'c> {
    pub(super) fn new(code: &'c Code, field: u32) -> Fields<'c> {
        Fields { code, field, last: None }
    }

    pub(super) fn of<'v>(&mut self, places: &mut [Known], row: &'v Value) -> Result<&'v Value, Box<Stop>> {
        if let Value::Rec(rec) = row
            && let Some((shape, place)) = self.last
            && std::ptr::eq(shape, Arc::as_ptr(rec.shape()))
        {
            return Ok(rec.values()[place].reveal());
        }
        let held = field_ref(places, row, self.code, self.field)?;
        if let Value::Rec(rec) = row
            && let Some((_, place)) = &places[self.field as usize]
        {
            self.last = Some((Arc::as_ptr(rec.shape()), *place));
        }
        Ok(held)
    }
}

// A field of a value, and of what an Option holds, where the value keeps it: none of none.
#[inline]
pub(super) fn field_ref<'v>(
    places: &mut [Known],
    value: &'v Value,
    code: &Code,
    field: u32,
) -> Result<&'v Value, Box<Stop>> {
    // The shape kept is held there, so one at its address is it.
    if let Value::Rec(rec) = value
        && let Some((shape, place)) = &places[field as usize]
        && Arc::ptr_eq(shape, rec.shape())
    {
        return Ok(rec.values()[*place].reveal());
    }
    found(places, value, code, field)
}

// The same, of a value of another shape than the last, or of none: found by its name, and its place kept.
#[cold]
#[inline(never)]
fn found<'v>(places: &mut [Known], value: &'v Value, code: &Code, field: u32) -> Result<&'v Value, Box<Stop>> {
    static NONE: Value = Value::None;
    static FORGOTTEN: Value = Value::Forgotten;
    let name = &*code.strs[code.fields[field as usize] as usize];
    let value = match value {
        Value::Some(inner) => inner,
        other => other,
    };
    let held = match value {
        Value::None => return Ok(&NONE),
        Value::Forgotten => return Ok(&FORGOTTEN),
        Value::Rec(rec) => rec.shape().position(name).map(|place| {
            places[field as usize] = Some((rec.shape().clone(), place));
            &rec.values()[place]
        }),
        other => other.field(name),
    };
    held.map(Value::reveal).ok_or_else(|| Box::new(Stop::said(format!("missing field {name}"))))
}
