//! The kind of a value that comes from outside, held to the program's types at run time, as the checker holds what the
//! program writes before it runs. A window sends whatever it likes, so an effect checks every argument against its
//! parameters before it runs, and a value of the wrong kind never reaches `allow`, a write, or the log.

use super::program::Program;
use super::types::{Ty, TyKind};
use crate::syntax::ast::{Param, SType, TUPLE};
use crate::syntax::show::show_type;
use crate::value::number::Number;
use crate::value::{Currency, Value};

fn mismatch(ty: &SType, value: &Value) -> String {
    // What it holds is said by its name alone, but for a map and a tuple, which say each kind.
    let want = match ty.args.as_slice() {
        [arg] => format!("{}[{}]", ty.name, arg.name),
        _ => show_type(ty),
    };
    format!("{} where {want} is asked for", value.kind_name())
}

/// What is wrong with a value against a type, none when it is of the type.
#[must_use]
pub fn kind_error(prog: &Program, value: &Value, ty: &SType) -> Option<String> {
    match value {
        // A personal value is of the kind of what it holds. The server decides whose it is.
        Value::Personal(personal) => return kind_error(prog, &personal.value, ty),
        // A person's value read without their key, as a log is read by a tool, was of its kind when the server sealed it.
        Value::Forgotten | Value::Sealed => return None,
        _ => {}
    }
    let fits = |fine: bool| if fine { None } else { Some(mismatch(ty, value)) };
    if let Some(number) = Number::of(&ty.name) {
        return fits(Number::of_value(value) == Some(number));
    }
    match ty.name.as_str() {
        "Time" => return fits(matches!(value, Value::Time(_))),
        "Duration" => return fits(matches!(value, Value::Duration(_))),
        "Date" => return fits(matches!(value, Value::Date(_))),
        "Zoned" => return fits(matches!(value, Value::Zoned(_))),
        "Bytes" => return fits(matches!(value, Value::Bytes(_))),
        TUPLE => {
            let Value::Tuple(items) = value else { return Some(mismatch(ty, value)) };
            if items.len() != ty.args.len() {
                return Some(mismatch(ty, value));
            }
            return items.iter().zip(&ty.args).find_map(|(item, arg)| kind_error(prog, item, arg));
        }
        "Set" => {
            let Value::Set(set) = value else { return Some(mismatch(ty, value)) };
            let arg = ty.args.first()?;
            return set.iter().find_map(|(key, ())| kind_error(prog, key.value(), arg));
        }
        "Map" => {
            let Value::Map(map) = value else { return Some(mismatch(ty, value)) };
            let [key, item] = ty.args.as_slice() else { return None };
            return map.iter().find_map(|(held, value)| {
                kind_error(prog, held.value(), key).or_else(|| kind_error(prog, value, item))
            });
        }
        "Text" => return fits(matches!(value, Value::Text(_))),
        "Bool" => return fits(matches!(value, Value::Bool(_))),
        "Id" => return fits(matches!(value, Value::Id(_))),
        "Money" => {
            let Value::Money { currency, .. } = value else { return Some(mismatch(ty, value)) };
            // A currency is written in capitals, as `1000 eur` is read, so another spelling is not one of ours.
            return fits(ty.args.first().is_none_or(|arg| arg.name.to_uppercase() == currency.as_str()));
        }
        "List" => {
            let Value::List(items) = value else { return Some(mismatch(ty, value)) };
            let arg = ty.args.first()?;
            return items.iter().find_map(|item| kind_error(prog, item, arg));
        }
        "Option" => {
            if matches!(value, Value::None) {
                return None;
            }
            let arg = ty.args.first()?;
            let inner = match value {
                Value::Some(inner) => inner,
                other => other,
            };
            return kind_error(prog, inner, arg);
        }
        "secret" => return None,
        _ => {}
    }
    if let Some(tags) = prog.enum_of(&ty.name) {
        return fits(matches!(value, Value::Tag(name) if tags.tags.iter().any(|tag| **tag == **name)));
    }
    let record = prog.record(&ty.name);
    let message = prog.message(&ty.name);
    if record.is_none() && message.is_none() {
        return None;
    }
    let Value::Rec(rec) = value else { return Some(mismatch(ty, value)) };
    let source = record.or_else(|| prog.record(&message.expect("a message").of));
    // A record names its record when it says one, and it has every field it is made of: one that a window left out would
    // be a row that the program reads and finds without it.
    let named = if record.is_some() { ty.name.as_str() } else { message.expect("a message").of.as_str() };
    if let Some((said, _)) = rec.ty()
        && **said != *named
    {
        return Some(format!("{said} where {} is asked for", ty.name));
    }
    let wanted: Vec<&str> = match record {
        Some(record) => record.fields.iter().map(|field| field.name.as_str()).collect(),
        None => message.expect("a message").fields.iter().map(String::as_str).collect(),
    };
    for name in &wanted {
        if !rec.iter().any(|(key, _)| **key == **name) {
            return Some(format!("{} has no {name}", ty.name));
        }
    }
    for (key, item) in rec.iter() {
        let declared = source.and_then(|source| source.fields.iter().find(|field| *field.name == **key));
        let Some(declared) = declared.filter(|_| wanted.contains(&&**key)) else {
            return Some(format!("{key} is not a field of {}", ty.name));
        };
        if let Some(wrong) = kind_error(prog, item, &declared.ty) {
            return Some(format!("{key} of {}: {wrong}", ty.name));
        }
    }
    None
}

