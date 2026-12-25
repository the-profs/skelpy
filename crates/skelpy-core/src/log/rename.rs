//! The names a declaration had, read under the name it has: `export shared orders: ... was shop.orders`. The log is
//! not written again (rule 4); each time it is read, what it holds under an old name is read under the new one, and
//! what is written after uses the new name.

use super::event::{CROSS, ERASE, Event, text_of};
use crate::ordered::Ordered;
use crate::value::{Held, Rec, Value};
use std::sync::Arc;

/// The names the log knew, each to the one it has now: of the program's declarations, and, apart from them as a record
/// may have the name of a tag, of the tags of its enums.
#[derive(Clone, Debug, Default)]
pub struct Renames {
    /// The declarations.
    pub names: Ordered<String>,
    /// The tags.
    pub tags: Ordered<String>,
}

impl Renames {
    /// Whether every name is as it was.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.names.is_empty() && self.tags.is_empty()
    }

    /// The name a declaration has now.
    #[must_use]
    pub fn name<'a>(&'a self, name: &'a str) -> &'a str {
        self.names.get(name).map_or(name, String::as_str)
    }

    /// The name a tag has now.
    #[must_use]
    pub fn tag<'a>(&'a self, tag: &'a str) -> &'a str {
        self.tags.get(tag).map_or(tag, String::as_str)
    }

    /// The names a declaration had, the first it had first.
    pub fn before<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.names.iter().filter(move |(_, now)| *now == name).map(|(was, _)| was)
    }

    /// Each name to the first one the log knew it by.
    #[must_use]
    pub fn back(&self) -> Renames {
        let turned = |names: &Ordered<String>| {
            let mut out: Ordered<String> = Ordered::default();
            for (was, now) in names.iter() {
                if !out.contains(now) {
                    out.insert(now.clone(), was.to_string());
                }
            }
            out
        };
        Renames { names: turned(&self.names), tags: turned(&self.tags) }
    }
}

// Each name in a text, a letter or `_` and then letters, digits, `_`, and `.`, renamed.
fn rename_words(renames: &Renames, text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < text.len() {
        let c = bytes[at];
        if c.is_ascii_alphabetic() || c == b'_' {
            let start = at;
            at += 1;
            while at < text.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_' || bytes[at] == b'.') {
                at += 1;
            }
            out.push_str(renames.name(&text[start..at]));
        } else {
            let len = text[at..].chars().next().map_or(1, char::len_utf8);
            out.push_str(&text[at..at + len]);
            at += len;
        }
    }
    out
}

/// A field as the header of a log writes it, `personal owner: Customer` or `lines: List[shop.Line]`: the kind after
/// the colon may name a renamed record, and the field's own name is not renamed.
#[must_use]
pub fn rename_field(renames: &Renames, text: &str) -> String {
    match text.find(": ") {
        Some(colon) => format!("{}{}", &text[..colon + 2], rename_words(renames, &text[colon + 2..])),
        None => text.to_string(),
    }
}

/// A value as the log holds it: a record of a renamed kind, and a tag of a renamed enum, read as the new one.
#[must_use]
pub fn rename_value(renames: &Renames, value: &Value) -> Value {
    if renames.is_empty() {
        return value.clone();
    }
    match value {
        Value::Tag(name) => match renames.tags.get(name) {
            Some(new) => Value::Tag(new.as_str().into()),
            None => value.clone(),
        },
        Value::Held(held) => {
            let values = held.values().iter().map(|item| rename_value(renames, item));
            Value::Held(Held::new(renames.tag(held.tag()).into(), values))
        }
        Value::Rec(rec) => {
            let fields = rec.iter().map(|(key, item)| (key.clone(), rename_value(renames, item))).collect();
            let ty = rec.ty().as_ref().map(|(name, version)| (renames.name(name).into(), *version));
            Value::Rec(Rec::new(fields, ty))
        }
        other => other.clone().map_children(&mut |child| rename_value(renames, &child)),
    }
}

// An operation of an event's schedule names an effect, and a message's key starts with it.
fn rename_op(renames: &Renames, op: &Value) -> Value {
    let Value::Rec(rec) = op else { return op.clone() };
    let kind = text_of(op, "op");
    let db = text_of(op, "db");
    let fields = rec
        .iter()
        .map(|(key, item)| {
            let Value::Text(text) = item else { return (key.clone(), rename_value(renames, item)) };
            let new = match &**key {
                // A write to a database names its connection, which may have been renamed. Its key is not: the
                // database holds it, and a write in flight is known there by the key it was sent with.
                "undo" | "then" | "db" => renames.name(text).to_string(),
                "name" if db.is_empty() => renames.name(text).to_string(),
                "name" => rename_sent(renames, db, text_of(op, "key")),
                "key" if matches!(kind, "after" | "again" | "then") => rename_cross_key(renames, text),
                "job" if kind == "every" => rename_job_key(renames, text),
                _ => text.to_string(),
            };
            (key.clone(), Value::text(new))
        })
        .collect();
    Value::Rec(Rec::new(fields, rec.ty().clone()))
}

