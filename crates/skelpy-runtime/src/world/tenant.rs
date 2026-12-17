//! What a world keeps apart, in a program with a tenant (docs/design/tenants.md). A call runs in one place: inside an
//! organisation, where a collection of its rows is read as those rows only, found by the index of the field they
//! belong by, and what it writes is put back among the rows of the others, which it never touches; outside any, where
//! it sees no organisation's rows and may make an organisation; or across them, where it reads and writes them all.

use super::{Thrown, Touched, World};
use skelpy_core::check::program::Tenant;
use skelpy_core::check::relation::{allow_of, reads_guests};
use skelpy_core::syntax::ast;
use skelpy_core::value::list::{List, Slot};
use skelpy_core::value::{Rec, Value};
use std::collections::HashSet;
use std::sync::Arc;

/// Where a call runs among the organisations.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Place {
    Inside(Value),
    Outside,
    Across,
}

/// The organisation a message, a job, or a test gives the calls it makes, over a window's.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Given {
    /// None is given: the call runs in its window's.
    Not,
    /// The call runs in none.
    Nowhere,
    /// The call runs in this one.
    In(Value),
}

impl Given {
    /// What a message or a job that runs in an organisation, or in none, gives.
    pub(crate) fn of(tenant: Option<&Value>) -> Given {
        tenant.map_or(Given::Nowhere, |id| Given::In(id.clone()))
    }
}

/// Whether a collection is one a place reads only part of: an organisation's rows, or the organisations.
pub(crate) fn kept(tenant: &Tenant, name: &str) -> bool {
    tenant.organisations.contains(name) || tenant.scoped.contains(name)
}

/// The field a row of a kept collection belongs to an organisation by: its own `id`, of the organisations.
pub(crate) fn by_field<'t>(tenant: &'t Tenant, name: &str) -> &'t str {
    if tenant.organisations.contains(name) { "id" } else { &tenant.field }
}

// Whether a row of a collection belongs to the organisation: its field says so.
fn belongs(by: &str, row: &Value, id: &Value) -> bool {
    row.field(by).unwrap_or(&Value::None) == id
}

/// A kept collection as a call in this place reads it, its rows belonging by the field `by`: inside an organisation,
/// its rows, found by the index of that field, so a call costs the rows of its organisation and not every
/// organisation's; outside any, none; across them, all.
pub(crate) fn view_of(by: &str, value: &Value, place: &Place) -> Value {
    let Value::List(rows) = value else { return value.clone() };
    match place {
        Place::Across => value.clone(),
        Place::Outside => Value::List(List::new()),
        Place::Inside(id) => Value::List(
            rows.rows_with(by, id)
                .into_iter()
                .filter_map(|slot| rows.row(slot))
                .filter(|row| belongs(by, row, id))
                .cloned()
                .collect(),
        ),
    }
}

// A row as itself: the record it is, by where it is kept, so two rows that hold the same are told apart as the first
// build tells two objects apart; a row that is not a record by its value.
fn same_row_held(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Rec(a), Value::Rec(b)) => Rec::ptr_eq(a, b),
        _ => a == b,
    }
}

fn holds(rows: &List, row: &Value, pointers: &HashSet<usize>) -> bool {
    match row {
        Value::Rec(rec) => pointers.contains(&rec.addr()),
        _ => rows.iter().any(|held| same_row_held(held, row)),
    }
}

fn pointers(rows: &List) -> HashSet<usize> {
    rows.iter()
        .filter_map(|row| match row {
            Value::Rec(rec) => Some(rec.addr()),
            _ => None,
        })
        .collect()
}

