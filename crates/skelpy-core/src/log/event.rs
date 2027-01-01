//! An event of the log (docs/spec/log.md, "An event"), the messages it sends and the jobs it leaves waiting, read from
//! its value and written back to one.

use super::earlier::as_before;
use crate::hash::sha256_hex;
use crate::value::codec::{self, Seals, TooLong, encode_list};
use crate::value::{Rec, Value};
use std::sync::Arc;

/// The newest format of the log this build reads and writes: 1, a log of 0.2.0, which says none; 2, the people of the
/// devices, the ids of calls, and the tokens hashed; 3, the salt; 4, each person's value sealed with their key, kept
/// apart; 5, the archive of a store, sealed by its chain; 6, the numbers of the kinds besides `Int`.
pub const LOG_FORMAT: i64 = 6;

/// The format of a log that has an archive and no number of a kind besides `Int`.
pub const ARCHIVE_FORMAT: i64 = 5;

/// The format of a log that has neither, which this build writes as it was written before there were.
pub const STORE_FORMAT: i64 = 4;

/// What the key of a gate's call of an event that took a message begins with.
pub const CROSS: &str = "cross\0";

/// A text field of a value; empty when it has none.
#[must_use]
pub fn text_of<'v>(value: &'v Value, name: &str) -> &'v str {
    match value.field(name) {
        Some(Value::Text(text)) => text,
        _ => "",
    }
}

/// A number field of a value; 0 when it has none.
#[must_use]
pub fn int_of(value: &Value, name: &str) -> i64 {
    match value.field(name) {
        Some(Value::Int(n)) => *n,
        _ => 0,
    }
}

/// The items of a list field; none when it is not a list.
#[must_use]
pub fn list_of(value: Option<&Value>) -> Vec<Value> {
    value.map_or_else(Vec::new, |value| value.items().to_vec())
}

/// A record of fields, in the order of their names.
#[must_use]
pub fn record(fields: Vec<(&str, Value)>) -> Value {
    Value::Rec(Rec::named(fields))
}

/// A record of the log with a field given a value, in the place of the one it had, its fields in the order of their
/// names.
#[must_use]
pub fn set_field(value: &Value, name: &str, item: Value) -> Value {
    let Value::Rec(rec) = value else { return value.clone() };
    let mut fields: Vec<(Arc<str>, Value)> = rec.fields().into_iter().filter(|(held, _)| **held != *name).collect();
    fields.push((name.into(), item));
    Value::Rec(Rec::sorted_as(fields, rec.ty().clone()))
}

fn list(items: Vec<Value>) -> Value {
    Value::List(items.into())
}

/// Whether two lists of arguments are the same: a person's value is what it is and whose, however long each is kept.
#[must_use]
pub fn same_args(a: &[Value], b: &[Value]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|pair| match pair {
            (Value::Personal(a), Value::Personal(b)) => a.subject == b.subject && a.value == b.value,
            (a, b) => a == b,
        })
}

/// The key of the message an event took, from the key of its gate's call; empty when it took none.
#[must_use]
pub fn carried_key(gate: &str) -> &str {
    let Some(body) = gate.strip_prefix(CROSS) else { return "" };
    body.split('\0').next().unwrap_or(body)
}

/// The hash of the arguments of the message of another log an event took, from the key of its gate's call, which says
/// the key, the message's intention and place there, and the hash; none of one of this log's own, or written before the
/// hash was kept.
#[must_use]
pub fn carried_hash(gate: &str) -> Option<&str> {
    gate.strip_prefix(CROSS)?.split('\0').nth(3)
}

/// A call, by who made it and the id its window gave it.
#[must_use]
pub fn call_key(caller: &Value, call: &str) -> String {
    format!("{}\0{call}", caller.key())
}

/// The log a server reads events of, each a slice in its order: by the name of its node where the server holds the logs
/// of several, as one on several cores does, and by none where it holds one.
pub type Logged<'a> = (Option<&'a str>, &'a [Event]);

/// The events of the logs a server holds in the order of their times, each with the node whose log it is of. Those of
/// one log stay in its order, and of those of one moment the first is of the log named first.
#[must_use]
pub fn in_time<'a>(logs: &[Logged<'a>]) -> Vec<(Option<&'a str>, &'a Event)> {
    let mut next = vec![0usize; logs.len()];
    let mut out = Vec::with_capacity(logs.iter().map(|(_, events)| events.len()).sum());
    loop {
        let waits = (0..logs.len()).filter(|at| next[*at] < logs[*at].1.len());
        let Some(at) = waits.min_by_key(|at| logs[*at].1[next[*at]].time) else { return out };
        out.push((logs[at].0, &logs[at].1[next[at]]));
        next[at] += 1;
    }
}

