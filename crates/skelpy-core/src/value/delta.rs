//! What a window is sent of a list of rows that changed, or of a map or a set (`entry_delta`): the rows new or changed, the keys of those gone, and where the
//! rows go when it is not where the window would keep them, `{at?, drop, k: "delta", order?, place?, upsert}`.
//!
//! A window keeps its rows where they were, puts a new row last, and drops the rows of `drop`. A row put elsewhere, as
//! a row that comes first in a flow sorted down, is said by `place`, its key, and `at`, its index among the rows the
//! window holds after: the new rows that do not go last, and of the rows it kept only those that moved, the fewest that
//! put the others back in order (those outside the longest run of rows that kept their order). When most rows moved,
//! `order` says the key of every row instead. A key is a row's `id`, or the row itself when it has none, sent as the
//! value it is (docs/spec/protocols.md, "What a window is sent").

use super::list::{List, RowKey, Slot};
use super::{Rec, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Whether a value is a delta.
#[must_use]
pub fn is_delta(value: &Value) -> bool {
    matches!(value.field("k"), Some(Value::Text(k)) if &**k == "delta")
}

/// Whether a delta leaves the rows as they are: it drops, sends, and moves none.
#[must_use]
pub fn changes_nothing(delta: &Value) -> bool {
    let empty = |name: &str| delta.field(name).is_none_or(|list| list.items().is_empty());
    empty("drop") && empty("upsert") && delta.field("order").is_none() && delta.field("place").is_none()
}

// What a row answers to in a delta: its `id`, or the row itself when it has none, compared and hashed as a value, as a
// delta sends it, so neither side makes a text of any key.
#[derive(Clone, Copy)]
struct Key<'v>(&'v Value);

impl<'v> Key<'v> {
    fn of(row: &'v Value) -> Key<'v> {
        match row.field("id") {
            Some(id) if *id != Value::None => Key(id),
            _ => Key(row),
        }
    }

    fn sent(self) -> Value {
        self.0.clone()
    }
}

impl PartialEq for Key<'_> {
    fn eq(&self, other: &Key<'_>) -> bool {
        self.0 == other.0
    }
}

impl Eq for Key<'_> {}

impl std::hash::Hash for Key<'_> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match RowKey::of(self.0.reveal()) {
            Some(key) => key.hash(state),
            None => self.0.show().hash(state),
        }
    }
}

fn delta_of(drop: Vec<Value>, upsert: Vec<Value>, moves: Moves) -> Value {
    let mut fields: Vec<(Arc<str>, Value)> = Vec::with_capacity(6);
    if let Moves::Place(_, at) = &moves {
        fields.push(("at".into(), Value::List(at.iter().map(|at| Value::Int(*at)).collect())));
    }
    fields.push(("drop".into(), Value::List(drop.into())));
    fields.push(("k".into(), Value::text("delta")));
    match moves {
        Moves::None => {}
        Moves::Order(order) => fields.push(("order".into(), Value::List(order.into()))),
        Moves::Place(place, _) => fields.push(("place".into(), Value::List(place.into()))),
    }
    fields.push(("upsert".into(), Value::List(upsert.into())));
    Value::Rec(Rec::new(fields, None))
}

// Where the rows of a delta go besides where the window keeps them.
enum Moves {
    None,
    Order(Vec<Value>),
    Place(Vec<Value>, Vec<i64>),
}

/// The places, among `seq`, of a longest run of numbers that rise: O(n log n), patience sorting.
fn rising(seq: &[usize]) -> Vec<bool> {
    // `tails[k]`: the place in `seq` of the least number that ends a rising run of k + 1; `back`: the place before.
    let mut tails: Vec<usize> = Vec::new();
    let mut back: Vec<usize> = vec![usize::MAX; seq.len()];
    for (at, value) in seq.iter().enumerate() {
        let k = tails.partition_point(|&tail| seq[tail] < *value);
        if k > 0 {
            back[at] = tails[k - 1];
        }
        if k == tails.len() {
            tails.push(at);
        } else {
            tails[k] = at;
        }
    }
    let mut kept = vec![false; seq.len()];
    let mut at = tails.last().copied().unwrap_or(usize::MAX);
    while at != usize::MAX {
        kept[at] = true;
        at = back[at];
    }
    kept
}

/// So many rows, at most, a delta finds come and gone by walking both lists side by side, before it looks every row up
/// by its key.
const WALKED: usize = 16;