/// What a call in this place wrote of a collection, put back among the rows it did not see: each row it changed or made
/// where it is, or at the end, and each it dropped gone; with the slots of the whole it touched. `before` is the
/// collection as the call read it, and `fresh` the organisations a call outside any makes. A reason when it wrote a row
/// that is not its own to write.
pub(crate) fn merge_into(
    tenant: &Tenant,
    name: &str,
    whole: &Value,
    before: &Value,
    after: &Value,
    place: &Place,
    fresh: &[Value],
) -> Result<(Value, Touched), String> {
    if !kept(tenant, name) || *place == Place::Across {
        return Ok((after.clone(), Touched::Whole));
    }
    let by = by_field(tenant, name);
    // A row made inside an organisation is its own, which the compiler filled; outside any, only an organisation.
    let own = |row: &Value| -> Result<(), String> {
        match place {
            Place::Inside(id) if !belongs(by, row, id) => {
                Err(format!("a row of {name} that is not this organisation's"))
            }
            Place::Outside if !tenant.organisations.contains(name) && !fresh.iter().any(|id| belongs(by, row, id)) => {
                Err(format!("a row of {name} of an organisation the call did not make"))
            }
            _ => Ok(()),
        }
    };
    let ours = |held: &Value| match place {
        Place::Inside(id) => belongs(by, held, id),
        _ => false,
    };
    merge_rows(whole, before, after, &own, &ours).map_err(|why| {
        if why.is_empty() { format!("{name} has a row of that Id in another organisation") } else { why }
    })
}

/// What a call in a domain wrote of a collection of its rows, put back among the rows of the other domains, as an
/// organisation's are: a row it makes is its root's, which the compiler filled, and a row of another domain is not its
/// to write.
pub(crate) fn merge_domain(
    name: &str,
    by: &str,
    whole: &Value,
    before: &Value,
    after: &Value,
    key: &Value,
) -> Result<(Value, Touched), String> {
    let own = |row: &Value| -> Result<(), String> {
        if belongs(by, row, key) { Ok(()) } else { Err(format!("a row of {name} of another domain")) }
    };
    merge_rows(whole, before, after, &own, &|held: &Value| belongs(by, held, key))
        .map_err(|why| if why.is_empty() { format!("{name} has a row of that Id in another domain") } else { why })
}

// The rows a call wrote of the part of a collection it read, put back in the whole: each row it dropped gone, each it
// changed where it is, each it made at the end, when it is one it may write (`own`), over a row of that Id only when
// that one was its to see (`ours`), and an empty reason when it was not; with the slots it touched.
fn merge_rows(
    whole: &Value,
    before: &Value,
    after: &Value,
    own: &dyn Fn(&Value) -> Result<(), String>,
    ours: &dyn Fn(&Value) -> bool,
) -> Result<(Value, Touched), String> {
    let read = before.items().clone();
    let wrote = after.items().clone();
    let (read_at, wrote_at) = (pointers(&read), pointers(&wrote));
    let mut rows = whole.items().clone();
    let mut touched: Vec<Slot> = Vec::new();
    let at = |rows: &List, row: &Value| row.field("id").and_then(|id| rows.find_to_write(id.reveal()));
    for row in read.iter() {
        if holds(&wrote, row, &wrote_at) {
            continue;
        }
        if let Some(slot) = at(&rows, row) {
            rows = rows.remove(slot);
            touched.push(slot);
        }
    }
    for row in wrote.iter() {
        if holds(&read, row, &read_at) {
            continue;
        }
        own(row)?;
        if let Some(slot) = at(&rows, row) {
            if !rows.row(slot).is_some_and(ours) {
                return Err(String::new());
            }
            rows = rows.set(slot, row.clone());
            touched.push(slot);
        } else {
            rows = rows.push(row.clone());
            touched.push(rows.slot_at(rows.len() - 1).expect("the row just put in"));
        }
    }
    Ok((Value::List(rows), Touched::Rows(touched)))
}

/// The organisations a call outside any made: those it wrote that were not there before it.
pub(crate) fn made(written: &[(usize, Value)], at: usize, before: &Value) -> Vec<Value> {
    let there = before.items();
    let mut fresh: Vec<Value> = Vec::new();
    for (_, value) in written.iter().filter(|(name, _)| *name == at) {
        for row in value.items().iter() {
            if let Some(id) = row.field("id")
                && there.find(id).is_none()
                && !fresh.contains(id)
            {
                fresh.push(id.clone());
            }
        }
    }
    fresh
}

impl World {
    // The tenant of the program, when it has one.
    pub(crate) fn tenant(&self) -> Option<&Tenant> {
        self.prog.tenant.as_ref()
    }

