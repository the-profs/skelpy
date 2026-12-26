//! A row of a database read as the record a query names (docs/design/databases.md), checked field by field before the
//! program sees it.

use skelpy_core::check::given::Said;
use skelpy_core::check::program::Program;
use skelpy_core::syntax::ast::SType;
use skelpy_core::syntax::show::show_type;
use skelpy_core::value::json::{form_of, js_number};
use skelpy_core::value::number::{Float, Number, written_out};
use skelpy_core::value::time::{Date, TimeOfDay};
use skelpy_core::value::{Currency, Rec, Value};
use skelpy_core::zones::read_time;
use std::sync::Arc;

/// What a column holds as a database gives it, or a value of the language from the memory stand-in.
#[derive(Clone, Debug)]
pub enum Cell {
    /// A value of the language.
    Value(Value),
    /// A text.
    Text(String),
    /// A whole number of 64 bits.
    Integer(i64),
    /// A float of a database, which need not be the number that was written to it.
    Float(f64),
    /// A truth.
    Bool(bool),
    /// Bytes.
    Bytes(Vec<u8>),
    /// A time, as its milliseconds since 1970.
    Time(i64),
    /// A day of the calendar.
    Date(Date),
    /// A time of day.
    TimeOfDay(TimeOfDay),
    /// What no kind of the language is read from, as a mistake says it: a day or a time that is none, as `infinity` or
    /// `0000-00-00`, or a JSON value.
    Strange(String),
    /// NULL.
    Null,
}

impl Cell {
    /// A day a database holds and a `Date` does not, as the database writes it.
    #[must_use]
    pub fn no_day(text: &str) -> Cell {
        Cell::Strange(format!("the day {text}, which is no day of the years 1 to 9999"))
    }

    /// A time a database keeps of a day, `09:30:00` or `09:30:00.25`, to the thousandth of a second: one past the day's
    /// end, or a length of time, as the database writes it, when it is none.
    #[must_use]
    pub fn time_of_day(text: &str) -> Cell {
        let (whole, part) = text.split_once('.').unwrap_or((text, ""));
        let part = format!("{part:0<3}");
        let read = part.get(..3).and_then(|ms| TimeOfDay::parse(&format!("{whole}.{ms}")));
        read.map_or_else(|| Cell::Strange(format!("the time {text}, which is no time of day")), Cell::TimeOfDay)
    }

    /// A time a database holds that is no instant, as the database writes it.
    #[must_use]
    pub fn no_instant(text: &str) -> Cell {
        Cell::Strange(format!("the time {text}, which is no instant"))
    }

    /// A time a database keeps without its zone, as the database writes it: which instant it is, nobody has said.
    #[must_use]
    pub fn no_zone(text: &str) -> Cell {
        Cell::Strange(format!("the time {text}, which has no zone and is no instant"))
    }

    // What a mistake calls a cell that is not of the kind asked for.
    fn said(&self) -> String {
        match self {
            Cell::Text(_) => "a text".into(),
            Cell::Integer(_) => "a whole number".into(),
            Cell::Float(_) => "a number".into(),
            Cell::Bool(_) => "true or false".into(),
            Cell::Bytes(_) => "bytes".into(),
            Cell::Time(_) => "a time".into(),
            Cell::Date(_) => "a day".into(),
            Cell::TimeOfDay(_) => "a time of day".into(),
            Cell::Strange(what) => what.clone(),
            Cell::Null => "NULL".into(),
            Cell::Value(value) => format!("a {}", value_kind(value)),
        }
    }
}

// The kind of a value, as the first build names it in a mistake.
pub(crate) fn value_kind(value: &Value) -> &'static str {
    match value {
        Value::None => "none",
        Value::Bool(_) => "bool",
        Value::Int(_) => "int",
        Value::Fixed(n) => n.width().name(),
        Value::Decimal(_) => "decimal",
        Value::Float(_) => "float",
        Value::Time(_) => "time",
        Value::Duration(_) => "duration",
        Value::Date(_) => "date",
        Value::TimeOfDay(_) => "time of day",
        Value::Zoned(_) => "zoned",
        Value::Zone(_) => "zone",
        Value::Bytes(_) => "bytes",
        Value::Tuple(_) => "tuple",
        Value::Map(_) => "map",
        Value::Set(_) => "set",
        Value::Text(_) => "text",
        Value::Id(_) => "id",
        Value::Money { .. } => "money",
        Value::List(_) => "list",
        Value::Rec(_) => "rec",
        Value::Tag(_) | Value::Held(_) => "tag",
        Value::Some(_) => "some",
        Value::Ok(_) => "ok",
        Value::Err(_) => "err",
        Value::Personal(_) => "personal",
        Value::Forgotten => "forgotten",
        Value::Sealed => "sealed",
        Value::Locked(_) => "locked",
        Value::Func(_) => "a function",
    }
}

