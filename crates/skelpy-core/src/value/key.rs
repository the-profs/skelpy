//! What a map is read by and a set holds: a value equal or not to another whole, a number, a text, a truth, an
//! identity, a time, a length of time, a day, a time of day, a zone, an amount, bytes, or a tuple or a tag of these. Keys
//! are in one order, the
//! same on every machine, so a map and a set have one form whatever the order they were made in: by their kind, then a
//! number, a time, and a day by its value, an amount by its currency and then its value, a tag by its name and then by
//! what it holds, a text by its units (`text::order`), and bytes, a tuple, and what a tag holds by the first that
//! differs, the shorter first when none does.

use super::Value;
use super::tree::Tree;
use crate::text;
use std::cmp::Ordering;

/// A value a map or a set keeps in order.
#[derive(Clone, Debug)]
pub struct Key(Value);

// Where a kind of key goes among the others, which one map never mixes; none for a value that is no key.
fn rank(value: &Value) -> Option<u8> {
    Some(match value {
        Value::Bool(_) => 0,
        Value::Int(_) => 1,
        Value::Fixed(_) => 2,
        Value::Decimal(_) => 3,
        Value::Float(_) => 4,
        Value::Text(_) => 5,
        Value::Id(_) => 6,
        Value::Money { .. } => 7,
        Value::Tag(_) | Value::Held(_) => 8,
        Value::Time(_) => 9,
        Value::Duration(_) => 10,
        Value::Date(_) => 11,
        Value::TimeOfDay(_) => 12,
        Value::Zone(_) => 13,
        Value::Bytes(_) => 14,
        Value::Tuple(_) => 15,
        _ => return None,
    })
}

impl Key {
    /// The key a value is, when it is one.
    #[must_use]
    pub fn of(value: Value) -> Option<Key> {
        let value = if let Value::Personal(personal) = value { personal.value.clone() } else { value };
        Key::is(&value).then_some(Key(value))
    }

    /// What a map or a set has at the key a value is.
    #[must_use]
    pub fn find<'m, V: Clone>(held: &'m Tree<Key, V>, at: &Value) -> Option<&'m V> {
        held.find(|key| key.order(at))
    }

    // The order of the key and a value that is one.
    #[inline]
    fn order(&self, at: &Value) -> Ordering {
        // The keys of most maps, which a search compares many of.
        if let (Value::Int(x), Value::Int(y)) = (&self.0, at) {
            return x.cmp(y);
        }
        compare(&self.0, at)
    }

    /// Whether a value is one a key is, or holds.
    #[must_use]
    pub fn is(value: &Value) -> bool {
        match value {
            Value::Tuple(items) => items.iter().all(Key::is),
            Value::Held(held) => held.values().iter().all(Key::is),
            other => rank(other).is_some(),
        }
    }

    /// The value it is.
    #[must_use]
    pub fn value(&self) -> &Value {
        &self.0
    }
}

fn compare(a: &Value, b: &Value) -> Ordering {
    let each = |x: &[Value], y: &[Value]| {
        let differs = x.iter().zip(y).map(|(x, y)| compare(x, y)).find(|ordering| ordering.is_ne());
        differs.unwrap_or_else(|| x.len().cmp(&y.len()))
    };
    match (a, b) {
        (Value::Text(x), Value::Text(y)) => text::order(x, y),
        (Value::Tag(x), Value::Tag(y)) => text::order(x, y),
        (Value::Tag(_) | Value::Held(_), Value::Tag(_) | Value::Held(_)) => {
            let ((x, held), (y, other)) = (a.tag().expect("a tag"), b.tag().expect("a tag"));
            text::order(x, y).then_with(|| each(held, other))
        }
        (Value::Int(x), Value::Int(y))
        | (Value::Time(x), Value::Time(y))
        | (Value::Duration(x), Value::Duration(y)) => x.cmp(y),
        (Value::Id(x), Value::Id(y)) => x.cmp(y),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (Value::Date(x), Value::Date(y)) => x.cmp(y),
        (Value::TimeOfDay(x), Value::TimeOfDay(y)) => x.cmp(y),
        (Value::Zone(x), Value::Zone(y)) => x.cmp(y),
        (Value::Fixed(x), Value::Fixed(y)) if x.width() == y.width() => x.cmp(y),
        (Value::Fixed(x), Value::Fixed(y)) => x.width().code().cmp(&y.width().code()),
        (Value::Decimal(x), Value::Decimal(y)) => x.cmp(y),
        (Value::Float(x), Value::Float(y)) => x.cmp(y),
        (Value::Money { amount: x, currency: cx }, Value::Money { amount: y, currency: cy }) => {
            cx.cmp(cy).then(x.cmp(y))
        }
        (Value::Bytes(x), Value::Bytes(y)) => x.cmp(y),
        (Value::Tuple(x), Value::Tuple(y)) => each(x, y),
        _ => rank(a).cmp(&rank(b)),
    }
}

impl PartialEq for Key {
    fn eq(&self, other: &Key) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Key {}

impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Key) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Key {
    #[inline]
    fn cmp(&self, other: &Key) -> Ordering {
        self.order(&other.0)
    }
}

/// A map of the entries given, in any order; of two of one key, the last given.
#[must_use]
pub fn map_of(mut entries: Vec<(Key, Value)>) -> Tree<Key, Value> {
    // Entries given in their order, as those of a map read back are, are not sorted again.
    if !entries.is_sorted_by(|a, b| a.0 < b.0) {
        entries.reverse();
        // Of two of one key the one given last is now first, which the sort keeps first.
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        entries.dedup_by(|later, kept| later.0 == kept.0);
    }
    Tree::from_sorted(entries)
}

/// A set of the values given, in any order.
#[must_use]
pub fn set_of(mut items: Vec<Key>) -> Tree<Key, ()> {
    if !items.is_sorted_by(|a, b| a < b) {
        items.sort_unstable();
        items.dedup();
    }
    Tree::from_sorted(items.into_iter().map(|key| (key, ())))
}

#[cfg(test)]
mod tests {
    use super::{Key, map_of, set_of};
    use crate::value::Value;

    fn key(value: Value) -> Key {
        Key::of(value).expect("a key")
    }

    #[test]
    fn a_map_has_one_form_whatever_the_order_it_was_made_in() {
        let entries =
            |order: &[i64]| map_of(order.iter().map(|n| (key(Value::Int(*n % 100)), Value::Int(*n))).collect());
        let made = entries(&(0..100).collect::<Vec<_>>());
        let turned = entries(&(0..100).rev().collect::<Vec<_>>());
        assert_eq!(Value::Map(made), Value::Map(turned));
        // Of two of one key the last given is kept.
        assert_eq!(entries(&[7, 1, 107, 207, 3]).get(&key(Value::Int(7))), Some(&Value::Int(207)));
        let set = set_of(["b", "a", "b"].into_iter().map(|text| key(Value::text(text))).collect());
        assert_eq!(Value::Set(set).show(), "{a, b}");
    }

    #[test]
    fn a_key_is_a_value_equal_or_not_whole() {
        let pair = |a: Value, b: Value| Value::Tuple([a, b].into());
        assert!(Key::of(pair(Value::Int(1), Value::text("a"))).is_some());
        assert!(Key::of(pair(Value::Int(1), Value::None)).is_none());
        assert!(Key::of(Value::List(Vec::new().into())).is_none());
        assert!(key(pair(Value::Int(1), Value::text("b"))) < key(pair(Value::Int(2), Value::text("a"))));
        assert!(key(pair(Value::Int(1), Value::text("a"))) < key(pair(Value::Int(1), Value::text("b"))));
    }
}
