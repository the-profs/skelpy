//! What a world keeps apart, in a program with a tenant (docs/design/tenants.md). A call runs in one place: inside an
//! organisation, where a collection of its rows is read as those rows only, found by the index of the field they
//! belong by, and what it writes is put back among the rows of the others, which it never touches; outside any, where
//! it sees no organisation's rows and may make an organisation; or across them, where it reads and writes them all.

use super::{Thrown, Touched, World};
use skelpy_core::check::program::Tenant;
use skelpy_core::check::relation::{allow_of, reads_guests};
use skelpy_core::map::{Map, Set};
use skelpy_core::syntax::ast;
use skelpy_core::value::Value;
use skelpy_core::value::list::{List, RowKey, Slot};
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

/// A kept collection as a call in this place reads it, its rows belonging by the field `by`: inside an organisation or
/// a domain, its rows, which the index of that field keeps as a list of their own, so a call costs the finding of them
/// and not the rows of every organisation, nor a copy of its own, and a `sum` or a `for` over them walks them as they
/// are kept; outside any, none; across them, all.
pub(crate) fn view_of(by: &str, value: &Value, place: &Place) -> Value {
    let Value::List(rows) = value else { return value.clone() };
    match place {
        Place::Across => value.clone(),
        Place::Outside => Value::List(List::new()),
        Place::Inside(id) => Value::List(rows.holding(by, id)),
    }
}

// What a row answers to, its `id`.
fn id_of(row: &Value) -> Option<&Value> {
    row.field("id").map(Value::reveal)
}

// Whether a row is the one kept there, not written again.
fn is_same(row: &Value, held: Option<&Value>) -> bool {
    matches!((row, held), (Value::Rec(row), Some(Value::Rec(held))) if row.addr() == held.addr())
}