// The whole number a float of a database is, where a double counts them one by one: past it, the number that was
// written may have been the one beside it.
fn counted(n: f64) -> Option<i64> {
    #[allow(clippy::cast_possible_truncation)]
    (n.fract() == 0.0 && !past_counting(n)).then_some(n as i64)
}

// Whether a number is past those a double counts one by one, 2⁵³ − 1 and below.
fn past_counting(n: f64) -> bool {
    n.abs() >= 2f64.powi(f64::MANTISSA_DIGITS.cast_signed())
}

// The number a float of a database is shown as, where a double keeps all its digits: past them, the number that was
// written to it, as SQLite makes a float of one in a column of numbers, had others.
pub(crate) fn exact(n: f64) -> Option<String> {
    let digits = written_out(&js_number(n)).filter(|_| !past_counting(n))?;
    let count = digits.trim_start_matches(['-', '0', '.']).bytes().filter(u8::is_ascii_digit).count();
    (count <= f64::DIGITS as usize).then_some(digits)
}

// What is wrong with a float that is not finite, or is past the whole numbers a double counts, as a kind that is exact;
// none when it is the kind that does not hold it.
fn inexact(n: f64) -> Option<String> {
    if n.is_nan() {
        Some("NaN, which is no number".into())
    } else if n.is_infinite() {
        Some(format!("{}Infinity, which is not finite", if n < 0.0 { "-" } else { "" }))
    } else if past_counting(n) {
        Some(not_exact(n))
    } else {
        None
    }
}

fn not_exact(n: f64) -> String {
    format!("the number {}, a float, which is not exact", js_number(n))
}

// A whole number of a cell: a whole number, a float where a double counts them one by one, or its digits.
fn integer(cell: &Cell, wrong: &dyn Fn(String) -> String) -> Result<i128, String> {
    let read = |digits: &str| digits.parse::<i128>().map_err(|_| wrong("outside 64 bits".into()));
    let not_whole = |shown: &str| wrong(format!("the number {shown}, which is not a whole one"));
    match cell {
        Cell::Integer(n) => Ok(i128::from(*n)),
        Cell::Float(n) => {
            counted(*n).map(i128::from).ok_or_else(|| inexact(*n).map_or_else(|| not_whole(&js_number(*n)), &wrong))
        }
        Cell::Text(text) if is_whole(text) => read(text),
        other => Err(wrong(other.said())),
    }
}

// The digits of a number in a kind that holds it. A `Float` holds the number it is and the one it is shown as, and none
// near it.
fn of_digits(kind: Number, text: &str) -> Option<Value> {
    if kind != Number::Float {
        return kind.read(text);
    }
    let n = Float::parse(text)?;
    let held = |digits: String| digits == format!("{}", n.get()) || digits == format!("{:.0}", n.get());
    written_out(text).is_some_and(held).then_some(Value::Float(n))
}

// A number of a cell in a kind other than `Int`, which it is only when the kind holds it: a whole number, or the digits
// of a text, each kept whole.
fn number_of(kind: Number, cell: &Cell, wrong: &dyn Fn(String) -> String) -> Result<Value, String> {
    let past = |shown: &str| wrong(format!("the number {shown}, which {} does not hold", kind.name()));
    match cell {
        Cell::Integer(n) => {
            // A `Float` is not taken for a whole number it holds only nearly.
            let n = Value::Int(*n);
            kind.convert(&n)
                .filter(|kept| Number::Int.convert(kept).as_ref() == Some(&n))
                .ok_or_else(|| past(&n.show()))
        }
        Cell::Float(n) => match kind {
            Number::Float => Float::of(*n).map(Value::Float),
            Number::Decimal => exact(*n).and_then(|digits| kind.parse(&digits)),
            _ => counted(*n).and_then(|n| kind.convert(&Value::Int(n))),
        }
        .ok_or_else(|| match inexact(*n) {
            Some(why) => wrong(why),
            None if kind == Number::Decimal => wrong(not_exact(*n)),
            None => past(&js_number(*n)),
        }),
        Cell::Text(text) => of_digits(kind, text)
            .ok_or_else(|| if written_out(text).is_some() { past(text) } else { wrong(format!("\"{text}\"")) }),
        other => Err(wrong(other.said())),
    }
}