/// What is wrong with the arguments of a call against the parameters of the effect: how many, and each one's kind. A
/// secret parameter is not among them: the server gives the secret, and a caller never sends it. What the clock
/// delivers was made by this server, a message with its marks; anything else came from `outside`.
#[must_use]
pub fn argument_error(prog: &Program, effect: &str, all: &[Param], args: &[Value], outside: bool) -> Option<String> {
    let params: Vec<&Param> = all.iter().filter(|param| !param.secret).collect();
    if args.len() != params.len() {
        return Some(format!("{effect} takes {} arguments, {} given", params.len(), args.len()));
    }
    for (param, arg) in params.iter().zip(args) {
        if outside && arg.made_by_server() {
            return Some(format!("{} of {effect} holds a value that only the server makes", param.name));
        }
        if arg.deeper_than(crate::value::codec::VALUE_DEPTH) {
            return Some(format!(
                "{} of {effect} nests deeper than {}, which no value does",
                param.name,
                crate::value::codec::VALUE_DEPTH
            ));
        }
        if let Some(wrong) = kind_error(prog, arg, &param.ty) {
            return Some(format!("{} of {effect} is {wrong}", param.name));
        }
    }
    None
}

/// The kind the checker found for a name, said the way a program says a type, so one check serves both; none for a
/// value of any kind, and for a secret, which no window or log holds.
#[must_use]
pub fn type_of(ty: &Ty, span: &crate::errors::Span) -> Option<SType> {
    let plain = |name: &str| Some(SType { name: name.into(), args: Vec::new(), span: span.clone() });
    match &ty.kind {
        TyKind::Any | TyKind::Secret => None,
        TyKind::Number(number) => plain(number.name()),
        TyKind::Text => plain("Text"),
        TyKind::Bool => plain("Bool"),
        TyKind::Id => plain("Id"),
        TyKind::Time => plain("Time"),
        TyKind::Duration => plain("Duration"),
        TyKind::Date => plain("Date"),
        TyKind::Zoned => plain("Zoned"),
        TyKind::Bytes => plain("Bytes"),
        TyKind::Money(cur) => Some(SType {
            name: "Money".into(),
            args: cur.iter().map(|cur| SType { name: cur.clone(), args: Vec::new(), span: span.clone() }).collect(),
            span: span.clone(),
        }),
        TyKind::Tag(of) => plain(of.as_deref().unwrap_or("a tag")),
        TyKind::Rec(name) => plain(name),
        TyKind::List(_) | TyKind::Opt(_) | TyKind::Set(_) | TyKind::Map(..) | TyKind::Tuple(_) => {
            let name = match &ty.kind {
                TyKind::List(_) => "List",
                TyKind::Opt(_) => "Option",
                TyKind::Set(_) => "Set",
                TyKind::Map(..) => "Map",
                _ => TUPLE,
            };
            // A place of any kind is held to none: a name that is no kind of the program is.
            let any = || SType { name: String::new(), args: Vec::new(), span: span.clone() };
            let held = ty.holds();
            let args = if held.iter().all(|of| of.is_any()) && name != TUPLE {
                Vec::new()
            } else {
                held.into_iter().map(|of| type_of(of, span).unwrap_or_else(any)).collect()
            };
            Some(SType { name: name.into(), args, span: span.clone() })
        }
    }
}

/// What is wrong with a value a window sets, against the kind of the name on its screen.
#[must_use]
pub fn window_value_error(prog: &Program, value: &Value, ty: &Ty) -> Option<String> {
    if value.made_by_server() {
        return Some("a value that only the server makes".into());
    }
    let ty = type_of(ty, &crate::errors::Span::at(0, 0, None))?;
    if ty.name == "a tag" {
        return if matches!(value, Value::Tag(_)) {
            None
        } else {
            Some(format!("{} where a tag is asked for", value.kind_name()))
        };
    }
    kind_error(prog, value, &ty)
}

