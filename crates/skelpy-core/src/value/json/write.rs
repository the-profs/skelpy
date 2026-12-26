//! What a value is in JSON: a whole number a double counts to a number, and one past it and a `Decimal` their digits in a
//! text, since who reads JSON as doubles would change them; a `Float` a number; an amount its digits and its currency; an
//! `Id` its 32 hex digits; a time, a day, a time of day, a time in a zone, and a zone the text that shows them, a length of
//! time as ISO 8601 writes one, and bytes their base64; a list, a tuple, and a set an array, a map an object, and a record
//! an object of its fields; a tag its name, and one that holds values an object of that name; `none` null, and `some` what
//! it holds. A value of the kind `Json` is the JSON it is. `read` reads each back.

use super::{Json, SAFE, is_json, parse_json, quote, write_js_number};
use crate::text::own_name;
use crate::value::number::Whole;
use crate::value::time::iso_duration;
use crate::value::{Value, base64};
use std::fmt::Write as _;

/// What is written of a value that is a person's, sealed, locked, or forgotten.
pub enum Private {
    /// A person's value as any other is written, and null of what cannot be read.
    Open,
    /// This, and nothing of it.
    Said(&'static str),
}

/// A value as JSON on one line; `held` says what a person's value, a sealed one, a locked one, or a forgotten one becomes.
/// None when it takes more bytes than `most`.
pub fn write_json(value: &Value, most: usize, held: &mut dyn FnMut(&Value) -> Private) -> Option<String> {
    let mut line = Line { out: String::new(), most, after: false };
    line.put(value, held);
    (!line.full()).then_some(line.out)
}

/// The same as what a tool looks into and prints: read back from the line, so there is one form of each value.
pub fn json_of(value: &Value, held: &mut dyn FnMut(&Value) -> Private) -> Json {
    write_json(value, usize::MAX, held).and_then(|line| parse_json(&line).ok()).unwrap_or(Json::Null)
}

type Held<'h> = &'h mut dyn FnMut(&Value) -> Private;

struct Line {
    out: String,
    most: usize,
    // Whether a value of the same list or object is before what comes next.
    after: bool,
}

impl Line {
    fn between(&mut self) {
        if std::mem::replace(&mut self.after, true) {
            self.out.push(',');
        }
    }

    // What is written as it is: digits, true, null.
    fn plain(&mut self, said: &str) {
        self.between();
        self.out.push_str(said);
    }

    fn text(&mut self, text: &str) {
        self.between();
        quote(text, &mut self.out);
    }

    // A list, or an object, whose items come until it is closed; each of an object after its name.
    fn open(&mut self, sign: char) {
        self.between();
        self.out.push(sign);
        self.after = false;
    }

    fn name(&mut self, name: &str) {
        self.text(name);
        self.out.push(':');
        self.after = false;
    }

    fn close(&mut self, sign: char) {
        self.out.push(sign);
        self.after = true;
    }

    // Whether it holds more than it may, so that what is left is not worked out.
    fn full(&self) -> bool {
        self.out.len() > self.most
    }

    fn whole(&mut self, n: i64) {
        if n.unsigned_abs() > SAFE.unsigned_abs() {
            return self.text(&n.to_string());
        }
        self.between();
        _ = write!(self.out, "{n}");
    }

    fn list<'v>(&mut self, items: impl Iterator<Item = &'v Value>, held: Held) {
        self.open('[');
        for item in items {
            if self.full() {
                break;
            }
            self.put(item, held);
        }
        self.close(']');
    }

    // A value under a name alone, which says what it is: `{"ok":3}`, `{"Circle":2}`.
    fn under(&mut self, name: &str, value: &Value, held: Held) {
        self.open('{');
        self.name(name);
        self.put(value, held);
        self.close('}');
    }

    fn put(&mut self, value: &Value, held: Held) {
        match value {
            Value::Int(n) => self.whole(*n),
            Value::Fixed(n) => match n.whole() {
                Whole { minus, size } if size <= u128::from(SAFE.unsigned_abs()) => {
                    let size = i64::try_from(size).unwrap_or(SAFE);
                    self.whole(if minus { -size } else { size });
                }
                _ => self.text(&n.show()),
            },
            Value::Decimal(n) => self.text(&n.show()),
            Value::Float(n) => {
                self.between();
                write_js_number(n.get(), &mut self.out);
            }
            Value::Text(text) => self.text(text),
            Value::Bool(b) => self.plain(if *b { "true" } else { "false" }),
            // The amount with its sign, `-12.50`, and the currency alone.
            Value::Money { amount, currency } => {
                self.open('{');
                self.name("amount");
                self.text(&currency.write(*amount));
                self.name("currency");
                self.text(currency.as_str());
                self.close('}');
            }
            Value::Id(_) | Value::Time(_) | Value::Date(_) | Value::TimeOfDay(_) | Value::Zoned(_) | Value::Zone(_) => {
                self.text(&value.show());
            }
            Value::Duration(ms) => self.text(&iso_duration(*ms)),
            Value::Bytes(bytes) => self.text(&base64(bytes)),
            Value::List(items) => self.list(items.iter(), held),
            Value::Tuple(items) => self.list(items.iter(), held),
            Value::Set(set) => self.list(set.iter().map(|(key, ())| key.value()), held),
            Value::Map(map) => {
                self.open('{');
                for (key, item) in map {
                    if self.full() {
                        break;
                    }
                    // A key is a text there: its own JSON, which is another for another key, `["a, b","c"]` for a tuple.
                    if let Value::Text(name) = key.value() {
                        self.name(name);
                    } else {
                        let line = write_json(key.value(), usize::MAX, held).unwrap_or_default();
                        // One that is written as a text, a day or a tag, is that text, in which nothing is escaped.
                        let text = line.strip_prefix('"').and_then(|line| line.strip_suffix('"'));
                        self.name(text.unwrap_or(&line));
                    }
                    self.put(item, held);
                }
                self.close('}');
            }
            Value::Rec(rec) => {
                self.open('{');
                for (name, item) in rec.iter() {
                    if self.full() {
                        break;
                    }
                    self.name(name);
                    self.put(item, held);
                }
                self.close('}');
            }
            Value::None | Value::Func(_) => self.plain("null"),
            Value::Some(inner) => self.put(inner, held),
            // Which of the two it is said by the name, as the program writes it: `{"ok":3}`, `{"err":"SoldOut"}`.
            Value::Ok(inner) => self.under("ok", inner, held),
            Value::Err(inner) => self.under("err", inner, held),
            Value::Personal(_) | Value::Sealed | Value::Locked(_) | Value::Forgotten => match (held(value), value) {
                (Private::Said(said), _) => self.text(said),
                (Private::Open, Value::Personal(personal)) => self.put(&personal.value, held),
                (Private::Open, _) => self.plain("null"),
            },
            Value::Tag(tag) if is_json(tag) => self.plain("null"),
            // A tag of a module, `orders.Paid`, by its own name.
            Value::Tag(tag) => self.text(own_name(tag)),
            Value::Held(tag) => match (is_json(tag.tag()), tag.values()) {
                // A number of a `Json` is one, whatever its digits are.
                (true, [Value::Decimal(n)]) => self.plain(&n.show()),
                (true, [one]) => self.put(one, held),
                (false, [one]) => self.under(own_name(tag.tag()), one, held),
                (_, many) => {
                    self.open('{');
                    self.name(own_name(tag.tag()));
                    self.list(many.iter(), held);
                    self.close('}');
                }
            },
        }
    }
}