fn is_whole(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// How the values of a database's columns are told apart where it has fewer kinds than the language: a `Bool` as a
/// whole number, 0 or 1, as SQLite and MySQL keep it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cells {
    /// Whether a `Bool` is a whole number.
    pub bool_from_int: bool,
}

// A value that a row of the memory stand-in holds already, which is checked as a database's are. A time and a length of
// time are in it as their milliseconds.
fn held_value(prog: &Program, type_: &SType, value: &Value, at: &dyn Fn() -> String) -> Result<Value, String> {
    let expected = match type_.name.as_str() {
        "Time" | "Duration" => Some("int"),
        "Date" => Some("date"),
        "TimeOfDay" => Some("time of day"),
        "Zone" => Some("zone"),
        "Bytes" => Some("bytes"),
        "Text" => Some("text"),
        "Bool" => Some("bool"),
        "Money" => Some("money"),
        "Id" => Some("id"),
        name if prog.enums.contains(name) => Some("tag"),
        name => Number::of(name).map(|number| value_kind(&number.zero())),
    };
    let kind = value_kind(value);
    if Some(kind) != expected {
        return Err(format!("{} is a {kind}, where {} is asked for", at(), type_.name));
    }
    Ok(match (type_.name.as_str(), value) {
        ("Time", Value::Int(ms)) => Value::Time(*ms),
        ("Duration", Value::Int(ms)) => Value::Duration(*ms),
        _ => value.clone(),
    })
}

