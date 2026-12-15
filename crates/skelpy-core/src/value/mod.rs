//! The values of Skelpy (docs/spec/values.md): what a program computes, the state keeps, the log writes, and a
//! window and the server send each other, with their bytes (`codec`), their JSON (`json`), the changes a window is
//! sent of a list of rows (`delta`), and a person's values (`personal`).

pub mod codec;
pub mod delta;
pub mod json;
pub mod personal;

use std::fmt::Write as _;
use std::sync::Arc;

/// A value. Its kinds are those of the specification; `Int` and `Money` of a program are `Int` and `Money` here.
#[derive(Clone, Debug)]
pub enum Value {
    /// Nothing: a missing value, an `Option` that is empty.
    None,
    /// True or false.
    Bool(bool),
    /// A whole number of 64 bits.
    Int(i64),
    /// A text.
    Text(String),
    /// An `Id`: 16 bytes.
    Id([u8; 16]),
    /// An amount in the smallest unit of its currency, and the currency's code, in capitals.
    Money {
        /// The amount.
        amount: i64,
        /// The currency, `EUR`.
        currency: String,
    },
    /// Values in order. A list is shared by the values that hold it, as the state, a window's copy, and an event hold
    /// one list: a copy is a count, and a change makes a list of its own.
    List(Arc<[Value]>),
    /// Fields in order, with a type's name and its version or without, shared as a list is.
    Rec(Arc<Rec>),
    /// A tag of an enum, by its name, `Paid` or `orders.Paid`.
    Tag(String),
    /// An `Option` that holds a value.
    Some(Box<Value>),
    /// A person's value: whose it is, and the value itself.
    Personal(Personal),
    /// A person's value that `forget` cleared.
    Forgotten,
    /// Someone else's person's value, as a window that is not theirs receives it.
    Sealed,
    /// A person's value as the log keeps it on disk: sealed with its subject's key.
    Locked {
        /// Whose it is.
        subject: Box<Value>,
        /// The bytes it is sealed in.
        sealed: Vec<u8>,
        /// For a value kept for a time, the end of the day after which it is cleared, in milliseconds since 1970.
        until: Option<i64>,
    },
}

/// A record: its fields in order, and its type with its version when it says one.
#[derive(Clone, Debug, Default)]
pub struct Rec {
    /// The fields, each a name and a value.
    pub fields: Vec<(String, Value)>,
    /// The record's type and its version, `Order@2`, or none.
    pub ty: Option<(String, i64)>,
}

/// A person's value.
#[derive(Clone, Debug)]
pub struct Personal {
    /// Whose it is, an `Id`, or none when it was written before a subject was known.
    pub subject: Box<Value>,
    /// The value itself.
    pub value: Box<Value>,
    /// For a field the program keeps for a time, the end of the day after which it is cleared, in milliseconds since
    /// 1970.
    pub until: Option<i64>,
    /// The people besides the subject a view shows it to, by a relation of its row. A window is not sent them, and
    /// they are no part of its bytes or of its equality.
    pub readers: Vec<Value>,
}

impl Rec {
    /// A record without a type, its fields in the order of their names, as the log writes the records it makes.
    #[must_use]
    pub fn sorted(mut fields: Vec<(String, Value)>) -> Rec {
        fields.sort_by(|a, b| crate::text::order(&a.0, &b.0));
        Rec { fields, ty: None }
    }

    /// A field, by its name: the first of that name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.fields.iter().find(|(key, _)| key == name).map(|(_, value)| value)
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::None, Value::None) | (Value::Forgotten, Value::Forgotten) | (Value::Sealed, Value::Sealed) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Text(a), Value::Text(b)) | (Value::Tag(a), Value::Tag(b)) => a == b,
            (Value::Id(a), Value::Id(b)) => a == b,
            (Value::Money { amount: a, currency: x }, Value::Money { amount: b, currency: y }) => a == b && x == y,
            (Value::List(a), Value::List(b)) => a == b,
            (Value::Rec(a), Value::Rec(b)) => a.ty == b.ty && a.fields == b.fields,
            (Value::Some(a), Value::Some(b)) => a == b,
            (Value::Personal(a), Value::Personal(b)) => {
                a.subject == b.subject && a.value == b.value && a.until == b.until
            }
            (Value::Locked { subject, sealed, until }, Value::Locked { subject: other, sealed: bytes, until: day }) => {
                subject == other && sealed == bytes && until == day
            }
            _ => false,
        }
    }
}

/// The letters a short `Id` is written in: Crockford's base 32, without I, L, O, and U.
const SHORT: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

impl Value {
    /// A text.
    #[must_use]
    pub fn text(text: impl Into<String>) -> Value {
        Value::Text(text.into())
    }

