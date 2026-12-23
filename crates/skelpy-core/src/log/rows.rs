//! The rows a collection's write changed (docs/spec/log.md, "A write"): written as each row made, changed, or taken
//! away, by its `id`, and applied to the rows as they are, each found by its `id`.

use super::event::record;
use crate::map::Map;
use crate::text;
use crate::value::Value;
use crate::value::list::{List, Slot};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Whether a write is of rows.
#[must_use]
pub fn is_row_patch(value: &Value) -> bool {
    matches!(value.field("k"), Some(Value::Text(kind)) if &**kind == "rows")
}

// What a row of a collection is known by: an `Id`, or its `id` that is an `Id`, a number, or a text.
fn written_id(row: &Value) -> Option<&Value> {
    match row {
        Value::Id(_) => Some(row),
        Value::Rec(_) => {
            let id = row.field("id")?.reveal();
            matches!(id, Value::Id(_) | Value::Int(_) | Value::Text(_)).then_some(id)
        }
        _ => None,
    }
}

/// How many rows two lists share at the start and at the end. A write copies the list and replaces, adds, or drops the
/// rows it touches, so what lies between is the rows written.
#[must_use]
pub fn shared_ends(prev: &[Value], next: &[Value]) -> (usize, usize) {
    let mut head = 0;
    while head < prev.len() && head < next.len() && prev[head] == next[head] {
        head += 1;
    }
    let mut tail = 0;
    while tail < prev.len() - head
        && tail < next.len() - head
        && prev[prev.len() - 1 - tail] == next[next.len() - 1 - tail]
    {
        tail += 1;
    }
    (head, tail)
}

/// The rows a write of a collection changed, from its rows before to its rows after; none when a row of either is not
/// known by an `id`, or when the patch, applied to the rows before, would not give the rows after in their order, as
/// when a write moves a row: the collection is then written whole.
#[must_use]
pub fn row_patch(before: &Value, after: &Value) -> Option<Value> {
    let Value::List(next) = after else { return None };
    let held = match before {
        Value::List(prev) => prev,
        Value::None => List::empty(),
        _ => return None,
    };
    let (prev, next_rows) = (held.to_vec(), next.to_vec());
    let (start, end) = shared_ends(&prev, &next_rows);
    if !prev.iter().all(|row| written_id(row).is_some()) {
        return None;
    }
    let (gone, fresh) = (&prev[start..prev.len() - end], &next_rows[start..next_rows.len() - end]);
    let matched = Matched::of(gone, fresh)?;
    // The rows kept are in their order before, and the rows made after them all, and after every row of the list,
    // where a patch puts them.
    let mut last = None;
    let mut made = false;
    for pair in &matched.pairs {
        match pair {
            Some(at) if made || last.is_some_and(|last| last >= *at) => return None,
            Some(at) => last = Some(*at),
            None => made = true,
        }
    }
    if made && end > 0 {
        return None;
    }
    // A row of the patch is the first of its id in the list, as a patch is applied to the first.
    let first = |id: &Value| held.find(id).map(|slot| held.place(slot));
    let kept_first = matched.before.iter().enumerate().all(|(at, (id, _))| first(id) == Some(start + at));
    let made_new = matched.made().all(|(id, _)| first(id).is_none());
    (kept_first && made_new).then(|| matched.patch())
}

/// Whether every row of a list is known by an `id`, as a collection written by its rows is.
#[must_use]
pub fn rows_known(rows: &List) -> bool {
    rows.iter().all(|row| written_id(row).is_some())
}

