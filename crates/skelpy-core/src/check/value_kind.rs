//! The kind of a value that comes from outside, held to the program's types at run time, as the checker holds what the
//! program writes before it runs. A window sends whatever it likes, so an effect checks every argument against its
//! parameters before it runs, and a value of the wrong kind never reaches `allow`, a write, or the log. What is of
//! its kind is then made the program's own (`arguments`): each record it holds named, at the version the program
//! says, its fields in their order, whatever the window said of them.

use super::given::{Said, Used};
use super::program::Program;
use super::types::{Ty, TyKind};
use crate::syntax::ast::{Param, Record, SType, TAKEN, TUPLE, Tag};
use crate::syntax::show::{show_many, show_type};
use crate::value::key::{Key, map_of, set_of};
use crate::value::number::Number;
use crate::value::{Personal, Rec, Value};
use std::sync::Arc;

fn mismatch(ty: Said, value: &Value) -> String {
    let ty = ty.whole();
    // What it holds is said by its name alone, but for a map and a tuple, which say each kind.
    let want = match ty.args.as_slice() {
        [arg] => format!("{}[{}]", ty.name, arg.name),
        _ => show_type(&ty),
    };
    format!("{} where {want} is asked for", value.kind_name())
}

// A value held to a kind: why it is not of it, or the value as the program's own when it is not so already, and none
// when it is.
type Held = Result<Option<Value>, String>;

// Each of a few values in order held to the kind of its place: the values with those that were made the program's own,
// or none when each is already.
fn few<'v, 's>(
    prog: &Program,
    values: &'v [Value],
    kinds: impl Iterator<Item = Said<'s>>,
) -> Result<Option<Vec<Value>>, String> {
    let mut own: Option<Vec<Value>> = None;
    for (at, (value, said)) in values.iter().zip(kinds).enumerate() {
        if let Some(made) = held(prog, value, said)? {
            own.get_or_insert_with(|| values.to_vec())[at] = made;
        }
    }
    Ok(own)
}

// What a tag holds, held to it: as many values as the tag says, each of its kind.
fn held_values(prog: &Program, tag: &Tag, values: &[Value], used: Used) -> Result<Option<Vec<Value>>, String> {
    if values.len() != tag.holds.len() {
        let (holds, has) = (show_many(tag.holds.len()), show_many(values.len()));
        return Err(format!("{} with {has}, where it holds {holds}", tag.name));
    }
    few(prog, values, tag.holds.iter().map(|ty| used.place(ty))).map_err(|wrong| format!("{wrong} in {}", tag.name))
}

