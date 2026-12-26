//! The kind of a value that comes from outside, held to the program's types at run time, as the checker holds what the
//! program writes before it runs. A window sends whatever it likes, so an effect checks every argument against its
//! parameters before it runs, and a value of the wrong kind never reaches `allow`, a write, or the log.

use super::given::{Said, Used};
use super::program::Program;
use super::types::{Ty, TyKind};
use crate::syntax::ast::{Param, Record, SType, TAKEN, TUPLE, Tag};
use crate::syntax::show::{show_many, show_type};
use crate::value::Value;
use crate::value::number::Number;

fn mismatch(ty: Said, value: &Value) -> String {
    let ty = ty.whole();
    // What it holds is said by its name alone, but for a map and a tuple, which say each kind.
    let want = match ty.args.as_slice() {
        [arg] => format!("{}[{}]", ty.name, arg.name),
        _ => show_type(&ty),
    };
    format!("{} where {want} is asked for", value.kind_name())
}

// What is wrong with what a tag holds: as many values as the tag says, each of its kind.
fn held_error(prog: &Program, tag: &Tag, held: &[Value], used: Used) -> Option<String> {
    if held.len() != tag.holds.len() {
        let (holds, has) = (show_many(tag.holds.len()), show_many(held.len()));
        return Some(format!("{} with {has}, where it holds {holds}", tag.name));
    }
    let wrong = held.iter().zip(&tag.holds).find_map(|(value, ty)| said_error(prog, value, used.place(ty)));
    wrong.map(|wrong| format!("{wrong} in {}", tag.name))
}

// What is wrong with a value against a record, or a message of one: it has every field that the kind is made of, each of
// its kind, and no other. One that a window left out would be a row that the program reads and finds without it.
fn fields_error(prog: &Program, value: &Value, said: Said) -> Option<String> {
    let ty = said.ty;
    let (source, wanted, used): (&Record, Vec<&str>, Used) = if let Some(record) = prog.record(&ty.name) {
        (record, record.fields.iter().map(|field| field.name.as_str()).collect(), said.used(&record.kinds))
    } else {
        let message = prog.message(&ty.name)?;
        let record = prog.record(&message.of.name)?;
        (
            record,
            message.fields.iter().map(|field| field.name.as_str()).collect(),
            Said::new(&message.of).used(&record.kinds),
        )
    };
    let Value::Rec(rec) = value else { return Some(mismatch(said, value)) };
    // A record names its record when it says one.
    if let Some((said, _)) = rec.ty()
        && **said != *source.name
    {
        return Some(format!("{said} where {} is asked for", ty.name));
    }
    for name in &wanted {
        if !rec.iter().any(|(key, _)| **key == **name) {
            return Some(format!("{} has no {name}", ty.name));
        }
    }
    for (key, item) in rec.iter() {
        let declared = source.fields.iter().find(|field| *field.name == **key);
        let Some(declared) = declared.filter(|_| wanted.contains(&&**key)) else {
            return Some(format!("{key} is not a field of {}", ty.name));
        };
        if let Some(wrong) = said_error(prog, item, used.place(&declared.ty)) {
            return Some(format!("{key} of {}: {wrong}", ty.name));
        }
    }
    None
}

/// What is wrong with a value against a type, none when it is of the type.
#[must_use]
pub fn kind_error(prog: &Program, value: &Value, ty: &SType) -> Option<String> {
    said_error(prog, value, Said::new(ty))
}

