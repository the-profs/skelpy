//! A person's values: marked with whose they are as the state keeps them, cleared at the end of their day or by
//! `forget`, found by their person wherever they are, and sealed for a window that is not theirs.

use super::list::{List, Slot};
use super::{Personal, Rec, Value};
use crate::map::Map;
use std::sync::Arc;

/// A day, in milliseconds: a value kept for a time is cleared at the end of a day.
pub const DAY: i64 = 86_400_000;

/// Whether a value of this subject is a person's: theirs, or of several people of whom they are one.
#[must_use]
pub fn is_of(subject: &Value, person: &Value) -> bool {
    match (subject, person) {
        // One person, as nearly every subject is.
        (Value::Id(one), Value::Id(person)) => one == person,
        (Value::List(people), _) => people.iter().any(|one| one == person),
        (one, _) => one == person,
    }
}

/// The people a subject names: one, or each of several.
#[must_use]
pub fn people_of(subject: &Value) -> Vec<&Value> {
    match subject {
        Value::List(people) => people.iter().collect(),
        one => vec![one],
    }
}

/// Whose values a call wrote, sent, or gave back as a person's, and the first end of a day one of them is kept until.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filed {
    people: Vec<Value>,
    until: Option<i64>,
}

impl Filed {
    /// A person's value filed, kept until the end of a day or for good. One whose subject is not a person yet is no
    /// one's.
    pub fn add(&mut self, subject: &Value, until: Option<i64>) {
        for person in people_of(subject) {
            if !matches!(person, Value::Id(_)) {
                continue;
            }
            if !self.people.contains(person) {
                self.people.push(person.clone());
            }
            self.until = match (self.until, until) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
        }
    }

    /// Whether nothing was filed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.people.is_empty()
    }

    /// A value that may hold what is any of these people's, as all of theirs: it opens while the log holds the key of
    /// each, so a forget of one, or the end of the first day one of the values is kept until, clears it. A value that
    /// says nothing, and any when nothing was filed, stays as it is.
    #[must_use]
    pub fn keep(&self, value: &Value) -> Value {
        if self.is_empty() || matches!(value, Value::None | Value::Forgotten) {
            return value.clone();
        }
        // What the value itself holds of others is theirs too.
        let mut people = self.people.clone();
        people.extend(subjects(value).into_iter().filter(|one| !self.people.contains(one)));
        let subject = match people.as_slice() {
            [one] => one.clone(),
            many => {
                let mut many = many.to_vec();
                many.sort_unstable_by_key(Value::key);
                Value::List(many.into())
            }
        };
        let value = match value {
            Value::Personal(personal) if people_of(&personal.subject).into_iter().all(|one| people.contains(one)) => {
                personal.value.clone()
            }
            other => other.clone(),
        };
        Value::Personal(Arc::new(Personal { subject, value, until: self.until, readers: Vec::new() }))
    }
}

/// What the program says of a person's field of a record, as sealing a value asks it: the field of the record that
/// says whose it is, and, for a field kept for a time, how long, in milliseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    /// The field that holds whose it is.
    pub subject: String,
    /// How long it is kept, or forever.
    pub keep: Option<i64>,
}

/// The person's fields of a record, each by its name: what sealing a value asks of a record once, whatever its fields.
pub type Marks = [(String, Mark)];

// What the program says of a field of a record whose person's fields are those.
fn mark_of<'m>(marks: &'m Marks, field: &str) -> Option<&'m Mark> {
    marks.iter().find(|(name, _)| name == field).map(|(_, mark)| mark)
}

/// A value as the state keeps it: each person's field of a record marked with its subject, and, of a field the
/// program keeps for a time, with the end of the day after which it is cleared, counted from `now`, when it is
/// written. A value that keeps its mark keeps its day: a row written again does not keep what it held longer.
/// `marks` gives the person's fields of a record of the program by its name, and none of a record that is not the
/// program's.
#[must_use]
pub fn seal_value<'m>(value: Value, marks: &impl Fn(&str) -> Option<&'m Marks>, now: Option<i64>) -> Value {
    sealed(&value, marks, now).unwrap_or(value)
}

/// A value sealed as `seal_value` seals it, or none when it is sealed already, as most rows written are.
#[must_use]
pub fn sealed<'m>(value: &Value, marks: &impl Fn(&str) -> Option<&'m Marks>, now: Option<i64>) -> Option<Value> {
    match value {
        Value::List(_)
        | Value::Some(_)
        | Value::Ok(_)
        | Value::Err(_)
        | Value::Personal(_)
        | Value::Tuple(_)
        | Value::Held(_)
        | Value::Map(_) => value.map_changed(&mut |child| sealed(child, marks, now)),
        Value::Rec(rec) => {
            let Some((name, _)) = rec.ty() else {
                return value.map_changed(&mut |child| sealed(child, marks, now));
            };
            let theirs = marks(name)?;
            let mut out: Option<Vec<Value>> = None;
            for (at, (key, field)) in rec.iter().enumerate() {
                if let Some(next) = sealed_field(rec, mark_of(theirs, key), field, marks, now) {
                    out.get_or_insert_with(|| rec.values().to_vec())[at] = next;
                }
            }
            out.map(|values| Value::Rec(rec.with_values(values.into_iter())))
        }
        _ => None,
    }
}