// A value held to a record, or to a message of one: it has every field that the kind is made of, each of its kind and
// once, and no other. One that a window left out would be a row that the program reads and finds without it. The
// program's own of a record names it, at the version the program says, with its fields in the order of their names:
// a window says what it likes of each, and a row the log held at an earlier version would be read as one of before
// the record changed, and be given its steps again.
fn held_fields(prog: &Program, value: &Value, said: Said) -> Held {
    let ty = said.ty;
    let (source, wanted, used, whole): (&Record, Vec<&str>, Used, bool) = if let Some(record) = prog.record(&ty.name) {
        (record, record.fields.iter().map(|field| field.name.as_str()).collect(), said.used(&record.kinds), true)
    } else {
        let Some(message) = prog.message(&ty.name) else { return Ok(None) };
        let Some(record) = prog.record(&message.of.name) else { return Ok(None) };
        (
            record,
            message.fields.iter().map(|field| field.name.as_str()).collect(),
            Said::new(&message.of).used(&record.kinds),
            false,
        )
    };
    let Value::Rec(rec) = value else { return Err(mismatch(said, value)) };
    // A record names its record when it says one.
    if let Some((said, _)) = rec.ty()
        && **said != *source.name
    {
        return Err(format!("{said} where {} is asked for", ty.name));
    }
    for name in &wanted {
        if !rec.iter().any(|(key, _)| **key == **name) {
            return Err(format!("{} has no {name}", ty.name));
        }
    }
    let mut own: Option<Vec<Value>> = None;
    for (at, (key, item)) in rec.iter().enumerate() {
        let declared = source.fields.iter().find(|field| *field.name == **key);
        let Some(declared) = declared.filter(|_| wanted.contains(&&**key)) else {
            return Err(format!("{key} is not a field of {}", ty.name));
        };
        if rec.names()[..at].contains(key) {
            return Err(format!("{} says {key} twice", ty.name));
        }
        match held(prog, item, used.place(&declared.ty)) {
            Ok(Some(made)) => own.get_or_insert_with(|| rec.values().to_vec())[at] = made,
            Ok(None) => {}
            Err(wrong) => return Err(format!("{key} of {}: {wrong}", ty.name)),
        }
    }
    // A message is made by the server, with its marks, and stays as it is.
    let now = prog.version_of(&source.name);
    let named = match rec.ty() {
        Some((_, version)) if *version == now => None,
        Some((name, _)) => Some((name.clone(), now)),
        None if whole => Some((Arc::from(source.name.as_str()), now)),
        None => None,
    };
    let in_order = rec.names().is_sorted_by(|a, b| crate::text::order(a, b).is_lt());
    if own.is_none() && named.is_none() && in_order {
        return Ok(None);
    }
    let values = own.unwrap_or_else(|| rec.values().to_vec());
    let ty = named.or_else(|| rec.ty().clone());
    Ok(Some(Value::Rec(Rec::sorted_as(rec.names().iter().cloned().zip(values).collect(), ty))))
}

/// What is wrong with a value against a type, none when it is of the type.
#[must_use]
pub fn kind_error(prog: &Program, value: &Value, ty: &SType) -> Option<String> {
    held(prog, value, Said::new(ty)).err()
}

/// The same against a kind of a place of a declaration, in one use of it.
#[must_use]
pub fn said_error(prog: &Program, value: &Value, said: Said) -> Option<String> {
    held(prog, value, said).err()
}

