//! An effect's arguments given as words, one for each: what `skelpy call` is given on its command line, and another
//! system sends a gate.

use super::rows::{answer_value, json_form};
use skelpy_core::check::program::Program;
use skelpy_core::syntax::ast::{Param, SType};
use skelpy_core::syntax::show::{show_type, written_name};
use skelpy_core::value::number::Number;
use skelpy_core::value::{Currency, Value};
use std::sync::Arc;

// A whole number of any size as JavaScript writes a `BigInt`: its digits without the zeros before them, and a minus.
fn big(word: &str) -> String {
    let (minus, digits) = word.strip_prefix('-').map_or(("", word), |digits| ("-", digits));
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() { "0".into() } else { format!("{minus}{digits}") }
}

/// Words read as an effect's arguments by the kind of each parameter: a `Text` as it is, a number as a program writes
/// one, `Money` as a whole number of its smallest units, an `Id` as 32 hex digits, `true` and `false`, a tag by its
/// name, and a time, a day, and bytes as `Value::typed` reads them. An `Option` is `none`, or what it holds, which
/// `some(none)` says of the word `none`; a list, a tuple, a map, a set, a record, and a tag that holds values are JSON, as
/// a service answers them.
///
/// # Errors
///
/// What does not read, said for the one who sent it.
pub fn words_args(prog: &Program, effect: &str, all: &[Param], words: &[String]) -> Result<Vec<Value>, String> {
    let params: Vec<&Param> = all.iter().filter(|param| !param.secret).collect();
    if words.len() != params.len() {
        return Err(format!("{effect} takes {} arguments, {} given", params.len(), words.len()));
    }
    (params.iter().zip(words))
        .map(|(param, word)| word_value(prog, effect, written_name(&param.name), &param.ty, word))
        .collect()
}

fn word_value(prog: &Program, effect: &str, name: &str, ty: &SType, word: &str) -> Result<Value, String> {
    let bad = |why: String| Err(format!("{name} is {}: {why}", show_type(ty)));
    if let Some(number) = Number::of(&ty.name) {
        return match number.parse(word) {
            Some(n) => Ok(n),
            None if number.is_whole() && !is_digits(word) => bad(format!("\"{word}\" is not a whole number")),
            // A whole number outside the kind is read, and then refused as any argument of that kind is.
            None if number == Number::Int => {
                Err(format!("{name} of {effect} is {}, which is outside 64 bits", big(word)))
            }
            None if number.is_whole() => Err(format!(
                "{name} of {effect} is {}, which is outside {}, {}",
                big(word),
                number.name(),
                number.range()
            )),
            None => bad(format!("\"{word}\" is not a number it holds, {}", number.range())),
        };
    }
    match ty.name.as_str() {
        "Text" => Ok(Value::text(word)),
        "Bool" => match word {
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            _ => bad(format!("\"{word}\" is not true or false")),
        },
        "Option" => {
            if word == "none" {
                return Ok(Value::None);
            }
            let Some(inner) = ty.args.first() else { return bad("it is of no kind".into()) };
            let held = word.strip_prefix("some(").and_then(|rest| rest.strip_suffix(')')).unwrap_or(word);
            Ok(Value::Some(Arc::new(word_value(prog, effect, name, inner, held)?)))
        }
        "Result" => {
            let within = |name: &str| word.strip_prefix(name)?.strip_prefix('(')?.strip_suffix(')');
            let (Some(done), Some(mistake)) = (ty.args.first(), ty.args.get(1)) else {
                return bad("it is of no kind".into());
            };
            match (within("ok"), within("err")) {
                (Some(held), _) => Ok(Value::Ok(Arc::new(word_value(prog, effect, name, done, held)?))),
                (_, Some(held)) => Ok(Value::Err(Arc::new(word_value(prog, effect, name, mistake, held)?))),
                _ => bad(format!("\"{word}\" is not ok(...) or err(...)")),
            }
        }
        "Money" => match word.parse::<i64>() {
            Ok(amount) if is_digits(word) => {
                let code = ty.args.first().map_or_else(|| "EUR".to_string(), |arg| arg.name.to_uppercase());
                let currency = Currency::of(&code).expect("the checker allows a currency of three letters");
                Ok(Value::Money { amount, currency })
            }
            _ if !is_digits(word) => bad(format!("\"{word}\" is not a whole number of minor units")),
            _ => Err(format!("{name} of {effect} is {} cents, which is outside 64 bits", big(word))),
        },
        "Id" => Value::id_of_hex(word).map_or_else(|| bad(format!("\"{word}\" is not 32 hex digits")), Ok),
        kind @ ("Time" | "Duration" | "Date" | "TimeOfDay" | "Zoned" | "Zone" | "Bytes") => Value::typed(kind, word)
            .map_or_else(
                || {
                    let form = match kind {
                        "Time" => "a time with its zone, 2026-12-25T09:30:00Z",
                        "Duration" => "a length of time by its units, 1h 30min",
                        "Date" => "a day of the calendar, 2026-12-25",
                        "TimeOfDay" => "a time of day, 09:30",
                        "Zoned" => "a time in a zone, 2026-12-25T09:30:00+01:00 Europe/Rome",
                        "Zone" => "a time zone, Europe/Rome",
                        _ => "bytes in hex",
                    };
                    bad(format!("\"{word}\" is not {form}"))
                },
                Ok,
            ),
        kind => match prog.enum_of(kind) {
            // A tag that holds values is JSON, as a service answers one.
            Some(_) if word.starts_with('{') => answer_value(prog, ty, word, name),
            // A tag of another module is named without it, as an answer and a column name one.
            Some(of) => match of.own_tag(word) {
                Some(tag) if tag.holds.is_empty() => Ok(Value::Tag(tag.name.as_str().into())),
                Some(tag) => bad(format!("{word} {}", json_form(tag))),
                None => bad(format!("\"{word}\" is not one of {}", of.names().collect::<Vec<_>>().join(", "))),
            },
            None => answer_value(prog, ty, word, name),
        },
    }
}