/// What a call in this place wrote of a collection, put back among the rows it did not see, so a call in the same place
/// reads what it wrote, with the slots of the whole it touched. `before` is the collection as the call read it, and
/// `fresh` the organisations a call outside any makes. A reason when it wrote a row that is not its own to write.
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
    let ours = if let Place::Inside(id) = place { Some((by, id)) } else { None };
    merge_rows(whole, before, after, &own, ours).map(|(merged, slots)| (merged, Touched::Rows(slots))).map_err(|why| {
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
) -> Result<(Value, Vec<Slot>), String> {
    let own = |row: &Value| -> Result<(), String> {
        if belongs(by, row, key) { Ok(()) } else { Err(format!("a row of {name} of another domain")) }
    };
    merge_rows(whole, before, after, &own, Some((by, key)))
        .map_err(|why| if why.is_empty() { format!("{name} has a row of that Id in another domain") } else { why })
}

// What a call wrote of the part of a collection it read, whose rows belong by a field to a key, `ours`, and of which it
// read none when there is no key: put back in the whole, where each row it read has the slot it has there, with the slots
// it touched. A row it changed stays where it is, one it dropped is gone, and one it made is at the end, so it costs what
// it wrote and not the rows it read; a list made anew, whose rows have slots of their own, is put back by the ids of its
// rows and then in its order, among the slots of the part. Each row is one it may write, which `own` says, and an empty
// reason when one of its id is there that is not of the part.
fn merge_rows(
    whole: &Value,
    before: &Value,
    after: &Value,
    own: &dyn Fn(&Value) -> Result<(), String>,
    ours: Option<(&str, &Value)>,
) -> Result<(Value, Vec<Slot>), String> {
    let (read, wrote) = (before.items(), after.items());
    let mut merge = Merge { rows: whole.items().clone(), touched: Vec::new() };
    let mut gone: Vec<(Slot, Value)> = Vec::new();
    let mut came: Vec<(Slot, Value)> = Vec::new();
    for (slot, was, now) in wrote.changes_from(read, usize::MAX).unwrap_or_default() {
        if let Some(row) = &now {
            own(row)?;
        }
        match (was, now) {
            (Some(was), Some(now)) if id_of(&was) == id_of(&now) => merge.set(slot, now),
            (was, now) => {
                gone.extend(was.map(|row| (slot, row)));
                came.extend(now.map(|row| (slot, row)));
            }
        }
    }
    let end = |rows: &List| rows.len().checked_sub(1).and_then(|last| rows.slot_at(last));
    // The rows of a list made anew that the call read, each where it was.
    let mut placed: Set<Slot> = Set::default();
    if let Some(last) = end(read) {
        let left: Map<RowKey, (Slot, &Value)> =
            gone.iter().filter_map(|(slot, row)| Some((RowKey::of_row(row)?, (*slot, row)))).collect();
        came.retain(|(slot, row)| {
            let there = RowKey::of_row(row).filter(|_| *slot <= last).and_then(|key| left.get(&key));
            let Some((at, _)) = there.filter(|(at, was)| id_of(was) == id_of(row) && placed.insert(*at)) else {
                return true;
            };
            merge.set(*at, row.clone());
            false
        });
    }
    for (slot, _) in gone.iter().filter(|(slot, _)| !placed.contains(slot)) {
        merge.remove(*slot);
    }
    // The last row the call read that is where it was: what is before it and was not read is of a list made anew too.
    let stays = |slot: &Slot| {
        read.row(*slot).zip(wrote.row(*slot)).is_some_and(|(was, now)| id_of(was).is_some() && id_of(was) == id_of(now))
    };
    let kept = (0..wrote.len()).rev().filter_map(|at| wrote.slot_at(at)).find(stays);
    let anew = !placed.is_empty() || came.first().zip(kept).is_some_and(|((first, _), kept)| *first < kept);
    for (_, row) in came {
        let held = id_of(&row).and_then(|id| merge.rows.find_to_write(id)).and_then(|slot| merge.rows.row(slot));
        if held.is_some_and(|held| !ours.is_some_and(|(by, key)| belongs(by, held, key))) {
            return Err(String::new());
        }
        merge.push(row);
    }
    if let Some((by, key)) = ours.filter(|_| anew) {
        merge.order(&merge.rows.holding(by, key), wrote);
    }
    Ok((Value::List(merge.rows), merge.touched))
}

// The whole of a collection, as what a call wrote is put back in it, with the slots it touched.
struct Merge {
    rows: List,
    touched: Vec<Slot>,
}

impl Merge {
    fn set(&mut self, slot: Slot, row: Value) {
        if !is_same(&row, self.rows.row(slot)) {
            self.rows = self.rows.set(slot, row);
            self.touched.push(slot);
        }
    }

    fn remove(&mut self, slot: Slot) {
        self.rows = self.rows.remove(slot);
        self.touched.push(slot);
    }

    fn push(&mut self, row: Value) {
        self.rows = std::mem::take(&mut self.rows).pushed(row);
        self.touched.push(self.rows.slot_at(self.rows.len() - 1).expect("the row just put in"));
    }

    // The rows of a part put in the order of the list written, among the slots the part has.
    fn order(&mut self, part: &List, wrote: &List) {
        for at in 0..part.len().max(wrote.len()) {
            match (part.slot_at(at), wrote.get(at)) {
                (Some(slot), Some(row)) => self.set(slot, row.clone()),
                (Some(slot), None) => self.remove(slot),
                (None, Some(row)) => self.push(row.clone()),
                (None, None) => {}
            }
        }
    }
}

/// The organisations a call outside any made: each it wrote, as it read none.
fn made(written: &[(usize, Value)], at: usize) -> Vec<Value> {
    let rows = written.iter().filter(|(name, _)| *name == at).flat_map(|(_, value)| value.items().iter());
    rows.filter_map(id_of).cloned().collect()
}

impl World {
    // The tenant of the program, when it has one.
    pub(crate) fn tenant(&self) -> Option<&Tenant> {
        self.prog.tenant.as_ref()
    }

    /// Whether a person belongs to an organisation, for a call, which runs where the organisation's rows are.
    pub(crate) fn is_member(&self, org: &Value, person: &Value) -> bool {
        self.members_at().is_some_and(|at| self.names_member(&self.st.shared[at], org, person))
    }

    /// Whether a person belongs to an organisation, for a window: on a node of a cluster, with the copy of the other
    /// nodes, since the organisation's rows may be on any of them.
    pub(crate) fn is_member_seen(&self, org: &Value, person: &Value) -> bool {
        self.members_at().is_some_and(|at| self.names_member(&self.st.seen_value(at), org, person))
    }

    fn members_at(&self) -> Option<usize> {
        self.c.shared_at.get(self.tenant()?.members_collection.as_str()).copied()
    }

    // Whether a row of the members in an organisation names a person, found by the index of `person`, so the test reads
    // that person's memberships and not every organisation's.
    fn names_member(&self, members: &Value, org: &Value, person: &Value) -> bool {
        let Some(tenant) = self.tenant() else { return false };
        members.items().found("person", person).rows.iter().any(|row| {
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
                at.and_then(|at| match (&self.touched[at], written.iter().find(|(name, _)| *name == at)) {
                    (Some(Touched::Rows(slots)), Some((_, rows))) if slots.len() == 1 => {
                        rows.items().row(slots[0]).and_then(id_of).cloned()
                    }
                    _ => None,
                })
            }
            Place::Across => None,
        };
        let Some(id) = id else { return ops };
        ops.into_iter()
            .map(|op| {
                let kind = skelpy_core::log::event::text_of(&op, "op");
                if (kind == "after" || kind == "then") && op.field("tenant").is_none() {
                    skelpy_core::log::event::set_field(&op, "tenant", id.clone())
                } else {
                    op
                }
            })
            .collect()
    }

    // What a call wrote of the collections of an organisation, put back among the rows it did not see, each collection
    // once, from the last value the call wrote of it. One that wrote a row that is not its own is refused, and the
    // server log says which.
    pub(crate) fn put_back(&mut self) -> Result<(), Thrown> {
        self.put_back_domain()?;
        let (Some(tenant), Some(place)) = (self.prog.tenant.clone(), self.st.place.clone()) else { return Ok(()) };
        let Some(mut writes) = self.writes.take() else { return Ok(()) };
        last_of_each(&mut writes);
        let organisations = self.c.shared_at.get(tenant.collection.as_str()).filter(|_| place == Place::Outside);
        let fresh = organisations.map(|at| made(&writes, *at)).unwrap_or_default();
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

// The writes of a call, each name once with the last value written of it, in the order the names were first written:
// each value is the whole of what the call reads of the name, so the last holds what the others did.
fn last_of_each(writes: &mut Vec<(usize, Value)>) {
    if writes.len() < 2 {
        return;
    }
    let mut kept: Vec<(usize, Value)> = Vec::with_capacity(writes.len());
    for (at, value) in writes.drain(..) {
        match kept.iter_mut().find(|(held, _)| *held == at) {
            Some(held) => held.1 = value,
            None => kept.push((at, value)),
        }
    }
    *writes = kept;
}

/// A domain that a call of none entered by calling an effect of one: the place of its roots, its root, and how many
/// rows of each collection of the domain's rows the call had touched when it entered.
pub(crate) struct Entered {
    roots: usize,
    key: Value,
    touched: Vec<(usize, usize)>,
}

// How many rows a call touched of a name, every one when it wrote it whole.
fn count(touched: Option<&Touched>) -> usize {
    match touched {
        None => 0,
        Some(Touched::Rows(rows)) => rows.len(),
        Some(Touched::Whole) => usize::MAX,
    }
}

impl World {
    // The collections of the rows of the domains of a collection of roots.
    fn rows_of_domains(&self, roots: usize) -> Vec<usize> {
        (0..self.c.shared.len())
            .filter(|at| self.st.domain_of[*at].as_ref().is_some_and(|(of, _)| *of == roots))
            .collect()
    }

    /// Whether a row is one a call reaches by its key: in a domain, of a collection of its rows, a row of its root;
    /// anywhere else, any.
    pub(crate) fn of_domain(&self, at: usize, row: Option<&Value>) -> bool {
        match (self.st.domain_rows(at), row) {
            (Some((by, key)), Some(row)) => belongs(by, row, key),
            _ => true,
        }
    }

    /// A write that is not the call's own, refused, as the server log says.
    pub(crate) fn not_own(&self, at: usize, why: &str) -> Thrown {
        Thrown::Halt {
            failure: "forbidden".into(),
            detail: Some(format!("{} {why}, which the call does not write", self.c.shared[at])),
        }
    }

    /// A row written in a domain is its root's, which the compiler filled, and one of another domain is refused.
    pub(crate) fn own_row(&self, at: usize, row: &Value) -> Result<(), Thrown> {
        if matches!(row, Value::Rec(_)) && !self.of_domain(at, Some(row)) {
            return Err(self.not_own(at, "is given a row of another domain"));
        }
        Ok(())
    }

    /// A collection of a domain's rows written whole in the domain: its rows as written, put back among the other
    /// domains', with the slots of the whole it touched; none outside a domain.
    pub(crate) fn whole_in_domain(&self, at: usize, value: &Value) -> Result<Option<(Value, Vec<Slot>)>, Thrown> {
        let Some((by, key)) = self.st.domain_rows(at) else { return Ok(None) };
        let name = self.c.shared[at].clone();
        merge_domain(&name, by, self.st.whole(at), self.st.read(at), value, key).map(Some).map_err(|why| Thrown::Halt {
            failure: "forbidden".into(),
            detail: Some(format!("{why}, which the call does not write")),
        })
    }

    /// A call of no domain enters the domain of an effect it calls: what it wrote outside any domain is checked first.
    pub(crate) fn enter_rows(&mut self) -> Result<Option<Entered>, Thrown> {
        let Some((roots, key)) = self.st.domain.clone() else { return Ok(None) };
        self.check_outside()?;
        let touched =
            self.rows_of_domains(roots).into_iter().map(|at| (at, count(self.touched[at].as_ref()))).collect();
        Ok(Some(Entered { roots, key, touched }))
    }

    /// The call inside a domain ended: each row it wrote was its root's, checked as it was written, so none is checked
    /// again outside the domain; and a root that is not there when it ends has none of its rows written.
    pub(crate) fn leave_rows(&mut self, entered: Entered) -> Result<(), Thrown> {
        let Entered { roots, key, touched } = entered;
        let mut wrote = false;
        for (at, before) in touched {
            let now = count(self.touched[at].as_ref());
            wrote |= now > before;
            self.domain_checked[at] = now;
        }
        self.root_there(roots, &key, wrote)
    }

    // A call in a domain: its rows were written in their place, each checked; what is left is whether its root is
    // there. With the call outside any domain, what it wrote of the domains' rows is checked.
    fn put_back_domain(&mut self) -> Result<(), Thrown> {
        match self.st.domain.clone() {
            Some((roots, key)) => {
                let wrote = self.rows_of_domains(roots).into_iter().any(|at| count(self.touched[at].as_ref()) > 0);
                self.root_there(roots, &key, wrote)
            }
            None => self.check_outside(),
        }
    }

    // A call that wrote rows of the domain of a root that is not there when it ends, never made or taken away, is
    // refused: its rows would be of no root, which nothing reaches or takes away.
    fn root_there(&self, roots: usize, key: &Value, wrote: bool) -> Result<(), Thrown> {
        if !wrote || self.st.whole(roots).items().find(key).is_some() {
            return Ok(());
        }
        let name = &self.c.shared[roots];
        Err(Thrown::Halt {
            failure: "unavailable".into(),
            detail: Some(format!(
                "a call in the domain of {name}[{}] writes rows of it, and that row of {name} is not there",
                key.short().unwrap_or_else(|| key.show())
            )),
        })
    }

    // The rows of the collections of domains a call wrote outside any domain since they were last checked: each is a
    // first row of a root the call made, which names it. A call outside a domain reaches no row of a domain that was
    // there before it, nor the rows of a domain whole.
    fn check_outside(&mut self) -> Result<(), Thrown> {
        for at in 0..self.c.shared.len() {
            let Some((roots, by)) = self.st.domain_of[at].clone() else { continue };
            let from = self.domain_checked[at];
            let slots = match &self.touched[at] {
                None => continue,
                Some(Touched::Rows(slots)) if slots.len() <= from => continue,
                Some(Touched::Rows(slots)) => slots[from..].to_vec(),
                Some(Touched::Whole) => {
                    return Err(Thrown::Halt {
                        failure: "forbidden".into(),
                        detail: Some(format!(
                            "{} written whole outside any domain, which the call does not write",
                            self.c.shared[at]
                        )),
                    });
                }
            };
            let total = from + slots.len();
            let written = self.st.whole(at).items().clone();
            let there = self.st.placed(at).items().clone();
            for slot in slots {
                // A row taken away was there before the call, of a root it did not make.
                let row = written.row(slot).or_else(|| there.row(slot));
                let Some(row) = row else { continue };
                let root = row.field(&by).unwrap_or(&Value::None);
                let made = written.row(slot).is_some()
                    && self.st.whole(roots).items().find(root).is_some()
                    && self.st.placed(roots).items().find(root).is_none();
                if !made {
                    return Err(Thrown::Halt {
                        failure: "forbidden".into(),
                        detail: Some(format!(
                            "a row of {} of a {by} the call did not make, written outside its domain, which the call does not write",
                            self.c.shared[at]
                        )),
                    });
                }
            }
            self.domain_checked[at] = total;
        }
        Ok(())
    }

    /// An event that took away roots of domains: their rows are cleared after it.
    fn note_dropped(&mut self, rewritten: &[super::call::Rewritten]) {
        if self.dropping.is_none() {
            return;
        }
        let mut gone: Vec<(usize, Value)> = Vec::new();
        for write in rewritten {
            if !self.st.domain_of.iter().flatten().any(|(roots, _)| *roots == write.at) {
                continue;
            }
            let ids = match write.rows.as_ref().and_then(|patch| patch.field("rows")) {
                Some(rows) => rows
                    .items()
                    .iter()
                    .filter(|item| {
                        item.field("after").is_none_or(|after| *after == Value::None)
                            && item.field("before").is_some_and(|before| *before != Value::None)
                    })
                    .filter_map(|item| item.field("id").cloned())
                    .collect(),
                None => closed_by(&write.before, &write.after),
            };
            gone.extend(ids.into_iter().map(|id| (write.at, id)));
        }
        if let Some(dropping) = &mut self.dropping {
            for one in gone {
                if !dropping.contains(&one) {
                    dropping.push(one);
                }
            }
        }
    }

    // The roots whose rows stay when they are not there, as after a log was read that a crash cut between the event
    // that took a root away and those that cleared its rows: each value of the field rows name their root by that no
    // root is.
    fn orphaned_rows(&self) -> Vec<(usize, Value)> {
        let mut found: Vec<(usize, Value)> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for at in 0..self.c.shared.len() {
            let Some((roots, by)) = self.st.domain_of[at].clone() else { continue };
            let there = self.st.shared[roots].items();
            for row in self.st.shared[at].items().iter() {
                if let Some(id @ Value::Id(_)) = row.field(&by)
                    && there.find(id).is_none()
                    && seen.insert(format!("{roots}:{}", id.key()))
                {
                    found.push((roots, id.clone()));
                }
            }
        }
        found
    }

    /// The rows of each root taken away cleared, as events `close` of the clock of a bounded number of rows each, one
    /// after the other until none is left: so a commit stays bounded however many rows a root had, and nothing reads
    /// them in between, since they follow the event that took the root at once.
    pub(crate) fn clear_dropped(&mut self) {
        if self.prog.domains.roots.is_empty() {
            return;
        }
        if self.dropping.is_none() {
            self.dropping = Some(self.orphaned_rows());
        }
        while let Some((roots, key)) = self.dropping.as_ref().and_then(|dropping| dropping.first().cloned()) {
            // A root made again under its Id keeps what is there.
            let gone = self.st.shared[roots].items().find(&key).is_none();
            let mut after: Vec<Cleared> = Vec::new();
            let mut room = CLOSE_ROWS;
            for at in self.rows_of_domains(roots) {
                if room == 0 || !gone {
                    break;
                }
                let Some((_, by)) = self.st.domain_of[at].clone() else { continue };
                if let Some(cleared) = cleared(&self.st.shared[at], at, &by, &key, &mut room) {
                    after.push(cleared);
                }
            }
            if after.is_empty() {
                if let Some(dropping) = &mut self.dropping {
                    dropping.retain(|held| *held != (roots, key.clone()));
                }
                continue;
            }
            self.clock_event("close", vec![key], after);
        }
    }

    /// The rows of the roots a commit took away cleared right after it, as part of the same change to the people
    /// watching, which stays the call's.
    pub(crate) fn clear_dropped_now(&mut self) {
        if self.prog.domains.roots.is_empty() || self.dropping.as_ref().is_some_and(Vec::is_empty) {
            return;
        }
        let carrying = std::mem::replace(&mut self.carrying, true);
        let caller = self.surf.cause_caller.clone();
        let before = std::mem::take(&mut self.surf.cause_before);
        let bytes = self.surf.last_patch_bytes;
        self.clear_dropped();
        self.surf.cause_caller = caller;
        self.surf.cause_before = before;
        self.surf.last_patch_bytes = bytes;
        self.carrying = carrying;
    }
}

/// The most rows of an organisation taken away that one event of the clock clears, so a commit stays bounded however
/// many rows the organisation had.
const CLOSE_ROWS: usize = 500;

/// A collection with rows of a root taken away cleared: its place, its rows after, and the slots it cleared.
pub(crate) type Cleared = (usize, Value, Option<Vec<Slot>>);

// A collection with at most `room` rows of a root taken away cleared, found through the index of the field they belong
// by, so an event of the clock costs the rows it clears and not the rows the collection holds; none when it has none.
fn cleared(value: &Value, at: usize, by: &str, owner: &Value, room: &mut usize) -> Option<Cleared> {
    let rows = value.items();
    let slots = rows.slots_holding(by, owner, *room);
    if slots.is_empty() {
        return None;
    }
    *room -= slots.len();
    let mut next = rows.clone();
    for slot in &slots {
        next = next.remove(*slot);
    }
    Some((at, Value::List(next), Some(slots)))
}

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
        self.note_dropped(rewritten);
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
        self.clear_dropped();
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
            let mut after: Vec<Cleared> = Vec::new();
            for at in self.kept_rows() {
                if room == 0 {
                    break;
                }
                let Some(by) = self.st.by[at].clone() else { continue };
                if let Some(cleared) = cleared(&self.st.shared[at], at, &by, &id, &mut room) {
                    after.push(cleared);
                }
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

#[cfg(test)]
mod tests {
    use super::{belongs, merge_rows};
    use skelpy_core::value::list::{List, Slot};
    use skelpy_core::value::{Rec, Value};

    fn number(n: usize) -> Value {
        Value::Int(i64::try_from(n).expect("a number"))
    }

    fn row(id: usize, org: usize, n: usize) -> Value {
        Value::Rec(Rec::sorted(vec![("id".into(), number(id)), ("n".into(), number(n)), ("org".into(), number(org))]))
    }

    // What a call wrote of the part it read: some rows changed, dropped, and made, and now and then the list made anew,
    // each of its rows as it was or written again, fewer of them, or in another order.
    fn written(read: &List, draw: &mut dyn FnMut(usize) -> usize, next: &mut usize) -> List {
        let mut list = read.clone();
        for _ in 0..draw(5) {
            let at = draw(list.len().max(1));
            list = match (draw(5), list.slot_at(at)) {
                (0, Some(slot)) => list.remove(slot),
                (1, Some(_)) => {
                    let end = list.slot_at(list.len() - 1).expect("a row");
                    list.remove(end)
                }
                (2 | 3, Some(slot)) => {
                    let held = list.row(slot).and_then(|row| row.field("id")).cloned().expect("a row has an id");
                    let Value::Int(id) = held else { unreachable!("an id is a number here") };
                    list.set(slot, row(usize::try_from(id).expect("a number"), 1, draw(1000)))
                }
                _ => {
                    *next += 1;
                    list.push(row(*next, 1, 0))
                }
            };
        }
        match draw(8) {
            0 => list.to_vec().into_iter().rev().collect(),
            1 => list.iter().filter(|_| draw(3) > 0).cloned().collect(),
            2 => list
                .iter()
                .map(|held| match held.field("id") {
                    Some(Value::Int(id)) => row(usize::try_from(*id).expect("a number"), 1, 7),
                    _ => unreachable!("an id is a number here"),
                })
                .collect(),
            _ => list,
        }
    }

    // A call reads what it wrote, in its order, and the rows of the others are what they were, in theirs; and the slots
    // it touched are all of those that changed.
    #[test]
    fn what_a_call_wrote_of_a_part_is_what_the_part_holds_after_it() {
        let mut state = 11_u64;
        let mut draw = move |below: usize| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            usize::try_from((state >> 33) % below as u64).expect("a number")
        };
        let mut next = 0;
        for size in [0, 3, 12, 60, 400] {
            let mut whole: List = (0..size)
                .map(|_| {
                    next += 1;
                    row(next, draw(3), 0)
                })
                .collect();
            for step in 0..600 {
                let read = whole.holding("org", &number(1));
                let wrote = written(&read, &mut draw, &mut next);
                let own =
                    |row: &Value| if belongs("org", row, &number(1)) { Ok(()) } else { Err("not its own".into()) };
                let part = |list: &List| Value::List(list.clone());
                let (merged, touched) =
                    merge_rows(&part(&whole), &part(&read), &part(&wrote), &own, Some(("org", &number(1))))
                        .expect("the rows are its own");
                let merged = merged.items().clone();
                assert_eq!(merged.holding("org", &number(1)), wrote, "size {size}, step {step}");
                for other in [0, 2] {
                    assert_eq!(merged.holding("org", &number(other)), whole.holding("org", &number(other)));
                }
                let mut changed: Vec<Slot> = Vec::new();
                for (slot, _, _) in merged.changes_from(&whole, usize::MAX).expect("no more than every one") {
                    changed.push(slot);
                }
                assert!(changed.iter().all(|slot| touched.contains(slot)), "size {size}, step {step}");
                whole = merged;
            }
        }
    }

    #[test]
    fn a_row_of_an_id_another_part_holds_is_refused() {
        let whole: List = (0..30).map(|id| row(id, id % 2, 0)).collect();
        let read = whole.holding("org", &number(1));
        let wrote = read.push(row(4, 1, 0));
        let part = |list: &List| Value::List(list.clone());
        let merged = merge_rows(&part(&whole), &part(&read), &part(&wrote), &|_| Ok(()), Some(("org", &number(1))));
        assert_eq!(merged.map(|_| ()), Err(String::new()));
    }
}
