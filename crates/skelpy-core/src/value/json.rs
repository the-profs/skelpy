//! A value as JSON, as `skelpy person` exports it and a call sends it to a service over HTTP. A whole number that a
//! double does not hold exactly is its digits, a `Decimal` its digits too, a `Float` a number, an amount its amount and
//! its currency, an `Id` its 32 hex digits, a time and a length of time its milliseconds, a day, a time of day, a
//! time in a zone, and a zone its text, bytes their base64, a tuple and a set an array, a map an object, a tag its name, and a value that may be
//! missing `null` when it is. What a person's value becomes is the caller's to say: `personal` is given each one,
//! sealed or not.

use super::number::Whole;
use super::{Value, base64};
use std::fmt::{self, Write as _};

/// JSON, with the fields of an object in the order they were given, as it is written.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A whole number a double holds exactly.
    Int(i64),
    /// Any other number a double holds, as JavaScript writes it.
    Number(f64),
    /// A number that a double holds only nearly, by its digits as they are written.
    Digits(String),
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
        Value::Int(n) | Value::Time(n) | Value::Duration(n) if n.unsigned_abs() <= SAFE.unsigned_abs() => Json::Int(*n),
        Value::Int(n) | Value::Time(n) | Value::Duration(n) => Json::Text(n.to_string()),
        Value::Fixed(n) => match n.whole() {
            Whole { minus, size } if size <= u128::from(SAFE.unsigned_abs()) => {
                let size = i64::try_from(size).unwrap_or(SAFE);
                Json::Int(if minus { -size } else { size })
            }
            _ => Json::Text(n.show()),
        },
        // A reader of JSON takes a number for a double, which would change it.
        Value::Decimal(n) => Json::Text(n.show()),
        Value::Float(n) => Json::Number(n.get()),
        Value::Text(text) => Json::Text(text.to_string()),
        Value::Bool(b) => Json::Bool(*b),
        Value::Money { amount, currency } => {
            // The amount with its sign, `-12.50`, and the currency alone, as a service reads them back.
            Json::Object(vec![
                ("amount".to_string(), Json::Text(currency.write(*amount))),
                ("currency".to_string(), Json::Text(currency.to_string())),
            ])
        }
        Value::Id(_) => Json::Text(value.key()),
        Value::Date(_) | Value::TimeOfDay(_) | Value::Zoned(_) | Value::Zone(_) => Json::Text(value.show()),
        Value::Bytes(bytes) => Json::Text(base64(bytes)),
        Value::List(items) => Json::List(items.iter().map(|item| json_of(item, personal)).collect()),
        Value::Tuple(items) => Json::List(items.iter().map(|item| json_of(item, personal)).collect()),
        Value::Set(set) => Json::List(set.iter().map(|(key, ())| json_of(key.value(), personal)).collect()),
        Value::Map(map) => {
            // A key is a text there: its own JSON, which is another for another key, `["a, b","c"]` for a tuple.
            let name = |key: &Value, personal: &mut _| match json_of(key, personal) {
                Json::Text(text) => text,
                other => other.line(),
            };
            Json::Object(map.iter().map(|(key, item)| (name(key.value(), personal), json_of(item, personal))).collect())
        }
        Value::Rec(rec) => {
            Json::Object(rec.iter().map(|(key, item)| (key.to_string(), json_of(item, personal))).collect())
        }
        Value::None | Value::Func(_) => Json::Null,
        Value::Some(inner) => json_of(inner, personal),
        // Which of the two it is said by the name, as the program writes it: `{"ok":3}`, `{"err":"SoldOut"}`.
        Value::Ok(inner) => Json::Object(vec![("ok".to_string(), json_of(inner, personal))]),
        Value::Err(inner) => Json::Object(vec![("err".to_string(), json_of(inner, personal))]),
        Value::Personal(_) | Value::Sealed | Value::Locked(_) => personal(value),
        Value::Forgotten => Json::Text("forgotten".to_string()),
        Value::Tag(name) => Json::Text(name.to_string()),
        // By its name too, with what it holds: `{"Circle":2}`, `{"Rect":[3,4]}`.
        Value::Held(held) => {
            let held_json = match held.values() {
                [one] => json_of(one, personal),
                many => Json::List(many.iter().map(|item| json_of(item, personal)).collect()),
            };
            Json::Object(vec![(held.tag().to_string(), held_json)])
        }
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
            Json::Number(n) => out.push_str(&js_number(*n)),
            Json::Digits(digits) => out.push_str(digits),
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