    /// The items of a list, and none of anything else.
    #[must_use]
    pub fn items(&self) -> &[Value] {
        match self {
            Value::List(items) => items,
            _ => &[],
        }
    }

    /// A field of a record, or nothing: of a value that is not a record, so fields can be read in a chain.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&Value> {
        match self {
            Value::Rec(rec) => rec.get(name),
            _ => None,
        }
    }

    /// The value a person's value holds, and any other value as it is.
    #[must_use]
    pub fn reveal(&self) -> &Value {
        match self {
            Value::Personal(personal) => &personal.value,
            other => other,
        }
    }

    /// Whether a condition takes the value as true: `true`, and any value but `false`, `none`, and `forgotten`.
    #[must_use]
    pub fn is_truthy(&self) -> bool {
        !matches!(self, Value::Bool(false) | Value::None | Value::Forgotten)
    }

    /// The value with each value it holds in a list, a record, `some`, or a person's value given to `change`, in one
    /// walk; a value that holds none is itself.
    #[must_use]
    pub fn map_children(self, change: &mut impl FnMut(Value) -> Value) -> Value {
        match self {
            Value::List(items) => Value::List(items.iter().cloned().map(&mut *change).collect()),
            Value::Rec(rec) => {
                let rec = Arc::unwrap_or_clone(rec);
                Value::Rec(Arc::new(Rec {
                    fields: rec.fields.into_iter().map(|(key, child)| (key, change(child))).collect(),
                    ty: rec.ty,
                }))
            }
            Value::Some(inner) => Value::Some(Box::new(change(*inner))),
            Value::Personal(personal) => {
                Value::Personal(Personal { value: Box::new(change(*personal.value)), ..personal })
            }
            other => other,
        }
    }

    /// Whether the value, or a value it holds in a list, a record, `some`, or a person's value, is one `test` holds of.
    #[must_use]
    pub fn any(&self, test: &impl Fn(&Value) -> bool) -> bool {
        if test(self) {
            return true;
        }
        match self {
            Value::List(items) => items.iter().any(|child| child.any(test)),
            Value::Rec(rec) => rec.fields.iter().any(|(_, child)| child.any(test)),
            Value::Some(inner) => inner.any(test),
            Value::Personal(personal) => personal.value.any(test),
            _ => false,
        }
    }

    /// Whether the value holds a record with a field of that name.
    #[must_use]
    pub fn has_field(&self, name: &str) -> bool {
        self.any(&|item| matches!(item, Value::Rec(rec) if rec.fields.iter().any(|(key, _)| key == name)))
    }

    /// An `Id` as its 32 hex digits, small: the key it is kept under, and how `skelpy call` and a screen's address
    /// write it. Any other value as `show` says it.
    #[must_use]
    pub fn key(&self) -> String {
        match self {
            Value::Id(bytes) => hex(bytes),
            other => other.show(),
        }
    }

    /// What the value is, said as a program says a kind: `Int`, `Money[eur]`, `List`, `Order`, as a mistake about a
    /// value that came from outside says it.
    #[must_use]
    pub fn kind_name(&self) -> String {
        match self {
            Value::Int(_) => "Int".to_string(),
            Value::Text(_) => "Text".to_string(),
            Value::Bool(_) => "Bool".to_string(),
            Value::Id(_) => "Id".to_string(),
            Value::Money { currency, .. } => format!("Money[{}]", currency.to_lowercase()),
            Value::List(_) => "List".to_string(),
            Value::Rec(rec) => rec.ty.as_ref().map_or_else(|| "a record".to_string(), |(name, _)| name.clone()),
            Value::Tag(name) => name.clone(),
            Value::None => "none".to_string(),
            Value::Some(_) => "some".to_string(),
            Value::Personal(personal) => format!("personal {}", personal.value.kind_name()),
            Value::Forgotten => "forgotten".to_string(),
            Value::Sealed => "sealed".to_string(),
            Value::Locked { .. } => "locked".to_string(),
        }
    }

    /// Whether the value holds what only the server makes, a person's mark, `forgotten`, or `sealed`, which a value
    /// from outside never holds.
    #[must_use]
    pub fn made_by_server(&self) -> bool {
        self.any(&|item| matches!(item, Value::Personal(_) | Value::Forgotten | Value::Sealed))
    }

    /// The value as a program shows it in a text.
    #[must_use]
    pub fn show(&self) -> String {
        match self {
            Value::Int(n) => n.to_string(),
            Value::Text(text) => text.clone(),
            Value::Bool(b) => b.to_string(),
            Value::Money { amount, currency } => {
                let sign = if *amount < 0 { "-" } else { "" };
                let abs = amount.unsigned_abs();
                format!("{sign}{currency} {}.{:02}", abs / 100, abs % 100)
            }
            Value::Id(bytes) => hex(bytes),
            Value::None => "none".to_string(),
            Value::Some(inner) => format!("some({})", inner.show()),
            Value::Personal(personal) => personal.value.show(),
            Value::Forgotten => "forgotten".to_string(),
            Value::Sealed | Value::Locked { .. } => String::new(),
            // A tag of a module, `orders.Paid`, is shown as its own name.
            Value::Tag(name) => name.rsplit('.').next().unwrap_or(name).to_string(),
            Value::List(items) => format!("[{}]", items.iter().map(Value::show).collect::<Vec<_>>().join(", ")),
            Value::Rec(rec) => format!(
                "{{ {} }}",
                rec.fields.iter().map(|(key, value)| format!("{key}: {}", value.show())).collect::<Vec<_>>().join(", ")
            ),
        }
    }

    /// The `Id` that 32 hex digits write, in small letters or capitals, or none for a text that is not them.
    #[must_use]
    pub fn id_of_hex(text: &str) -> Option<Value> {
        if text.len() != 32 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let mut bytes = [0; 16];
        for (at, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).ok()?;
        }
        Some(Value::Id(bytes))
    }

    /// An `Id` as a person reads it: eight characters of its last forty bits, in two groups, `7KQH-3MZP`. It is to
    /// read, and does not name a row: two identities may share it. None of a value that is not an `Id`.
    #[must_use]
    pub fn short(&self) -> Option<String> {
        let Value::Id(bytes) = self else { return None };
        let bits = bytes[11..].iter().fold(0u64, |bits, byte| (bits << 8) | u64::from(*byte));
        let letters: String = (0..8).rev().map(|i| char::from(SHORT[((bits >> (i * 5)) & 31) as usize])).collect();
        Some(format!("{}-{}", &letters[..4], &letters[4..]))
    }

    /// The `n`th identity a seed hands out, the same in every build (docs/spec/seed.md): a world read back from its log
    /// goes on with the same ones as the world that wrote it.
    #[must_use]
    pub fn seeded_id(seed: u32, n: u32) -> Value {
        let mut state = (seed ^ 0x9E37_79B9).wrapping_mul(2_654_435_761) ^ n.wrapping_add(1).wrapping_mul(0x85EB_CA6B);
        if state == 0 {
            state = 1;
        }
        let mut bytes = [0; 16];
        for chunk in bytes.chunks_mut(4) {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            chunk.copy_from_slice(&state.to_be_bytes());
        }
        Value::Id(bytes)
    }
}

