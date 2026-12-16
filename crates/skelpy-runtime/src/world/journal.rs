//! The journal (docs/design/storage.md): the state of a program is what its log's events fold to, from the start of
//! each shared name, each write migrated to the version of its record now; and what waits, the jobs of `after` and the
//! messages, is read back from the events that sent them and the events that took them.

use super::World;
use super::scope::Mode;
use skelpy_core::log::event::{CROSS, Event, carried_key, foreign_deliveries, replay_pending};
use skelpy_core::log::outbox::{Outbox, fold_crossings};
use skelpy_core::log::rows::{RowFold, is_row_patch};
use skelpy_core::value::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// What a log says besides its events: where it stood when it was last written whole, the identity of each gate, and
/// the people whose forget is done.
#[derive(Clone, Debug, Default)]
pub struct Root {
    /// The number of its last event.
    pub seq: i64,
    /// The time of its last event.
    pub time: i64,
    /// The next identity to hand out.
    pub next: i64,
    /// Each gate's identity, by its name.
    pub gates: Vec<(String, Value)>,
    /// The people forgotten, by their hex.
    pub forgotten: Vec<String>,
}

/// A write of an event as the state takes it: the value after, of a write that says what was before and after.
fn committed(value: &Value) -> &Value {
    match value {
        Value::Rec(rec) if rec.fields.len() == 2 => match (rec.get("before"), rec.get("after")) {
            (Some(_), Some(after)) => after,
            _ => value,
        },
        _ => value,
    }
}

impl World {
    /// The same program started again from this one's log, as a server that stopped and started: what was in memory and
    /// not in the log is gone, and the outbox and the jobs are read back from the log. What is outside the program
    /// stays: the keys of its people, and the windows of a test, which are its people.
    #[must_use]
    pub fn restarted(&self) -> World {
        let mut next = World::new(self.prog.clone(), self.ids);
        next.keys = self.keys.clone();
        next.logs.echo = self.logs.echo;
        next.delivery.auto = self.delivery.auto;
        next.st.starts.clone_from(&self.st.starts);
        let root = self.root();
        next.read_log(&root, self.st.log.clone());
        let windows: Vec<(Arc<str>, Value)> =
            self.st.sessions.named().map(|(name, state)| (name.clone(), state.id.clone())).collect();
        for (name, id) in windows {
            next.session(&name, Some(id));
        }
        // The people of a test were given their identities in memory, and keep them: none is handed out twice.
        next.next_id = next.next_id.max(self.next_id);
        next.last_outcome = self.last_outcome.clone();
        next
    }

    /// What this world's log says besides its events.
    #[must_use]
    pub fn root(&self) -> Root {
        let mut forgotten: Vec<String> = self.st.forget_done.iter().cloned().collect();
        forgotten.sort_unstable();
        Root {
            seq: self.st.seq,
            time: self.st.time,
            next: i64::from(self.next_id),
            gates: self.st.gates.iter().map(|(name, id)| (name.to_string(), id.clone())).collect(),
            forgotten,
        }
    }

    /// The events of a log read into this world, which has done nothing yet: its state folded from them, and what waits
    /// read back from them.
    pub fn read_log(&mut self, root: &Root, events: Vec<Event>) {
        self.st.seq = root.seq;
        self.st.time = root.time;
        for event in &events {
            self.st.seq = self.st.seq.max(event.seq);
            self.st.time = self.st.time.max(event.time);
        }
        let next = events.iter().map(|event| event.next).fold(root.next, i64::max);
        self.next_id = u32::try_from(next.max(1)).unwrap_or(u32::MAX);
        // A gate the log knows keeps its identity, which a person's `allow` and the gate's answered messages hold.
        for (name, id) in &mut self.st.gates {
            if let Some((_, known)) = root.gates.iter().find(|(gate, _)| **gate == **name) {
                id.clone_from(known);
            }
        }
        self.fold(&events);
        self.st.pending = replay_pending(&events, Vec::new());
        self.gate_keys = events.iter().map(|event| event.gate_key.clone()).filter(|key| !key.is_empty()).collect();
        self.done_cross = self
            .gate_keys
            .iter()
            .filter(|key| key.starts_with(CROSS))
            .map(|key| carried_key(key).to_string())
            .collect();
        self.cross_hash = HashMap::new();
        self.st.outbox = fold_crossings(&events, Outbox::default(), &mut self.done_cross, &mut self.cross_hash, false);
        self.st.forget_done = root.forgotten.iter().cloned().collect();
        self.deliveries = foreign_deliveries(&events, &[]);
        for event in &events {
            self.note_release(event);
        }
        self.st.log = events;
        self.reindex();
        for at in 0..self.every.len() {
            let name = self.c.everies[self.every[at].at_job()].name.clone();
            let last =
                self.st.log.iter().rev().find(|event| *event.name == *name).map_or(self.st.time, |event| event.time);
            self.every[at].due_after(&self.c, last);
        }
    }

