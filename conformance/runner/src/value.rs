//! The bytes of a value, read as `docs/spec/values.md` says, and shown as its text, so a case says in words what a
//! frame holds. This reader is the suite's own, written from the specification and not from a build of Skelpy, so it
//! measures every build the same way; `conformance/spec/values.json` holds the examples it and the builds agree on.

use std::fmt::Write;

/// Why bytes are not a value.
#[derive(Debug, PartialEq, Eq)]
pub struct NotAValue(pub String);

/// A value, as its bytes say it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// `none`.
    None,
    /// `true` or `false`.
    Bool(bool),
    /// A whole number.
    Int(i64),
    /// A whole number of a fixed size: how many bytes it has, whether it has a sign, and its digits.
    Fixed(usize, bool, String),
    /// An exact decimal: its units, and how many of their digits are after the point.
    Decimal(i128, u8),
    /// The bits of a finite number of 64 bits.
    Float(u64),
    /// A text.
    Text(String),
    /// An `Id`.
    Id([u8; 16]),
    /// An amount in the minor unit of its currency.
    Money(i64, String),
    /// A list.
    List(Vec<Value>),
    /// A record, with its type and version when it has one, and its fields in the order of the bytes.
    Rec(Option<(String, i64)>, Vec<(String, Value)>),
    /// A tag.
    Tag(String),
    /// `some` of a value.
    Some(Box<Value>),
    /// A person's value, whose it is, the value, and the end of the day it is kept until, when it is kept for a time.
    Personal(Box<Value>, Box<Value>, Option<i64>),
    /// A person's value that `forget` cleared.
    Forgotten,
    /// A person's value sent to a window that is not theirs.
    Sealed,
    /// A person's value sealed with their key: whose it is, its sealed bytes, and the end of its day.
    Locked(Box<Value>, Vec<u8>, Option<i64>),
}

impl Value {
    /// A field of a record, by its name: the first of that name.
    pub fn field(&self, name: &str) -> Option<&Value> {
        match self {
            Value::Rec(_, fields) => fields.iter().find(|(key, _)| key == name).map(|(_, value)| value),
            _ => None,
        }
    }

    /// Whether the value is a number of a kind besides `int`, or holds one.
    pub fn has_numbers(&self) -> bool {
        match self {
            Value::Fixed(..) | Value::Decimal(..) | Value::Float(_) => true,
            Value::List(items) => items.iter().any(Value::has_numbers),
            Value::Rec(_, fields) => fields.iter().any(|(_, value)| value.has_numbers()),
            Value::Some(inner) | Value::Personal(_, inner, _) => inner.has_numbers(),
            _ => false,
        }
    }

    /// The text of a value, as a case writes it.
    pub fn text(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        match self {
            Value::None => out.push_str("none"),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Value::Int(n) => {
                let _ = write!(out, "{n}");
            }
            Value::Fixed(bytes, sign, digits) => {
                let _ = write!(out, "{}{}({digits})", if *sign { 'i' } else { 'u' }, bytes * 8);
            }
            Value::Decimal(units, scale) => {
                let digits = format!("{:0>width$}", units.unsigned_abs(), width = usize::from(*scale) + 1);
                let (whole, part) = digits.split_at(digits.len() - usize::from(*scale));
                let (sign, point) = (if *units < 0 { "-" } else { "" }, if part.is_empty() { "" } else { "." });
                let _ = write!(out, "decimal({sign}{whole}{point}{part})");
            }
            Value::Float(bits) => {
                let _ = write!(out, "float({})", shortest(f64::from_bits(*bits)));
            }
            Value::Text(text) => out.push_str(&quoted(text)),
            Value::Id(bytes) => {
                out.push('#');
                for byte in bytes {
                    let _ = write!(out, "{byte:02x}");
                }
            }
            Value::Money(amount, currency) => {
                let _ = write!(out, "money({amount}, {})", quoted(currency));
            }
            Value::List(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    item.write(out);
                }
                out.push(']');
            }
            Value::Rec(ty, fields) => {
                if let Some((name, version)) = ty {
                    let _ = write!(out, "{name}@{version}");
                }
                out.push('{');
                for (i, (name, value)) in fields.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    let _ = write!(out, "{name}: ");
                    value.write(out);
                }
                out.push('}');
            }
            Value::Tag(name) => {
                let _ = write!(out, ".{name}");
            }
            Value::Some(value) => {
                out.push_str("some(");
                value.write(out);
                out.push(')');
            }
            Value::Personal(owner, value, until) => {
                out.push_str("personal(");
                owner.write(out);
                out.push_str(", ");
                value.write(out);
                if let Some(day) = until {
                    let _ = write!(out, ", until {day}");
                }
                out.push(')');
            }
            Value::Forgotten => out.push_str("forgotten"),
            Value::Sealed => out.push_str("sealed"),
            Value::Locked(owner, bytes, until) => {
                out.push_str("locked(");
                owner.write(out);
                let _ = write!(out, ", {} bytes", bytes.len());
                if let Some(day) = until {
                    let _ = write!(out, ", until {day}");
                }
                out.push(')');
            }
        }
    }
}