/// The rows a write of a collection changed, from rows that were all known by an `id`, when the write says which
/// slots of the list it touched: what was in them before, and what is in them after, so the patch costs the rows
/// written and not the rows the collection holds. None when a row written is not known by an `id`, or when the patch,
/// applied to the rows before, would not give the rows after in their order.
#[must_use]
pub fn row_patch_at(before: &List, after: &List, slots: &[Slot]) -> Option<Value> {
    let mut slots = slots.to_vec();
    slots.sort_unstable();
    slots.dedup();
    let gone_at: Vec<Slot> = slots.iter().copied().filter(|slot| before.row(*slot).is_some()).collect();
    let fresh_at: Vec<Slot> = slots.iter().copied().filter(|slot| after.row(*slot).is_some()).collect();
    let gone: Vec<Value> = gone_at.iter().filter_map(|slot| before.row(*slot).cloned()).collect();
    let fresh: Vec<Value> = fresh_at.iter().filter_map(|slot| after.row(*slot).cloned()).collect();
    let matched = Matched::of(&gone, &fresh)?;
    // A row kept stays in its slot, as a patch keeps it in its place; and a row is the first of its id in the list, as
    // a patch is applied to the first.
    for (at, pair) in matched.pairs.iter().enumerate() {
        if pair.is_some_and(|was| gone_at[was] != fresh_at[at]) {
            return None;
        }
    }
    // The list written is found in through its index, which the lists made from it carry.
    if !matched.before.iter().zip(&gone_at).all(|((id, _), slot)| before.find_to_write(id) == Some(*slot)) {
        return None;
    }
    // The rows made come after every other row of the list, in the order of their slots, where a patch puts them.
    let made: Vec<Slot> =
        matched.pairs.iter().zip(&fresh_at).filter(|(pair, _)| pair.is_none()).map(|(_, slot)| *slot).collect();
    if let Some(first) = made.first()
        && after.place(*first) + made.len() != after.len()
    {
        return None;
    }
    matched.made().all(|(id, _)| before.find_to_write(id).is_none()).then(|| matched.patch())
}

// Each row by its id, in the order of the rows; none when two rows have one id, whose patch could not say which.
// A few rows are matched one with another, and many through a map of their keys.
fn by_id(rows: &[Value]) -> Option<Vec<(&Value, &Value)>> {
    let mut out: Vec<(&Value, &Value)> = Vec::with_capacity(rows.len());
    if rows.len() <= 16 {
        for row in rows {
            let id = written_id(row)?;
            if out.iter().any(|(seen, _)| *seen == id) {
                return None;
            }
            out.push((id, row));
        }
        return Some(out);
    }
    let mut seen: HashSet<String> = HashSet::with_capacity(rows.len());
    for row in rows {
        let id = written_id(row)?;
        if !seen.insert(id.key()) {
            return None;
        }
        out.push((id, row));
    }
    Some(out)
}

// The rows a write touched, before and after it, each by its id, and each row after with the row before of its id,
// none for a row made.
struct Matched<'a> {
    before: Vec<(&'a Value, &'a Value)>,
    after: Vec<(&'a Value, &'a Value)>,
    pairs: Vec<Option<usize>>,
}

impl<'a> Matched<'a> {
    fn of(gone: &'a [Value], fresh: &'a [Value]) -> Option<Matched<'a>> {
        let before = by_id(gone)?;
        let after = by_id(fresh)?;
        // Many rows are found through a map of their keys, as a few are by a look at each.
        let pairs = if before.len() <= 16 {
            after.iter().map(|(id, _)| before.iter().position(|(seen, _)| seen == id)).collect()
        } else {
            let at: HashMap<String, usize> = before.iter().enumerate().map(|(at, (id, _))| (id.key(), at)).collect();
            after.iter().map(|(id, _)| at.get(&id.key()).copied()).collect()
        };
        Some(Matched { before, after, pairs })
    }

    // The rows made, in their order.
    fn made(&self) -> impl Iterator<Item = &(&'a Value, &'a Value)> {
        self.after.iter().zip(&self.pairs).filter(|(_, pair)| pair.is_none()).map(|(row, _)| row)
    }

    // The patch: each row taken away or changed, in the order of the keys of their ids, and then each row made, in the
    // order the rows after hold them, which is the order a patch puts them in.
    fn patch(&self) -> Value {
        let mut now: Vec<Option<&Value>> = vec![None; self.before.len()];
        for (row, pair) in self.after.iter().zip(&self.pairs) {
            if let Some(at) = pair {
                now[*at] = Some(row.1);
            }
        }
        let mut patches: Vec<(&Value, Value)> = Vec::new();
        for ((id, row), now) in self.before.iter().zip(now) {
            let changed = match now {
                None => Value::None,
                Some(now) if now != *row => now.clone(),
                Some(_) => continue,
            };
            patches.push((id, record(vec![("id", (*id).clone()), ("before", (*row).clone()), ("after", changed)])));
        }
        // In the order of the keys of their ids: an identity's is its hex, whose order is its bytes'.
        if patches.len() > 1 {
            patches.sort_by(|a, b| match (a.0, b.0) {
                (Value::Id(x), Value::Id(y)) => x.cmp(y),
                _ => text::order(&a.0.key(), &b.0.key()),
            });
        }
        let mut rows: Vec<Value> = patches.into_iter().map(|(_, patch)| patch).collect();
        rows.extend(
            self.made().map(|(id, row)| {
                record(vec![("id", (*id).clone()), ("before", Value::None), ("after", (*row).clone())])
            }),
        );
        record(vec![("k", Value::text("rows")), ("rows", Value::List(rows.into()))])
    }
}