// A value held to a kind of a place of a declaration, in one use of it.
#[allow(clippy::too_many_lines)]
fn held(prog: &Program, value: &Value, said: Said) -> Held {
    let ty = said.ty;
    match value {
        // A personal value is of the kind of what it holds. The server decides whose it is.
        Value::Personal(personal) => {
            let own = held(prog, &personal.value, said)?;
            return Ok(own.map(|value| Value::Personal(Arc::new(Personal { value, ..(**personal).clone() }))));
        }
        // A person's value read without their key, as a log is read by a tool, was of its kind when the server sealed it.
        Value::Forgotten | Value::Sealed => return Ok(None),
        _ => {}
    }
    let wrong = || Err(mismatch(said, value));
    let fits = |fine: bool| if fine { Ok(None) } else { wrong() };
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
            let Value::Tuple(items) = value else { return wrong() };
            if items.len() != ty.args.len() {
                return wrong();
            }
            return Ok(few(prog, items, said.args())?.map(|own| Value::Tuple(own.into())));
        }
        "Set" => {
            let Value::Set(set) = value else { return wrong() };
            let Some(arg) = said.args().next() else { return Ok(None) };
            let mut own: Option<Vec<Key>> = None;
            for (at, (key, ())) in set.iter().enumerate() {
                if let Some(made) = held(prog, key.value(), arg)?.and_then(Key::of) {
                    own.get_or_insert_with(|| set.iter().map(|(key, ())| key.clone()).collect())[at] = made;
                }
            }
            return Ok(own.map(|keys| Value::Set(set_of(keys))));
        }
        "Map" => {
            let Value::Map(map) = value else { return wrong() };
            let (Some(key), Some(item)) = (said.args().next(), said.args().nth(1)) else { return Ok(None) };
            let mut own: Option<Vec<(Key, Value)>> = None;
            for (at, (was, value)) in map.iter().enumerate() {
                let keyed = held(prog, was.value(), key)?.and_then(Key::of);
                let valued = held(prog, value, item)?;
                if keyed.is_some() || valued.is_some() {
                    let all = own
                        .get_or_insert_with(|| map.iter().map(|(key, value)| (key.clone(), value.clone())).collect());
                    all[at] = (keyed.unwrap_or_else(|| was.clone()), valued.unwrap_or_else(|| value.clone()));
                }
            }
            return Ok(own.map(|entries| Value::Map(map_of(entries))));
        }
        "Text" => return fits(matches!(value, Value::Text(_))),
        "Bool" => return fits(matches!(value, Value::Bool(_))),
        "Id" => return fits(matches!(value, Value::Id(_))),
        "Money" => {
            let Value::Money { currency, .. } = value else { return wrong() };
            // A currency is written in capitals, as `1000 eur` is read, so another spelling is not one of ours.
            return fits(ty.args.first().is_none_or(|arg| arg.name.to_uppercase() == currency.as_str()));
        }
        "List" => {
            let Value::List(items) = value else { return wrong() };
            let Some(arg) = said.args().next() else { return Ok(None) };
            let mut own = Vec::new();
            for (slot, item) in items.rows() {
                if let Some(made) = held(prog, item, arg)? {
                    own.push((slot, made));
                }
            }
            return Ok((!own.is_empty()).then(|| Value::List(items.clone().set_each(own))));
        }
        "Option" => {
            return match value {
                Value::None => Ok(None),
                Value::Some(inner) => match said.args().next() {
                    Some(arg) => Ok(held(prog, inner, arg)?.map(|own| Value::Some(Arc::new(own)))),
                    None => Ok(None),
                },
                _ => wrong(),
            };
        }
        "Result" => {
            return match value {
                Value::Ok(inner) => match said.args().next() {
                    Some(arg) => Ok(held(prog, inner, arg)?.map(|own| Value::Ok(Arc::new(own)))),
                    None => Ok(None),
                },
                Value::Err(inner) => match said.args().nth(1) {
                    Some(arg) => Ok(held(prog, inner, arg)?.map(|own| Value::Err(Arc::new(own)))),
                    None => Ok(None),
                },
                _ => wrong(),
            };
        }
        "secret" => return Ok(None),
        _ => {}
    }
    if let Some(one) = prog.enum_of(&ty.name) {
        let Some((tag, values)) = value.tag().and_then(|(name, values)| Some((one.tag(name)?, values))) else {
            return wrong();
        };
        let own = held_values(prog, tag, values, said.used(&one.kinds))?;
        return Ok(match (own, value) {
            (Some(own), Value::Held(held)) => Some(Value::Held(held.with_values(own.into_iter()))),
            _ => None,
        });
    }
    held_fields(prog, value, said)
}

/// What is wrong with the arguments of a call against the parameters of the effect: how many, and each one's kind. A
/// secret parameter is not among them: the server gives the secret, and a caller never sends it. What the clock
/// delivers was made by this server, a message with its marks; anything else came from `outside`.
#[must_use]
pub fn argument_error(prog: &Program, effect: &str, all: &[Param], args: &[Value], outside: bool) -> Option<String> {
    held_arguments(prog, effect, all, args, outside).err()
}

/// The arguments of a call, held to the parameters of the effect as `argument_error` holds them, and each the
/// program's own: what an effect reads, writes, and logs is what the program would have made.
///
/// # Errors
///
/// What `argument_error` says is wrong with them.
pub fn arguments(
    prog: &Program,
    effect: &str,
    all: &[Param],
    mut args: Vec<Value>,
    outside: bool,
) -> Result<Vec<Value>, String> {
    let own = held_arguments(prog, effect, all, &args, outside)?;
    for (arg, own) in args.iter_mut().zip(own) {
        if let Some(own) = own {
            *arg = own;
        }
    }
    Ok(args)
}

