//! A person taken away (docs/design/personal.md): where each person's values are is kept as the state and the log
//! change, so a `forget` clears them where the world holds them, in its events, the rows of the state, and the
//! messages that carry them, and reads nothing else. On the disk it deletes the person's keys, and writes nothing
//! again (`World::save`).

use super::call::Rewritten;
use super::{LogWork, State, World};
use skelpy_core::check::program::Program;
use skelpy_core::log::event::{Crossing, ERASE, record};
use skelpy_core::log::items::parts;
use skelpy_core::map::Map;
use skelpy_core::value::Value;
use skelpy_core::value::list::{List, Slot};
use skelpy_core::value::personal::{clear_ended, ended_cleared, redact, redact_at, redacted};
use std::collections::BTreeSet;

/// Whether a person is forgotten: their forget is done, nothing of them is left, and no service or other log is still
/// asked to delete them.
pub(crate) fn is_forgotten(st: &State, who: &Value) -> bool {
    // No forget done: nobody is forgotten, which a window asks of its person every time it is sent something.
    if st.forget_done.is_empty() {
        return false;
    }
    let key = who.key();
    if !st.forget_done.contains(&key) || st.marks.holds(&key) {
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
            let st = &mut self.st;
            st.marks.clear_state();
            for (at, value) in st.shared.iter().enumerate() {
                st.marks.add(&mut st.forget_done, value, &format!("name:{}", self.c.shared[at]));
            }
        }
        self.index_last_event();
        self.remark_outbox();
    }

    /// The marks found again from the whole of the state, the log, and the outbox, as after a log was read.
    pub(crate) fn reindex(&mut self) {
        let personal = self.declares_personal();
        let st = &mut self.st;
        // The marks of the events before a checkpoint are the checkpoint's, as the world kept them since: those events
        // are not in memory to be looked through, and a person they hold is not yet forgotten.
        let before = self.base.as_ref().map(|base| base.seq).filter(|_| personal);
        st.marks.keep_log_up_to(before, &mut st.forget_done);
        if !personal {
            return;
        }
        for (at, value) in st.shared.iter().enumerate() {
            st.marks.add(&mut st.forget_done, value, &format!("name:{}", self.c.shared[at]));
        }
        for event in &st.log {
            st.marks.add_event(&mut st.forget_done, event);
        }
        st.outbox.take_changes();
        for (_, job) in st.outbox.iter() {
            let domain = format!("msg:{}", job.key);
            for arg in job.args.iter().chain(&job.else_args).chain(&job.then_args) {
                st.marks.add(&mut st.forget_done, arg, &domain);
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
        let personal = |item: &Value| item.any(&|held| matches!(held, Value::Personal(_)));
        let Some(rows) = rows else {
            let domain = format!("name:{name}");
            // Of a list written by its items, those it put there are marked, each as a row of a list is. What those it
            // took away held of a person is told from what the others hold only by reading them all, so the list is
            // read whole when one of them held anything, as few do.
            if let Some(items) = &write.items
                && !parts(items).any(|(_, before, _)| before.iter().any(personal))
            {
                for (_, _, after) in parts(items) {
                    st.marks.add(&mut st.forget_done, &Value::List(after.clone()), &domain);
                }
                return;
            }
            st.marks.take(&write.before, &domain);
            st.marks.add(&mut st.forget_done, &write.after, &domain);
            return;
        };
        for item in rows.iter() {
            let side = |side: &str| item.field(side).unwrap_or(&Value::None);
            let (before, after) = (side("before"), side("after"));
            // Most rows hold nothing of a person's, before or after: there is no mark of theirs to take or to put, and
            // their place is not written out.
            if !personal(before) && !personal(after) {
                continue;
            }
            let id = item.field("id").map_or_else(String::new, Value::key);
            let domain = format!("name:{name}:{id}");
            st.marks.take(before, &domain);
            st.marks.add(&mut st.forget_done, after, &domain);
        }
    }

    fn index_last_event(&mut self) {
        let st = &mut self.st;
        if let Some(event) = st.log.last() {
            st.marks.add_event(&mut st.forget_done, event);
        }
    }

    // Only the messages that entered or left the outbox since the last commit are marked or unmarked.
    fn remark_outbox(&mut self) {
        let (added, removed) = self.st.outbox.take_changes();
        let st = &mut self.st;
        for job in &removed {
            let domain = format!("msg:{}", job.key);
            for arg in job.args.iter().chain(&job.else_args).chain(&job.then_args) {
                st.marks.take(arg, &domain);
            }
        }
        for job in &added {
            let domain = format!("msg:{}", job.key);
            for arg in job.args.iter().chain(&job.else_args).chain(&job.then_args) {
                st.marks.add(&mut st.forget_done, arg, &domain);
            }
        }
    }

    /// Where people's values are in the events of the archive let go of, but of those the world holds in memory: a
    /// forget clears them in the archive by deleting the people's keys, and the notes of `archive/kept` say which of
    /// its segments a retention looks at again, so what the world keeps of them does not grow with the history.
    pub(crate) fn drop_archived_marks(&mut self) {
        let held_from = self.base.as_ref().map_or(0, |base| base.seq);
        let until = self.archived_until().min(held_from);
        // A server goes through them at the ends of its turns (`let_go_of_marks`), and a world whose log work is its
        // own lets go of them here.
        let whole = self.log_work != LogWork::OffWorld;
        if let Some(let_go) = self.st.marks.drop_log_up_to(until, whole) {
            self.free(let_go);
        }
    }

    /// Some of the places the archive took, which each person's own still holds, let go of at the end of a turn
    /// (`Marks::let_go_of_some`). What they were is freed once they all are.
    pub(crate) fn let_go_of_marks(&mut self) {
        if let Some(let_go) = self.st.marks.let_go_of_some() {
            self.free(let_go);
        }
    }

    // The names of the state the people's marks are in.
    fn marked_names(&self, ids: &[Value]) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for id in ids {
            for place in self.st.marks.held(&id.key()) {
                let Some(rest) = place.strip_prefix("name:") else { continue };
                let name = rest.split(':').next().unwrap_or(rest);
                if !names.iter().any(|seen| seen == name) {
                    names.push(name.to_string());
                }
            }
        }
        names
    }

    // The people of a commit cleared where the index says their marks are, and only there.
    pub(crate) fn apply_forgets(&mut self, ids: &[Value], seq: i64) -> Vec<String> {
        let names = self.marked_names(ids);
        let subjects: Vec<String> = ids.iter().map(Value::key).collect();
        // What is kept of the rows the windows were shown goes first, and is worked out again once the people are
        // cleared: a collection nothing but the state holds by then is cleared where it is.
        self.let_go_of_rows();
        for id in ids {
            self.redact_id(id, seq);
        }
        self.end_calls_of(ids);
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
        for event in &mut self.st.log {
            event.change(&mut |value| clear_ended(value, now));
        }
        let waiting: Vec<_> = self.st.outbox.iter().map(|(id, _)| id).collect();
        for id in waiting {
            self.st.outbox.change_args(id, &mut |arg| clear_ended(arg, now));
        }
        self.st.pending.change_args(&mut |arg| ended_cleared(arg, now));
        self.answers.change(&mut |value| clear_ended(value, now));
        self.let_go_of_rows();
    }

    fn redact_id(&mut self, id: &Value, seq: i64) {
        let key = id.key();
        let seqs: Vec<i64> = self.st.marks.events(&key).collect();
        // Nothing of theirs is said to be anywhere from here on: the places are cleared below.
        let places = self.st.marks.forget(&key, seq);
        let named = |prefix: &'static str| places.iter().filter_map(move |place| place.strip_prefix(prefix));
        for seq in seqs {
            self.redacted.push(seq);
            // An event the world let go of is on the store alone, sealed with the keys that go.
            if let Some(at) = self.st.event_at(seq) {
                self.st.log[at].change(&mut |value| redact(value, id));
            }
        }
        // A place in the state is the collection, and the row after it when the marks sit in a row.
        let mut held: Vec<(&str, Option<Vec<&str>>)> = Vec::new();
        for place in named("name:") {
            let (name, row) = match place.split_once(':') {
                Some((name, row)) => (name, Some(row)),
                None => (place, None),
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
            let Some(&at) = self.c.shared_at.get(name) else { continue };
            // What was kept of it is let go of, so a list nothing else holds is cleared where it is.
            self.st.keyed[at] = None;
            match rows {
                Some(rows) => redact_rows(&mut self.st.shared[at], &rows, id),
                None => redact(&mut self.st.shared[at], id),
            }
        }
        // A key may hold colons itself, so a message is matched by its whole place, with or without a row after it.
        for place in named("msg:") {
            let ends = place.char_indices().filter(|(_, c)| *c == ':').map(|(at, _)| at).chain([place.len()]);
            for end in ends {
                for job in self.st.outbox.with_key(&place[..end]) {
                    self.st.outbox.change_args(job, &mut |arg| redact(arg, id));
                }
            }
        }
        self.st.pending.change_args(&mut |arg| redacted(arg, id));
        // What `skelpy dev` says a change wrote over is what a window would be sent of it from here on.
        for (_, before) in &mut self.surf.cause_before {
            redact(before, id);
        }
        self.st.forget_done.said(&key, seq, false);
        self.st.outbox.take_changes();
    }
}

/// The rows of a collection the places name cleared of a person, where they are, and no other row. When the places
/// are a good part of its rows, or one of them names no row, every row is looked at, and those that hold something of
/// the person are cleared (`redact`).
fn redact_rows(held: &mut Value, places: &[&str], id: &Value) {
    let Some(named) = named_rows(held, places) else { return redact(held, id) };
    if let Value::List(list) = held {
        redact_at(list, &named, id);
    }
}

// The rows of a list the places name, each once, however many places name it. A row id may hold a colon itself, so
// each stretch of a place that ends at a colon is tried as the id, and the place whole. A row whose id is an identity
// is found through the list's index. Every other is found by how its id is shown, all of them in one reading of the
// list, however many they are. None when what is held is no list, when the places are so many of its rows that
// reading each row costs less than finding theirs one after another does, or when a place names no row.
fn named_rows(held: &Value, places: &[&str]) -> Option<Vec<Slot>> {
    let Value::List(list) = held else { return None };
    if places.len().saturating_mul(MANY_OF) >= list.len() {
        return None;
    }
    let mut found = vec![false; places.len()];
    let mut shown: Map<&str, Vec<usize>> = Map::default();
    let (mut ids, mut of): (Vec<Value>, Vec<usize>) = (Vec::new(), Vec::new());
    for (at, place) in places.iter().enumerate() {
        for stretch in place.match_indices(':').map(|(end, _)| &place[..end]).chain([*place]) {
            match Value::id_of_hex(stretch) {
                Some(row) => {
                    ids.push(row);
                    of.push(at);
                }
                None => shown.entry(stretch).or_default().push(at),
            }
        }
    }
    let mut hits: Vec<Slot> = Vec::with_capacity(ids.len());
    for (slot, id) in list.find_each(&ids) {
        hits.push(slot);
        found[of[id]] = true;
    }
    if !shown.is_empty() {
        for (slot, row) in list.rows() {
            let Some(of) = row.field("id").and_then(|id| shown.get(id.reveal().key().as_str())) else { continue };
            hits.push(slot);
            for place in of {
                found[*place] = true;
            }
        }
    }
    if found.contains(&false) {
        return None;
    }
    hits.sort_unstable();
    hits.dedup();
    Some(hits)
}

// A person whose places in a list are one in this many of its rows, or more, is cleared from it by reading each row
// (`redact_rows`). Reading a row that is not theirs costs a tenth of a microsecond, and finding one of theirs by its
// name about one: each is somewhere else in memory. Measured, the two cost the same at one row in eight or nine of
// ten thousand and at one in twelve or thirteen of sixty thousand, so the longer list says the number.
const MANY_OF: usize = 12;

/// The services a forget asks to delete a person: each that says how, and that the program sends to.
pub fn erasing_services(prog: &Program) -> impl Iterator<Item = &skelpy_core::syntax::ast::Secret> {
    prog.secrets()
        .filter(|secret| secret.forget_path.is_some() && prog.sends.iter().any(|send| send.system == secret.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use skelpy_core::value::Personal;
    use std::sync::Arc;

    const ANNA: [u8; 16] = [1; 16];

    fn hers(text: &str) -> Value {
        let subject = Value::Id(ANNA);
        Value::Personal(Arc::new(Personal { subject, value: Value::text(text), until: None, readers: Vec::new() }))
    }

    fn row(id: Value, body: Value) -> Value {
        record(vec![("id", id), ("body", body)])
    }

    // Few of the rows of a long list are a person's, so they are found one by one and the list is not read whole
    // (`MANY_OF`). A row known by a text or a number is found by how its id is shown, and only the rows named change.
    #[test]
    fn the_rows_a_place_names_by_an_id_that_is_no_identity_are_cleared_and_no_other() {
        let body = |n: usize| if n == 7 || n == 150 { hers("a line of anna") } else { Value::text("a line of anyone") };
        let rows: Vec<Value> = (0..200).map(|n| row(Value::text(format!("row-{n}").as_str()), body(n))).collect();
        let before = rows.clone();
        let mut held = Value::List(rows.into());
        redact_rows(&mut held, &["row-7", "row-150"], &Value::Id(ANNA));
        let Value::List(cleared) = held else { panic!("a list") };
        for (n, (now, was)) in cleared.iter().zip(&before).enumerate() {
            if n == 7 || n == 150 {
                assert_eq!(now.field("body"), Some(&Value::Forgotten), "row {n}");
            } else {
                assert_eq!(now, was, "row {n}");
            }
        }
    }

    // A place names the rows down to a value by their ids, and a list may hold its rows a level down, in lists of
    // their own: the row a place names is then no row of the list itself. Nothing of the person is left for that.
    #[test]
    fn a_place_that_names_no_row_of_a_list_has_the_whole_list_cleared() {
        let within = Value::Id([9; 16]);
        let shelf = |n: usize| {
            let kept = if n == 40 { hers("a line of anna") } else { Value::text("a line of anyone") };
            Value::List(vec![row(if n == 40 { within.clone() } else { Value::Int(0) }, kept)].into())
        };
        let shelves: Vec<Value> = (0..100).map(shelf).collect();
        let place = within.key();
        let mut held = Value::List(shelves.into());
        redact_rows(&mut held, &[place.as_str()], &Value::Id(ANNA));
        let Value::List(cleared) = held else { panic!("a list") };
        let bodies: Vec<Value> = cleared
            .iter()
            .filter_map(|shelf| shelf.items().first().and_then(|row| row.field("body").cloned()))
            .collect();
        assert_eq!(bodies.len(), 100);
        for (n, body) in bodies.iter().enumerate() {
            let held = if n == 40 { Value::Forgotten } else { Value::text("a line of anyone") };
            assert_eq!(*body, held, "shelf {n}");
        }
    }
}
