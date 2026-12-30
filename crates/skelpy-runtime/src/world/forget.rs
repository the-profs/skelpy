//! A person taken away (docs/design/personal-data.md): where each person's values are is kept as the state and the
//! log change, so a `forget` clears them where they are, in the events that hold them, the rows of the state, and the
//! messages that carry them, and reads nothing else.

use super::call::Rewritten;
use super::checkpoint::log_seq;
use super::{State, World};
use skelpy_core::check::program::Program;
use skelpy_core::log::event::{Crossing, ERASE, record};
use skelpy_core::log::items::parts;
use skelpy_core::value::Value;
use skelpy_core::value::list::List;
use skelpy_core::value::personal::{clear_ended, holds_personal, index_marks, redact, unindex_marks};
use std::collections::BTreeSet;

/// Whether a person is forgotten: their forget is done, nothing of them is left, and no service or other log is still
/// asked to delete them.
pub(crate) fn is_forgotten(st: &State, who: &Value) -> bool {
    // No forget done: nobody is forgotten, which a window asks of its person every time it is sent something.
    if st.forget_done.is_empty() {
        return false;
    }
    let key = who.key();
    if !st.forget_done.contains(&key) || st.marks.get(&key).is_some_and(|places| !places.is_empty()) {
        return false;
    }
    let carries = |job: &Crossing| job.args.iter().any(|arg| matches!(arg, Value::Id(_)) && arg.key() == key);
    // A service still deleting them, or another log asked to.
    !st.outbox.iter().any(|(_, job)| (job.erases().is_some() || job.kind == "forget") && carries(job))
}

impl World {
    /// Whether a person is forgotten: their forget is done, and nothing of them is left anywhere.
    #[must_use]
    pub fn forgotten(&self, who: &Value) -> bool {
        is_forgotten(&self.st, who)
    }

    // Whether any value of the program can be a person's, so the marks are worth keeping.
    fn declares_personal(&self) -> bool {
        self.c.personal
    }

    // What tells a forget from every other of the same person, in the keys of the messages it sends: a person who came
    // back since the last, and is forgotten again, is to be deleted again wherever something of them was sent.
    pub(crate) fn this_forget(&self) -> String {
        format!("{:x}:{}", self.opened, self.st.seq + 1)
    }

    // The messages a forget sends: to each other log that took a message with the person in it, and to each service
    // the program sends a person's data to and that deletes a person on request.
    pub(crate) fn forget_ops(&mut self, id: &Value) -> Vec<Value> {
        let key = id.key();
        let mut marks: BTreeSet<String> = BTreeSet::new();
        // On a node of a cluster, every other node may hold something of the person, and is asked to delete it; a
        // server alone asks each log it handed a copy to.
        let mut ops = self.forget_nodes(id).unwrap_or_default();
        for delivery in self.deliveries.iter().filter(|_| self.node.is_none()) {
            if delivery.subjects.contains(&key) && marks.insert(format!("f:{key}:{}", delivery.key)) {
                let mark = format!("f:{key}:{}", delivery.key);
                ops.push(record(vec![
                    ("op", Value::text("forget")),
                    ("name", Value::text("forget")),
                    ("args", Value::List(vec![id.clone()].into())),
                    ("at", Value::Int(self.st.time)),
                    ("key", Value::text(mark)),
                    ("hash", Value::text(skelpy_core::log::event::args_hash(std::slice::from_ref(id), None))),
                    ("from", Value::text(self.origin.as_str())),
                    ("undo", Value::text("")),
                    ("undoArgs", Value::List(List::new())),
                ]));
            }
        }
        let prog = self.prog.clone();
        let services: Vec<(String, String)> = erasing_services(&prog)
            .map(|secret| (secret.name.clone(), secret.forget_path.clone().unwrap_or_default()))
            .collect();
        for (name, path) in services {
            let path = Value::text(path.replace("{id}", &key));
            let hash = self.hash_args(&[path.clone(), id.clone()]);
            ops.push(record(vec![
                ("op", Value::text("after")),
                ("name", Value::text(format!("{name}{ERASE}"))),
                ("args", Value::List(vec![id.clone()].into())),
                ("at", Value::Int(self.st.time)),
                ("db", Value::text(name.as_str())),
                ("sql", path),
                ("key", Value::text(format!("{name}{ERASE}|{key}:{}", self.this_forget()))),
                ("hash", Value::text(hash)),
                ("from", Value::text(self.origin.as_str())),
                ("undo", Value::text("")),
                ("undoArgs", Value::List(List::new())),
            ]));
        }
        ops
    }