// Whether a word is a whole number, with a minus or without.
fn is_digits(word: &str) -> bool {
    let digits = word.strip_prefix('-').unwrap_or(word);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::words_args;
    use skelpy_core::check::compile::compile;
    use skelpy_core::check::program::Program;
    use skelpy_core::check::types::{Ty, TyKind};
    use skelpy_core::check::value_kind::{argument_error, kind_error, window_value_error};
    use skelpy_core::errors::Span;
    use skelpy_core::syntax::ast::SType;
    use skelpy_core::syntax::parser::parse;
    use skelpy_core::value::number::Number;
    use skelpy_core::value::{Currency, Value};

    fn program() -> Program {
        let text = "effect write(body: Text, n: Int, price: Money[eur]) {\n  allow anyone\n}\n";
        compile(parse(text, None).expect("it parses")).expect("it compiles")
    }

    #[test]
    fn every_kind_a_parameter_has_is_said_by_a_word() {
        let text = "enum State { Open, Closed }\n\nrecord Line { name: Text, count: Int }\n\neffect take(on: Bool, state: State, left: Option[Int], names: List[Text], pair: (Int, Text), fees: Map[Text, Int], ages: Map[(Int, Bool), Decimal], tags: Set[Int], line: Line, at: Zoned) {\n  allow anyone\n}\n";
        let prog = compile(parse(text, None).expect("it parses")).expect("it compiles");
        let params = &prog.effect("take").expect("an effect").params;
        let read = |words: [&str; 10]| words_args(&prog, "take", params, &words.map(String::from));
        let words = [
            "true",
            "Closed",
            "5",
            "[\"a\", \"b\"]",
            "[1, \"x\"]",
            "{\"tea\": 250}",
            "{\"[1,true]\": \"0.5\"}",
            "[3, 1, 3]",
            "{\"name\": \"tea\", \"count\": 2}",
            "2026-12-25T09:30:00+01:00 Europe/Rome",
        ];
        let args = read(words).expect("they read");
        assert_eq!(argument_error(&prog, "take", params, &args, true), None);
        let shown: Vec<String> = args.iter().map(Value::show).collect();
        assert_eq!(
            [&shown[..8], &shown[9..]].concat(),
            [
                "true",
                "Closed",
                "some(5)",
                "[a, b]",
                "(1, x)",
                "[tea: 250]",
                "[(1, true): 0.5]",
                "{1, 3}",
                "2026-12-25T09:30:00+01:00 Europe/Rome"
            ]
        );
        assert_eq!(args[8].field("count"), Some(&Value::Int(2)));
        let with = |at: usize, word: &'static str| {
            let mut other = words;
            other[at] = word;
            read(other)
        };
        assert_eq!(with(2, "none").expect("it reads")[2], Value::None);
        assert_eq!(with(2, "some(7)").expect("it reads")[2].show(), "some(7)");
        assert_eq!(with(0, "yes").err().as_deref(), Some("on is Bool: \"yes\" is not true or false"));
        assert_eq!(with(1, "Gone").err().as_deref(), Some("state is State: \"Gone\" is not one of Open, Closed"));
        assert_eq!(with(3, "a").err().as_deref(), Some("names is not JSON"));
        assert_eq!(with(4, "[1]").err().as_deref(), Some("pair is not a list of 2, which (Int, Text) is read from"));
    }

    #[test]
    fn words_are_read_as_the_arguments_of_an_effect() {
        let prog = program();
        let params = &prog.effect("write").expect("an effect").params;
        let words = |all: &[&str]| all.iter().map(|word| (*word).to_string()).collect::<Vec<_>>();
        let read = words_args(&prog, "write", params, &words(&["a note", "-3", "250"])).expect("they read");
        assert_eq!(
            read,
            vec![
                Value::text("a note"),
                Value::Int(-3),
                Value::Money { amount: 250, currency: Currency::of("EUR").expect("a currency") }
            ]
        );
        assert_eq!(
            words_args(&prog, "write", params, &words(&["a", "3.5", "1"])).err().as_deref(),
            Some("n is Int: \"3.5\" is not a whole number")
        );
        assert_eq!(
            words_args(&prog, "write", params, &words(&["a", "007", "099999999999999999999"])).err().as_deref(),
            Some("price of write is 99999999999999999999 cents, which is outside 64 bits")
        );
        assert_eq!(
            words_args(&prog, "write", params, &words(&["a"])).err().as_deref(),
            Some("write takes 3 arguments, 1 given")
        );
    }

    #[test]
    fn a_number_is_of_its_kind_and_a_word_is_read_as_it() {
        let numbers = "effect read(level: Float, rate: Decimal, flags: u8, wide: u128) {\n  allow anyone\n}\n";
        let prog = compile(parse(numbers, None).expect("it parses")).expect("it compiles");
        let params = &prog.effect("read").expect("an effect").params;
        let named = |name: &str| SType { name: name.into(), args: Vec::new(), span: Span::default() };
        let words = |words: [&str; 4]| words_args(&prog, "read", params, &words.map(String::from));
        let most = u128::MAX.to_string();
        let args = words(["1.5e3", "-0.10", "255", &most]).expect("they read");
        assert_eq!(args.iter().map(Value::show).collect::<Vec<_>>(), ["1500", "-0.1", "255", &most]);
        assert_eq!(argument_error(&prog, "read", params, &args, true), None);
        // An `Int` from outside is not taken for a number of another kind, nor one kind for another.
        for at in 0..4 {
            let mut other = args.clone();
            other[at] = Value::Int(1);
            assert!(
                argument_error(&prog, "read", params, &other, true).is_some_and(|why| why.contains("is Int where"))
            );
        }
        assert_eq!(kind_error(&prog, &args[2], &named("i8")).as_deref(), Some("u8 where i8 is asked for"));
        for wrong in [
            ["nan", "1", "1", "1"],
            ["1", "1e3", "1", "1"],
            ["1", "1", "256", "1"],
            ["1", "1", "-1", "1"],
            ["1", "1", "1.0", "1"],
            ["1", "1", "1", "340282366920938463463374607431768211456"],
        ] {
            assert!(words(wrong).is_err(), "{wrong:?}");
        }
        let float = Ty::of(TyKind::Number(Number::Float));
        assert_eq!(window_value_error(&prog, &args[0], &float), None);
        assert_eq!(window_value_error(&prog, &Value::Int(1), &float).as_deref(), Some("Int where Float is asked for"));
    }
}