    // The state the events fold to, from what each name starts with: a collection written by its rows is followed by
    // its rows, so a long log is applied to one list and not to a copy of it each time.
    fn fold(&mut self, events: &[Event]) {
        let mut folds: HashMap<usize, RowFold> = HashMap::new();
        for event in events {
            let Value::Rec(writes) = &event.writes else { continue };
            let schema: HashMap<&str, i64> =
                event.schema.iter().map(|(name, version)| (name.as_str(), *version)).collect();
            for (name, value) in &writes.fields {
                // A name the program gave up with `retired` is read by nothing: its history stays in the log.
                if self.prog.retired.contains(name) {
                    continue;
                }
                let Some(&at) = self.c.shared_at.get(&**name) else { continue };
                if !is_row_patch(value) {
                    folds.remove(&at);
                    let value = self.migrate(committed(value).clone(), &schema);
                    self.st.shared[at] = value;
                    continue;
                }
                let rows: Vec<Value> = value
                    .field("rows")
                    .map(|rows| {
                        rows.items()
                            .iter()
                            .map(|item| {
                                let id = item.field("id").cloned().unwrap_or_default();
                                let before = self.migrate(item.field("before").cloned().unwrap_or_default(), &schema);
                                let after = self.migrate(item.field("after").cloned().unwrap_or_default(), &schema);
                                skelpy_core::log::event::record(vec![("id", id), ("before", before), ("after", after)])
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let patch = skelpy_core::log::event::record(vec![
                    ("k", Value::text("rows")),
                    ("rows", Value::List(rows.into())),
                ]);
                let shared = &self.st.shared;
                folds.entry(at).or_insert_with(|| RowFold::new(Some(&shared[at]))).apply(&patch);
            }
        }
        for (at, fold) in folds {
            self.st.shared[at] = fold.finish();
        }
        for keyed in &mut self.st.keyed {
            *keyed = None;
        }
    }

    // A value of a log brought to the versions of its records now, step by step, each step of `migrate` reading the
    // fields of the row it is given. The organisation a row belongs to goes from the row before to the row after,
    // unless the step says it.
    fn migrate(&mut self, value: Value, schema: &HashMap<&str, i64>) -> Value {
        match value {
            Value::List(_) | Value::Some(_) | Value::Personal(_) => {
                value.map_children(&mut |child| self.migrate(child, schema))
            }
            Value::Rec(rec) if rec.ty.is_some() => {
                let (name, ver) = rec.ty.clone().unwrap_or_default();
                let now = self.prog.version.get(&*name).copied().unwrap_or(1);
                let mut version = if ver > 0 { ver } else { schema.get(&*name).copied().unwrap_or(now) };
                let mut current = Value::Rec(rec);
                let c = self.c.clone();
                while version < now {
                    let Some(step) = c
                        .migrates
                        .iter()
                        .find(|step| *step.record == *name && step.from == version && step.to == version + 1)
                    else {
                        break;
                    };
                    let args: Vec<Value> = step
                        .fields
                        .iter()
                        .map(|field| current.field(field).map_or(Value::None, |v| v.reveal().clone()))
                        .collect();
                    let Ok(Value::Rec(made)) = self.eval_with(step.func, args, Mode::Migrate(step.to)) else { break };
                    let mut made = Arc::unwrap_or_clone(made);
                    if let Some(tenant) = &self.prog.tenant
                        && made.get(&tenant.field).is_none()
                        && let Some(kept) = current.field(&tenant.field)
                    {
                        made.fields.push((tenant.field.as_str().into(), kept.clone()));
                    }
                    made.ty = Some((name.clone(), step.to));
                    current = Value::Rec(Arc::new(made));
                    version = step.to;
                }
                current
            }
            other => other,
        }
    }

    // What an event let out by `declassify`, kept by the line of the release, so a total after a restart still differs
    // by as many rows from every earlier one.
    pub(crate) fn note_release(&mut self, event: &Event) {
        let Some(Value::Text(key)) = event.declassify.field("key") else { return };
        let rows: HashSet<String> = event
            .declassify
            .field("contributors")
            .map(|rows| {
                rows.items()
                    .iter()
                    .filter_map(|row| match row {
                        Value::Text(text) => Some(text.to_string()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.rel.past.entry(key.to_string()).or_default().push(rows);
    }
}