/// The same against a kind of a place of a declaration, in one use of it.
#[must_use]
pub fn said_error(prog: &Program, value: &Value, said: Said) -> Option<String> {
    let ty = said.ty;
    match value {
        // A personal value is of the kind of what it holds. The server decides whose it is.
        Value::Personal(personal) => return said_error(prog, &personal.value, said),
        // A person's value read without their key, as a log is read by a tool, was of its kind when the server sealed it.
        Value::Forgotten | Value::Sealed => return None,
        _ => {}
    }
    let fits = |fine: bool| if fine { None } else { Some(mismatch(said, value)) };
    if let Some(number) = Number::of(&ty.name) {
        return fits(Number::of_value(value) == Some(number));
    }
    match ty.name.as_str() {
        "Time" => return fits(matches!(value, Value::Time(_))),
        "Duration" => return fits(matches!(value, Value::Duration(_))),
        "Date" => return fits(matches!(value, Value::Date(_))),
        "TimeOfDay" => return fits(matches!(value, Value::TimeOfDay(_))),
        "Zoned" => return fits(matches!(value, Value::Zoned(_))),
        "Zone" => return fits(matches!(value, Value::Zone(_))),
        "Bytes" => return fits(matches!(value, Value::Bytes(_))),
        TUPLE => {
            let Value::Tuple(items) = value else { return Some(mismatch(said, value)) };
            if items.len() != ty.args.len() {
                return Some(mismatch(said, value));
            }
            return items.iter().zip(said.args()).find_map(|(item, arg)| said_error(prog, item, arg));
        }
        "Set" => {
            let Value::Set(set) = value else { return Some(mismatch(said, value)) };
            let arg = said.args().next()?;
            return set.iter().find_map(|(key, ())| said_error(prog, key.value(), arg));
        }
        "Map" => {
            let Value::Map(map) = value else { return Some(mismatch(said, value)) };
            let (key, item) = (said.args().next()?, said.args().nth(1)?);
            return map.iter().find_map(|(held, value)| {
                said_error(prog, held.value(), key).or_else(|| said_error(prog, value, item))
            });
        }
        "Text" => return fits(matches!(value, Value::Text(_))),
        "Bool" => return fits(matches!(value, Value::Bool(_))),
        "Id" => return fits(matches!(value, Value::Id(_))),
        "Money" => {
            let Value::Money { currency, .. } = value else { return Some(mismatch(said, value)) };
            // A currency is written in capitals, as `1000 eur` is read, so another spelling is not one of ours.
            return fits(ty.args.first().is_none_or(|arg| arg.name.to_uppercase() == currency.as_str()));
        }
        "List" => {
            let Value::List(items) = value else { return Some(mismatch(said, value)) };
            let arg = said.args().next()?;
            return items.iter().find_map(|item| said_error(prog, item, arg));
        }
        "Option" => {
            return match value {
                Value::None => None,
                Value::Some(inner) => said_error(prog, inner, said.args().next()?),
                _ => Some(mismatch(said, value)),
            };
        }
        "Result" => {
            let (held, arg) = match value {
                Value::Ok(held) => (held, said.args().next()?),
                Value::Err(held) => (held, said.args().nth(1)?),
                _ => return Some(mismatch(said, value)),
            };
            return said_error(prog, held, arg);
        }
        "secret" => return None,
        _ => {}
    }
    if let Some(one) = prog.enum_of(&ty.name) {
        let Some((tag, held)) = value.tag().and_then(|(name, held)| Some((one.tag(name)?, held))) else {
            return Some(mismatch(said, value));
        };
        return held_error(prog, tag, held, said.used(&one.kinds));
    }
    fields_error(prog, value, said)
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
        if arg.depth() > crate::value::codec::VALUE_DEPTH {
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
/// value of any kind, and for a secret and a function, which no window or log holds.
#[must_use]
pub fn type_of(ty: &Ty, span: &crate::errors::Span) -> Option<SType> {
    let plain = |name: &str| Some(SType { name: name.into(), args: Vec::new(), span: span.clone() });
    match &ty.kind {
        TyKind::Any | TyKind::Secret | TyKind::Func(..) => None,
        TyKind::Number(number) => plain(number.name()),
        TyKind::Text => plain("Text"),
        TyKind::Bool => plain("Bool"),
        TyKind::Id => plain("Id"),
        TyKind::Time => plain("Time"),
        TyKind::Duration => plain("Duration"),
        TyKind::Date => plain("Date"),
        TyKind::TimeOfDay => plain("TimeOfDay"),
        TyKind::Zoned => plain("Zoned"),
        TyKind::Zone => plain("Zone"),
        TyKind::Bytes => plain("Bytes"),
        TyKind::Money(cur) => Some(SType {
            name: "Money".into(),
            args: cur.iter().map(|cur| SType { name: cur.clone(), args: Vec::new(), span: span.clone() }).collect(),
            span: span.clone(),
        }),
        TyKind::Tag(None) => plain("a tag"),
        TyKind::Taken(kind) => plain(&format!("{TAKEN}{}", kind.name)),
        TyKind::Rec(_)
        | TyKind::Tag(Some(_))
        | TyKind::List(_)
        | TyKind::Opt(_)
        | TyKind::Set(_)
        | TyKind::Map(..)
        | TyKind::Tuple(_)
        | TyKind::Result(..) => {
            let name = match &ty.kind {
                TyKind::Rec(of) | TyKind::Tag(Some(of)) => of.name.as_str(),
                TyKind::List(_) => "List",
                TyKind::Opt(_) => "Option",
                TyKind::Set(_) => "Set",
                TyKind::Map(..) => "Map",
                TyKind::Result(..) => "Result",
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

#[cfg(test)]
mod tests {
    use super::{argument_error, kind_error, window_value_error};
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
}
