//! The order a flow sorts its rows in, by a field of its view, the same on every system and in every build: numbers
//! and times by their value, an amount by its currency and then its value, truth after untruth, an identity by its bytes, a tag
//! in the order its kind declares its tags, `none` before any value, and a text by its letters as a person reads
//! them, without regard to case or accents, `apple`, `Banana`, `cherry`, `Éclair`, and then, between two texts that
//! read the same, by their characters. What is none of these is put after them by its text.

use super::number::{Decimal, Fixed, Float};
use super::time::{Date, TimeOfDay, Zoned};
use super::{Text, Value};
use crate::text::own_name;
use crate::zones::Zone;
use std::cmp::Ordering;
use std::sync::Arc;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// The letters of a text as the order reads them: each character apart from its accents, in small letters.
#[must_use]
pub fn text_key(text: &str) -> String {
    // A text of ASCII has no accents to take away, and its small letters are its bytes' own.
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let bare: String = text.nfd().filter(|c| !is_combining_mark(*c)).collect();
    bare.to_lowercase()
}

/// Two texts in the order: by their letters, and then by their characters.
#[must_use]
pub fn compare_texts(a: &str, b: &str) -> Ordering {
    text_key(a).cmp(&text_key(b)).then_with(|| a.cmp(b))
}

// Where a kind of value goes among the others, when two of different kinds are compared.
fn rank(value: &Value) -> u8 {
    match value {
        Value::None => 0,
        Value::Bool(_) => 1,
        Value::Int(_) => 2,
        Value::Money { .. } => 3,
        Value::Text(_) => 4,
        Value::Fixed(_) => 8,
        Value::Decimal(_) => 9,
        Value::Float(_) => 10,
        Value::Time(_) => 11,
        Value::Duration(_) => 12,
        Value::Date(_) => 13,
        Value::Zoned(_) => 14,
        Value::Bytes(_) => 15,
        Value::TimeOfDay(_) => 16,
        Value::Zone(_) => 17,
        Value::Tag(_) => 5,
        Value::Id(_) => 6,
        _ => 7,
    }
}

/// Two values of a field in the order; `tags` are the tags of the field's kind, in the order it declares them, when it
/// is an enum. A value missing goes first.
#[must_use]
pub fn compare_for_sort(a: Option<&Value>, b: Option<&Value>, tags: &[String]) -> Ordering {
    let (a, b) = match (a.map(Value::reveal), b.map(Value::reveal)) {
        (None, None) => return Ordering::Equal,
        (None, Some(_)) => return Ordering::Less,
        (Some(_), None) => return Ordering::Greater,
        (Some(a), Some(b)) => (a, b),
    };
    match (a, b) {
        (Value::Some(a), Value::Some(b)) => return compare_for_sort(Some(a), Some(b), tags),
        (Value::Some(a), b) => return compare_for_sort(Some(a), Some(b), tags),
        (a, Value::Some(b)) => return compare_for_sort(Some(a), Some(b), tags),
        _ => {}
    }
    let (ra, rb) = (rank(a), rank(b));
    if ra != rb {
        return ra.cmp(&rb);
    }
    match (a, b) {
        (Value::Int(x), Value::Int(y))
        | (Value::Time(x), Value::Time(y))
        | (Value::Duration(x), Value::Duration(y)) => x.cmp(y),
        (Value::Date(x), Value::Date(y)) => x.cmp(y),
        (Value::TimeOfDay(x), Value::TimeOfDay(y)) => x.cmp(y),
        (Value::Zoned(x), Value::Zoned(y)) => x.cmp(y),
        (Value::Zone(x), Value::Zone(y)) => x.cmp(y),
        (Value::Bytes(x), Value::Bytes(y)) => x.cmp(y),
        (Value::Fixed(x), Value::Fixed(y)) => x.cmp(y),
        (Value::Decimal(x), Value::Decimal(y)) => x.cmp(y),
        (Value::Float(x), Value::Float(y)) => x.cmp(y),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (Value::Money { amount: x, currency: cx }, Value::Money { amount: y, currency: cy }) => {
            cx.as_str().cmp(cy.as_str()).then(x.cmp(y))
        }
        (Value::Text(x), Value::Text(y)) => compare_texts(x, y),
        (Value::Tag(x), Value::Tag(y)) => {
            let place = |tag: &str| tags.iter().position(|one| one == own_name(tag));
            match (place(x), place(y)) {
                (Some(at), Some(other)) if at != other => at.cmp(&other),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                _ => x.cmp(y),
            }
        }
        (Value::Id(x), Value::Id(y)) => x.cmp(y),
        _ => compare_texts(&a.show(), &b.show()),
    }
}

/// A value of a field as the order compares it, worked out once: a flow sorts many rows by comparing their keys, which
/// costs no text made for each comparison. Two keys compare as `compare_for_sort` compares the two values.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SortKey {
    /// No value: the field is missing.
    Missing,
    /// `none`.
    None,
    /// A truth.
    Bool(bool),
    /// A number.
    Int(i64),
    /// An amount: its currency, then its value.
    Money([u8; 3], i64),
    /// A text: its letters, then its characters.
    Text(String, Text),
    /// A tag: whether its kind declares it, where, and its name.
    Tag(bool, usize, Arc<str>),
    /// An identity, by its bytes.
    Id([u8; 16]),
    /// Anything else, by its text.
    Other(String, String),
    /// A whole number of a fixed size.
    Fixed(Fixed),
    /// A decimal.
    Decimal(Decimal),
    /// A `Float`.
    Float(Float),
    /// An instant.
    Time(i64),
    /// A length of time.
    Duration(i64),
    /// A day.
    Date(Date),
    /// An instant in a zone.
    Zoned(Zoned),
    /// Bytes.
    Bytes(Arc<[u8]>),
    /// A time of day.
    TimeOfDay(TimeOfDay),
    /// A zone.
    Zone(Zone),
}

