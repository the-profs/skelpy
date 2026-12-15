//! A value as JSON, as `skelpy person` exports it and a call sends it to a service over HTTP. A whole number that a
//! double does not hold exactly is its digits, an amount its amount and its currency, an `Id` its 32 hex digits, a tag
//! its name, and a value that may be missing `null` when it is. What a person's value becomes is the caller's to say:
//! `personal` is given each one, sealed or not.

use super::Value;
use std::fmt::Write as _;

/// JSON, with the fields of an object in the order they were given, as it is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Json {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A whole number a double holds exactly.
    Int(i64),
    /// A text.
    Text(String),
    /// Values in order.
    List(Vec<Json>),
    /// Fields in order.
    Object(Vec<(String, Json)>),
}

/// The largest whole number a double holds, and every one below it: 2⁵³ − 1.
const SAFE: i64 = (1 << 53) - 1;

/// A value as JSON; `personal` says what a person's value, a sealed one, or a locked one becomes.
pub fn json_of(value: &Value, personal: &mut impl FnMut(&Value) -> Json) -> Json {
    match value {
        Value::Int(n) if n.unsigned_abs() <= SAFE.unsigned_abs() => Json::Int(*n),
        Value::Int(n) => Json::Text(n.to_string()),
        Value::Text(text) => Json::Text(text.clone()),
        Value::Bool(b) => Json::Bool(*b),
        Value::Money { amount, currency } => {
            // The amount with its sign, `-12.50`, and the currency alone, as a service reads them back.
            let abs = amount.unsigned_abs();
            let sign = if *amount < 0 { "-" } else { "" };
            Json::Object(vec![
                ("amount".to_string(), Json::Text(format!("{sign}{}.{:02}", abs / 100, abs % 100))),
                ("currency".to_string(), Json::Text(currency.clone())),
            ])
        }
        Value::Id(_) => Json::Text(value.key()),
        Value::List(items) => Json::List(items.iter().map(|item| json_of(item, personal)).collect()),
        Value::Rec(rec) => {
            Json::Object(rec.fields.iter().map(|(key, item)| (key.clone(), json_of(item, personal))).collect())
        }
        Value::None => Json::Null,
        Value::Some(inner) => json_of(inner, personal),
        Value::Personal(_) | Value::Sealed | Value::Locked { .. } => personal(value),
        Value::Forgotten => Json::Text("forgotten".to_string()),
        Value::Tag(name) => Json::Text(name.clone()),
    }
}

impl Json {
    /// The JSON on one line, `{"a":1}`.
    #[must_use]
    pub fn line(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, None, 0);
        out
    }

    /// The JSON with each item on a line of its own, indented by two spaces for each level, `{\n  "a": 1\n}`.
    #[must_use]
    pub fn pretty(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, Some(2), 0);
        out
    }

    fn write(&self, out: &mut String, indent: Option<usize>, depth: usize) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Json::Int(n) => {
                let _ = write!(out, "{n}");
            }
            Json::Text(text) => quote(text, out),
            Json::List(items) => {
                Self::many(out, indent, depth, ('[', ']'), items.len(), |out, at, depth| {
                    items[at].write(out, indent, depth);
                });
            }
            Json::Object(fields) => {
                Self::many(out, indent, depth, ('{', '}'), fields.len(), |out, at, depth| {
                    quote(&fields[at].0, out);
                    out.push_str(if indent.is_some() { ": " } else { ":" });
                    fields[at].1.write(out, indent, depth);
                });
            }
        }
    }

    // Items between brackets, after a comma but the first, each on a line of its own when the JSON is indented; none
    // between two brackets with nothing between them.
    fn many(
        out: &mut String,
        indent: Option<usize>,
        depth: usize,
        (open, close): (char, char),
        count: usize,
        item: impl Fn(&mut String, usize, usize),
    ) {
        out.push(open);
        if count == 0 {
            out.push(close);
            return;
        }
        let line = |out: &mut String, depth: usize| {
            if let Some(width) = indent {
                out.push('\n');
                out.extend(std::iter::repeat_n(' ', width * depth));
            }
        };
        for at in 0..count {
            if at > 0 {
                out.push(',');
            }
            line(out, depth + 1);
            item(out, at, depth + 1);
        }
        line(out, depth);
        out.push(close);
    }
}

// A text in double quotes, escaped as JavaScript's `JSON.stringify` escapes it: `"`, `\`, and the control
// characters, those with a letter of their own by it.
fn quote(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ch if u32::from(ch) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(ch));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::{Personal, Rec};

    fn plain(value: &Value) -> String {
        json_of(value, &mut |_| Json::Text("a person's value".into())).line()
    }

    #[test]
    fn a_value_is_json_as_a_service_reads_it() {
        let shown = Value::Rec(Rec {
            fields: vec![
                ("title".into(), Value::text("Late \"one\"\n")),
                ("price".into(), Value::Money { amount: -1250, currency: "EUR".into() }),
                ("at".into(), Value::None),
                ("big".into(), Value::Int(1 << 53)),
                ("tag".into(), Value::Tag("orders.Paid".into())),
            ],
            ty: Some(("Shown".into(), 1)),
        });
        assert_eq!(
            plain(&shown),
            r#"{"title":"Late \"one\"\n","price":{"amount":"-12.50","currency":"EUR"},"at":null,"big":"9007199254740992","tag":"orders.Paid"}"#
        );
        assert_eq!(plain(&Value::Int(-((1 << 53) - 1))), "-9007199254740991");
        assert_eq!(plain(&Value::text("\u{1}é")), "\"\\u0001é\"");
    }

    #[test]
    fn a_person_s_value_is_what_the_caller_says() {
        let personal = Value::Personal(Personal {
            subject: Box::new(Value::Id([1; 16])),
            value: Box::new(Value::Int(3)),
            until: None,
            readers: vec![],
        });
        let list = Value::List(vec![personal, Value::Sealed, Value::Forgotten]);
        assert_eq!(plain(&list), r#"["a person's value","a person's value","forgotten"]"#);
    }

    #[test]
    fn indented_as_javascript_indents_it() {
        let json = Json::Object(vec![
            ("a".into(), Json::List(vec![Json::Int(1), Json::Object(vec![])])),
            ("b".into(), Json::List(vec![])),
        ]);
        assert_eq!(json.pretty(), "{\n  \"a\": [\n    1,\n    {}\n  ],\n  \"b\": []\n}");
    }
}
