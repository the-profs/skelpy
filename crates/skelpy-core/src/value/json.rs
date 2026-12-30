//! JSON, wherever the language writes it or reads it: what a program writes and reads itself (`Json`), what it sends a
//! service and is answered, what a widget is given and gives, and what the tools export. What a value is in JSON is said
//! in one place for all of them, `write`, and what is read as a kind in `read`, which reads back what is written.

mod kinds;
mod read;
mod scan;
mod write;

pub use kinds::{Kind, Named, Parts, Reads};
pub use read::{Extra, How, form_of};
pub use write::{Private, json_of, write_json};

use scan::{DEPTH_MOST, Scan};
use std::fmt::{self, Write as _};

/// The enum of the language for JSON whose form a program does not know, which every file names without an import. Its
/// tags are named by it alone, `Json.Text`, and so are they in a value.
pub const JSON_ENUM: &str =
    "enum Json { Null, Bool(Bool), Number(Decimal), Text(Text), List(List[Json]), Object(Map[Text, Json]) }";

/// Its name.
pub const JSON: &str = "Json";

/// Whether a tag is one of `Json`, by its name in a value.
#[must_use]
pub fn is_json(tag: &str) -> bool {
    tag.strip_prefix(JSON).is_some_and(|rest| rest.starts_with('.'))
}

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

impl Json {
    /// What an object holds under a name: none in what is no object, or has no such field.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Json> {
        let Json::Object(fields) = self else { return None };
        fields.iter().find(|(held, _)| held == name).map(|(_, value)| value)
    }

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
            Json::Number(n) => write_js_number(*n, out),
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
#[must_use]
pub fn js_number(n: f64) -> String {
    let mut out = String::new();
    write_js_number(n, &mut out);
    out
}

// The same, after what is written already.
fn write_js_number(n: f64, out: &mut String) {
    if n == 0.0 {
        return out.push('0');
    }
    if !n.is_finite() {
        return out.push_str("null");
    }
    if n < 0.0 {
        out.push('-');
    }
    let n = n.abs();
    if write_few_digits(n, out) {
        return;
    }
    // Rust writes every number in an exponent with its shortest digits, at most seventeen.
    let mut shortest = Short { bytes: [0; 32], len: 0 };
    _ = write!(shortest, "{n:e}");
    let (mantissa, exponent) = shortest.text().split_once('e').unwrap_or(("0", "0"));
    let (first, rest) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let zeros = |out: &mut String, many: i32| (0..many).for_each(|_| out.push('0'));
    let after = i32::try_from(rest.len()).unwrap_or(0);
    match exponent {
        0..=20 if after <= exponent => {
            out.push_str(first);
            out.push_str(rest);
            zeros(out, exponent - after);
        }
        0..=20 => {
            let (whole, part) = rest.split_at(usize::try_from(exponent).unwrap_or(0));
            _ = write!(out, "{first}{whole}.{part}");
        }
        -6..=-1 => {
            out.push_str("0.");
            zeros(out, -1 - exponent);
            out.push_str(first);
            out.push_str(rest);
        }
        _ => _ = write!(out, "{mantissa}e{exponent:+}"),
    }
}