// Each argument of a call held to its parameter: the program's own of it when it is not so already.
fn held_arguments(
    prog: &Program,
    effect: &str,
    all: &[Param],
    args: &[Value],
    outside: bool,
) -> Result<Vec<Option<Value>>, String> {
    let params: Vec<&Param> = all.iter().filter(|param| !param.secret).collect();
    if args.len() != params.len() {
        return Err(format!("{effect} takes {} arguments, {} given", params.len(), args.len()));
    }
    let mut own = Vec::with_capacity(args.len());
    for (param, arg) in params.iter().zip(args) {
        if outside && arg.made_by_server() {
            return Err(format!("{} of {effect} holds a value that only the server makes", param.name));
        }
        if arg.depth() > crate::value::codec::VALUE_DEPTH {
            return Err(format!("{} of {effect} {}", param.name, crate::value::codec::too_deep()));
        }
        match held(prog, arg, Said::new(&param.ty)) {
            Ok(made) => own.push(made),
            Err(wrong) => return Err(format!("{} of {effect} is {wrong}", param.name)),
        }
    }
    Ok(own)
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

/// A value a window sets, held to the kind of the name on its screen: it as the program's own, as `arguments` makes
/// what a call is given.
///
/// # Errors
///
/// What is wrong with it.
pub fn window_value(prog: &Program, value: Value, ty: &Ty) -> Result<Value, String> {
    if value.made_by_server() {
        return Err("a value that only the server makes".into());
    }
    let Some(ty) = type_of(ty, &crate::errors::Span::at(0, 0, None)) else { return Ok(value) };
    if ty.name == "a tag" {
        return match value {
            Value::Tag(_) => Ok(value),
            other => Err(format!("{} where a tag is asked for", other.kind_name())),
        };
    }
    let own = held(prog, &value, Said::new(&ty))?;
    Ok(own.unwrap_or(value))
}

#[cfg(test)]
mod tests {
    use super::{argument_error, arguments, kind_error, window_value};
    use crate::check::compile::compile;
    use crate::check::program::Program;
    use crate::check::types::{Named, Ty, TyKind};
    use crate::errors::Span;
    use crate::syntax::ast::SType;
    use crate::syntax::parser::parse;
    use crate::value::key::Key;
    use crate::value::number::Number;
    use crate::value::{Currency, Held, Rec, Value};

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

    const CRATES: &str = "record Crate {\n  size: Int\n  weight: Int\n}\n\nmigrate Crate 1 -> 2 (size: Int) { Crate { size: size, weight: 0 } }\n\nenum Load { Empty, One(Crate), Two(Crate, Crate) }\n\nrecord Shelf[T] {\n  holds: T\n  spare: Option[T]\n}\n\nmessage Sized(Crate) {\n  allow anyone\n  size\n}\n\nshared crates: List[Crate] = []\n\neffect put(one: Crate, many: List[Crate], maybe: Option[Crate], either: Result[Text, Crate], pair: (Crate, Int), by: Map[Text, Crate], load: Load, shelf: Shelf[Crate], sized: Sized, count: Int) {\n  allow anyone\n}\n";

    // A crate as a window sends it, its fields in the order a window chose, saying this of its record.
    fn sent(weight: i64, says: Option<i64>) -> Value {
        let fields = vec![("weight".into(), Value::Int(weight)), ("size".into(), Value::Int(1))];
        Value::Rec(Rec::new(fields, says.map(|version| ("Crate".into(), version))))
    }

    // The crate the program itself makes of that weight: named, at the version it says, its fields in their order.
    fn own(weight: i64) -> Value {
        let fields = vec![("size".into(), Value::Int(1)), ("weight".into(), Value::Int(weight))];
        Value::Rec(Rec::new(fields, Some(("Crate".into(), 2))))
    }

    #[test]
    fn what_a_call_is_given_is_made_the_programs_own_however_far_in() {
        let prog = compile(parse(CRATES, None).expect("it parses")).expect("it compiles");
        let params = &prog.effect("put").expect("an effect").params;
        let list = |items: Vec<Value>| Value::List(items.into());
        let map = |crate_: Value| {
            Value::Map(crate::value::key::map_of(vec![(Key::of(Value::text("a")).expect("a key"), crate_)]))
        };
        let held = |tag: &str, values: Vec<Value>| Value::Held(Held::new(tag.into(), values.into_iter()));
        let shelf = |holds: Value, spare: Value, says: Option<i64>| {
            let fields = vec![("spare".into(), spare), ("holds".into(), holds)];
            Value::Rec(Rec::new(fields, says.map(|version| ("Shelf".into(), version))))
        };
        let sized = Value::Rec(Rec::new(vec![("size".into(), Value::Int(1))], None));
        // Each crate says another thing of itself: the version before, one that never was, none, and the one of now.
        let given = vec![
            sent(1, Some(1)),
            list(vec![sent(2, None), own(3), sent(4, Some(7))]),
            Value::Some(sent(5, Some(1)).into()),
            Value::Err(sent(6, None).into()),
            Value::Tuple(vec![sent(7, Some(1)), Value::Int(0)].into()),
            map(sent(8, Some(1))),
            held("Two", vec![sent(9, None), sent(10, Some(1))]),
            shelf(sent(11, Some(1)), Value::Some(sent(12, None).into()), None),
            sized.clone(),
            Value::Int(3),
        ];
        let made = arguments(&prog, "put", params, given.clone(), true).expect("each is of its kind");
        let shelf_own = Value::Rec(Rec::new(
            vec![("holds".into(), own(11)), ("spare".into(), Value::Some(own(12).into()))],
            Some(("Shelf".into(), 1)),
        ));
        let wanted = vec![
            own(1),
            list(vec![own(2), own(3), own(4)]),
            Value::Some(own(5).into()),
            Value::Err(own(6).into()),
            Value::Tuple(vec![own(7), Value::Int(0)].into()),
            map(own(8)),
            held("Two", vec![own(9), own(10)]),
            shelf_own,
            // A message is the server's to make, and is left as it is.
            sized,
            Value::Int(3),
        ];
        assert_eq!(made, wanted);
        // What is the program's own already is given back as it is, and nothing of it is made again.
        let again = arguments(&prog, "put", params, made.clone(), true).expect("each is of its kind");
        assert_eq!(again, made);
        let (Value::Rec(before), Value::Rec(after)) = (&made[0], &again[0]) else { panic!("no record") };
        assert!(Rec::ptr_eq(before, after));
        // What is wrong with one of them is said as it was, and a field a record says twice is wrong.
        let mut wrong = given.clone();
        wrong[1] = list(vec![sent(2, None), Value::Int(1)]);
        assert_eq!(
            arguments(&prog, "put", params, wrong, true).err().as_deref(),
            Some("many of put is Int where Crate is asked for")
        );
        let twice =
            vec![("size".into(), Value::Int(1)), ("weight".into(), Value::Int(1)), ("size".into(), Value::Int(9))];
        let mut wrong = given;
        wrong[0] = Value::Rec(Rec::new(twice, Some(("Crate".into(), 2))));
        assert_eq!(
            arguments(&prog, "put", params, wrong, true).err().as_deref(),
            Some("one of put is Crate says size twice")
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
            window_value(&prog, Value::text("x"), &Ty::of(TyKind::Number(Number::Int))).err().as_deref(),
            Some("Text where Int is asked for")
        );
        assert_eq!(
            window_value(&prog, Value::Sealed, &Ty::of(TyKind::Text)).err().as_deref(),
            Some("a value that only the server makes")
        );
        assert_eq!(window_value(&prog, Value::text("x"), &Ty::of(TyKind::Text)), Ok(Value::text("x")));
    }

    #[test]
    fn what_a_window_sets_is_made_the_programs_own() {
        let prog = compile(parse(CRATES, None).expect("it parses")).expect("it compiles");
        let of_crate = Ty::of(TyKind::Rec(Named { name: "Crate".into(), args: Vec::new() }));
        for says in [Some(1), None, Some(2), Some(7)] {
            assert_eq!(window_value(&prog, sent(5, says), &of_crate), Ok(own(5)), "sent saying {says:?}");
        }
        assert_eq!(
            window_value(&prog, Value::Int(5), &of_crate).err().as_deref(),
            Some("Int where Crate is asked for")
        );
    }
}