// A finite number as JavaScript writes one: its shortest digits, with an exponent from 10 to the 21st and below 10 to
// the minus 6th.
fn shortest(n: f64) -> String {
    let size = n.abs();
    if size != 0.0 && !(1e-6..1e21).contains(&size) {
        let text = format!("{n:e}");
        return if size < 1.0 { text } else { text.replace('e', "e+") };
    }
    n.to_string()
}

/// The one value the bytes hold; what is left after it is refused.
pub fn decode(bytes: &[u8]) -> Result<Value, NotAValue> {
    let mut reader = Reader { bytes, at: 0 };
    let value = reader.value()?;
    if reader.at != bytes.len() {
        return Err(NotAValue(format!("{} bytes after the value", bytes.len() - reader.at)));
    }
    Ok(value)
}

/// The text of the one value the bytes hold; what is left after it is refused.
pub fn text_of(bytes: &[u8]) -> Result<String, NotAValue> {
    decode(bytes).map(|value| value.text())
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], NotAValue> {
        if n > self.bytes.len() - self.at {
            return Err(NotAValue(format!(
                "{n} bytes asked at {}, and {} are left",
                self.at,
                self.bytes.len() - self.at
            )));
        }
        let piece = &self.bytes[self.at..self.at + n];
        self.at += n;
        Ok(piece)
    }

    fn u8(&mut self) -> Result<u8, NotAValue> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<usize, NotAValue> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    }

    fn i64(&mut self) -> Result<i64, NotAValue> {
        let b = self.take(8)?;
        Ok(i64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    }

    fn text(&mut self) -> Result<String, NotAValue> {
        let n = self.u32()?;
        let bytes = self.take(n)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| NotAValue("a text that is not UTF-8".to_string()))
    }

    // A count of items, which cannot be more than the bytes left, as each takes one at least.
    fn count(&mut self) -> Result<usize, NotAValue> {
        let n = self.u32()?;
        if n > self.bytes.len() - self.at {
            return Err(NotAValue(format!("{n} items, and {} bytes are left", self.bytes.len() - self.at)));
        }
        Ok(n)
    }

    fn value(&mut self) -> Result<Value, NotAValue> {
        let kind = self.u8()?;
        Ok(match kind {
            0 => Value::None,
            1 => Value::Bool(self.u8()? == 1),
            2 => Value::Int(self.i64()?),
            3 => Value::Text(self.text()?),
            4 => {
                let mut id = [0; 16];
                id.copy_from_slice(self.take(16)?);
                Value::Id(id)
            }
            5 => {
                let amount = self.i64()?;
                let currency = self.text()?;
                if currency.len() != 3 || !currency.bytes().all(|byte| byte.is_ascii_uppercase()) {
                    return Err(NotAValue(format!("a currency that is not three capital letters, {currency}")));
                }
                Value::Money(amount, currency)
            }
            6 => {
                let n = self.count()?;
                Value::List((0..n).map(|_| self.value()).collect::<Result<_, _>>()?)
            }
            7 => Value::Rec(None, self.fields()?),
            8 => Value::Tag(self.text()?),
            9 => Value::Some(Box::new(self.value()?)),
            10 | 15 => {
                let until = if kind == 15 { Some(self.i64()?) } else { None };
                let owner = self.value()?;
                Value::Personal(Box::new(owner), Box::new(self.value()?), until)
            }
            11 => Value::Forgotten,
            12 => {
                let name = self.text()?;
                let version = self.i64()?;
                Value::Rec(Some((name, version)), self.fields()?)
            }
            13 => Value::Sealed,
            17 => {
                let code = self.u8()?;
                let (n, sign) = (usize::from(code & 0x7f), code & 0x80 == 0);
                if !matches!(n, 1 | 2 | 4 | 8 | 16) || (n == 8 && sign) {
                    return Err(NotAValue(format!("no width is the byte {code}")));
                }
                let bytes = self.take(n)?;
                // The bytes above those it has are its sign.
                let fill = if sign && bytes[n - 1] & 0x80 != 0 { 0xff } else { 0 };
                let mut wide = [fill; 16];
                wide[..n].copy_from_slice(bytes);
                let digits =
                    if sign { i128::from_le_bytes(wide).to_string() } else { u128::from_le_bytes(wide).to_string() };
                Value::Fixed(n, sign, digits)
            }
            18 => {
                let scale = self.u8()?;
                let mut units = [0; 16];
                units.copy_from_slice(self.take(16)?);
                let units = i128::from_le_bytes(units);
                let digits = units.unsigned_abs().to_string();
                if digits.len() > 38 || scale > 38 || (scale > 0 && digits.ends_with('0')) {
                    return Err(NotAValue(format!("{units} with {scale} digits after its point is not a form of one")));
                }
                Value::Decimal(units, scale)
            }
            19 => {
                let mut bits = [0; 8];
                bits.copy_from_slice(self.take(8)?);
                let bits = u64::from_le_bytes(bits);
                if !f64::from_bits(bits).is_finite() || bits == 1 << 63 {
                    return Err(NotAValue("a float that is not finite, or a zero with a sign".into()));
                }
                Value::Float(bits)
            }
            14 | 16 => {
                let until = if kind == 16 { Some(self.i64()?) } else { None };
                let owner = self.value()?;
                let n = self.u32()?;
                Value::Locked(Box::new(owner), self.take(n)?.to_vec(), until)
            }
            other => return Err(NotAValue(format!("no kind is the byte {other}"))),
        })
    }

    fn fields(&mut self) -> Result<Vec<(String, Value)>, NotAValue> {
        let n = self.count()?;
        (0..n).map(|_| Ok((self.text()?, self.value()?))).collect()
    }
}