// A field of a record sealed as the program says of it, or none when it is sealed already.
fn sealed_field<'m>(
    fields: &Rec,
    mark: Option<&Mark>,
    field: &Value,
    marks: &impl Fn(&str) -> Option<&'m Marks>,
    now: Option<i64>,
) -> Option<Value> {
    if matches!(field.reveal(), Value::Forgotten) || matches!(field, Value::Forgotten) {
        return (!matches!(field, Value::Forgotten)).then_some(Value::Forgotten);
    }
    let revealed = field.reveal();
    let inner = sealed(revealed, marks, now);
    let Some(Mark { subject, keep }) = mark else {
        // A field that is not a person's holds its value as it is.
        return match field {
            Value::Personal(_) => Some(inner.unwrap_or_else(|| revealed.clone())),
            _ => inner,
        };
    };
    let whose = fields.get(subject).map_or(Value::None, |whose| whose.reveal().clone());
    let kept = if let Value::Personal(personal) = field { personal.until } else { None };
    let until = match (keep, now) {
        (Some(keep), Some(now)) => Some(kept.unwrap_or_else(|| day_after(now, *keep))),
        _ => None,
    };
    if let Value::Personal(personal) = field
        && inner.is_none()
        && personal.subject == whose
        && personal.until == until
        && personal.readers.is_empty()
    {
        return None;
    }
    let value = inner.unwrap_or_else(|| revealed.clone());
    Some(Value::Personal(Arc::new(Personal { subject: whose, value, until, readers: Vec::new() })))
}

/// Notes each person's value a call puts in a value now: a field of a person's that holds a value the state has not
/// marked as theirs. One the call only carries, in a row it writes again, is marked already.
pub fn note_filed<'m>(value: &Value, marks: &impl Fn(&str) -> Option<&'m Marks>, now: i64, filed: &mut Filed) {
    match value {
        Value::Rec(rec) => {
            let theirs = rec.ty().as_ref().and_then(|(name, _)| marks(name)).unwrap_or_default();
            for (key, field) in rec.iter() {
                if let Some(Mark { subject, keep }) = mark_of(theirs, key)
                    && !matches!(field, Value::Personal(_) | Value::Forgotten)
                {
                    let whose = rec.get(subject).map_or(&Value::None, |whose| whose.reveal());
                    filed.add(whose, keep.map(|keep| day_after(now, keep)));
                }
                note_filed(field.reveal(), marks, now, filed);
            }
        }
        Value::List(items) => items.iter().for_each(|item| note_filed(item, marks, now, filed)),
        Value::Tuple(items) => items.iter().for_each(|item| note_filed(item, marks, now, filed)),
        Value::Held(held) => held.values().iter().for_each(|item| note_filed(item, marks, now, filed)),
        Value::Map(map) => map.iter().for_each(|(_, item)| note_filed(item, marks, now, filed)),
        Value::Some(inner) | Value::Ok(inner) | Value::Err(inner) => note_filed(inner, marks, now, filed),
        Value::Personal(personal) => note_filed(&personal.value, marks, now, filed),
        _ => {}
    }
}

/// The end of the day a value written at `now` and kept for `keep` is cleared at.
#[must_use]
pub fn day_after(now: i64, keep: i64) -> i64 {
    (now + keep + DAY - 1).div_euclid(DAY) * DAY
}

/// Each person's value whose day has ended by `now` forgotten, in a value and in what it holds, where it is
/// (`forgetting`).
pub fn clear_ended(value: &mut Value, now: i64) {
    value.change_all(&forgetting(|personal| ended(personal, now)));
}

/// The value made of one with each person's value whose day has ended by `now` forgotten, and none when it holds no
/// such value (`forgetting`).
#[must_use]
pub fn ended_cleared(value: &Value, now: i64) -> Option<Value> {
    value.made_all(&forgetting(|personal| ended(personal, now)))
}

fn ended(personal: &Personal, now: i64) -> bool {
    personal.until.is_some_and(|day| day <= now)
}

/// Each of a person's values forgotten, in a value and in what it holds, where it is (`forgetting`).
pub fn redact(value: &mut Value, person: &Value) {
    value.change_all(&forgetting(|personal| is_of(&personal.subject, person)));
}