// Most numbers have a few digits after their point, 12.5 or 0.375, and are found by trying: a double is the nearest to
// one number of fifteen digits at most, which are then its shortest. False for any other number, and nothing is written.
fn write_few_digits(n: f64, out: &mut String) -> bool {
    const PLACES: usize = 6;
    // Below it a whole number is written with fifteen digits.
    const PAST: f64 = 1e15;
    if n < 1e-6 {
        return false;
    }
    let mut ten = 1.0;
    let mut whole = 1u64;
    for places in 0..=PLACES {
        let moved = n * ten;
        if moved >= PAST - 1.0 {
            return false;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
        let digits = (moved + 0.5) as u64;
        #[allow(clippy::cast_precision_loss, clippy::float_cmp)]
        if digits as f64 / ten == n {
            _ = write!(out, "{}", digits / whole);
            if places > 0 {
                _ = write!(out, ".{:0places$}", digits % whole);
            }
            return true;
        }
        ten *= 10.0;
        whole *= 10;
    }
    false
}

// A short text on the stack.
struct Short {
    bytes: [u8; 32],
    len: usize,
}

impl Short {
    fn text(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl std::fmt::Write for Short {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        let to = self.len + text.len();
        self.bytes.get_mut(self.len..to).ok_or(std::fmt::Error)?.copy_from_slice(text.as_bytes());
        self.len = to;
        Ok(())
    }
}

/// JSON read as JavaScript's `JSON.parse` reads it: the fields of an object in the order they come, a field given
/// twice keeping its first place and its last value, and a whole number a double holds exactly an `Int`.
///
/// # Errors
/// A text that is not JSON, with where it stops being it.
pub fn parse_json(text: &str) -> Result<Json, NotJson> {
    Scan::new(text).whole(|scan| tree(scan, DEPTH_MOST))
}

fn tree(scan: &mut Scan, depth: usize) -> Option<Json> {
    Some(match scan.next()? {
        b'"' => Json::Text(scan.string()?.into_owned()),
        b'[' => {
            let depth = depth.checked_sub(1)?;
            scan.eat(b'[');
            let mut items = Vec::new();
            let mut more = !scan.eat(b']');
            while more {
                items.push(tree(scan, depth)?);
                more = scan.more(b']')?;
            }
            Json::List(items)
        }
        b'{' => {
            let depth = depth.checked_sub(1)?;
            scan.eat(b'{');
            let mut fields = Vec::new();
            let mut more = !scan.eat(b'}');
            while more {
                fields.push((scan.name()?.into_owned(), tree(scan, depth)?));
                more = scan.more(b'}')?;
            }
            Json::Object(each_once(fields))
        }
        b'n' => scan.word("null").map(|()| Json::Null)?,
        b't' => scan.word("true").map(|()| Json::Bool(true))?,
        b'f' => scan.word("false").map(|()| Json::Bool(false))?,
        b'-' | b'0'..=b'9' => number(scan.number()?)?,
        _ => return None,
    })
}

// Fields each once, one given twice in its first place with its last value: found by their order, so that an object of
// many costs no look at all of them for each.
fn each_once(mut fields: Vec<(String, Json)>) -> Vec<(String, Json)> {
    let mut order: Vec<usize> = (0..fields.len()).collect();
    order.sort_by(|a, b| fields[*a].0.cmp(&fields[*b].0).then(a.cmp(b)));
    let mut again = Vec::new();
    for same in order.chunk_by(|a, b| fields[*a].0 == fields[*b].0) {
        if let [first, .., last] = same {
            again.push((*first, *last));
        }
    }
    if again.is_empty() {
        return fields;
    }
    for (first, last) in again {
        fields[first].1 = std::mem::replace(&mut fields[last].1, Json::Null);
    }
    let mut firsts = vec![true; fields.len()];
    for same in order.chunk_by(|a, b| fields[*a].0 == fields[*b].0) {
        same[1..].iter().for_each(|at| firsts[*at] = false);
    }
    let mut firsts = firsts.into_iter();
    fields.retain(|_| firsts.next() == Some(true));
    fields
}

// A number as JSON holds it here: whole, a double, or its digits where a double changes them.
fn number(text: &str) -> Option<Json> {
    let n: f64 = text.parse().ok()?;
    if !holds(n, text) {
        return Some(Json::Digits(text.to_string()));
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let whole = n.fract() == 0.0 && n.abs() <= SAFE as f64;
    #[allow(clippy::cast_possible_truncation)]
    Some(if whole { Json::Int(n as i64) } else { Json::Number(n) })
}

/// Where a text stops being JSON.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotJson {
    /// It holds nothing, or spaces alone.
    Empty,
    /// It ends before its value does, or a character is there that does not go there.
    At {
        /// The line, from 1.
        line: usize,
        /// The column, from 1, in characters.
        col: usize,
        /// The character; none where the text ends.
        found: Option<char>,
    },
}

impl fmt::Display for NotJson {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotJson::Empty => write!(f, "not JSON: it is empty"),
            NotJson::At { line, col, found: None } => {
                write!(f, "not JSON: it ends too soon, at line {line}, column {col}")
            }
            NotJson::At { line, col, found: Some(found) } => {
                let mut written = String::new();
                quote(&found.to_string(), &mut written);
                write!(f, "not JSON: {written} at line {line}, column {col}")
            }
        }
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
// characters, those with a letter of their own by it. What is between two of them is written at once.
fn quote(text: &str, out: &mut String) {
    out.push('"');
    let mut from = 0;
    for (at, byte) in text.bytes().enumerate() {
        if byte >= 0x20 && byte != b'"' && byte != b'\\' {
            continue;
        }
        out.push_str(&text[from..at]);
        from = at + 1;
        match byte {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x8 => out.push_str("\\b"),
            0xc => out.push_str("\\f"),
            _ => _ = write!(out, "\\u{byte:04x}"),
        }
    }
    out.push_str(&text[from..]);
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::codec::VALUE_DEPTH;
    use crate::value::held::Held;
    use crate::value::{Currency, Personal, Rec, Value};
    use std::sync::Arc;

    fn plain(value: &Value) -> String {
        json_of(value, &mut |_| Private::Said("a person's value")).line()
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
        // Numbers of few digits and of many, near and far from one: each reads back as itself, in its shortest digits.
        let digits = |text: &str| {
            let number = text.split('e').next().unwrap_or("").replace(['.', '-'], "");
            number.trim_matches('0').to_string()
        };
        let mut seed = 1u64;
        #[allow(clippy::cast_precision_loss)]
        for _ in 0..40_000 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let (whole, places) = ((seed >> 40) as f64, (seed >> 20) % 12);
            let few = whole / 10f64.powi(i32::try_from(places).expect("a few"));
            for n in [few, -few * 1e9, few / 3.0, whole * 1e12, f64::from_bits(seed)] {
                if n.is_finite() && n != 0.0 {
                    let shown = js_number(n);
                    assert_eq!(shown.parse(), Ok(n), "{shown}");
                    assert_eq!(digits(&shown), digits(&format!("{n:e}")), "{shown}");
                }
            }
        }
    }

    #[test]
    fn a_value_as_deep_as_any_is_written_and_read_back_whole() {
        // A tag of two values is an object of a list, twice as deep in JSON as it is.
        let mut value = Value::Int(7);
        for _ in 1..VALUE_DEPTH {
            value = Value::Held(Held::new("Pair".into(), [value, Value::Int(1)].into_iter()));
        }
        assert_eq!(value.depth(), VALUE_DEPTH);
        let line = write_json(&value, usize::MAX, &mut |_| Private::Open).expect("no limit");
        assert_eq!(plain(&value), line);
        assert!(line.contains("{\"Pair\":[7,1]}"), "{line}");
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
        for (wrong, line, col, found) in [
            ("{\n  \"a\": 1,\n}", 3, 1, Some('}')),
            ("{\n  \"è\" 1 }", 2, 7, Some('1')),
            ("[1, tru]", 1, 5, Some('t')),
            ("[1]\n// no", 2, 1, Some('/')),
            ("[1, 2", 1, 6, None),
            ("\"é", 1, 3, None),
        ] {
            assert_eq!(parse_json(wrong), Err(NotJson::At { line, col, found }), "{wrong}");
        }
        for empty in ["", " \n"] {
            assert_eq!(parse_json(empty), Err(NotJson::Empty));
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
            r#"{"title":"Late \"one\"\n","price":{"amount":"-12.50","currency":"EUR"},"at":null,"big":"9007199254740992","tag":"Paid"}"#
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
        assert_eq!(plain(&list), r#"["a person's value","a person's value","a person's value"]"#);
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
