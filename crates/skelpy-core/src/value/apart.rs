//! Where two values that are not equal come apart: the way to the first part of them that differs, `[3].name`, and what
//! each holds there, so that two long values are not compared by eye.

use super::Value;
use super::key::Key;
use super::tree::Tree;
use std::cmp::Ordering;
use std::fmt::Write;

// The most characters of a text said around the first that differs, before it and from it on.
const BEFORE: usize = 20;
const AFTER: usize = 60;

/// The first part of two values that differs, as a failed test says it: `at [3].name, "rook" is not "rock"`; none when they
/// are equal. `written` writes a part of them.
#[must_use]
pub fn apart(a: &Value, b: &Value, written: impl Fn(&Value) -> String) -> Option<String> {
    let (mut way, mut parts) = (String::new(), (a, b));
    loop {
        let (a, b) = (parts.0.reveal(), parts.1.reveal());
        if a == b {
            return None;
        }
        match step(a, b, &mut way) {
            Step::To(a, b) => parts = (a, b),
            Step::Only(what, of_first) => {
                let (has, not) = if of_first { ("first", "second") } else { ("second", "first") };
                return Some(format!("{}the {has} has {}, and the {not} has not", at(&way), written(what)));
            }
            Step::Here => {
                if let (Value::Text(a), Value::Text(b)) = (a, b)
                    && a.len().max(b.len()) > AFTER
                {
                    return Some(texts(a, b, &way));
                }
                return Some(format!("{}{} is not {}", at(&way), written(a), written(b)));
            }
        }
    }
}

// What two values that differ are gone on with.
enum Step<'v> {
    // A part of each, which differ.
    To(&'v Value, &'v Value),
    // What one of them holds and the other does not: an item, a key; whether it is the first that does.
    Only(&'v Value, bool),
    // Nothing they are both made of: they differ as they are.
    Here,
}

fn at(way: &str) -> String {
    if way.is_empty() { String::new() } else { format!("at {way}, ") }
}

// The first part of two values of one form that differs, its place put after the way to them.
fn step<'v>(a: &'v Value, b: &'v Value, way: &mut String) -> Step<'v> {
    // Items by their place, `form` of it; the first past the end of the shorter is of the longer alone.
    fn items<'v>(
        (a, b): (impl Iterator<Item = &'v Value>, impl Iterator<Item = &'v Value>),
        way: &mut String,
        form: impl Fn(usize) -> String,
    ) -> Step<'v> {
        let (mut a, mut b) = (a, b);
        for n in 0.. {
            match (a.next(), b.next()) {
                (Some(a), Some(b)) if a == b => {}
                (Some(a), Some(b)) => {
                    way.push_str(&form(n));
                    return Step::To(a, b);
                }
                (Some(only), None) => {
                    way.push_str(&form(n));
                    return Step::Only(only, true);
                }
                (None, Some(only)) => {
                    way.push_str(&form(n));
                    return Step::Only(only, false);
                }
                (None, None) => break,
            }
        }
        Step::Here
    }
    // Entries by their key, in the order of the keys: the first that is of one alone, or whose values differ.
    fn entries<'v, V: Clone>(
        (a, b): (&'v Tree<Key, V>, &'v Tree<Key, V>),
        way: &mut String,
        differ: impl Fn(&'v V, &'v V) -> Option<(&'v Value, &'v Value)>,
    ) -> Step<'v> {
        let (mut a, mut b) = (a.iter().peekable(), b.iter().peekable());
        loop {
            let of_first = match (a.peek(), b.peek()) {
                (Some((a, _)), Some((b, _))) => a.cmp(b),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => return Step::Here,
            };
            match of_first {
                Ordering::Less => return a.next().map_or(Step::Here, |(key, _)| Step::Only(key.value(), true)),
                Ordering::Greater => return b.next().map_or(Step::Here, |(key, _)| Step::Only(key.value(), false)),
                Ordering::Equal => {}
            }
            if let (Some((key, a)), Some((_, b))) = (a.next(), b.next())
                && let Some((a, b)) = differ(a, b)
            {
                let _ = write!(way, "[{}]", key.value().written(AFTER));
                return Step::To(a, b);
            }
        }
    }
    match (a, b) {
        (Value::Map(a), Value::Map(b)) => entries((a, b), way, |a, b| (a != b).then_some((a, b))),
        (Value::Set(a), Value::Set(b)) => entries((a, b), way, |(), ()| None),
        (Value::List(a), Value::List(b)) => items((a.iter(), b.iter()), way, |n| format!("[{n}]")),
        (Value::Tuple(a), Value::Tuple(b)) => items((a.iter(), b.iter()), way, |n| format!(".{n}")),
        (Value::Rec(a), Value::Rec(b)) if a.names() == b.names() => {
            items((a.values().iter(), b.values().iter()), way, |n| format!(".{}", a.names()[n]))
        }
        (Value::Held(a), Value::Held(b)) if a.tag() == b.tag() => {
            items((a.values().iter(), b.values().iter()), way, |n| format!(".{n}"))
        }
        (Value::Some(a), Value::Some(b)) | (Value::Ok(a), Value::Ok(b)) => {
            way.push('?');
            Step::To(a, b)
        }
        _ => Step::Here,
    }
}