/// The name of what is sent to a connection, which may have been renamed: a write, `ledger.exec`, or, when its key says
/// so, an ask to delete a person, `crm.forget`. The key tells them apart in a log of a build that named both a write once
/// it was opened again.
#[must_use]
pub fn rename_sent(renames: &Renames, connection: &str, key: &str) -> String {
    let erases = key.split_once('|').is_some_and(|(name, _)| name.ends_with(ERASE));
    format!("{}{}", renames.name(connection), if erases { ERASE } else { ".exec" })
}

/// The key of a job of `every`, `effect every period` or `effect at minute in zone`, which starts with its effect.
#[must_use]
pub fn rename_job_key(renames: &Renames, key: &str) -> String {
    match key.split_once(' ') {
        Some((effect, rest)) => format!("{} {rest}", renames.name(effect)),
        None => key.to_string(),
    }
}

/// What a gate's message is known by, its call id `gate:<gate>:<key>`: a renamed gate keeps the messages it took.
#[must_use]
pub fn rename_call_id(renames: &Renames, call: &str) -> String {
    let Some(rest) = call.strip_prefix("gate:") else { return call.to_string() };
    match rest.find(':') {
        Some(end) => format!("gate:{}{}", renames.name(&rest[..end]), &rest[end..]),
        None => call.to_string(),
    }
}

/// The key of a message, `<effect>|<key>`, which starts with the effect it calls; a mark of a message sent again with
/// other values, `~<hash>:<key>`.
#[must_use]
pub fn rename_cross_key(renames: &Renames, key: &str) -> String {
    if key.starts_with('~') {
        return match key.find(':') {
            Some(colon) => format!("{}{}", &key[..=colon], rename_cross_key(renames, &key[colon + 1..])),
            None => key.to_string(),
        };
    }
    match key.find('|') {
        Some(bar) => format!("{}{}", renames.name(&key[..bar]), &key[bar..]),
        None => key.to_string(),
    }
}

/// The key of a gate's call in an effect, `<gate>\0<key>`, or of the message an event took.
#[must_use]
pub fn rename_gate_key(renames: &Renames, key: &str) -> String {
    if let Some(body) = key.strip_prefix(CROSS) {
        let (carried, rest) = body.find('\0').map_or((body, ""), |cut| (&body[..cut], &body[cut..]));
        return format!("{CROSS}{}{rest}", rename_cross_key(renames, carried));
    }
    match key.find('\0') {
        Some(cut) if cut > 0 => format!("{}{}", renames.name(&key[..cut]), &key[cut..]),
        _ => key.to_string(),
    }
}

/// The key of an answered call, `<caller>\0<call id>`.
#[must_use]
pub fn rename_answered(renames: &Renames, key: &str) -> String {
    match key.find('\0') {
        Some(cut) => format!("{}{}", &key[..=cut], rename_call_id(renames, &key[cut + 1..])),
        None => key.to_string(),
    }
}

/// An event read under the names of the program now.
#[must_use]
pub fn rename_event(renames: &Renames, event: &Event) -> Event {
    if renames.is_empty() {
        return event.clone();
    }
    let mut schema: Vec<(String, i64)> = Vec::new();
    for (name, version) in event.schema.iter() {
        let name = renames.name(name).to_string();
        match schema.iter_mut().find(|(known, _)| *known == name) {
            Some(held) => held.1 = *version,
            None => schema.push((name, *version)),
        }
    }
    let writes = match &event.writes {
        Value::Rec(rec) => {
            // Two names written that one rename makes one hold what the last of them wrote.
            let mut fields: Vec<(Arc<str>, Value)> = Vec::new();
            for (name, value) in rec.iter() {
                let name: Arc<str> = renames.name(name).into();
                let value = rename_value(renames, value);
                match fields.iter_mut().find(|(known, _)| *known == name) {
                    Some(held) => held.1 = value,
                    None => fields.push((name, value)),
                }
            }
            Value::Rec(Rec::sorted(fields))
        }
        other => other.clone(),
    };
    let reads = match &event.reads {
        Value::List(items) => Value::List(
            items
                .iter()
                .map(|read| match read {
                    Value::Rec(rec) => {
                        let fields = rec
                            .iter()
                            .map(|(key, item)| match item {
                                Value::Text(name) if &**key == "name" => (key.clone(), Value::text(renames.name(name))),
                                _ => (key.clone(), item.clone()),
                            })
                            .collect();
                        Value::Rec(Rec::new(fields, rec.ty().clone()))
                    }
                    other => other.clone(),
                })
                .collect(),
        ),
        other => other.clone(),
    };
    let schedule = match &event.schedule {
        Value::List(ops) => Value::List(ops.iter().map(|op| rename_op(renames, op)).collect()),
        other => other.clone(),
    };
    Event {
        name: renames.name(&event.name).to_string(),
        args: rename_value(renames, &event.args),
        result: rename_value(renames, &event.result),
        reads,
        writes,
        schema: Arc::new(schema),
        schedule,
        declassify: rename_value(renames, &event.declassify),
        gate_key: rename_gate_key(renames, &event.gate_key),
        call: rename_call_id(renames, &event.call),
        ..event.clone()
    }
}