    // The marks of the last event and of what it wrote: of the rows it changed when it says them, and of the whole of
    // the state when it does not.
    pub(crate) fn reindex_event(&mut self, rewritten: Option<&[Rewritten]>) {
        if !self.declares_personal() {
            return;
        }
        if let Some(rewritten) = rewritten {
            for write in rewritten {
                self.remark_shared(write);
            }
        } else {
            for places in self.st.marks.values_mut() {
                places.retain(|place| !place.starts_with("name:"));
            }
            self.st.marks.retain(|_, places| !places.is_empty());
            for at in 0..self.st.shared.len() {
                let domain = format!("name:{}", self.c.shared[at]);
                index_marks(&mut self.st.marks, &mut self.st.forget_done, &self.st.shared[at], &domain);
            }
        }
        self.index_last_event();
        self.remark_outbox();
    }

    /// The marks found again from the whole of the state, the log, and the outbox, as after a log was read.
    pub(crate) fn reindex(&mut self) {
        self.st.marks.clear();
        if !self.declares_personal() {
            return;
        }
        // The marks of the events before a checkpoint are the checkpoint's: a person they hold is not yet forgotten.
        if let Some(base) = &self.base {
            for (subject, places) in &base.marks {
                self.st.marks.entry(subject.clone()).or_default().extend(places.iter().cloned());
                self.st.forget_done.remove(subject);
            }
        }
        let st = &mut self.st;
        for (at, value) in st.shared.iter().enumerate() {
            index_marks(&mut st.marks, &mut st.forget_done, value, &format!("name:{}", self.c.shared[at]));
        }
        for event in &st.log {
            let domain = format!("log:{}", event.seq);
            for value in [&event.writes, &event.args, &event.schedule, &event.result, &event.declassify, &event.answers]
            {
                index_marks(&mut st.marks, &mut st.forget_done, value, &domain);
            }
        }
        st.outbox.take_changes();
        for (_, job) in st.outbox.iter() {
            let domain = format!("msg:{}", job.key);
            for arg in job.args.iter().chain(&job.else_args).chain(&job.then_args) {
                index_marks(&mut st.marks, &mut st.forget_done, arg, &domain);
            }
        }
    }

    // The marks of what a commit wrote, before a forget in it looks them up.
    pub(crate) fn reindex_live(&mut self, rewritten: &[Rewritten]) {
        if !self.declares_personal() {
            return;
        }
        for write in rewritten {
            self.remark_shared(write);
        }
        self.index_last_event();
        self.remark_outbox();
    }

    fn remark_shared(&mut self, write: &Rewritten) {
        if write.after.is_table() {
            return;
        }
        let name = &self.c.shared[write.at];
        let rows = write.rows.as_ref().and_then(|patch| match patch.field("rows") {
            Some(Value::List(rows)) => Some(rows.clone()),
            _ => None,
        });
        let st = &mut self.st;
        let Some(rows) = rows else {
            let domain = format!("name:{name}");
            // Of a list written by its items, those it put there are marked, each as a row of a list is. What those it
            // took away held of a person is told from what the others hold only by reading them all, so the list is
            // read whole when one of them held anything, as few do.
            let personal = |item: &Value| item.any(&|held| matches!(held, Value::Personal(_)));
            if let Some(items) = &write.items
                && !parts(items).any(|(_, before, _)| before.iter().any(personal))
            {
                for (_, _, after) in parts(items) {
                    index_marks(&mut st.marks, &mut st.forget_done, &Value::List(after.clone()), &domain);
                }
                return;
            }
            unindex_marks(&mut st.marks, &write.before, &domain);
            index_marks(&mut st.marks, &mut st.forget_done, &write.after, &domain);
            return;
        };
        for item in rows.iter() {
            let id = item.field("id").map_or_else(String::new, Value::key);
            let domain = format!("name:{name}:{id}");
            unindex_marks(&mut st.marks, item.field("before").unwrap_or(&Value::None), &domain);
            index_marks(&mut st.marks, &mut st.forget_done, item.field("after").unwrap_or(&Value::None), &domain);
        }
    }

