//! What a case expects of JSON: the same value, where a text may hold placeholders (`pattern`), a named one the same
//! value in every text that names it. Objects have the same keys, in any order; lists the same items, in the same
//! order.

use crate::pattern::{self, Pattern, Place};
use serde_json::Value;
use std::collections::BTreeMap;

/// The first place where the JSON a command gave differs from what the case expects, said with its path, or `None`.
pub fn difference(expected: &Value, got: &Value) -> Option<String> {
    at(expected, got, "$", &mut BTreeMap::new())
}

/// The JSON a command gave, as a case compares it: each of its texts normalized as a text is (`pattern::normalize`),
/// after it is read, so the folder the case runs in is `{{dir}}` in it however JSON escapes it.
pub fn normalized(value: Value, place: &Place) -> Value {
    match value {
        Value::String(text) => Value::String(pattern::normalize(&text, place)),
        Value::Array(items) => Value::Array(items.into_iter().map(|item| normalized(item, place)).collect()),
        Value::Object(fields) => {
            Value::Object(fields.into_iter().map(|(key, item)| (key, normalized(item, place))).collect())
        }
        other => other,
    }
}

fn at(expected: &Value, got: &Value, path: &str, bound: &mut BTreeMap<String, String>) -> Option<String> {
    match (expected, got) {
        (Value::Object(want), Value::Object(have)) => {
            if let Some(key) = want.keys().find(|key| !have.contains_key(*key)) {
                return Some(format!("{path}: expected a key {key:?}, which is not there"));
            }
            if let Some(key) = have.keys().find(|key| !want.contains_key(*key)) {
                return Some(format!("{path}: a key {key:?} is there that the case does not expect"));
            }
            want.iter().find_map(|(key, value)| at(value, &have[key], &format!("{path}.{key}"), bound))
        }
        (Value::Array(want), Value::Array(have)) => {
            if want.len() != have.len() {
                return Some(format!("{path}: expected {} items, got {}", want.len(), have.len()));
            }
            want.iter()
                .zip(have)
                .enumerate()
                .find_map(|(index, (one, other))| at(one, other, &format!("{path}[{index}]"), bound))
        }
        (Value::String(want), Value::String(have)) if want.contains("{{") => match Pattern::new(want) {
            Ok(pattern) if pattern.matches_with(have, bound) => None,
            Ok(_) => Some(format!("{path}: expected {want:?}, got {have:?}")),
            Err(why) => Some(format!("{path}: {why}")),
        },
        _ if expected == got => None,
        _ => Some(format!("{path}: expected {expected}, got {got}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_same_value_in_any_order_of_keys() {
        assert_eq!(difference(&json!({"a": 1, "b": [true, null]}), &json!({"b": [true, null], "a": 1})), None);
    }

    #[test]
    fn a_difference_is_said_with_its_path() {
        let got = json!({"errors": [{"line": 4, "col": 9}]});
        assert_eq!(
            difference(&json!({"errors": [{"line": 4, "col": 10}]}), &got).unwrap(),
            "$.errors[0].col: expected 10, got 9"
        );
        assert!(difference(&json!({"errors": []}), &got).unwrap().contains("expected 0 items, got 1"));
        assert!(difference(&json!({}), &got).unwrap().contains("does not expect"));
    }

    #[test]
    fn a_named_placeholder_is_one_value_in_every_text() {
        let want = json!({"a": "{{id:x}}", "b": ["{{id:x}}"]});
        let one = "0123456789abcdef0123456789abcdef";
        assert_eq!(difference(&want, &json!({"a": one, "b": [one]})), None);
        assert!(difference(&want, &json!({"a": one, "b": ["ffffffffffffffffffffffffffffffff"]})).is_some());
    }

    #[test]
    fn the_folder_is_dir_in_a_text_of_json() {
        let place = Place { dirs: vec![r"C:\t\case".to_string()], inside: Vec::new() };
        let got: Value = serde_json::from_str(r#"{"file":"C:\\t\\case\\app.sky"}"#).unwrap();
        assert_eq!(difference(&json!({"file": "{{dir}}/app.sky"}), &normalized(got, &place)), None);
    }

    #[test]
    fn a_text_may_hold_placeholders() {
        assert_eq!(difference(&json!({"id": "{{id}}"}), &json!({"id": "0123456789abcdef0123456789abcdef"})), None);
        assert!(difference(&json!({"id": "{{id}}"}), &json!({"id": "nope"})).is_some());
    }
}
