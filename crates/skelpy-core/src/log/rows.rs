//! The rows a collection's write changed (docs/spec/log.md, "A write"): written as each row made, changed, or taken
//! away, by its `id`, and applied to the rows as they are, each found by its `id`.

use super::event::record;
use crate::text;
use crate::value::Value;
use crate::value::list::{List, Slot};
use std::collections::HashMap;
use std::collections::hash_map::Entry;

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
/// known by an `id`, and the collection is written whole.
#[must_use]
pub fn row_patch(before: &Value, after: &Value) -> Option<Value> {
    let Value::List(next) = after else { return None };
    let prev: Vec<Value> = match before {
        Value::List(prev) => prev.to_vec(),
        Value::None => Vec::new(),
        _ => return None,
    };
    let next = next.to_vec();
    let (start, end) = shared_ends(&prev, &next);
    if !prev.iter().all(|row| written_id(row).is_some()) {
        return None;
    }
    patch_of(&prev[start..prev.len() - end], &next[start..next.len() - end])
}

/// Whether every row of a list is known by an `id`, as a collection written by its rows is.
#[must_use]
pub fn rows_known(rows: &List) -> bool {
    rows.iter().all(|row| written_id(row).is_some())
}

/// The rows a write of a collection changed, from rows that were all known by an `id`, when the write says which
/// slots of the list it touched: what was in them before, and what is in them after, so the patch costs the rows
/// written and not the rows the collection holds. None when a row written is not known by an `id`.
#[must_use]
pub fn row_patch_at(before: &List, after: &List, slots: &[Slot]) -> Option<Value> {
    let gone: Vec<Value> = slots.iter().filter_map(|slot| before.row(*slot).cloned()).collect();
    let fresh: Vec<Value> = slots.iter().filter_map(|slot| after.row(*slot).cloned()).collect();
    patch_of(&gone, &fresh)
}

// Each row by its id, the last of an id the one kept, in the order ids first come; every row here was found to have one.
// A few rows are matched one with another, and many through a map of their keys.
fn by_id(rows: &[Value]) -> Vec<(&Value, &Value)> {
    let mut out: Vec<(&Value, &Value)> = Vec::with_capacity(rows.len());
    if rows.len() <= 16 {
        for row in rows {
            let Some(id) = written_id(row) else { continue };
            match out.iter_mut().find(|(seen, _)| *seen == id) {
                Some(held) => held.1 = row,
                None => out.push((id, row)),
            }
        }
        return out;
    }
    let mut at: HashMap<String, usize> = HashMap::with_capacity(rows.len());
    for row in rows {
        let Some(id) = written_id(row) else { continue };
        match at.entry(id.key()) {
            Entry::Occupied(held) => out[*held.get()].1 = row,
            Entry::Vacant(free) => {
                free.insert(out.len());
                out.push((id, row));
            }
        }
    }
    out
}

// The patch of the rows that were there and the rows that are there now: each row taken away, changed, or made, by
// its `id`, in the order of the keys of their ids.
fn patch_of(gone: &[Value], fresh: &[Value]) -> Option<Value> {
    if !fresh.iter().all(|row| written_id(row).is_some()) {
        return None;
    }
    let before = by_id(gone);
    let after = by_id(fresh);
    let find = |rows: &[(&Value, &Value)], id: &Value| -> Option<usize> {
        if rows.len() <= 16 {
            return rows.iter().position(|(seen, _)| *seen == id);
        }
        None
    };
    // Many rows are found through a map of their keys, as a few are by a look at each.
    let index = |rows: &[(&Value, &Value)]| -> HashMap<String, usize> {
        if rows.len() <= 16 {
            return HashMap::new();
        }
        rows.iter().enumerate().map(|(at, (id, _))| (id.key(), at)).collect()
    };
    let (before_at, after_at) = (index(&before), index(&after));
    let place = |rows: &[(&Value, &Value)], at: &HashMap<String, usize>, id: &Value| -> Option<usize> {
        if rows.len() <= 16 { find(rows, id) } else { at.get(&id.key()).copied() }
    };
    let mut patches: Vec<(&Value, Value)> = Vec::new();
    for (id, row) in &before {
        let changed = match place(&after, &after_at, id) {
            None => Value::None,
            Some(at) if after[at].1 != *row => after[at].1.clone(),
            Some(_) => continue,
        };
        patches.push((id, record(vec![("id", (*id).clone()), ("before", (*row).clone()), ("after", changed)])));
    }
    for (id, row) in &after {
        if place(&before, &before_at, id).is_none() {
            patches.push((id, record(vec![("id", (*id).clone()), ("before", Value::None), ("after", (*row).clone())])));
        }
    }
    // In the order of the keys of their ids: an identity's is its hex, whose order is its bytes'.
    if patches.len() > 1 {
        patches.sort_by(|a, b| match (a.0, b.0) {
            (Value::Id(x), Value::Id(y)) => x.cmp(y),
            _ => text::order(&a.0.key(), &b.0.key()),
        });
    }
    let rows = patches.into_iter().map(|(_, patch)| patch).collect();
    Some(record(vec![("k", Value::text("rows")), ("rows", Value::List(rows))]))
}

/// The rows of a collection while row patches are applied to it one after another, as a log is read: each row is
/// found by its `id`, and a row taken away leaves a gap that `finish` closes, so a patch costs the rows it names and
/// not the rows the collection holds.
pub struct RowFold {
    rows: Vec<Option<Value>>,
    at: HashMap<String, usize>,
    // A list that holds two rows with one id cannot be followed by id, and is applied the long way.
    twice: bool,
}

// The key of an identity, with its kind: of an `Id`, a number, or a text; none of anything else, which no row is
// known by.
fn id_key(id: &Value) -> Option<String> {
    let kind = match id {
        Value::Id(_) => "id",
        Value::Int(_) => "int",
        Value::Text(_) => "text",
        _ => return None,
    };
    Some(format!("{kind}:{}", id.key()))
}

// What a row is known by in a fold: its id, or the row itself when it is a number or a text.
fn fold_key(row: &Value) -> Option<String> {
    id_key(written_id(row).unwrap_or(row))
}

impl RowFold {
    /// The fold of a collection's rows as they are.
    #[must_use]
    pub fn new(current: Option<&Value>) -> RowFold {
        let mut fold = RowFold { rows: Vec::new(), at: HashMap::new(), twice: false };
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