/// The bytes of the value a text writes. A `locked` value is not written by its text, which does not hold its bytes.
pub fn bytes_of(text: &str) -> Result<Vec<u8>, NotAValue> {
    let mut writer = Writer { text, at: 0, out: Vec::new() };
    writer.value()?;
    writer.space();
    if writer.at != text.len() {
        return Err(NotAValue(format!("more after the value at {} of {text}", writer.at)));
    }
    Ok(writer.out)
}

struct Writer<'a> {
    text: &'a str,
    at: usize,
    out: Vec<u8>,
}

impl Writer<'_> {
    fn rest(&self) -> &str {
        &self.text[self.at..]
    }

    fn space(&mut self) {
        self.at += self.rest().len() - self.rest().trim_start().len();
    }

    fn mistake(&self, what: &str) -> NotAValue {
        NotAValue(format!("expected {what} at {} of {}", self.at, self.text))
    }

    fn eat(&mut self, word: &str) -> Result<(), NotAValue> {
        self.space();
        if !self.rest().starts_with(word) {
            return Err(self.mistake(word));
        }
        self.at += word.len();
        Ok(())
    }

    fn peek(&mut self) -> Option<char> {
        self.space();
        self.rest().chars().next()
    }

    fn name(&mut self) -> Result<String, NotAValue> {
        self.space();
        let len = self.rest().find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(self.rest().len());
        if len == 0 || self.rest().starts_with(|c: char| c.is_ascii_digit()) {
            return Err(self.mistake("a name"));
        }
        let name = self.rest()[..len].to_string();
        self.at += len;
        Ok(name)
    }

    fn integer(&mut self) -> Result<i64, NotAValue> {
        self.space();
        let len = self
            .rest()
            .char_indices()
            .find(|&(i, c)| !(c.is_ascii_digit() || (i == 0 && c == '-')))
            .map_or(self.rest().len(), |(i, _)| i);
        let number = self.rest()[..len].parse().map_err(|_| self.mistake("a whole number of 64 bits"))?;
        self.at += len;
        Ok(number)
    }

    fn quoted(&mut self) -> Result<String, NotAValue> {
        self.space();
        let mut end = None;
        let mut escaped = false;
        for (i, c) in self.rest().char_indices().skip(1) {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                end = Some(i);
                break;
            }
        }
        let end = end.filter(|_| self.rest().starts_with('"')).ok_or_else(|| self.mistake("a text in quotes"))?;
        let text: String = serde_json::from_str(&self.rest()[..=end]).map_err(|_| self.mistake("a text in quotes"))?;
        self.at += end + 1;
        Ok(text)
    }

    fn put_text(&mut self, text: &str) {
        self.out.extend_from_slice(&u32::try_from(text.len()).unwrap_or(u32::MAX).to_le_bytes());
        self.out.extend_from_slice(text.as_bytes());
    }

    fn put_count(&mut self, at: usize, n: usize) {
        self.out[at..at + 4].copy_from_slice(&u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes());
    }

    // Items in brackets, `[a, b]` or `{a: 1}`, each written by `item`, their count before them.
    fn items(&mut self, close: char, item: fn(&mut Self) -> Result<(), NotAValue>) -> Result<(), NotAValue> {
        let count_at = self.out.len();
        self.out.extend_from_slice(&[0; 4]);
        let mut n = 0;
        if self.peek() == Some(close) {
            self.at += 1;
        } else {
            loop {
                item(self)?;
                n += 1;
                if self.peek() == Some(',') {
                    self.at += 1;
                    continue;
                }
                self.eat(&close.to_string())?;
                break;
            }
        }
        self.put_count(count_at, n);
        Ok(())
    }

    fn field(&mut self) -> Result<(), NotAValue> {
        let name = self.name()?;
        self.put_text(&name);
        self.eat(":")?;
        self.value()
    }

    fn value(&mut self) -> Result<(), NotAValue> {
        match self.peek().ok_or_else(|| self.mistake("a value"))? {
            '"' => {
                let text = self.quoted()?;
                self.out.push(3);
                self.put_text(&text);
            }
            '#' => {
                self.at += 1;
                let hex = self
                    .rest()
                    .get(..32)
                    .filter(|hex| hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
                    .ok_or_else(|| self.mistake("32 hex digits"))?
                    .to_string();
                self.out.push(4);
                for i in (0..32).step_by(2) {
                    self.out.push(u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| self.mistake("32 hex digits"))?);
                }
                self.at += 32;
            }
            '-' | '0'..='9' => {
                let n = self.integer()?;
                self.out.push(2);
                self.out.extend_from_slice(&n.to_le_bytes());
            }
            '[' => {
                self.at += 1;
                self.out.push(6);
                self.items(']', Self::value)?;
            }
            '{' => {
                self.at += 1;
                self.out.push(7);
                self.items('}', Self::field)?;
            }
            '.' => {
                self.at += 1;
                let name = self.name()?;
                self.out.push(8);
                self.put_text(&name);
            }
            _ => self.word()?,
        }
        Ok(())
    }

    // What is between the parenthesis after a word and the one that closes it.
    fn inside(&mut self) -> Result<String, NotAValue> {
        self.eat("(")?;
        let end = self.rest().find(')').ok_or_else(|| self.mistake("a )"))?;
        let inside = self.rest()[..end].to_string();
        self.at += end + 1;
        Ok(inside)
    }

    fn word(&mut self) -> Result<(), NotAValue> {
        let word = self.name()?;
        match word.as_str() {
            "none" => self.out.push(0),
            "decimal" => {
                let digits = self.inside()?;
                let (whole, part) = digits.split_once('.').unwrap_or((&digits, ""));
                let units: i128 = format!("{whole}{part}").parse().map_err(|_| self.mistake("a decimal"))?;
                self.out.extend_from_slice(&[18, u8::try_from(part.len()).map_err(|_| self.mistake("a decimal"))?]);
                self.out.extend_from_slice(&units.to_le_bytes());
            }
            "float" => {
                let n: f64 = self.inside()?.parse().map_err(|_| self.mistake("a float"))?;
                self.out.push(19);
                self.out.extend_from_slice(&n.to_le_bytes());
            }
            "i8" | "i16" | "i32" | "i128" | "u8" | "u16" | "u32" | "u64" | "u128" => {
                let digits = self.inside()?;
                let bytes = word[1..].parse::<u8>().unwrap_or(8) / 8;
                let signed = word.starts_with('i');
                let wide = if signed {
                    digits.parse::<i128>().map(i128::to_le_bytes)
                } else {
                    digits.parse::<u128>().map(u128::to_le_bytes)
                };
                let wide = wide.map_err(|_| self.mistake("a whole number"))?;
                self.out.extend_from_slice(&[17, if signed { bytes } else { bytes | 0x80 }]);
                self.out.extend_from_slice(&wide[..usize::from(bytes)]);
            }
            "true" | "false" => self.out.extend_from_slice(&[1, u8::from(word == "true")]),
            "forgotten" => self.out.push(11),
            "sealed" => self.out.push(13),
            "some" => {
                self.eat("(")?;
                self.out.push(9);
                self.value()?;
                self.eat(")")?;
            }
            "money" => {
                self.eat("(")?;
                let amount = self.integer()?;
                self.eat(",")?;
                let currency = self.quoted()?;
                self.eat(")")?;
                self.out.push(5);
                self.out.extend_from_slice(&amount.to_le_bytes());
                self.put_text(&currency);
            }
            "personal" => {
                self.eat("(")?;
                let kind_at = self.out.len();
                self.out.push(10);
                let mut whose = Writer { text: self.text, at: self.at, out: Vec::new() };
                whose.value()?;
                whose.eat(",")?;
                whose.value()?;
                self.at = whose.at;
                if self.peek() == Some(',') {
                    self.at += 1;
                    self.eat("until")?;
                    let day = self.integer()?;
                    self.out[kind_at] = 15;
                    self.out.extend_from_slice(&day.to_le_bytes());
                }
                self.out.extend_from_slice(&whose.out);
                self.eat(")")?;
            }
            _ => {
                // A record with a type, `Order@2{...}`.
                self.eat("@")?;
                let version = self.integer()?;
                self.eat("{")?;
                self.out.push(12);
                self.put_text(&word);
                self.out.extend_from_slice(&version.to_le_bytes());
                self.items('}', Self::field)?;
            }
        }
        Ok(())
    }
}

