//! `skelpy person <id>`: everything the program holds about one person, as data they can read and take elsewhere
//! (GDPR articles 15 and 20). Their own values, wherever they are; each row that names them, with what of it is not a
//! person's; and each call they made, with what it was given. Another person's value in any of these is said to be
//! there, and not what it is. Read from the log and its keys, so it is what the server would hold after a restart.

use crate::End;
use crate::args::Parsed;
use crate::check::{compiled, entry_of};
use crate::operate::id_from_hex;
use skelpy_core::check::program::Program;
use skelpy_core::log::event::Event;
use skelpy_core::value::Value;
use skelpy_core::value::json::{Json, json_of};
use skelpy_core::zones::iso_instant;
use skelpy_runtime::world::World;
use std::path::Path;
use std::sync::Arc;

/// Everything a program holds about one person, as JSON.
#[must_use]
pub fn export_person(prog: &Program, world: &World, events: &[Event], id: &Value) -> Json {
    let held = |where_: String, value: &Value| {
        Json::Object(vec![("where".into(), Json::Text(where_)), ("value".into(), json(value, id))])
    };
    let (mut values, mut rows) = (Vec::new(), Vec::new());
    for name in prog.shared.keys() {
        let Some(value) = world.read(name) else { continue };
        if let Value::List(items) = value
            && items.iter().all(|row| matches!(row, Value::Rec(_)))
        {
            for row in items.iter() {
                let where_ = match row.field("id") {
                    Some(key) => format!("{name}[{}]", key.key()),
                    None => name.to_string(),
                };
                if holds(row, id) {
                    values.push(held(where_, row));
                } else if names(row, id) {
                    rows.push(held(where_, row));
                }
            }
            continue;
        }
        if holds(value, id) {
            values.push(held(name.to_string(), value));
        }
    }
    let calls = events.iter().filter(|event| event.caller == *id).map(|event| call(prog, event, id)).collect();
    Json::Object(vec![
        ("person".into(), Json::Text(id.key())),
        ("forgotten".into(), Json::Bool(world.forgotten(id))),
        ("values".into(), Json::List(values)),
        ("rows".into(), Json::List(rows)),
        ("calls".into(), Json::List(calls)),
    ])
}

// A call a person made, with what it was given by the names of its parameters: a secret is not given by the caller.
fn call(prog: &Program, event: &Event, id: &Value) -> Json {
    let named = prog.renames.get(&event.name).map_or(event.name.as_str(), String::as_str);
    let params: Vec<&str> = prog
        .effect(named)
        .map(|effect| effect.params.iter().filter(|param| !param.secret).map(|param| param.name.as_str()).collect())
        .unwrap_or_default();
    let given =
        event.args.items().iter().enumerate().map(|(at, arg)| {
            (params.get(at).map_or_else(|| at.to_string(), |name| (*name).to_string()), json(arg, id))
        });
    Json::Object(vec![
        ("seq".into(), Json::Text(event.seq.to_string())),
        ("time".into(), Json::Text(iso_instant(event.time))),
        ("effect".into(), Json::Text(event.name.clone())),
        ("args".into(), Json::Object(given.collect())),
    ])
}

// Whether a value holds a value of this person's.
fn holds(value: &Value, id: &Value) -> bool {
    match value {
        Value::Personal(personal) => personal.subject == *id || holds(&personal.value, id),
        Value::Locked(locked) => locked.subject == *id,
        Value::Rec(rec) => rec.iter().any(|(_, inner)| holds(inner, id)),
        Value::List(items) => items.iter().any(|inner| holds(inner, id)),
        Value::Some(inner) => holds(inner, id),
        _ => false,
    }
}

// Whether a value names this person by their Id, a row whose owner they are.
fn names(value: &Value, id: &Value) -> bool {
    match value {
        Value::Id(_) => value == id,
        Value::Rec(rec) => rec.iter().any(|(_, inner)| names(inner, id)),
        Value::List(items) => items.iter().any(|inner| names(inner, id)),
        Value::Some(inner) => names(inner, id),
        Value::Personal(personal) => names(&personal.value, id),
        _ => false,
    }
}

// A value as JSON: a person's own as it is, another person's said to be there and not what it is.
fn json(value: &Value, id: &Value) -> Json {
    json_of(value, &mut |personal| match personal {
        Value::Personal(own) if own.subject == *id => json(&own.value, id),
        Value::Locked(locked) if locked.subject == *id => Json::Text("sealed, and its key is gone".into()),
        _ => Json::Text("another person's value".into()),
    })
}

/// Runs `skelpy person`.
pub fn run(args: &Parsed) -> End {
    let id = match id_from_hex(&args.pos[0]) {
        Ok(id) => id,
        Err(why) => return End::Failed(why),
    };
    let file = match entry_of(&args.pos[1]) {
        Ok(file) => file,
        Err(why) => return End::Failed(why),
    };
    let prog = match compiled(&file, false) {
        Ok(prog) => Arc::new(prog),
        Err(end) => return end,
    };
    // Read as the server would read it after a restart, with the keys that open the person's values: of the events
    // before its last checkpoint, only those the person called are read.
    let log = format!("{file}.log");
    let world = if Path::new(&log).exists() {
        match World::looking_up(&prog, Path::new(&log)) {
            Ok(world) => world,
            Err(why) => return End::Failed(why.join("\n")),
        }
    } else {
        World::new(prog.clone(), skelpy_runtime::world::Ids::Random)
    };
    let events = match world.calls_of(&id) {
        Ok(events) => events,
        Err(why) => return End::Failed(why),
    };
    println!("{}", export_person(&prog, &world, &events, &id).pretty());
    End::Code(0)
}