/// An event as it is said: `#12` by its number, and `core-2 #12` where its server holds the logs of several nodes, each
/// with numbers of its own.
#[must_use]
pub fn event_said(node: Option<&str>, seq: i64) -> String {
    match node {
        Some(node) => format!("{node} #{seq}"),
        None => format!("#{seq}"),
    }
}

/// An event.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// Its number.
    pub seq: i64,
    /// When it was committed, in milliseconds since 1970.
    pub time: i64,
    /// Who called.
    pub caller: Value,
    /// The effect called, or what the clock did.
    pub name: String,
    /// Its arguments.
    pub args: Value,
    /// What it gave back.
    pub result: Value,
    /// The replicas it read that may be old.
    pub reads: Value,
    /// What it changed.
    pub writes: Value,
    /// The version of each record when it was written, by its name, as an event of a format before 6 gives them: a row
    /// says its own.
    pub schema: Arc<Vec<(String, i64)>>,
    /// What it sends.
    pub schedule: Value,
    /// The key of a gate's call, or of the message it took.
    pub gate_key: String,
    /// What `declassify` let out.
    pub declassify: Value,
    /// The next identity to hand out after it; -1 in an event written before it was kept.
    pub next: i64,
    /// The id the window gave the call; empty when there is none.
    pub call: String,
    /// What came back from the systems the effect asked before it wrote, in the order it asked, a list of
    /// `{from, answer}`; none when it asked nothing.
    pub answers: Value,
}

impl Event {
    /// Each value it holds changed, as what is a person's in it is cleared: what it was given, gave back, wrote, sends,
    /// and let out, and what other systems answered it.
    pub fn change(&mut self, change: &impl Fn(&Value) -> Value) {
        let values = [&mut self.writes, &mut self.args, &mut self.result, &mut self.declassify];
        for value in values.into_iter().chain([&mut self.schedule, &mut self.answers]) {
            *value = change(value);
        }
    }
}

/// An event read back from its value. Of two fields with one name the first is the one read.
#[must_use]
pub fn event_from(value: &Value) -> Event {
    let mut event = Event {
        seq: 0,
        time: 0,
        caller: Value::None,
        name: String::new(),
        args: list(Vec::new()),
        result: Value::None,
        reads: list(Vec::new()),
        writes: record(Vec::new()),
        schema: Arc::default(),
        schedule: list(Vec::new()),
        gate_key: String::new(),
        declassify: Value::None,
        next: -1,
        call: String::new(),
        answers: Value::None,
    };
    let empty = Rec::empty();
    let fields = match value {
        Value::Rec(rec) => rec,
        _ => &empty,
    };
    let mut schema: Option<&Value> = None;
    for (key, item) in fields.iter().rev() {
        match (&**key, item) {
            ("seq", Value::Int(n)) => event.seq = *n,
            ("time", Value::Int(n)) => event.time = *n,
            ("caller", _) => event.caller = item.clone(),
            ("name", Value::Text(text)) => event.name = text.to_string(),
            ("args", _) => event.args = item.clone(),
            ("result", _) => event.result = item.clone(),
            ("reads", _) => event.reads = item.clone(),
            ("writes", _) => event.writes = item.clone(),
            ("schema", _) => schema = Some(item),
            ("schedule", _) => event.schedule = item.clone(),
            ("gate", Value::Text(text)) => event.gate_key = text.to_string(),
            ("declassify", _) => event.declassify = item.clone(),
            ("next", Value::Int(n)) => event.next = *n,
            ("call", Value::Text(text)) => event.call = text.to_string(),
            ("answers", _) => event.answers = item.clone(),
            _ => {}
        }
    }
    if let Some(Value::Rec(schema)) = schema {
        let mut read: Vec<(String, i64)> = Vec::new();
        for (table, version) in schema.iter() {
            if let Value::Int(version) = version {
                // A name given twice holds what it was given last, as an object of JavaScript does.
                match read.iter_mut().find(|(known, _)| **known == **table) {
                    Some(held) => held.1 = *version,
                    None => read.push((table.to_string(), *version)),
                }
            }
        }
        event.schema = Arc::new(read);
    }
    event
}

