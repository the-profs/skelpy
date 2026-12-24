//! What a log written before format 6 holds otherwise than one written now: a time as the whole number of its
//! milliseconds, from before a `Time` was a kind of its own, and what an `Option` holds, `some(4)`, as itself, `4`. The
//! log is not written again (rule 4); each time it is read, a whole number where the program says a `Time` is, or a step
//! of a `migrate` that reads the row says one was, is read as the time it is, and a value where one says an `Option` is,
//! as `some` of it. A log that has neither reads as it is, at the cost of a look at the records that hold one.

use super::checkpoint::CheckpointData;
use super::event::{Event, text_of};
use super::rows::is_row_patch;
use crate::check::program::Program;
use crate::syntax::ast::SType;
use crate::value::{Rec, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

// The fields of a record, each with its kind.
type Fields<'p> = Vec<(&'p str, &'p SType)>;

/// Where a program's times and options are: in the records of each version, in what it shares, and in what its effects
/// take and give.
pub struct Earlier<'p> {
    prog: &'p Program,
    /// Of each record that holds one in any version, or a record that does, the fields that do, by the version, each
    /// with its kind.
    fields: HashMap<&'p str, HashMap<i64, Fields<'p>>>,
}

impl<'p> Earlier<'p> {
    /// Where the times and the options of a program are.
    #[must_use]
    pub fn of(prog: &'p Program) -> Earlier<'p> {
        let now = prog.records.keys().filter_map(|name| prog.record(name)).map(|record| {
            let fields: Fields = record.fields.iter().map(|field| (field.name.as_str(), &field.ty)).collect();
            (record.name.as_str(), prog.version.get(&record.name).copied().unwrap_or(1), fields)
        });
        let made = prog.made.iter().map(|((name, version), fields)| {
            (name.as_str(), *version, fields.iter().map(|(name, ty)| (name.as_str(), ty)).collect())
        });
        // The program's own version of a record is the one it declares, and not one a step says it makes.
        let versions: Vec<(&str, i64, Fields)> = made.chain(now).collect();
        let mut held: HashSet<&str> = HashSet::new();
        // A record that holds one that holds a time holds a time.
        loop {
            let before = held.len();
            for (name, _, fields) in &versions {
                if !held.contains(name) && fields.iter().any(|(_, ty)| holds(ty, &|name| held.contains(name))) {
                    held.insert(name);
                }
            }
            if held.len() == before {
                break;
            }
        }
        let mut fields: HashMap<&str, HashMap<i64, Fields>> = HashMap::new();
        for (name, version, mut found) in versions {
            if held.contains(name) {
                found.retain(|(_, ty)| holds(ty, &|name| held.contains(name)));
                fields.entry(name).or_default().insert(version, found);
            }
        }
        Earlier { prog, fields }
    }

    fn holds(&self, ty: &SType) -> bool {
        holds(ty, &|name| self.fields.contains_key(name))
    }

    // A value of a kind, when it is known, read as one written now; none when it is that already.
    fn read(&self, value: &Value, ty: Option<&SType>, schema: &HashMap<&str, i64>) -> Option<Value> {
        // A copy and a person's value are of the kind of what they hold.
        let ty = ty.and_then(|ty| match ty.name.as_str() {
            "Personal" | "Replica" => ty.args.first(),
            _ => Some(ty),
        });
        // The kind of each of what a list or an `Option` holds.
        let inner = ty.and_then(|ty| ty.args.first());
        if ty.is_some_and(|ty| ty.name == "Option")
            && !matches!(value, Value::Some(_) | Value::None | Value::Forgotten | Value::Personal(_))
        {
            let held = self.read(value, inner, schema).unwrap_or_else(|| value.clone());
            return Some(Value::Some(Arc::new(held)));
        }
        match value {
            Value::Int(at) if ty.is_some_and(|ty| ty.name == "Time") => Some(Value::Time(*at)),
            Value::List(_) => {
                if inner.is_some_and(|inner| !self.holds(inner)) {
                    return None;
                }
                value.map_changed(&mut |item| self.read(item, inner, schema))
            }
            Value::Some(_) => value.map_changed(&mut |item| self.read(item, inner, schema)),
            Value::Personal(_) => value.map_changed(&mut |item| self.read(item, ty, schema)),
            Value::Rec(rec) => {
                let (name, version) = match rec.ty() {
                    Some((name, version)) => (&**name, *version),
                    None => (ty.map_or("", |ty| ty.name.as_str()), 0),
                };
                let versions = self.fields.get(name)?;
                let now = || self.prog.version.get(name).copied().unwrap_or(1);
                let version = if version > 0 { version } else { schema.get(name).copied().unwrap_or_else(now) };
                // Of a version the program knows nothing of, nothing is.
                let fields = versions.get(&version)?.iter();
                let places = fields.filter_map(|(field, ty)| Some((rec.shape().position(field)?, *ty)));
                self.read_places(rec, schema, places)
            }
            _ => None,
        }
    }

    // A record with the values at these places read, each of its kind.
    fn read_places<'k>(
        &self,
        rec: &Rec,
        schema: &HashMap<&str, i64>,
        places: impl Iterator<Item = (usize, &'k SType)>,
    ) -> Option<Value> {
        let mut values: Option<Vec<Value>> = None;
        for (at, ty) in places {
            if let Some(next) = self.read(&rec.values()[at], Some(ty), schema) {
                values.get_or_insert_with(|| rec.values().to_vec())[at] = next;
            }
        }
        values.map(|values| Value::Rec(rec.with_values(values.into_iter())))
    }

    // What was before a write and after it, each of a kind.
    fn read_change(&self, change: &Rec, ty: Option<&SType>, schema: &HashMap<&str, i64>) -> Option<Value> {
        let places = ["before", "after"].into_iter().filter_map(|side| change.shape().position(side)).zip([ty; 2]);
        self.read_places(change, schema, places.filter_map(|(at, ty)| Some((at, ty?))))
    }

    // Arguments of an effect, each of the kind of its parameter.
    fn read_args(&self, effect: &str, args: &mut Value, schema: &HashMap<&str, i64>) {
        let Some(effect) = self.prog.effect(effect) else { return };
        let mut params = effect.params.iter().filter(|param| !param.secret);
        let next = args.map_changed(&mut |arg| self.read(arg, params.next().map(|param| &param.ty), schema));
        if let Some(next) = next {
            *args = next;
        }
    }

    // A write of a shared value: its rows, what was before it and after, or itself.
    fn read_write(&self, name: &str, value: &Value, schema: &HashMap<&str, i64>) -> Option<Value> {
        let ty = self.prog.kept.get(name);
        match value {
            Value::Rec(rec) if is_row_patch(value) => {
                let row = ty.and_then(|ty| ty.args.first());
                if row.is_some_and(|row| !self.holds(row)) {
                    return None;
                }
                let (at, rows) =
                    rec.iter().enumerate().find_map(|(at, (key, rows))| (**key == *"rows").then_some((at, rows)))?;
                let next = rows.map_changed(&mut |item| match item {
                    Value::Rec(rec) => self.read_change(rec, row, schema),
                    _ => None,
                })?;
                let mut values = rec.values().to_vec();
                values[at] = next;
                Some(Value::Rec(rec.with_values(values.into_iter())))
            }
            Value::Rec(rec) if rec.ty().is_none() && rec.len() == 2 && rec.get("after").is_some() => {
                self.read_change(rec, ty, schema)
            }
            other => self.read(other, ty, schema),
        }
    }

    /// An event, read as one written now.
    #[must_use]
    pub fn event(&self, mut event: Event) -> Event {
        let versions = Arc::clone(&event.schema);
        let schema: HashMap<&str, i64> = versions.iter().map(|(name, version)| (name.as_str(), *version)).collect();
        self.read_args(&event.name, &mut event.args, &schema);
        if let Some(next) = self.read(&event.result, self.prog.gives.get(&event.name), &schema) {
            event.result = next;
        }
        if let Value::Rec(writes) = &event.writes {
            let mut values: Option<Vec<Value>> = None;
            for (at, (name, value)) in writes.iter().enumerate() {
                if let Some(next) = self.read_write(name, value, &schema) {
                    values.get_or_insert_with(|| writes.values().to_vec())[at] = next;
                }
            }
            if let Some(values) = values {
                event.writes = Value::Rec(writes.with_values(values.into_iter()));
            }
        }
        let schedule = event.schedule.map_changed(&mut |op| {
            let Value::Rec(rec) = op else { return None };
            let mut any = false;
            let values: Vec<Value> = rec
                .iter()
                .map(|(key, value)| {
                    let effect = match &**key {
                        "args" => text_of(op, "name"),
                        "undoArgs" => text_of(op, "undo"),
                        "thenArgs" => text_of(op, "then"),
                        _ => return value.clone(),
                    };
                    let mut args = value.clone();
                    self.read_args(effect, &mut args, &schema);
                    any |= args != *value;
                    args
                })
                .collect();
            any.then(|| Value::Rec(rec.with_values(values.into_iter())))
        });
        if let Some(schedule) = schedule {
            event.schedule = schedule;
        }
        event
    }

    /// A checkpoint, read as one written now.
    #[must_use]
    pub fn checkpoint(&self, mut data: CheckpointData) -> CheckpointData {
        let versions = data.schema.clone();
        let schema: HashMap<&str, i64> = versions.iter().map(|(name, version)| (name, *version)).collect();
        let names: Vec<String> = data.shared.keys().map(str::to_string).collect();
        for (name, value) in names.iter().zip(data.shared.values_mut()) {
            if let Some(next) = self.read(value, self.prog.kept.get(name), &schema) {
                *value = next;
            }
        }
        let args = |effect: &str, args: &mut Vec<Value>| {
            let mut held = Value::List(std::mem::take(args).into());
            self.read_args(effect, &mut held, &schema);
            *args = held.items().iter().cloned().collect();
        };
        for job in &mut data.pending {
            args(&job.name, &mut job.args);
        }
        for job in &mut data.outbox {
            args(&job.name, &mut job.args);
            args(&job.else_name, &mut job.else_args);
            args(&job.then_name, &mut job.then_args);
        }
        data
    }
}

// Whether a kind holds a time or an option, or a record that does.
fn holds(ty: &SType, record: &impl Fn(&str) -> bool) -> bool {
    ty.name == "Time" || ty.name == "Option" || record(&ty.name) || ty.args.iter().any(|arg| holds(arg, record))
}

/// A value as the hash of a message's arguments holds it, written as before format 6, so a message an earlier build sent
/// is known by its hash: a time as a whole number, and what an `Option` holds as itself, unless it is another's `none` or
/// `some`; none when it is so already.
#[must_use]
pub fn as_before(value: &Value) -> Option<Value> {
    match value {
        Value::Time(at) => Some(Value::Int(*at)),
        Value::Some(held) if !matches!(**held, Value::None | Value::Some(_)) => {
            Some(as_before(held).unwrap_or_else(|| Value::clone(held)))
        }
        other => other.map_changed(&mut as_before),
    }
}

// How many forms of the arguments of one message are tried: more only when many of them are options in options.
const FORMS: usize = 64;

/// The arguments of a message in each other form an earlier build may have hashed them in. It kept what an `Option`
/// holds as the program wrote it, `4` or `some(4)`, so the hash of a message it sent may be of either, where that of one
/// sent now is always of the first (`as_before`). Each form is given as arguments whose hash as of now is the hash it had.
#[must_use]
pub fn other_forms(args: &[Value]) -> Vec<Vec<Value>> {
    let mut forms: Vec<Vec<Value>> = vec![Vec::new()];
    for arg in args {
        let deepest = somes(arg);
        let mut ways = vec![arg.clone()];
        for left in 0..=deepest {
            let way = with_somes(arg, left + 1).unwrap_or_else(|| arg.clone());
            if deepest > 0 && !ways.contains(&way) {
                ways.push(way);
            }
        }
        forms = forms
            .iter()
            .flat_map(|form| ways.iter().map(|way| [&form[..], std::slice::from_ref(way)].concat()))
            .collect();
        forms.truncate(FORMS);
    }
    // The first is that of the arguments as they are.
    forms.remove(0);
    forms
}

// How many `some` are around what the deepest option in a value holds, as `some(some(4))` has two; none around a `none`.
fn somes(value: &Value) -> usize {
    let (around, held) = unwrapped(value);
    let mut deepest = if matches!(held, Value::None) { 0 } else { around };
    let _ = held.map_changed(&mut |child| {
        deepest = deepest.max(somes(child));
        None
    });
    deepest
}

// A value with at most so many `some` around what each option in it holds; none when it is so already.
fn with_somes(value: &Value, most: usize) -> Option<Value> {
    let (around, held) = unwrapped(value);
    if around == 0 || matches!(held, Value::None) {
        return value.map_changed(&mut |child| with_somes(child, most));
    }
    // One more than an option had is what is hashed as all it had.
    let left = most.min(around + 1);
    let inner = held.map_changed(&mut |child| with_somes(child, most));
    if left == around && inner.is_none() {
        return None;
    }
    let mut out = inner.unwrap_or_else(|| held.clone());
    for _ in 0..left {
        out = Value::Some(std::sync::Arc::new(out));
    }
    Some(out)
}

fn unwrapped(value: &Value) -> (usize, &Value) {
    let (mut around, mut held) = (0, value);
    while let Value::Some(inner) = held {
        around += 1;
        held = inner;
    }
    (around, held)
}