type Hashed<K, V> = HashMap<K, V, foldhash::fast::RandomState>;
type HashedSet<K> = HashSet<K, foldhash::fast::RandomState>;

fn hashed<K, V>(capacity: usize) -> Hashed<K, V> {
    Hashed::with_capacity_and_hasher(capacity, foldhash::fast::RandomState::default())
}

/// What a delta says of the rows: those it sends, the keys of those gone, and of the rows the window holds after, those
/// it puts elsewhere than it keeps them, by their places, and how many it holds.
struct Found<'v> {
    drop: Vec<Value>,
    upsert: Vec<Value>,
    keys: Vec<Key<'v>>,
    moved: Vec<usize>,
    added: usize,
}

impl Found<'_> {
    // What the window holds after, said as the window keeps rows: a new row last, unless it is placed.
    fn delta(self) -> Value {
        let Found { drop, upsert, keys, moved, added } = self;
        let rows = keys.len();
        // New rows that come last, after every row kept in its order, go where the window puts them.
        let appended = moved.len() == added && moved.iter().enumerate().all(|(nth, at)| *at == rows - added + nth);
        let moves = if moved.is_empty() || appended {
            Moves::None
        } else if moved.len() * 2 > rows {
            Moves::Order(keys.iter().map(|key| key.sent()).collect())
        } else {
            let place = moved.iter().map(|at| keys[*at].sent()).collect();
            Moves::Place(place, moved.iter().map(|at| i64::try_from(*at).unwrap_or(i64::MAX)).collect())
        };
        delta_of(drop, upsert, moves)
    }
}

/// The delta from the rows a window holds, `before`, to the rows it is to hold, `after`.
///
/// Both lists are walked side by side, a row that answers to the same key in both compared where it is: a row changed,
/// come, gone, or moved by a few places costs the rows of the window read once, and no hash of any. Past a few rows
/// come and gone, each row is looked up by its key, and of the rows kept the window is told where those go that are not
/// in the longest run of rows that kept their order.
#[must_use]
pub fn row_delta(before: Option<&Value>, after: &Value) -> Value {
    // The same rows, as a window that nothing reached holds them: nothing to send.
    if let (Some(Value::List(held)), Value::List(asked)) = (before, after)
        && held.same(asked)
    {
        return delta_of(Vec::new(), Vec::new(), Moves::None);
    }
    let before: Vec<&Value> = before.map_or(List::empty(), Value::items).iter().collect();
    let after: Vec<&Value> = after.items().iter().collect();
    walked(&before, &after).unwrap_or_else(|| keyed(&before, &after)).delta()
}

