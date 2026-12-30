//! `skelpy person <id>`: everything the program holds about one person, as data they can read and take elsewhere
//! (GDPR articles 15 and 20). Their own values, in the state, in the messages that wait to be delivered, and in the log,
//! where what they were before is kept until a forget; each row that names them, with what of it is not a person's; and
//! each call they made, with what it was given. Another person's value in any of these is said to be there, and not what
//! it is. Read from the log and its keys, so it is what the server would hold after a restart; and from the log of each
//! node, in a folder that holds those of several, as that of a server on several cores does: an event is then said with
//! its node, which numbers its own.

use crate::End;
use crate::args::Parsed;
use crate::operate::{id_from_hex, logs_of};
use crate::site::Site;
use skelpy_core::check::program::Program;
use skelpy_core::log::event::{Event, Logged, in_time};
use skelpy_core::log::items::{is_item_patch, parts};
use skelpy_core::syntax::show::written_name;
use skelpy_core::value::Value;
use skelpy_core::value::json::{Json, Private, json_of};
use skelpy_core::value::personal::is_of;
use skelpy_core::zones::iso_instant;
use skelpy_runtime::world::World;
use std::path::Path;

// What one log gives of a person: its world, as read from it, the calls they made in it, and its events that hold a value
// of theirs; by the name of its node, where the folder holds the logs of several.
struct Of {
    node: Option<String>,
    world: World,
    calls: Vec<Event>,
    held: Vec<Event>,
}

// Everything a program holds about one person, as JSON, in the logs of its server, each of which holds the rows of its
// node.
fn export_person(prog: &Program, logs: &[Of], id: &Value) -> Json {
    let held = |where_: String, value: &Value| {
        Json::Object(vec![("where".into(), Json::Text(where_)), ("value".into(), json(value, id))])
    };
    let (mut values, mut rows, mut waits) = (Vec::new(), Vec::new(), Vec::new());
    for Of { world, .. } in logs {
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
        waits.extend(world.waiting().iter().filter(|job| holds(job, id)).map(|job| waiting(job, id)));
    }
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
    let held_in: Vec<Logged<'_>> = logs.iter().map(|of| (of.node.as_deref(), of.held.as_slice())).collect();
    let called: Vec<Logged<'_>> = logs.iter().map(|of| (of.node.as_deref(), of.calls.as_slice())).collect();
    let history = in_time(&held_in).into_iter().flat_map(|(node, event)| earlier(node, event, id, &now)).collect();
    let theirs = in_time(&called).into_iter().filter(|(_, event)| event.caller == *id);
    let calls = theirs.map(|(node, event)| call(prog, node, event, id)).collect();
    // A person is forgotten once a log says so, and each that has not is said among who has not deleted them yet.
    let forgot = |node: &str| logs.iter().any(|of| of.node.as_deref() == Some(node) && of.world.forgotten(id));
    let mut erasing: Vec<String> = Vec::new();
    for other in logs.iter().flat_map(|of| of.world.erasing(id)) {
        if !erasing.contains(&other) && !other.strip_prefix("node ").is_some_and(forgot) {
            erasing.push(other);
        }
    }
    Json::Object(vec![
        ("person".into(), Json::Text(id.key())),
        ("forgotten".into(), Json::Bool(logs.iter().any(|of| of.world.forgotten(id)))),
        ("erasing".into(), Json::List(erasing.into_iter().map(Json::Text).collect())),
        ("values".into(), Json::List(values)),
        ("waiting".into(), Json::List(waits)),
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

// An event as an export says it: its number, as a text, and its node's name where the logs are of several.
fn said(node: Option<&str>, event: &Event) -> Vec<(String, Json)> {
    let seq = ("seq".to_string(), Json::Text(event.seq.to_string()));
    let node = node.map(|node| ("node".to_string(), Json::Text(node.to_string())));
    [seq].into_iter().chain(node).chain([("time".to_string(), Json::Text(iso_instant(event.time)))]).collect()
}

// What an event of the log holds of the person's: each value it wrote that is not what the state holds now, and, of a
// call someone else made, what it was given, gave back, was answered, and sent.
fn earlier(node: Option<&str>, event: &Event, id: &Value, now: &[(String, Json)]) -> Vec<Json> {
    let mut out: Vec<(String, Json)> = Vec::new();
    if let Value::Rec(writes) = &event.writes {
        for (name, written) in writes.iter() {
            if let Some(Value::List(rows)) = written.field("rows") {
                for row in rows.iter() {
                    let where_ = format!("{name}[{}]", row.field("id").map_or_else(String::new, Value::key));
                    out.extend(row.field("after").filter(|row| holds(row, id)).map(|row| (where_, json(row, id))));
                }
            } else if is_item_patch(written) {
                // Of a list written by its items, each item it put there.
                for (_, _, after) in parts(written) {
                    let theirs = after.iter().filter(|item| holds(item, id));
                    out.extend(theirs.map(|item| (name.to_string(), json(item, id))));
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
            let held = [("where".to_string(), Json::Text(where_)), ("value".to_string(), value)];
            Json::Object(said(node, event).into_iter().chain(held).collect())
        })
        .collect()
}

// A call a person made, with what it was given by the names of its parameters: a secret is not given by the caller.
fn call(prog: &Program, node: Option<&str>, event: &Event, id: &Value) -> Json {
    let named = prog.renames.name(&event.name);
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
    let called =
        [("effect".to_string(), Json::Text(event.name.clone())), ("args".to_string(), Json::Object(given.collect()))];
    Json::Object(said(node, event).into_iter().chain(called).collect())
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
        Value::Personal(own) if own.subject == *id => Private::Open,
        Value::Forgotten => Private::Said("forgotten"),
        Value::Locked(locked) if locked.subject == *id => Private::Said("sealed, and its key is gone"),
        Value::Personal(shared) if is_of(&shared.subject, id) => Private::Said("a value of several people"),
        _ => Private::Said("another person's value"),
    })
}

/// Runs `skelpy person`.
pub fn run(site: &Site, args: &Parsed) -> Result<End, End> {
    let id = id_from_hex(&args.pos[0]).map_err(End::Failed)?;
    site.has_log()?;
    // Read as the server would read it after a restart, with the keys that open the person's values: of the events
    // before its last checkpoint, only those the person called are read.
    let (_, found) = logs_of(Path::new(&site.log)).map_err(End::Failed)?;
    let mut logs = Vec::new();
    for (node, log) in found {
        let world = World::looking_up(&site.prog, &log).map_err(|why| End::Failed(why.join("\n")))?;
        let calls = world.calls_of(&id).map_err(End::Failed)?;
        let held = world.events_with(&id).map_err(End::Failed)?;
        logs.push(Of { node, world, calls, held });
    }
    println!("{}", export_person(&site.prog, &logs, &id).pretty());
    Ok(End::Code(0))
}
