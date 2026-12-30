//! The journal (docs/design/storage.md): the state of a program is what its log's events fold to, from the start of
//! each shared name, each write migrated to the version of its record now; and what waits, the jobs of `after` and the
//! messages, is read back from the events that sent them and the events that took them.

use super::World;
use super::checkpoint::{Base, note_runs};
use super::reach::Reached;
use super::scope::Mode;
use super::tenant::kept;
use crate::log::keyfile::Held as KeysHeld;
use crate::log::keys::{Keys, Sealed, open_value};
use crate::log::lost;
use crate::log::old::read_old;
use skelpy_core::check::given::Said;
use skelpy_core::check::program::Program;
use skelpy_core::check::schema::{RecordHeader, logged_records, schema_problems};
use skelpy_core::check::types::is_kind;
use skelpy_core::check::value_kind::{argument_error, kind_error, said_error};
use skelpy_core::log::checkpoint::{CheckpointData, GATE_HOUR_MS};
use skelpy_core::log::earlier::Earlier;
use skelpy_core::log::entries::{apply_entries, is_entry_patch};
use skelpy_core::log::event::{
    CROSS, Event, LOG_FORMAT, carried_key, event_from, foreign_deliveries, forgotten_by, int_of, text_of, texts_of,
};
use skelpy_core::log::frame::{Damage, Scanned, frame_kind, framed, legacy_frames, scan_frames};
use skelpy_core::log::items::{apply_items, is_item_patch};
use skelpy_core::log::jobs::Jobs;
use skelpy_core::log::kinds::kind_hashes;
use skelpy_core::log::outbox::{Outbox, fold_crossings};
use skelpy_core::log::rename::{Renames, rename_event, rename_field};
use skelpy_core::log::rows::{RowFold, is_row_patch};
use skelpy_core::log::sent::Sent;
use skelpy_core::syntax::ast::SType;
use skelpy_core::syntax::show::show_type;
use skelpy_core::value::personal::{Mark, sealed};
use skelpy_core::value::{Personal, Rec, Value};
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
    /// When a server first had each job of `every` that had not run yet, by the job's key; none in the root of a log
    /// written before events said which job of a period they ran.
    pub placed: Option<Vec<(String, i64)>>,
}

// What keeps a row the last step of a migration made from being a row of its record now: a field it lacks, a field the
// record does not have, or a field of another kind. A field the compiler adds, which a step may leave out, is not asked.
fn unlike_record(prog: &Program, kind: &SType, row: &Value) -> Option<String> {
    let record = prog.record(&kind.name)?;
    let used = Said::new(kind).used(&record.kinds);
    let Value::Rec(rec) = row else { return Some(format!("it is {}, and not a record", row.kind_name())) };
    for field in &record.fields {
        match rec.get(&field.name) {
            None if field.implicit => {}
            None => return Some(format!("it has no {}", field.name)),
            Some(value) => {
                if let Some(why) = said_error(prog, value, used.place(&field.ty)) {
                    return Some(format!("its {} is {why}", field.name));
                }
            }
        }
    }
    rec.iter()
        .find(|(key, _)| !record.fields.iter().any(|field| *field.name == ***key))
        .map(|(key, _)| format!("{key} is not a field of {}", kind.name))
}

/// The value after a write of the whole of a name, which says what was before and after it; none of a patch, which
/// says what it changed, and of a write of a log written before a write said both.
fn committed(value: &Value) -> Option<&Value> {
    match value {
        Value::Rec(rec) if rec.len() == 2 && rec.get("before").is_some() => rec.get("after"),
        _ => None,
    }
}

impl World {
    /// The same program started again from this one's log, as a server that stopped and started: what was in memory and
    /// not in the log is gone, and the outbox and the jobs are read back from the log. What is outside the program
    /// stays: the keys of its people, and the windows of a test, which are its people.
    #[must_use]
    pub fn restarted(&self) -> World {
        let mut next = World::made(self.prog.clone(), self.c.clone(), self.ids, self.origin.clone(), self.node_again());
        // What is outside the program stays: its databases.
        next.outside = self.outside.sharing();
        if matches!(self.ids, super::Ids::Seeded(_)) {
            next.opened = self.opened + 1;
        }
        next.begun = self.begun;
        next.keys = self.keys.clone();
        next.logs.echo = self.logs.echo;
        next.delivery.auto = self.delivery.auto;
        // What a test said its state starts from is in no event, and is what the events are folded over.
        for (at, start) in self.st.starts.iter().enumerate() {
            if let Some(start) = start {
                next.start_at(at, start.clone());
            }
        }
        let root = self.root();
        // A world that stands on a checkpoint reads the events before it from its store, as a server started again does.
        let events = self.history().unwrap_or_else(|_| self.st.log.clone());
        next.read_log(&root, events);
        let windows: Vec<(Arc<str>, Value)> = self
            .st
            .sessions
            .named()
            .filter(|(_, state)| state.remote.is_none())
            .map(|(name, state)| (name.clone(), state.id.clone()))
            .collect();
        for (name, id) in windows {
            next.session(&name, Some(id));
        }
        // The people of a test were given their identities in memory, and keep them: none is handed out twice.
        next.next_id = next.next_id.max(self.next_id);
        next.test = self.test.again();
        next.logs.lines.clone_from(&self.logs.lines);
        next
    }

