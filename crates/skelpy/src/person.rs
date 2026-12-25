//! `skelpy person <id>`: everything the program holds about one person, as data they can read and take elsewhere
//! (GDPR articles 15 and 20). Their own values, in the state, in the messages that wait to be delivered, and in the log,
//! where what they were before is kept until a forget; each row that names them, with what of it is not a person's; and
//! each call they made, with what it was given. Another person's value in any of these is said to be there, and not what
//! it is. Read from the log and its keys, so it is what the server would hold after a restart.

use crate::End;
use crate::args::Parsed;
use crate::check::{compiled, entry_of};
use crate::operate::id_from_hex;
use skelpy_core::check::program::Program;
use skelpy_core::log::event::Event;
use skelpy_core::syntax::show::written_name;
use skelpy_core::value::Value;
use skelpy_core::value::json::{Json, json_of};
use skelpy_core::value::personal::is_of;
use skelpy_core::zones::iso_instant;
use skelpy_runtime::world::World;
use std::path::Path;
use std::sync::Arc;

/// Everything a program holds about one person, as JSON: `events` are the calls they made, and `held` the events that hold
/// a value of theirs.
#[must_use]
pub fn export_person(prog: &Program, world: &World, events: &[Event], held_in: &[Event], id: &Value) -> Json {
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
    let waiting = world.waiting().iter().filter(|job| holds(job, id)).map(|job| waiting(job, id)).collect();
    let now: Vec<(String, Json)> = values
        .iter()
        .filter_map(|one| match one {
            Json::Object(fields) => match (&fields[0].1, &fields[1].1) {
                (Json::Text(where_), value) => Some((where_.clone(), value.clone())),
                _ => None,
            },
            _ => None,
        })
        .collect();
    let history = held_in.iter().flat_map(|event| earlier(event, id, &now)).collect();
    let calls = events.iter().filter(|event| event.caller == *id).map(|event| call(prog, event, id)).collect();
    Json::Object(vec![
        ("person".into(), Json::Text(id.key())),
        ("forgotten".into(), Json::Bool(world.forgotten(id))),
        ("erasing".into(), Json::List(world.erasing(id).into_iter().map(Json::Text).collect())),
        ("values".into(), Json::List(values)),
        ("waiting".into(), Json::List(waiting)),
        ("history".into(), Json::List(history)),
        ("rows".into(), Json::List(rows)),
        ("calls".into(), Json::List(calls)),
    ])
}

// A message or a job that waits with something of the person's: the effect it goes to, when, and what it carries.
fn waiting(job: &Value, id: &Value) -> Json {
    let text = |name: &str| match job.field(name) {
        Some(Value::Text(text)) => text.to_string(),
        _ => String::new(),
    };
    let at = if let Some(Value::Int(at)) = job.field("at") { *at } else { 0 };
    let carried = ["args", "elseArgs", "thenArgs"]
        .into_iter()
        .filter_map(|name| job.field(name))
        .flat_map(|args| args.items().iter().filter(|arg| holds(arg, id)).map(|arg| json(arg, id)).collect::<Vec<_>>());
    Json::Object(vec![
        ("effect".into(), Json::Text(text("name"))),
        ("due".into(), Json::Text(iso_instant(at))),
        ("values".into(), Json::List(carried.collect())),
    ])
}

// What an event of the log holds of the person's: each value it wrote that is not what the state holds now, and, of a
// call someone else made, what it was given, gave back, was answered, and sent.
fn earlier(event: &Event, id: &Value, now: &[(String, Json)]) -> Vec<Json> {
    let mut out: Vec<(String, Json)> = Vec::new();
    if let Value::Rec(writes) = &event.writes {
        for (name, written) in writes.iter() {
            if let Some(Value::List(rows)) = written.field("rows") {
                for row in rows.iter() {
                    let where_ = format!("{name}[{}]", row.field("id").map_or_else(String::new, Value::key));
                    out.extend(row.field("after").filter(|row| holds(row, id)).map(|row| (where_, json(row, id))));
                }
            } else {
                let after = written.field("after").unwrap_or(written);
                out.extend(holds(after, id).then(|| (name.to_string(), json(after, id))));
            }
        }
    }
    out.retain(|one| !now.contains(one));
    let sent: Vec<Value> = event.schedule.items().iter().filter_map(|op| op.field("args").cloned()).collect();
    if event.caller != *id {
        for (what, part) in [("was given", &event.args), ("gave back", &event.result), ("was answered", &event.answers)]
        {
            out.extend(holds(part, id).then(|| (format!("what {} {what}", event.name), json(part, id))));
        }
    }
    out.extend(
        sent.iter().filter(|args| holds(args, id)).map(|args| (format!("what {} sent", event.name), json(args, id))),
    );
    out.into_iter()
        .map(|(where_, value)| {
            Json::Object(vec![
                ("seq".into(), Json::Text(event.seq.to_string())),
                ("time".into(), Json::Text(iso_instant(event.time))),
                ("where".into(), Json::Text(where_)),
                ("value".into(), value),
            ])
        })
        .collect()
}

// A call a person made, with what it was given by the names of its parameters: a secret is not given by the caller.
fn call(prog: &Program, event: &Event, id: &Value) -> Json {
    let named = prog.renames.get(&event.name).map_or(event.name.as_str(), String::as_str);
    let params: Vec<&str> = prog
        .effect(named)
        .map(|effect| {
            effect.params.iter().filter(|param| !param.secret).map(|param| written_name(&param.name)).collect()
        })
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
    value.any(&|held| match held {
        Value::Personal(personal) => is_of(&personal.subject, id),
        Value::Locked(locked) => is_of(&locked.subject, id),
        _ => false,
    })
}

// Whether a value names this person by their Id, a row whose owner they are.
fn names(value: &Value, id: &Value) -> bool {
    value.any(&|held| held == id)
}

// A value as JSON: a person's own as it is, another person's said to be there and not what it is, and so one that may
// hold what is several people's.
fn json(value: &Value, id: &Value) -> Json {
    json_of(value, &mut |personal| match personal {
        Value::Personal(own) if own.subject == *id => json(&own.value, id),
        Value::Locked(locked) if locked.subject == *id => Json::Text("sealed, and its key is gone".into()),
        Value::Personal(shared) if is_of(&shared.subject, id) => Json::Text("a value of several people".into()),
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
    let held = match world.events_with(&id) {
        Ok(held) => held,
        Err(why) => return End::Failed(why),
    };
    println!("{}", export_person(&prog, &world, &events, &held, &id).pretty());
    End::Code(0)
}