/// The rows of a list in these slots cleared of a person as `redact` clears a value, the slots in their order and
/// each once: no other row of the list is read (`List::change`).
pub fn redact_at(list: &mut List, slots: &[Slot], person: &Value) {
    list.change(Some(slots), &forgetting(|personal| is_of(&personal.subject, person)));
}

/// The value made of one with each of a person's values forgotten, and none when it holds nothing of theirs
/// (`forgetting`).
#[must_use]
pub fn redacted(value: &Value, person: &Value) -> Option<Value> {
    value.made_all(&forgetting(|personal| is_of(&personal.subject, person)))
}

// What puts `forgotten` in the place of each person's value `gone` names: the rule a value is changed by where it is
// (`Value::change_all`) or another is made of it by (`Value::made_all`). Either reads the value once. What nothing
// else holds is changed in its own memory, and what something else holds too is made again only where one of those
// values is in it, so clearing one person from many rows copies the rows that are theirs, and no other.
fn forgetting(gone: impl Fn(&Personal) -> bool) -> impl Fn(&Value) -> Option<Value> {
    move |held| matches!(held, Value::Personal(personal) if gone(personal)).then_some(Value::Forgotten)
}

/// The people whose values a value holds, each once, in the order they are first found.
#[must_use]
pub fn subjects(value: &Value) -> Vec<Value> {
    fn walk(value: &Value, out: &mut Vec<Value>) {
        match value {
            Value::Personal(personal) => {
                for person in people_of(&personal.subject) {
                    if matches!(person, Value::Id(_)) && !out.contains(person) {
                        out.push(person.clone());
                    }
                }
                walk(&personal.value, out);
            }
            Value::List(items) => items.iter().for_each(|item| walk(item, out)),
            Value::Rec(rec) => rec.iter().for_each(|(_, item)| walk(item, out)),
            Value::Tuple(items) => items.iter().for_each(|item| walk(item, out)),
            Value::Held(held) => held.values().iter().for_each(|item| walk(item, out)),
            Value::Map(map) => map.iter().for_each(|(_, item)| walk(item, out)),
            Value::Some(inner) | Value::Ok(inner) | Value::Err(inner) => walk(inner, out),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(value, &mut out);
    out
}

/// What a window receives of a value: a person's value whose subject is the window's person stays as it is, and
/// anyone else's is sealed, wherever it travels, within a value that the window receives too. One a view shows to the
/// people a relation ties to its row reaches them too, and keeps of its readers the window's alone, so no window learns
/// who else reads it.
#[must_use]
pub fn for_viewer(value: Value, viewer: Option<&Value>) -> Value {
    viewer_changed(&value, viewer).unwrap_or(value)
}

// What a value is for a window, when that is not the value itself: what it holds of a person's changed as `for_viewer`
// says, and the rest shared with it, so a value with nothing of a person's costs no copy.
fn viewer_changed(value: &Value, viewer: Option<&Value>) -> Option<Value> {
    match value {
        Value::Personal(personal) => {
            let mine = viewer.is_some_and(|viewer| personal.subject == *viewer);
            let reads = viewer.filter(|viewer| personal.readers.contains(viewer));
            // A value already as the window keeps it, with no readers or the window's alone, is the same value.
            let readers: &[Value] = if mine { &[] } else { reads.map_or(&[], std::slice::from_ref) };
            if !mine && reads.is_none() {
                return Some(Value::Sealed);
            }
            let held = viewer_changed(&personal.value, viewer);
            if held.is_none() && personal.readers == readers {
                return None;
            }
            Some(Value::Personal(Arc::new(Personal {
                subject: personal.subject.clone(),
                value: held.unwrap_or_else(|| personal.value.clone()),
                until: personal.until,
                readers: readers.to_vec(),
            })))
        }
        other => other.map_changed(&mut |child| viewer_changed(child, viewer)),
    }
}

/// Whether a value holds a person's value, so that what a window receives of it depends on who is looking.
#[must_use]
pub fn holds_personal(value: &Value) -> bool {
    value.any(&|item| matches!(item, Value::Personal(_) | Value::Sealed))
}

/// Whom a log forgot, by the hex of their `Id`: each person it ever forgot, with the number of the event of their last
/// forget, those found in it again since kept apart. A key of theirs made up to that event is one the forget left,
/// whatever came of them after, so the event is kept for as long as the log is. A copy of it, as a checkpoint takes
/// one of the state, shares what it holds until one of the two changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Forgotten {
    // Those whose forget is done, and of whom the log holds nothing since.
    now: Arc<Map<String, i64>>,
    // Those found in the log again since their last forget.
    back: Arc<Map<String, i64>>,
}

impl Forgotten {
    /// Whether the log never forgot anyone.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.now.is_empty() && self.back.is_empty()
    }

    /// Whether a person's forget is done, and nothing of them was found in the log since.
    #[must_use]
    pub fn contains(&self, person: &str) -> bool {
        self.now.contains_key(person)
    }

    /// The event of a person's last forget; none of one never forgotten.
    #[must_use]
    pub fn last(&self, person: &str) -> Option<i64> {
        self.now.get(person).or_else(|| self.back.get(person)).copied()
    }

    /// What something says of a person: that an event forgot them, and whether they were found again since. The last
    /// forget said of them counts, and of that one, that they were found again when anything says so: the same is
    /// held whatever order the root, a checkpoint, and the events of a log are asked in.
    pub fn said(&mut self, person: &str, at: i64, back: bool) {
        match self.last(person) {
            Some(known) if known > at => {}
            Some(known) if known == at => {
                if back {
                    self.found(person);
                }
            }
            _ => {
                for held in [&mut self.now, &mut self.back] {
                    if held.contains_key(person) {
                        Arc::make_mut(held).remove(person);
                    }
                }
                let held = if back { &mut self.back } else { &mut self.now };
                Arc::make_mut(held).insert(person.to_string(), at);
            }
        }
    }

    /// A person found in the log: whether their forget was done, which it no longer is. One whose forget is not
    /// done, as almost everyone a log holds a value of, costs a look.
    pub fn found(&mut self, person: &str) -> bool {
        if !self.now.contains_key(person) {
            return false;
        }
        let Some((person, at)) = Arc::make_mut(&mut self.now).remove_entry(person) else { return false };
        Arc::make_mut(&mut self.back).insert(person, at);
        true
    }

    /// The people whose forget is done and of whom nothing was found since, or those found again, each with the event
    /// of their last forget, in the order of their names.
    #[must_use]
    pub fn people(&self, back: bool) -> Vec<(&str, i64)> {
        let held = if back { &self.back } else { &self.now };
        let mut people: Vec<(&str, i64)> = held.iter().map(|(person, at)| (person.as_str(), *at)).collect();
        people.sort_unstable();
        people
    }

    /// Those whose forget is done and of whom nothing was found since, in the order of their names.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        self.people(false).into_iter().map(|(person, _)| person.to_string()).collect()
    }

    /// As a log writes one of the two, in its root and in a checkpoint: each person and their event, `[person, seq]`.
    #[must_use]
    pub fn value(&self, back: bool) -> Value {
        let pair = |(person, at): (&str, i64)| Value::List(vec![Value::text(person), Value::Int(at)].into());
        Value::List(self.people(back).into_iter().map(pair).collect())
    }

    /// What a root or a checkpoint says, in its `forgotten` and its `returned`. One written before a log said the
    /// event of each forget names its people alone: each is taken to have been forgotten by `seq`, the event that
    /// root or checkpoint is of.
    pub fn said_in(&mut self, record: &Value, seq: i64) {
        for (name, back) in [("forgotten", false), ("returned", true)] {
            let Some(Value::List(people)) = record.field(name) else { continue };
            for one in people.iter() {
                match one {
                    Value::Text(person) => self.said(person, seq, back),
                    Value::List(pair) => {
                        if let (Some(Value::Text(person)), Some(Value::Int(at))) = (pair.get(0), pair.get(1)) {
                            self.said(person, *at, back);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// What this said when the log ended at an event: the forgets of the events up to it. Of a person forgotten by a
    /// later one, what was held before is not known, and nothing is said.
    #[must_use]
    pub fn up_to(&self, seq: i64) -> Forgotten {
        let up_to = |people: &Map<String, i64>| -> Arc<Map<String, i64>> {
            Arc::new(people.iter().filter(|(_, at)| **at <= seq).map(|(person, at)| (person.clone(), *at)).collect())
        };
        Forgotten { now: up_to(&self.now), back: up_to(&self.back) }
    }

    /// Everything another says, added to this.
    pub fn add(&mut self, other: &Forgotten) {
        for (people, back) in [(&other.now, false), (&other.back, true)] {
            for (person, at) in people.iter() {
                self.said(person, *at, back);
            }
        }
    }
}

/// Each mark of a value kept at a domain, as whose it is, by the hex of their `Id`, and the place it is at: the
/// domain and the `Id`s of the rows down to it, `orders:0123...`, since a row of a list that has an `id` is a place
/// under the place of its list. What keeps where each person's values are is told each one.
pub fn each_mark(value: &Value, domain: &str, visit: &mut impl FnMut(String, String)) {
    walk_marks(value, &mut Vec::new(), domain, visit);
}

// A place is written out only when a mark is found in it, since most rows hold none.
fn walk_marks<'a>(value: &'a Value, rows: &mut Vec<&'a Value>, domain: &str, visit: &mut impl FnMut(String, String)) {
    match value {
        Value::Personal(personal) => {
            // An `Id` is 32 digits, and most rows are known by one.
            let mut place = String::with_capacity(domain.len() + rows.len() * 33);
            place.push_str(domain);
            for id in rows.iter() {
                place.push(':');
                place.push_str(&id.reveal().key());
            }
            let mut people = people_of(&personal.subject);
            let last = people.pop();
            for person in people {
                visit(person.key(), place.clone());
            }
            if let Some(person) = last {
                visit(person.key(), place);
            }
            walk_marks(&personal.value, rows, domain, visit);
        }
        Value::List(items) => {
            for item in items.iter() {
                match item.field("id").filter(|_| matches!(item, Value::Rec(_))) {
                    Some(id) => {
                        rows.push(id);
                        walk_marks(item, rows, domain, visit);
                        rows.pop();
                    }
                    None => walk_marks(item, rows, domain, visit),
                }
            }
        }
        Value::Rec(rec) => rec.iter().for_each(|(_, item)| walk_marks(item, rows, domain, visit)),
        Value::Tuple(items) => items.iter().for_each(|item| walk_marks(item, rows, domain, visit)),
        Value::Held(held) => held.values().iter().for_each(|item| walk_marks(item, rows, domain, visit)),
        Value::Map(map) => map.iter().for_each(|(_, item)| walk_marks(item, rows, domain, visit)),
        Value::Some(inner) | Value::Ok(inner) | Value::Err(inner) => walk_marks(inner, rows, domain, visit),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANNA: [u8; 16] = [1; 16];
    const BRUNO: [u8; 16] = [2; 16];

    fn note(author: [u8; 16], text: Value) -> Value {
        Value::Rec(Rec::new(
            vec![("id".into(), Value::Id([9; 16])), ("author".into(), Value::Id(author)), ("text".into(), text)],
            Some(("Note".into(), 1)),
        ))
    }

    fn marks(record: &str) -> Option<&'static Marks> {
        static NOTE: std::sync::LazyLock<Vec<(String, Mark)>> =
            std::sync::LazyLock::new(|| vec![("text".into(), Mark { subject: "author".into(), keep: Some(DAY) })]);
        (record == "Note").then(|| NOTE.as_slice())
    }

    #[test]
    fn a_person_s_field_is_marked_with_whose_it_is_and_its_day() {
        let now = 3 * DAY + 5;
        let sealed = seal_value(Value::List(vec![note(ANNA, Value::text("hi"))].into()), &marks, Some(now));
        let text = sealed.items()[0].field("text").unwrap();
        let Value::Personal(personal) = text else { panic!("{text:?}") };
        assert_eq!(
            (&personal.subject, &personal.value, personal.until),
            (&Value::Id(ANNA), &Value::text("hi"), Some(5 * DAY))
        );
        // Sealed again, it keeps its day.
        assert_eq!(seal_value(sealed.clone(), &marks, Some(now + DAY)), sealed);
        let mut cleared = sealed.clone();
        clear_ended(&mut cleared, 5 * DAY - 1);
        assert_eq!(cleared, sealed, "its day has not ended");
        clear_ended(&mut cleared, 5 * DAY);
        assert_eq!(cleared.items()[0].field("text"), Some(&Value::Forgotten));
        assert_eq!(subjects(&sealed), vec![Value::Id(ANNA)]);
        let mut without = sealed.clone();
        redact(&mut without, &Value::Id(BRUNO));
        assert_eq!(without, sealed);
        redact(&mut without, &Value::Id(ANNA));
        assert_eq!(without.items()[0].field("text"), Some(&Value::Forgotten));
        assert_eq!(sealed.items()[0].field("text"), Some(text), "what another holds is as it was");
    }

    // A person's values are cleared wherever a value holds them, in a list, a record, a tuple, a map, a tag, `some`,
    // `ok`, `err`, and under another person's value, one in another, and nothing else changes. What
    // something else holds too keeps what it had. What nothing else holds is cleared in its own memory, and of what
    // is made again the parts nothing was cleared in are shared still.
    #[test]
    fn a_person_is_cleared_from_every_kind_of_value_where_it_is_and_what_others_hold_stays() {
        use crate::value::Held;
        use crate::value::key::{Key, map_of};
        type Holder = Box<dyn Fn(Value) -> Value>;
        fn of(person: [u8; 16], value: Value) -> Value {
            Value::Personal(Arc::new(Personal { subject: Value::Id(person), value, until: None, readers: Vec::new() }))
        }
        fn rec(fields: Vec<(&str, Value)>) -> Value {
            Value::Rec(Rec::named(fields))
        }
        let key = |value: Value| Key::of(value).expect("a key");
        let holders: Vec<(&str, Holder)> = vec![
            ("a list", Box::new(|held| Value::List(vec![Value::Int(1), held, Value::Int(3)].into()))),
            ("a record", Box::new(|held| rec(vec![("a", Value::Int(1)), ("b", held), ("c", Value::text("c"))]))),
            ("a tuple", Box::new(|held| Value::Tuple(vec![Value::Int(1), held].into()))),
            ("a map", Box::new(move |held| Value::Map(map_of(vec![(key(Value::Int(1)), held)])))),
            ("a tag", Box::new(|held| Value::Held(Held::new("Kept".into(), vec![Value::Int(1), held].into_iter())))),
            ("some", Box::new(|held| Value::Some(Arc::new(held)))),
            ("ok", Box::new(|held| Value::Ok(Arc::new(held)))),
            ("err", Box::new(|held| Value::Err(Arc::new(held)))),
            ("another's", Box::new(|held| of(BRUNO, held))),
        ];
        let (hers, his) = (|| of(ANNA, Value::text("hers")), || of(BRUNO, Value::text("his")));
        for (outer, outside) in &holders {
            for (inner, inside) in &holders {
                let with = |held: Value| outside(Value::List(vec![inside(held), inside(his())].into()));
                let mut value = with(hers());
                let other = value.clone();
                redact(&mut value, &Value::Id(ANNA));
                assert_eq!(value, with(Value::Forgotten), "{inner} in a list in {outer}");
                assert_eq!(other, with(hers()), "{inner} in a list in {outer}, held by another");
                let mut alone = with(hers());
                redact(&mut alone, &Value::Id(ANNA));
                assert_eq!(alone, with(Value::Forgotten), "{inner} in a list in {outer}, held by nothing else");
                redact(&mut alone, &Value::Id([7; 16]));
                assert_eq!(alone, with(Value::Forgotten), "nobody's, and nothing changes");
            }
        }
        // Her value itself, and one that is of two people.
        let mut value = hers();
        redact(&mut value, &Value::Id(ANNA));
        assert_eq!(value, Value::Forgotten);
        let both = Value::List(vec![Value::Id(ANNA), Value::Id(BRUNO)].into());
        let mut shared = Value::Personal(Arc::new(Personal {
            subject: both,
            value: Value::text("theirs"),
            until: None,
            readers: Vec::new(),
        }));
        redact(&mut shared, &Value::Id(BRUNO));
        assert_eq!(shared, Value::Forgotten);
        // In its own memory: the records of a value nothing else holds are the ones they were.
        let addr = |value: Option<&Value>| match value {
            Some(Value::Rec(rec)) => rec.addr(),
            other => panic!("{other:?}"),
        };
        let rows = |value: &Value| value.field("rows").expect("the rows").items().to_vec();
        let whole = || {
            let row = |held: Value| rec(vec![("id", Value::Int(1)), ("text", held)]);
            rec(vec![
                ("kept", rec(vec![("n", Value::Int(1))])),
                ("rows", Value::List(vec![row(hers()), row(his())].into())),
            ])
        };
        let mut alone = whole();
        let were = (addr(Some(&alone)), addr(alone.field("kept")), addr(rows(&alone).first()));
        redact(&mut alone, &Value::Id(ANNA));
        assert_eq!((addr(Some(&alone)), addr(alone.field("kept")), addr(rows(&alone).first())), were);
        assert_eq!(rows(&alone)[0].field("text"), Some(&Value::Forgotten));
        // Held by another: made again down to the row that is cleared, and what nothing was cleared in is shared.
        let mut value = whole();
        let other = value.clone();
        redact(&mut value, &Value::Id(ANNA));
        assert_eq!(
            (rows(&value)[0].field("text"), rows(&other)[0].field("text")),
            (Some(&Value::Forgotten), Some(&hers()))
        );
        assert_ne!(addr(Some(&value)), addr(Some(&other)));
        assert_ne!(addr(rows(&value).first()), addr(rows(&other).first()));
        assert_eq!(addr(value.field("kept")), addr(other.field("kept")));
        assert_eq!(addr(rows(&value).get(1)), addr(rows(&other).get(1)));
    }

    // The rows in the slots given are cleared of a person as the whole list would be, and no other row is read: a row
    // of theirs in a slot that is not given keeps what it had, and a row in a slot given that holds nothing of theirs
    // is the row it was. A list nothing else holds is cleared in its own memory, and one that is held too is made
    // again with the rows nothing was cleared in shared.
    #[test]
    fn the_rows_in_the_slots_given_are_cleared_of_a_person_and_no_other_row_is_read() {
        fn of(person: [u8; 16], text: &str) -> Value {
            let (subject, value) = (Value::Id(person), Value::text(text));
            Value::Personal(Arc::new(Personal { subject, value, until: None, readers: Vec::new() }))
        }
        let held = |n: i64| match n % 10 {
            3 => of(ANNA, "hers"),
            4 => of(BRUNO, "his"),
            _ => Value::text("plain"),
        };
        let row = |n: i64, held: Value| Value::Rec(Rec::named(vec![("id", Value::Int(n)), ("text", held)]));
        let made = || -> List { (0..200).map(|n| row(n, held(n))).collect() };
        let addrs = |list: &List| -> Vec<usize> {
            let addr = |row: &Value| match row {
                Value::Rec(rec) => rec.addr(),
                other => panic!("{other:?}"),
            };
            list.iter().map(addr).collect()
        };
        // Every row of hers but the last, one of his and one of nobody's.
        let given = |n: &i64| (n % 10 == 3 && *n != 193) || [0, 4].contains(n);
        let slots = |list: &List| -> Vec<Slot> {
            (0..200)
                .filter(given)
                .map(|n| list.slot_at(usize::try_from(n).expect("a place")).expect("a slot"))
                .collect()
        };
        let cleared = |n: i64| if n % 10 == 3 && n != 193 { Value::Forgotten } else { held(n) };
        let after: List = (0..200).map(|n| row(n, cleared(n))).collect();
        let mut alone = made();
        let (were, at) = (addrs(&alone), slots(&alone));
        redact_at(&mut alone, &at, &Value::Id(ANNA));
        assert_eq!((&alone, addrs(&alone)), (&after, were));
        // Held by another too: that one keeps what it had, and shares each row nothing was cleared in.
        let mut list = made();
        let (other, at) = (list.clone(), slots(&list));
        redact_at(&mut list, &at, &Value::Id(ANNA));
        assert_eq!((&list, &other), (&after, &made()));
        for (n, (now, was)) in addrs(&list).into_iter().zip(addrs(&other)).enumerate() {
            assert_eq!(now == was, n % 10 != 3 || n == 193, "row {n}");
        }
        // No slot, and nobody the rows hold anything of: the list it was.
        redact_at(&mut list, &[], &Value::Id(BRUNO));
        redact_at(&mut list, &at, &Value::Id([7; 16]));
        assert_eq!(list, after);
    }

    #[test]
    fn a_window_sees_its_person_s_values_and_no_one_else_s() {
        let personal = |readers: Vec<Value>| {
            Value::Personal(Arc::new(Personal { subject: Value::Id(ANNA), value: Value::Int(1), until: None, readers }))
        };
        let row = Value::List(vec![personal(vec![Value::Id(BRUNO), Value::Id([3; 16])])].into());
        assert!(holds_personal(&row));
        assert_eq!(for_viewer(row.clone(), Some(&Value::Id(ANNA))).items(), &[personal(vec![])]);
        assert_eq!(for_viewer(row.clone(), None).items(), &[Value::Sealed]);
        let read = for_viewer(row, Some(&Value::Id(BRUNO)));
        let Value::Personal(read) = &read.items()[0] else { panic!("{read:?}") };
        assert_eq!(read.readers, vec![Value::Id(BRUNO)]);
    }

    #[test]
    fn each_mark_of_a_value_is_told_with_its_person_and_its_row() {
        let both = Value::List(vec![note(ANNA, Value::text("hi")), Value::Int(3)].into());
        let sealed = seal_value(both, &marks, None);
        let mut told = Vec::new();
        each_mark(&sealed, "notes", &mut |person, place| told.push((person, place)));
        assert_eq!(told, [(Value::Id(ANNA).key(), format!("notes:{}", Value::Id([9; 16]).key()))]);
        // A value several people have is at its place for each of them, and what it holds is looked through.
        let inner = Personal { subject: Value::Id(ANNA), value: Value::Int(1), until: None, readers: Vec::new() };
        let shared = Value::Personal(Arc::new(Personal {
            subject: Value::List(vec![Value::Id(ANNA), Value::Id(BRUNO)].into()),
            value: Value::Personal(Arc::new(inner)),
            until: None,
            readers: Vec::new(),
        }));
        told.clear();
        each_mark(&shared, "log:7", &mut |person, place| told.push((person, place)));
        let at = |who: [u8; 16]| (Value::Id(who).key(), "log:7".to_string());
        assert_eq!(told, [at(ANNA), at(BRUNO), at(ANNA)]);
    }

    // What is said of a person's forgets, in each order it may be asked in.
    fn told(said: &[(&str, i64, bool)]) -> Vec<Forgotten> {
        let mut orders = Vec::new();
        for first in 0..said.len() {
            for turned in [false, true] {
                let mut order: Vec<_> = said[first..].iter().chain(&said[..first]).collect();
                if turned {
                    order.reverse();
                }
                let mut forgot = Forgotten::default();
                for (person, at, back) in order {
                    forgot.said(person, *at, *back);
                }
                orders.push(forgot);
            }
        }
        orders
    }

    #[test]
    fn the_last_forget_said_of_a_person_counts_and_that_they_were_found_since_when_anything_says_so() {
        let said = [("anna", 4, false), ("anna", 9, false), ("anna", 9, true), ("bruno", 7, true), ("bruno", 8, false)];
        for forgot in told(&said) {
            assert_eq!((forgot.last("anna"), forgot.contains("anna")), (Some(9), false), "found since her last");
            assert_eq!((forgot.last("bruno"), forgot.contains("bruno")), (Some(8), true), "forgotten again since");
            assert_eq!((forgot.last("carla"), forgot.contains("carla"), forgot.is_empty()), (None, false, false));
            assert_eq!((forgot.people(false), forgot.people(true)), (vec![("bruno", 8)], vec![("anna", 9)]));
            assert_eq!(forgot.names(), ["bruno"]);
        }
        // One found is no longer one whose forget is done, and keeps the event of it; one never forgotten is not found.
        let mut forgot = Forgotten::default();
        assert!(forgot.is_empty() && !forgot.found("anna") && forgot.is_empty());
        forgot.said("anna", 3, false);
        assert!(forgot.found("anna") && !forgot.found("anna"));
        assert_eq!((forgot.contains("anna"), forgot.last("anna"), forgot.is_empty()), (false, Some(3), false));
        // A forget after it is done again, and an earlier one said late changes nothing.
        forgot.said("anna", 5, false);
        forgot.said("anna", 3, true);
        assert_eq!((forgot.contains("anna"), forgot.last("anna")), (true, Some(5)));
    }

    #[test]
    fn whom_a_log_forgot_is_written_as_two_lists_of_a_person_and_an_event_and_read_back() {
        let mut forgot = Forgotten::default();
        for (person, at, back) in [("bruno", 8, false), ("anna", 9, true), ("carla", 2, false)] {
            forgot.said(person, at, back);
        }
        let pair = |person: &str, at: i64| Value::List(vec![Value::text(person), Value::Int(at)].into());
        assert_eq!(forgot.value(false), Value::List(vec![pair("bruno", 8), pair("carla", 2)].into()));
        assert_eq!(forgot.value(true), Value::List(vec![pair("anna", 9)].into()));
        let record = |forgotten: Value, returned: Value| {
            Value::Rec(Rec::named(vec![("forgotten", forgotten), ("returned", returned), ("seq", Value::Int(12))]))
        };
        let mut read = Forgotten::default();
        read.said_in(&record(forgot.value(false), forgot.value(true)), 12);
        assert_eq!(read, forgot);
        // One that names its people alone says each forgotten by the event it is of; what is no person is passed over.
        let alone = Value::List(vec![Value::text("dora"), Value::Int(3), pair("elio", 4)].into());
        let mut read = Forgotten::default();
        read.said_in(&record(alone, Value::List(vec![Value::text("fabio")].into())), 12);
        assert_eq!((read.people(false), read.people(true)), (vec![("dora", 12), ("elio", 4)], vec![("fabio", 12)]));
        read.said_in(&Value::Int(0), 12);
        assert_eq!(read.people(false).len(), 2);
    }

    #[test]
    fn what_a_log_said_at_an_earlier_event_is_of_the_forgets_up_to_it_and_two_are_added() {
        let mut forgot = Forgotten::default();
        for (person, at, back) in [("anna", 4, true), ("bruno", 7, false), ("carla", 9, false), ("dora", 10, true)] {
            forgot.said(person, at, back);
        }
        let then = forgot.up_to(7);
        assert_eq!((then.people(false), then.people(true)), (vec![("bruno", 7)], vec![("anna", 4)]));
        assert!(forgot.up_to(3).is_empty());
        assert_eq!(forgot.up_to(10), forgot);
        // Added to what a root said before: each person by the later of the two, found when either says so of it.
        let mut root = Forgotten::default();
        for (person, at, back) in [("anna", 4, false), ("carla", 2, true), ("elio", 1, false)] {
            root.said(person, at, back);
        }
        let mut both = then.clone();
        both.add(&root);
        let mut other = root.clone();
        other.add(&then);
        assert_eq!(both, other);
        assert_eq!(both.people(false), vec![("bruno", 7), ("elio", 1)]);
        assert_eq!(both.people(true), vec![("anna", 4), ("carla", 2)]);
    }
}
