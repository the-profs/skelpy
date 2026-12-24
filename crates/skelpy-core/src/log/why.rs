//! What the log says made a value (`skelpy why orders[<id>].qty`, and the operator's read `why`): each event that
//! changed it, who called it, when, and from what to what. A person's value is never said: the answer says that it
//! changed, and not to what.

use crate::check::given::Said;
use crate::check::program::Program;
use crate::log::entries::{entries, is_entry_patch};
use crate::log::event::Event;
use crate::syntax::ast::{Field, SType};
use crate::value::Value;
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

// The name of the program a person writes, `stock`, as the program holds it: itself, or a module's, `shop.stock`.
fn declared(prog: &Program, written: &str) -> Option<String> {
    let suffix = format!(".{written}");
    let mut names = prog.shared.keys();
    names
        .find(|name| *name == written)
        .or_else(|| prog.shared.keys().find(|name| name.ends_with(&suffix)))
        .map(str::to_string)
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
    // Without a row, the name is the shortest start of the path that the fields after it leave: `config.fee` is
    // `config` and its field `fee`, as a person most often means.
    let mut written = head.to_string();
    if id.is_none() {
        let parts: Vec<&str> = head.split('.').collect();
        let last_plain = parts.iter().rposition(|part| !ident(part)).unwrap_or(0);
        written = parts[..=last_plain].join(".");
        let mut more: Vec<String> = parts[last_plain + 1..].iter().map(|part| (*part).to_string()).collect();
        more.append(&mut fields);
        fields = more;
    }
    let mut name = declared(prog, &written);
    while name.is_none() && id.is_none() && written.contains('.') {
        let at = written.rfind('.').unwrap_or(0);
        fields.insert(0, written[at + 1..].to_string());
        written.truncate(at);
        name = declared(prog, &written);
    }
    let Some(name) = name else {
        return Err(format!(
            "the program holds no {written}; what it holds is {}",
            prog.shared.keys().collect::<Vec<_>>().join(", ")
        ));
    };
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
/// what; the callers the program names, the clock, the operator, or a gate, by their names.
///
/// # Errors
/// A path that is not a value of the program.
pub fn why_history(
    prog: &Program,
    events: &[Event],
    path: &str,
    named: &[(String, Value)],
) -> Result<Vec<String>, String> {
    let ValuePath { name, id, fields } = value_path(prog, path)?;
    let personal = is_personal(prog, &name, &fields);
    let mut old: Vec<&str> = vec![name.as_str()];
    old.extend(prog.renames.iter().filter(|(_, now)| **now == name).map(|(was, _)| was));
    let mut out = Vec::new();
    for event in events {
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
                    "#{} {} {}, called by {by}: {at}{values}",
                    event.seq,
                    iso_instant(event.time),
                    event.name
                ));
            }
        }
    }
    if out.is_empty() {
        out.push(format!("no event of the log changed {path}"));
    }
    Ok(out)
}

type Change = Option<(Value, Value)>;

fn change_of(written: &Value) -> Change {
    Some((written.field("before")?.clone(), written.field("after")?.clone()))
}

// What an event wrote of a value asked for whole: the value written whole, or each row of a collection it wrote, by the
// hex of its id, or each entry of a map or a set, by its key.
fn row_changes(written: &Value) -> Vec<(String, Change)> {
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
    let mut kind = prog.shared_of(name).and_then(|shared| shared.ty.clone());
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