    /// What waits, as a checkpoint keeps it: each job of `after` without a key, and each message not yet settled.
    #[must_use]
    pub fn waiting(&self) -> Vec<Value> {
        let jobs = self.st.pending.iter().map(|(_, job)| {
            skelpy_core::log::event::record(vec![
                ("name", Value::text(job.name.as_str())),
                ("args", Value::List(job.args.clone().into())),
                ("at", Value::Int(job.at)),
                ("owner", job.owner.as_deref().map_or(Value::None, Value::text)),
                ("tenant", job.tenant.clone().unwrap_or(Value::None)),
            ])
        });
        let messages = self.st.outbox.iter().map(|(_, crossing)| skelpy_core::log::event::crossing_value(crossing));
        jobs.chain(messages).collect()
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
            placed: Some(self.placed.iter().map(|(key, at)| (key.clone(), *at)).collect()),
        }
    }

    /// The events of a log read into this world, which has done nothing yet: its state folded from them, and what waits
    /// read back from them.
    pub fn read_log(&mut self, root: &Root, events: Vec<Event>) {
        self.read_from(root, None, events);
    }

    /// The events of a log read into this world, which has done nothing yet, after the checkpoint `start` when there is
    /// one, which stands for the events before it, under the names the program gives now.
    pub(crate) fn read_from(&mut self, root: &Root, start: Option<&CheckpointData>, events: Vec<Event>) {
        self.st.seq = root.seq.max(start.map_or(0, |start| start.seq));
        self.st.time = root.time.max(start.map_or(0, |start| start.time));
        for event in &events {
            self.st.seq = self.st.seq.max(event.seq);
            self.st.time = self.st.time.max(event.time);
        }
        let next =
            events.iter().map(|event| event.next).fold(root.next.max(start.map_or(0, |start| start.next_id)), i64::max);
        self.next_id = u32::try_from(next.max(1)).unwrap_or(u32::MAX);
        // A gate the log knows keeps its identity, which a person's `allow` and the gate's answered messages hold.
        let known: Vec<(String, Value)> = match start {
            Some(start) => start.gate_ids.iter().map(|(name, id)| (name.to_string(), id.clone())).collect(),
            None => root.gates.clone(),
        };
        for (name, id) in &mut self.st.gates {
            if let Some((_, held)) = known.iter().find(|(gate, _)| **gate == **name) {
                id.clone_from(held);
            }
        }
        if let Some(start) = start {
            // The state the checkpoint kept, at the versions of its records now.
            let of = Written::of_checkpoint(start);
            for (name, value) in start.shared.iter() {
                if let Some(&at) = self.c.shared_at.get(name) {
                    self.st.shared[at] = self.migrate(value.clone(), &of);
                    self.st.written[at] = true;
                }
            }
        }
        self.fold(&events);
        self.st.pending = Jobs::from(start.map(|start| start.pending.clone()).unwrap_or_default());
        for event in &events {
            self.st.pending.replay(event);
        }
        // Each key a gate took, with when: those the checkpoint kept by the hour each was taken in, and those of the
        // events after it at their times. A checkpoint written before the keys were kept by the hour kept them without
        // their times, and they are taken as of its time; a crossing's key is kept by its text.
        self.gate_keys = super::gatekeys::GateKeys::new(&self.prog);
        if let Some(start) = start {
            for hour in &start.gate_hours {
                self.gate_keys.restore(hour);
            }
            for key in start.gate_keys.iter().filter(|key| !key.starts_with(CROSS)) {
                self.gate_keys.take(key, start.time);
            }
        }
        for event in &events {
            if !event.gate_key.is_empty() && !event.gate_key.starts_with(CROSS) {
                self.gate_keys.take(&event.gate_key, event.time);
            }
        }
        self.gate_keys.let_go(self.st.now());
        self.sent = start.map_or_else(Sent::default, |start| sent_of(&self.prog, start));
        let outbox = start.map_or_else(Outbox::default, |start| Outbox::from(start.outbox.clone()));
        self.st.outbox = fold_crossings(&events, outbox, &mut self.sent, false);
        self.sent.pass(self.st.time);
        self.st.forget_done = root
            .forgotten
            .iter()
            .cloned()
            .chain(start.map(|start| start.forget_done.clone()).unwrap_or_default())
            .collect();
        // Whom the events forgot, whether or not the stop of a process left the root to say it: what they gave since is
        // found again below.
        self.st.forget_done.extend(events.iter().flat_map(forgotten_by));
        self.deliveries = foreign_deliveries(&events, start.map_or(&[], |start| &start.deliveries));
        if let Some(start) = start {
            for (key, sets) in start.released.iter() {
                self.rel.past.insert(key.to_string(), sets.iter().map(|rows| rows.iter().cloned().collect()).collect());
                self.rel.restored(key, start.time);
            }
        }
        for event in &events {
            self.note_release(event);
        }
        self.recall_answers(start, &events);
        self.base = start.map(|start| Base {
            count: start.events,
            seq: start.seq,
            marks: self.opening_marks(start),
            every_last: start.every_last.iter().map(|(key, at)| (key.to_string(), *at)).collect(),
        });
        self.st.log = events;
        self.reindex();
        self.recall_every(root);
    }

    // When each job of `every` is next due: after its last run, as the event of the run says it, or, of one that has not
    // run, after a server first had it, as the root says. In a log written before events said which job of a period they
    // ran, its last run is taken to be the last time the clock ran its effect.
    fn recall_every(&mut self, root: &Root) {
        self.placed = root.placed.iter().flatten().cloned().collect();
        let mut ran: HashMap<String, i64> = HashMap::new();
        if let Some(base) = &self.base {
            ran.extend(base.every_last.iter().map(|(key, at)| (key.clone(), *at)));
        }
        for event in self.st.log.iter().filter(|event| self.is_clock(&event.caller)) {
            note_runs(event, &mut |key| {
                ran.insert(key, event.time);
            });
        }
        let c = self.c.clone();
        for job in &mut self.every {
            let last = ran.get(&format!("job:{}", job.key)).copied().max(self.placed.get(&job.key).copied());
            if let Some(last) = last {
                job.due_after(&c, last);
            } else if root.placed.is_none()
                && let Some(last) = ran.get(&format!("clock:{}", c.everies[job.at_job()].name)).copied()
            {
                self.placed.insert(job.key.clone(), last);
                job.due_after(&c, last);
            } else {
                *job = job.clone().after(&c, self.st.time);
            }
        }
    }

    // Each call that committed with an id is answered again from its event, and never run again, with when each was
    // answered: those the checkpoint stands for at the end of the hour it says, or, of a checkpoint that says none, at
    // its time. The calls of the events after the checkpoint are among them whether or not their windows had heard
    // their answers, which no event says: a window that connects again says the last it heard once more.
    fn recall_answers(&mut self, start: Option<&CheckpointData>, events: &[Event]) {
        let mut answered: Vec<(i64, String, i64)> = start
            .map(|start| {
                let at = |seq: i64| {
                    let hour = start.answered_hours.partition_point(|(_, first)| *first <= seq).checked_sub(1);
                    hour.map_or(start.time, |hour| (start.answered_hours[hour].0 + GATE_HOUR_MS - 1).min(start.time))
                };
                start.answered.iter().map(|(key, seq)| (at(*seq), key.to_string(), *seq)).collect()
            })
            .unwrap_or_default();
        answered.sort_by_key(|(_, _, seq)| *seq);
        answered.extend(
            events
                .iter()
                .filter(|event| !event.call.is_empty())
                .map(|event| (event.time, skelpy_core::log::event::call_key(&event.caller, &event.call), event.seq)),
        );
        // Of two events of one id, a call made again once its id was let go of, the later stands.
        self.answers.answered = answered.iter().map(|(_, key, seq)| (key.clone(), *seq)).collect();
        self.answers.answered_at = answered
            .into_iter()
            .filter(|(_, key, seq)| self.answers.answered.get(key) == Some(seq))
            .map(|(at, key, seq)| (seq, (at, key)))
            .collect();
        self.let_go_of_old_answers();
    }

    // Where each person's values are in the events before a checkpoint, of those a key still opens: one written before a
    // forget, or in a copy put back after it, says where values are that no longer open, which are no one's.
    fn opening_marks(&self, start: &CheckpointData) -> HashMap<String, Vec<String>> {
        let first = self.keys.first_sealed();
        let mut marks = HashMap::new();
        for (person, places) in start.marks.iter() {
            let Some(from) = first.get(person) else { continue };
            let opens = |place: &&String| super::checkpoint::log_seq(place).is_none_or(|seq| seq >= *from);
            let places: Vec<String> = places.iter().filter(opens).cloned().collect();
            if !places.is_empty() {
                marks.insert(person.to_string(), places);
            }
        }
        marks
    }

    /// The state as it was at an instant: what the events up to it fold to, from what each name starts with, for a
    /// server that shows it, `--at`, and keeps no log.
    ///
    /// # Errors
    /// When the events before the checkpoint the world opened from do not read.
    pub fn rewind(&mut self, until: i64) -> Result<(), String> {
        let events: Vec<Event> = self.history()?.into_iter().take_while(|event| event.time <= until).collect();
        self.st.shared = self.fresh().st.shared;
        // A log whose archive no longer holds every event is worked out from the newest checkpoint at or before the
        // instant, when no event between was removed.
        if let Some(mut rewinding) = self.rewinding.take() {
            let start = rewinding.newest_at(&self.prog, &self.keys, until);
            let gap = start.as_ref().is_none_or(|start| {
                rewinding.removed.iter().any(|(last, first_time)| {
                    i64::try_from(*last).unwrap_or(i64::MAX) > start.seq && *first_time <= until
                })
            });
            self.rewinding = Some(rewinding);
            let Some(start) = start.filter(|_| !gap) else {
                return Err(
                    "the log no longer holds every event before that instant, as its program keeps events with nothing of a person's in them for a time".into(),
                );
            };
            let of = Written::of_checkpoint(&start);
            for (name, value) in start.shared.iter() {
                if let Some(&at) = self.c.shared_at.get(name) {
                    self.st.shared[at] = self.migrate(value.clone(), &of);
                }
            }
            let after: Vec<Event> = events.into_iter().filter(|event| event.seq > start.seq).collect();
            self.fold(&after);
            self.reindex();
            self.st.unsee();
            return Ok(());
        }
        self.fold(&events);
        self.reindex();
        self.st.unsee();
        Ok(())
    }

    // The state the events fold to, from what each name starts with: a collection written by its rows is followed by
    // its rows, so a long log is applied to one list and not to a copy of it each time.
    fn fold(&mut self, events: &[Event]) {
        let mut folds: HashMap<usize, RowFold> = HashMap::new();
        for event in events {
            let Value::Rec(writes) = &event.writes else { continue };
            let of = Written::of_event(event);
            for (name, value) in writes.iter() {
                // A name the program gave up with `retired` is read by nothing: its history stays in the log.
                if self.prog.retired.contains(name) {
                    continue;
                }
                let Some(&at) = self.c.shared_at.get(&**name) else { continue };
                self.st.written[at] = true;
                let whole = committed(value);
                let value = self.migrate(whole.unwrap_or(value).clone(), &of);
                // A value written whole is what the name holds, whatever its fields are named: a record of a program
                // may have those of a patch.
                if whole.is_some() {
                    folds.remove(&at);
                    self.st.shared[at] = value;
                    continue;
                }
                // The first patch the log holds of a name says what it is a patch of.
                if let Some(from) = value.field("from") {
                    folds.remove(&at);
                    self.st.shared[at] = from.clone();
                }
                if is_row_patch(&value) {
                    let shared = &self.st.shared;
                    folds.entry(at).or_insert_with(|| RowFold::new(Some(&shared[at]))).apply(&value);
                    continue;
                }
                // The items of a list are written of its rows as the patches before them left them.
                if let Some(fold) = folds.remove(&at)
                    && is_item_patch(&value)
                {
                    self.st.shared[at] = fold.finish();
                }
                self.st.shared[at] = if is_entry_patch(&value) {
                    apply_entries(&self.st.shared[at], &value)
                } else if is_item_patch(&value) {
                    apply_items(&self.st.shared[at], &value)
                } else {
                    value
                };
            }
        }
        for (at, fold) in folds {
            self.st.shared[at] = fold.finish();
        }
        for keyed in &mut self.st.keyed {
            *keyed = None;
        }
    }

    // A value of a log as the program reads it now: brought to the versions of its records, wherever it holds them, with
    // each person's value marked as the program says it is, as a write marks it.
    fn migrate(&mut self, value: Value, of: &Written) -> Value {
        // With no step to run, no row to hold to its record, and no value of a person's, it is as the log has it.
        if self.c.migrates.is_empty() && self.rows_said.is_none() && !self.c.personal {
            return value;
        }
        self.migrated(&value, of).unwrap_or(value)
    }

    // What a value is at the versions of its records now, or none when it is at them. What a record holds is brought
    // there before it, since a step reads its fields as the kinds the program has now, and once more after each step,
    // which may make a record of its own kind as it was. Each step of `migrate` reads the fields of the row it is given,
    // and the organisation a row belongs to goes from the row before to the row after, unless the step says it.
    fn migrated(&mut self, value: &Value, of: &Written) -> Option<Value> {
        let mut moved = value.map_changed(&mut |child| self.migrated(child, of));
        let Value::Rec(row) = value else { return moved };
        let Some((name, ver)) = row.ty().clone() else { return moved };
        let now = self.prog.version_of(&name);
        let written = if ver > 0 { ver } else { of.schema.get(&*name).copied().unwrap_or(now) };
        let mut version = written;
        let steps = version < now;
        while version < now
            && let Some(at) = self
                .c
                .migrates
                .iter()
                .position(|step| *step.record == *name && step.from == version && step.to == version + 1)
        {
            let made = match self.stepped(at, &name, moved.as_ref().unwrap_or(value)) {
                Ok(made) => made,
                Err(why) => {
                    self.unmigrated.get_or_insert(why);
                    return moved;
                }
            };
            version += 1;
            moved = made.map_changed(&mut |child| self.migrated(child, of)).or(Some(made));
        }
        if version == now && self.c.personal {
            let c = self.c.clone();
            let mark = |record: &str, field: &str| c.mark(record, field);
            if steps && let Some(Value::Rec(made)) = &mut moved {
                *made = with_days(row, made, |field| mark(&name, field));
            }
            moved = sealed(moved.as_ref().unwrap_or(value), &mark, Some(of.time)).or(moved);
        }
        if version == now
            && self.rows_said.as_ref().is_some_and(|said| said.get(&*name).is_none_or(|said| written > *said))
            && let Some(why) = kind_error(&self.prog, moved.as_ref().unwrap_or(value), &SType::named(&name))
        {
            self.unmigrated.get_or_insert_with(|| {
                format!("a row of {name} in the log is not a {name} of the program: {why}; write a migrate for it")
            });
        }
        moved
    }

    // The row the step of `migrate` at this place makes of one, or why it makes none.
    fn stepped(&mut self, at: usize, name: &Arc<str>, row: &Value) -> Result<Value, String> {
        let c = self.c.clone();
        let step = &c.migrates[at];
        let said = format!("migrate {name} {} -> {}", step.from, step.to);
        let mut args: Vec<Value> = Vec::with_capacity(step.fields.len());
        for (field, kind) in step.fields.iter().zip(&step.kinds) {
            let value = row.field(field);
            // A row has every field the step reads, of the kind the first step says it reads; a later step reads what
            // the step before made, which it was checked against.
            let wrong = match (value, kind) {
                (None, _) => Some(format!("it has no {field}")),
                (Some(value), Some(kind)) => {
                    kind_error(&self.prog, value, kind).map(|why| format!("its {field} is {why}"))
                }
                (Some(_), None) => None,
            };
            // What the step makes of a person's value is held to that person, so it says that it reads one.
            let unsaid = match value {
                Some(Value::Personal(theirs)) if !step.theirs.contains(field) => {
                    let of = row_field_holding(row, &theirs.subject);
                    Some(format!(
                        "its {field} is personal data, and the step reads it as no one's: write personal {field} of {of}"
                    ))
                }
                _ => None,
            };
            if let Some(why) = wrong.or(unsaid) {
                return Err(format!("a row of {name} at version {} cannot go through {said}: {why}", step.from));
            }
            args.push(value.map_or(Value::None, |v| v.reveal().clone()));
        }
        let mut made = match self.eval_with(step.func, args, Mode::Migrate(at)) {
            Ok(Value::Rec(made)) => made,
            Ok(other) => return Err(format!("{said} made {} of a row, and not a record", other.kind_name())),
            Err(thrown) => {
                return Err(format!("{said} stops on a row of {name}: {}", thrown.said()));
            }
        };
        if let Some(tenant) = &self.prog.tenant
            && made.get(&tenant.field).is_none()
            && let Some(kept) = row.field(&tenant.field)
        {
            made = made.with_field(&tenant.field.as_str().into(), kept.clone());
        }
        let made = Value::Rec(made.with_type(&Some((name.clone(), step.to))));
        // The last step makes the row as the program reads it now, and is held to the record.
        if self.prog.version.get(&**name) == Some(&step.to)
            && let Some(why) = unlike_record(&self.prog, &SType::named(name), &made)
        {
            return Err(format!("{said} made a row of {name} that is not a {name} of the program: {why}"));
        }
        Ok(made)
    }

    /// The names of the state the events after a place in the log wrote or cleared, in the order each was first changed,
    /// and the windows each reaches. None when the events in memory do not reach back to the place, as for a world opened
    /// from a checkpoint after it, or when one of them forgot someone before this process opened the log: an event does
    /// not say what a forget cleared.
    pub(crate) fn written_since(&self, seq: i64) -> Option<Reached> {
        if self.base.as_ref().is_some_and(|base| seq < base.seq) {
            return None;
        }
        // The log is in the order of its numbers, so the events after the place are found by halving, not read whole.
        let from = self.st.log.partition_point(|event| event.seq <= seq);
        let mut reached = Reached::default();
        for event in &self.st.log[from..] {
            let inside = self.prog.tenant.as_ref().zip(self.surf.inside.of(event.seq));
            if let Value::Rec(writes) = &event.writes {
                for (name, _) in writes.iter() {
                    // What a call inside an organisation wrote of a collection kept apart is rows of that organisation.
                    let of = inside.filter(|(tenant, _)| kept(tenant, name)).map(|(_, organisation)| organisation);
                    reached.wrote(name, of);
                }
            }
            if !forgotten_by(event).is_empty() {
                self.cleared_by(event.seq)?.iter().for_each(|name| reached.wrote(name, None));
            }
        }
        Some(reached.settled())
    }

    // What an event let out by `declassify`, kept by its collection and what it added up, so a total after a restart still differs
    // by as many rows from every earlier one, and its collection is not released again sooner than it may be.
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
        self.rel.released_at(&event.declassify, event.time);
    }
}