    fn index_last_event(&mut self) {
        let st = &mut self.st;
        let Some(event) = st.log.last() else { return };
        let domain = format!("log:{}", event.seq);
        for value in [&event.writes, &event.args, &event.schedule, &event.result, &event.declassify, &event.answers] {
            index_marks(&mut st.marks, &mut st.forget_done, value, &domain);
        }
    }

    // Only the messages that entered or left the outbox since the last commit are marked or unmarked.
    fn remark_outbox(&mut self) {
        let (added, removed) = self.st.outbox.take_changes();
        let st = &mut self.st;
        for job in &removed {
            let domain = format!("msg:{}", job.key);
            for arg in job.args.iter().chain(&job.else_args).chain(&job.then_args) {
                unindex_marks(&mut st.marks, arg, &domain);
            }
        }
        for job in &added {
            let domain = format!("msg:{}", job.key);
            for arg in job.args.iter().chain(&job.else_args).chain(&job.then_args) {
                index_marks(&mut st.marks, &mut st.forget_done, arg, &domain);
            }
        }
    }

    /// Where people's values are in the events of the archive let go of, but of those the world holds in memory: a
    /// forget clears them in the archive by deleting the people's keys, and the notes of `archive/kept` say which of
    /// its segments a retention looks at again, so what the world keeps of them does not grow with the history.
    pub(crate) fn drop_archived_marks(&mut self) {
        let held_from = self.base.as_ref().map_or(0, |base| base.seq);
        let until = self.archived_until().min(held_from);
        if until <= 0 {
            return;
        }
        let archived = |place: &String| log_seq(place).is_some_and(|seq| seq <= until);
        for places in self.st.marks.values_mut() {
            places.retain(|place| !archived(place));
        }
        self.st.marks.retain(|_, places| !places.is_empty());
        if let Some(base) = &mut self.base {
            for places in base.marks.values_mut() {
                places.retain(|place| !archived(place));
            }
            base.marks.retain(|_, places| !places.is_empty());
        }
    }

