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

/// The delta from the rows a window holds, `before`, to the rows it is to hold, `after`.
#[must_use]
pub fn row_delta(before: Option<&Value>, after: &Value) -> Value {
    let before = before.map_or(List::empty(), Value::items);
    let after = after.items();
    let previous: HashMap<String, &Value> = before.iter().map(|row| (row_key(row), row)).collect();
    // The rows of `after` by their keys, the last of a key the one kept, in the order of their first place.
    let mut keys: Vec<String> = Vec::new();
    let mut current: HashMap<String, &Value> = HashMap::new();
    for row in after {
        let key = row_key(row);
        if current.insert(key.clone(), row).is_none() {
            keys.push(key);
        }
    }
    let upsert: Vec<Value> = keys
        .iter()
        .filter(|key| previous.get(*key).is_none_or(|old| *old != current[*key]))
        .map(|key| current[key].clone())
        .collect();
    let mut seen = HashSet::new();
    let old_keys: Vec<String> = before.iter().map(row_key).filter(|key| seen.insert(key.clone())).collect();
    let drop: Vec<Value> =
        old_keys.iter().filter(|key| !current.contains_key(*key)).map(|key| Value::text(key.as_str())).collect();
    // The rows a window keeps stay where they were and a new one goes last; when the list holds them in another order,
    // as a row put among the others, the delta says the order too.
    let kept = old_keys.iter().filter(|key| current.contains_key(*key));
    let added = keys.iter().filter(|key| !previous.contains_key(*key));
    let moved = kept.chain(added).zip(&keys).any(|(one, other)| one != other);
    let mut fields: Vec<(Arc<str>, Value)> =
        vec![("drop".into(), Value::List(drop.into())), ("k".into(), Value::text("delta"))];
    if moved {
        fields.push(("order".into(), Value::List(keys.iter().map(|key| Value::text(key.as_str())).collect())));
    }
    fields.push(("upsert".into(), Value::List(upsert.into())));
    Value::Rec(Arc::new(Rec { fields, ty: None }))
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
