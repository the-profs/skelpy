//! What a window is sent of a list of rows that changed: the rows new or changed, the keys of those gone, and the
//! order when it is not the one the window would keep, `{drop, k: "delta", order?, upsert}`.

use super::list::List;
use super::{Rec, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// The key a row answers to: its `id` as it is shown, or the row itself shown when it has none.
#[must_use]
pub fn row_key(row: &Value) -> String {
    match row.field("id") {
        Some(id) if *id != Value::None => id.show(),
        _ => row.show(),
    }
}

/// Whether a value is a delta.
#[must_use]
pub fn is_delta(value: &Value) -> bool {
    matches!(value.field("k"), Some(Value::Text(k)) if &**k == "delta")
}

// What a row answers to in a delta, as `row_key` shows it: its `id`, or the row itself when it has none, compared and
// hashed as a value, so a delta makes no text of a key but those it sends.
#[derive(Clone, Copy)]
struct Key<'v>(&'v Value);

impl<'v> Key<'v> {
    fn of(row: &'v Value) -> Key<'v> {
        match row.field("id") {
            Some(id) if *id != Value::None => Key(id),
            _ => Key(row),
        }
    }

    fn shown(self) -> Value {
        Value::text(self.0.show())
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
        match super::list::RowKey::of(self.0.reveal()) {
            Some(key) => key.hash(state),
            None => self.0.show().hash(state),
        }
    }
}

/// The delta from the rows a window holds, `before`, to the rows it is to hold, `after`.
#[must_use]
pub fn row_delta(before: Option<&Value>, after: &Value) -> Value {
    let delta = |drop: Vec<Value>, order: Option<Vec<Value>>, upsert: Vec<Value>| {
        let mut fields: Vec<(Arc<str>, Value)> =
            vec![("drop".into(), Value::List(drop.into())), ("k".into(), Value::text("delta"))];
        if let Some(order) = order {
            fields.push(("order".into(), Value::List(order.into())));
        }
        fields.push(("upsert".into(), Value::List(upsert.into())));
        Value::Rec(Arc::new(Rec { fields, ty: None }))
    };
    // The same rows, as a window that nothing reached holds them: nothing to send.
    if let (Some(Value::List(held)), Value::List(asked)) = (before, after)
        && held.same(asked)
    {
        return delta(Vec::new(), None, Vec::new());
    }
    let before = before.map_or(List::empty(), Value::items);
    let after = after.items();
    let previous: HashMap<Key, &Value> = before.iter().map(|row| (Key::of(row), row)).collect();
    // The rows of `after` by their keys, the last of a key the one kept, in the order of their first place.
    let mut keys: Vec<Key> = Vec::new();
    let mut current: HashMap<Key, &Value> = HashMap::new();
    for row in after {
        let key = Key::of(row);
        if current.insert(key, row).is_none() {
            keys.push(key);
        }
    }
    let upsert: Vec<Value> = keys
        .iter()
        .filter(|key| previous.get(*key).is_none_or(|old| *old != current[*key]))
        .map(|key| current[key].clone())
        .collect();
    let mut seen = HashSet::new();
    let old_keys: Vec<Key> = before.iter().map(Key::of).filter(|key| seen.insert(*key)).collect();
    let drop: Vec<Value> = old_keys.iter().filter(|key| !current.contains_key(*key)).map(|key| key.shown()).collect();
    // The rows a window keeps stay where they were and a new one goes last; when the list holds them in another order,
    // as a row put among the others, the delta says the order too.
    let kept = old_keys.iter().filter(|key| current.contains_key(*key));
    let added = keys.iter().filter(|key| !previous.contains_key(*key));
    let moved = kept.chain(added).zip(&keys).any(|(one, other)| one != other);
    delta(drop, moved.then(|| keys.iter().map(|key| key.shown()).collect()), upsert)
}

/// The rows a window holds after a delta.
#[must_use]
pub fn apply_delta(current: Option<&Value>, delta: &Value) -> Value {
    let dropped: HashSet<&str> = delta
        .field("drop")
        .map_or(List::empty(), Value::items)
        .iter()
        .filter_map(|item| if let Value::Text(key) = item { Some(&**key) } else { None })
        .collect();
    let mut kept: Vec<Value> = current
        .map_or(List::empty(), Value::items)
        .iter()
        .filter(|row| !dropped.contains(row_key(row).as_str()))
        .cloned()
        .collect();
    for row in delta.field("upsert").map_or(List::empty(), Value::items) {
        let key = row_key(row);
        match kept.iter().position(|item| row_key(item) == key) {
            Some(at) => kept[at] = row.clone(),
            None => kept.push(row.clone()),
        }
    }
    if let Some(Value::List(order)) = delta.field("order") {
        let at: HashMap<&str, usize> = order
            .iter()
            .enumerate()
            .map(|(index, key)| (if let Value::Text(key) = key { &**key } else { "" }, index))
            .collect();
        // A row the order does not name goes last, and rows keep their order among themselves.
        kept.sort_by_key(|row| at.get(row_key(row).as_str()).copied().unwrap_or(usize::MAX));
    }
    Value::List(kept.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: i64, qty: i64) -> Value {
        Value::Rec(Arc::new(Rec::sorted(vec![("id".into(), Value::Int(id)), ("qty".into(), Value::Int(qty))])))
    }

    #[test]
    fn a_delta_takes_the_rows_held_to_the_rows_asked() {
        let before = Value::List(vec![row(1, 1), row(2, 2), row(3, 3)].into());
        let after = Value::List(vec![row(1, 1), row(3, 4), row(5, 5)].into());
        let delta = row_delta(Some(&before), &after);
        assert!(is_delta(&delta));
        assert_eq!(delta.field("drop").unwrap().items(), &[Value::text("2")]);
        assert_eq!(delta.field("upsert").unwrap().items(), &[row(3, 4), row(5, 5)]);
        assert_eq!(delta.field("order"), None);
        assert_eq!(apply_delta(Some(&before), &delta), after);
    }

    #[test]
    fn a_delta_says_the_order_when_it_is_another() {
        let before = Value::List(vec![row(1, 1), row(2, 2)].into());
        let after = Value::List(vec![row(3, 3), row(2, 2), row(1, 1)].into());
        let delta = row_delta(Some(&before), &after);
        assert_eq!(delta.field("order").unwrap().items(), &[Value::text("3"), Value::text("2"), Value::text("1")]);
        assert_eq!(apply_delta(Some(&before), &delta), after);
        assert_eq!(apply_delta(None, &row_delta(None, &after)), after);
    }
}