// How a value of a log was written: the version of each record then, and when.
struct Written<'a> {
    schema: HashMap<&'a str, i64>,
    time: i64,
}

impl<'a> Written<'a> {
    fn of_event(event: &'a Event) -> Written<'a> {
        Written { schema: event.schema.iter().map(|(name, ver)| (name.as_str(), *ver)).collect(), time: event.time }
    }

    fn of_checkpoint(start: &'a CheckpointData) -> Written<'a> {
        Written { schema: start.schema.iter().map(|(name, ver)| (name, *ver)).collect(), time: start.time }
    }
}

// A row the steps of a migration made, each person's value in it kept until the day the row before kept it: that of the
// field of its name, or the first of the row's when the step made it of another. A step does not keep a value longer.
fn with_days(before: &Rec, made: &Rec, mark: impl Fn(&str) -> Mark) -> Rec {
    let day = |value: &Value| if let Value::Personal(theirs) = value { theirs.until } else { None };
    let first = before.iter().filter_map(|(_, value)| day(value)).min();
    if first.is_none() {
        return made.clone();
    }
    made.with_values(made.iter().map(|(name, value)| {
        let kept = matches!(mark(name), Mark::Personal { keep: Some(_), .. });
        let until = before.get(name).and_then(day).or(first);
        if !kept || matches!(value, Value::Personal(_) | Value::Forgotten) {
            return value.clone();
        }
        let theirs = Personal { subject: Value::None, value: value.clone(), until, readers: Vec::new() };
        Value::Personal(Arc::new(theirs))
    }))
}

// The field of a row that holds a value, as the one that says whose another is.
fn row_field_holding<'r>(row: &'r Value, held: &Value) -> &'r str {
    let Value::Rec(row) = row else { return "..." };
    row.iter().find(|(_, value)| value.reveal() == held).map_or("...", |(name, _)| name)
}