// A whole number of any size as JavaScript writes a `BigInt`: its digits without the zeros before them, and a minus.
fn big(word: &str) -> String {
    let (minus, digits) = word.strip_prefix('-').map_or(("", word), |digits| ("-", digits));
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() { "0".into() } else { format!("{minus}{digits}") }
}

/// Words read as an effect's arguments, one word each, by the kind of each parameter: `Text` as it is, a
/// number as a program writes one, `Money` as a whole number of minor units, `Id` as 32 hex digits, a time, a day, and
/// bytes as `Value::typed` reads them. What `skelpy call` is given on its command line, and a gate in its message.
///
/// # Errors
///
/// What does not read, said for the one who sent it.
pub fn words_args(effect: &str, all: &[Param], words: &[String]) -> Result<Vec<Value>, String> {
    let params: Vec<&Param> = all.iter().filter(|param| !param.secret).collect();
    if words.len() != params.len() {
        return Err(format!("{effect} takes {} arguments, {} given", params.len(), words.len()));
    }
    let whole = |word: &str| {
        let digits = word.strip_prefix('-').unwrap_or(word);
        !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
    };
    let mut out = Vec::with_capacity(params.len());
    for (param, word) in params.iter().zip(words) {
        let bad = |why: String| Err(format!("{} is {}: {why}", param.name, show_type(&param.ty)));
        if let Some(number) = Number::of(&param.ty.name) {
            match number.parse(word) {
                Some(n) => out.push(n),
                None if number.is_whole() && !whole(word) => return bad(format!("\"{word}\" is not a whole number")),
                // A whole number outside the kind is read, and then refused as any argument of that kind is.
                None if number == Number::Int => {
                    return Err(format!("{} of {effect} is {}, which is outside 64 bits", param.name, big(word)));
                }
                None if number.is_whole() => {
                    return Err(format!(
                        "{} of {effect} is {}, which is outside {}, {}",
                        param.name,
                        big(word),
                        number.name(),
                        number.range()
                    ));
                }
                None => return bad(format!("\"{word}\" is not a number it holds, {}", number.range())),
            }
            continue;
        }
        match param.ty.name.as_str() {
            "Text" => out.push(Value::text(word.as_str())),
            "Money" => match word.parse::<i64>() {
                Ok(amount) if whole(word) => {
                    let code = param.ty.args.first().map_or_else(|| "EUR".to_string(), |arg| arg.name.to_uppercase());
                    let currency = Currency::of(&code).expect("the checker allows a currency of three letters");
                    out.push(Value::Money { amount, currency });
                }
                _ if !whole(word) => return bad(format!("\"{word}\" is not a whole number of minor units")),
                _ => {
                    return Err(format!("{} of {effect} is {} cents, which is outside 64 bits", param.name, big(word)));
                }
            },
            "Id" => match Value::id_of_hex(word) {
                Some(id) => out.push(id),
                None => return bad(format!("\"{word}\" is not 32 hex digits")),
            },
            kind @ ("Time" | "Duration" | "Date" | "Bytes") => {
                let Some(value) = Value::typed(kind, word) else {
                    let form = match kind {
                        "Time" => "a time with its zone, 2026-12-25T09:30:00Z",
                        "Duration" => "a length of time by its units, 1h 30min",
                        "Date" => "a day of the calendar, 2026-12-25",
                        _ => "bytes in hex",
                    };
                    return bad(format!("\"{word}\" is not {form}"));
                };
                out.push(value);
            }
            _ => return bad("it cannot be given as a word".into()),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{argument_error, kind_error, window_value_error, words_args};
    use crate::check::compile::compile;
    use crate::check::program::Program;
    use crate::check::types::{Ty, TyKind};
    use crate::errors::Span;
    use crate::syntax::ast::SType;
    use crate::syntax::parser::parse;
    use crate::value::number::Number;
    use crate::value::{Currency, Rec, Value};

    const NOTES: &str = "record Note {\n  id: Id\n  body: Text\n}\n\nmessage Brief(Note) {\n  allow anyone\n  body\n}\n\nshared notes: List[Note] = []\n\neffect write(body: Text, n: Int, price: Money[eur]) {\n  allow anyone\n}\n";

    fn program() -> Program {
        compile(parse(NOTES, None).expect("it parses")).expect("it compiles")
    }

    fn rec(fields: &[(&str, Value)], ty: Option<&str>) -> Value {
        Value::Rec(Rec::new(
            fields.iter().map(|(name, value)| ((*name).into(), value.clone())).collect(),
            ty.map(|ty| (ty.into(), 1)),
        ))
    }

    fn named(name: &str) -> SType {
        SType { name: name.into(), args: Vec::new(), span: Span::at(1, 1, None) }
    }

    #[test]
    fn a_record_has_the_fields_of_its_record_and_no_others() {
        let prog = program();
        let id = Value::Id([1; 16]);
        let note = named("Note");
        assert_eq!(kind_error(&prog, &rec(&[("id", id.clone()), ("body", Value::text("x"))], None), &note), None);
        assert!(
            kind_error(&prog, &rec(&[("id", id.clone()), ("body", Value::Int(1))], None), &note)
                .is_some_and(|wrong| wrong.starts_with("body of Note"))
        );
        let extra = rec(&[("id", id.clone()), ("body", Value::text("x")), ("secret", Value::text("x"))], None);
        assert_eq!(kind_error(&prog, &extra, &note).as_deref(), Some("secret is not a field of Note"));
        assert_eq!(kind_error(&prog, &rec(&[("id", id.clone())], None), &note).as_deref(), Some("Note has no body"));
        assert_eq!(
            kind_error(&prog, &rec(&[("id", id.clone()), ("body", Value::text("x"))], Some("Other")), &note).as_deref(),
            Some("Other where Note is asked for")
        );
        assert_eq!(
            kind_error(&prog, &rec(&[("body", Value::text("x")), ("id", id)], None), &named("Brief")).as_deref(),
            Some("id is not a field of Brief")
        );
    }

    #[test]
    fn a_call_from_outside_holds_what_its_effect_takes() {
        let prog = program();
        let params = &prog.effect("write").expect("an effect").params;
        let money = |amount| Value::Money { amount, currency: Currency::of("EUR").expect("a currency") };
        assert_eq!(argument_error(&prog, "write", params, &[Value::text("a"), Value::Int(1), money(100)], true), None);
        assert_eq!(
            argument_error(&prog, "write", params, &[Value::text("a")], true).as_deref(),
            Some("write takes 3 arguments, 1 given")
        );
        assert_eq!(
            argument_error(&prog, "write", params, &[Value::Int(1), Value::Int(1), money(1)], true).as_deref(),
            Some("body of write is Int where Text is asked for")
        );
        let usd = Value::Money { amount: 1, currency: Currency::of("USD").expect("a currency") };
        assert_eq!(
            argument_error(&prog, "write", params, &[Value::text("a"), Value::Int(1), usd], true).as_deref(),
            Some("price of write is Money[usd] where Money[eur] is asked for")
        );
        assert_eq!(
            argument_error(&prog, "write", params, &[Value::Forgotten, Value::Int(1), money(1)], true).as_deref(),
            Some("body of write holds a value that only the server makes")
        );
        assert_eq!(argument_error(&prog, "write", params, &[Value::Forgotten, Value::Int(1), money(1)], false), None);
        assert_eq!(
            window_value_error(&prog, &Value::text("x"), &Ty::of(TyKind::Number(Number::Int))).as_deref(),
            Some("Text where Int is asked for")
        );
        assert_eq!(
            window_value_error(&prog, &Value::Sealed, &Ty::of(TyKind::Text)).as_deref(),
            Some("a value that only the server makes")
        );
    }

    #[test]
    fn words_are_read_as_the_arguments_of_an_effect() {
        let prog = program();
        let params = &prog.effect("write").expect("an effect").params;
        let words = |all: &[&str]| all.iter().map(|word| (*word).to_string()).collect::<Vec<_>>();
        let read = words_args("write", params, &words(&["a note", "-3", "250"])).expect("they read");
        assert_eq!(
            read,
            vec![
                Value::text("a note"),
                Value::Int(-3),
                Value::Money { amount: 250, currency: Currency::of("EUR").expect("a currency") }
            ]
        );
        assert_eq!(
            words_args("write", params, &words(&["a", "3.5", "1"])).err().as_deref(),
            Some("n is Int: \"3.5\" is not a whole number")
        );
        assert_eq!(
            words_args("write", params, &words(&["a", "007", "099999999999999999999"])).err().as_deref(),
            Some("price of write is 99999999999999999999 cents, which is outside 64 bits")
        );
        assert_eq!(
            words_args("write", params, &words(&["a"])).err().as_deref(),
            Some("write takes 3 arguments, 1 given")
        );
    }

    #[test]
    fn a_number_is_of_its_kind_and_a_word_is_read_as_it() {
        let numbers = "effect read(level: Float, rate: Decimal, flags: u8, wide: u128) {\n  allow anyone\n}\n";
        let prog = compile(parse(numbers, None).expect("it parses")).expect("it compiles");
        let params = &prog.effect("read").expect("an effect").params;
        let words = |words: [&str; 4]| words_args("read", params, &words.map(String::from));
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
