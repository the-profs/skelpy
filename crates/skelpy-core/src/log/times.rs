//! The times of a log written before a `Time` was a kind of its own, which hold them as the whole numbers of their
//! milliseconds. The log is not written again (rule 4); each time it is read, a whole number where the program says a
//! `Time` is, or a step of a `migrate` that reads the row says one was, is read as the time it is. A log that has none
//! of them reads as it is, at the cost of a look at the records that hold one.

use super::checkpoint::CheckpointData;
use super::event::{Event, text_of};
use super::rows::is_row_patch;
use crate::check::program::Program;
use crate::syntax::ast::SType;
use crate::value::{Rec, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Where a program's times are: in the records of each version, in what it shares, and in what its effects take and
/// give.
pub struct Times<'p> {
    prog: &'p Program,
    /// The records of any version that hold a time, or a record that does.
    dated: HashSet<&'p str>,
}

impl<'p> Times<'p> {
    /// Where the times of a program are.
    #[must_use]
    pub fn of(prog: &'p Program) -> Times<'p> {
        let kinds: Vec<(&str, &SType)> = prog
            .records
            .keys()
            .filter_map(|name| prog.record(name))
            .flat_map(|record| record.fields.iter().map(|field| (record.name.as_str(), &field.ty)))
            .chain(prog.made.iter().flat_map(|((name, _), fields)| fields.iter().map(|(_, ty)| (name.as_str(), ty))))
            .collect();
        let mut dated: HashSet<&str> = HashSet::new();
        // A record that holds one that holds a time holds a time.
        loop {
            let before = dated.len();
            for (name, ty) in &kinds {
                if !dated.contains(name) && holds(ty, &dated) {
                    dated.insert(name);
                }
            }
            if dated.len() == before {
                return Times { prog, dated };
            }
        }
    }

    // The kinds of the fields of a record at a version; none for a version the program knows nothing of.
    fn fields(&self, name: &str, version: i64) -> Vec<(&'p str, &'p SType)> {
        let prog = self.prog;
        if version == prog.version.get(name).copied().unwrap_or(1) {
            return prog
                .record(name)
                .map(|record| record.fields.iter().map(|field| (field.name.as_str(), &field.ty)).collect())
                .unwrap_or_default();
        }
        prog.made
            .get(&(name.to_string(), version))
            .map(|fields| fields.iter().map(|(name, ty)| (name.as_str(), ty)).collect())
            .unwrap_or_default()
    }

    // A value of a kind, when it is known, with its times read as times; none when there is none to read.
    fn read(&self, value: &Value, ty: Option<&SType>, schema: &HashMap<&str, i64>) -> Option<Value> {
        // A copy and a person's value are of the kind of what they hold.
        let ty = ty.and_then(|ty| match ty.name.as_str() {
            "Personal" | "Replica" => ty.args.first(),
            _ => Some(ty),
        });
        // The kind of each of what a list or an `Option` holds.
        let inner = ty.and_then(|ty| ty.args.first());
        match value {
            Value::Int(at) if ty.is_some_and(|ty| ty.name == "Time") => Some(Value::Time(*at)),
            Value::List(_) => {
                if inner.is_some_and(|inner| !holds(inner, &self.dated)) {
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
                if !self.dated.contains(name) {
                    return None;
                }
                let now = || self.prog.version.get(name).copied().unwrap_or(1);
                let version = if version > 0 { version } else { schema.get(name).copied().unwrap_or_else(now) };
                let fields = self.fields(name, version);
                self.read_fields(rec, schema, |field| fields.iter().find(|(name, _)| *name == field).map(|(_, ty)| *ty))
            }
            _ => None,
        }
    }

    fn read_fields<'k>(
        &self,
        rec: &Rec,
        schema: &HashMap<&str, i64>,
        kind: impl Fn(&str) -> Option<&'k SType>,
    ) -> Option<Value> {
        let mut values: Option<Vec<Value>> = None;
        for (at, (field, value)) in rec.iter().enumerate() {
            if let Some(next) = self.read(value, kind(field), schema) {
                values.get_or_insert_with(|| rec.values().to_vec())[at] = next;
            }
        }
        values.map(|values| Value::Rec(rec.with_values(values.into_iter())))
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
        let each = |rec: &Rec, ty: Option<&SType>| self.read_fields(rec, schema, |_| ty);
        match value {
            Value::Rec(rec) if is_row_patch(value) => {
                let row = ty.and_then(|ty| ty.args.first());
                if row.is_some_and(|row| !holds(row, &self.dated)) {
                    return None;
                }
                let (at, rows) =
                    rec.iter().enumerate().find_map(|(at, (key, rows))| (**key == *"rows").then_some((at, rows)))?;
                let next =
                    rows.map_changed(&mut |item| if let Value::Rec(rec) = item { each(rec, row) } else { None })?;
                let mut values = rec.values().to_vec();
                values[at] = next;
                Some(Value::Rec(rec.with_values(values.into_iter())))
            }
            Value::Rec(rec) if rec.ty().is_none() && rec.len() == 2 && rec.get("after").is_some() => each(rec, ty),
            other => self.read(other, ty, schema),
        }
    }

    /// An event with its times read as times.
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

    /// A checkpoint with its times read as times.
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

// Whether a kind holds a time, or a record that does.
fn holds(ty: &SType, dated: &HashSet<&str>) -> bool {
    ty.name == "Time" || dated.contains(ty.name.as_str()) || ty.args.iter().any(|arg| holds(arg, dated))
}

/// A value as the hash of a message's arguments holds it, a time as the whole number it was before it was a kind of its
/// own, so a message an earlier build sent is known by its hash; none when it holds no time.
#[must_use]
pub fn undated(value: &Value) -> Option<Value> {
    match value {
        Value::Time(at) => Some(Value::Int(*at)),
        other => other.map_changed(&mut undated),
    }
}