// What a field of an event holds, as it is written.
enum Part<'e> {
    Int(i64),
    Text(&'e str),
    Held(&'e Value),
    Schema(&'e [(String, i64)]),
}

// The fields an event is written with, in the order of their names: a field that holds nothing is left out, and read
// back as nothing.
fn parts(event: &Event) -> impl Iterator<Item = (&'static str, Part<'_>)> {
    // What a call gave back may be an empty list, which is not nothing.
    fn held<'e>(name: &'static str, value: &'e Value) -> Option<(&'static str, Part<'e>)> {
        let nothing = match value {
            Value::None => true,
            Value::List(items) => name != "result" && items.is_empty(),
            Value::Rec(rec) => name != "result" && rec.is_empty(),
            _ => false,
        };
        (!nothing).then_some((name, Part::Held(value)))
    }
    fn text<'e>(name: &'static str, text: &'e str) -> Option<(&'static str, Part<'e>)> {
        (!text.is_empty()).then_some((name, Part::Text(text)))
    }
    [
        held("answers", &event.answers),
        held("args", &event.args),
        text("call", &event.call),
        Some(("caller", Part::Held(&event.caller))),
        held("declassify", &event.declassify),
        text("gate", &event.gate_key),
        Some(("name", Part::Text(&event.name))),
        Some(("next", Part::Int(event.next))),
        held("reads", &event.reads),
        held("result", &event.result),
        held("schedule", &event.schedule),
        (!event.schema.is_empty()).then(|| ("schema", Part::Schema(&event.schema))),
        Some(("seq", Part::Int(event.seq))),
        Some(("time", Part::Int(event.time))),
        held("writes", &event.writes),
    ]
    .into_iter()
    .flatten()
}

// The versions of the records an event was written with, as it holds them.
fn schema_value(schema: &[(String, i64)]) -> Value {
    let versions = schema.iter().map(|(name, version)| (name.as_str().into(), Value::Int(*version)));
    Value::Rec(Rec::sorted(versions.collect()))
}

/// The value an event is written as: a field that holds nothing is left out, and read back as nothing.
#[must_use]
pub fn event_value(event: &Event) -> Value {
    let value = |part| match part {
        Part::Int(number) => Value::Int(number),
        Part::Text(text) => Value::text(text),
        Part::Held(value) => value.clone(),
        Part::Schema(schema) => schema_value(schema),
    };
    record(parts(event).map(|(name, part)| (name, value(part))).collect())
}

/// The bytes of the value an event is written as, after what a buffer holds, each person's value in it as `seals`
/// gives it: the same bytes as those of `event_value` with each of them put in its place, without that value or
/// the other being made.
///
/// # Errors
///
/// When the event has no bytes, as a value has none (`codec::encode`); the buffer then holds what was written before.
pub fn event_into(event: &Event, out: &mut Vec<u8>, seals: &mut dyn Seals) -> Result<(), TooLong> {
    codec::rec_into(parts(event).count(), out)?;
    for (name, part) in parts(event) {
        match part {
            Part::Int(number) => codec::field_into(name, &Value::Int(number), out, seals)?,
            Part::Text(text) => codec::text_field_into(name, text, out)?,
            Part::Held(value) => codec::field_into(name, value, out, seals)?,
            Part::Schema(schema) => codec::field_into(name, &schema_value(schema), out, seals)?,
        }
    }
    Ok(())
}

/// What an event holds of a name it wrote: the rows or the entries a patch says it changed, or the value whole, before
/// and after. The first patch the log holds of a name says the value it is a patch of, `from`, so what the log holds
/// does not change with the start the program gives the name.
#[must_use]
pub fn logged_write(patch: Option<&Value>, before: &Value, after: &Value, first: bool) -> Value {
    match patch {
        Some(patch) if first => set_field(patch, "from", before.clone()),
        Some(patch) => patch.clone(),
        None => record(vec![("before", before.clone()), ("after", after.clone())]),
    }
}