    // The names of the state the people's marks are in.
    fn marked_names(&self, ids: &[Value]) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for id in ids {
            for place in self.st.marks.get(&id.key()).into_iter().flatten() {
                let Some(rest) = place.strip_prefix("name:") else { continue };
                let name = rest.split(':').next().unwrap_or(rest).to_string();
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        names
    }

    // The people of a commit cleared where the index says their marks are, and only there.
    pub(crate) fn apply_forgets(&mut self, ids: &[Value]) -> Vec<String> {
        let names = self.marked_names(ids);
        let subjects: Vec<String> = ids.iter().map(Value::key).collect();
        for id in ids {
            self.redact_id(id);
        }
        self.end_calls_of(ids);
        self.let_go_of_rows();
        // The keys of the people go once the commit is on disk.
        self.keys.drop_people(&subjects);
        self.forgetting.extend(subjects);
        names
    }

    // What this process holds of the values whose day has ended goes too, as a server that opened the log again would read
    // them, without their keys: in the events, in the messages and the calls that wait, in the answers kept, and in what
    // is kept of the rows of windows.
    pub(crate) fn let_go_of_ended(&mut self) {
        let now = self.st.time;
        let clear = |value: &Value| clear_ended(value.clone(), now);
        for event in &mut self.st.log {
            event.change(&clear);
        }
        let waiting: Vec<_> = self.st.outbox.iter().map(|(id, _)| id).collect();
        for id in waiting {
            self.st.outbox.change_args(id, &mut |arg| clear(arg));
        }
        self.st.pending.change_args(&mut |arg| holds_personal(arg).then(|| clear(arg)));
        self.answers.change(&clear);
        self.let_go_of_rows();
    }

    fn redact_id(&mut self, id: &Value) {
        let key = id.key();
        let places: Vec<String> =
            self.st.marks.get(&key).map(|places| places.iter().cloned().collect()).unwrap_or_default();
        let named = |prefix: &str| -> Vec<String> {
            places.iter().filter_map(|place| place.strip_prefix(prefix)).map(str::to_string).collect()
        };
        let walk = |value: &Value| redact(value.clone(), id);
        // A collection inside a value adds `:<id>` to a place, so the seq is what stands before the first colon.
        let mut seqs: Vec<i64> =
            named("log:").iter().filter_map(|place| place.split(':').next()?.parse().ok()).collect();
        seqs.sort_unstable();
        seqs.dedup();
        for seq in seqs {
            let Ok(at) = self.st.log.binary_search_by_key(&seq, |event| event.seq) else {
                // An event before the checkpoint the world opened from is on the store alone, and is cleared there.
                if self.base.as_ref().is_some_and(|base| seq <= base.seq) {
                    self.redacted_base.push((seq, id.clone()));
                }
                continue;
            };
            self.redacted.push(seq);
            self.st.log[at].change(&walk);
        }
        // A place in the state is the collection, and the row after it when the marks sit in a row.
        let mut held: Vec<(String, Option<Vec<String>>)> = Vec::new();
        for place in named("name:") {
            let (name, row) = match place.split_once(':') {
                Some((name, row)) => (name.to_string(), Some(row.to_string())),
                None => (place.clone(), None),
            };
            match held.iter_mut().find(|(seen, _)| *seen == name) {
                Some((_, rows)) => match (rows.as_mut(), row) {
                    (Some(rows), Some(row)) => rows.push(row),
                    _ => *rows = None,
                },
                None => held.push((name, row.map(|row| vec![row]))),
            }
        }
        for (name, rows) in held {
            let Some(&at) = self.c.shared_at.get(name.as_str()) else { continue };
            let value = &self.st.shared[at];
            let cleared = match (value, rows) {
                (Value::List(list), Some(rows)) => redact_rows(list, &rows, id),
                _ => walk(value),
            };
            self.st.shared[at] = cleared;
            self.st.keyed[at] = None;
        }
        // A key may hold colons itself, so a message is matched by its whole place, with or without a row after it.
        let sent = named("msg:");
        for place in &sent {
            let ends = place.char_indices().filter(|(_, c)| *c == ':').map(|(at, _)| at).chain([place.len()]);
            for end in ends {
                for job in self.st.outbox.with_key(&place[..end]) {
                    self.st.outbox.change_args(job, &mut |arg| walk(arg));
                }
            }
        }
        self.st.pending.change_args(&mut |arg| holds_personal(arg).then(|| walk(arg)));
        self.st.forget_done.insert(key.clone());
        self.st.marks.remove(&key);
        if let Some(base) = &mut self.base {
            base.marks.remove(&key);
        }
        self.st.outbox.take_changes();
    }
}

/// The rows of a collection the places name cleared of a person, and no other row. A row id may hold a colon itself,
/// so each stretch of a place that ends at a colon is tried as the id. When a place names no row, the whole list is
/// cleared.
fn redact_rows(list: &List, places: &[String], id: &Value) -> Value {
    let whole = || redact(Value::List(list.clone()), id);
    let mut hits: Vec<skelpy_core::value::list::Slot> = Vec::new();
    for place in places {
        let parts: Vec<&str> = place.split(':').collect();
        let mut found = false;
        for n in 1..=parts.len() {
            let prefix = parts[..n].join(":");
            for slot in rows_named(list, &prefix) {
                found = true;
                if !hits.contains(&slot) {
                    hits.push(slot);
                }
            }
        }
        if !found {
            return whole();
        }
    }
    let mut next = list.clone();
    for slot in hits {
        if let Some(row) = next.row(slot) {
            let cleared = redact(row.clone(), id);
            next = next.set(slot, cleared);
        }
    }
    Value::List(next)
}

/// The rows whose `id` is written as a place says: an identity by its hex, found through the list's index, and any
/// other key by how it is shown.
fn rows_named(list: &List, text: &str) -> Vec<skelpy_core::value::list::Slot> {
    if let Some(id) = Value::id_of_hex(text) {
        return list.find_all(&id);
    }
    list.iter()
        .enumerate()
        .filter(|(_, row)| row.field("id").is_some_and(|id| id.reveal().key() == text))
        .filter_map(|(at, _)| list.slot_at(at))
        .collect()
}

/// The services a forget asks to delete a person: each that says how, and that the program sends to.
pub fn erasing_services(prog: &Program) -> impl Iterator<Item = &skelpy_core::syntax::ast::Secret> {
    prog.secrets()
        .filter(|secret| secret.forget_path.is_some() && prog.sends.iter().any(|send| send.system == secret.name))
}