/// What a log says of each record, as its root holds it: under the names the program gives them now. `Date` is a record
/// in a log written when a record could take that name, and the kind in one of a format since; and a kind that a record
/// takes is that one, whatever else had its name.
pub(super) fn header_of(prog: &Program, root: &Value) -> Vec<RecordHeader> {
    let renames = |kinds: &[String]| {
        let mut out = Renames::default();
        for (old, now) in prog.renames.names.iter() {
            if (int_of(root, "format") < LOG_FORMAT || !is_kind(old)) && !kinds.iter().any(|kind| kind == old) {
                out.names.insert(old, now.clone());
            }
        }
        out
    };
    root.field("header")
        .map(|list| {
            list.items()
                .iter()
                .map(|item| {
                    let texts = |field: &str| match item.field(field) {
                        Some(Value::List(all)) => {
                            let said = all.iter().filter_map(|one| match one {
                                Value::Text(text) => Some(text.to_string()),
                                _ => None,
                            });
                            Some(said.collect::<Vec<String>>())
                        }
                        _ => None,
                    };
                    let kinds = texts("kinds").unwrap_or_default();
                    let renames = renames(&kinds);
                    let fields = texts("fields")
                        .map(|fields| fields.iter().map(|field| rename_field(&renames, field)).collect());
                    let name = text_of(item, "name");
                    RecordHeader {
                        name: prog.renames.name(name).to_string(),
                        version: int_of(item, "version"),
                        hash: text_of(item, "hash").to_string(),
                        kinds,
                        fields,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// What a log holds that the program would lose: what is stored under a name the program neither declares nor gives
/// up with `retired`, and what waits in the log for an effect or a connection the program no longer has, or for an
/// effect that no longer takes what it was sent. A server does not open such a log, and `skelpy check --log` says each.
fn lost_by_program(prog: &Program, written: &[String], pending: &Jobs, outbox: &Outbox) -> Vec<String> {
    let mut lines: Vec<String> = written
        .iter()
        .map(|name| {
            format!(
                "the log holds {name}, which the program no longer declares: declare it, name it with was, or give it up with retired {name}"
            )
        })
        .collect();
    for (_, job) in pending.iter() {
        lines.extend(waiting(prog, &job.name, &job.args, "a job of"));
    }
    for (_, job) in outbox.iter() {
        if job.kind == "exec" {
            let db = job.exec.as_ref().map_or("", |(db, _)| db.as_str());
            if !db.is_empty() && prog.secret(db).is_none() {
                lines.push(format!(
                    "a write to {db} waits in the log, and the program no longer has the connection {db}: keep it, or name it with was, until its writes are done"
                ));
            }
        } else if !job.for_node() {
            let what = if job.kind == "then" { "the then of a message," } else { "a message to" };
            lines.extend(waiting(prog, &job.name, &job.args, what));
        }
        lines.extend(waiting(prog, &job.else_name, &job.else_args, "the else of a message,"));
        lines.extend(waiting(prog, &job.then_name, &job.then_args, "the then of a message,"));
    }
    // Each once, in the order first said.
    let mut lost: Vec<String> = Vec::new();
    for line in lines {
        if !lost.contains(&line) {
            lost.push(line);
        }
    }
    lost
}

// What waits in a log: each effect that runs later, by its name, with what it is given.
fn what_waits<'l>(pending: &'l Jobs, outbox: &'l Outbox) -> impl Iterator<Item = (&'l str, &'l [Value])> {
    let jobs = pending.iter().map(|(_, job)| (job.name.as_str(), job.args.as_slice()));
    let messages = outbox.iter().flat_map(|(_, job)| {
        [(&job.name, &job.args), (&job.else_name, &job.else_args), (&job.then_name, &job.then_args)]
    });
    jobs.chain(messages.map(|(name, args)| (name.as_str(), args.as_slice())))
}

fn is_row_of(row: &Rec, record: &str) -> bool {
    row.ty().as_ref().is_some_and(|(name, _)| **name == *record)
}

// The messages a checkpoint says were sent and taken; those of one of a format before 6, which did not say when, as of
// its time.
fn sent_of(prog: &Program, start: &CheckpointData) -> Sent {
    let entries = start.sent.iter().map(|(name, keys)| (name, keys.as_slice()));
    let mut sent = Sent::from_entries(entries, &prog.renames, start.time);
    for (key, hash) in start.cross_hash.iter() {
        sent.send(key, hash);
    }
    for key in start.gate_keys.iter().filter(|key| key.starts_with(CROSS)) {
        sent.take(carried_key(key));
    }
    sent
}

// What waits in the log for an effect the program no longer has, or that no longer takes what it was sent.
fn waiting(prog: &Program, effect: &str, args: &[Value], what: &str) -> Option<String> {
    if effect.is_empty() {
        return None;
    }
    let Some(decl) = prog.effect(effect) else {
        return Some(format!(
            "{what} {effect} waits in the log, and the program no longer has {effect}: keep it, or name it with was, until what waits for it has run"
        ));
    };
    argument_error(prog, effect, &decl.params, args, false).map(|wrong| {
        format!(
            "{what} {effect} waits in the log with what {effect} no longer takes: {wrong}; keep its parameters until what waits for it has run"
        )
    })
}

/// The people's values of a log read whole that its keys do not open, though nobody forgot them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SealedAway {
    /// All of them: the file of its keys is not beside it, as in a copy, and a server does not open it so.
    All,
    /// Those of this many people, whose keys the file does not hold, as one kept from before they came does not.
    People(usize),
}

// What is said of the log a world was read from.
pub(super) struct ReadFrom {
    // Its format.
    pub(super) format: i64,
    // The people's values of it that no key opens.
    sealed_away: SealedAway,
}

impl Default for ReadFrom {
    fn default() -> ReadFrom {
        ReadFrom { format: LOG_FORMAT, sealed_away: SealedAway::People(0) }
    }
}

/// Of a log read whose archive no longer holds every event: the checkpoints it may be worked out from, the newest
/// first, each read only when an instant asks for it, and each segment events were removed from, by its last event and
/// the time of its first.
pub(crate) struct Rewinding {
    points: Vec<Point>,
    removed: Vec<(u64, i64)>,
}

// A checkpoint of a log by its file, and what it holds once it was read; none when it does not read or fit the log.
struct Point {
    file: crate::log::store::CheckpointFile,
    read: bool,
    data: Option<CheckpointData>,
}

impl Point {
    // What it holds, read the first time it is asked for.
    fn data(&mut self, prog: &Program, keys: &Keys) -> Option<&CheckpointData> {
        if !self.read {
            self.read = true;
            self.data = self.file.read().ok().flatten().and_then(|one| {
                let value = open_value(&one.value, keys, i64::try_from(one.seq).unwrap_or(i64::MAX)).ok()?;
                let start = skelpy_core::log::checkpoint::checkpoint_of(&value)?;
                (u64::try_from(start.seq).ok() == Some(one.seq)).then(|| super::checkpoint::renamed(prog, &start))
            });
        }
        self.data.as_ref()
    }

    // Its time: from its name, or from what it holds.
    fn time(&mut self, prog: &Program, keys: &Keys) -> Option<i64> {
        match self.file.time {
            Some(time) => Some(time),
            None => self.data(prog, keys).map(|data| data.time),
        }
    }
}

impl Rewinding {
    // The newest checkpoint at or before an instant that reads, its time read from its name where it says it, and each
    // read only when it is the newest left.
    fn newest_at(&mut self, prog: &Program, keys: &Keys, until: i64) -> Option<CheckpointData> {
        for point in &mut self.points {
            if point.time(prog, keys).is_some_and(|time| time <= until)
                && let Some(data) = point.data(prog, keys)
            {
                return Some(data.clone());
            }
        }
        None
    }
}

impl World {
    /// The people's values of the log this world was read from that its keys do not open, though nobody forgot them.
    #[must_use]
    pub fn sealed_away(&self) -> SealedAway {
        self.read_from.sealed_away
    }

    /// A program reading a log as a server opens it, without its lock and without running what waits in it: the world
    /// it makes, or each thing of the log the program refuses, a line each.
    ///
    /// # Errors
    /// When the log does not read, was written by a newer build, holds records the program reads otherwise, was
    /// compacted, or holds what the program would lose.
    pub fn reading(prog: &Arc<Program>, path: &std::path::Path) -> Result<World, Vec<String>> {
        if path.is_dir() {
            return World::looking(prog, path);
        }
        let old = read_old(path).map_err(|why| vec![why])?;
        let scanned = if framed(&old.bytes) { scan_frames(&old.bytes) } else { Ok(legacy_frames(&old.bytes)) };
        let Scanned { values, .. } = scanned.map_err(|Damage(why)| vec![why])?;
        let mut world = World::new(prog.clone(), super::Ids::Random);
        world.delivery.auto = false;
        let Some(root) = values.first() else { return Ok(world) };
        readable(root)?;
        // The keys: those beside the log, those a log of format 3 kept in itself, and those its frames give.
        let mut keys = old.keys;
        if let Some(Value::Rec(held)) = root.field("keys") {
            for (subject, key) in held.iter() {
                if let Value::Text(key) = key {
                    keys.adopt(subject, key, 0);
                }
            }
        }
        for value in &values[1..] {
            if frame_kind(value) == "key"
                && let (Some(Value::Text(subject)), Some(Value::Text(key))) =
                    (value.field("subject"), value.field("key"))
            {
                keys.adopt(subject, key, 0);
            }
        }
        let embedded = root.field("events").map(|events| events.items().to_vec()).unwrap_or_default();
        let frames: Vec<Value> = if embedded.is_empty() { values[1..].to_vec() } else { embedded };
        let events = events_of(prog, &frames, &keys)?;
        world.keys = keys;
        world.read_whole(root, None, events)?;
        Ok(world)
    }

    /// A program reading a log to look a few of its events up, as `why` and `person` do: a store as a server opens it,
    /// from its last checkpoint, without its lock and writing nothing, the archive's chain read whole and its links
    /// checked, and the events before the checkpoint read from it when they are asked for, each alone; a log of
    /// another form, or a store whose checkpoint does not read, read whole, as `reading` reads it. A forget the log
    /// holds whose keys a stop left is taken as done, as the server that opens the log next does.
    ///
    /// # Errors
    /// As `reading`.
    pub fn looking_up(prog: &Arc<Program>, path: &std::path::Path) -> Result<World, Vec<String>> {
        use crate::log::store::{Reading, Store};
        if !path.is_dir() {
            return World::reading(prog, path);
        }
        let shown = |err: &dyn std::fmt::Display| vec![format!("{}: {err}", path.display())];
        let (store, opened) = Store::open(path, Reading::Peek).map_err(|err| shown(&err))?;
        readable(&opened.root)?;
        let (keys, _) = keys_beside(path, &opened).map_err(|err| shown(&err))?;
        let removed_after = |seq: u64| store.archive().is_some_and(|archive| archive.removed_after(seq));
        let start = opened.checkpoint.as_ref().filter(|checkpoint| !removed_after(checkpoint.seq)).and_then(|one| {
            let value = open_value(&one.value, &keys, i64::try_from(one.seq).unwrap_or(i64::MAX)).ok()?;
            skelpy_core::log::checkpoint::checkpoint_of(&value).filter(|start| u64::try_from(start.seq) == Ok(one.seq))
        });
        let Some(start) = start else {
            drop(store);
            return World::looking(prog, path);
        };
        let events = events_of(prog, &opened.frames, &keys)?;
        let mut world = World::new(prog.clone(), super::Ids::Random);
        world.delivery.auto = false;
        world.keys = keys;
        world.read_whole(&opened.root, Some(&super::checkpoint::renamed(prog, &start)), events)?;
        world.looked = Some(store);
        world.drop_archived_marks();
        Ok(world)
    }

    // A store read as `reading` reads a log: every event, opened with the keys beside it, and nothing written; its
    // archive held to its seal, each segment to its hash as it is read. A log whose archive no longer holds every event
    // is folded from the newest checkpoint after which none was removed, and every event it holds is its history.
    fn looking(prog: &Arc<Program>, path: &std::path::Path) -> Result<World, Vec<String>> {
        let shown = |err: &dyn std::fmt::Display| vec![format!("{}: {err}", path.display())];
        // Opened only to be looked at, the store reads the archive's chain whole, checks its links, and holds each
        // archived file to its record as it reads it.
        let (store, opened) =
            crate::log::store::Store::open(path, crate::log::store::Reading::Look).map_err(|err| shown(&err))?;
        readable(&opened.root)?;
        let (keys, held) = keys_beside(path, &opened).map_err(|err| shown(&err))?;
        let mut events = events_of(prog, &opened.frames, &keys)?;
        let mut world = World::new(prog.clone(), super::Ids::Random);
        world.delivery.auto = false;
        world.read_from.sealed_away = if lost::are_lost(&opened.root, &held) {
            SealedAway::All
        } else {
            let from = held.from(text_of(&opened.root, "salt")).unwrap_or(0);
            let forgotten = texts_of(opened.root.field("forgotten"));
            let now = super::serve::wall_clock();
            SealedAway::People(lost::without_key(&opened.frames, &keys, forgotten, from, now).len())
        };
        world.keys = keys.clone();
        let Some(archive) = store.archive().filter(|archive| archive.removed_any()) else {
            world.read_whole(&opened.root, None, events)?;
            return Ok(world);
        };
        let removed = archive.removed().map_err(|err| shown(&err))?;
        let after_removed = |seq: u64| removed.iter().any(|(last, _)| *last > seq);
        let mut points: Vec<Point> = store
            .checkpoint_files()
            .map_err(|err| shown(&err))?
            .into_iter()
            .map(|file| Point { file, read: false, data: None })
            .collect();
        // The newest checkpoint after which no event was removed, each read only when it is the newest left.
        let mut start = None;
        for point in &mut points {
            if point.file.seq().is_none_or(after_removed) {
                continue;
            }
            if let Some(data) = point.data(prog, &keys) {
                start = Some(data.clone());
                break;
            }
        }
        let Some(start) = start else {
            return Err(shown(
                &"no checkpoint of the log reads, and its archive no longer holds every event, as the program keeps them for a time: put back a copy with the command restore",
            ));
        };
        let before: Vec<Event> = events.iter().filter(|event| event.seq <= start.seq).cloned().collect();
        events.retain(|event| event.seq > start.seq);
        world.read_whole(&opened.root, Some(&start), events)?;
        let mut log = before;
        log.append(&mut world.st.log);
        world.st.log = log;
        world.rewinding = Some(Rewinding { points, removed });
        Ok(world)
    }

    /// The events of a log read into this world, which has done nothing yet, with what its root says; refused when the
    /// program would lose what the log holds.
    pub(crate) fn read_whole(
        &mut self,
        root: &Value,
        start: Option<&CheckpointData>,
        events: Vec<Event>,
    ) -> Result<(), Vec<String>> {
        let prog = self.prog.clone();
        self.read_from.format = int_of(root, "format");
        let mut written: Vec<String> = events
            .iter()
            .filter_map(|event| match &event.writes {
                Value::Rec(writes) => Some(writes.iter().map(|(name, _)| name.to_string()).collect::<Vec<_>>()),
                _ => None,
            })
            .flatten()
            .filter(|name| !prog.shared.contains(name) && !prog.retired.contains(name))
            .collect();
        // And what a checkpoint holds, which stands for the events before it: one of a format before 6 holds the names
        // no event wrote too, and one of them that holds nothing loses nothing.
        if let Some(start) = start {
            let lost = |(name, value): &(&str, &Value)| {
                !prog.shared.contains(name)
                    && !prog.retired.contains(name)
                    && (start.format >= LOG_FORMAT || !holds_nothing(value))
            };
            written.extend(start.shared.iter().filter(lost).map(|(name, _)| name.to_string()));
        }
        // A log whose header does not say a record's fields, as one written before they were kept, has its rows of it held
        // to the record as they are read; and so is a row at a version after the header's, whose fields it does not say,
        // as a build before format 6 left it.
        let header = header_of(&prog, root);
        let said = header.iter().filter(|record| record.fields.is_some());
        let said: HashMap<String, i64> = said.map(|record| (record.name.clone(), record.version)).collect();
        self.rows_said = Some(said).filter(|said| {
            !self.c.migrates.is_empty() || logged_records(&prog).into_iter().any(|name| !said.contains_key(name))
        });
        self.read_from(&root_of(root), start, events);
        self.rows_said = None;
        // Everything the program would lose, said at once. A row that could not be brought to its record is said after
        // the records that need a step.
        let mut lost = schema_problems(&prog, &self.held_in(header), "the log");
        let unmigrated = self.unmigrated.take().filter(|_| lost.is_empty());
        lost.extend(lost_by_program(&prog, &written, &self.st.pending, &self.st.outbox));
        lost.extend(unmigrated);
        if lost.is_empty() {
            lost.extend(self.unlike_kinds(root.field("kinds")));
        }
        if lost.is_empty() { Ok(()) } else { Err(lost) }
    }
}

impl World {
    // The records of a log's header that it holds rows of, for what the program reads of it: those in the names that
    // were written and in what the effects that wait take, and one the program no longer has when a value is of it. A
    // record that only a pure makes, or a view shows, is in no log, whatever its fields become.
    fn held_in(&self, mut header: Vec<RecordHeader>) -> Vec<RecordHeader> {
        let prog = &self.prog;
        let written = || (0..self.c.shared.len()).filter(|at| self.st.written[*at]);
        let waits = || what_waits(&self.st.pending, &self.st.outbox);
        let kinds = written().filter_map(|at| prog.kept.get(&*self.c.shared[at]));
        let taken =
            waits().filter_map(|(name, _)| prog.effect(name)).flat_map(|of| of.params.iter().map(|one| &one.ty));
        let reached: HashSet<&str> = prog.reached(kinds.chain(taken)).into_iter().collect();
        let is_held = |name: &str| {
            let is_of = |value: &Value| value.any(&|one| matches!(one, Value::Rec(row) if is_row_of(row, name)));
            written().any(|at| is_of(&self.st.shared[at])) || waits().any(|(_, args)| args.iter().any(is_of))
        };
        header.retain(|record| {
            let name = record.name.as_str();
            if prog.records.contains(name) { reached.contains(name) } else { is_held(name) }
        });
        header
    }

    // Each value the log wrote under a name whose kind the program changed, that is not of the kind it says now. A name
    // whose kind is the one the root says the log was written with is not looked at.
    fn unlike_kinds(&self, held: Option<&Value>) -> Vec<String> {
        let prog = &self.prog;
        let mut lost = Vec::new();
        for (name, hash) in kind_hashes(prog) {
            let Some(&at) = self.c.shared_at.get(name.as_str()) else { continue };
            let same = matches!(held.and_then(|held| held.field(&name)), Some(Value::Text(held)) if **held == *hash);
            if same || !self.st.written[at] {
                continue;
            }
            let kind = &prog.kept[&name];
            if let Some(why) = unlike_kind(prog, &self.st.shared[at], kind) {
                let one = kind.args.first().filter(|_| kind.name == "List").unwrap_or(kind);
                // What changed of a record whose fields are of the kinds the log says is an enum that one of them is of.
                let way = match prog.record(&one.name).filter(|record| record.kinds.is_empty()) {
                    Some(record) => format!(
                        "keep the tags its enum had, or give the enum of now another name, and say in a migrate of {} what each tag becomes",
                        record.name
                    ),
                    None => {
                        format!("keep its kind, or give the new one another name and this one up with retired {name}")
                    }
                };
                lost.push(format!(
                    "the log holds {name} as it was before its kind changed, and the program says it is {}: {why}; {way}",
                    show_type(kind)
                ));
            }
        }
        lost
    }
}

// What keeps a value of the state from being of a kind: the rows of a collection and a record held as a step of a
// migration holds one, a field the compiler adds not asked of a row written before it.
fn unlike_kind(prog: &Program, value: &Value, kind: &SType) -> Option<String> {
    let one = |kind: &SType, value: &Value| {
        if prog.record(&kind.name).is_some() && !matches!(value, Value::Forgotten) {
            unlike_record(prog, kind, value)
        } else {
            kind_error(prog, value, kind)
        }
    };
    match (value, kind.args.first()) {
        (Value::List(rows), Some(of)) if kind.name == "List" => rows.iter().find_map(|item| one(of, item)),
        _ => one(kind, value),
    }
}

// Whether a value is one a name starts with before anything is written to it: nothing, none of something, or empty.
fn holds_nothing(value: &Value) -> bool {
    match value {
        Value::None | Value::Int(0) | Value::Bool(false) => true,
        Value::Text(text) => text.is_empty(),
        Value::List(items) => items.is_empty(),
        Value::Map(map) => map.is_empty(),
        Value::Set(set) => set.is_empty(),
        _ => false,
    }
}

/// Whether this build reads a log with this root: of a format it knows, kept whole.
pub(crate) fn readable(root: &Value) -> Result<(), Vec<String>> {
    let format = int_of(root, "format");
    if matches!(root.field("format"), Some(Value::Int(_))) && format > LOG_FORMAT {
        return Err(vec![format!(
            "this log was written by a newer skelpy (log format {format}, and this one reads up to {LOG_FORMAT}). Open it with that version or a later one."
        )]);
    }
    if root.field("snapshot").is_some_and(|snapshot| !matches!(snapshot, Value::None)) {
        return Err(vec![
            "this log was compacted, and this version of skelpy reads only a log that has every event".into(),
        ]);
    }
    Ok(())
}

// The keys beside a log, for what only looks at it, and the file they are in: without those the server that opens the
// log next deletes, of the forgets begun that the log holds, and of people forgotten since a file put back was kept.
fn keys_beside(path: &std::path::Path, opened: &crate::log::store::Opened) -> std::io::Result<(Keys, KeysHeld)> {
    let held = KeysHeld::read(&path.join("keys"))?;
    let mut keys = held.keys().clone();
    let last = opened.last_seq();
    let begun = crate::log::keyfile::read_forgets(&path.join("forgets"))?;
    keys.drop_people(&begun.into_iter().filter(|(_, seq)| *seq <= last).map(|(person, _)| person).collect::<Vec<_>>());
    for subject in keys.from_before(&texts_of(opened.root.field("forgotten")), int_of(&opened.root, "seq")) {
        keys.drop_one(&subject);
    }
    Ok((keys, held))
}

/// The events among the frames of a log, each person's value opened with its key, under the names the program gives now.
pub(crate) fn events_of(prog: &Program, frames: &[Value], keys: &Keys) -> Result<Vec<Event>, Vec<String>> {
    let mut events = Vec::with_capacity(frames.len());
    let earlier = Earlier::of(prog);
    for frame in frames.iter().filter(|value| frame_kind(value).is_empty()) {
        let opened = open_value(frame, keys, int_of(frame, "seq")).map_err(|Sealed(why)| vec![why])?;
        events.push(earlier.event(rename_event(&prog.renames, &event_from(&opened))));
    }
    Ok(events)
}

/// What a log's root says besides its events.
pub(crate) fn root_of(root: &Value) -> Root {
    let gates = match root.field("gates") {
        Some(Value::Rec(gates)) => gates.iter().map(|(name, id)| (name.to_string(), id.clone())).collect(),
        _ => Vec::new(),
    };
    let forgotten = texts_of(root.field("forgotten"));
    let placed = match root.field("every") {
        Some(Value::Rec(jobs)) => {
            let at = |at: &Value| if let Value::Int(at) = at { *at } else { 0 };
            Some(jobs.iter().map(|(key, placed)| (key.to_string(), at(placed))).collect())
        }
        _ => None,
    };
    Root { seq: int_of(root, "seq"), time: int_of(root, "time"), next: int_of(root, "next"), gates, forgotten, placed }
}