/// The hash of the arguments of a message, which tells two messages with one key apart: the SHA-256, as hex, of the
/// bytes of the list of them, each person's value in them as `seal` gives it, what it holds of another's sealed first.
///
/// # Panics
/// Never: a list of values has bytes, its length within 32 bits for what a message carries.
#[must_use]
pub fn args_hash(args: &[Value], seal: Option<&dyn Fn(&Value) -> Value>) -> String {
    fn canonical(value: Value, seal: Option<&dyn Fn(&Value) -> Value>) -> Value {
        match (&value, seal) {
            (Value::Personal(_), Some(of)) => of(&value.clone().map_children(&mut |child| canonical(child, seal))),
            (Value::Time(at), _) => Value::Int(*at),
            _ => value.map_children(&mut |child| canonical(child, seal)),
        }
    }
    // Arguments that hold no person's value are their own canonical form, hashed as they are, but for their times.
    let personal = |arg: &Value| arg.any(&|item| matches!(item, Value::Personal(_)));
    let bytes = match seal {
        Some(_) if args.iter().any(personal) => {
            let canonical: Vec<Value> = args.iter().map(|arg| canonical(arg.clone(), seal)).collect();
            encode_list(&canonical)
        }
        _ if args.iter().any(|arg| arg.any(&|item| matches!(item, Value::Time(_) | Value::Some(_)))) => {
            encode_list(&args.iter().map(|arg| as_before(arg).unwrap_or_else(|| arg.clone())).collect::<Vec<_>>())
        }
        _ => encode_list(args),
    };
    sha256_hex(bytes.expect("arguments have bytes"))
}

/// The mark of a message sent again under its key with other arguments.
#[must_use]
pub fn conflict_mark(key: &str, hash: &str) -> String {
    format!("~{hash}:{key}")
}

/// A message an event sent, waiting to be delivered.
#[derive(Clone, Debug, PartialEq)]
pub struct Crossing {
    /// The event that sent it.
    pub intent: i64,
    /// Its place among what that event sent.
    pub ord: i64,
    /// The effect that sent it.
    pub source: String,
    /// Its caller's hex.
    pub caller_key: String,
    /// The log that sent it.
    pub from: String,
    /// The effect it calls.
    pub name: String,
    /// Its arguments.
    pub args: Vec<Value>,
    /// Its key.
    pub key: String,
    /// Its `else`.
    pub else_name: String,
    /// The arguments of its `else`.
    pub else_args: Vec<Value>,
    /// Whether it is done once it is refused, as `else nothing` says.
    pub settles: bool,
    /// When it is due.
    pub at: i64,
    /// The hash of its arguments.
    pub hash: String,
    /// What it is: a message to an effect, `forget`, `signout`, `exec`, a write to a database, or `then`.
    pub kind: String,
    /// The effect that runs when it was taken, or the write done.
    pub then_name: String,
    /// Its arguments.
    pub then_args: Vec<Value>,
    /// A write to a database: the connection and the statement.
    pub exec: Option<(String, String)>,
    /// The organisation it runs in.
    pub tenant: Option<Value>,
    /// The node of a cluster a forget or a sign-out is for.
    pub node: Option<String>,
}

/// What an ask of a service to delete a person is named after its connection, `crm.forget`, where a write to a database
/// is `ledger.exec`.
pub const ERASE: &str = ".forget";

impl Crossing {
    /// The service this asks to delete a person, when that is what it asks.
    #[must_use]
    pub fn erases(&self) -> Option<&str> {
        let (service, _) = self.exec.as_ref()?;
        (self.name.strip_prefix(service.as_str()) == Some(ERASE)).then_some(service)
    }

    /// Whether another node of a cluster does it and no effect: a person forgotten there, or their devices signed out.
    /// Each node does its own, whatever the others do.
    #[must_use]
    pub fn for_node(&self) -> bool {
        is_for_node(&self.kind)
    }
}

/// Whether an operation of a schedule, or a message of its kind, is for a node of a cluster and not for an effect.
#[must_use]
pub fn is_for_node(kind: &str) -> bool {
    matches!(kind, "forget" | "signout")
}