// Two texts, by what is around the first character that differs.
fn texts(a: &str, b: &str, way: &str) -> String {
    let same = a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count();
    let from = same.saturating_sub(BEFORE);
    let around = |text: &str| {
        let part: String = text.chars().skip(from).take(BEFORE + AFTER).collect();
        let goes_on = text.chars().nth(from + BEFORE + AFTER).is_some();
        let mut out = Value::text(part).written(usize::MAX);
        if from > 0 {
            out.insert_str(1, "...");
        }
        if goes_on {
            out.insert_str(out.len() - 1, "...");
        }
        out
    };
    let mut out = at(way);
    let _ = write!(out, "from character {same}, {} is not {}", around(a), around(b));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::Rec;
    use crate::value::key::{map_of, set_of};
    use std::sync::Arc;

    #[test]
    fn two_values_come_apart_at_the_first_part_that_differs() {
        let text = |text: &str| Value::text(text);
        let list = |items: Vec<Value>| Value::List(items.into());
        let row = |name: &str, n: i64| {
            Value::Rec(Rec::new(vec![("n".into(), Value::Int(n)), ("name".into(), Value::text(name))], None))
        };
        let some = |value: Value| Value::Some(Arc::new(value));
        let map = |entries: Vec<(&str, i64)>| {
            let key = |text: &str| Key::of(Value::text(text)).expect("a key");
            Value::Map(map_of(entries.into_iter().map(|(name, n)| (key(name), Value::Int(n))).collect()))
        };
        let set = |items: Vec<i64>| {
            Value::Set(set_of(items.into_iter().map(|n| Key::of(Value::Int(n)).expect("a key")).collect()))
        };
        let long = |end: &str| text(&format!("{}{end}{}", "ab".repeat(50), "-".repeat(90)));
        for (a, b, says) in [
            (Value::Int(3), Value::Int(4), "3 is not 4"),
            (
                list(vec![row("rook", 1), some(row("rook", 2))]),
                list(vec![row("rook", 1), some(row("rock", 2))]),
                "at [1]?.name, \"rook\" is not \"rock\"",
            ),
            (
                list(vec![Value::Int(1)]),
                list(vec![Value::Int(1), text("b")]),
                "at [1], the second has \"b\", and the first has not",
            ),
            (map(vec![("a", 1), ("b", 2)]), map(vec![("a", 1), ("b", 3)]), "at [\"b\"], 2 is not 3"),
            (map(vec![("a", 1), ("b", 2)]), map(vec![("b", 2)]), "the first has \"a\", and the second has not"),
            (set(vec![1, 2]), set(vec![1, 2, 9]), "the second has 9, and the first has not"),
            (some(Value::Int(1)), Value::None, "some(1) is not none"),
            (
                long("X"),
                long("Y"),
                &format!(
                    "from character 100, \"...{0}X{1}...\" is not \"...{0}Y{1}...\"",
                    "ab".repeat(10),
                    "-".repeat(59)
                ),
            ),
        ] {
            assert_eq!(apart(&a, &b, |v| v.written(200)).as_deref(), Some(says));
            assert_eq!(apart(&a, &a, |v| v.written(200)), None);
        }
    }
}