// The delta of two lists walked side by side: at a row whose key differs, the nearest place where the keys meet again,
// the rows between come and gone. None past `WALKED` rows come and gone, or when a key comes twice.
fn walked<'v>(before: &[&'v Value], after: &[&'v Value]) -> Option<Found<'v>> {
    let old: Vec<Key> = before.iter().map(|row| Key::of(row)).collect();
    let new: Vec<Key> = after.iter().map(|row| Key::of(row)).collect();
    let (mut i, mut j, mut spent) = (0, 0, 0);
    let mut found = Found { drop: Vec::new(), upsert: Vec::new(), keys: new.clone(), moved: Vec::new(), added: 0 };
    let mut gone: Vec<Key> = Vec::new();
    while i < old.len() || j < new.len() {
        if i < old.len() && j < new.len() && old[i] == new[j] {
            if before[i] != after[j] {
                found.upsert.push(after[j].clone());
            }
            i += 1;
            j += 1;
            continue;
        }
        // The fewest rows gone, `a`, and come, `b`, after which the keys meet again; past the end of either list, the
        // rest of the other, as rows that come last as a window scrolls or grows, or leave the end.
        let meet = if i == old.len() || j == new.len() {
            (old.len() - i, new.len() - j)
        } else {
            let meet = (1..=WALKED - spent).find_map(|d| {
                (0..=d).map(|a| (a, d - a)).find(|(a, b)| {
                    let (at, to) = (i + a, j + b);
                    (at < old.len() && to < new.len() && old[at] == new[to]) || (at == old.len() && to == new.len())
                })
            })?;
            spent += meet.0 + meet.1;
            meet
        };
        for key in &old[i..i + meet.0] {
            gone.push(*key);
            found.drop.push(key.sent());
        }
        for (to, row) in after.iter().enumerate().skip(j).take(meet.1) {
            found.upsert.push((*row).clone());
            found.moved.push(to);
            found.added += 1;
        }
        i += meet.0;
        j += meet.1;
    }
    // A key gone and come again, or come twice, is a row that moved, or rows a window keeps as one: looked up by key.
    let come = found.moved.iter().map(|at| new[*at]);
    let mut seen: HashedSet<Key> =
        HashedSet::with_capacity_and_hasher(gone.len() + found.added, foldhash::fast::RandomState::default());
    for key in gone.iter().copied().chain(come) {
        if !seen.insert(key) {
            return None;
        }
    }
    Some(found)
}

// The delta of two lists by the keys of their rows: of `before` each key's first place, of `after` each key in the order
// of its first place, with the last row of it.
fn keyed<'v>(before: &[&'v Value], after: &[&'v Value]) -> Found<'v> {
    let mut was: Hashed<Key, (usize, &Value)> = hashed(before.len());
    for (at, row) in before.iter().enumerate() {
        was.entry(Key::of(row)).or_insert((at, *row));
    }
    let mut rows: Vec<(Key, &Value)> = Vec::with_capacity(after.len());
    let mut is: Hashed<Key, usize> = hashed(after.len());
    for row in after {
        let key = Key::of(row);
        if let Some(at) = is.get(&key) {
            rows[*at].1 = row;
        } else {
            is.insert(key, rows.len());
            rows.push((key, row));
        }
    }
    let drop: Vec<Value> = before
        .iter()
        .enumerate()
        .filter(|(at, row)| {
            let key = Key::of(row);
            was.get(&key).is_some_and(|(first, _)| first == at) && !is.contains_key(&key)
        })
        .map(|(_, row)| Key::of(row).sent())
        .collect();
    // Of the rows kept, their places before, in their order after: those of a longest rising run stay.
    let mut upsert = Vec::new();
    let mut places: Vec<usize> = Vec::new();
    let mut from: Vec<Option<usize>> = Vec::with_capacity(rows.len());
    for (key, row) in &rows {
        if let Some((at, held)) = was.get(key) {
            if *held != *row {
                upsert.push((*row).clone());
            }
            from.push(Some(places.len()));
            places.push(*at);
        } else {
            upsert.push((*row).clone());
            from.push(None);
        }
    }
    let stays = rising(&places);
    let moved: Vec<usize> = (0..rows.len()).filter(|at| from[*at].is_none_or(|kept| !stays[kept])).collect();
    let added = from.iter().filter(|from| from.is_none()).count();
    Found { drop, upsert, keys: rows.into_iter().map(|(key, _)| key).collect(), moved, added }
}

/// The delta from one map or set to another, `{drop, k: "delta", upsert}`: the keys gone, and each entry new or changed,
/// a tuple of its key and its value, or what a set holds, at the cost of what the two do not share. None when they are
/// not both maps or both sets.
#[must_use]
pub fn entry_delta(before: &Value, after: &Value) -> Option<Value> {
    let (mut drop, mut upsert) = (Vec::new(), Vec::new());
    match (before, after) {
        (Value::Map(was), Value::Map(now)) => {
            for (key, _, held) in now.changes_from(was, usize::MAX, |a, b| a == b)? {
                match held {
                    Some(held) => upsert.push(Value::Tuple(vec![key.value().clone(), held].into())),
                    None => drop.push(key.value().clone()),
                }
            }
        }
        (Value::Set(was), Value::Set(now)) => {
            for (key, _, held) in now.changes_from(was, usize::MAX, |(), ()| true)? {
                if held.is_some() { &mut upsert } else { &mut drop }.push(key.value().clone());
            }
        }
        _ => return None,
    }
    Some(delta_of(drop, upsert, Moves::None))
}

// A map or a set after a delta of it, changed in its place when nothing else holds it.
fn apply_entry_delta(mut held: Value, delta: &Value) -> Option<Value> {
    let list = |name: &str| delta.field(name).map(Value::items).into_iter().flat_map(List::iter);
    for key in list("drop") {
        let key = super::key::Key::of(key.clone())?;
        match &mut held {
            Value::Map(map) if map.get(&key).is_some() => *map = map.remove(&key),
            Value::Set(set) if set.get(&key).is_some() => *set = set.remove(&key),
            _ => return None,
        }
    }
    for entry in list("upsert") {
        match (&mut held, entry) {
            (Value::Map(map), Value::Tuple(entry)) => {
                let [key, value] = &entry[..] else { return None };
                map.put(super::key::Key::of(key.clone())?, value.clone());
            }
            (Value::Set(set), key) => {
                set.put(super::key::Key::of(key.clone())?, ());
            }
            _ => return None,
        }
    }
    Some(held)
}

/// A delta that changes no more than one row in so many is taken row by row, each found through the index of the list:
/// past that, reading every row once costs less than a path of the list made again for each. A row taken so costs what
/// reading twelve to thirty rows does, the more the longer the list; and the list it leaves keeps its index, which one
/// read whole makes again.
const FEW: usize = 16;

// The rows that answer to a key, in their order, found through the index a list keeps of its rows: of a key the index
// holds rows by, which a person's value and a row with no `id` are not.
fn answering<'l>(rows: &'l List, key: &'l Value) -> impl Iterator<Item = Slot> + 'l {
    let found = rows.find_each(std::slice::from_ref(key)).into_iter().map(|(slot, _)| slot);
    found.filter(move |slot| rows.row(*slot).is_some_and(|row| Key::of(row) == Key(key)))
}

// The first row that answers to a key: the one the list finds first, read once, but where that is a row a delta does not
// find under the key, as one whose `id` is a person's value that holds it.
fn first_answering(rows: &List, key: &Value) -> Option<Slot> {
    let slot = rows.find_to_write(key)?;
    if rows.row(slot).is_some_and(|row| Key::of(row) == Key(key)) { Some(slot) } else { answering(rows, key).next() }
}

// The rows a window holds after a delta of a few of them, as `apply_delta` says, at the cost of the rows of the delta
// and not of the rows held: each is found by its key, and the list made shares all but those rows with the list held and
// keeps its indexes, so the next delta finds its rows as this one did.
fn apply_few(held: &List, drop: &List, upsert: &List, place: Option<(&List, &List)>) -> Option<List> {
    let mut rows = held.clone();
    for (nth, key) in drop.iter().enumerate() {
        let gone: Vec<Slot> = answering(&rows, key).collect();
        // A key said twice dropped its rows the first time.
        if gone.is_empty() && !drop.iter().take(nth).any(|earlier| Key(earlier) == Key(key)) {
            return None;
        }
        rows = gone.into_iter().fold(rows, |rows, slot| rows.remove(slot));
    }
    for row in upsert {
        rows = match first_answering(&rows, Key::of(row).0) {
            Some(slot) => rows.set(slot, row.clone()),
            None => rows.push(row.clone()),
        };
    }
    let Some((place, at)) = place else { return Some(rows) };
    // Each row placed and the place it goes to, the first said of a place and of a row, found before any is moved.
    let (mut filled, mut placed) = (HashedSet::default(), HashedSet::default());
    let mut moved: Vec<(usize, Slot)> = Vec::new();
    for (key, at) in place.iter().zip(at) {
        let (Some(slot), Value::Int(at)) = (first_answering(&rows, key), at) else { return None };
        let at = usize::try_from(*at).ok().filter(|at| *at < rows.len())?;
        if !filled.contains(&at) && !placed.contains(&slot) {
            filled.insert(at);
            placed.insert(slot);
            moved.push((at, slot));
        }
    }
    // The rows placed are taken out, and put back from the first place to the last: each goes before the row that is
    // then at its place, since the rows before it are there already, and the other rows keep their order.
    moved.sort_unstable();
    let taken: Vec<Value> = moved.iter().map(|(_, slot)| rows.row(*slot).cloned()).collect::<Option<_>>()?;
    rows = moved.iter().fold(rows, |rows, (_, slot)| rows.remove(*slot));
    Some(moved.iter().zip(taken).fold(rows, |rows, ((at, _), row)| rows.spliced(*at, 0, &[row])))
}

/// The rows a window holds after a delta: each row's key read once, and each row of the delta found by it; or the map or
/// the set it holds after one of those. None when the delta is not of what is held, as it drops or places what is not
/// there: whoever holds it asks for it whole. A delta of a few rows of a long list costs those rows, `apply_few`.
#[must_use]
pub fn apply_delta(current: &Value, delta: &Value) -> Option<Value> {
    let held = match current {
        Value::Map(_) | Value::Set(_) => return apply_entry_delta(current.clone(), delta),
        Value::List(held) => held,
        _ => return None,
    };
    let empty = List::empty();
    let list = |name: &str| delta.field(name).map_or(empty, Value::items);
    let (upsert, drop, order, place) = (list("upsert"), list("drop"), delta.field("order"), delta.field("place"));
    if upsert.is_empty() && drop.is_empty() && order.is_none() && place.is_none() {
        return Some(current.clone());
    }
    let places = place.map(|place| (place.items(), list("at")));
    let keyed = |key: &Value| RowKey::of(key).is_some();
    let few = order.is_none()
        && drop.len() + upsert.len() + places.map_or(0, |(place, _)| place.len()) <= held.len() / FEW
        && drop.iter().chain(places.iter().flat_map(|(place, _)| place.iter())).all(keyed)
        && upsert.iter().all(|row| keyed(Key::of(row).0));
    let rows = if few { apply_few(held, drop, upsert, places) } else { apply_whole(held, drop, upsert, order, places) };
    rows.map(Value::List)
}

// The rows a window holds after a delta, as `apply_delta` says, each row held read once: what a delta of many rows, or
// one that says the order of them all, costs anyway.
fn apply_whole(
    held: &List,
    drop: &List,
    upsert: &List,
    order: Option<&Value>,
    place: Option<(&List, &List)>,
) -> Option<List> {
    // Each key dropped, and whether a row answered to it.
    let mut dropped: Hashed<Key, bool> = drop.iter().map(|key| (Key(key), false)).collect();
    let mut keys: Vec<Key> = Vec::with_capacity(held.len() + upsert.len());
    let mut rows: Vec<Value> = Vec::with_capacity(held.len() + upsert.len());
    for row in held {
        let key = Key::of(row);
        if !dropped.is_empty()
            && let Some(found) = dropped.get_mut(&key)
        {
            *found = true;
        } else {
            keys.push(key);
            rows.push(row.clone());
        }
    }
    if dropped.values().any(|found| !found) {
        return None;
    }
    // Each key's first row.
    let mut index: Hashed<Key, usize> = hashed(rows.len() + upsert.len());
    for (at, key) in keys.iter().enumerate() {
        index.entry(*key).or_insert(at);
    }
    for row in upsert {
        let key = Key::of(row);
        if let Some(at) = index.get(&key) {
            rows[*at] = row.clone();
        } else {
            index.insert(key, rows.len());
            keys.push(key);
            rows.push(row.clone());
        }
    }
    if let Some(order) = order {
        let rank: Hashed<Key, usize> = order.items().iter().enumerate().map(|(at, key)| (Key(key), at)).collect();
        if rank.keys().any(|key| !index.contains_key(key)) {
            return None;
        }
        // A row the order does not name goes last, and rows keep their order among themselves.
        let mut ranked: Vec<(usize, usize)> =
            keys.iter().enumerate().map(|(at, key)| (rank.get(key).copied().unwrap_or(usize::MAX), at)).collect();
        ranked.sort_unstable();
        return Some(ranked.into_iter().map(|(_, at)| rows[at].clone()).collect());
    }
    if let Some((place, at)) = place {
        let mut slots: Vec<Option<Value>> = vec![None; rows.len()];
        let mut placed = vec![false; rows.len()];
        for (key, at) in place.iter().zip(at) {
            let (Some(row), Value::Int(at)) = (index.get(&Key(key)).copied(), at) else { return None };
            let slot = usize::try_from(*at).ok().and_then(|at| slots.get_mut(at))?;
            if slot.is_none() && !placed[row] {
                *slot = Some(rows[row].clone());
                placed[row] = true;
            }
        }
        // The other rows fill the places left, in the order they have: as many as the places left.
        let mut others = rows.into_iter().zip(placed).filter(|(_, placed)| !placed).map(|(row, _)| row);
        return Some(slots.into_iter().filter_map(|slot| slot.or_else(|| others.next())).collect());
    }
    Some(rows.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::Personal;

    fn row(id: i64, qty: i64) -> Value {
        Value::Rec(Rec::sorted(vec![("id".into(), Value::Int(id)), ("qty".into(), Value::Int(qty))]))
    }

    #[test]
    fn a_delta_takes_the_rows_held_to_the_rows_asked() {
        let before = Value::List(vec![row(1, 1), row(2, 2), row(3, 3)].into());
        let after = Value::List(vec![row(1, 1), row(3, 4), row(5, 5)].into());
        let delta = row_delta(Some(&before), &after);
        assert!(is_delta(&delta));
        assert_eq!(delta.field("drop").unwrap().items(), &[Value::Int(2)]);
        assert_eq!(delta.field("upsert").unwrap().items(), &[row(3, 4), row(5, 5)]);
        assert_eq!(delta.field("order"), None);
        assert_eq!(apply_delta(&before, &delta).unwrap(), after);
    }

    #[test]
    fn a_delta_says_the_order_when_it_is_another() {
        let before = Value::List(vec![row(1, 1), row(2, 2)].into());
        let after = Value::List(vec![row(3, 3), row(2, 2), row(1, 1)].into());
        let delta = row_delta(Some(&before), &after);
        assert_eq!(delta.field("order").unwrap().items(), &[Value::Int(3), Value::Int(2), Value::Int(1)]);
        assert_eq!(apply_delta(&before, &delta).unwrap(), after);
        assert_eq!(apply_delta(&Value::List(List::new()), &row_delta(None, &after)).unwrap(), after);
    }

    // A delta of a few rows taken row by row leaves what one taken whole leaves, whatever it says and whatever is held:
    // rows held under one key more than once, rows that are no records or have no `id`, a row whose `id` is a person's,
    // which answers to that value and not to the number it holds, a key dropped twice, a row sent twice, a row placed
    // twice or where another is placed, a place past the rows or that is no number, fewer places than rows placed, and a
    // key no row answers to, which both say is not of what is held.
    #[test]
    fn a_delta_taken_row_by_row_leaves_what_one_taken_whole_leaves() {
        let seed = std::cell::Cell::new(29_u64);
        let below = |n: usize| {
            seed.set(seed.get().wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407));
            usize::try_from((seed.get() >> 33) % (n as u64).max(1)).unwrap()
        };
        let int = |n: usize| Value::Int(i64::try_from(n).unwrap());
        let (mut taken, mut refused) = (0, 0);
        for round in 0..6000 {
            let size = 1 + below(if round % 7 == 0 { 200 } else { 40 });
            // Ids from fewer numbers than there are rows now and then, so some rows share one.
            let ids = if round % 5 == 0 { size / 2 + 1 } else { size * 4 };
            let held: Vec<Value> = (0..size)
                .map(|at| match below(12) {
                    0 => int(below(ids)),
                    1 => Value::text(format!("word {}", below(ids))),
                    2 => Value::Rec(Rec::sorted(vec![("qty".into(), int(at))])),
                    3 if round % 4 == 0 => {
                        let (subject, value) = (Value::Id([7; 16]), int(below(ids)));
                        let id =
                            Value::Personal(Arc::new(Personal { subject, value, until: None, readers: Vec::new() }));
                        Value::Rec(Rec::sorted(vec![("id".into(), id), ("qty".into(), int(at))]))
                    }
                    _ => row(i64::try_from(if round % 5 == 0 { below(ids) } else { at }).unwrap(), 1),
                })
                .collect();
            let key = |held: &[Value]| match below(10) {
                0 => int(below(ids * 2)),
                1 => Value::text(format!("word {}", below(ids))),
                _ => Key::of(&held[below(held.len())]).sent(),
            };
            let drop: Vec<Value> = (0..below(4)).map(|_| key(&held)).collect();
            let upsert: Vec<Value> = (0..below(4))
                .map(|n| match key(&held) {
                    Value::Int(id) if n % 3 != 2 => row(id, 2 + i64::from(round)),
                    other => other,
                })
                .collect();
            let place: Vec<Value> = (0..below(4)).map(|_| key(&held)).collect();
            let at: Vec<Value> = (0..place.len().saturating_sub(usize::from(round % 11 == 0)))
                .map(|_| match below(14) {
                    0 => Value::text("first"),
                    1 => Value::Int(-1),
                    _ => int(below(size + 2)),
                })
                .collect();
            let (held, drop, upsert): (List, List, List) = (held.into(), drop.into(), upsert.into());
            let keyed = |key: &Value| RowKey::of(key).is_some();
            if !drop.iter().chain(&place).all(keyed) || !upsert.iter().all(|row| keyed(Key::of(row).0)) {
                continue;
            }
            let (place, at): (List, List) = (place.into(), at.into());
            let places = (round % 3 != 0).then_some((&place, &at));
            let few = apply_few(&held, &drop, &upsert, places);
            assert_eq!(few, apply_whole(&held, &drop, &upsert, None, places), "round {round}: {held:?}");
            *(if few.is_some() { &mut taken } else { &mut refused }) += 1;
        }
        assert!(taken > 1000 && refused > 1000, "{taken} taken, {refused} refused");
    }
}
