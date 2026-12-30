//! What the log says made a value (`skelpy why orders[<id>].qty`, and the operator's read `why`): each event that
//! changed it, who called it, when, and from what to what. A person's value is never said: the answer says that it
//! changed, and not to what.

use crate::check::given::Said;
use crate::check::program::Program;
use crate::log::entries::{entries, is_entry_patch};
use crate::log::event::{Logged, event_said, in_time};
use crate::log::items::{is_item_patch, parts};
use crate::syntax::ast::{Field, SType};
use crate::value::Value;
use crate::value::list::List;
use crate::zones::iso_instant;

/// A value of the program as a person writes it, `stock`, `orders[<id>]`, `orders[<id>].qty`, or `prices[tea]`: the stored
/// name, the row by the hex of its id or the entry by its key as it is shown, and the fields inside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValuePath {
    /// The shared name, as the program holds it.
    pub name: String,
    /// The row, by the hex of its id, or the entry of a map or a set, by its key as it is shown.
    pub id: Option<String>,
    /// The fields inside, in order.
    pub fields: Vec<String>,
}

/// The name a person writes, `stock`, as the program holds it: itself, or a module's, `shop.stock`; none when it holds
/// neither.
///
/// # Errors
/// One that more than one module has, saying which.
pub fn declared<'a>(names: impl Iterator<Item = &'a str>, written: &str) -> Result<Option<&'a str>, String> {
    let mut found = Vec::new();
    for name in names {
        if name == written {
            return Ok(Some(name));
        }
        if name.strip_suffix(written).is_some_and(|module| module.ends_with('.')) {
            found.push(name);
        }
    }
    match found[..] {
        [] => Ok(None),
        [one] => Ok(Some(one)),
        _ => Err(format!("{written} is a name of more than one module: write one of {}", found.join(", "))),
    }
}

/// The shared value that a path without a row starts with, and where in the path its name ends, `config` of `config.fee`:
/// the longest start of the path that the program holds as it is written, `members.limit`, else the longest that is a
/// value of one module.
///
/// # Errors
/// One that more than one module has, saying which.
pub fn declared_start<'p>(prog: &'p Program, path: &str) -> Result<Option<(&'p str, usize)>, String> {
    let ends = || std::iter::once(path.len()).chain(path.rmatch_indices('.').map(|(at, _)| at));
    let whole = ends().find_map(|end| Some((prog.shared.keys().find(|name| *name == &path[..end])?, end)));
    if whole.is_some() {
        return Ok(whole);
    }
    for end in ends() {
        if let Some(name) = declared(prog.shared.keys(), &path[..end])? {
            return Ok(Some((name, end)));
        }
    }
    Ok(None)
}

