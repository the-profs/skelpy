//! What a list gives besides what is asked of each of its values in a loop (`build/chain.rs`): some of them, the same in
//! another order or beside others, and whether it has one; and what is made of the values that a loop kept, put in order,
//! in groups, or apart (docs/reference.md, "Lists"). Each takes the steps of what it reads and makes before it does so.

use super::Stop;
use super::data::{Ask, key};
use super::library::{order, order_of_keys, same, sought, step, steps_of, unknown, whole};
use super::rest::show_after;
use crate::value::Value;
use crate::value::key::{Key, map_of};
use crate::value::list::List;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// What is made of the values that a loop kept, each with its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keyed {
    /// A list of them, by their keys, those that tie as they were.
    Sorted,
    /// A list of the first of each key.
    Unique,
    /// A map of the lists of them, each under its key.
    Grouped,
    /// Two lists: of those whose key holds, and of the others.
    Parted,
}

// How a list says the place of one of its values, when it has one there.
fn place(at: Option<usize>) -> Value {
    at.and_then(|at| i64::try_from(at).ok()).map_or(Value::None, |at| Value::Some(Arc::new(Value::Int(at))))
}

// So many values, none for a number below zero: what is outside a list is not there.
fn many(n: i64) -> usize {
    usize::try_from(n.max(0)).unwrap_or(usize::MAX)
}

// How many are in each part of a list cut in parts.
fn part(n: i64, what: &str) -> Result<usize, Stop> {
    match usize::try_from(n) {
        Ok(n) if n > 0 => Ok(n),
        _ => Err(Stop::said(format!("{what} are of 1 item or more, and not of {n}"))),
    }
}

fn some_of(items: &List, from: usize, to: usize, left: &mut u64) -> Result<Value, Stop> {
    let to = to.min(items.len());
    step(left, List::sliced(to.saturating_sub(from)) as u64)?;
    Ok(Value::List(items.slice(from, to)))
}

// The place of the first value that is the one looked for: none for what was forgotten, which is equal to nothing.
fn index_of(items: &List, item: &Value, left: &mut u64) -> Result<Option<usize>, Stop> {
    // Eight values compared are a step, besides what is read inside one.
    const FEW: usize = 8;
    if unknown(&[item]) {
        return Ok(None);
    }
    for (at, one) in items.iter().enumerate() {
        if at % FEW == 0 {
            step(left, 1)?;
        }
        if same(one, item, left)? {
            return Ok(Some(at));
        }
    }
    Ok(None)
}

fn joined(items: &List, between: &str, left: &mut u64) -> Result<Value, Stop> {
    let mut out = String::new();
    for (at, item) in items.iter().enumerate() {
        let before = out.len();
        if at > 0 {
            out.push_str(between);
        }
        let shown = show_after(&mut out, item.reveal())?;
        step(left, 1 + shown + steps_of(out.len() - before))?;
    }
    Ok(Value::text(out))
}

/// A method asked of a list with these arguments, each revealed; none when a list has no such method.
pub(crate) fn ask(items: &List, what: Ask, args: &[Value], left: &mut u64) -> Result<Option<Value>, Stop> {
    let len = items.len();
    Ok(Some(match (what, args) {
        (Ask::Take, [Value::Int(n)]) => some_of(items, 0, many(*n), left)?,
        (Ask::Skip, [Value::Int(n)]) => some_of(items, many(*n), len, left)?,
        (Ask::Slice, [Value::Int(from), Value::Int(to)]) => some_of(items, many(*from), many(*to), left)?,
        (Ask::Reverse, []) => {
            step(left, len as u64)?;
            let mut all = items.to_vec();
            all.reverse();
            Value::List(all.into())
        }
        (Ask::Enumerate, []) => {
            step(left, 2 * len as u64)?;
            let paired = |(at, item): (i64, &Value)| Value::Tuple([Value::Int(at), item.clone()].into());
            Value::List((0..).zip(items.iter()).map(paired).collect())
        }
        (Ask::Zip, [Value::List(other)]) => {
            step(left, 2 * len.min(other.len()) as u64)?;
            let paired = |(a, b): (&Value, &Value)| Value::Tuple([a.clone(), b.clone()].into());
            Value::List(items.iter().zip(other.iter()).map(paired).collect())
        }
        (Ask::Chunks, [Value::Int(n)]) => {
            let size = part(*n, "chunks")?;
            step(left, len as u64)?;
            let all = items.to_vec();
            Value::List(all.chunks(size).map(|part| Value::List(part.to_vec().into())).collect())
        }
        (Ask::Windows, [Value::Int(n)]) => {
            let size = part(*n, "windows")?;
            step(left, ((len + 1).saturating_sub(size) as u64).saturating_mul(size as u64))?;
            let all = items.to_vec();
            Value::List(all.windows(size).map(|part| Value::List(part.to_vec().into())).collect())
        }
        (Ask::Has, [item]) => Value::Bool(index_of(items, item, left)?.is_some()),
        (Ask::IndexOf, [item]) => place(index_of(items, item, left)?),
        (Ask::Join, [Value::Text(between)]) => joined(items, between, left)?,
        // How many were asked for is not known any more, or where from.
        (Ask::Skip, [Value::Forgotten]) => Value::List(items.clone()),
        (_, args) if args.iter().any(|arg| unknown(&[arg])) => Value::List(List::new()),
        _ => return Ok(None),
    }))
}