/// Bytes as hex digits, two small ones for each byte.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(fields: &[(&str, Value)]) -> Value {
        Value::Rec(Arc::new(Rec::sorted(
            fields.iter().map(|(key, value)| ((*key).to_string(), value.clone())).collect(),
        )))
    }

    #[test]
    fn a_value_is_shown_as_a_program_shows_it() {
        assert_eq!(Value::Money { amount: -1205, currency: "EUR".into() }.show(), "-EUR 12.05");
        assert_eq!(Value::Money { amount: i64::MIN, currency: "EUR".into() }.show(), "-EUR 92233720368547758.08");
        assert_eq!(Value::Tag("orders.Paid".into()).show(), "Paid");
        assert_eq!(rec(&[("b", Value::Int(2)), ("a", Value::text("x"))]).show(), "{ a: x, b: 2 }");
        assert_eq!(
            Value::Some(Box::new(Value::List(vec![Value::Bool(true), Value::None].into()))).show(),
            "some([true, none])"
        );
    }

    #[test]
    fn a_person_s_value_is_equal_whoever_reads_it() {
        let personal = |readers| {
            Value::Personal(Personal {
                subject: Box::new(Value::Id([1; 16])),
                value: Box::new(Value::text("x")),
                until: None,
                readers,
            })
        };
        assert_eq!(personal(vec![]), personal(vec![Value::Id([2; 16])]));
        assert_ne!(Value::Int(7), Value::text("7"));
    }

    #[test]
    fn an_id_is_written_in_hex_and_short() {
        let id = Value::id_of_hex("0123456789ABCDEF0123456789abcdef").unwrap();
        assert_eq!(id.key(), "0123456789abcdef0123456789abcdef");
        assert_eq!(Value::id_of_hex("0123"), None);
        assert_eq!(Value::Id([0xff; 16]).short().as_deref(), Some("ZZZZ-ZZZZ"));
        assert_eq!(Value::Id([0; 16]).short().as_deref(), Some("0000-0000"));
    }

    #[test]
    fn a_condition_takes_all_but_false_none_and_forgotten() {
        assert!(Value::Int(0).is_truthy());
        assert!(!Value::Bool(false).is_truthy());
        assert!(!Value::Forgotten.is_truthy());
        assert!(rec(&[("x", Value::List(vec![rec(&[("id", Value::Int(1))])].into()))]).has_field("id"));
    }
}