    /// Whether a person belongs to an organisation: a row of the members in it names them, found by the index of
    /// `person`, so the test reads that person's memberships and not every organisation's.
    pub(crate) fn is_member(&self, org: &Value, person: &Value) -> bool {
        let Some(tenant) = self.tenant() else { return false };
        let Some(&at) = self.c.shared_at.get(tenant.members_collection.as_str()) else { return false };
        let rows = self.st.shared[at].items();
        rows.rows_with("person", person).into_iter().filter_map(|slot| rows.row(slot)).any(|row| {
            row.field(&tenant.field).unwrap_or(&Value::None) == org
                && row.field("person").unwrap_or(&Value::None) == person
        })
    }

    /// Where a call runs among the organisations: inside the one a message, a job, or a test gives it, or the one the
    /// caller's window works in; outside any, or across them, for an effect that says so. A reason, for the server log,
    /// when it cannot run; an empty one for a person who is not a member, who is refused as an `allow` refuses.
    pub(crate) fn place_among(&self, effect: &ast::Effect, as_: &str, caller: &Value) -> Result<Option<Place>, String> {
        let Some(tenant) = self.tenant() else { return Ok(None) };
        if effect.name == "forget" {
            return Ok(None);
        }
        match effect.place {
            Some(ast::Place::Outside) => return Ok(Some(Place::Outside)),
            Some(ast::Place::Across) => return Ok(Some(Place::Across)),
            None => {}
        }
        let id = match &self.given_tenant {
            Given::In(id) => Some(id.clone()),
            Given::Nowhere => None,
            Given::Not => match &self.st.place {
                Some(Place::Inside(id)) => Some(id.clone()),
                _ => self.st.sessions.get(as_).and_then(|session| session.tenant.clone()),
            },
        };
        let name = &effect.name;
        let Some(id) = id else { return Err(format!("{name} runs inside an organisation, and the call names none")) };
        let there = self
            .c
            .shared_at
            .get(tenant.collection.as_str())
            .is_some_and(|at| self.st.shared[*at].items().find(&id).is_some());
        if !there {
            return Err(format!("{name} runs inside an organisation, and the call names one there is not"));
        }
        // A person who is not a member calls only an effect whose allow reads a relation across organisations.
        if self.is_person(caller) && !self.is_member(&id, caller) && !reads_guests(&self.prog, allow_of(effect)) {
            return Err(String::new());
        }
        Ok(Some(Place::Inside(id)))
    }

    /// Whether a caller is a person, and not the clock, the operator, or a gate.
    pub(crate) fn is_person(&self, caller: &Value) -> bool {
        !self.is_clock(caller) && *caller != self.st.operator_id && !self.is_gate(caller)
    }

    // The messages a call sends, each with the organisation it runs in: the call's own inside one, and the one it made
    // outside any. Across them, the one the message names.
    pub(crate) fn stamped(&self, ops: Vec<Value>, written: &[(usize, Value)]) -> Vec<Value> {
        let (Some(tenant), Some(place)) = (self.tenant(), &self.st.place) else { return ops };
        let id = match place {
            Place::Inside(id) => Some(id.clone()),
            Place::Outside => {
                let at = self.c.shared_at.get(tenant.collection.as_str()).copied();
                let fresh = at.map(|at| made(written, at, &self.st.shared[at])).unwrap_or_default();
                if fresh.len() == 1 { fresh.into_iter().next() } else { None }
            }
            Place::Across => None,
        };
        let Some(id) = id else { return ops };
        ops.into_iter()
            .map(|op| {
                let kind = skelpy_core::log::event::text_of(&op, "op");
                let Value::Rec(rec) = &op else { return op };
                if (kind == "after" || kind == "then") && op.field("tenant").is_none() {
                    Value::Rec(rec.with_field(&"tenant".into(), id.clone()))
                } else {
                    op
                }
            })
            .collect()
    }