/// A list with the value at a place replaced by another, of the arguments given for it, each revealed, which it takes;
/// none when they are not a place and a value.
pub(crate) fn changed(items: List, args: &mut [Value]) -> Result<Option<Value>, Stop> {
    let [at, value] = args else { return Ok(None) };
    let len = items.len();
    match at {
        Value::Int(n) => {
            let made = usize::try_from(*n).ok().and_then(|at| items.with(at, std::mem::take(value)));
            made.map(|made| Some(Value::List(made)))
                .ok_or_else(|| Stop::said(format!("a list of {len} has no item at {n} to put another in place of")))
        }
        Value::Forgotten => Ok(Some(Value::List(items))),
        _ => Ok(None),
    }
}

// Holds keys to what has an order, each with every other: two amounts of one currency, and tuples of such parts.
fn in_one_order(keys: &[&Value]) -> Result<(), Stop> {
    let known: Vec<&Value> = keys.iter().map(|key| key.reveal()).filter(|key| !unknown(&[key])).collect();
    let Some(first) = known.first() else { return Ok(()) };
    if let Value::Tuple(parts) = first {
        for at in 0..parts.len() {
            let part = |key: &&'_ Value| if let Value::Tuple(parts) = key { parts.get(at).cloned() } else { None };
            let all: Vec<Value> = known.iter().filter_map(part).collect();
            in_one_order(&all.iter().collect::<Vec<_>>())?;
        }
        return Ok(());
    }
    known.iter().try_for_each(|one| order(first, one).map(drop))
}

// What a value compared with another of its kind takes, in quarters of a step: a tuple is most often told apart by its
// first part, which may be as another's.
fn compared_with(value: &Value) -> u64 {
    match value {
        Value::Tuple(parts) => 1 + parts.iter().map(compared_with).sum::<u64>(),
        one => 1 + 4 * whole(one),
    }
}

// The values by their keys. One whose key was forgotten comes after every other.
fn sorted(keys: Vec<Value>, mut values: Vec<Value>, left: &mut u64) -> Result<Value, Stop> {
    let by = if keys.is_empty() { &values } else { &keys };
    // Each level of a sort by halves puts every value in its place among a half, by what is read of the two compared.
    let read = by.iter().map(|one| compared_with(one.reveal())).sum::<u64>() / 4;
    step(left, u64::from(usize::BITS - by.len().leading_zeros()).saturating_mul(read))?;
    in_one_order(&by.iter().collect::<Vec<_>>())?;
    let compared = |a: &Value, b: &Value| order_of_keys(a, b, Ordering::Greater).unwrap_or(Ordering::Equal);
    if keys.is_empty() {
        values.sort_by(compared);
    } else {
        let mut both: Vec<(Value, Value)> = keys.into_iter().zip(values).collect();
        both.sort_by(|(a, _), (b, _)| compared(a, b));
        values = both.into_iter().map(|(_, value)| value).collect();
    }
    Ok(Value::List(values.into()))
}

// The key of a value, but of what was forgotten, which is none.
fn known(at: &Value) -> Result<Option<Key>, Stop> {
    if let Value::Forgotten = at.reveal() { Ok(None) } else { key(at.reveal()).map(Some) }
}

/// What is made of the values that a loop kept with their keys, or with none, where each is its own.
pub(crate) fn settled(how: Keyed, keys: Vec<Value>, values: Vec<Value>, left: &mut u64) -> Result<Value, Stop> {
    match how {
        Keyed::Sorted => sorted(keys, values, left),
        Keyed::Unique => {
            let keys = if keys.is_empty() { values.clone() } else { keys };
            let (mut seen, mut first) = (BTreeSet::new(), Vec::new());
            for (at, value) in keys.into_iter().zip(values) {
                step(left, sought(&at, seen.len()))?;
                if let Some(at) = known(&at)?
                    && seen.insert(at)
                {
                    first.push(value);
                }
            }
            Ok(Value::List(first.into()))
        }
        Keyed::Grouped => {
            let mut groups: BTreeMap<Key, Vec<Value>> = BTreeMap::new();
            for (at, value) in keys.into_iter().zip(values) {
                step(left, sought(&at, groups.len()))?;
                if let Some(at) = known(&at)? {
                    groups.entry(at).or_default().push(value);
                }
            }
            Ok(Value::Map(map_of(groups.into_iter().map(|(at, all)| (at, Value::List(all.into()))).collect())))
        }
        Keyed::Parted => {
            let (mut yes, mut no) = (Vec::new(), Vec::new());
            for (holds, value) in keys.into_iter().zip(values) {
                if holds.is_truthy() { yes.push(value) } else { no.push(value) }
            }
            Ok(Value::Tuple([Value::List(yes.into()), Value::List(no.into())].into()))
        }
    }
}