/// A message as an event's operation of its schedule says it, sent as its `ord`th.
#[must_use]
pub fn crossing_from(event: &Event, op: &Value, ord: i64) -> Crossing {
    let args = list_of(op.field("args"));
    let hash = match text_of(op, "hash") {
        "" => args_hash(&args, None),
        hash => hash.to_string(),
    };
    let db = text_of(op, "db");
    let kind = match text_of(op, "op") {
        kind if is_for_node(kind) => kind,
        _ if !db.is_empty() => "exec",
        "then" => "then",
        _ => "",
    };
    Crossing {
        intent: event.seq,
        ord,
        source: event.name.clone(),
        caller_key: event.caller.key(),
        from: text_of(op, "from").to_string(),
        name: text_of(op, "name").to_string(),
        args,
        key: text_of(op, "key").to_string(),
        else_name: text_of(op, "undo").to_string(),
        else_args: list_of(op.field("undoArgs")),
        settles: op.field("settles") == Some(&Value::Bool(true)),
        at: int_of(op, "at"),
        hash,
        kind: kind.to_string(),
        then_name: text_of(op, "then").to_string(),
        then_args: list_of(op.field("thenArgs")),
        exec: (!db.is_empty()).then(|| (db.to_string(), text_of(op, "sql").to_string())),
        tenant: op.field("tenant").cloned(),
        node: Some(text_of(op, "node")).filter(|node| !node.is_empty()).map(str::to_string),
    }
}

/// A message as a value: in a checkpoint, and from one node of a cluster to another.
#[must_use]
pub fn crossing_value(crossing: &Crossing) -> Value {
    let mut fields = vec![
        ("intent", Value::Int(crossing.intent)),
        ("ord", Value::Int(crossing.ord)),
        ("source", Value::text(crossing.source.as_str())),
        ("callerKey", Value::text(crossing.caller_key.as_str())),
        ("from", Value::text(crossing.from.as_str())),
        ("name", Value::text(crossing.name.as_str())),
        ("args", list(crossing.args.clone())),
        ("key", Value::text(crossing.key.as_str())),
        ("elseName", Value::text(crossing.else_name.as_str())),
        ("elseArgs", list(crossing.else_args.clone())),
        ("at", Value::Int(crossing.at)),
        ("hash", Value::text(crossing.hash.as_str())),
        ("kind", Value::text(crossing.kind.as_str())),
        ("thenName", Value::text(crossing.then_name.as_str())),
        ("thenArgs", list(crossing.then_args.clone())),
    ];
    if crossing.settles {
        fields.push(("settles", Value::Bool(true)));
    }
    if let Some((db, sql)) = &crossing.exec {
        fields.push(("db", Value::text(db.as_str())));
        fields.push(("sql", Value::text(sql.as_str())));
    }
    if let Some(tenant) = &crossing.tenant {
        fields.push(("tenant", tenant.clone()));
    }
    if let Some(node) = &crossing.node {
        fields.push(("node", Value::text(node.as_str())));
    }
    record(fields)
}

/// A message read back from its value.
#[must_use]
pub fn crossing_of(value: &Value) -> Crossing {
    let kind = match text_of(value, "kind") {
        kind @ ("forget" | "signout" | "exec" | "then") => kind,
        _ => "",
    };
    Crossing {
        intent: int_of(value, "intent"),
        ord: int_of(value, "ord"),
        source: text_of(value, "source").to_string(),
        caller_key: text_of(value, "callerKey").to_string(),
        from: text_of(value, "from").to_string(),
        name: text_of(value, "name").to_string(),
        args: list_of(value.field("args")),
        key: text_of(value, "key").to_string(),
        else_name: text_of(value, "elseName").to_string(),
        else_args: list_of(value.field("elseArgs")),
        settles: value.field("settles") == Some(&Value::Bool(true)),
        at: int_of(value, "at"),
        hash: text_of(value, "hash").to_string(),
        kind: kind.to_string(),
        then_name: text_of(value, "thenName").to_string(),
        then_args: list_of(value.field("thenArgs")),
        exec: (kind == "exec").then(|| (text_of(value, "db").to_string(), text_of(value, "sql").to_string())),
        tenant: value.field("tenant").cloned(),
        node: match value.field("node") {
            Some(Value::Text(node)) => Some(node.to_string()),
            _ => None,
        },
    }
}

/// A job of `after` without a key that waits, and who scheduled it, whose quota it counts in.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingJob {
    /// The effect.
    pub name: String,
    /// Its arguments.
    pub args: Vec<Value>,
    /// When it is due.
    pub at: i64,
    /// The hex of who scheduled it.
    pub owner: Option<String>,
    /// The organisation it runs in.
    pub tenant: Option<Value>,
    /// The event that scheduled it and its place among what that event sends, by which the event that runs it says which
    /// job it ran; none of a job written before events said it, which is known by its effect and its arguments.
    pub sent: Option<(i64, i64)>,
}