    // What a call wrote of the collections of an organisation, put back among the rows it did not see. One that wrote a
    // row that is not its own is refused, and the server log says which.
    pub(crate) fn put_back(&mut self) -> Result<(), Thrown> {
        self.put_back_domain()?;
        let (Some(tenant), Some(place)) = (self.prog.tenant.clone(), self.st.place.clone()) else { return Ok(()) };
        let Some(mut writes) = self.writes.take() else { return Ok(()) };
        let fresh = match place {
            Place::Outside => self
                .c
                .shared_at
                .get(tenant.collection.as_str())
                .map(|at| made(&writes, *at, &self.st.shared[*at]))
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        for (at, value) in &mut writes {
            let name = self.c.shared[*at].clone();
            let whole = &self.st.shared[*at];
            let before = match &self.st.by[*at] {
                Some(by) => view_of(by, whole, &place),
                None => whole.clone(),
            };
            match merge_into(&tenant, &name, whole, &before, value, &place, &fresh) {
                Ok((merged, touched)) => {
                    *value = merged;
                    if kept(&tenant, &name) && place != Place::Across {
                        self.touched[*at] = Some(touched);
                    }
                }
                Err(why) => {
                    self.writes = Some(writes);
                    return Err(Thrown::Halt {
                        failure: "forbidden".into(),
                        detail: Some(format!("{why}, which the call does not write")),
                    });
                }
            }
        }
        self.writes = Some(writes);
        Ok(())
    }
}

impl World {
    // What a call in a domain wrote of the collections of its rows, put back among the rows of the other domains, as
    // the place of the call reads them; and, when it dropped its root, its rows dropped with it.
    fn put_back_domain(&mut self) -> Result<(), Thrown> {
        let Some((roots, key)) = self.st.domain.clone() else { return Ok(()) };
        let Some(mut writes) = self.writes.take() else { return Ok(()) };
        let tenant = self.prog.tenant.clone();
        for (at, value) in &mut writes {
            let Some((of, by)) = self.st.domain_of[*at].clone() else { continue };
            if of != roots {
                continue;
            }
            let name = self.c.shared[*at].clone();
            let base = self.st.placed(*at).clone();
            let before = view_of(&by, &base, &Place::Inside(key.clone()));
            match merge_domain(&name, &by, &base, &before, value, &key) {
                Ok((merged, touched)) => {
                    *value = merged;
                    if !tenant.as_ref().is_some_and(|tenant| kept(tenant, &name)) {
                        self.touched[*at] = Some(touched);
                    }
                }
                Err(why) => {
                    self.writes = Some(writes);
                    return Err(Thrown::Halt {
                        failure: "forbidden".into(),
                        detail: Some(format!("{why}, which the call does not write")),
                    });
                }
            }
        }
        // A root dropped takes the rows of its domain: each collection of them, as it is now, without them.
        let dropped = writes
            .iter()
            .rev()
            .find(|(at, _)| *at == roots)
            .is_some_and(|(_, value)| value.items().find(&key).is_none());
        if dropped {
            for at in 0..self.c.shared.len() {
                let Some((of, by)) = self.st.domain_of[at].clone() else { continue };
                if of != roots {
                    continue;
                }
                let name = self.c.shared[at].clone();
                let base = match writes.iter().rev().find(|(one, _)| *one == at) {
                    Some((_, value)) => value.clone(),
                    None => self.st.placed(at).clone(),
                };
                let before = view_of(&by, &base, &Place::Inside(key.clone()));
                if before.items().is_empty() {
                    continue;
                }
                let empty = Value::List(List::new());
                let (merged, touched) = merge_domain(&name, &by, &base, &before, &empty, &key)
                    .map_err(|why| Thrown::Halt { failure: "forbidden".into(), detail: Some(why) })?;
                if !tenant.as_ref().is_some_and(|tenant| kept(tenant, &name)) {
                    self.touched[at] = Some(touched);
                }
                writes.push((at, merged));
            }
        }
        self.writes = Some(writes);
        Ok(())
    }
}

/// The most rows of an organisation taken away that one event of the clock clears, so a commit stays bounded however
/// many rows the organisation had.
const CLOSE_ROWS: usize = 500;

/// The organisations a write took away: those of the list before that the list after does not hold.
pub(crate) fn closed_by(before: &Value, after: &Value) -> Vec<Value> {
    let after = after.items();
    before.items().iter().filter_map(|row| row.field("id")).filter(|id| after.find(id).is_none()).cloned().collect()
}

impl World {
    // The kept collections whose rows belong to an organisation, in the order the program declares them, the
    // organisations themselves left out.
    fn kept_rows(&self) -> Vec<usize> {
        let Some(tenant) = self.tenant() else { return Vec::new() };
        (0..self.c.shared.len())
            .filter(|at| self.st.by[*at].is_some() && *self.c.shared[*at] != *tenant.collection)
            .collect()
    }