/// A cell read as a kind: an `Option` from NULL or what it holds, and any other kind from what its column holds. Where
/// it is, `at`, is worked out only to say a mistake, so a row read whole costs no text.
///
/// # Errors
/// A cell that is not of the kind, said with where it is.
pub fn cell_value(
    prog: &Program,
    said: Said,
    cell: &Cell,
    at: &dyn Fn() -> String,
    mode: Cells,
) -> Result<Value, String> {
    let type_ = said.ty;
    if type_.name == "Option" {
        return match cell {
            Cell::Null | Cell::Value(Value::None) => Ok(Value::None),
            _ => {
                let inner = said.args().next().ok_or_else(|| format!("{} is of no kind", at()))?;
                Ok(Value::Some(Arc::new(cell_value(prog, inner, cell, at, mode)?)))
            }
        };
    }
    if matches!(cell, Cell::Null) {
        return Err(format!("{} is NULL, and is not an Option", at()));
    }
    if let Cell::Value(value) = cell {
        return held_value(prog, type_, value, at);
    }
    let wrong = |what: String| format!("{} is {what}, where {} is asked for", at(), show_type(type_));
    let within = |n: i128| i64::try_from(n).map_err(|_| wrong("outside 64 bits".into()));
    match type_.name.as_str() {
        // An instant is a time of the database, its milliseconds, or the text of one with its zone, as services write it.
        "Time" => match cell {
            Cell::Time(ms) => Ok(Value::Time(*ms)),
            Cell::Text(text) if !is_whole(text) => read_time(text)
                .map(Value::Time)
                .ok_or_else(|| wrong(format!("\"{text}\", which is no instant with its zone"))),
            _ => Ok(Value::Time(within(integer(cell, &wrong)?)?)),
        },
        "Duration" => Ok(Value::Duration(within(integer(cell, &wrong)?)?)),
        "Date" => match cell {
            Cell::Date(day) => Ok(Value::Date(*day)),
            Cell::Text(text) => {
                Date::parse(text).map(Value::Date).ok_or_else(|| wrong(format!("\"{text}\", which is no day")))
            }
            other => Err(wrong(other.said())),
        },
        "TimeOfDay" | "Zone" => match cell {
            Cell::TimeOfDay(time) if type_.name == "TimeOfDay" => Ok(Value::TimeOfDay(*time)),
            Cell::Text(text) => {
                let what = if type_.name == "Zone" { "time zone" } else { "time of day" };
                Value::typed(&type_.name, text).ok_or_else(|| wrong(format!("\"{text}\", which is no {what}")))
            }
            other => Err(wrong(other.said())),
        },
        "Bytes" => match cell {
            Cell::Bytes(bytes) => Ok(Value::Bytes(bytes.as_slice().into())),
            other => Err(wrong(other.said())),
        },
        "Int" => Ok(Value::Int(within(integer(cell, &wrong)?)?)),
        "Text" => match cell {
            Cell::Text(text) => Ok(Value::text(text.as_str())),
            other => Err(wrong(other.said())),
        },
        "Bool" => match cell {
            Cell::Bool(truth) => Ok(Value::Bool(*truth)),
            Cell::Integer(n @ (0 | 1)) if mode.bool_from_int => Ok(Value::Bool(*n == 1)),
            Cell::Float(n) if mode.bool_from_int && matches!(counted(*n), Some(0 | 1)) => {
                Ok(Value::Bool(counted(*n) == Some(1)))
            }
            Cell::Integer(n) => Err(wrong(format!("the number {n}"))),
            Cell::Float(n) => Err(wrong(format!("the number {}", js_number(*n)))),
            other => Err(wrong(other.said())),
        },
        // An amount is read as whole cents, so no float enters.
        "Money" => {
            let code = type_.args.first().map_or_else(String::new, |arg| arg.name.to_ascii_uppercase());
            let currency = Currency::of(&code).ok_or_else(|| wrong("of no currency".into()))?;
            Ok(Value::Money { amount: within(integer(cell, &wrong)?)?, currency })
        }
        "Id" => match cell {
            Cell::Bytes(bytes) if bytes.len() == 16 => {
                let mut id = [0u8; 16];
                id.copy_from_slice(bytes);
                Ok(Value::Id(id))
            }
            Cell::Text(text) => Value::id_of_uuid(text).ok_or_else(|| wrong("not a uuid".into())),
            _ => Err(wrong("not a uuid".into())),
        },
        name if let Some(kind) = Number::of(name) => number_of(kind, cell, &wrong),
        name => match (prog.enum_of(name), cell) {
            (Some(found), Cell::Text(text)) => match found.own_tag(text) {
                Some(tag) if tag.holds.is_empty() => Ok(Value::Tag(tag.name.as_str().into())),
                Some(tag) => Err(wrong(format!("\"{text}\", which {}", form_of(&tag.name, tag.holds.len())))),
                None => Err(wrong(format!("\"{text}\", which is not a tag of {name}"))),
            },
            (_, other) => Err(wrong(other.said())),
        },
    }
}

/// A row read as the record a query names: every field from its column, and no column left that is not a field.
///
/// # Errors
/// A record the program does not have, a column missing or left over, or a cell not of its field's kind.
pub fn row_value(
    prog: &Program,
    kind: &SType,
    row: &[(String, Cell)],
    at: &dyn Fn() -> String,
    mode: Cells,
) -> Result<Value, String> {
    let name = kind.name.as_str();
    let record = prog.record(name).ok_or_else(|| format!("{name} is not a record"))?;
    let used = Said::new(kind).used(&record.kinds);
    let mut fields: Vec<(Arc<str>, Value)> = Vec::with_capacity(record.fields.len());
    for field in &record.fields {
        let said = used.place(&field.ty);
        let value = match row.iter().find(|(name, _)| *name == field.name) {
            Some((_, cell)) => cell_value(prog, said, cell, &|| format!("{} of {}", field.name, at()), mode)?,
            None if said.ty.name == "Option" => Value::None,
            None => return Err(format!("{} has no column {}, which {name} asks for", at(), field.name)),
        };
        fields.push((field.name.as_str().into(), value));
    }
    for (column, _) in row {
        if !record.fields.iter().any(|field| field.name == *column) {
            return Err(format!("{} has a column {column}, which is not a field of {name}", at()));
        }
    }
    Ok(Value::Rec(Rec::sorted_as(fields, Some((name.into(), prog.version_of(name))))))
}