/// What an event says of the job it ran, or that it handed to another node: the event that scheduled it, and its place.
#[must_use]
pub fn ran_mark(sent: (i64, i64)) -> Value {
    record(vec![("op", Value::text("ran")), ("seq", Value::Int(sent.0)), ("ord", Value::Int(sent.1))])
}

/// A message another log sent that this one took: its key, and the people in its arguments by their hex.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delivery {
    /// Its key.
    pub key: String,
    /// The people.
    pub subjects: Vec<String>,
}

/// The messages of other logs these events took, after those already known.
#[must_use]
pub fn foreign_deliveries(events: &[Event], saved: &[Delivery]) -> Vec<Delivery> {
    let mut found = saved.to_vec();
    for event in events {
        if event.name != "ack" || !event.gate_key.starts_with(CROSS) {
            continue;
        }
        let key = carried_key(&event.gate_key);
        if key.starts_with("f:") || key.starts_with("s:") || key.starts_with('~') {
            continue;
        }
        let subjects = event.args.items().iter().filter(|item| matches!(item, Value::Id(_))).map(Value::key).collect();
        found.push(Delivery { key: key.to_string(), subjects });
    }
    found
}

/// The operation of an event's schedule that says the people its call forgot, by their identities.
#[must_use]
pub fn forgot_op(people: &[Value]) -> Value {
    record(vec![("op", Value::text("forgot")), ("args", list(people.to_vec()))])
}

/// The people an event forgot, by their hex: those its call forgot, or the one another log asked to delete.
#[must_use]
pub fn forgotten_by(event: &Event) -> Vec<String> {
    forgot(&event.name, &event.args, &event.schedule)
}

/// The people the event of a frame forgot, as [`forgotten_by`] says them, read from the frame as the log holds it: an
/// event names in clear whom it forgot, so a log says it with none of its keys.
#[must_use]
pub fn forgotten_in(frame: &Value) -> Vec<String> {
    let of = |name: &str| frame.field(name).unwrap_or(&Value::None);
    forgot(text_of(frame, "name"), of("args"), of("schedule"))
}

fn forgot(name: &str, args: &Value, schedule: &Value) -> Vec<String> {
    let said = schedule.items().iter().filter(|op| text_of(op, "op") == "forgot");
    let named = said.flat_map(|op| op.field("args").unwrap_or(&Value::None).items().iter());
    let mut people: Vec<String> = named.map(Value::key).collect();
    if name == "forget" {
        people.extend(args.items().iter().filter(|arg| matches!(arg, Value::Id(_))).map(Value::key));
    }
    people
}

/// Whether an event wrote a name, or a record that holds a field of it.
#[must_use]
pub fn touches(event: &Event, name: &str) -> bool {
    let Value::Rec(writes) = &event.writes else { return false };
    writes.iter().any(|(key, value)| **key == *name || value.has_field(name))
}