    // The organisations whose rows stay when they are not there, as after a log was read: each value of the field rows
    // belong by that no organisation is.
    fn orphaned(&self) -> Vec<Value> {
        let Some(tenant) = self.tenant() else { return Vec::new() };
        let Some(&orgs) = self.c.shared_at.get(tenant.collection.as_str()) else { return Vec::new() };
        let there = self.st.shared[orgs].items();
        let mut found: Vec<Value> = Vec::new();
        for at in self.kept_rows() {
            let by = self.st.by[at].clone().unwrap_or_else(|| Arc::from(""));
            for row in self.st.shared[at].items().iter() {
                // A row that names no organisation is of none that was taken away.
                if let Some(id @ Value::Id(_)) = row.field(&by)
                    && there.find(id).is_none()
                    && !found.contains(id)
                {
                    found.push(id.clone());
                }
            }
        }
        found
    }

    /// An event that wrote the organisations: those it took away have their rows cleared by the clock.
    pub(crate) fn note_closed(&mut self, rewritten: &[super::call::Rewritten]) {
        let Some(tenant) = self.prog.tenant.clone() else { return };
        let Some(write) = rewritten.iter().find(|write| *self.c.shared[write.at] == *tenant.collection) else { return };
        // Before they are first found from the state, they are found then with the others.
        if let Some(closing) = &mut self.closing {
            for id in closed_by(&write.before, &write.after) {
                if !closing.contains(&id) {
                    closing.push(id);
                }
            }
        }
    }

    /// The rows of an organisation that is not there cleared by the clock, as events `close` of a bounded number of
    /// rows each, one after the other, until none is left; a window that was in it goes to the first screen.
    pub(crate) fn clear_closed(&mut self) -> Result<(), Thrown> {
        if self.prog.tenant.is_none() {
            return Ok(());
        }
        if self.closing.is_none() {
            self.closing = Some(self.orphaned());
        }
        let closing = self.closing.clone().unwrap_or_default();
        let home = self.c.screens.first().map_or_else(|| Arc::from(""), |screen| screen.name.clone());
        for id in closing {
            let windows: Vec<Arc<str>> = self
                .st
                .sessions
                .named()
                .filter(|(_, state)| state.tenant.as_ref() == Some(&id))
                .map(|(name, _)| name.clone())
                .collect();
            for name in windows {
                self.go(&name, &home, Vec::new(), false, None)?;
            }
            let mut room = CLOSE_ROWS;
            let mut after: Vec<(usize, Value)> = Vec::new();
            for at in self.kept_rows() {
                if room == 0 {
                    break;
                }
                let Some(by) = self.st.by[at].clone() else { continue };
                let rows = self.st.shared[at].items().clone();
                let mut gone: Vec<Slot> = rows
                    .rows_with(&by, &id)
                    .into_iter()
                    .filter(|slot| rows.row(*slot).is_some_and(|row| belongs(&by, row, &id)))
                    .collect();
                gone.truncate(room);
                if gone.is_empty() {
                    continue;
                }
                room -= gone.len();
                let mut next = rows;
                for slot in gone {
                    next = next.remove(slot);
                }
                after.push((at, Value::List(next)));
            }
            if after.is_empty() {
                if let Some(closing) = &mut self.closing {
                    closing.retain(|held| *held != id);
                }
                continue;
            }
            self.clock_event("close", vec![id], after);
        }
        Ok(())
    }
}