/// A number as JavaScript writes it, as `JSON.stringify` and `String(n)` do: its shortest digits, in an exponent from
/// 10²¹ and below 10⁻⁶, `1e+21`, `1.5e-7`, and as a plain number between, `0.000001`, `120`.
///
/// # Panics
///
/// Never: Rust writes every finite number in an exponent with its shortest digits, which is what is read here.
#[must_use]
pub fn js_number(n: f64) -> String {
    if n == 0.0 {
        return "0".into();
    }
    if !n.is_finite() {
        return "null".into();
    }
    let sign = if n < 0.0 { "-" } else { "" };
    let shortest = format!("{:e}", n.abs());
    let (mantissa, exponent) = shortest.split_once('e').expect("an exponent");
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let k = i64::try_from(digits.len()).expect("few digits");
    let n_at = exponent.parse::<i64>().expect("an exponent") + 1;
    let body = if k <= n_at && n_at <= 21 {
        format!("{digits}{}", "0".repeat(usize::try_from(n_at - k).expect("a count")))
    } else if 0 < n_at && n_at <= 21 {
        let (whole, part) = digits.split_at(usize::try_from(n_at).expect("a place"));
        format!("{whole}.{part}")
    } else if -6 < n_at && n_at <= 0 {
        format!("0.{}{digits}", "0".repeat(usize::try_from(-n_at).expect("a count")))
    } else {
        let e = n_at - 1;
        let e = if e < 0 { format!("-{}", -e) } else { format!("+{e}") };
        let (first, rest) = digits.split_at(1);
        if rest.is_empty() { format!("{first}e{e}") } else { format!("{first}.{rest}e{e}") }
    };
    format!("{sign}{body}")
}

/// JSON read as JavaScript's `JSON.parse` reads it: the fields of an object in the order they come, a field given
/// twice keeping its first place and its last value, and a whole number a double holds exactly an `Int`.
///
/// # Errors
/// A text that is not JSON, with where it stops being it.
pub fn parse_json(text: &str) -> Result<Json, NotJson> {
    let mut reader = Reader { text: text.as_bytes(), at: 0, depth: 0 };
    let value = reader.value();
    reader.space();
    if let Some(value) = value.filter(|_| reader.at == text.len()) {
        return Ok(value);
    }
    // The last place read may be inside a letter of several bytes.
    let read = String::from_utf8_lossy(&reader.text[..reader.at.min(text.len())]);
    let last = read.rsplit('\n').next().unwrap_or_default();
    Err(NotJson { line: read.matches('\n').count() + 1, col: last.chars().count() + 1 })
}

/// Where a text stops being JSON: its line and its column, from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotJson {
    /// The line.
    pub line: usize,
    /// The column, in characters.
    pub col: usize,
}

impl fmt::Display for NotJson {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not JSON: line {}, column {}", self.line, self.col)
    }
}

struct Reader<'a> {
    text: &'a [u8],
    at: usize,
    depth: usize,
}