fn word(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn ident(text: &str) -> bool {
    text.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') && word(text)
}

/// The value a path names, `config.fee` being a field of a shared record when `config` is the shared name.
///
/// # Errors
/// A path that is not a value of the program, or names none it holds.
pub fn value_path(prog: &Program, path: &str) -> Result<ValuePath, String> {
    let wrong = || format!("{path} is not a value of the program: write stock, orders[<id>], or orders[<id>].qty");
    // `name`, then `[id]` when there is one, then `.field` after `.field`. A key is any text, so it ends at the last `]`.
    let (head, id, rest) = match path.split_once('[') {
        Some((head, after)) => {
            let (id, rest) = after.rsplit_once(']').ok_or_else(wrong)?;
            (head, Some(id.to_string()), rest)
        }
        None => (path, None, ""),
    };
    let fields_of = |text: &str| -> Option<Vec<String>> {
        if text.is_empty() {
            return Some(Vec::new());
        }
        let parts: Vec<&str> = text.strip_prefix('.')?.split('.').collect();
        parts.iter().all(|part| ident(part)).then(|| parts.iter().map(|part| (*part).to_string()).collect())
    };
    let valid_head = head.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && head.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.');
    if !valid_head {
        return Err(wrong());
    }
    let mut fields = fields_of(rest).ok_or_else(wrong)?;
    // Without a row, the path may go on into the fields of a record, `config.fee`.
    let found = match id {
        Some(_) => declared(prog.shared.keys(), head)?.map(|name| (name, head.len())),
        None => declared_start(prog, head)?,
    };
    let Some((name, end)) = found else {
        return Err(format!(
            "the program holds no {head}; what it holds is {}",
            prog.shared.keys().collect::<Vec<_>>().join(", ")
        ));
    };
    let name = name.to_string();
    let inside = fields_of(&head[end..]).ok_or_else(wrong)?;
    fields.splice(0..0, inside);
    let keyed = prog.kept.get(&name).is_some_and(|kind| matches!(kind.name.as_str(), "Map" | "Set"));
    let is_id = |id: &String| id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !keyed && !id.as_ref().is_none_or(is_id) {
        return Err(wrong());
    }
    Ok(ValuePath { name, id, fields })
}

/// What a value holds under an id or a key as a path says it: a row of a collection, or an entry of a map or a set.
#[must_use]
pub fn part_of(value: &Value, id: &str) -> Option<Value> {
    match value {
        Value::List(rows) => rows.iter().find(|row| row.field("id").is_some_and(|key| key.key() == id)).cloned(),
        Value::Map(map) => map.iter().find(|(key, _)| key.value().show() == id).map(|(_, held)| held.clone()),
        Value::Set(set) => set.iter().any(|(key, ())| key.value().show() == id).then_some(Value::Bool(true)),
        _ => None,
    }
}

/// The value at the fields inside a value: none past one it does not have.
#[must_use]
pub fn fields_at(value: &Value, fields: &[String]) -> Value {
    let mut out = value.clone();
    for name in fields {
        let inner = match &out {
            Value::Some(inner) => (**inner).clone(),
            other => other.clone(),
        };
        out = inner.field(name).cloned().unwrap_or(Value::None);
    }
    out
}

/// Each event of the log that changed the value a path names: when, by what effect, who called it, and from what to
/// what; the callers the program names, the clock, the operator, or a gate, by their names. Of the logs of several
/// nodes, the events of them all in the order of their times, each with its node.
///
/// # Errors
/// A path that is not a value of the program.
pub fn why_history(
    prog: &Program,
    logs: &[Logged<'_>],
    path: &str,
    named: &[(String, Value)],
) -> Result<Vec<String>, String> {
    let ValuePath { name, id, fields } = value_path(prog, path)?;
    let personal = is_personal(prog, &name, &fields);
    let mut old: Vec<&str> = vec![name.as_str()];
    old.extend(prog.renames.before(&name));
    let mut out = Vec::new();
    for (node, event) in in_time(logs) {
        let Value::Rec(writes) = &event.writes else { continue };
        for (key, written) in writes.iter() {
            if !old.contains(&&**key) {
                continue;
            }
            // A collection asked for whole is changed by an event that wrote it whole, or by each row it wrote, said by
            // its row.
            let changes = match &id {
                None => row_changes(written),
                Some(id) => vec![(String::new(), row_change(written, id))],
            };
            for (row, change) in changes {
                let Some((before, after)) = change else { continue };
                let (before, after) = (fields_at(&before, &fields), fields_at(&after, &fields));
                if before == after {
                    continue;
                }
                let values = if personal || has_personal(&before) || has_personal(&after) {
                    "changed it, a person's value, which is not printed".to_string()
                } else {
                    format!("{} -> {}", shown(&before), shown(&after))
                };
                let by = named
                    .iter()
                    .find(|(_, held)| *held == event.caller)
                    .map_or_else(|| event.caller.key(), |(name, _)| format!("the {name}"));
                let at = if row.is_empty() { String::new() } else { format!("{name}[{row}] ") };
                out.push(format!(
                    "{} {} {}, called by {by}: {at}{values}",
                    event_said(node, event.seq),
                    iso_instant(event.time),
                    event.name
                ));
            }
        }
    }
    if out.is_empty() {
        let missing = missing(prog, &name, id.is_some(), &fields).map(|why| format!(": {why}")).unwrap_or_default();
        out.push(format!("no event of the log changed {path}{missing}"));
    }
    Ok(out)
}

// Why a path names nothing that the program holds today, as a slip of the keys does; a field that a record had before is
// one too, and the events that changed it are said.
fn missing(prog: &Program, name: &str, keyed: bool, fields: &[String]) -> Option<String> {
    let mut kind = prog.kept.get(name).cloned();
    let mut of = name.to_string();
    for field in fields {
        let held = kind.as_ref()?;
        if matches!(held.name.as_str(), "Map" | "Set") && !keyed {
            return Some(format!("{of} is read by a key, {of}[{field}]"));
        }
        let Some((_, next)) = held_field(prog, Said::new(held), field) else {
            return Some(format!("{of} holds no {field}"));
        };
        (kind, of) = (Some(next), format!("{of}.{field}"));
    }
    None
}

type Change = Option<(Value, Value)>;

fn change_of(written: &Value) -> Change {
    Some((written.field("before")?.clone(), written.field("after")?.clone()))
}

// The items of one side of a part of a list, as a change says them: the one item, nothing, or the items.
fn items_of(items: &List) -> Value {
    match items.len() {
        0 => Value::None,
        1 => items[0].clone(),
        _ => Value::List(items.clone()),
    }
}

// What an event wrote of a value asked for whole: the value written whole, or each row of a collection it wrote, by the
// hex of its id, each part of a list it wrote by its items, by its place, or each entry of a map or a set, by its key.
fn row_changes(written: &Value) -> Vec<(String, Change)> {
    if is_item_patch(written) {
        return parts(written)
            .map(|(at, before, after)| (at.to_string(), Some((items_of(before), items_of(after)))))
            .collect();
    }
    if is_entry_patch(written) {
        // An entry that holds nothing is there, and says so.
        let side = |held: Option<&Value>| match held {
            Some(Value::None) => Value::text("none"),
            held => held.cloned().unwrap_or_default(),
        };
        return entries(written).map(|(key, before, after)| (key.show(), Some((side(before), side(after))))).collect();
    }
    let Some(Value::List(rows)) = written.field("rows") else { return vec![(String::new(), change_of(written))] };
    rows.iter()
        .map(|patch| {
            let row = patch.field("id").map(Value::key).unwrap_or_default();
            let change = match (patch.field("before"), patch.field("after")) {
                (Some(before), Some(after)) => Some((before.clone(), after.clone())),
                _ => None,
            };
            (row, change)
        })
        .collect()
}

// The change to one row of a collection, by the hex of its id, or to one entry, by its key, in what an event wrote.
fn row_change(written: &Value, id: &str) -> Change {
    if is_entry_patch(written) {
        return row_changes(written).into_iter().find(|(key, _)| key == id)?.1;
    }
    // A collection written by its items, as one whose rows a write moved: the row is among those of a part.
    if is_item_patch(written) {
        let is_row = |row: &&Value| row.field("id").is_some_and(|key| key.key() == id);
        let before = parts(written).find_map(|(_, before, _)| before.iter().find(is_row).cloned());
        let after = parts(written).find_map(|(_, _, after)| after.iter().find(is_row).cloned());
        return Some((before.unwrap_or_default(), after.unwrap_or_default()));
    }
    let Some(Value::List(rows)) = written.field("rows") else {
        let (before, after) = change_of(written)?;
        let part = |value: &Value| part_of(value, id).unwrap_or_default();
        return Some((part(&before), part(&after)));
    };
    let patch = rows.iter().find(|patch| patch.field("id").is_some_and(|key| key.key() == id))?;
    Some((patch.field("before")?.clone(), patch.field("after")?.clone()))
}

// Whether a value holds a person's: a log read without the keys of its people gives each sealed value as forgotten,
// which is still a person's value, and why says nothing of it either way.
fn has_personal(value: &Value) -> bool {
    value.any(&|held| matches!(held, Value::Personal(_) | Value::Locked(_) | Value::Sealed | Value::Forgotten))
}

// Whether the value a path names is a person's by its declaration: a personal field on the way to it, of the record the
// shared value holds, or of each row of it.
fn is_personal(prog: &Program, name: &str, fields: &[String]) -> bool {
    let mut kind = prog.kept.get(name).cloned();
    fields.iter().any(|name| {
        let found = kind.as_ref().and_then(|kind| held_field(prog, Said::new(kind), name));
        let theirs = found.as_ref().is_some_and(|(field, _)| field.personal.is_some());
        kind = found.map(|(_, kind)| kind);
        theirs
    })
}

/// The field of this name of the record that a value of a kind holds, however far in, with its kind there.
#[must_use]
pub fn held_field<'p>(prog: &'p Program, kind: Said, name: &str) -> Option<(&'p Field, SType)> {
    fn find<'p>(prog: &'p Program, kind: Said, name: &str, met: &mut Vec<String>) -> Option<(&'p Field, SType)> {
        let shown = kind.shown();
        if met.contains(&shown) {
            return None;
        }
        met.push(shown);
        let used = kind.used(prog.kinds_of(&kind.ty.name));
        if let Some(record) = prog.record(&kind.ty.name) {
            let field = record.fields.iter().find(|field| field.name == name)?;
            return Some((field, used.place(&field.ty).whole()));
        }
        if let Some(one) = prog.enum_of(&kind.ty.name) {
            return one.tags.iter().flat_map(|tag| &tag.holds).find_map(|held| find(prog, used.place(held), name, met));
        }
        kind.args().find_map(|kind| find(prog, kind, name, met))
    }
    find(prog, kind, name, &mut Vec::new())
}

fn shown(value: &Value) -> String {
    if matches!(value, Value::None) { "nothing".to_string() } else { value.show() }
}
