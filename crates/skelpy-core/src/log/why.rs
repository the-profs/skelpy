//! What the log says made a value (`skelpy why orders[<id>].qty`, and the operator's read `why`): each event that
//! changed it, who called it, when, and from what to what. A person's value is never said: the answer says that it
//! changed, and not to what.

use crate::check::program::Program;
use crate::log::entries::is_entry_patch;
use crate::log::event::Event;
use crate::value::Value;
use crate::value::list::List;
use crate::zones::iso_instant;

/// A value of the program as a person writes it, `stock`, `orders[<id>]`, or `orders[<id>].qty`: the stored name, the
/// row by the hex of its id, and the fields inside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValuePath {
    /// The shared name, as the program holds it.
    pub name: String,
    /// The row, by the hex of its id.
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
    // `name`, then `[id]` when there is one, then `.field` after `.field`.
    let (head, id, rest) = match path.split_once('[') {
        Some((head, after)) => {
            let (id, rest) = after.split_once(']').ok_or_else(wrong)?;
            if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
                return Err(wrong());
            }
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
    Ok(ValuePath { name, id, fields })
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
        let side = |entry: &Value, name: &str| match entry.field(name) {
            // An entry that holds nothing is there, and says so.
            Some(Value::Some(held)) if **held == Value::None => Value::text("none"),
            Some(Value::Some(held)) => Value::clone(held),
            _ => Value::None,
        };
        let entries = written.field("entries").map(Value::items).into_iter().flat_map(List::iter);
        return entries
            .map(|entry| {
                let key = entry.field("key").map(shown).unwrap_or_default();
                (key, Some((side(entry, "before"), side(entry, "after"))))
            })
            .collect();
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

// The change to one row of a collection, by the hex of its id, in what an event wrote.
fn row_change(written: &Value, id: &str) -> Change {
    let Some(Value::List(rows)) = written.field("rows") else { return change_of(written) };
    let patch = rows.iter().find(|patch| patch.field("id").is_some_and(|key| key.key() == id))?;
    Some((patch.field("before")?.clone(), patch.field("after")?.clone()))
}

// Whether a value holds a person's: a log read without the keys of its people gives each sealed value as forgotten,
// which is still a person's value, and why says nothing of it either way.
fn has_personal(value: &Value) -> bool {
    value.any(&|held| matches!(held, Value::Personal(_) | Value::Locked(_) | Value::Sealed | Value::Forgotten))
}

// Whether the value a path names is a person's by its declaration: a personal field of the record the shared value
// holds, or of each row of it.
fn is_personal(prog: &Program, name: &str, fields: &[String]) -> bool {
    let Some(first) = fields.first() else { return false };
    let ty = prog.shared_of(name).and_then(|shared| shared.ty.as_ref());
    let record = ty.map(|ty| ty.args.first().map_or(ty.name.as_str(), |arg| arg.name.as_str()));
    record
        .and_then(|record| prog.record(record))
        .is_some_and(|record| record.fields.iter().any(|field| field.name == *first && field.personal.is_some()))
}

fn shown(value: &Value) -> String {
    if matches!(value, Value::None) { "nothing".to_string() } else { value.show() }
}