/// A key of a message as a text: of a text, a number, or an identity; none of anything else.
#[must_use]
pub fn crossing_text(value: &Value) -> Option<String> {
    match value {
        Value::Text(text) => Some(format!("t:{text}")),
        Value::Int(n) => Some(format!("i:{n}")),
        Value::Id(_) => Some(format!("d:{}", value.key())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seq: i64, time: i64) -> Event {
        event_from(&record(vec![("seq", Value::Int(seq)), ("time", Value::Int(time))]))
    }

    #[test]
    fn the_events_of_several_logs_are_in_the_order_of_their_times_each_said_by_its_node() {
        let (first, second) = (vec![at(1, 10), at(2, 30), at(3, 30)], vec![at(1, 20), at(2, 30)]);
        let all = in_time(&[(Some("core-1"), &first), (Some("core-2"), &second)]);
        let said: Vec<String> = all.iter().map(|(node, event)| event_said(*node, event.seq)).collect();
        // Of those of one moment the log named first is first, and each log stays in its order.
        assert_eq!(said, ["core-1 #1", "core-2 #1", "core-1 #2", "core-1 #3", "core-2 #2"]);
        // The events of one log are said by their numbers alone.
        let alone = in_time(&[(None, &first)]);
        assert_eq!(
            alone.iter().map(|(node, event)| event_said(*node, event.seq)).collect::<Vec<_>>(),
            ["#1", "#2", "#3"]
        );
        assert!(in_time(&[]).is_empty());
    }

    #[test]
    fn a_record_of_names_as_the_code_writes_them_is_the_record_of_the_names_a_record_holds() {
        let fields =
            [("seq", Value::Int(4)), ("args", Value::None), ("name", Value::text("tally")), ("call", Value::None)];
        let written = record(fields.to_vec());
        let held = Rec::sorted(fields.iter().map(|(name, value)| (Arc::from(*name), value.clone())).collect());
        assert_eq!(written, Value::Rec(held.clone()));
        let Value::Rec(written) = &written else { panic!("a record") };
        // In the order of the names, whatever order they were written in, and of the one shape the two share.
        assert_eq!(written.iter().map(|(name, _)| &**name).collect::<Vec<_>>(), ["args", "call", "name", "seq"]);
        assert!(Arc::ptr_eq(written.shape(), held.shape()));
        assert_eq!(written.get("seq"), Some(&Value::Int(4)));
    }

    // What writes each person's value as it is.
    struct AsItIs;

    impl Seals for AsItIs {
        fn sealed(&mut self, _personal: &crate::value::Personal) -> Option<Value> {
            None
        }

        fn wrote(&mut self, _locked: &crate::value::Locked) {}
    }

    #[test]
    fn an_event_written_in_one_pass_has_the_bytes_of_its_value() {
        let text = |text: &str| Value::text(text);
        // One with every field it may hold, one with only those every event has, and one that gave back an empty
        // list, which is written where an empty list of anything else is left out.
        let full = event_from(&record(vec![
            ("seq", Value::Int(7)),
            ("time", Value::Int(1_700_000_000_000)),
            ("caller", Value::Id([3; 16])),
            ("name", text("move_stone")),
            ("args", list(vec![text("d4"), Value::Int(2)])),
            ("result", record(vec![("taken", Value::Int(1))])),
            ("reads", list(vec![text("boards")])),
            ("writes", record(vec![("stones", record(vec![("k", text("rows")), ("rows", list(Vec::new()))]))])),
            ("schema", record(vec![("Stone", Value::Int(2)), ("Board", Value::Int(1))])),
            ("schedule", list(vec![record(vec![("at", Value::Int(9))])])),
            ("gate", text("cross\0a1")),
            ("declassify", list(vec![text("score")])),
            ("next", Value::Int(41)),
            ("call", text("c-12")),
            ("answers", list(vec![record(vec![("from", text("clock")), ("answer", Value::Int(5))])])),
        ]));
        let bare = at(1, 10);
        let mut gave_none = at(2, 20);
        gave_none.result = list(Vec::new());
        for event in [&full, &bare, &gave_none] {
            let value = event_value(event);
            let mut bytes = b"held".to_vec();
            event_into(event, &mut bytes, &mut AsItIs).expect("bytes");
            assert_eq!(bytes[..4], *b"held", "after what the buffer holds");
            assert_eq!(bytes[4..], codec::encode(&value).expect("bytes")[..], "of {value:?}");
            assert_eq!(event_from(&value), *event);
        }
        assert_eq!(
            event_value(&full).field("schema"),
            Some(&record(vec![("Board", Value::Int(1)), ("Stone", Value::Int(2))]))
        );
        let fields = |event: &Event| match event_value(event) {
            Value::Rec(rec) => rec.iter().map(|(name, _)| name.to_string()).collect::<Vec<_>>(),
            other => panic!("an event is a record, not {other:?}"),
        };
        // What nests as deep as a value's bytes go is written, and one deeper is refused, by both alike.
        let nested = |deep: usize| (0..deep).fold(Value::None, |held, _| list(vec![held]));
        for (deep, fits) in [(codec::MAX_DEPTH - 2, true), (codec::MAX_DEPTH - 1, false)] {
            let mut deepest = at(3, 30);
            deepest.args = nested(deep);
            let mut bytes = Vec::new();
            assert_eq!(event_into(&deepest, &mut bytes, &mut AsItIs).is_ok(), fits, "{deep} deep");
            assert_eq!(codec::encode(&event_value(&deepest)).is_ok(), fits, "{deep} deep");
        }
        assert_eq!(fields(&bare), ["caller", "name", "next", "seq", "time"]);
        assert_eq!(fields(&gave_none), ["caller", "name", "next", "result", "seq", "time"]);
        assert_eq!(fields(&full).len(), 15);
    }
}