/// The rows of a collection while row patches are applied to it one after another, as a log is read: each row is
/// found by its `id`, and a row taken away leaves a gap that `finish` closes, so a patch costs the rows it names and
/// not the rows the collection holds.
pub struct RowFold {
    rows: Vec<Option<Value>>,
    at: Map<RowId, usize>,
    // A list that holds two rows with one id cannot be followed by id, and is applied the long way.
    twice: bool,
}

// What a row is known by: an `Id`, a number, or a text.
#[derive(Clone, PartialEq, Eq, Hash)]
enum RowId {
    Id([u8; 16]),
    Int(i64),
    Text(Arc<str>),
}

// The identity a value is; none of anything else, which no row is known by.
fn id_key(id: &Value) -> Option<RowId> {
    Some(match id {
        Value::Id(id) => RowId::Id(*id),
        Value::Int(n) => RowId::Int(*n),
        Value::Text(text) => RowId::Text(text.clone()),
        _ => return None,
    })
}

// What a row is known by in a fold: its id, or the row itself when it is a number or a text.
fn fold_key(row: &Value) -> Option<RowId> {
    id_key(written_id(row).unwrap_or(row))
}

impl RowFold {
    /// The fold of a collection's rows as they are.
    #[must_use]
    pub fn new(current: Option<&Value>) -> RowFold {
        let mut fold = RowFold { rows: Vec::new(), at: Map::default(), twice: false };
        for (place, row) in current.map_or(List::empty(), Value::items).iter().enumerate() {
            fold.note(row, place);
            fold.rows.push(Some(row.clone()));
        }
        fold
    }

    fn note(&mut self, row: &Value, place: usize) {
        let Some(key) = fold_key(row) else { return };
        match self.at.entry(key) {
            Entry::Occupied(_) => self.twice = true,
            Entry::Vacant(free) => {
                free.insert(place);
            }
        }
    }

    /// A row patch applied.
    pub fn apply(&mut self, patch: &Value) -> &mut RowFold {
        let Some(Value::List(rows)) = patch.field("rows") else { return self };
        for item in rows.iter() {
            let id = item.field("id").unwrap_or(&Value::None);
            let after = item.field("after").unwrap_or(&Value::None);
            let key = id_key(id);
            let place = if self.twice { self.scan(id) } else { key.as_ref().and_then(|key| self.at.get(key)).copied() };
            match (after, place) {
                (Value::None, Some(place)) => self.drop(place),
                (Value::None, None) => {}
                (_, Some(place)) => {
                    self.rows[place] = Some(after.clone());
                    if self.twice {
                        continue;
                    }
                    // A row put in another's place keeps the place under its own id.
                    let now = fold_key(after);
                    if now != key {
                        if let Some(key) = &key {
                            self.at.remove(key);
                        }
                        if let Some(now) = now {
                            match self.at.entry(now) {
                                Entry::Occupied(_) => self.twice = true,
                                Entry::Vacant(free) => {
                                    free.insert(place);
                                }
                            }
                        }
                    }
                }
                (_, None) => {
                    self.rows.push(Some(after.clone()));
                    let place = self.rows.len() - 1;
                    self.note(after, place);
                }
            }
        }
        self
    }

    fn scan(&self, id: &Value) -> Option<usize> {
        self.rows.iter().position(|row| {
            row.as_ref().is_some_and(|row| match written_id(row) {
                Some(found) => found == id,
                None => row == id,
            })
        })
    }

    fn drop(&mut self, place: usize) {
        if self.twice {
            self.rows.remove(place);
            return;
        }
        if let Some(key) = self.rows[place].as_ref().and_then(fold_key) {
            self.at.remove(&key);
        }
        self.rows[place] = None;
    }

    /// The rows, the gaps closed.
    #[must_use]
    pub fn finish(self) -> Value {
        Value::List(self.rows.into_iter().flatten().collect())
    }
}

/// A row patch applied to a collection's rows.
#[must_use]
pub fn apply_row_patch(current: &Value, patch: &Value) -> Value {
    if !matches!(patch.field("rows"), Some(Value::List(_))) {
        return if matches!(current, Value::List(_)) { current.clone() } else { Value::List(Vec::new().into()) };
    }
    let mut fold = RowFold::new(Some(current));
    fold.apply(patch);
    fold.finish()
}