/// The key of a value of a field, with the tags of the field's kind in the order it declares them.
#[must_use]
pub fn sort_key(value: Option<&Value>, tags: &[String]) -> SortKey {
    let Some(mut value) = value.map(Value::reveal) else { return SortKey::Missing };
    // An `Option` that holds a value sorts as the value.
    while let Value::Some(inner) = value {
        value = inner.reveal();
    }
    match value {
        Value::None => SortKey::None,
        Value::Bool(held) => SortKey::Bool(*held),
        Value::Int(n) => SortKey::Int(*n),
        Value::Fixed(n) => SortKey::Fixed(*n),
        Value::Decimal(n) => SortKey::Decimal(*n),
        Value::Float(n) => SortKey::Float(*n),
        Value::Time(at) => SortKey::Time(*at),
        Value::Duration(ms) => SortKey::Duration(*ms),
        Value::Date(day) => SortKey::Date(*day),
        Value::Zoned(at) => SortKey::Zoned(*at),
        Value::Bytes(bytes) => SortKey::Bytes(bytes.clone()),
        Value::TimeOfDay(time) => SortKey::TimeOfDay(*time),
        Value::Zone(zone) => SortKey::Zone(*zone),
        Value::Money { amount, currency } => {
            let mut code = [0u8; 3];
            code.copy_from_slice(&currency.as_str().as_bytes()[..3]);
            SortKey::Money(code, *amount)
        }
        Value::Text(text) => SortKey::Text(text_key(text), text.clone()),
        Value::Tag(tag) => match tags.iter().position(|one| one == own_name(tag)) {
            Some(at) => SortKey::Tag(false, at, tag.clone()),
            None => SortKey::Tag(true, 0, tag.clone()),
        },
        Value::Id(bytes) => SortKey::Id(*bytes),
        other => {
            let shown = other.show();
            SortKey::Other(text_key(&shown), shown)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_sorts_by_its_letters_and_then_by_its_characters() {
        let mut words = vec!["cherry", "Éclair", "banana", "Banana", "apple", "eclair", "Zebra", "zèbre", ""];
        words.sort_by(|a, b| compare_texts(a, b));
        assert_eq!(words, ["", "apple", "Banana", "banana", "cherry", "eclair", "Éclair", "Zebra", "zèbre"]);
        // By code point, not by the units of UTF-16.
        assert_eq!(compare_texts("😀", "～"), Ordering::Greater);
    }

    #[test]
    fn numbers_amounts_options_and_tags_sort_as_the_first_build_sorts_them() {
        let mut xs = vec![Value::Int(10), Value::Int(-2), Value::None, Value::Int(3)];
        xs.sort_by(|a, b| compare_for_sort(Some(a), Some(b), &[]));
        assert_eq!(xs, [Value::None, Value::Int(-2), Value::Int(3), Value::Int(10)]);
        let tags: Vec<String> = ["low", "medium", "high"].map(String::from).to_vec();
        let mut ts = vec![Value::Tag("high".into()), Value::Tag("low".into()), Value::Tag("m.medium".into())];
        ts.sort_by(|a, b| compare_for_sort(Some(a), Some(b), &tags));
        assert_eq!(ts, [Value::Tag("low".into()), Value::Tag("m.medium".into()), Value::Tag("high".into())]);
    }

    #[test]
    fn a_key_compares_as_its_values_do() {
        use super::super::Currency;
        let eur = Currency::of("EUR").unwrap();
        let usd = Currency::of("USD").unwrap();
        let tags: Vec<String> = ["low", "high"].map(String::from).to_vec();
        let values = vec![
            Value::None,
            Value::Bool(false),
            Value::Bool(true),
            Value::Int(-3),
            Value::Int(7),
            Value::Money { amount: 5, currency: eur },
            Value::Money { amount: -5, currency: usd },
            Value::text("apple"),
            Value::text("Apple"),
            Value::text("Éclair"),
            Value::text("eclair"),
            Value::text(""),
            Value::Tag("high".into()),
            Value::Tag("m.low".into()),
            Value::Tag("other".into()),
            Value::Tag("another".into()),
            Value::Id([1; 16]),
            Value::Id([0; 16]),
            Value::Some(Arc::new(Value::Int(4))),
            Value::Some(Arc::new(Value::None)),
            Value::List(vec![Value::Int(1)].into()),
            Value::Forgotten,
        ];
        let mut all: Vec<Option<&Value>> = values.iter().map(Some).collect();
        all.push(None);
        for a in &all {
            for b in &all {
                let by_key = sort_key(*a, &tags).cmp(&sort_key(*b, &tags));
                assert_eq!(by_key, compare_for_sort(*a, *b, &tags), "{a:?} and {b:?}");
            }
        }
    }
}