// A text in double quotes, escaped as JSON escapes it.
fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Spec {
        values: Vec<Example>,
        refused: Vec<Refused>,
    }
    #[derive(Deserialize)]
    struct Example {
        text: String,
        hex: String,
    }
    #[derive(Deserialize)]
    struct Refused {
        why: String,
        hex: String,
    }

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex")).collect()
    }

    fn spec() -> Spec {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../spec/values.json");
        serde_json::from_str(&std::fs::read_to_string(path).expect("the examples are there")).expect("they are JSON")
    }

    #[test]
    fn every_example_reads_as_its_text() {
        let spec = spec();
        assert!(spec.values.len() > 20);
        for example in &spec.values {
            assert_eq!(text_of(&bytes(&example.hex)).as_deref(), Ok(example.text.as_str()), "{}", example.hex);
        }
    }

    #[test]
    fn bytes_that_are_not_a_value_are_refused() {
        for example in spec().refused {
            assert!(text_of(&bytes(&example.hex)).is_err(), "{}", example.why);
        }
    }

    #[test]
    fn every_text_but_a_locked_one_writes_its_bytes() {
        for example in spec().values.iter().filter(|example| !example.text.starts_with("locked")) {
            assert_eq!(bytes_of(&example.text), Ok(bytes(&example.hex)), "{}", example.text);
        }
        assert!(bytes_of("{qty: }").is_err());
        assert!(bytes_of("[1, 2] 3").is_err());
        assert!(bytes_of("#0123456789abcdef0123456789abcé0").is_err());
    }

    #[test]
    fn a_bool_not_written_as_one_is_false() {
        assert_eq!(text_of(&[1, 2]).as_deref(), Ok("false"));
    }
}
