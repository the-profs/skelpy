//! What a write changed of a map or of a set (docs/spec/log.md, "A write"): each key whose entry was made, changed, or
//! taken away, with what was there and what is, found through what the two values do not share, so a write of one entry
//! costs that entry in the log and not the table it is in.

use super::event::record;
use crate::value::Value;
use crate::value::key::Key;
use crate::value::list::List;
use crate::value::tree::Change;
use std::sync::Arc;

/// Whether a write is of entries.
#[must_use]
pub fn is_entry_patch(value: &Value) -> bool {
    matches!(value.field("k"), Some(Value::Text(kind)) if &**kind == "entries")
}

/// The entries a write changed, `{k: "entries", keys, before, after}`: the keys in their order, and in the same places
/// what each held before and holds after, `some` of it, `true` in a set, or none where it is not there. None when the
/// two are not both maps or both sets, and the write is then of the whole value.
#[must_use]
pub fn entry_patch(before: &Value, after: &Value) -> Option<Value> {
    match (before, after) {
        (Value::Map(was), Value::Map(now)) => {
            Some(patch(now.changes_from(was, usize::MAX, |a, b| a == b)?, |held| held))
        }
        (Value::Set(was), Value::Set(now)) => {
            Some(patch(now.changes_from(was, usize::MAX, |(), ()| true)?, |()| Value::Bool(true)))
        }
        _ => None,
    }
}

fn patch<V>(changes: Vec<Change<Key, V>>, value: impl Fn(V) -> Value) -> Value {
    let side = |held: Option<V>| held.map_or(Value::None, |held| Value::Some(Arc::new(value(held))));
    let (mut keys, mut before, mut after) = (Vec::new(), Vec::new(), Vec::new());
    for (key, was, now) in changes {
        keys.push(key.value().clone());
        before.push(side(was));
        after.push(side(now));
    }
    let list = |items: Vec<Value>| Value::List(items.into());
    record(vec![("k", Value::text("entries")), ("keys", list(keys)), ("before", list(before)), ("after", list(after))])
}

/// Each entry of a patch: its key, what it held before, and what it holds after.
pub fn entries(patch: &Value) -> impl Iterator<Item = (&Value, Option<&Value>, Option<&Value>)> {
    fn held(side: &Value) -> Option<&Value> {
        if let Value::Some(held) = side { Some(held) } else { None }
    }
    let list = |name: &str| patch.field(name).map(Value::items).into_iter().flat_map(List::iter);
    list("keys")
        .zip(list("before"))
        .zip(list("after"))
        .map(move |((key, before), after)| (key, held(before), held(after)))
}

/// A map or a set with the entries of a patch.
#[must_use]
pub fn apply_entries(current: &Value, patch: &Value) -> Value {
    let mut next = current.clone();
    for (key, _, after) in entries(patch) {
        let Some(key) = Key::of(key.clone()) else { continue };
        match (&mut next, after) {
            (Value::Map(map), Some(value)) => map.put(key, value.clone()),
            (Value::Map(map), None) => *map = map.remove(&key),
            (Value::Set(set), Some(_)) => set.put(key, ()),
            (Value::Set(set), None) => *set = set.remove(&key),
            _ => {}
        }
    }
    next
}

#[cfg(test)]
mod tests {
    use super::{apply_entries, entries, entry_patch, is_entry_patch};
    use crate::value::key::{Key, map_of, set_of};
    use crate::value::{Value, codec};

    fn key(n: i64) -> Key {
        Key::of(Value::Int(n)).expect("a key")
    }

    #[test]
    fn a_write_of_one_entry_is_that_entry_and_gives_the_map_again() {
        let was = map_of((0..10_000).map(|n| (key(n), Value::Int(n))).collect());
        let mut now = was.clone();
        now.put(key(7), Value::Int(8));
        now.put(key(20_000), Value::None);
        let now = Value::Map(now.remove(&key(9)));
        let patch = entry_patch(&Value::Map(was.clone()), &now).expect("two maps");
        assert!(is_entry_patch(&patch) && codec::size(&patch).expect("bytes") < 300, "{}", patch.show());
        assert_eq!(entries(&patch).count(), 3);
        assert_eq!(apply_entries(&Value::Map(was.clone()), &patch), now);
        // The same map changes nothing, and an entry that holds nothing is not one that is not there.
        let none = entry_patch(&now, &now).expect("two maps");
        assert_eq!(entries(&none).count(), 0);
        assert_eq!(entry_patch(&Value::Map(was), &Value::Int(1)), None);
    }

    #[test]
    fn a_write_of_a_set_is_what_came_and_what_went() {
        let was = Value::Set(set_of((0..100).map(key).collect()));
        let now = Value::Set(set_of((1..101).map(key).collect()));
        let patch = entry_patch(&was, &now).expect("two sets");
        assert_eq!(entries(&patch).count(), 2);
        assert_eq!(apply_entries(&was, &patch), now);
    }
}