impl Reader<'_> {
    fn space(&mut self) {
        while matches!(self.text.get(self.at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn eat(&mut self, word: &[u8]) -> bool {
        if self.text[self.at..].starts_with(word) {
            self.at += word.len();
            true
        } else {
            false
        }
    }

    fn value(&mut self) -> Option<Json> {
        self.space();
        // Deeper than any file a program reads, and not deep enough to run out of stack.
        if self.depth > 512 {
            return None;
        }
        match self.text.get(self.at)? {
            b'n' => self.eat(b"null").then_some(Json::Null),
            b't' => self.eat(b"true").then_some(Json::Bool(true)),
            b'f' => self.eat(b"false").then_some(Json::Bool(false)),
            b'"' => self.string().map(Json::Text),
            b'[' => {
                self.at += 1;
                self.depth += 1;
                let mut items = Vec::new();
                self.space();
                if !self.eat(b"]") {
                    loop {
                        items.push(self.value()?);
                        self.space();
                        if self.eat(b"]") {
                            break;
                        }
                        if !self.eat(b",") {
                            return None;
                        }
                    }
                }
                self.depth -= 1;
                Some(Json::List(items))
            }
            b'{' => {
                self.at += 1;
                self.depth += 1;
                let mut fields: Vec<(String, Json)> = Vec::new();
                self.space();
                if !self.eat(b"}") {
                    loop {
                        self.space();
                        if self.text.get(self.at) != Some(&b'"') {
                            return None;
                        }
                        let key = self.string()?;
                        self.space();
                        if !self.eat(b":") {
                            return None;
                        }
                        let value = self.value()?;
                        match fields.iter_mut().find(|(one, _)| *one == key) {
                            Some(slot) => slot.1 = value,
                            None => fields.push((key, value)),
                        }
                        self.space();
                        if self.eat(b"}") {
                            break;
                        }
                        if !self.eat(b",") {
                            return None;
                        }
                    }
                }
                self.depth -= 1;
                Some(Json::Object(fields))
            }
            b'-' | b'0'..=b'9' => self.number(),
            _ => None,
        }
    }

    fn number(&mut self) -> Option<Json> {
        let start = self.at;
        self.eat(b"-");
        let digits = |reader: &mut Self| {
            let from = reader.at;
            while reader.text.get(reader.at).is_some_and(u8::is_ascii_digit) {
                reader.at += 1;
            }
            reader.at > from
        };
        if self.eat(b"0") {
            if self.text.get(self.at).is_some_and(u8::is_ascii_digit) {
                return None;
            }
        } else if !digits(self) {
            return None;
        }
        if self.eat(b".") && !digits(self) {
            return None;
        }
        if matches!(self.text.get(self.at), Some(b'e' | b'E')) {
            self.at += 1;
            if !self.eat(b"+") {
                self.eat(b"-");
            }
            if !digits(self) {
                return None;
            }
        }
        let text = std::str::from_utf8(&self.text[start..self.at]).ok()?;
        let n: f64 = text.parse().ok()?;
        if !holds(n, text) {
            return Some(Json::Digits(text.to_string()));
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        let whole = n.fract() == 0.0 && n.abs() <= SAFE as f64;
        #[allow(clippy::cast_possible_truncation)]
        Some(if whole { Json::Int(n as i64) } else { Json::Number(n) })
    }

    fn string(&mut self) -> Option<String> {
        self.at += 1;
        let mut out = String::new();
        loop {
            let start = self.at;
            while let Some(&b) = self.text.get(self.at) {
                if b == b'"' || b == b'\\' || b < 0x20 {
                    break;
                }
                self.at += 1;
            }
            out.push_str(std::str::from_utf8(&self.text[start..self.at]).ok()?);
            match self.text.get(self.at)? {
                b'"' => {
                    self.at += 1;
                    return Some(out);
                }
                b'\\' => {
                    self.at += 1;
                    let escaped = *self.text.get(self.at)?;
                    self.at += 1;
                    match escaped {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let first = self.hex()?;
                            // A pair of halves is one letter; a half alone is no letter, and is read as the one that
                            // stands for a letter that is not there.
                            if (0xD800..0xDC00).contains(&first) && self.text[self.at..].starts_with(b"\\u") {
                                let back = self.at;
                                self.at += 2;
                                let second = self.hex()?;
                                if (0xDC00..0xE000).contains(&second) {
                                    out.push(char::from_u32(0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00))?);
                                    continue;
                                }
                                self.at = back;
                            }
                            out.push(char::from_u32(first).unwrap_or('\u{fffd}'));
                        }
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
    }

    fn hex(&mut self) -> Option<u32> {
        let digits = self.text.get(self.at..self.at + 4)?;
        self.at += 4;
        u32::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()
    }
}

// Whether a double read from a number's digits is that number, as it writes itself back; a whole number past those a
// double counts one by one is not, whatever it writes. Fifteen digits are always kept, so few numbers are looked at.
fn holds(n: f64, text: &str) -> bool {
    // The digits of a number without the zeros around them, and the power of ten of the last.
    fn digits(text: &str) -> (String, i64) {
        let text = text.trim_start_matches('-');
        let (number, power) = text.split_once(['e', 'E']).unwrap_or((text, "0"));
        let (whole, part) = number.split_once('.').unwrap_or((number, ""));
        let all = format!("{whole}{part}");
        let kept = all.trim_end_matches('0');
        // A power past 64 bits is of a number no double holds, or of zero.
        let power = power.parse::<i64>().unwrap_or(i64::MAX / 2);
        let zeros = i64::try_from(all.len() - kept.len()).unwrap_or(0) - i64::try_from(part.len()).unwrap_or(0);
        (
            kept.trim_start_matches('0').to_string(),
            if kept.trim_start_matches('0').is_empty() { 0 } else { power + zeros },
        )
    }
    let plain = text.bytes().filter(u8::is_ascii_digit).count();
    if plain <= 15 && !text.contains(['e', 'E']) {
        return true;
    }
    #[allow(clippy::cast_precision_loss)]
    let counted = n.abs() <= SAFE as f64 || text.contains(['.', 'e', 'E']);
    n.is_finite() && counted && digits(&format!("{n:e}")) == digits(text)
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
    use crate::value::{Currency, Personal, Rec};
    use std::sync::Arc;

    fn plain(value: &Value) -> String {
        json_of(value, &mut |_| Json::Text("a person's value".into())).line()
    }

    #[test]
    fn a_number_is_written_as_javascript_writes_it() {
        let cases = [
            (1.5, "1.5"),
            (-0.0, "0"),
            (120.0, "120"),
            (1e21, "1e+21"),
            (1.2345e21, "1.2345e+21"),
            (1e20, "100000000000000000000"),
            (0.000_001, "0.000001"),
            (1.5e-7, "1.5e-7"),
            (0.1 + 0.2, "0.30000000000000004"),
            (-2.5e-10, "-2.5e-10"),
            (123_456.789, "123456.789"),
        ];
        for (n, want) in cases {
            assert_eq!(js_number(n), want, "{n}");
        }
    }

    #[test]
    fn json_is_read_as_javascript_reads_it() {
        let read =
            parse_json(" {\"b\": [1, 2.5, -0, 1e2, true, null, \"\\u00e9\\ud83d\\ude00\\n\"], \"a\": {}, \"b\": 3} ")
                .expect("JSON");
        assert_eq!(read.line(), "{\"b\":3,\"a\":{}}");
        let list = parse_json("[1, 2.5, -0, 1e2, 9007199254740993, \"\\u00e9\\ud83d\\ude00\"]").expect("JSON");
        // A number a double does not hold keeps its digits, where JavaScript changes it.
        assert_eq!(list.line(), "[1,2.5,0,100,9007199254740993,\"é😀\"]");
        for wrong in ["", "{", "[1,]", "{\"a\" 1}", "01", "1.", "-", "\"a", "{a: 1}", "[1] 2", "'a'", "\"\t\"", "NaN"] {
            assert!(parse_json(wrong).is_err(), "{wrong}");
        }
        for (wrong, line, col) in [
            ("", 1, 1),
            ("{\n  \"a\": 1,\n}", 3, 1),
            ("{\n  \"è\" 1 }", 2, 7),
            ("[1, tru]", 1, 5),
            ("[1]\n// no", 2, 1),
            ("\"é", 1, 3),
        ] {
            assert_eq!(parse_json(wrong), Err(NotJson { line, col }), "{wrong}");
        }
    }

    #[test]
    fn a_value_is_json_as_a_service_reads_it() {
        let shown = Value::Rec(Rec::new(
            vec![
                ("title".into(), Value::text("Late \"one\"\n")),
                ("price".into(), Value::Money { amount: -1250, currency: Currency::of("EUR").expect("a currency") }),
                ("at".into(), Value::None),
                ("big".into(), Value::Int(1 << 53)),
                ("tag".into(), Value::Tag("orders.Paid".into())),
            ],
            Some(("Shown".into(), 1)),
        ));
        assert_eq!(
            plain(&shown),
            r#"{"title":"Late \"one\"\n","price":{"amount":"-12.50","currency":"EUR"},"at":null,"big":"9007199254740992","tag":"orders.Paid"}"#
        );
        assert_eq!(plain(&Value::Int(-((1 << 53) - 1))), "-9007199254740991");
        assert_eq!(plain(&Value::text("\u{1}é")), "\"\\u0001é\"");
    }

    #[test]
    fn a_person_s_value_is_what_the_caller_says() {
        let personal = Value::Personal(Arc::new(Personal {
            subject: Value::Id([1; 16]),
            value: Value::Int(3),
            until: None,
            readers: vec![],
        }));
        let list = Value::List(vec![personal, Value::Sealed, Value::Forgotten].into());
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
